// @ref LLP 1047.001 D10 — shared-element flights (LLP 1013.000) are a family
// the composition selects (the roster's `flights`: a plan that binds
// `sharedElement`). The core reaches them only through what this file
// declares; without the family the presenter holds `NoFlights`, and nothing
// flies. `ExactFlights.install()` sets the slot. How a view shows while it flies (`FlightLook`), a
// flight's clip (`FlightClip`) and, on macOS, its slot (`FlightSlot`) are the
// core's: its image, grid, paint order and child order passes read them.
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Per-corner elliptical radii `[topLeft, topRight, bottomRight, bottomLeft]` interpolated across a flight.
package struct FlightCornerRadii: Equatable {
    package var topLeft: CGSize
    package var topRight: CGSize
    package var bottomRight: CGSize
    package var bottomLeft: CGSize

    package static let zero = Self(.zero, .zero, .zero, .zero)

    private static func clamp(_ s: CGSize) -> CGSize { CGSize(width: max(0, s.width), height: max(0, s.height)) }

    package init(_ tl: CGSize, _ tr: CGSize, _ br: CGSize, _ bl: CGSize) {
        topLeft = Self.clamp(tl); topRight = Self.clamp(tr)
        bottomRight = Self.clamp(br); bottomLeft = Self.clamp(bl)
    }

    package init(_ tl: CGFloat, _ tr: CGFloat, _ br: CGFloat, _ bl: CGFloat) {
        self.init(CGSize(width: tl, height: tl), CGSize(width: tr, height: tr),
                  CGSize(width: br, height: br), CGSize(width: bl, height: bl))
    }

    package init(repeating r: CGFloat) { self.init(r, r, r, r) }

    package init(sizes: [CGSize]) {
        self.init(sizes.count > 0 ? sizes[0] : .zero, sizes.count > 1 ? sizes[1] : .zero,
                  sizes.count > 2 ? sizes[2] : .zero, sizes.count > 3 ? sizes[3] : .zero)
    }

    package init(_ values: [CGFloat]) {
        self.init(values.count > 0 ? values[0] : 0, values.count > 1 ? values[1] : 0,
                  values.count > 2 ? values[2] : 0, values.count > 3 ? values[3] : 0)
    }

    package var sizes: [CGSize] { [topLeft, topRight, bottomRight, bottomLeft] }

    /// A scaled card's clip takes the horizontal radius at both ends, as `cornerRadii(in:)` does.
    package var clipRadius: CGFloat { max(topLeft.width, topRight.width, bottomRight.width, bottomLeft.width) }

    private var maxRadius: CGFloat {
        max(clipRadius, topLeft.height, topRight.height, bottomRight.height, bottomLeft.height)
    }

    package var isZero: Bool { maxRadius <= 0.001 }

    /// The shared circular corner radius when every corner is circular (`width == height`) and every
    /// positive corner has the same radius (so `CALayer.cornerRadius` + `maskedCorners` matches without
    /// a shape mask), or `nil` when any corner is elliptical or positive corners differ.
    package var uniformRadius: CGFloat? {
        let r = maxRadius
        guard r > 0.001 else { return 0 }
        let ok = sizes.allSatisfy { s in
            abs(s.width - s.height) < 0.01 && (max(s.width, s.height) <= 0.001 || abs(s.width - r) < 0.01)
        }
        return ok ? r : nil
    }

    /// Core Animation corner mask in y-down (`NodeView`) coordinates (matching iOS and flipped AppKit `NodeView`s,
    /// even before AppKit attaches a newly added backing layer and updates `contentsAreFlipped()`).
    package var cornerMask: CACornerMask {
        let masks: [CACornerMask] = [.layerMinXMinYCorner, .layerMaxXMinYCorner, .layerMaxXMaxYCorner, .layerMinXMaxYCorner]
        var out: CACornerMask = []
        for (s, mask) in zip(sizes, masks) where s.width > 0.001 || s.height > 0.001 {
            out.insert(mask)
        }
        return out
    }

    package static func mix(_ a: Self, _ b: Self, progress p: CGFloat) -> Self {
        func m(_ x: CGSize, _ y: CGSize) -> CGSize {
            CGSize(width: x.width + (y.width - x.width) * p, height: x.height + (y.height - x.height) * p)
        }
        return Self(m(a.topLeft, b.topLeft), m(a.topRight, b.topRight),
                    m(a.bottomRight, b.bottomRight), m(a.bottomLeft, b.bottomLeft))
    }
}

