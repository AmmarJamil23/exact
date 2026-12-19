import CryptoKit
import Darwin
import Foundation
import ImageIO
import UIKit

/// Multi-session-safe persistent encoded image disk cache (`LLP 1240.003` D2, `P12`, `P13`).
///
/// Stores each image as one self-describing atomic file `<sha256(url)>.exic` with layout:
/// `[magic "EXIC" (4B) | version=1 (2B) | metaLen (4B) | metaUTF8 | encodedBytes]`.
/// Zero shared mutable index file prevents `--two` / multi-window corruption, supports >4 MiB
/// images (avoiding `URLCache`'s 5% single-entry cap), and strictly enforces RFC 9111
/// (`no-store`, `must-revalidate`, `no-cache`, `Vary: *`, `Age`, `ETag`/`304`,
/// `stale-while-revalidate`).
final class ImageDiskCache: @unchecked Sendable {
  static let encodedLimit = ImagePixels.encodedLimit

  struct EntryMeta {
    let url: String
    let etag: String?
    let lastModified: String?
    let storedAtWallMs: Int64
    let maxAgeMs: Int64
    let swrMs: Int64
    let mustRevalidate: Bool
    let noCache: Bool
    let immutable: Bool
    let byteLen: Int
    let policyMaxAgeMs: Int64
    let policySwrMs: Int64
    let staleRemainingMs: Int64

    init(
      url: String,
      etag: String?,
      lastModified: String?,
      storedAtWallMs: Int64,
      maxAgeMs: Int64,
      swrMs: Int64,
      mustRevalidate: Bool,
      noCache: Bool,
      immutable: Bool,
      byteLen: Int,
      policyMaxAgeMs: Int64? = nil,
      policySwrMs: Int64? = nil,
      staleRemainingMs: Int64? = nil
    ) {
      let clampedMaxAge = max(0, maxAgeMs)
      let clampedSwr = max(0, swrMs)
      self.url = url
      self.etag = etag
      self.lastModified = lastModified
      self.storedAtWallMs = storedAtWallMs
      self.maxAgeMs = clampedMaxAge
      self.swrMs = clampedSwr
      self.mustRevalidate = mustRevalidate
      self.noCache = noCache
      self.immutable = immutable
      self.byteLen = byteLen
      self.policyMaxAgeMs = max(0, policyMaxAgeMs ?? clampedMaxAge)
      self.policySwrMs = max(0, policySwrMs ?? clampedSwr)
      if let staleRemainingMs {
        self.staleRemainingMs = max(0, staleRemainingMs)
      } else {
        self.staleRemainingMs =
          clampedSwr > 0 ? ImageDiskCache.saturatingAdd(clampedMaxAge, clampedSwr) : 0
      }
    }
  }

  struct CachedEntry {
    let meta: EntryMeta
    let data: Data
  }

  enum Freshness {
    case fresh
    case staleWhileRevalidate
    case revalidate
    case expired
  }

  private let dir: URL
  private let maxBytes: Int64
  private let io = DispatchQueue(label: "exact.image.disk", qos: .utility)
  private let lookupQueue = DispatchQueue(
    label: "exact.image.lookup", qos: .userInitiated, attributes: .concurrent)
  private let lock = NSLock()
  private var bytesUntilSweep: Int64 = 0
  private var pendingWrites: [String: Int] = [:]
  private var activeLookups = 0
  private var pendingLookups: [(URL, (CachedEntry?) -> Void)?] = []
  private var lookupHead = 0
  private let maxConcurrentLookups = 4

  init(
    partition: String = "public",
    maxBytes: Int64 = 128 * 1024 * 1024,
    baseDirectory: URL? = nil
  ) {
    let safePart = Self.sanitizePartition(partition)
    let caches =
      baseDirectory
      ?? FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
      ?? FileManager.default.temporaryDirectory
    self.dir = caches.appendingPathComponent("exact-image-cache", isDirectory: true)
      .appendingPathComponent(safePart, isDirectory: true)
    self.maxBytes = max(1, maxBytes)
    let directory = self.dir
    io.async {
      try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    }
  }

