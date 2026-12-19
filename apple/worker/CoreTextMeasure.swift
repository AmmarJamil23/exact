import CoreGraphics
import CoreText
import Foundation
import ObjectiveC

/// Pure session-owned off-main CoreText measurer (`LLP 1250.001` D1, `P11`, `P12`).
/// Zero UIKit view calls (`UILabel`), zero `DispatchQueue.main.sync`, zero global mutable state.
/// Each worker session allocates its own instance and owns it exclusively on `exact.engine`.
final class WorkerCoreTextMeasurer {
  private struct FontKey: Hashable {
    let size: UInt32, weight: UInt32, slant: UInt32, family: UInt32, numeric: UInt32
  }
  private struct BaseSpec: Equatable {
    let font: FontKey
    let lineHeightBits, clamp, spacingBits, whitespace, alignment, direction: UInt32
  }
  private struct SingleLineEntry {
    let text: String, spec: BaseSpec, advance: CGFloat, metrics: ExactSceneMetrics
    let fromHostText: Bool, nonAsciiPrefix64: Bool
  }
  private struct WidthEntry {
    let text: String, spec: BaseSpec, widthBits: UInt32, fromHostText: Bool
    let metrics: ExactSceneMetrics
  }
  private var fonts: [FontKey: CTFont] = [:]
  private static let labelLimit = 256, previewLimit = 64 * 1024
  private var singleLine: [UInt64: SingleLineEntry] = [:]
  private var labels: [UInt64: WidthEntry] = [:]
  private var previews: [UInt64: WidthEntry] = [:]
  private var previousPreviews: [UInt64: WidthEntry] = [:]
  private var previewBytes = 0
  private var scratchUTF8: [UInt8] = []
  private struct AttributeKey: Hashable {
    let font: ObjectIdentifier, spacing: UInt32, lineHeight: UInt32
  }
  private var attributes: [AttributeKey: CFDictionary] = [:]

  @inline(__always) private static func mix(_ h: UInt64, _ v: UInt64) -> UInt64 {
    (h ^ v) &* 0x9e37_79b9_7f4a_7c15
  }

  private static func cleanHash(_ buf: UnsafeBufferPointer<UInt8>, _ whitespace: UInt32) -> UInt64?
  {
    var h: UInt64 = 0xcbf2_9ce4_8422_2325
    if whitespace == Self.whiteSpacePreWrap || whitespace == Self.whiteSpacePre {
      for b in buf {
        if b == 0x0D { return nil }
        h = (h ^ UInt64(b)) &* 0x0000_0100_0000_01b3
      }
      return h
    }
    let preLine = whitespace == Self.whiteSpacePreLine
    var prevSpace = true
    for b in buf {
      if b == 0x20 || (b == 0x0A && preLine) {
        if prevSpace { return nil }
        prevSpace = true
      } else if b == 0x0A || b == 0x09 || b == 0x0C || b == 0x0D {
        return nil
      } else {
        prevSpace = false
      }
      h = (h ^ UInt64(b)) &* 0x0000_0100_0000_01b3
    }
    return prevSpace && !buf.isEmpty ? nil : h
  }

  private func normalizeIntoScratch(
    _ buf: UnsafeBufferPointer<UInt8>, _ whitespace: UInt32
  ) -> UInt64 {
    scratchUTF8.removeAll(keepingCapacity: true)
    if scratchUTF8.capacity < buf.count { scratchUTF8.reserveCapacity(buf.count) }
    let preserve = whitespace == Self.whiteSpacePreWrap || whitespace == Self.whiteSpacePre
    let preLine = whitespace == Self.whiteSpacePreLine
    var inSpace = false
    var prevCR = false
    for b in buf {
      if b == 0x0D || b == 0x0A {
        if b == 0x0A && prevCR {
          prevCR = false
          continue
        }
        prevCR = (b == 0x0D)
        if preserve || preLine {
          if !preserve && scratchUTF8.last == 0x20 { scratchUTF8.removeLast() }
          scratchUTF8.append(0x0A)
          inSpace = true
        } else if !inSpace && !scratchUTF8.isEmpty {
          scratchUTF8.append(0x20)
          inSpace = true
        }
      } else if !preserve && (b == 0x20 || b == 0x09 || b == 0x0C) {
        prevCR = false
        if !inSpace && !scratchUTF8.isEmpty {
          scratchUTF8.append(0x20)
          inSpace = true
        }
      } else {
        prevCR = false
        scratchUTF8.append(b)
        inSpace = false
      }
    }
    if !preserve && scratchUTF8.last == 0x20 { scratchUTF8.removeLast() }
    var h: UInt64 = 0xcbf2_9ce4_8422_2325
    for b in scratchUTF8 { h = (h ^ UInt64(b)) &* 0x0000_0100_0000_01b3 }
    return h
  }