/// Photo-edge appearance (per-corner radii and inside-photo fill) carried across an image flight.
package struct FlightPhotoEdge {
    package var radii: FlightCornerRadii
    package var fill: CGColor?

    package static let none = Self(radii: .zero, fill: nil)

    package init(radii: FlightCornerRadii = .zero, fill: CGColor? = nil) {
        self.radii = radii; self.fill = fill
    }
}

/// A view keeps one reference to its flight. Lift allocates the geometry,
/// each frame updates it in place, and landing releases it.
package final class FlightLook {
    package var image: CGRect
    package var contentClip: CGRect?
    /// The leaver's decoded image, drawn while the arriver's own is still
    /// loading: a new node's raster lands a turn or more after the commit
    /// that hides the leaver, and a flight drawing nothing until then showed
    /// no photo at all for a frame or two on a device (LLP 1013.000 D4).
    package var stand: (any ImageLease)? = nil
    /// A view scaled whole in its clip (`FlightScale`): `applyTransform`
    /// keeps this scale while it flies, as a style (UIKit) or a layout
    /// (AppKit) would otherwise undo it.
    package var scale: CGFloat? = nil
    /// Outer box per-corner radii at the current progress (preserved across interruptions).
    package var boxRadii: FlightCornerRadii = .zero
    /// Interpolated `corner-shape` at the current progress (preserved across interruptions).
    package var cornerShape: CornerShape? = nil
    /// Photo-edge corner radii and inside-photo fill applied directly to `imageLayer`.
    package var imageEdge: FlightPhotoEdge = .none
    /// Whether the fitted image covers its padding box at the current flight progress (preserved across interruptions).
    package var coversBox: Bool = false
    /// Suppresses the box's background fill, gradient, and `backgroundColor` animations while flying so a
    /// loading placeholder on a `cover` end does not paint letterbox bars around a `contain` photo.
    package var hideBoxFill: Bool = false

    package init(image: CGRect, contentClip: CGRect? = nil, scale: CGFloat? = nil,
                 boxRadii: FlightCornerRadii = .zero, cornerShape: CornerShape? = nil,
                 imageEdge: FlightPhotoEdge = .none, coversBox: Bool = false) {
        self.image = image
        self.contentClip = contentClip
        self.scale = scale
        self.boxRadii = boxRadii
        self.cornerShape = cornerShape
        self.imageEdge = imageEdge
        self.coversBox = coversBox
    }
}

#if os(macOS)
/// A flight's clip: the shown box of a view flying scaled (D4.4), which
/// paint order ranks as the view it holds.
package final class FlightClip: NSView {
    package override var isFlipped: Bool { true }
    package override func hitTest(_ point: NSPoint) -> NSView? { nil }
}
/// A flying view's empty place in its parent, which child order keeps among
/// the nodes it orders.
package final class FlightSlot: NSView {
    package override var isFlipped: Bool { true }
    package override func hitTest(_ point: NSPoint) -> NSView? { nil }
}
#else
/// A flight's clip: the shown box of a view flying scaled (D4.4), which
/// paint order ranks as the view it holds.
package final class FlightClip: UIView {
    package override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? { nil }
}
#endif

#if os(iOS)
/// One custom route transition's flight lifecycle (`RouteTransitionIOS`):
/// `start` begins per-frame progress updates from the transition's probe;
/// `finish` lands crossing flights and rehomes still-running in-commit flights.
package struct RouteCrossing {
    package let start: () -> Void
    package let finish: (Bool) -> Void
    package init(start: @escaping () -> Void, finish: @escaping (Bool) -> Void) {
        self.start = start
        self.finish = finish
    }
}
#endif