  /// Lock-bounded off-main disk lookup (`LLP 1240.005` D1, `P2`, `P6`).
  /// Caps concurrent disk reads at `maxConcurrentLookups` without blocking GCD threads on semaphores,
  /// and runs `completion` directly on `lookupQueue` so cache-miss callers can start `URLSessionDataTask`
  /// off-main without waiting on the main run loop.
  func lookupAsync(_ url: URL, completion: @escaping (CachedEntry?) -> Void) {
    lock.lock()
    // A decoded image can leave memory before its encoded bytes reach disk.
    // Wait for that URL's write without occupying a lookup slot.
    if pendingWrites[url.absoluteString] != nil {
      lock.unlock()
      io.async { self.lookupAsync(url, completion: completion) }
      return
    }
    pendingLookups.append((url, completion))
    lock.unlock()
    drainLookups()
  }

  private func drainLookups() {
    while true {
      lock.lock()
      guard activeLookups < maxConcurrentLookups, lookupHead < pendingLookups.count else {
        if lookupHead > 0 && lookupHead == pendingLookups.count {
          pendingLookups.removeAll(keepingCapacity: true)
          lookupHead = 0
        }
        lock.unlock()
        return
      }
      guard let (url, completion) = pendingLookups[lookupHead] else {
        lookupHead += 1
        continue
      }
      pendingLookups[lookupHead] = nil
      lookupHead += 1
      if lookupHead == pendingLookups.count {
        pendingLookups.removeAll(keepingCapacity: true)
        lookupHead = 0
      } else if lookupHead >= 64 && lookupHead * 2 >= pendingLookups.count {
        pendingLookups.removeFirst(lookupHead)
        lookupHead = 0
      }
      activeLookups += 1
      lock.unlock()
      lookupQueue.async { [weak self] in
        guard let self else {
          completion(nil)
          return
        }
        let entry = self.readEntry(url, deferTouch: true)
        completion(entry)
        self.lock.lock()
        self.activeLookups -= 1
        self.lock.unlock()
        self.drainLookups()
      }
    }
  }

  func lookup(_ url: URL) -> CachedEntry? {
    io.sync { readEntry(url, deferTouch: false) }
  }

  private func readEntry(_ url: URL, deferTouch: Bool) -> CachedEntry? {
    let file = entryURL(for: url.absoluteString)
    guard let raw = try? Data(contentsOf: file),
      let entry = Self.decodeExic(raw),
      entry.meta.url == url.absoluteString
    else { return nil }
    // Touch mtime lazily (at most once per 60 s) to minimize flash writes.
    if let attrs = try? FileManager.default.attributesOfItem(atPath: file.path),
      let mtime = attrs[.modificationDate] as? Date,
      Date().timeIntervalSince(mtime) > 60
    {
      if deferTouch {
        io.async {
          try? FileManager.default.setAttributes(
            [.modificationDate: Date()], ofItemAtPath: file.path)
        }
      } else {
        try? FileManager.default.setAttributes(
          [.modificationDate: Date()], ofItemAtPath: file.path)
      }
    }
    return entry
  }

  func cachedByteCount(for url: URL) -> Int? {
    lookup(url)?.data.count
  }