  private static func hashBase(_ textHash: UInt64, _ s: BaseSpec) -> UInt64 {
    var h = mix(textHash, UInt64(s.font.size) | (UInt64(s.font.weight) << 32))
    h = mix(h, UInt64(s.font.slant) | (UInt64(s.font.family) << 32))
    h = mix(h, UInt64(s.font.numeric) | (UInt64(s.lineHeightBits) << 32))
    h = mix(h, UInt64(s.clamp) | (UInt64(s.spacingBits) << 32))
    h = mix(h, UInt64(s.whitespace) | (UInt64(s.alignment) << 16) | (UInt64(s.direction) << 32))
    h = (h ^ (h >> 30)) &* 0xbf58_476d_1ce4_e5b9
    return h ^ (h >> 27)
  }

  @inline(__always) private static func hashWidth(_ baseHash: UInt64, _ w: UInt32) -> UInt64 {
    let h = mix(baseHash, UInt64(w))
    return (h ^ (h >> 31)) &* 0x94d0_49bb_1331_11eb
  }

  private static func utf8Equals(_ text: String, _ buf: UnsafeBufferPointer<UInt8>) -> Bool {
    var copy = text
    return copy.withUTF8 { left in
      left.count == buf.count
        && (left.isEmpty || memcmp(left.baseAddress!, buf.baseAddress!, left.count) == 0)
    }
  }

  private func attributed(
    _ text: String, _ font: CTFont, _ spacing: Float, lineHeight: CGFloat? = nil
  ) -> CFAttributedString {
    // The dictionary retains its font for the lifetime of the identity key.
    let lhBits = Float(lineHeight ?? -1).bitPattern
    let key = AttributeKey(
      font: ObjectIdentifier(font), spacing: spacing.bitPattern, lineHeight: lhBits)
    let attrs: CFDictionary
    if let hit = attributes[key] {
      attrs = hit
    } else {
      var values: [CFString: Any] = [kCTFontAttributeName: font]
      if spacing != 0 { values[kCTKernAttributeName] = CGFloat(spacing) }
      if var height = lineHeight {
        let style = withUnsafePointer(to: &height) { ptr in
          let settings = [
            CTParagraphStyleSetting(
              spec: .minimumLineHeight, valueSize: MemoryLayout<CGFloat>.size, value: ptr),
            CTParagraphStyleSetting(
              spec: .maximumLineHeight, valueSize: MemoryLayout<CGFloat>.size, value: ptr),
          ]
          return CTParagraphStyleCreate(settings, settings.count)
        }
        values[kCTParagraphStyleAttributeName] = style
      }
      attrs = values as CFDictionary
      if attributes.count >= 128 { attributes.removeAll(keepingCapacity: true) }
      attributes[key] = attrs
    }
    return CFAttributedStringCreate(nil, text as CFString, attrs)!
  }

  func resolveFont(_ style: ExactSceneResolvedStyle) -> CTFont {
    let key = FontKey(
      size: style.size.bitPattern, weight: style.weight, slant: style.slant,
      family: style.family, numeric: style.numeric)
    if let hit = fonts[key] { return hit }
    let points = CGFloat(style.size)
    let resolved: CTFont
    if let custom = resolveWorkerCustomFontHook(
      self, style.family, points, style.weight, style.slant)
    {
      resolved =
        style.numeric == 1
        ? CTFontCreateCopyWithAttributes(custom, points, nil, Self.tabularDescriptor) : custom
    } else {
      let wTrait = cssWeightTrait(style.weight)
      let base =
        ((style.family == 5 || style.family == 6)
          ? CTFontCreateUIFontForLanguage(.userFixedPitch, points, nil) : nil)
        ?? CTFontCreateUIFontForLanguage(.system, points, nil)!
      var traits: [CFString: Any] = [:]
      if wTrait != 0 { traits[kCTFontWeightTrait] = wTrait }
      if style.slant == 1 {
        traits[kCTFontSymbolicTrait] = CTFontSymbolicTraits.traitItalic.rawValue
      }
      var attrs: [CFString: Any] = [:]
      if !traits.isEmpty { attrs[kCTFontTraitsAttribute] = traits }
      if style.numeric == 1 { attrs[kCTFontFeatureSettingsAttribute] = Self.tabularFeature }
      resolved =
        attrs.isEmpty
        ? base
        : CTFontCreateCopyWithAttributes(
          base, points, nil, CTFontDescriptorCreateWithAttributes(attrs as CFDictionary))
    }
    if fonts.count >= 64 { fonts.removeAll(keepingCapacity: true) }
    fonts[key] = resolved
    return resolved
  }

