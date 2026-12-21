import UIKit

final class SceneButton: SceneButtonBase {
  weak var host: SessionView?
  var slop = UIEdgeInsets.zero
  #if IMAGES
    var symbolImage: UIImage?
    var symbolKey: AnyHashable?
    var symbolTint: UIColor?
    var symbolConfig: UIImage.SymbolConfiguration?
  #endif
  var faceSignature: ButtonFaceSignature?
  override func tintColorDidChange() {
    super.tintColorDidChange()
    if configuration != nil { setNeedsUpdateConfiguration() }
  }
  override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
    bounds.inset(by: slop).contains(point)
  }
}

extension SessionView {
  func resetRecycledButton(_ view: UIView) {
    guard let button = view as? SceneButton else { return }
    button.slop = .zero
    #if IMAGES
      button.symbolImage = nil
      button.symbolKey = nil
      button.symbolTint = nil
      button.symbolConfig = nil
    #endif
    button.faceSignature = nil
    button.resetSceneConfiguration()
  }

  func refreshButtonAppearance() {
    for (id, view) in views where view is SceneButton { controlFace(id) }
  }

  func buttonFace(
    _ id: UInt32, symbolUpdate: ((Snapshot, inout [UInt32], SceneButton) -> Bool)? = nil
  ) {
    guard let snapshot = snapshot, let button = views[id] as? SceneButton else { return }
    var ids = snapshot.subtree([id])
    // Resolve the symbol before the title so the two fonts stay independent.
    _ = symbolUpdate?(snapshot, &ids, button)
    let slop: ExactSceneSlop? = snapshot.row(id, .slop)
    button.slop = slop.map { negatedEdgeInsets($0.top, $0.left, $0.bottom, $0.right) } ?? .zero
    let (node, face) = (snapshot.node(id), sceneButtonFace(snapshot, id))
    let (style, size) = (face?.style ?? 0, face?.controlSize ?? 0)
    let caption = snapshot.buttonCaption(ids)
    let (title, titleNode) = (caption.first != nil ? caption.title : nil, caption.first ?? id)
    let explicitFont = snapshot.font(titleNode) != nil ? platformFont(titleNode) : nil
    let ink = snapshot.buttonTitleInk(caption.first, button: id)
    let inkKey = ink.map { (UInt64($0.light) << 32) | UInt64($0.dark) }
    #if VISUAL_STYLE
      let disabledStyled =
        (node?.flags ?? 0) & SceneFlag.disabled != 0
        && (snapshot.row(id, .effect) as ExactSceneEffect?)?.disabled_styled == 1
    #else
      let disabledStyled = false
    #endif
    #if ACCESSIBILITY
      let role = snapshot.role(id)
      let isSelected = (role.access?.traits ?? role.traits(for: SceneKind.button.rawValue))
        .union(stateTraits(accessState(id))).contains(.selected)
    #else
      let isSelected = button.isSelected
    #endif
    let isRtl = (node?.flags ?? 0) & SceneFlag.layoutRtl != 0
    #if IMAGES
      let rawImage = button.symbolImage ?? button.image(for: .normal)
      let imageKey =
        button.symbolKey.map(ButtonImageKey.scene)
        ?? .direct(rawImage, button.symbolConfig)
      let hasSymbolTint = button.symbolTint != nil
    #else
      let (imageKey, hasSymbolTint) = (ButtonImageKey.none, false)
    #endif
    let traits = traitCollection
    #if TEXT_STYLES
      let textRow = textStyle(titleNode)
      let signature = ButtonFaceSignature(
        face: face, disabledStyled: disabledStyled, isSelected: isSelected, isRtl: isRtl,
        title: title, titleFont: explicitFont, titleInk: inkKey,
        contentSizeCategory: traits.preferredContentSizeCategory,
        legibilityWeight: traits.legibilityWeight, image: imageKey, textStyle: textRow)
    #else
      let signature = ButtonFaceSignature(
        face: face, disabledStyled: disabledStyled, isSelected: isSelected, isRtl: isRtl,
        title: title, titleFont: explicitFont, titleInk: inkKey,
        contentSizeCategory: traits.preferredContentSizeCategory,
        legibilityWeight: traits.legibilityWeight, image: imageKey)
    #endif
    if button.configuration != nil, button.faceSignature == signature { return }
    button.faceSignature = signature
    var config = buttonConfiguration(style: style, size: size)
    applyButtonFaceOverrides(&config, on: button, face: face, isRtl: isRtl)
    if let title { config.title = title }
    let isGlassStyle = (9...12).contains(style)
    #if IMAGES
      applyButtonImage(
        &config, rawImage: rawImage, symbolTint: button.symbolTint,
        symbolConfig: button.symbolConfig, isGlassStyle: isGlassStyle)
    #endif
    #if TEXT_STYLES
      applyButtonTitleTextStyle(
        &config, explicitFont: explicitFont, textRow: textRow, traits: traits,
        familyFont: { platformFont(titleNode) },
        styledFont: { [weak self] base in self?.styledFont(titleNode, base) ?? base })
    #else
      applyButtonTitleAttributes(
        &config, explicitFont: explicitFont, hasFontDelta: false, deco: 0, kern: 0,
        fallbackFont: UIFont.preferredFont(forTextStyle: .body, compatibleWith: traits),
        customFamilyFont: nil, styledFont: nil)
    #endif
    if let ink {
      config.baseForegroundColor = packedControlColour(ink.light, ink.dark)
    }
    if let tint = face?.tintPair {
      config.baseBackgroundColor = packedControlColour(tint.light, tint.dark)
    }
    #if VISUAL_STYLE
      if disabledStyled {
        applyDisabledButtonStyle(
          &config, on: button, style: style, isSelected: isSelected, isGlassStyle: isGlassStyle,
          hasSymbolTint: hasSymbolTint)
      }
    #endif
    button.applySceneConfiguration(config)
    invalidateHatchFace(self, id)
  }
}

@inline(__always) private func sceneButtonFace<T>(_: T, _: UInt32) -> ButtonFaceOverride? { nil }
@MainActor @inline(__always) private func invalidateHatchFace<T: UIView>(_: T, _: UInt32) {}
