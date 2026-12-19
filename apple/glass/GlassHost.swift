import ObjectiveC
import UIKit

@inline(__always) private func measuredButton<T: UIView>(_: T, _: UInt32, _: UInt32) -> Bool {
  false
}

// The two glass materials occupy slots 21 and 22 of the material table.
private func isGlassMaterial(_ material: UInt32) -> Bool {
  material == 21 || material == 22
}

@MainActor
func barHasGlass(_ host: SessionView, _ id: UInt32) -> Bool {
  guard let row: ExactSceneMaterial = host.snapshot?.row(id, .material) else { return false }
  return isGlassMaterial(row.material)
}

private final class GlassHostAssocKey {
  static let token = GlassHostAssocKey()
}

// The mask path still limits hits. Each press extends the visible area near its own edges.
private final class GlassRoom: CALayer {}

@MainActor func hasGlassRoom(_ scroll: SceneScroll?) -> Bool {
  guard let scroll, let mask = scroll.layer.mask, mask.sublayers?.first is GlassRoom else {
    return false
  }
  // A pan or resize invalidates the opening in viewport coordinates.
  if mask.frame == scroll.bounds { return true }
  mask.sublayers = nil
  return false
}

private final class GlassPress: UIGestureRecognizer {
  private weak var scroll: SceneScroll?
  private weak var room: GlassRoom?
  weak var target: SceneControl?

  // UIKit animates glass only for touches in its subtree. Keep authored children
  // in front and let the original control own the action and accessibility.
  func install(on view: UIView, behindChildrenIn content: UIView) {
    cancelsTouchesInView = false
    delaysTouchesEnded = false
    view.addGestureRecognizer(self)
    guard let control = view as? SceneControl else { return }
    let button = SceneControl(frame: content.bounds)
    button.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    button.isAccessibilityElement = false
    button.addAction(
      UIAction { [weak control] _ in
        guard let control, control.isEnabled else { return }
        control.sendActions(for: .touchUpInside)
      }, for: .touchUpInside)
    content.insertSubview(button, at: 0)
    target = button
  }

  override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
    super.touchesBegan(touches, with: event)
    guard room?.superlayer == nil, let view,
      let scroll = sequence(first: view, next: \.superview).dropFirst().first(where: {
        $0 is SceneScroll
      }) as? SceneScroll, let host = scroll.host,
      scroll.clipsToBounds || hasGlassRoom(scroll)
    else { return }
    let rect = scroll.convert(view.bounds, from: view).offsetBy(
      dx: -scroll.bounds.minX, dy: -scroll.bounds.minY)
    let current = scroll.layer.mask as? CAShapeLayer
    let port = current?.path?.boundingBoxOfPath ?? CGRect(origin: .zero, size: scroll.bounds.size)
    let expanded = rect.insetBy(dx: -8, dy: -8)
    guard port.contains(rect), !port.contains(expanded) else { return }
    let mask = current ?? CAShapeLayer()
    suppressLayerActions(mask)
    mask.frame = scroll.bounds
    let room = GlassRoom()
    suppressLayerActions(room)
    room.frame = expanded
    room.backgroundColor = UIColor.black.cgColor
    mask.addSublayer(room)
    if scroll.layer.mask !== mask { scroll.layer.mask = mask }
    (self.scroll, self.room) = (scroll, room)
    host.clip(UInt32(scroll.tag), scroll)
  }

  override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
    super.touchesEnded(touches, with: event)
    state = .failed
  }
  override func reset() {
    super.reset()
    releaseRoom()
  }

  func releaseRoom() {
    defer { room = nil }
    guard let scroll, let room, let mask = room.superlayer, mask === scroll.layer.mask else {
      return
    }
    room.removeFromSuperlayer()
    scroll.host?.clip(UInt32(scroll.tag), scroll)
  }
}

private final class GlassEffectView: UIVisualEffectView {
  override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
    let hit = super.hitTest(point, with: event)
    return (hit === self || hit === contentView) ? nil : hit
  }
}

// A text view scrolls and can move its subviews by the text inset during rotation.
// Only the backdrop follows the visible bounds.
@MainActor
func layoutTextMaterial(_ editor: UITextView) {
  if let effect = editor.subviews.first(where: { $0 is GlassEffectView }),
    effect.frame != editor.bounds
  {
    effect.frame = editor.bounds
  }
}

/// Opt-in UIKit materials and button styles (LLP 1053.000, LLP 1069.011).
@MainActor
final class GlassHost {
  private final class Entry {
    let effectView: UIVisualEffectView
    let isGroup: Bool
    var applied: ExactSceneMaterial?
    var press: GlassPress?