  private static let tabularFeature: [[CFString: Any]] = [
    [kCTFontFeatureTypeIdentifierKey: 6, kCTFontFeatureSelectorIdentifierKey: 0]
  ]
  private static let tabularDescriptor: CTFontDescriptor = CTFontDescriptorCreateWithAttributes(
    [kCTFontFeatureSettingsAttribute: tabularFeature] as CFDictionary)

  private static let weightStops: [CGFloat] = [-0.8, -0.6, -0.4, 0.0, 0.23, 0.3, 0.4, 0.56, 0.62]

  private func cssWeightTrait(_ css: UInt32) -> CGFloat {
    if css == 0 || css == 400 { return 0.0 }
    let p = min(8.0, max(0.0, CGFloat(css) / 100.0 - 1.0))
    let lo = Int(p)
    let hi = min(8, lo + 1)
    return Self.weightStops[lo] + (Self.weightStops[hi] - Self.weightStops[lo]) * (p - CGFloat(lo))
  }

  private static let whiteSpacePreWrap: UInt32 = 1, whiteSpaceNoWrap: UInt32 = 2
  private static let whiteSpacePreLine: UInt32 = 3, whiteSpacePre: UInt32 = 4

  private func normalizeWhitespace(_ text: String, _ whitespace: UInt32) -> String {
    guard !text.isEmpty else { return "" }
    // Matches `kernel/tables/schema.json` WhiteSpace: 0=normal, 1=pre-wrap, 2=nowrap, 3=pre-line, 4=pre.
    var copy = text
    let isClean = copy.withUTF8 { Self.cleanHash($0, whitespace) != nil }
    if isClean { return text }
    _ = copy.withUTF8 { normalizeIntoScratch($0, whitespace) }
    return String(decoding: scratchUTF8, as: UTF8.self)
  }

