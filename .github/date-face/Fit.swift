import UIKit

private func phase(_ message: String) {
  let line = Data((message + "\n").utf8)
  FileHandle.standardError.write(line)
  try! line.write(to: URL.documentsDirectory.appending(path: "phase.txt"), options: .atomic)
}

private func check(
  _ ok: Bool, _ why: String = "", function: String = #function, at line: UInt = #line
) {
  if !ok {
    phase("The probe stopped at \(function), line \(line). \(why)")
    exit(1)
  }
}

@MainActor enum Capture {
  enum Place: String, CaseIterable {
    case baseline, update, contextual, compatible, combined, parent, explicitSymbol, mounted
  }
  static var place = Place.baseline
  static weak var screen: UIView?
  static var sampled: Detached?
  static var icon: ImageFit?

  static func stage(_ view: UIButton) -> () -> Void {
    sampled = nil
    icon = nil
    let parent = place == .parent ? UIView() : nil
    if let parent {
      parent.traitOverrides.preferredContentSizeCategory =
        view.traitOverrides.preferredContentSizeCategory
      parent.traitOverrides.legibilityWeight = view.traitOverrides.legibilityWeight
      parent.traitOverrides.displayScale = view.traitOverrides.displayScale
      parent.updateTraitsIfNeeded()
      parent.addSubview(view)
    }
    if place == .mounted {
      view.isHidden = true
      view.accessibilityElementsHidden = true
      screen!.addSubview(view)
    }
    view.updateTraitsIfNeeded()
    return { withExtendedLifetime(parent) { view.removeFromSuperview() } }
  }

  static func leading(_ value: CGFloat) -> CGFloat {
    place == .baseline ? value : max(0, value)
  }

  static func imageFit(_ button: UIButton, _ fit: CGSize) {
    guard let view = button.imageView, let image = view.image else { return }
    let frame = view.convert(view.bounds, to: button)
    icon = ImageFit(
      fit: [fit.width, fit.height], view: [frame.minX, frame.minY, frame.width, frame.height],
      image: [image.size.width, image.size.height],
      weight: view.traitCollection.legibilityWeight.rawValue)
  }

  static func record(_ button: UIButton, _ font: UIFont) {
    let actual = button.traitCollection
    let ambient = UITraitCollection.current
    sampled = Detached(
      mounted: button.window != nil, actualCategory: actual.preferredContentSizeCategory.rawValue,
      actualWeight: actual.legibilityWeight.rawValue, pointSize: font.pointSize,
      font: font.fontName,
      ambientCategory: ambient.preferredContentSizeCategory.rawValue,
      ambientWeight: ambient.legibilityWeight.rawValue)
  }

  static var fits = 0
  static func fit() {
    check(Thread.isMainThread)
    fits += 1
  }
}

@MainActor private func describe(_ control: UIButton, _ size: CGSize) -> Anatomy {
  control.bounds = CGRect(origin: .zero, size: size)
  control.setNeedsLayout()
  control.layoutIfNeeded()
  var result = Anatomy(size: box(size))
  if let view = control.imageView, view.image != nil {
    result.image = frame(view.convert(view.bounds, to: control))
  }
  if let label = control.titleLabel, let font = label.font,
    control.configuration?.title != nil
  {
    let rect = label.convert(label.bounds, to: control)
    result.label = frame(rect)
    result.needed = box(label.sizeThatFits(CGSize(width: rect.width, height: 4096)))
    result.baseline = rect.minY + font.ascender
    result.font = [
      "points": font.pointSize, "ascent": font.ascender, "descent": font.descender,
      "line": font.lineHeight, "leading": font.leading, "cap": font.capHeight,
    ]
    result.name = font.fontName
    result.layout = [
      label.numberOfLines, Int(label.lineBreakStrategy.rawValue), label.lineBreakMode.rawValue,
    ]
  }
  return result
}

