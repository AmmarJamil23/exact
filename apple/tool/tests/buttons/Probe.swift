import UIKit

@MainActor
struct Probe {
  let owner: UIViewController
  private static var captures = 0
  static func didCapture() {
    precondition(Thread.isMainThread)
    Self.captures += 1
  }

  // Do not share the production configuration factory with the oracle.
  func reference(_ face: ButtonFace) -> UIButton.Configuration {
    var config: UIButton.Configuration
    switch face.style {
    case 1: config = .plain()
    case 6: config = .bordered()
    case 8: config = .borderedProminent()
    case 9: config = .glass()
    case 10: config = .prominentGlass()
    case 11: config = .clearGlass()
    case 12: config = .prominentClearGlass()
    default: fatalError("unexpected style")
    }
    config.titleLineBreakMode = .byWordWrapping
    switch face.size {
    case 1: config.buttonSize = .small
    case 2: config.buttonSize = .medium
    case 3: config.buttonSize = .large
    default: fatalError("unexpected size")
    }
    return config
  }

  typealias Answer = (size: CGSize, baseline: CGFloat)

  func worker(
    _ snapshot: ButtonSnapshot, _ face: ButtonFace, _ text: String,
    _ symbol: CGSize, _ width: CGFloat
  ) async -> Answer {
    await withCheckedContinuation { result in
      DispatchQueue.global(qos: .userInitiated).async {
        precondition(!Thread.isMainThread)
        let answer = snapshot.measure(face, title: text, symbol: symbol, width: Int32(width * 64))!
        result.resume(returning: answer)
      }
    }
  }