  func measure(
    _ runs: UnsafeBufferPointer<ExactSceneMeasureRun>,
    _ paragraph: ExactSceneMeasureParagraph,
    _ bytes: UnsafeBufferPointer<UInt8>,
    _ offer: Float
  ) -> ExactSceneMetrics {
    let width: Float = offer == 0 ? .infinity : offer
    guard !runs.isEmpty else { return ExactSceneMetrics(width: 0, height: 0, baseline: 0) }
    let fixedLH: CGFloat? =
      paragraph.strut.line_height_set == 0 ? nil : CGFloat(paragraph.strut.line_height)
    let nowrap = paragraph.whitespace == Self.whiteSpaceNoWrap
    let preserveNoWrap = paragraph.whitespace == Self.whiteSpacePre
    let clamp = nowrap ? 1 : Int(paragraph.clamp)
    let measureWidth: Float = preserveNoWrap ? .infinity : width

    // Fast single-run cached path (covers >99.9% of list row text).
    if runs.count == 1 {
      let run = runs[0]
      let start = Int(run.text_offset)
      let len = Int(run.text_count)
      guard len > 0, start >= 0, start + len <= bytes.count else {
        return ExactSceneMetrics(width: 0, height: 0, baseline: 0)
      }
      let rawSlice = UnsafeBufferPointer(rebasing: bytes[start..<(start + len)])
      // AppKit measures pre and nowrap intrinsically. Other hosts can still
      // clip the reported advance to the original offer.
      let labelWidth: Float = nowrap ? .infinity : measureWidth
      let fontKey = FontKey(
        size: run.style.size.bitPattern, weight: run.style.weight, slant: run.style.slant,
        family: run.style.family, numeric: run.style.numeric)
      let spec = BaseSpec(
        font: fontKey, lineHeightBits: Float(fixedLH ?? -1).bitPattern, clamp: UInt32(clamp),
        spacingBits: run.style.spacing.bitPattern, whitespace: paragraph.whitespace,
        alignment: paragraph.alignment, direction: paragraph.direction)
      let rawCleanHash = Self.cleanHash(rawSlice, paragraph.whitespace)
      let normBaseHash: UInt64?
      if let ch = rawCleanHash {
        if len <= Self.previewLimit {
          let bh = Self.hashBase(ch, spec)
          if let hit = lookupCache(
            rawSlice, baseHash: bh, spec: spec, width: width, labelWidth: labelWidth,
            clamp: clamp, hostOverride: nil)
          {
            return hit
          }
          normBaseHash = bh
        } else {
          normBaseHash = nil
        }
      } else {
        let th = normalizeIntoScratch(rawSlice, paragraph.whitespace)
        guard !scratchUTF8.isEmpty else {
          return ExactSceneMetrics(width: 0, height: 0, baseline: 0)
        }
        if scratchUTF8.count <= Self.previewLimit {
          let bh = Self.hashBase(th, spec)
          let hit = scratchUTF8.withUnsafeBufferPointer {
            lookupCache(
              $0, baseHash: bh, spec: spec, width: width, labelWidth: labelWidth,
              clamp: clamp, hostOverride: nil)
          }
          if let hit { return hit }
          normBaseHash = bh
        } else {
          normBaseHash = nil
        }
      }
      let rawText = String(decoding: rawSlice, as: UTF8.self)
      let hostText = workerLabelText(self, rawText, paragraph.whitespace)
      let text =
        hostText
        ?? (rawCleanHash != nil ? rawText : String(decoding: scratchUTF8, as: UTF8.self))
      let fromHostText = hostText != nil
      let cacheWidth = fromHostText ? labelWidth : width
      guard !text.isEmpty else { return ExactSceneMetrics(width: 0, height: 0, baseline: 0) }
      let cacheBaseHash: UInt64?
      if text.utf8.count <= Self.previewLimit {
        let matchedPrecomputed: Bool
        if rawCleanHash != nil {
          matchedPrecomputed = Self.utf8Equals(text, rawSlice)
        } else {
          matchedPrecomputed = scratchUTF8.withUnsafeBufferPointer { Self.utf8Equals(text, $0) }
        }
        if matchedPrecomputed, let bh = normBaseHash {
          cacheBaseHash = bh
        } else {
          var copy = text
          let bh = copy.withUTF8 { buf -> UInt64 in
            var h: UInt64 = 0xcbf2_9ce4_8422_2325
            for b in buf { h = (h ^ UInt64(b)) &* 0x0000_0100_0000_01b3 }
            return Self.hashBase(h, spec)
          }
          if let hit = copy.withUTF8({
            lookupCache(
              $0, baseHash: bh, spec: spec, width: width, labelWidth: labelWidth,
              clamp: clamp, hostOverride: fromHostText)
          }) {
            return hit
          }
          cacheBaseHash = bh
        }
      } else {
        cacheBaseHash = nil
      }

      let ctFont = resolveFont(run.style)
      let label = attributed(text, ctFont, run.style.spacing)
      if let measured = workerSingleLabel(
        self, text, label, ctFont, run.style.spacing, CGFloat(labelWidth), clamp, fixedLH)
      {
        storeCache(
          text: text, baseHash: cacheBaseHash, spec: spec, widthBits: cacheWidth.bitPattern,
          fromHostText: fromHostText, val: measured.metrics, advance: measured.singleLineAdvance)
        return measured.metrics
      }
      let (naturalLH, baseAscender) = Self.fontMetrics(ctFont, fixedLH)

      if !text.utf8.contains(0x0A) {
        let line = CTLineCreateWithAttributedString(label)
        let lineW = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
        let advance = workerTextAdvance(self, lineW)
        let fitsUnwrapped = measureWidth.isInfinite || advance <= CGFloat(measureWidth)
        if clamp == 1 || fitsUnwrapped {
          let h = Float(ceil(fixedLH ?? naturalLH))
          let w = Float(
            workerTextAdvance(self, width.isFinite ? min(lineW, CGFloat(width)) : lineW))
          let result = ExactSceneMetrics(
            width: w, height: h, baseline: clampBaseline(baseAscender, height: h))
          storeCache(
            text: text, baseHash: cacheBaseHash, spec: spec, widthBits: cacheWidth.bitPattern,
            fromHostText: fromHostText, val: result,
            advance: advance <= CGFloat(width) ? advance : nil)
          return result
        }
      }
      let multiLabel =
        fixedLH != nil ? attributed(text, ctFont, run.style.spacing, lineHeight: fixedLH) : label
      let result = measureMultilineAttr(
        combined: multiLabel, width: measureWidth, clamp: clamp,
        fixedLH: fixedLH, naturalLH: naturalLH, baseAscender: baseAscender)
      storeCache(
        text: text, baseHash: cacheBaseHash, spec: spec, widthBits: cacheWidth.bitPattern,
        fromHostText: fromHostText, val: result)
      return result
    }

    // Multi-run fallback using pure CoreText CTFramesetter.
    let combined = CFAttributedStringCreateMutable(kCFAllocatorDefault, 0)!
    var maxAscender: CGFloat = 0
    var maxNaturalLH: CGFloat = 0
    for run in runs {
      let start = Int(run.text_offset)
      let len = Int(run.text_count)
      guard len > 0, start >= 0, start + len <= bytes.count else { continue }
      let rawText = String(
        decoding: UnsafeBufferPointer(rebasing: bytes[start..<(start + len)]), as: UTF8.self)
      let ctFont = resolveFont(run.style)
      let (lh, asc) = Self.fontMetrics(ctFont, fixedLH)
      (maxNaturalLH, maxAscender) = (max(maxNaturalLH, lh), max(maxAscender, asc))
      let part = attributed(rawText, ctFont, run.style.spacing)
      CFAttributedStringReplaceAttributedString(
        combined, CFRange(location: CFAttributedStringGetLength(combined), length: 0), part)
    }
    return measureMultilineAttr(
      combined: combined, width: measureWidth, clamp: clamp, fixedLH: fixedLH,
      naturalLH: maxNaturalLH, baseAscender: maxAscender)
  }