  func freshness(_ meta: EntryMeta, nowWallMs: Int64, inSessionDelivered: Bool) -> Freshness {
    if meta.immutable { return .fresh }
    let (rawDelta, overflow) = nowWallMs.subtractingReportingOverflow(meta.storedAtWallMs)
    // Clamp against backward wall-clock jumps so TTL never extends past maxAgeMs.
    let delta: Int64
    if overflow || rawDelta < 0 {
      delta = Int64.max
    } else {
      delta = rawDelta
    }
    if !meta.noCache && delta < meta.maxAgeMs {
      return .fresh
    }
    if inSessionDelivered && !meta.mustRevalidate && !meta.noCache {
      return .fresh
    }
    if !meta.mustRevalidate && !meta.noCache && meta.staleRemainingMs > 0
      && delta < meta.staleRemainingMs
    {
      return .staleWhileRevalidate
    }
    if meta.etag != nil || meta.lastModified != nil {
      return .revalidate
    }
    return .expired
  }

  func store(
    _ url: URL,
    response: HTTPURLResponse?,
    data: Data,
    nowWallMs: Int64 = Int64(Date().timeIntervalSince1970 * 1000)
  ) {
    guard !data.isEmpty, data.count <= Self.encodedLimit else { return }
    let headers = Self.extractHeaders(response)
    guard
      let meta = Self.parseMeta(
        url: url.absoluteString, headers: headers, byteLen: data.count, nowWallMs: nowWallMs)
    else { return }
    enqueueWrite(meta, data)
  }

  private func enqueueWrite(_ meta: EntryMeta, _ data: Data) {
    lock.lock()
    pendingWrites[meta.url, default: 0] += 1
    io.async { [self] in
      writeAtomic(target: entryURL(for: meta.url), meta: meta, body: data)
      lock.lock()
      pendingWrites[meta.url]? -= 1
      if pendingWrites[meta.url] == 0 { pendingWrites.removeValue(forKey: meta.url) }
      lock.unlock()
    }
    lock.unlock()
  }

  func storeSync(
    _ url: URL,
    response: HTTPURLResponse?,
    data: Data,
    nowWallMs: Int64 = Int64(Date().timeIntervalSince1970 * 1000)
  ) {
    store(url, response: response, data: data, nowWallMs: nowWallMs)
    io.sync {}
  }

  func refreshMetadata(
    _ url: URL,
    existing: CachedEntry,
    response: HTTPURLResponse?,
    nowWallMs: Int64 = Int64(Date().timeIntervalSince1970 * 1000)
  ) {
    let headers = Self.extractHeaders(response)
    guard
      let merged = Self.parseMeta(
        url: url.absoluteString,
        headers: headers,
        byteLen: existing.data.count,
        nowWallMs: nowWallMs,
        prior: existing.meta)
    else {
      remove(url)
      return
    }
    enqueueWrite(merged, existing.data)
  }

  func remove(_ url: URL) {
    let target = entryURL(for: url.absoluteString)
    io.async { try? FileManager.default.removeItem(at: target) }
  }

  func wipe() {
    let directory = dir
    io.async {
      if let files = try? FileManager.default.contentsOfDirectory(
        at: directory, includingPropertiesForKeys: nil)
      {
        for f in files { try? FileManager.default.removeItem(at: f) }
      }
    }
  }