@concurrent private func predictions(
  _ snapshot: sending ButtonSnapshot?, _ face: ButtonFace, _ titles: [String?],
  _ keys: [String?], _ symbol: CGSize
) async -> [[CGFloat]?] {
  phase("Measuring the captured dates on the worker")
  check(!Thread.isMainThread)
  func read() -> [[CGFloat]?] {
    zip(titles, keys).flatMap { title, proxy in
      offers.map { width -> [CGFloat]? in
        guard let snapshot, (title == nil) == (proxy == nil) else { return nil }
        var key = proxy ?? ""
        let result = key.withUTF8 {
          snapshot.measure(
            face, titleBytes: $0, symbol: title == nil ? symbol : .zero,
            width: Int32(width * 64), providedTitle: title)
        }
        return result.map { box($0.size) + [$0.baseline] }
      }
    }
  }
  let cold = read()
  check(cold == read(), "Warm results differ.")
  return cold
}

extension CalendarScene {
  private func setDate(_ iso: String) -> String? {
    snapshot.generation += 1
    snapshot.day = iso
    picker.apply(host, 7)
    return picker.configuration?.title
  }

  private func series(_ category: UIContentSizeCategory, _ bold: Bool) async -> Run {
    let weight: UILegibilityWeight = bold ? .bold : .regular
    @MainActor func set(_ view: UIView) {
      view.traitOverrides.preferredContentSizeCategory = category
      view.traitOverrides.legibilityWeight = weight
    }
    phase("\(category.rawValue) with bold \(bold)")
    set(picker)
    owner.view.layoutIfNeeded()
    await Task.yield()
    let traits = picker.traitCollection
    check(
      traits.preferredContentSizeCategory == category && traits.legibilityWeight == weight,
      "Resolved \(traits.preferredContentSizeCategory.rawValue), weight \(traits.legibilityWeight.rawValue)"
    )
    let icon = UIImage(systemName: "calendar")!
    phase("Reading the titles from the picker")
    let titles = corpus.map { setDate($0.iso) }
    var samples: [Int: String] = [:]
    for (item, title) in zip(corpus, titles) where item.kind == "seed" && item.iso.hasSuffix("-19")
    {
      samples[Int(item.iso.dropFirst(5).prefix(2))!] = title
    }
    let month: [String?] = corpus.map { item in
      let day = PickerValue(isTime: false, text: item.iso, bounds: nil)
      return day.valid ? samples[day.calendar.component(.month, from: day.chosen)] : nil
    }
    let january = month.map { $0 == nil ? nil : samples[1] }
    let face = ButtonFace(style: 2, size: 0)
    var logs: [String: CaptureLog] = [:]
    @MainActor func test(_ name: String, _ keys: [String?]) async -> [[CGFloat]?] {
      var words: [Data: String] = [:]
      for key in keys.compactMap({ $0 }) {
        for bytes in key.utf8.split(separator: 0x20) {
          words[Data(bytes)] = String(decoding: bytes, as: UTF8.self)
        }
      }
      let caption = words.values.sorted(by: <)
      phase("Capturing \(caption.count) words for \(name)")
      let start = CACurrentMediaTime()
      Capture.fits = 0
      var symbol = icon
      var receipt: ButtonSnapshot?
      @MainActor func capture() {
        switch Capture.place {
        case .contextual:
          symbol = UIImage(systemName: "calendar")!
        case .compatible, .combined:
          symbol = UIImage(systemName: "calendar", compatibleWith: traits)!
        case .explicitSymbol:
          let body = UIFont.preferredFont(forTextStyle: .body, compatibleWith: traits)
          symbol = UIImage(
            systemName: "calendar", withConfiguration: UIImage.SymbolConfiguration(font: body))!
        default: break
        }
        receipt = ButtonSnapshot(
          faces: [face: caption], traits: traits, symbols: ["calendar": symbol])
      }
      if Capture.place == .contextual || Capture.place == .combined {
        traits.performAsCurrent { capture() }
      } else {
        capture()
      }
      let ms = (CACurrentMediaTime() - start) * 1000
      let fits = Capture.fits
      logs[name] = CaptureLog(
        sampled: Capture.sampled, icon: Capture.icon,
        originalSize: [icon.size.width, icon.size.height],
        resolvedSize: [symbol.size.width, symbol.size.height],
        words: caption.count, fits: fits, elapsedMs: ms, available: receipt != nil)
      let values = await predictions(receipt, face, titles, keys, symbol.size)
      check(Capture.fits == fits && values.count == corpus.count * offers.count)
      return values
    }
    Capture.screen = owner.view
    var alternate: [String: [[CGFloat]?]] = [:]
    for place in Capture.Place.allCases where place != .update {
      Capture.place = place
      for (model, seeds) in [("known", titles), ("month", month), ("january", january)] {
        let name = place.rawValue + "-" + model
        alternate[name] = await test(name, seeds)
      }
    }
    Capture.place = .update
    let proposed = await test("known", titles)
    let sameMonth = await test("month", month)
    let one = await test("january", january)

    let control = UIButton(type: .system)
    set(control)
    owner.view.addSubview(control)
    defer { control.removeFromSuperview() }
    phase("Comparing the two mounted controls")
    var rows: [Row] = []
    for (item, expected) in zip(corpus, titles) {
      let title = setDate(item.iso)
      check(title == expected)
      var config = UIButton.Configuration.gray()
      config.title = title
      config.image = title == nil ? icon : nil
      control.configuration = config
      for width in offers {
        let estimate = proposed[rows.count]
        let offer = CGSize(width: width, height: 4096)
        let reference = describe(control, control.sizeThatFits(offer))
        let fit = picker.sizeThatFits(offer)
        let original = describe(picker, CGSize(width: width, height: 36))
        let candidate = estimate.map { describe(picker, CGSize(width: $0[0], height: $0[1])) }
        rows.append(
          Row(
            kind: item.kind, iso: item.iso, title: title, accessible: picker.accessibilityValue,
            width: width, reference: reference,
            pickerFit: box(fit), original: original,
            referenceAtWidth: describe(control, CGSize(width: width, height: reference.size[1])),
            proposedAtWidth: estimate.map { describe(picker, CGSize(width: width, height: $0[1])) },
            proposed: candidate, prediction: estimate, month: sameMonth[rows.count],
            january: one[rows.count]))
      }
    }
    return Run(
      category: category.rawValue, rtl: traits.layoutDirection == .rightToLeft,
      scale: traits.displayScale, bold: bold, captures: logs, months: samples.keys.sorted(),
      rows: rows, alternatives: alternate)
  }