  private static func fontMetrics(_ font: CTFont, _ fixedLH: CGFloat?) -> (CGFloat, CGFloat) {
    let (a, d, l) = (CTFontGetAscent(font), CTFontGetDescent(font), CTFontGetLeading(font))
    return (ceil(a + d + l), a + (fixedLH.map { ($0 - a - d) * 0.5 } ?? 0))
  }

  private func lookupWidth(
    in table: [UInt64: WidthEntry], _ buf: UnsafeBufferPointer<UInt8>, _ bh: UInt64,
    _ spec: BaseSpec, _ width: Float, _ labelWidth: Float, _ hostOverride: Bool?
  ) -> ExactSceneMetrics? {
    func probe(_ wBits: UInt32, _ reqHost: Bool?) -> ExactSceneMetrics? {
      guard let e = table[Self.hashWidth(bh, wBits)], e.widthBits == wBits, e.spec == spec,
        reqHost == nil || e.fromHostText == reqHost, Self.utf8Equals(e.text, buf)
      else { return nil }
      return e.metrics
    }
    let (wb, lb) = (width.bitPattern, labelWidth.bitPattern)
    if wb == lb { return probe(wb, hostOverride) }
    if hostOverride != false, let hit = probe(lb, true) { return hit }
    return hostOverride != true ? probe(wb, false) : nil
  }

  private func lookupCache(
    _ buf: UnsafeBufferPointer<UInt8>, baseHash bh: UInt64, spec: BaseSpec,
    width: Float, labelWidth: Float, clamp: Int, hostOverride: Bool?
  ) -> ExactSceneMetrics? {
    if buf.count <= Self.labelLimit {
      if let e = singleLine[bh], e.spec == spec,
        hostOverride == nil || e.fromHostText == hostOverride, Self.utf8Equals(e.text, buf)
      {
        let cw = e.fromHostText ? labelWidth : width
        if cw > 0 && e.advance <= CGFloat(cw)
          && !(e.fromHostText && clamp == 1 && cw.isFinite && e.nonAsciiPrefix64)
        {
          return e.metrics
        }
      }
      return lookupWidth(in: labels, buf, bh, spec, width, labelWidth, hostOverride)
    }
    return lookupWidth(in: previews, buf, bh, spec, width, labelWidth, hostOverride)
      ?? lookupWidth(in: previousPreviews, buf, bh, spec, width, labelWidth, hostOverride)
  }

