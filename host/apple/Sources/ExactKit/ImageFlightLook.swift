// Shared-element image-flight geometry, per-corner shape masking, and placeholder
// fill suppression shared by UIKit (`FlightsIOS`) and AppKit (`FlightsMac`).
import CoreGraphics
import QuartzCore
#if os(iOS) || os(tvOS)
import UIKit
#else
import AppKit
#endif

package struct FlightImagePlacement {
    package var image: CGRect
    package var clip: CGRect
    /// Whether the fitted image covers the laid-out padding box with no letterbox or padding matte.
    package var coversBox: Bool

    package init(image: CGRect, clip: CGRect, coversBox: Bool) {
        self.image = image; self.clip = clip; self.coversBox = coversBox
    }

    package static func rectCovers(image: CGRect, clip: CGRect, box: CGRect, tol: CGFloat = 0.5) -> Bool {
        box.width > 0 && box.height > 0
            && image.minX <= box.minX + tol && image.minY <= box.minY + tol
            && image.maxX >= box.maxX - tol && image.maxY >= box.maxY - tol
            && clip.minX <= box.minX + tol && clip.minY <= box.minY + tol
            && clip.maxX >= box.maxX - tol && clip.maxY >= box.maxY - tol
    }

    package func fraction(in box: CGRect) -> Self {
        guard box.width > 0, box.height > 0 else { return Self(image: .zero, clip: .zero, coversBox: coversBox) }
        return Self(image: RasterGeometry.unitRect(image, in: box), clip: RasterGeometry.unitRect(clip, in: box), coversBox: coversBox)
    }
}

private final class FlightCornerMaskLayer: CAShapeLayer {}

extension NodeView {
    package static let allFlightCorners: CACornerMask = [
        .layerMinXMinYCorner, .layerMaxXMinYCorner, .layerMaxXMaxYCorner, .layerMinXMaxYCorner,
    ]

    /// Visible solid `background_color` fill (non-zero alpha), or `nil` when absent/transparent.
    package var visibleBackgroundFill: CGColor? {
        cgColor("background_color").flatMap { $0.alpha > 0 ? $0 : nil }
    }

    /// Whether `image`'s pixel format carries no alpha channel.
    static func isOpaqueBitmap(_ image: CGImage) -> Bool {
        image.alphaInfo == .none || image.alphaInfo == .noneSkipFirst || image.alphaInfo == .noneSkipLast
    }

    /// The CSS padding box (border box inset by border widths, where background fills show around content).
    private func paddingBox(in layout: CGRect) -> CGRect {
        let uniform = number("border_width")
        func side(_ name: String) -> CGFloat {
            let s = style["border_style_" + name]?.string
            return (s == "none" || s == "hidden") ? 0 : number("border_width_" + name, uniform)
        }
        return layout.insetBy(left: side("left"), top: side("top"), right: side("right"), bottom: side("bottom"))
    }

    package func flightImagePlacement(natural: CGSize, in box: CGRect) -> FlightImagePlacement {
        let fit = style["object_fit"]?.string ?? "fill"
        let layout = CGRect(origin: box.origin, size: grid?.layout.size ?? box.size)
        let content = contentBox(in: layout)
        let image: CGRect
        let covers: Bool
        if layout.width > 0, layout.height > 0 {
            image = natural.width > 0 && natural.height > 0
                ? RasterGeometry.rect(natural: natural, content: content, fit: fit, position: style["object_position"]?.array)
                : box
            // Evaluate coverage against the unsnapped padding box so pixel-grid rounding and hairline borders
            // do not misclassify a cover card, while padded or letterboxed mattes still evaluate false.
            covers = FlightImagePlacement.rectCovers(image: image, clip: content, box: paddingBox(in: layout))
        } else {
            // Deferred zero-size layout (`hold_presented` Form 2): infer coverage from `object_fit` and padding.
            image = box
            let hasPadding = number("padding_left") > 0 || number("padding_top") > 0
                || number("padding_right") > 0 || number("padding_bottom") > 0
            covers = (fit == "cover" || fit == "fill") && !hasPadding && (kernelContentBox == nil || number("border_width") > 0)
        }
        return FlightImagePlacement(image: image, clip: content, coversBox: covers).fraction(in: box)
    }

    /// Resolved per-corner elliptical radii `[tl, tr, br, bl]` in `box`.
    package func flightCornerRadii(in box: CGRect) -> FlightCornerRadii {
        FlightCornerRadii(sizes: cornerSizes(in: box))
    }

    /// Resting `corner-shape` (or `nil` for standard circular/elliptical CSS `round`).
    package var flightCornerShape: CornerShape? {
        CornerShape(style["corner_shape"])
    }

    /// Resting photo-edge appearance: corners and solid fill move onto `imageLayer` only when the
    /// fitted photo covers its padding box (a letterboxed `contain` image keeps square photo edges).
    package func flightPhotoEdge(placement: FlightImagePlacement, in box: CGRect) -> FlightPhotoEdge {
        guard placement.coversBox else { return .none }
        let content = contentBox(in: box)
        let outer = cornerSizes(in: box)
        let sizes = content == box ? outer : BorderPaint.contentRadii(outer, outer: box, inner: content)
        return FlightPhotoEdge(radii: FlightCornerRadii(sizes: sizes), fill: visibleBackgroundFill)
    }