    @MainActor func removePress() {
      guard let press else { return }
      press.releaseRoom()
      press.target?.removeFromSuperview()
      press.view?.removeGestureRecognizer(press)
      self.press = nil
    }

    init(effectView: UIVisualEffectView, isGroup: Bool) {
      self.effectView = effectView
      self.isGroup = isGroup
    }
  }

  private var entries: [UInt32: Entry] = [:]
  private var styledButtons: Set<UInt32> = []

  private static func assocKey() -> UnsafeRawPointer {
    UnsafeRawPointer(Unmanaged.passUnretained(GlassHostAssocKey.token).toOpaque())
  }

  static func attached(to view: SessionView) -> GlassHost? {
    objc_getAssociatedObject(view, assocKey()) as? GlassHost
  }

  static func ensure(on view: SessionView) -> GlassHost {
    if let existing = attached(to: view) { return existing }
    let host = GlassHost()
    objc_setAssociatedObject(view, assocKey(), host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
    return host
  }

  static func detach(from view: SessionView) {
    guard let host = attached(to: view) else { return }
    for entry in host.entries.values {
      entry.removePress()
      entry.effectView.removeFromSuperview()
    }
    host.entries.removeAll()
    host.styledButtons.removeAll()
    objc_setAssociatedObject(view, assocKey(), nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  func mountTarget(for view: UIView) -> UIView {
    guard view.tag > 0, let entry = entries[UInt32(view.tag)],
      entry.effectView.superview === view
    else { return view }
    return entry.effectView.contentView
  }

  func sync(_ id: UInt32, on session: SessionView) {
    guard let snapshot = session.snapshot, let node = snapshot.node(id),
      let hostView = session.views[id]
    else {
      retire(id, on: session)
      return
    }
    guard var row: ExactSceneMaterial = snapshot.row(id, .material) else {
      retire(id, restoringTo: hostView, on: session)
      return
    }

    if let button = hostView as? UIButton, row.button_style != 0 {
      // Replace a live configuration directly so UIKit never sees a missing configuration.
      if entries[id] != nil { retire(id, restoringTo: hostView, on: session) }
      styledButtons.insert(id)
      applyButtonStyle(button, id: id, row: row, session: session)
      return
    }
    let isGroup = row.group != 0
    guard isGroup || row.material != 0 else {
      retire(id, restoringTo: hostView, on: session)
      return
    }

    clearButtonStyle(id, view: hostView)
    if row.interactive == 0 {
      let enabled = node.flags & (SceneFlag.pressable | SceneFlag.disabled) == SceneFlag.pressable
      row.interactive = enabled ? 2 : 1
    }

    let entry: Entry
    if let existing = entries[id], existing.isGroup == isGroup,
      existing.effectView.superview === hostView
    {
      entry = existing
      let effect = entry.effectView
      if effect.frame != hostView.bounds { effect.frame = hostView.bounds }
      if effect.contentView.tag != Int(id) { effect.contentView.tag = Int(id) }
      if !effect.isUserInteractionEnabled { effect.isUserInteractionEnabled = true }
    } else {
      if let old = entries.removeValue(forKey: id) {
        old.removePress()
        reparentChildren(from: old.effectView.contentView, to: hostView)
        old.effectView.removeFromSuperview()
      }
      let ev = GlassEffectView(effect: nil)
      ev.autoresizingMask = [.flexibleWidth, .flexibleHeight]
      ev.frame = hostView.bounds
      ev.contentView.tag = Int(id)
      ev.isUserInteractionEnabled = true
      // A group lets its children overflow unless the box clips them.
      ev.clipsToBounds = !isGroup
      // Only scene children belong inside the effect. UIKit owns the editor's
      // scrolling text, selection and cursor.
      hostView.insertSubview(ev, at: 0)
      entry = Entry(effectView: ev, isGroup: isGroup)
      entries[id] = entry
      remountSceneChildren(of: id, on: session)
    }

    let old = entry.applied
    if old?.material != row.material || old?.group != row.group
      || old?.group_spacing != row.group_spacing || old?.interactive != row.interactive
      || old?.tinted != row.tinted || old?.tint_light != row.tint_light
      || old?.tint_dark != row.tint_dark
    {
      entry.applied = row
      applyEffect(to: entry.effectView, row)
      if #available(iOS 26, *), !isGroup, isGlassMaterial(row.material), row.interactive == 2 {
        if entry.press == nil {
          let press = GlassPress(target: nil, action: nil)
          press.install(on: hostView, behindChildrenIn: entry.effectView.contentView)
          entry.press = press
        }
      } else {
        entry.removePress()
      }
    }

    let corners = session.layers[id] ?? (hostView.layer.cornerRadius > 0 ? hostView.layer : nil)
    clipCorners(id, from: corners)
  }

  func clipCorners(_ id: UInt32, from paintLayer: CALayer?) {
    guard let entry = entries[id] else { return }
    let ev = entry.effectView
    if let m = paintLayer?.mask as? CAShapeLayer, let p = m.path {
      let c = (ev.layer.mask as? CAShapeLayer) ?? CAShapeLayer()
      (c.frame, c.contentsScale, c.path) = (m.frame, m.contentsScale, p)
      if ev.layer.mask !== c { ev.layer.mask = c }
      if ev.layer.cornerRadius != 0 { ev.layer.cornerRadius = 0 }
      ev.clipsToBounds = true
    } else if let l = paintLayer, l.cornerRadius > 0 {
      if ev.layer.mask != nil { ev.layer.mask = nil }
      if ev.layer.cornerRadius != l.cornerRadius { ev.layer.cornerRadius = l.cornerRadius }
      if ev.layer.cornerCurve != l.cornerCurve { ev.layer.cornerCurve = l.cornerCurve }
      if ev.layer.maskedCorners != l.maskedCorners { ev.layer.maskedCorners = l.maskedCorners }
      ev.clipsToBounds = true
    } else {
      if ev.layer.mask != nil { ev.layer.mask = nil }
      if ev.layer.cornerRadius != 0 { ev.layer.cornerRadius = 0 }
      ev.clipsToBounds = !entry.isGroup
    }
  }

  func retire(
    _ id: UInt32, restoringTo parent: UIView? = nil, on session: SessionView? = nil,
    removingNode: Bool = false, keepingDisplay: Bool = false
  ) {
    let removed = entries.removeValue(forKey: id)
    removed?.removePress()
    clearButtonStyle(id, view: keepingDisplay ? nil : parent)
    guard !keepingDisplay, let entry = removed else { return }
    if !removingNode, let parent = parent ?? entry.effectView.superview {
      reparentChildren(from: entry.effectView.contentView, to: parent)
    }
    entry.effectView.removeFromSuperview()
    if !removingNode, let session {
      remountSceneChildren(of: id, on: session)
    }
  }

  func refreshAppearance(on session: SessionView) {
    for id in entries.keys { sync(id, on: session) }
    refreshButtons(on: session)
  }

  func refreshButtons(on session: SessionView) {
    for id in styledButtons { sync(id, on: session) }
  }

  func clearButtonStyle(_ id: UInt32, view: UIView?) {
    guard styledButtons.remove(id) != nil, let button = view as? UIButton else { return }
    button.configurationUpdateHandler = nil
    button.configuration = nil
  }

  private func reparentChildren(from source: UIView, to target: UIView) {
    for child in source.subviews {
      target.addSubview(child)
    }
  }

  /// Remount direct scene children (including standalone `CALayer` paint nodes) through
  /// `SessionView.mount` whenever a node enters or leaves a `UIVisualEffectView.contentView`.
  private func remountSceneChildren(of id: UInt32, on session: SessionView) {
    guard let snapshot = session.snapshot else { return }
    var stack = Array(snapshot.children(id).reversed())
    while let cid = stack.popLast() {
      session.mount(cid, ordering: true, framing: true)
      if session.views[cid] == nil {
        stack.append(contentsOf: snapshot.children(cid).reversed())
      }
    }
  }

  private func applyEffect(to ev: UIVisualEffectView, _ row: ExactSceneMaterial) {
    ev.contentView.backgroundColor = nil
    if row.group != 0 {
      if #available(iOS 26.0, *) {
        let container = UIGlassContainerEffect()
        container.spacing = CGFloat(row.group_spacing)
        ev.effect = container
      } else {
        ev.effect = nil
      }
    } else if isGlassMaterial(row.material) {
      let material = row.material
      let tint = glassTint(row)
      if #available(iOS 26.0, *) {
        let glass = UIGlassEffect(style: material == 22 ? .clear : .regular)
        glass.isInteractive = row.interactive == 2
        glass.tintColor = tint
        ev.effect = glass
      } else {
        let fallbackStyle: UIBlurEffect.Style =
          material == 22 ? .systemUltraThinMaterial : .systemThinMaterial
        ev.effect = UIBlurEffect(style: fallbackStyle)
        ev.contentView.backgroundColor =
          tint
          ?? UIColor { traits in
            if traits.userInterfaceStyle == .dark {
              return UIColor(white: 0.15, alpha: material == 22 ? 0.15 : 0.32)
            }
            return UIColor(white: 1.0, alpha: material == 22 ? 0.18 : 0.42)
          }
      }
    } else {
      ev.effect = UIBlurEffect(style: blurStyle(for: row.material))
    }
  }