  private func measureMultilineAttr(
    combined: CFAttributedString, width: Float, clamp: Int, fixedLH: CGFloat?,
    naturalLH: CGFloat, baseAscender: CGFloat
  ) -> ExactSceneMetrics {
    let maxW: CGFloat = width.isFinite ? CGFloat(width) : 1_000_000.0
    if clamp == 0 {
      let framesetter = CTFramesetterCreateWithAttributedString(combined)
      let fit = CTFramesetterSuggestFrameSizeWithConstraints(
        framesetter, CFRange(location: 0, length: 0), nil,
        CGSize(width: maxW, height: .greatestFiniteMagnitude), nil)
      let rawH =
        fixedLH.flatMap {
          $0 > 0 && fit.height > 0 ? $0 * max(1, (fit.height / $0).rounded()) : nil
        } ?? fit.height
      let mh = Float(ceil(rawH))
      return ExactSceneMetrics(
        width: Float(workerTextAdvance(self, fit.width)), height: mh,
        baseline: clampBaseline(baseAscender, height: mh))
    }
    let frame = workerTextFrame(self, combined, maxW, clamp)
    return measureFrame(
      frame, maxW: maxW, clamp: clamp, fixedLH: fixedLH, naturalLH: naturalLH,
      baseAscender: baseAscender)
  }

  private func measureFrame(
    _ frame: CTFrame, maxW: CGFloat, clamp: Int, fixedLH: CGFloat?,
    naturalLH: CGFloat, baseAscender: CGFloat
  ) -> ExactSceneMetrics {
    let cfLines = CTFrameGetLines(frame)
    let count = CFArrayGetCount(cfLines)
    let n = min(clamp, count)
    guard n > 0 else { return ExactSceneMetrics(width: 0, height: 0, baseline: 0) }
    var maxLineW: CGFloat = 0
    var totalH: CGFloat = 0
    for i in 0..<n {
      let line = unsafeBitCast(CFArrayGetValueAtIndex(cfLines, i), to: CTLine.self)
      var a: CGFloat = 0
      var d: CGFloat = 0
      var l: CGFloat = 0
      let lw = CGFloat(CTLineGetTypographicBounds(line, &a, &d, &l))
      maxLineW = max(maxLineW, lw)
      totalH += fixedLH ?? ceil(a + d + l)
    }
    let mh = Float(ceil(totalH > 0 ? totalH : naturalLH * CGFloat(n)))
    return ExactSceneMetrics(
      width: Float(workerTextAdvance(self, min(maxLineW, maxW))), height: mh,
      baseline: clampBaseline(baseAscender, height: mh))
  }

  private static func hasNonAsciiPrefix64(_ text: String) -> Bool {
    text.utf8.withContiguousStorageIfAvailable { $0.prefix(64).contains { $0 >= 128 } }
      ?? text.utf8.prefix(64).contains { $0 >= 128 }
  }

  private func storeCache(
    text: String, baseHash: UInt64?, spec: BaseSpec, widthBits: UInt32,
    fromHostText: Bool, val: ExactSceneMetrics, advance: CGFloat? = nil
  ) {
    guard let baseHash else { return }
    let bytes = text.utf8.count
    if bytes <= Self.labelLimit {
      if labels.count + singleLine.count >= 4_096 {
        labels.removeAll(keepingCapacity: true)
        singleLine.removeAll(keepingCapacity: true)
      }
      if let advance {
        singleLine[baseHash] = SingleLineEntry(
          text: text, spec: spec, advance: advance, metrics: val, fromHostText: fromHostText,
          nonAsciiPrefix64: Self.hasNonAsciiPrefix64(text))
      } else {
        labels[Self.hashWidth(baseHash, widthBits)] = WidthEntry(
          text: text, spec: spec, widthBits: widthBits, fromHostText: fromHostText, metrics: val)
      }
      return
    }
    // Keep recent rows across a rotation so a small scroll back can reuse them.
    if previewBytes + bytes > 512 * 1024 {
      swap(&previews, &previousPreviews)
      previews.removeAll(keepingCapacity: true)
      previewBytes = 0
    }
    previews[Self.hashWidth(baseHash, widthBits)] = WidthEntry(
      text: text, spec: spec, widthBits: widthBits, fromHostText: fromHostText, metrics: val)
    previewBytes += bytes
  }
}