    /// Whether an active image flight owns this view's outer corner mask (so `applyBoxMask` leaves it intact).
    package var flightOwnsBoxMask: Bool {
        flightLook != nil && flightLook?.scale == nil && kind == "image"
            && style["clip_path"] == nil && style["mask_image"] == nil && !hasBoxFilter
    }

    /// The per-corner outline path when `radii` + `shape` cannot be represented by `CALayer.cornerRadius`
    /// + `maskedCorners` (elliptical corners, unequal positive corners, oversized radii, or non-Apple shapes).
    func flightCornerOutline(for radii: FlightCornerRadii, shape: CornerShape?, in size: CGSize) -> CGPath? {
        guard !radii.isZero, size.width > 0, size.height > 0 else { return nil }
        let local = CGRect(origin: .zero, size: size)
        let maxHalf = min(local.width, local.height) / 2 + 0.01
        if let uniform = radii.uniformRadius, uniform > 0, uniform <= maxHalf,
           shape == nil || shape?.isAppleContinuous == true {
            return nil
        }
        return BorderPaint.roundedRect(local, BorderPaint.reduced(radii.sizes, in: local), shape: shape)
    }

    /// Apply interpolated per-corner radii and shape to `target`. When `replaceShapeMask` is false
    /// (`clip-path`, `mask-image`, or `hasBoxFilter`), leaves `target.mask` to `applyBoxMask()` /
    /// `resolvedClipMask()` so the interpolated corner outline composes with the authored mask.
    package func applyFlightCorners(_ radii: FlightCornerRadii, shape: CornerShape?, to target: CALayer,
                                    clipWhenZero: Bool = false, replaceShapeMask: Bool = false) {
        if !replaceShapeMask { clearFlightCornerMask(from: target) }
        if radii.isZero {
            if replaceShapeMask, target.mask != nil { target.mask = nil }
            target.cornerRadius = 0
            target.maskedCorners = Self.allFlightCorners
            target.masksToBounds = clipWhenZero
            return
        }
        if let outline = flightCornerOutline(for: radii, shape: shape, in: target.bounds.size) {
            if replaceShapeMask {
                let local = CGRect(origin: .zero, size: target.bounds.size)
                let mask = (target.mask as? FlightCornerMaskLayer) ?? FlightCornerMaskLayer()
                mask.frame = local
                mask.path = outline
                mask.fillColor = CGColor(gray: 1, alpha: 1)
                if target.mask !== mask { target.mask = mask }
            }
            target.cornerRadius = 0
            target.maskedCorners = Self.allFlightCorners
            target.masksToBounds = true
            return
        }
        if replaceShapeMask, target.mask != nil { target.mask = nil }
        target.cornerRadius = radii.uniformRadius ?? 0
        target.cornerCurve = shape?.isAppleContinuous == true ? .continuous : .circular
        target.maskedCorners = radii.cornerMask
        target.masksToBounds = true
    }

    /// Apply interpolated outer box corners for an active image flight, composing with `applyBoxMask()`
    /// whenever an authored `clip-path`, `mask-image`, or box filter shares ownership of `layer.mask`.
    private func applyFlightBoxCorners(_ look: FlightLook) {
        let target: CALayer? = layer
        guard let target else { return }
        let owns = flightOwnsBoxMask
        applyFlightCorners(look.boxRadii, shape: look.cornerShape, to: target, clipWhenZero: true, replaceShapeMask: owns)
        if !owns { applyBoxMask() }
    }

    package func clearFlightCornerMask(from target: CALayer?) {
        if target?.mask is FlightCornerMaskLayer { target?.mask = nil }
    }

    /// Restore a landed view's corner mask, fill suppression, box layer, gradient, and authored clip mask.
    package func restoreFlightBox() {
        let target: CALayer? = layer
        clearFlightCornerMask(from: target)
        target?.maskedCorners = Self.allFlightCorners
        syncBoxFillVisibility()
        applyBoxLayer()
        applyGradientLayer()
        applyBoxMask()
    }

    /// Where a flying image is drawn in its shown box at `progress`: moves in points from A's
    /// drawn rectangle to B's.
    package static func interpolateFlightRect(from: CGSize, fit start: CGRect, to: CGSize, fit end: CGRect, progress p: CGFloat) -> CGRect {
        func mix(_ a: CGFloat, _ b: CGFloat) -> CGFloat { a + (b - a) * p }
        return CGRect(x: mix(start.minX * from.width, end.minX * to.width),
                      y: mix(start.minY * from.height, end.minY * to.height),
                      width: mix(start.width * from.width, end.width * to.width),
                      height: mix(start.height * from.height, end.height * to.height))
    }