  private func blurStyle(for material: UInt32) -> UIBlurEffect.Style {
    switch material {
    case 1: return .systemUltraThinMaterial
    case 2, 24, 26, 27: return .systemThinMaterial
    case 3, 25, 35, 36: return .systemMaterial
    case 4, 29, 30, 32, 34: return .systemThickMaterial
    case 5, 23, 28, 33: return .systemChromeMaterial
    case 6: return .systemUltraThinMaterialLight
    case 7: return .systemThinMaterialLight
    case 8: return .systemMaterialLight
    case 9: return .systemThickMaterialLight
    case 10: return .systemChromeMaterialLight
    case 11: return .systemUltraThinMaterialDark
    case 12: return .systemThinMaterialDark
    case 13: return .systemMaterialDark
    case 14: return .systemThickMaterialDark
    case 15, 31: return .systemChromeMaterialDark
    case 16: return .regular
    case 17: return .prominent
    case 18: return .light
    case 19: return .extraLight
    case 20: return .dark
    default: return .systemMaterial
    }
  }

  private func applyButtonStyle(
    _ button: UIButton, id: UInt32, row: ExactSceneMaterial, session: SessionView
  ) {
    var config = buttonConfiguration(
      style: row.button_style, size: row.control_size, traits: session.traitCollection)
    button.tintAdjustmentMode = .automatic
    let measured = measuredButton(session, row.button_style, row.control_size)
    if let snapshot = session.snapshot {
      let ids = snapshot.subtree([id])
      let caption = snapshot.buttonCaption(ids)
      if caption.first != nil { config.title = caption.title }
      #if IMAGES
        config.image = button.image(for: .normal)
        config.preferredSymbolConfigurationForImage =
          measured
          ? UIImage.SymbolConfiguration(
            font: .preferredFont(forTextStyle: .body, compatibleWith: session.traitCollection))
          : button.preferredSymbolConfigurationForImage(in: .normal)
      #endif
      // UIKit can replace the title label while updating a configuration.
      // Resolve an authored title from the same snapshot as its symbol.
      if !measured, let titleNode = caption.first {
        let font = session.platformFont(titleNode)
        config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer {
          incoming in
          var out = incoming
          out.font = font
          return out
        }
      }
      if let ink = snapshot.buttonTitleInk(caption.first, button: id) {
        config.baseForegroundColor = dynamicColor(light: ink.light, dark: ink.dark)
      }
    }
    if let tint = glassTint(row) { config.baseBackgroundColor = tint }
    #if VISUAL_STYLE
      // Preserve an authored disabled appearance without enabling the control.
      if (session.snapshot?.node(id)?.flags ?? 0) & SceneFlag.disabled != 0,
        let effect: ExactSceneEffect = session.snapshot?.row(id, .effect),
        effect.disabled_styled == 1
      {
        // UIKit replaces a filled button's background on disable. Keep the button's
        // own filled style and pin its fill and contrasting foreground when authored.
        let keepFill = row.button_style == 4 || row.button_style == 8
        // A nil background color resolves against the view's current tint in UIKit.
        if keepFill { config.background.backgroundColor = config.baseBackgroundColor }
        if let foreground = config.baseForegroundColor {
          let title = config.titleTextAttributesTransformer
          config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer {
            incoming in
            var attributes = title?(incoming) ?? incoming
            attributes.foregroundColor = foreground
            return attributes
          }
          config.imageColorTransformer = UIConfigurationColorTransformer { _ in foreground }
        } else if keepFill {
          let fill = config.baseBackgroundColor
          let title = config.titleTextAttributesTransformer
          config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer {
            [weak button] incoming in
            var attributes = title?(incoming) ?? incoming
            attributes.foregroundColor = GlassHost.contrastingFilledForeground(
              fill: fill, button: button)
            return attributes
          }
          config.imageColorTransformer = UIConfigurationColorTransformer { [weak button] _ in
            GlassHost.contrastingFilledForeground(fill: fill, button: button)
          }
        }
      }
    #endif
    button.applySceneConfiguration(config)
    // A newly installed configuration also needs its state-dependent content
    // when the control state itself did not change.
    if button.configurationUpdateHandler != nil { button.setNeedsUpdateConfiguration() }
  }