  func measureDates() async -> Never {
    phase("Starting in \(Locale.current.identifier)")
    var runs: [String] = []
    for category in [
      UIContentSizeCategory.large, .accessibilityExtraLarge, .accessibilityExtraExtraExtraLarge,
    ] {
      for bold in [false, true] {
        let run = await series(category, bold)
        let name = "sample-\(runs.count).json"
        let file = URL.documentsDirectory.appending(path: name)
        phase("Saving \(name)")
        try! JSONEncoder().encode(run).write(to: file, options: .withoutOverwriting)
        runs.append(name)
      }
    }
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = .gmt
    let jan = calendar.date(from: DateComponents(year: 2026, month: 1, day: 9))!
    let january = jan.formatted(
      Date.FormatStyle(
        date: .abbreviated, time: .omitted, locale: .current, calendar: calendar, timeZone: .gmt))
    check(TimeZone.current.secondsFromGMT(for: jan) == 0)
    check(setDate("2026-01-09") == january)
    let record = Visit(
      locale: Locale.current.identifier, language: Locale.current.language.languageCode!.identifier,
      languages: Locale.preferredLanguages, zone: TimeZone.current.identifier,
      january: january,
      system: UIDevice.current.systemVersion, screen: box(UIScreen.main.bounds.size),
      offers: offers, runs: runs)
    let url = URL.documentsDirectory.appending(path: "fits.json")
    try! JSONEncoder().encode(record).write(to: url, options: .atomic)
    print("Finished date measurements in \(record.locale) · \(runs.count) environments")
    fflush(stdout)
    exit(0)
  }
}