/// Session-owned off-main worker host bridge (`LLP 1250.001` D1/D3, `P2`, `P12`).
/// Attached to `SessionView` via associated object; installs a GCD main-queue wake callback
/// that triggers `SessionView.take()` whenever the worker publishes a new revision.
private final class WorkerHostAssocKey { static let token = WorkerHostAssocKey() }
final class WorkerSessionHost {
  private weak var owner: SessionView?
  private let wakeBox: Unmanaged<WorkerWakeTarget>
  private final class WorkerWakeTarget {
    weak var host: WorkerSessionHost?
    weak var view: SessionView?
    init(_ view: SessionView) { self.view = view }
  }
  init(owner: SessionView, rawSession: UnsafeMutableRawPointer) {
    self.owner = owner
    let target = WorkerWakeTarget(owner)
    self.wakeBox = Unmanaged.passRetained(target)
    target.host = self
    exact_worker_set_wake(
      rawSession, self.wakeBox.toOpaque(),
      { rawCtx in
        guard let rawCtx else { return }
        let retained = Unmanaged<WorkerWakeTarget>.fromOpaque(rawCtx).retain()
        DispatchQueue.main.async {
          let target = retained.takeRetainedValue()
          // The same view can acquire a different session before this wake runs.
          guard target.host != nil else { return }
          target.view?.take()
        }
      },
      { rawCtx in
        if let rawCtx { Unmanaged<WorkerWakeTarget>.fromOpaque(rawCtx).release() }
      })
  }
  private static func assocKey() -> UnsafeRawPointer {
    UnsafeRawPointer(Unmanaged.passUnretained(WorkerHostAssocKey.token).toOpaque())
  }
  static func attach(to view: SessionView, session: UnsafeMutableRawPointer) {
    let host = WorkerSessionHost(owner: view, rawSession: session)
    objc_setAssociatedObject(view, assocKey(), host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }
  static func detach(from view: SessionView) {
    objc_setAssociatedObject(view, assocKey(), nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }
}

/// C-callable constructors/destructors/measurer for session-owned off-main CoreText (`P12`).
func createWorkerCoreTextContext() -> UnsafeMutableRawPointer? {
  Unmanaged.passRetained(WorkerCoreTextMeasurer()).toOpaque()
}
func dropWorkerCoreTextContext(_ raw: UnsafeMutableRawPointer?) {
  if let raw { Unmanaged<WorkerCoreTextMeasurer>.fromOpaque(raw).release() }
}
func measureWorkerCoreText(
  _ ctx: UnsafeMutableRawPointer?, _ runs: UnsafePointer<ExactSceneMeasureRun>?, _ count: Int,
  _ paragraph: UnsafePointer<ExactSceneMeasureParagraph>?, _ bytes: UnsafePointer<UInt8>?,
  _ byteCount: Int, _ width: Float, _ output: UnsafeMutablePointer<ExactSceneMetrics>?
) {
  guard let ctx, let runs, let paragraph, let bytes, let output else { return }
  let measurer = Unmanaged<WorkerCoreTextMeasurer>.fromOpaque(ctx).takeUnretainedValue()
  output.pointee = measurer.measure(
    UnsafeBufferPointer(start: runs, count: count), paragraph.pointee,
    UnsafeBufferPointer(start: bytes, count: byteCount), width)
}
@inline(__always) private func workerLabelText<T: AnyObject>(_: T, _: String, _: UInt32) -> String?
{ nil }
@inline(__always) private func workerSingleLabel<T: AnyObject>(
  _: T, _: String, _: CFAttributedString, _: CTFont, _: Float, _: CGFloat, _: Int, _: CGFloat?
) -> (metrics: ExactSceneMetrics, singleLineAdvance: CGFloat?)? { nil }
@inline(__always) private func workerTextFrame<T: AnyObject>(
  _: T, _ text: CFAttributedString, _ width: CGFloat, _: Int
) -> CTFrame {
  let setter = CTFramesetterCreateWithAttributedString(text)
  let path = CGPath(rect: CGRect(x: 0, y: 0, width: width, height: 100_000), transform: nil)
  return CTFramesetterCreateFrame(setter, CFRange(location: 0, length: 0), path, nil)
}
// AppKit supplies a concrete overload to keep the cached advance independent of the display.
@inline(__always) private func workerTextAdvance<T: AnyObject>(_: T, _ width: CGFloat) -> CGFloat {
  ceil(width)
}
@inline(__always) private func resolveWorkerCustomFontHook<T: AnyObject>(
  _: T, _: UInt32, _: CGFloat, _: UInt32, _: UInt32
) -> CTFont? { nil }