  func currentDiskUsage() -> Int64 {
    guard
      let files = try? FileManager.default.contentsOfDirectory(
        at: dir, includingPropertiesForKeys: [.fileSizeKey])
    else { return 0 }
    var total: Int64 = 0
    for f in files where f.pathExtension == "exic" {
      let sz = max(0, Int64((try? f.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0))
      total = Self.saturatingAdd(total, sz)
    }
    return total
  }

  private func writeAtomic(target: URL, meta: EntryMeta, body: Data) {
    let payload = Self.encodeExic(meta: meta, body: body)
    let tmp = dir.appendingPathComponent(
      "\(target.lastPathComponent).\(getpid()).\(UUID().uuidString).tmp")
    do {
      try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
      try payload.write(to: tmp)
      guard rename(tmp.path, target.path) == 0 else {
        try? FileManager.default.removeItem(at: tmp)
        return
      }
    } catch {
      try? FileManager.default.removeItem(at: tmp)
      return
    }

    // Charge replacements in full until the next scan reconciles the directory.
    bytesUntilSweep = max(0, bytesUntilSweep - Int64(payload.count))
    guard bytesUntilSweep == 0 else { return }
    guard
      let urls = try? FileManager.default.contentsOfDirectory(
        at: dir, includingPropertiesForKeys: [.fileSizeKey, .contentModificationDateKey])
    else { return }
    var items: [(URL, Int64, Date)] = []
    var total: Int64 = 0
    for u in urls where u.pathExtension == "exic" {
      let rv = try? u.resourceValues(forKeys: [.fileSizeKey, .contentModificationDateKey])
      let sz = max(0, Int64(rv?.fileSize ?? 0))
      let dt = rv?.contentModificationDate ?? .distantPast
      items.append((u, sz, dt))
      total = Self.saturatingAdd(total, sz)
    }
    // Limit the gap between checks for writes by other sessions.
    defer { bytesUntilSweep = min(max(0, maxBytes - total), maxBytes / 8) }
    guard total > maxBytes else { return }
    let target = (maxBytes / 5) * 4 + ((maxBytes % 5) * 4) / 5
    items.sort { $0.2 != $1.2 ? $0.2 < $1.2 : $0.0.lastPathComponent < $1.0.lastPathComponent }
    for (u, sz, _) in items {
      guard total > target else { break }
      if (try? FileManager.default.removeItem(at: u)) != nil {
        total = max(0, total - sz)
      }
    }
  }

  private static let hexDigits: [UInt8] = Array("0123456789abcdef".utf8)

  private func entryURL(for urlString: String) -> URL {
    var copy = urlString
    let digest = copy.withUTF8 { SHA256.hash(data: UnsafeRawBufferPointer($0)) }
    let filename = String(unsafeUninitializedCapacity: 69) { out in
      var i = 0
      for b in digest {
        out[i] = Self.hexDigits[Int(b >> 4)]
        out[i + 1] = Self.hexDigits[Int(b & 0x0F)]
        i += 2
      }
      out[64] = 0x2E
      out[65] = 0x65
      out[66] = 0x78
      out[67] = 0x69
      out[68] = 0x63
      return 69
    }
    return dir.appendingPathComponent(filename, isDirectory: false)
  }

  static func sanitizePartition(_ raw: String) -> String {
    let filtered = raw.lowercased().filter {
      ($0 >= "a" && $0 <= "z") || ($0 >= "0" && $0 <= "9") || $0 == "_" || $0 == "-"
    }
    let trimmed = String(filtered.prefix(64))
    return trimmed.isEmpty ? "public" : trimmed
  }

  private static func extractHeaders(_ response: HTTPURLResponse?) -> [(String, String)] {
    guard let fields = response?.allHeaderFields else { return [] }
    return fields.map { (String(describing: $0.key), String(describing: $0.value)) }
  }

  private static func trimBytes(
    _ buf: UnsafeBufferPointer<UInt8>, _ loIn: Int, _ hiIn: Int, quotes: Bool = false
  ) -> (Int, Int) {
    var lo = loIn
    var hi = hiIn
    while lo < hi && (buf[lo] == 0x20 || buf[lo] == 0x09 || (quotes && buf[lo] == 0x22)) { lo += 1 }
    while hi > lo && (buf[hi - 1] == 0x20 || buf[hi - 1] == 0x09 || (quotes && buf[hi - 1] == 0x22))
    { hi -= 1 }
    return (lo, hi)
  }

  private static func asciiEq(
    _ buf: UnsafeBufferPointer<UInt8>, _ lo: Int, _ hi: Int, _ lower: StaticString
  ) -> Bool {
    guard hi - lo == lower.utf8CodeUnitCount else { return false }
    return lower.withUTF8Buffer { t in
      for i in 0..<t.count {
        var b = buf[lo + i]
        if b >= 0x41 && b <= 0x5A { b &+= 32 }
        if b != t[i] { return false }
      }
      return true
    }
  }

  private static func parseDeltaSecondsMs(
    _ buf: UnsafeBufferPointer<UInt8>, _ lo: Int, _ hi: Int
  ) -> Int64? {
    guard lo < hi else { return nil }
    var acc: UInt64 = 0
    var overflow = false
    for i in lo..<hi {
      let b = buf[i]
      guard b >= 48 && b <= 57 else { return nil }
      if !overflow {
        let (m, o1) = acc.multipliedReportingOverflow(by: 10)
        let (s, o2) = m.addingReportingOverflow(UInt64(b - 48))
        if o1 || o2 { overflow = true } else { acc = s }
      }
    }
    return overflow ? Int64.max : saturatingSecondsToMs(acc)
  }

  static func parseMeta(
    url: String, headers: [(String, String)], byteLen: Int, nowWallMs: Int64,
    prior: EntryMeta? = nil
  ) -> EntryMeta? {
    var hasCacheControl = false
    var noStore = false
    var ccNoCache = false
    var ccMustRevalidate = false
    var ccImmutable = false
    var ccMaxAgeMs: Int64 = 0
    var ccSwrMs: Int64 = 0
    var ageMs: Int64 = 0
    var etag = prior?.etag
    var lastModified = prior?.lastModified

    for (rawName, rawVal) in headers {
      var nc = rawName
      var vc = rawVal
      let kind: Int = nc.withUTF8 { nb in
        if asciiEq(nb, 0, nb.count, "vary") { return 1 }
        if asciiEq(nb, 0, nb.count, "cache-control") { return 2 }
        if asciiEq(nb, 0, nb.count, "age") { return 3 }
        if asciiEq(nb, 0, nb.count, "etag") { return 4 }
        if asciiEq(nb, 0, nb.count, "last-modified") { return 5 }
        return 0
      }
      if kind == 0 { continue }
      let refused: Bool = vc.withUTF8 { vb in
        switch kind {
        case 1:
          var s = 0
          for i in 0...vb.count where i == vb.count || vb[i] == 0x2C {
            let (a, b) = trimBytes(vb, s, i)
            if asciiEq(vb, a, b, "*") || asciiEq(vb, a, b, "authorization")
              || asciiEq(vb, a, b, "cookie")
            {
              return true
            }
            s = i + 1
          }
        case 2:
          hasCacheControl = true
          var s = 0
          for i in 0...vb.count where i == vb.count || vb[i] == 0x2C {
            let (a, b) = trimBytes(vb, s, i)
            if asciiEq(vb, a, b, "no-store") {
              noStore = true
            } else if asciiEq(vb, a, b, "no-cache") {
              ccNoCache = true
            } else if asciiEq(vb, a, b, "must-revalidate") {
              ccMustRevalidate = true
            } else if asciiEq(vb, a, b, "immutable") {
              ccImmutable = true
            } else if let eq = (a..<b).first(where: { vb[$0] == 0x3D }) {
              let (ka, kb) = trimBytes(vb, a, eq)
              let (va, vb2) = trimBytes(vb, eq + 1, b, quotes: true)
              if asciiEq(vb, ka, kb, "no-cache") {
                ccNoCache = true
              } else if let ms = parseDeltaSecondsMs(vb, va, vb2) {
                if asciiEq(vb, ka, kb, "max-age") {
                  ccMaxAgeMs = ms
                } else if asciiEq(vb, ka, kb, "stale-while-revalidate") {
                  ccSwrMs = ms
                }
              }
            }
            s = i + 1
          }
        case 3:
          let (a, b) = trimBytes(vb, 0, vb.count)
          if let ms = parseDeltaSecondsMs(vb, a, b) { ageMs = ms }
        case 4, 5:
          let (a, b) = trimBytes(vb, 0, vb.count)
          if a < b {
            let str =
              (a == 0 && b == vb.count) ? rawVal : String(decoding: vb[a..<b], as: UTF8.self)
            if kind == 4 { etag = str } else { lastModified = str }
          }
        default: break
        }
        return false
      }
      if refused { return nil }
    }
    if noStore { return nil }
    // RFC 9111 §4.3.4: a 304 response replaces supplied header fields and preserves omitted ones.
    let (noCache, mustRevalidate, immutable, policyMaxAgeMs, policySwrMs) =
      (prior != nil && !hasCacheControl)
      ? (
        prior!.noCache, prior!.mustRevalidate, prior!.immutable, prior!.policyMaxAgeMs,
        prior!.policySwrMs
      )
      : (ccNoCache, ccMustRevalidate, ccImmutable, ccMaxAgeMs, ccSwrMs)
    let effectiveMaxAge = saturatingSub(policyMaxAgeMs, ageMs)
    let staleRemaining =
      (mustRevalidate || noCache || policySwrMs == 0)
      ? Int64(0) : saturatingSub(saturatingAdd(policyMaxAgeMs, policySwrMs), ageMs)
    let effectiveSwr =
      (mustRevalidate || noCache || policySwrMs == 0)
      ? Int64(0) : saturatingSub(staleRemaining, effectiveMaxAge)
    return EntryMeta(
      url: url,
      etag: etag,
      lastModified: lastModified,
      storedAtWallMs: nowWallMs,
      maxAgeMs: effectiveMaxAge,
      swrMs: effectiveSwr,
      mustRevalidate: mustRevalidate,
      noCache: noCache,
      immutable: immutable,
      byteLen: byteLen,
      policyMaxAgeMs: policyMaxAgeMs,
      policySwrMs: policySwrMs,
      staleRemainingMs: staleRemaining)
  }

  private static func saturatingAdd(_ a: Int64, _ b: Int64) -> Int64 {
    let (sum, overflow) = a.addingReportingOverflow(b)
    if overflow { return b >= 0 ? Int64.max : Int64.min }
    return sum
  }

  private static func saturatingSub(_ a: Int64, _ b: Int64) -> Int64 {
    if a <= b { return 0 }
    let (diff, overflow) = a.subtractingReportingOverflow(b)
    return overflow ? Int64.max : max(0, diff)
  }

  private static func saturatingSecondsToMs(_ secs: UInt64) -> Int64 {
    let (ms, overflow) = secs.multipliedReportingOverflow(by: 1000)
    if overflow || ms > UInt64(Int64.max) { return Int64.max }
    return Int64(ms)
  }

  private static func encodeExic(meta: EntryMeta, body: Data) -> Data {
    let flags =
      "\(meta.mustRevalidate ? "1" : "0")\(meta.noCache ? "1" : "0")\(meta.immutable ? "1" : "0")"
    let metaStr =
      "\(meta.url)\n\(meta.etag ?? "")\n\(meta.lastModified ?? "")\n\(meta.storedAtWallMs)\n\(meta.maxAgeMs)\n\(meta.swrMs)\n\(flags)\n\(meta.policyMaxAgeMs)\n\(meta.policySwrMs)\n\(meta.staleRemainingMs)"
    let metaBytes = Data(metaStr.utf8)
    var out = Data(capacity: 10 + metaBytes.count + body.count)
    out.append(contentsOf: [0x45, 0x58, 0x49, 0x43])  // "EXIC"
    var ver: UInt16 = 1
    withUnsafeBytes(of: &ver) { out.append(contentsOf: $0) }
    var mlen = UInt32(metaBytes.count).littleEndian
    withUnsafeBytes(of: &mlen) { out.append(contentsOf: $0) }
    out.append(metaBytes)
    out.append(body)
    return out
  }

  static func decodeImage(_ source: CGImageSource?, limit: (CGSize) -> CGFloat) throws
    -> (CGImage, CGSize)
  {
    try ImagePixels.decode(source, limit: limit)
  }

  // Only a bundle lookup can fall back to a named UIKit asset.
  static func decodeAsset(_ name: String, appFile: Bool, bucket: Int) throws -> LoadedImage? {
    func decode(_ source: CGImageSource?, scale: CGFloat = 1) throws -> LoadedImage {
      let (cg, size) = try decodeImage(source) {
        min(CGFloat(bucket), max($0.width, $0.height))
      }
      let natural = CGSize(width: size.width / scale, height: size.height / scale)
      return LoadedImage(cg, natural: natural, mode: .automatic)
    }
    if appFile {
      let files = ImagePixels.AppFiles(home: NSHomeDirectory(), mac: nil)
      return try decode(files.source(name))
    }
    if let source = try imageDataURL(name, limit: encodedLimit) { return try decode(source) }
    // A computed source can supply a scheme absent from the plan.
    let scheme = name.utf8.drop(while: { $0 == UInt8(ascii: " ") }).prefix(5)
    if String(decoding: scheme, as: UTF8.self).lowercased() == "data:" {
      throw URLError(.unsupportedURL)
    }
    if name.suffix(4).lowercased() == ".svg" {
      for (suffix, scale) in [(".3x.png", 3), (".png", 1)] {
        if let url = Bundle.main.url(
          forResource: "ExactImages/\(name)\(suffix)", withExtension: nil)
        {
          return try decode(CGImageSourceCreateWithURL(url as CFURL, nil), scale: CGFloat(scale))
        }
      }
    }
    guard let url = Bundle.main.url(forResource: name, withExtension: nil) else { return nil }
    return try? decode(CGImageSourceCreateWithURL(url as CFURL, nil))
  }

  static func decodeRemote(_ data: Data, pixels: CGSize, fit: UInt32, scale: CGFloat) throws
    -> LoadedImage
  {
    let (cg, natural) = try ImagePixels.decode(ImagePixels.source(data), pixels: pixels, fit: fit)
    if fit == 4 {
      let safeScale = (scale.isFinite && scale > 0) ? scale : 1.0
      let boxW = max(1, pixels.width.isFinite ? pixels.width : 1)
      let boxH = max(1, pixels.height.isFinite ? pixels.height : 1)
      let cropW = min(natural.width, boxW)
      let cropH = min(natural.height, boxH)
      let rect = CGRect(
        x: (natural.width - cropW) / 2, y: (natural.height - cropH) / 2,
        width: cropW, height: cropH
      ).integral
      guard rect.width > 0, rect.height > 0, let crop = cg.cropping(to: rect),
        let context = CGContext(
          data: nil, width: max(1, Int(ceil(rect.width))),
          height: max(1, Int(ceil(rect.height))), bitsPerComponent: 8, bytesPerRow: 0,
          space: CGColorSpaceCreateDeviceRGB(),
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
      else { throw NSError(domain: "image crop cannot be allocated", code: 1) }
      context.draw(crop, in: CGRect(x: 0, y: 0, width: context.width, height: context.height))
      guard let visible = context.makeImage() else {
        throw NSError(domain: "image crop cannot be retained", code: 1)
      }
      return LoadedImage(visible, natural: natural, mode: .alwaysOriginal, scale: safeScale)
    }
    return LoadedImage(cg, natural: natural, mode: .alwaysOriginal)
  }

  static func makeRequest(_ url: URL, revalidating: CachedEntry? = nil) -> URLRequest {
    var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
    request.setValue(
      "image/avif,image/webp,image/png,image/jpeg,*/*;q=0.8", forHTTPHeaderField: "Accept")
    if let rev = revalidating {
      if let etag = rev.meta.etag { request.setValue(etag, forHTTPHeaderField: "If-None-Match") }
      if let lm = rev.meta.lastModified {
        request.setValue(lm, forHTTPHeaderField: "If-Modified-Since")
      }
    }
    return request
  }

  static func decodeExic(_ raw: Data) -> CachedEntry? {
    let parsed: (EntryMeta, Int)? = raw.withUnsafeBytes { buf -> (EntryMeta, Int)? in
      guard buf.count >= 10, buf[0] == 0x45, buf[1] == 0x58, buf[2] == 0x49, buf[3] == 0x43,
        (UInt16(buf[4]) | (UInt16(buf[5]) << 8)) == 1
      else { return nil }
      let metaLen = Int(buf[6]) | (Int(buf[7]) << 8) | (Int(buf[8]) << 16) | (Int(buf[9]) << 24)
      guard metaLen > 0, 10 + metaLen <= buf.count else { return nil }
      let m = UnsafeBufferPointer(rebasing: buf.bindMemory(to: UInt8.self)[10..<(10 + metaLen)])
      var pos = 0
      func nextLine() -> (Int, Int)? {
        guard pos <= m.count else { return nil }
        let lo = pos
        while pos < m.count && m[pos] != 0x0A { pos += 1 }
        let hi = pos
        pos += 1
        return (lo, hi)
      }
      func parseI64(_ r: (Int, Int)) -> Int64? {
        var p = r.0
        guard p < r.1 else { return nil }
        let neg = m[p] == 0x2D
        if neg { p += 1 }
        guard p < r.1 else { return nil }
        var acc: UInt64 = 0
        while p < r.1 {
          let b = m[p]
          guard b >= 48 && b <= 57 else { return nil }
          let (mul, o1) = acc.multipliedReportingOverflow(by: 10)
          let (sum, o2) = mul.addingReportingOverflow(UInt64(b - 48))
          if o1 || o2 { return nil }
          acc = sum
          p += 1
        }
        if neg {
          return acc == UInt64(Int64.max) + 1
            ? Int64.min : (acc <= UInt64(Int64.max) ? -Int64(acc) : nil)
        }
        return acc <= UInt64(Int64.max) ? Int64(acc) : nil
      }
      func str(_ r: (Int, Int)) -> String? {
        r.0 == r.1 ? "" : String(bytes: m[r.0..<r.1], encoding: .utf8)
      }
      guard let r0 = nextLine(), let r1 = nextLine(), let r2 = nextLine(),
        let r3 = nextLine(), let r4 = nextLine(), let r5 = nextLine(), let r6 = nextLine(),
        r6.1 - r6.0 >= 3, let url = str(r0), let etagRaw = str(r1), let lmRaw = str(r2),
        let storedAt = parseI64(r3), let maxAge = parseI64(r4), let swr = parseI64(r5)
      else { return nil }
      let clampedMaxAge = max(0, maxAge)
      let clampedSwr = max(0, swr)
      let policyMaxAge = nextLine().flatMap(parseI64).map { max(0, $0) } ?? clampedMaxAge
      let policySwr = nextLine().flatMap(parseI64).map { max(0, $0) } ?? clampedSwr
      let staleRemaining = nextLine().flatMap(parseI64).map { max(0, $0) }
      let meta = EntryMeta(
        url: url, etag: etagRaw.isEmpty ? nil : etagRaw, lastModified: lmRaw.isEmpty ? nil : lmRaw,
        storedAtWallMs: storedAt, maxAgeMs: clampedMaxAge, swrMs: clampedSwr,
        mustRevalidate: m[r6.0] == 0x31, noCache: m[r6.0 + 1] == 0x31,
        immutable: m[r6.0 + 2] == 0x31, byteLen: buf.count - (10 + metaLen),
        policyMaxAgeMs: policyMaxAge, policySwrMs: policySwr, staleRemainingMs: staleRemaining)
      return (meta, 10 + metaLen)
    }
    guard let (meta, bodyOffset) = parsed else { return nil }
    return CachedEntry(meta: meta, data: raw[(raw.startIndex + bodyOffset)..<raw.endIndex])
  }
}
