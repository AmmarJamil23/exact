import UIKit

@MainActor enum Capture {
  static var fits = 0
  static func fit() {
    precondition(Thread.isMainThread)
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

@MainActor private func predictions(
  _ snapshot: ButtonSnapshot, _ face: ButtonFace, _ titles: [String?],
  _ keys: [String?], _ symbol: CGSize
) async -> [[CGFloat]] {
  await withCheckedContinuation { answer in
    DispatchQueue.global(qos: .userInitiated).async {
      precondition(!Thread.isMainThread)
      func read() -> [[CGFloat]] {
        zip(titles, keys).flatMap { title, proxy in
          offers.map { width in
            precondition((title == nil) == (proxy == nil))
            var key = proxy ?? ""
            let m = key.withUTF8 {
              snapshot.measure(
                face, titleBytes: $0, symbol: title == nil ? symbol : .zero,
                width: Int32(width * 64), providedTitle: title)
            }!
            return box(m.size) + [m.baseline]
          }
        }
      }
      let cold = read()
      precondition(cold == read())
      answer.resume(returning: cold)
    }
  }
}

extension Delegate {
  private func setDate(_ iso: String) -> String? {
    scene.generation += 1
    scene.day = iso
    picker.apply(host, 7)
    precondition(picker.configuration?.title == picker.accessibilityValue)
    return picker.accessibilityValue
  }

  private func series(_ category: UIContentSizeCategory, _ bold: Bool) async -> Run {
    let weight: UILegibilityWeight = bold ? .bold : .regular
    @MainActor func set(_ view: UIView) {
      view.traitOverrides.preferredContentSizeCategory = category
      view.traitOverrides.legibilityWeight = weight
    }
    set(picker)
    let traits = picker.traitCollection
    precondition(traits.preferredContentSizeCategory == category && traits.legibilityWeight == weight)
    let icon = UIImage(systemName: "calendar")!
    let titles = corpus.map { setDate($0.iso) }
    for (item, title) in zip(corpus, titles) {
      precondition((item.kind == "invalid") == (title == nil), "Unexpected validity for \(item.iso)")
    }
    var samples: [Int: String] = [:]
    for (item, title) in zip(corpus, titles) where item.kind == "seed" && item.iso.hasSuffix("-19") {
      samples[Int(item.iso.dropFirst(5).prefix(2))!] = title
    }
    precondition(samples.count == 12)
    let month: [String?] = corpus.map { item in
      let day = PickerValue(isTime: false, text: item.iso, bounds: nil)
      return day.valid ? samples[day.calendar.component(.month, from: day.chosen)]! : nil
    }
    let january = month.map { $0 == nil ? nil : samples[1]! }
    let face = ButtonFace(style: 2, size: 0)
    var logs: [String: CaptureLog] = [:]
    @MainActor func test(_ name: String, _ keys: [String?]) async -> [[CGFloat]] {
      var words: [Data: String] = [:]
      for key in keys.compactMap({ $0 }) {
        for bytes in key.utf8.split(separator: 0x20) {
          words[Data(bytes)] = String(decoding: bytes, as: UTF8.self)
        }
      }
      let caption = words.values.sorted(by: <)
      let start = CACurrentMediaTime()
      Capture.fits = 0
      let snapshot = ButtonSnapshot(
        faces: [face: caption], traits: traits, symbols: ["calendar": icon])!
      let ms = (CACurrentMediaTime() - start) * 1000
      let fits = Capture.fits
      precondition(fits > 0)
      logs[name] = CaptureLog(words: caption.count, fits: fits, elapsedMs: ms)
      let values = await predictions(snapshot, face, titles, keys, icon.size)
      precondition(Capture.fits == fits && values.count == corpus.count * offers.count)
      return values
    }
    let proposed = await test("known", titles)
    let sameMonth = await test("month", month)
    let one = await test("january", january)

    let control = UIButton(type: .system)
    set(control)
    owner.view.addSubview(control)
    defer { control.removeFromSuperview() }
    var rows: [Row] = []
    for (item, expected) in zip(corpus, titles) {
      let title = setDate(item.iso)
      precondition(title == expected)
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
        let candidate = describe(picker, CGSize(width: estimate[0], height: estimate[1]))
        rows.append(Row(
          kind: item.kind, iso: item.iso, title: title, width: width, reference: reference,
          pickerFit: box(fit), original: original,
          referenceAtWidth: describe(control, CGSize(width: width, height: reference.size[1])),
          proposedAtWidth: describe(picker, CGSize(width: width, height: estimate[1])),
          proposed: candidate, prediction: estimate, month: sameMonth[rows.count],
          january: one[rows.count]))
      }
    }
    return Run(
      category: category.rawValue, rtl: traits.layoutDirection == .rightToLeft,
      scale: traits.displayScale, bold: bold, captures: logs, rows: rows)
  }

  func measureDates() async -> Never {
    var runs: [Run] = []
    for category in [
      UIContentSizeCategory.large, .accessibilityExtraLarge, .accessibilityExtraExtraExtraLarge,
    ] {
      for bold in [false, true] { runs.append(await series(category, bold)) }
    }
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = .gmt
    let jan = calendar.date(from: DateComponents(year: 2026, month: 1, day: 9))!
    let january = jan.formatted(
      Date.FormatStyle(
        date: .abbreviated, time: .omitted, locale: .current, calendar: calendar, timeZone: .gmt))
    precondition(TimeZone.current.secondsFromGMT(for: jan) == 0)
    precondition(setDate("2026-01-09") == january)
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