    private static func blendFill(from: CGColor?, to: CGColor?, progress: CGFloat) -> CGColor? {
        guard from != nil || to != nil else { return nil }
        let p = max(0, min(1, progress))
        if let from, to == nil {
            if p >= 1 { return nil }
            return p <= 0 ? from : from.copy(alpha: from.alpha * (1 - p))
        }
        if let to, from == nil {
            if p <= 0 { return nil }
            return p >= 1 ? to : to.copy(alpha: to.alpha * p)
        }
        guard let from, let to else { return nil }
        if p <= 0 { return from }
        if p >= 1 { return to }
        guard let srgb = CGColorSpace(name: CGColorSpace.sRGB),
              let a = from.converted(to: srgb, intent: .defaultIntent, options: nil)?.components, a.count == 4,
              let b = to.converted(to: srgb, intent: .defaultIntent, options: nil)?.components, b.count == 4 else {
            return p < 0.5 ? from : to
        }
        return CGColor(colorSpace: srgb, components: [
            a[0] + (b[0] - a[0]) * p, a[1] + (b[1] - a[1]) * p,
            a[2] + (b[2] - a[2]) * p, a[3] + (b[3] - a[3]) * p,
        ])
    }

    /// Whether this image visibly paints a box matte (background fill, animated background, or gradient)
    /// outside its fitted pixels — e.g. an intentional frame around a `contain` or padded image.
    private func hasImageBoxMatte(placement: FlightImagePlacement) -> Bool {
        guard !placement.coversBox else { return false }
        let hasFill = visibleBackgroundFill != nil
        let hasAnimatedFill = presenter?.boxAnimations.hasBackgroundColorAnimation(id) == true
        let hasGradient = style["background_image"] != nil
        return hasFill || hasAnimatedFill || hasGradient
    }

    /// Whether `applyImageLayer` will render a bitmap sublayer for this flying node.
    package func canFlyOnImageLayer(stand: (any ImageLease)?) -> Bool {
        #if os(iOS) || os(tvOS)
        let symbol = hasSymbol
        #else
        let symbol = hasSymbolLeaf
        #endif
        return kind == "image" && !cssVisibilityHidden && !symbol
            && style["image_rendering"]?.string != "pixelated"
            && style["tint_color"] == nil
            && (raster?.image ?? stand?.image) != nil
    }

    package func presentFlightImage(_ look: FlightLook, start: FlightImagePlacement?, natural: CGSize, stand: (any ImageLease)?,
                                    fromSize: CGSize, toSize: CGSize, shownSize: CGSize, slotBounds: CGRect,
                                    fromBoxRadii: FlightCornerRadii, fromCornerShape: CornerShape?,
                                    fromEdge: FlightPhotoEdge, fromHidingBoxFill: Bool, progress p: CGFloat) {
        let toBox = CGRect(origin: .zero, size: toSize)
        let end = flightImagePlacement(natural: natural, in: slotBounds)
        let startP = start ?? end
        let imgRect = Self.interpolateFlightRect(from: fromSize, fit: startP.image, to: toSize, fit: end.image, progress: p)
        let clipRect = Self.interpolateFlightRect(from: fromSize, fit: startP.clip, to: toSize, fit: end.clip, progress: p)
        let coversNow = (p <= 0 && startP.coversBox) || (p >= 1 && end.coversBox)
            || (startP.coversBox && end.coversBox)
            || FlightImagePlacement.rectCovers(image: imgRect, clip: clipRect, box: CGRect(origin: .zero, size: shownSize))
        let toBoxRadii = flightCornerRadii(in: toBox)
        let boxRadii = FlightCornerRadii.mix(fromBoxRadii, toBoxRadii, progress: p)
        let cornerShape = CornerShape.mix(fromCornerShape, flightCornerShape, progress: p)
        let canFly = canFlyOnImageLayer(stand: stand)
        let matte = hasImageBoxMatte(placement: end)
        let toEdge = flightPhotoEdge(placement: end, in: toBox)
        let hideFill = canFly && !matte && (!startP.coversBox || !end.coversBox || fromHidingBoxFill)
        let photoRadii = canFly ? FlightCornerRadii.mix(fromEdge.radii, toEdge.radii, progress: p) : .zero
        let photoFill = hideFill ? Self.blendFill(from: fromEdge.fill, to: toEdge.fill, progress: p) : nil
        let fillChanged = look.hideBoxFill != hideFill
        look.image = imgRect
        look.contentClip = clipRect
        look.stand = stand
        look.boxRadii = boxRadii
        look.cornerShape = cornerShape
        look.imageEdge = FlightPhotoEdge(radii: photoRadii, fill: photoFill)
        look.coversBox = coversNow
        look.hideBoxFill = hideFill
        applyFlightBoxCorners(look)
        if fillChanged {
            syncBoxFillVisibility()
            applyBoxLayer()
            applyGradientLayer()
            #if os(macOS)
            needsDisplay = true
            #else
            setNeedsDisplay()
            #endif
        }
        applyImageLayer()
    }
}