/// What the core asks of a presenter's flights.
package protocol FlightHosting: AnyObject {
    var isEmpty: Bool { get }
    func begin(_ op: BatchOp)
    func land(_ id: UInt32)
    func present(_ id: UInt32, _ progress: CGFloat)
    func forget(_ id: UInt32)
    /// After the batch: lift new flights, show every flight at its progress.
    func batchApplied()
    func landInside(_ view: PlatformView)
    func reset()
    func isFlying(_ view: NodeView) -> Bool
    /// Whether `view` or any ancestor is currently in an active flight.
    func hasFlyingAncestor(_ view: PlatformView) -> Bool
    /// Each flight's slot placed on the pixel grid.
    func regridSlots()
    /// The slot a flying `view` lands in, while it flies.
    func slot(of view: NodeView) -> PlatformView?
    /// Flying nodes whose slots currently sit directly in `container`.
    func flyingChildren(in container: PlatformView) -> [NodeView]
    #if EXACT_AGENT
    /// Whether `view` is a flight's container or slot (the agent's
    /// inspection walk; a production build keeps no implementation of it).
    func owns(_ view: PlatformView) -> Bool
    #endif
    #if os(iOS) || os(tvOS)
    /// Update a flying view's target alpha after `presentOpacity` runs on it mid-flight.
    func presentOpacity(_ view: NodeView)
    #endif
    #if os(macOS)
    func frame(_ id: UInt32, _ frame: NSRect) -> Bool
    #else
    func frame(_ op: BatchOp) -> Bool
    #endif
    #if os(iOS)
    /// The leavers of a route change about to start, kept before a batch destroys the leaving route,
    /// for `cross` to fly.
    func hold(leaving: UIView, arriving: UIView, zoom: String?)
    /// A route change UIKit runs on `coordinator`, from the route `leaving` to the route `arriving`: the
    /// names both hold once fly alongside it (LLP 1013.004 D3). `zoom` is the `navigationSource` the
    /// change zooms by, which carries its own element. What flies is cut out of `picture`, a picture of the
    /// leaving route taken before. True when something flies.
    func cross(_ coordinator: UIViewControllerTransitionCoordinator, leaving: UIView, arriving: UIView, zoom: String?, picture: UIView?) -> Bool
    /// A route change driven by Exact's own `RouteTransition` (`::view-transition-new` / `::view-transition-old`):
    /// called once `arriving` is in `container` and laid out, lifting cross-route pairs and rehoming any
    /// in-commit flights above both routes, driven by `progress` in `[0, 1]`.
    func cross(in container: UIView, progress: @escaping () -> CGFloat, leaving: UIView, arriving: UIView, zoom: String?, picture: UIView?) -> RouteCrossing?
    /// Settle flights for an unanimated or cut route arrival: clear cross-route holds when `clearHolds`
    /// is true and move any active in-commit flights whose slot lives under `view` into its presentation root.
    func rehome(inside view: UIView, clearHolds: Bool)
    /// Drop held route-flight sources for `leaving` (when given) and any holds whose leaving route has left the window.
    func dropHolds(leaving: UIView?)
    #endif
}

/// No flights: nothing lifts, every frame lands where laid out.
package final class NoFlights: FlightHosting {
    package init() {}
    package var isEmpty: Bool { true }
    package func begin(_ op: BatchOp) {}
    package func land(_ id: UInt32) {}
    package func present(_ id: UInt32, _ progress: CGFloat) {}
    package func forget(_ id: UInt32) {}
    package func batchApplied() {}
    package func landInside(_ view: PlatformView) {}
    package func reset() {}
    package func isFlying(_ view: NodeView) -> Bool { false }
    package func hasFlyingAncestor(_ view: PlatformView) -> Bool { false }
    package func regridSlots() {}
    package func slot(of view: NodeView) -> PlatformView? { nil }
    package func flyingChildren(in container: PlatformView) -> [NodeView] { [] }
    package func owns(_ view: PlatformView) -> Bool { false }
    #if os(iOS) || os(tvOS)
    package func presentOpacity(_ view: NodeView) {}
    #endif
    #if os(macOS)
    package func frame(_ id: UInt32, _ frame: NSRect) -> Bool { false }
    #else
    package func frame(_ op: BatchOp) -> Bool { false }
    #endif
    #if os(iOS)
    package func hold(leaving: UIView, arriving: UIView, zoom: String?) {}
    package func cross(_ coordinator: UIViewControllerTransitionCoordinator, leaving: UIView, arriving: UIView, zoom: String?, picture: UIView?) -> Bool { false }
    package func cross(in container: UIView, progress: @escaping () -> CGFloat, leaving: UIView, arriving: UIView, zoom: String?, picture: UIView?) -> RouteCrossing? { nil }
    package func rehome(inside view: UIView, clearHolds: Bool) {}
    package func dropHolds(leaving: UIView?) {}
    #endif
}

/// The slots are set before any session is made, and read on the main thread.
package enum FlightLink {
    /// A presenter's flights.
    package static var make: ((Presenter) -> any FlightHosting)?
}