  #if VISUAL_STYLE
    private static func linearizeSRGB(_ channel: CGFloat) -> CGFloat {
      let c = min(max(channel, 0), 1)
      return c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4)
    }

    private static func contrastingFilledForeground(fill: UIColor?, button: UIButton?) -> UIColor {
      let traits = button?.traitCollection ?? .current
      let base = (fill ?? button?.tintColor ?? .tintColor).resolvedColor(with: traits)
      var r: CGFloat = 0
      var g: CGFloat = 0
      var b: CGFloat = 0
      var a: CGFloat = 0
      // Relative luminance crossover where black contrast (L+0.05)/0.05 > white 1.05/(L+0.05).
      let crossover: CGFloat = 0.179128784747792
      if base.getRed(&r, green: &g, blue: &b, alpha: &a) {
        if a < 0.01 { return UIColor.label.resolvedColor(with: traits) }
        let lum =
          0.2126 * linearizeSRGB(r) + 0.7152 * linearizeSRGB(g) + 0.0722 * linearizeSRGB(b)
        return lum > crossover ? .black : .white
      }
      var w: CGFloat = 0
      if base.getWhite(&w, alpha: &a) {
        if a < 0.01 { return UIColor.label.resolvedColor(with: traits) }
        return linearizeSRGB(w) > crossover ? .black : .white
      }
      return .white
    }
  #endif

  private func glassTint(_ row: ExactSceneMaterial) -> UIColor? {
    guard row.tinted != 0, (row.tint_light | row.tint_dark) & 255 != 0 else { return nil }
    return dynamicColor(light: row.tint_light, dark: row.tint_dark)
  }

  private func dynamicColor(light: UInt32, dark: UInt32) -> UIColor {
    if light == dark { return Self.unpack(light) }
    return UIColor { Self.unpack($0.userInterfaceStyle == .dark ? dark : light) }
  }

  private static func unpack(_ packed: UInt32) -> UIColor {
    UIColor(
      red: CGFloat((packed >> 24) & 0xFF) / 255.0,
      green: CGFloat((packed >> 16) & 0xFF) / 255.0,
      blue: CGFloat((packed >> 8) & 0xFF) / 255.0,
      alpha: CGFloat(packed & 0xFF) / 255.0)
  }
}