  func run() async {
    let toggle = UIButton(type: .system)
    toggle.setTitle("Indicators automatic", for: .normal)
    var face = UIButton.Configuration.bordered()
    face.title = "Indicators automatic"
    toggle.applySceneConfiguration(face)
    toggle.layoutIfNeeded()
    toggle.isHighlighted = true
    toggle.layoutIfNeeded()
    face = .filled()
    face.title = "Indicators fixed"
    toggle.applySceneConfiguration(face)
    toggle.layoutIfNeeded()
    toggle.isHighlighted = false
    toggle.layoutIfNeeded()
    precondition(toggle.titleLabel?.text == "Indicators fixed", "stale title after a tap")

    checkButtonStartup()
    let container = owner.view!
    let scale = container.traitCollection.displayScale
    let faces = Set(
      [UInt32(1), 6, 8, 9, 10, 11, 12].flatMap { style in
        [UInt32(1), 2, 3].map { ButtonFace(style: style, size: $0) }
      })
    let captions = [
      ("", false), ("Go", false), ("Save a copy of the changes to this project", false), ("", true),
      ("Save", true), ("Done", false), ("العربية", false), ("שָׁלוֹם", false), ("👩🏽‍💻", false),
      ("مرحبا بكم في هذا التطبيق الجديد والرائع جدا اليوم", false),
      ("שָׁלוֹם עֲלֵיכֶם חֲבֵרִים יְקָרִים מְאֹד", false),
      ("สวัสดีครับ", false), ("नमस्ते दुनिया", false), ("안녕하세요", false),
      ("שלום", false), ("á", false), ("a\u{0301}", false), ("Save العربية", true),
      ("Save العربية", false), ("こんにちは世界のみなさん今日は", false), ("Add a little", false),
    ]
    var checks = 0
    var failures = 0
    var fontSizes: [CGFloat] = []
    var maxError: CGFloat = 0
    for category in [UIContentSizeCategory.large, .accessibilityExtraLarge] {
      container.traitOverrides.preferredContentSizeCategory = category
      container.updateTraitsIfNeeded()
      let traits = container.traitCollection
      let body = UIFont.preferredFont(forTextStyle: .body, compatibleWith: traits)
      let symbolFont = UIImage.SymbolConfiguration(font: body)
      let symbol = UIImage(systemName: "star.fill", withConfiguration: symbolFont)!
      let before = Self.captures
      let parts = captions.flatMap { $0.0.components(separatedBy: " ") }.filter { !$0.isEmpty }
      let titles = Dictionary(uniqueKeysWithValues: faces.map { ($0, parts) })
      let snapshot = ButtonSnapshot(faces: titles, traits: traits, symbols: ["star": symbol])!
      precondition(Self.captures == before + faces.count)
      precondition(
        ButtonSnapshot(faces: [ButtonFace(style: 4, size: 2): []], traits: traits) == nil)
      precondition(
        snapshot.measure(ButtonFace(style: 1, size: 1), title: "Unknown", symbol: .zero, width: -1)
          == nil)
      for face in faces {
        for (text, image) in captions {
          let dimensions = image ? symbol.size : .zero
          let natural = await worker(snapshot, face, text, dimensions, -1)
          let minimum = await worker(snapshot, face, text, dimensions, 0)
          precondition(minimum.size.width <= natural.size.width + 1 / scale)
          for width: CGFloat in [70, 80, 88.5, 89, 89.5, 112, 115, 148, 320] {
            let first = await worker(snapshot, face, text, dimensions, width)
            func check(_ part: String, _ actual: CGFloat, _ wanted: CGFloat) {
              let error = abs(actual - wanted) * scale
              precondition(error.isFinite)
              maxError = max(maxError, error)
              if error <= 1.000001 { return }
              if failures < 8 {
                print(
                  "\(category.rawValue) \(face) \(text) image=\(image) width=\(width)"
                    + " \(part) \(actual) vs \(wanted)")
              }
              failures += 1
            }
            let oracle = UIButton(type: .system)
            var config = reference(face)
            config.titleTextAttributesTransformer = UIConfigurationTextAttributesTransformer {
              incoming in
              var out = incoming
              out.font = body
              return out
            }
            config.title = text.isEmpty ? nil : text
            config.image = image ? symbol : nil
            config.preferredSymbolConfigurationForImage = symbolFont
            oracle.configuration = config
            container.addSubview(oracle)
            let unconstrained = oracle.sizeThatFits(CGSize(width: 4096, height: 4096))
            check("natural width", natural.size.width, unconstrained.width)
            check("natural height", natural.size.height, unconstrained.height)
            let fit = oracle.sizeThatFits(CGSize(width: width, height: 4096))
            let expected = CGRect(x: 0, y: 0, width: min(width, fit.width), height: fit.height)
            oracle.frame = expected
            oracle.layoutIfNeeded()
            func baseline(_ button: UIButton) -> CGFloat {
              if text.isEmpty { return button.bounds.height }
              let label = button.titleLabel!
              return label.convert(CGPoint.zero, to: button).y + label.font.ascender
            }
            if face == ButtonFace(style: 1, size: 2) && text == "Go" && width == 320 {
              fontSizes.append(oracle.titleLabel!.font.pointSize)
            }
            let mounted = UIButton(type: .system)
            var visible = buttonConfiguration(style: face.style, size: face.size, traits: traits)
            visible.title = config.title
            visible.image = config.image
            visible.preferredSymbolConfigurationForImage = symbolFont
            // An authored accent changes the face's color, never its size.
            visible.baseBackgroundColor = .systemPink
            mounted.configuration = visible
            mounted.frame = CGRect(
              x: 0, y: 0, width: min(width, first.size.width), height: first.size.height)
            container.addSubview(mounted)
            container.layoutIfNeeded()
            mounted.layoutIfNeeded()
            precondition(oracle.window?.isKeyWindow == true && mounted.window === oracle.window)
            precondition(oracle.window?.windowScene?.activationState == .foregroundActive)
            precondition(oracle.traitCollection.preferredContentSizeCategory == category)
            precondition(mounted.traitCollection.preferredContentSizeCategory == category)
            check("left", mounted.frame.minX, expected.minX)
            check("right", mounted.frame.maxX, expected.maxX)
            check("top", mounted.frame.minY, expected.minY)
            check("bottom", mounted.frame.maxY, expected.maxY)
            check("baseline", first.baseline, baseline(oracle))
            check("mounted baseline", baseline(mounted), baseline(oracle))
            let warm = await worker(snapshot, face, text, dimensions, width)
            precondition(Self.captures == before + faces.count, "warm capture")
            mounted.setNeedsLayout()
            mounted.layoutIfNeeded()
            let mountedFit = mounted.sizeThatFits(CGSize(width: width, height: 4096))
            precondition(warm == first, "warm measurement changed")
            check("final width", mounted.bounds.width, min(width, mountedFit.width))
            check("final height", mounted.bounds.height, mountedFit.height)
            oracle.removeFromSuperview()
            mounted.removeFromSuperview()
            checks += 1
          }
        }
      }
    }
    precondition(fontSizes.count == 2 && fontSizes[1] > fontSizes[0], "text scale did not change")
    print("scale=\(scale) maxErrorPixels=\(maxError) failures=\(failures)")
    if failures > 0 { return }
    print("BUTTON_METRICS_PASSED \(checks)")
  }
}