extension SessionView {
  func syncMaterialFace(_ id: UInt32) {
    GlassHost.ensure(on: self).sync(id, on: self)
  }

  func materialMountTarget(for view: UIView) -> UIView {
    GlassHost.attached(to: self)?.mountTarget(for: view) ?? view
  }

  func clipMaterialCorners(_ id: UInt32, _ layer: CALayer?) {
    GlassHost.attached(to: self)?.clipCorners(id, from: layer)
  }

  func retireMaterialView(_ id: UInt32, _ view: UIView, keepingDisplay: Bool = false) {
    GlassHost.attached(to: self)?.retire(
      id, restoringTo: view, on: self, removingNode: true, keepingDisplay: keepingDisplay)
  }

  func resetRecycledMaterialView(_ id: UInt32, _ view: UIView) {
    if let scroll = view as? SceneScroll, hasGlassRoom(scroll) {
      scroll.layer.mask?.sublayers = nil
      clip(id, scroll)
    }
    GlassHost.attached(to: self)?.retire(id, restoringTo: view, on: self, removingNode: false)
  }

  func prepareButtonMaterial(_ id: UInt32) {
    guard let button = views[id] as? UIButton, !usesButtonMaterialStyle(self, id) else { return }
    GlassHost.attached(to: self)?.clearButtonStyle(id, view: button)
  }

  func refreshButtonFonts(_ previous: UITraitCollection?) {
    if previous?.preferredContentSizeCategory != traitCollection.preferredContentSizeCategory {
      GlassHost.attached(to: self)?.refreshButtons(on: self)
    }
  }

  func refreshMaterialAppearance() {
    GlassHost.attached(to: self)?.refreshAppearance(on: self)
  }

  func detachMaterialHost() {
    GlassHost.detach(from: self)
  }
}

@MainActor
func usesButtonMaterialStyle(_ session: SessionView, _ id: UInt32) -> Bool {
  (session.snapshot?.row(id, .material) as ExactSceneMaterial?)?.button_style ?? 0 != 0
}
