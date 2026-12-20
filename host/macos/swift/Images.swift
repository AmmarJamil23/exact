import AppKit
import CoreGraphics
import CryptoKit
import Darwin
import Foundation
import ImageIO
import QuartzCore

// Each loader owns one session. Its delegate limits encoded bytes before decode (LLP 1240.003).
final class MacImageSessionDelegate: NSObject, URLSessionDataDelegate, @unchecked Sendable {
  private let lock = NSLock()
  private var buffers: [Int: Data] = [:], responses: [Int: HTTPURLResponse] = [:]
  private var refusals: [Int: Error] = [:],
    handlers: [Int: (Data?, HTTPURLResponse?, Error?) -> Void] = [:]
  func register(
    _ task: URLSessionDataTask, done: @escaping (Data?, HTTPURLResponse?, Error?) -> Void
  ) {
    lock.withLock { (handlers[task.taskIdentifier], buffers[task.taskIdentifier]) = (done, Data()) }
  }
  func urlSession(
    _ session: URLSession, task: URLSessionTask,
    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
    completionHandler: @escaping (URLRequest?) -> Void
  ) {
    lock.withLock {
      refusals[task.taskIdentifier] = NSError(
        domain: "redirect-admission: image redirect refused", code: response.statusCode)
    }
    completionHandler(nil)
  }
  func urlSession(
    _ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse,
    completionHandler: @escaping (URLSession.ResponseDisposition) -> Void
  ) {
    let (id, expected) = (dataTask.taskIdentifier, response.expectedContentLength)
    lock.withLock {
      responses[id] = response as? HTTPURLResponse
      if expected > 0 { buffers[id]?.reserveCapacity(min(Int(expected), 512 << 10)) }
    }
    completionHandler(.allow)
  }
  func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
    let id = dataTask.taskIdentifier
    let cancel = lock.withLock { () -> Bool in
      if refusals[id] != nil { return false }
      let next = (buffers[id]?.count ?? 0) + data.count
      if next > ImagePixels.encodedLimit {
        refusals[id] = NSError(
          domain: "body-ceiling: image response \(next) exceeds \(ImagePixels.encodedLimit)",
          code: 413)
        buffers.removeValue(forKey: id)
        return true
      }
      buffers[id, default: Data()].append(data)
      return false
    }
    if cancel { dataTask.cancel() }
  }
  func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
    let id = task.taskIdentifier
    let (done, buf, resp, refusal) = lock.withLock {
      let result = (
        handlers.removeValue(forKey: id), buffers.removeValue(forKey: id),
        responses.removeValue(forKey: id), refusals.removeValue(forKey: id)
      )
      if handlers.isEmpty && buffers.isEmpty { compactLocked() }
      return result
    }
    done?(refusal == nil && error == nil ? buf : nil, resp, refusal ?? error)
  }
  func compact() { lock.withLock { compactLocked() } }
  private func compactLocked() {
    compactMacDict(&buffers, floor: 32)
    compactMacDict(&responses, floor: 32)
    compactMacDict(&refusals, floor: 32)
    compactMacDict(&handlers, floor: 32)
  }
}

final class MacLoadedImage {
  let cgImage: CGImage
  let natural: CGSize
  let decodedOnMain = Thread.isMainThread
  init(cgImage: CGImage, natural: CGSize) { (self.cgImage, self.natural) = (cgImage, natural) }
  var bytes: Int { cgImage.bytesPerRow * cgImage.height }
}

final class MacImageLoader {
  private struct CacheKey: Hashable {
    let source: String
    let bundled: Bool
    let pixels: CGSize
    let fit: UInt32
    init(_ source: String, _ pixels: CGSize, _ fit: UInt32, bundled: Bool = false) {
      (self.source, self.bundled, self.fit) = (source, bundled, fit)
      self.pixels = CGSize(width: ceil(pixels.width), height: ceil(pixels.height))
    }
    static func == (a: Self, b: Self) -> Bool {
      a.bundled == b.bundled && a.fit == b.fit && a.pixels == b.pixels
        && a.source.utf8.elementsEqual(b.source.utf8)
    }
  }
  private final class Flight {
    typealias Waiter = (
      pixels: CGSize, key: CacheKey, done: (Result<MacLoadedImage, Error>) -> Void
    )
    let lock = NSLock()
    var task: URLSessionDataTask?, data: Data?, diskFile: URL?
    var pendingMeta: DiskMeta?
    var cancelled = false, decoding = false
    var waiters: [UUID: Waiter] = [:]
    func start(_ task: URLSessionDataTask) {
      let stopped = lock.withLock { () -> Bool in
        if cancelled { return true }
        self.task = task
        return false
      }
      if stopped { task.cancel() } else { task.resume() }
    }
    func finishGroup(matching key: CacheKey) -> [Waiter] {
      lock.withLock {
        decoding = false
        return waiters.compactMap { $0.value.key == key ? $0.key : nil }.compactMap {
          waiters.removeValue(forKey: $0)
        }
      }
    }
  }
  private struct DiskMeta {
    let url: String
    let storedAtWallMs, maxAgeMs: Int64
    let noCache, mustRevalidate, immutable: Bool
  }
  private let decodeQueue = DispatchQueue(
    label: "exact.macos.image.decode", qos: .userInitiated, attributes: .concurrent)
  private let diskQueue = DispatchQueue(label: "exact.macos.image.disk", qos: .utility)
  // Only the serial disk queue resolves the cache path or starts HTTP.
  private lazy var cacheDir: URL = {
    let caches =
      FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
      ?? FileManager.default.temporaryDirectory
    let bundlePart = MacImageLoader.sanitizeCachePart(Bundle.main.bundleIdentifier ?? "exact-macos")
    return
      caches
      .appendingPathComponent("exact-macos-image-cache", isDirectory: true)
      .appendingPathComponent(bundlePart, isDirectory: true)
  }()
  private lazy var delegate = MacImageSessionDelegate()
  private var session: URLSession?
  private let diskLimitBytes: Int64 = 128 * 1024 * 1024
  private var diskWriteCount = 0
  private var flights: [URL: Flight] = [:]
  // The dictionary owns the entries. Reordering a hit never scans other images.
  private final class Entry {
    let key: CacheKey
    let image: MacLoadedImage
    unowned(unsafe) var older: Entry?, newer: Entry?
    init(_ key: CacheKey, _ image: MacLoadedImage) { (self.key, self.image) = (key, image) }
  }
  private var decoded: [CacheKey: Entry] = [:], oldest: Entry?, newest: Entry?, decodedBytes = 0
  private let decodedLimit: Int, pressure: DispatchSourceMemoryPressure
  var originOverride = ""
  init(decodedLimit: Int = 48 * 1024 * 1024) {
    self.decodedLimit = max(1, decodedLimit)
    pressure = DispatchSource.makeMemoryPressureSource(
      eventMask: [.warning, .critical], queue: .main)
    pressure.setEventHandler { [weak self] in self.map { $0.trimForPressure($0.pressure.data) } }
    pressure.resume()
  }
  func trimForPressure(_ event: DispatchSource.MemoryPressureEvent) {
    let critical = event.contains(.critical)
    trimDecoded(to: critical ? 0 : decodedLimit / 4)
    if critical { releaseMacAllocatorPages() }
  }
  private func remoteSession() -> URLSession {
    if let session { return session }
    let cfg = URLSessionConfiguration.ephemeral
    (cfg.urlCache, cfg.httpCookieStorage, cfg.urlCredentialStorage) = (nil, nil, nil)
    cfg.requestCachePolicy = .reloadIgnoringLocalCacheData
    (
      cfg.timeoutIntervalForRequest, cfg.timeoutIntervalForResource,
      cfg.httpMaximumConnectionsPerHost
    ) = (20, 60, 12)
    let session = URLSession(configuration: cfg, delegate: delegate, delegateQueue: nil)
    self.session = session
    return session
  }
  deinit {
    pressure.cancel()
    session?.invalidateAndCancel()
  }
  private static func sanitizeCachePart(_ raw: String) -> String {
    let clean = raw.lowercased().filter {
      ($0 >= "a" && $0 <= "z") || ($0 >= "0" && $0 <= "9") || $0 == "." || $0 == "-" || $0 == "_"
    }
    return clean.isEmpty ? "exact-macos" : String(clean.prefix(64))
  }
  private func unlink(_ entry: Entry) {
    let (older, newer) = (entry.older, entry.newer)
    if let older { older.newer = newer } else { oldest = newer }
    if let newer { newer.older = older } else { newest = older }
    (entry.older, entry.newer) = (nil, nil)
  }
  private func append(_ entry: Entry) {
    (entry.older, entry.newer) = (newest, nil)
    newest?.newer = entry
    newest = entry
    if oldest == nil { oldest = entry }
  }
  private func cachedImage(_ key: CacheKey) -> MacLoadedImage? {
    guard let entry = decoded[key] else { return nil }
    if entry !== newest {
      unlink(entry)
      append(entry)
    }
    return entry.image
  }
  private func evict(_ entry: Entry) {
    unlink(entry)
    decoded.removeValue(forKey: entry.key)
    decodedBytes -= entry.image.bytes
  }
  private func remember(_ img: MacLoadedImage, _ key: CacheKey) {
    if let old = decoded[key] { evict(old) }
    let bytes = img.bytes
    guard bytes <= decodedLimit else { return }
    while decodedBytes > decodedLimit - bytes, let oldest { evict(oldest) }
    let entry = Entry(key, img)
    decoded[key] = entry
    append(entry)
    decodedBytes += bytes
  }
  private static let hexDigits: [UInt8] = Array("0123456789abcdef".utf8)
  private func diskFile(for url: URL) -> URL {
    var raw = url.absoluteString
    let digest = raw.withUTF8 { SHA256.hash(data: UnsafeRawBufferPointer($0)) }
    let file = String(unsafeUninitializedCapacity: 69) { dst in
      let hex = Self.hexDigits
      var i = 0
      for b in digest {
        (dst[i], dst[i + 1]) = (hex[Int(b >> 4)], hex[Int(b & 0xF)])
        i += 2
      }
      (dst[64], dst[65], dst[66], dst[67], dst[68]) = (0x2E, 0x65, 0x78, 0x69, 0x63)
      return 69
    }
    return cacheDir.appendingPathComponent(file)
  }
  func trimDecoded(to limit: Int = 0) {
    let cap = max(0, limit)
    while decodedBytes > cap, let oldest { evict(oldest) }
    compactMacDict(&decoded, floor: 64)
  }
  func trimForIdle() {
    trimDecoded(to: min(decodedLimit, 4 << 20))
    compactMacDict(&flights, floor: 32)
    compactMacDict(&assetWaiters, floor: 32)
    if session != nil { delegate.compact() }
  }
  private static func parseDiskMeta(
    url: String, response: HTTPURLResponse?, nowWallMs: Int64
  ) -> DiskMeta? {
    var (noStore, noCache, mustRevalidate, immutable) = (false, false, false, false)
    var (maxAgeMs, ageMs): (Int64, Int64) = (0, 0)
    func toMs(_ secs: UInt64) -> Int64 {
      let (ms, ov) = secs.multipliedReportingOverflow(by: 1000)
      return (ov || ms > UInt64(Int64.max)) ? Int64.max : Int64(ms)
    }
    func trim(_ s: Substring, q: Bool = false) -> Substring {
      var (a, b) = (s.startIndex, s.endIndex)
      let skip: (UInt8) -> Bool = { $0 == 0x20 || $0 == 0x09 || (q && $0 == 0x22) }
      while a < b, let u = s[a].asciiValue, skip(u) { s.formIndex(after: &a) }
      while b > a, let p = Optional(s.index(before: b)), let u = s[p].asciiValue, skip(u) { b = p }
      return s[a..<b]
    }
    @inline(__always) func eqCI(_ s: Substring, _ lit: StaticString) -> Bool {
      let u = s.utf8
      guard u.count == lit.utf8CodeUnitCount else { return false }
      return lit.withUTF8Buffer { t in
        var i = 0
        for b in u {
          if ((b >= 65 && b <= 90) ? b + 32 : b) != t[i] { return false }
          i += 1
        }
        return true
      }
    }
    for (rawK, rawV) in response?.allHeaderFields ?? [:] {
      let (k, v) = ((rawK as? String) ?? "\(rawK)", (rawV as? String) ?? "\(rawV)")
      if eqCI(k[...], "vary") {
        for tok in v.split(separator: ",") {
          let t = trim(tok)
          if eqCI(t, "*") || eqCI(t, "authorization") || eqCI(t, "cookie") { return nil }
        }
      } else if eqCI(k[...], "cache-control") {
        for part in v.split(separator: ",") {
          let d = trim(part)
          if eqCI(d, "no-store") {
            noStore = true
          } else if eqCI(d, "no-cache") {
            noCache = true
          } else if eqCI(d, "must-revalidate") {
            mustRevalidate = true
          } else if eqCI(d, "immutable") {
            immutable = true
          } else if let eq = d.firstIndex(of: "=") {
            let dk = trim(d[..<eq])
            if eqCI(dk, "no-cache") {
              noCache = true
            } else if eqCI(dk, "max-age"),
              let secs = UInt64(trim(d[d.index(after: eq)...], q: true))
            {
              maxAgeMs = toMs(secs)
            }
          }
        }
      } else if eqCI(k[...], "age"), let secs = UInt64(trim(v[...])) {
        ageMs = toMs(secs)
      }
    }
    if noStore { return nil }
    let effectiveMaxAge = maxAgeMs > ageMs ? (maxAgeMs - ageMs) : 0
    if !immutable && (noCache || effectiveMaxAge <= 0) { return nil }
    return DiskMeta(
      url: url, storedAtWallMs: nowWallMs, maxAgeMs: effectiveMaxAge,
      noCache: noCache, mustRevalidate: mustRevalidate, immutable: immutable)
  }
  private static func encodeExic(meta: DiskMeta, body: Data) -> Data {
    let flags =
      "\(meta.mustRevalidate ? "1" : "0")\(meta.noCache ? "1" : "0")\(meta.immutable ? "1" : "0")"
    let metaBytes = Data("\(meta.url)\n\(meta.storedAtWallMs)\n\(meta.maxAgeMs)\n\(flags)".utf8)
    var out = Data(capacity: 10 + metaBytes.count + body.count)
    out.append(contentsOf: [0x45, 0x58, 0x49, 0x43])
    var (ver, mlen): (UInt16, UInt32) = (1, UInt32(metaBytes.count).littleEndian)
    withUnsafeBytes(of: &ver) { out.append(contentsOf: $0) }
    withUnsafeBytes(of: &mlen) { out.append(contentsOf: $0) }
    out.append(metaBytes)
    out.append(body)
    return out
  }
  private static func decodeFreshExic(_ raw: Data, expectedURL: String, nowWallMs: Int64) -> Data? {
    let base = raw.startIndex
    guard raw.count >= 10, raw[base] == 0x45, raw[base + 1] == 0x58, raw[base + 2] == 0x49,
      raw[base + 3] == 0x43, (UInt16(raw[base + 4]) | (UInt16(raw[base + 5]) << 8)) == 1
    else { return nil }
    let metaLen =
      Int(raw[base + 6]) | (Int(raw[base + 7]) << 8) | (Int(raw[base + 8]) << 16)
      | (Int(raw[base + 9]) << 24)
    let bodyStart = base + 10 + metaLen
    guard metaLen > 0, bodyStart < raw.endIndex else { return nil }
    let valid = raw[(base + 10)..<bodyStart].withUnsafeBytes { buf -> Bool in
      guard let p = buf.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return false }
      let n = buf.count
      func nl(_ from: Int) -> Int? { (from..<n).first { p[$0] == 0x0A } }
      func parseI64(_ lo: Int, _ hi: Int) -> Int64? {
        guard lo < hi else { return nil }
        let neg = p[lo] == 0x2D
        var (i, val) = (neg ? lo + 1 : lo, Int64(0))
        guard i < hi else { return nil }
        while i < hi {
          let d = p[i]
          guard d >= 0x30 && d <= 0x39 else { return nil }
          let (m, ov1) = val.multipliedReportingOverflow(by: 10)
          let (nxt, ov2) =
            neg
            ? m.subtractingReportingOverflow(Int64(d - 0x30))
            : m.addingReportingOverflow(Int64(d - 0x30))
          if ov1 || ov2 { return nil }
          val = nxt
          i += 1
        }
        return val
      }
      guard let nl1 = nl(0), let nl2 = nl(nl1 + 1), let nl3 = nl(nl2 + 1),
        (nl(nl3 + 1) ?? n) - (nl3 + 1) >= 3,
        expectedURL.utf8.elementsEqual(UnsafeBufferPointer(start: p, count: nl1)),
        let storedAt = parseI64(nl1 + 1, nl2), let maxAge = parseI64(nl2 + 1, nl3)
      else { return false }
      if p[nl3 + 3] != 0x31 {
        if p[nl3 + 2] == 0x31 || maxAge <= 0 { return false }
        let (delta, overflow) = nowWallMs.subtractingReportingOverflow(storedAt)
        if overflow || delta < 0 || delta >= maxAge { return false }
      }
      return true
    }
    return valid ? raw[bodyStart..<raw.endIndex] : nil
  }
  private func evictDiskCacheIfNeeded() {
    guard
      let urls = try? FileManager.default.contentsOfDirectory(
        at: cacheDir, includingPropertiesForKeys: [.fileSizeKey, .contentModificationDateKey])
    else { return }
    var items: [(URL, Int64, Date)] = []
    var total: Int64 = 0
    for u in urls where u.pathExtension == "exic" {
      autoreleasepool {
        let rv = try? u.resourceValues(forKeys: [.fileSizeKey, .contentModificationDateKey])
        let sz = max(0, Int64(rv?.fileSize ?? 0))
        items.append((u, sz, rv?.contentModificationDate ?? .distantPast))
        let (next, ov) = total.addingReportingOverflow(sz)
        total = ov ? Int64.max : next
      }
    }
    guard total > diskLimitBytes else { return }
    let target = (diskLimitBytes / 5) * 4
    items.sort { $0.2 != $1.2 ? $0.2 < $1.2 : $0.0.lastPathComponent < $1.0.lastPathComponent }
    for (u, sz, _) in items {
      guard total > target else { break }
      if (try? FileManager.default.removeItem(at: u)) != nil { total = max(0, total - sz) }
    }
  }
  private func rewriteURL(_ url: URL) -> URL {
    guard !originOverride.isEmpty, let base = URL(string: originOverride),
      var next = URLComponents(url: url, resolvingAgainstBaseURL: false)
    else { return url }
    (next.scheme, next.host, next.port) = (base.scheme, base.host, base.port)
    return next.url ?? url
  }
  static func decodeCGImage(_ source: CGImageSource?, pixels: CGSize, fit: UInt32) throws
    -> MacLoadedImage
  {
    try autoreleasepool {
      let (cg, natural) = try ImagePixels.decode(
        source, pixels: pixels, fit: fit, allowFullImage: true)
      return MacLoadedImage(cgImage: cg, natural: natural)
    }
  }
  @discardableResult
  func loadRemote(
    _ rawURL: URL, pixels: CGSize, fit: UInt32,
    done: @escaping (Result<MacLoadedImage, Error>) -> Void
  ) -> UUID {
    let url = rewriteURL(rawURL)
    let key = CacheKey(url.absoluteString, pixels, fit)
    let ticket = UUID()
    if let cached = cachedImage(key) {
      done(.success(cached))
      return ticket
    }
    if let existing = flights[url] {
      let readyData = existing.lock.withLock { () -> Data? in
        existing.waiters[ticket] = (pixels, key, done)
        return existing.data
      }
      if readyData != nil { decodeNextWaiterGroup(url: url, flight: existing) }
      return ticket
    }
    let flight = Flight()
    flight.waiters[ticket] = (pixels, key, done)
    flights[url] = flight
    diskQueue.async { [weak self, weak flight] in
      guard let self, let flight else { return }
      let file = self.diskFile(for: url)
      let nowWallMs = Int64(Date().timeIntervalSince1970 * 1000)
      if let raw = try? Data(contentsOf: file, options: .mappedIfSafe),
        let diskBytes = Self.decodeFreshExic(
          raw, expectedURL: url.absoluteString, nowWallMs: nowWallMs),
        !diskBytes.isEmpty
      {
        self.decodeAndFinish(url: url, flight: flight, data: diskBytes, fromDisk: true)
        return
      }
      var req = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
      req.setValue(
        "image/avif,image/webp,image/png,image/jpeg,*/*;q=0.8", forHTTPHeaderField: "Accept")
      let task = self.remoteSession().dataTask(with: req)
      self.delegate.register(task) { [weak self, weak flight] data, resp, err in
        guard let self, let flight else { return }
        let code = resp?.statusCode ?? 0
        if err == nil, let data, !data.isEmpty, (200..<300).contains(code) {
          // Defer EXIC disk persistence until `decodeCGImage` succeeds so corrupt HTTP 200 bytes
          // can never poison `ImageDiskCache` across relaunches (`LLP 1240.003`, `Wave 6b Bug #1`).
          let nowMs = Int64(Date().timeIntervalSince1970 * 1000)
          if let meta = Self.parseDiskMeta(
            url: url.absoluteString, response: resp, nowWallMs: nowMs)
          {
            flight.lock.withLock { (flight.pendingMeta, flight.diskFile) = (meta, file) }
          }
          self.decodeAndFinish(url: url, flight: flight, data: data, fromDisk: false)
        } else {
          let failure = err ?? NSError(domain: "image HTTP \(code)", code: code)
          DispatchQueue.main.async {
            if self.flights[url] === flight { self.flights.removeValue(forKey: url) }
            let waiters = flight.lock.withLock { () -> [Flight.Waiter] in
              defer { flight.waiters.removeAll() }
              return Array(flight.waiters.values)
            }
            for w in waiters { w.done(.failure(failure)) }
          }
        }
      }
      flight.start(task)
    }
    return ticket
  }
  private func decodeAndFinish(url: URL, flight: Flight, data: Data, fromDisk _: Bool) {
    flight.lock.withLock { flight.data = data }
    DispatchQueue.main.async { [weak self, weak flight] in
      guard let self, let flight else { return }
      self.decodeNextWaiterGroup(url: url, flight: flight)
    }
  }
  // Recheck the live waiters after delivery. A callback can request
  // another size using the same bytes before it returns.
  private func decodeNextWaiterGroup(url: URL, flight: Flight) {
    guard flights[url] === flight else { return }
    let work = flight.lock.withLock { () -> (Data, Flight.Waiter?)? in
      guard !flight.decoding, let data = flight.data else { return nil }
      let first = flight.waiters.values.first
      flight.decoding = first != nil
      return (data, first)
    }
    guard let (data, maybeFirst) = work else { return }
    guard let first = maybeFirst else {
      flights.removeValue(forKey: url)
      return
    }
    let targetKey = first.key
    if let cached = cachedImage(targetKey) {
      for w in flight.finishGroup(matching: targetKey) { w.done(.success(cached)) }
      decodeNextWaiterGroup(url: url, flight: flight)
      return
    }
    decodeQueue.async { [weak self, weak flight] in
      guard let self, let flight else { return }
      let result = Result {
        try Self.decodeCGImage(ImagePixels.source(data), pixels: first.pixels, fit: targetKey.fit)
      }
      if case .success = result {
        let (meta, file) = flight.lock.withLock { () -> (DiskMeta?, URL?) in
          defer { (flight.pendingMeta, flight.diskFile) = (nil, nil) }
          return (flight.pendingMeta, flight.diskFile)
        }
        if let meta, let file {
          let encoded = Self.encodeExic(meta: meta, body: data)
          let tmp = file.appendingPathExtension("tmp.\(UUID().uuidString)")
          self.diskQueue.async {
            try? FileManager.default.createDirectory(
              at: self.cacheDir, withIntermediateDirectories: true)
            try? encoded.write(to: tmp, options: [])
            _ = try? FileManager.default.replaceItemAt(file, withItemAt: tmp)
            self.diskWriteCount += 1
            if self.diskWriteCount == 1 || self.diskWriteCount % 32 == 0 {
              self.evictDiskCacheIfNeeded()
            }
          }
        }
      }
      DispatchQueue.main.async {
        let callbacks = flight.finishGroup(matching: targetKey)
        if !callbacks.isEmpty, case .success(let loaded) = result {
          self.remember(loaded, targetKey)
        }
        for w in callbacks { w.done(result) }
        self.decodeNextWaiterGroup(url: url, flight: flight)
      }
    }
  }
  func cancel(_ rawURL: URL, _ ticket: UUID) {
    let url = rewriteURL(rawURL)
    guard let flight = flights[url] else { return }
    let (empty, task) = flight.lock.withLock { () -> (Bool, URLSessionDataTask?) in
      flight.waiters.removeValue(forKey: ticket)
      let empty = flight.waiters.isEmpty
      if empty { flight.cancelled = true }
      return (empty, empty ? flight.task : nil)
    }
    if empty {
      flights.removeValue(forKey: url)
      task?.cancel()
    }
  }
  private var assetWaiters: [CacheKey: [(Result<MacLoadedImage, Error>) -> Void]] = [:]
  private lazy var appFiles = ImagePixels.AppFiles(
    home: NSHomeDirectory(), mac: (Bundle.main.bundleIdentifier ?? "", NSTemporaryDirectory()))
  var hasPendingLoads: Bool { !flights.isEmpty || !assetWaiters.isEmpty }
  func loadBundledAsset(
    _ relPath: String, pixels: CGSize, fit: UInt32 = 0,
    done: @escaping (Result<MacLoadedImage, Error>) -> Void
  ) {
    let appFile = relPath.utf8.starts(with: "app:/".utf8)
    // A file can change while another request for the same path is in flight.
    let key = CacheKey(appFile ? "app:/\(UUID())" : relPath, pixels, fit, bundled: true)
    if !appFile, let cached = cachedImage(key) {
      done(.success(cached))
      return
    }
    assetWaiters[key, default: []].append(done)
    guard assetWaiters[key]?.count == 1 else { return }
    let queue = appFile ? diskQueue : decodeQueue
    queue.async { [weak self] in
      guard let self else { return }
      let result = Result {
        let source: CGImageSource?
        if appFile {
          source = try self.appFiles.source(relPath)
        } else {
          guard let dir = Bundle.main.resourceURL else { throw CocoaError(.fileNoSuchFile) }
          source =
            try imageDataURL(relPath, limit: ImagePixels.encodedLimit)
            ?? ImagePixels.source(
              Data(contentsOf: dir.appendingPathComponent(relPath), options: .mappedIfSafe))
        }
        return try Self.decodeCGImage(source, pixels: pixels, fit: fit)
      }
      DispatchQueue.main.async {
        let waiters = self.assetWaiters.removeValue(forKey: key) ?? []
        if !appFile, case .success(let img) = result { self.remember(img, key) }
        for waiter in waiters { waiter(result) }
      }
    }
  }
}

/// Native macOS layer-backed image view supporting remote HTTP(S), bundled `Resources/assets/`,
/// SF Symbols (`symbol:sf/<name>`), all 5 `object-fit` modes, tinting, and `RowRecycle`.
final class SceneImageView: SceneIdentifiedView, MacBorderSurface {
  var edgeLayers: MacBorderLayers?
  var nodeId: UInt32
  var incarnation: UInt64 = 1
  private weak var loader: MacImageLoader?
  private var interest: (URL, UUID)?
  private struct RasterTarget: Equatable { let pixels: CGSize, fit: UInt32 }
  private var rasterTarget: RasterTarget?
  private var displayScale: CGFloat = 1, requestedPointSize: CGFloat = 0, layerScale: CGFloat = 1
  private var layerGravityTag: UInt8 = 0
  private var loadingRaster = false, needsMeasurement = false
  private var source = "", axLabel = ""
  private var kind: UInt32 = 0, fit: UInt32 = 0, imageGeneration: UInt32 = 0
  private var natural = CGSize.zero
  private(set) var currentImage: CGImage? {
    didSet { if currentImage !== oldValue { renderedTint = nil } }
  }
  private var renderedTint: CGColor?, tintColor: NSColor?, symbolAppearance: NSAppearance?
  var symbolPaintConfiguration: NSImage.SymbolConfiguration?
  private var requestedWeight = NSFont.Weight.regular
  private struct SymbolDrawing: Equatable {
    let size: CGSize
    let fit: UInt32
    let pointSize, scale: CGFloat
    let weight: NSFont.Weight
    let appearance: NSAppearance
    let tint: NSColor?
    let paint: NSImage.SymbolConfiguration?
  }
  private var symbolDrawing: SymbolDrawing?
  private var lastSymbolBounds: CGSize { symbolDrawing?.size ?? .zero }
  var axHidden = false
  private let imageLayer = CALayer()
  weak var edgeBinding: NSLayoutConstraint?
  private var backdrop: NSView?
  var imageEdges: UInt32 = 0 { didSet { if oldValue != imageEdges { remountEdges() } } }
  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    updateDisplayScale()
    if imageEdges != 0 && (window == nil || backdrop == nil) { remountEdges() }
  }
  override func viewDidMoveToSuperview() {
    super.viewDidMoveToSuperview()
    if imageEdges != 0 { remountEdges() }
  }
  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    updateDisplayScale()
  }
  override func viewDidEndLiveResize() {
    super.viewDidEndLiveResize()
    loadRaster()
  }
  deinit { if let (url, ticket) = interest { loader?.cancel(url, ticket) } }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }
  private func remountEdges() {
    imageLayer.removeFromSuperlayer()
    backdrop?.removeFromSuperview()
    let pair = mountImageEdges(self, imageEdges)
    backdrop = pair?.0
    (pair?.1.layer ?? layer)?.insertSublayer(imageLayer, at: 0)
    updateClip()
  }
  private func updateClip() {
    guard let layer else { return }
    let clips = ((fit == 3 || fit == 4) && backdrop == nil) || layer.cornerRadius > 0
    if layer.masksToBounds != clips { layer.masksToBounds = clips }
  }
  private var onNatural: ((CGSize?) -> Void)?
  private static let noLayerActions: [String: CAAction] = [
    "position": NSNull(), "bounds": NSNull(), "contents": NSNull(), "contentsGravity": NSNull(),
    "contentsScale": NSNull(),
  ]
  private static let srgbSpace = CGColorSpace(name: CGColorSpace.sRGB)
  private static let darkSymbolInk = NSColor(srgbRed: 0.92, green: 0.93, blue: 0.96, alpha: 1)
  private static let lightSymbolInk = NSColor(srgbRed: 0.12, green: 0.13, blue: 0.16, alpha: 1)
  init(nodeId: UInt32, frame: NSRect = .zero) {
    self.nodeId = nodeId
    super.init(frame: frame, autoresizes: true)
    imageLayer.actions = Self.noLayerActions
    // The view is flipped. CGImages need an upright sublayer.
    imageLayer.isGeometryFlipped = false
    layer?.cornerCurve = .continuous
    layer?.addSublayer(imageLayer)
  }
  private func clearImage() {
    incarnation &+= 1
    if let (url, ticket) = interest { loader?.cancel(url, ticket) }
    (interest, rasterTarget, symbolDrawing, currentImage) = (nil, nil, nil, nil)
    (loadingRaster, needsMeasurement, natural, imageLayer.contents) = (false, false, .zero, nil)
  }
  func resetForRecycle(newId: UInt32, bundledSource: @autoclosure () -> String? = nil) {
    (imageEdges, nodeId) = (0, newId)
    // A finished bundled raster is immutable, unlike a file the app wrote. The new row still
    // owns a fresh size report, even if both nodes had the same generation.
    if kind == 1, !loadingRaster, currentImage != nil, renderedTint == nil,
      !source.utf8.starts(with: "app:/".utf8),
      let next = bundledSource(), source.utf8.elementsEqual(next.utf8)
    {
      incarnation &+= 1
      (rasterTarget, needsMeasurement) = (nil, true)
    } else {
      clearImage()
      (source, kind, fit) = ("", 0, 0)
    }
    (tintColor, symbolPaintConfiguration, symbolAppearance, onNatural) = (nil, nil, nil, nil)
    (requestedPointSize, requestedWeight, axHidden) = (0, .regular, false)
    if !axLabel.isEmpty {
      axLabel = ""
      setAccessibilityLabel(nil)
    }
    if !axIdentifier.isEmpty { setAccessibilityIdentifier("") }
    if appearance != nil { appearance = nil }
    applyBoxChrome(nil, dark: false)
  }
  func configure(
    source: String, kind: UInt32, fit: UInt32, tint: NSColor?, drawing: NSAppearance? = nil,
    generation: UInt32 = 0, label: String, symbolPointSize: CGFloat? = nil,
    symbolWeight: NSFont.Weight = .regular,
    hintSize: CGSize = .zero, scale: CGFloat, loader: MacImageLoader,
    onNatural: ((CGSize?) -> Void)?
  ) {
    (self.onNatural, self.tintColor, symbolAppearance) = (
      onNatural, tint, kind == 2 ? drawing : nil
    )
    if imageGeneration != generation {
      (imageGeneration, needsMeasurement) = (generation, true)
      if currentImage == nil && !loadingRaster { rasterTarget = nil }
    }
    if !axLabel.utf8.elementsEqual(label.utf8) {
      axLabel = label
      setAccessibilityLabel(label.isEmpty ? nil : label)
      setAccessibilityRole(.image)
    }
    // Canonically equivalent spellings can identify different image resources.
    let changed =
      self.kind != kind || self.loader !== loader || !self.source.utf8.elementsEqual(source.utf8)
    if self.fit != fit {
      self.fit = fit
      updateClip()
    }
    if changed {
      clearImage()
      (self.loader, self.source, self.kind) = (loader, source, kind)
    }
    if source.isEmpty {
      if changed { onNatural?(nil) }
      return
    }
    displayScale = scale
    if kind == 2 {
      (requestedPointSize, requestedWeight) = (
        symbolPointSize ?? NSFont.systemFontSize, symbolWeight
      )
      return renderSymbol(source, tint: tint, hintSize: hintSize)
    }
    if !changed { displayImage(natural) }
    // The scene configures a recycled view before placing its new frame.
    sizeRaster(
      CGSize(
        width: hintSize.width > 0 ? hintSize.width : bounds.width,
        height: hintSize.height > 0 ? hintSize.height : bounds.height))
  }
  private func sizeRaster(_ size: CGSize) {
    let pixels = CGSize(
      width: ceil(max(64, size.width > 0 ? size.width : 256) * displayScale),
      height: ceil(max(64, size.height > 0 ? size.height : 256) * displayScale))
    let target = RasterTarget(pixels: pixels, fit: fit)
    guard target != rasterTarget else { return }
    rasterTarget = target
    loadRaster()
  }
  private func loadRaster() {
    guard !loadingRaster, let target = rasterTarget, let loader else { return }
    if let currentImage {
      let edge = ImagePixels.longestEdge(natural, pixels: target.pixels, fit: target.fit)
      guard !inLiveResize, CGFloat(max(currentImage.width, currentImage.height)) < edge else {
        return
      }
    }
    let expected = incarnation
    loadingRaster = true
    let finish: (Result<MacLoadedImage, Error>) -> Void = { [weak self] result in
      guard let self, self.incarnation == expected else { return }
      (self.interest, self.loadingRaster) = (nil, false)
      switch result {
      case .success(let loaded):
        self.currentImage = loaded.cgImage
        self.displayImage(loaded.natural)
        // Collapse intervening resizes into at most one follow-up request.
        if self.incarnation == expected && self.rasterTarget != target { self.loadRaster() }
      case .failure:
        // A source change already cleared the layer. Keep a usable smaller image.
        if self.currentImage == nil { self.onNatural?(nil) }
      }
    }
    if kind == 0, let url = URL(string: source) {
      let ticket = loader.loadRemote(url, pixels: target.pixels, fit: target.fit, done: finish)
      if incarnation == expected && loadingRaster && rasterTarget == target {
        interest = (url, ticket)
      }
    } else if kind == 1 {
      loader.loadBundledAsset(source, pixels: target.pixels, fit: target.fit, done: finish)
    } else {
      loadingRaster = false
      if currentImage == nil { onNatural?(nil) }
    }
  }
  private func updateDisplayScale() {
    guard let window, !source.isEmpty else { return }
    let scale = macRasterScale(self, window.backingScaleFactor)
    guard displayScale != scale else { return }
    (displayScale, needsLayout) = (scale, true)
  }
  private func renderSymbol(_ name: String, tint: NSColor?, hintSize: CGSize) {
    let pointSize = requestedPointSize
    let drawing = symbolAppearance ?? effectiveAppearance
    // The scene hint can differ from the placed frame by a fraction of a pixel.
    let placed = superview != nil && bounds.width > 1 && bounds.height > 1
    let size = placed || hintSize.width <= 1 || hintSize.height <= 1 ? bounds.size : hintSize
    let next = SymbolDrawing(
      size: size, fit: fit, pointSize: pointSize, scale: displayScale, weight: requestedWeight,
      appearance: drawing, tint: tint, paint: symbolPaintConfiguration)
    if symbolDrawing == next && currentImage != nil && natural != .zero {
      return displayImage(natural)
    }
    drawing.performAsCurrentDrawingAppearance {
      // Opaque template ink preserves the entire mask. Recolor it without
      // keeping another bitmap or asking AppKit to draw the symbol again.
      if let previous = symbolDrawing, previous.paint == nil, next.paint == nil,
        previous.size == size, previous.fit == fit, previous.pointSize == pointSize,
        previous.weight == requestedWeight, previous.scale == displayScale,
        previous.tint?.cgColor.alpha == 1, let tint, let image = currentImage, natural != .zero
      {
        let result = tintedRasterImage(image, tint: tint.cgColor)
        if result !== image {
          (symbolDrawing, currentImage) = (next, result)
          return displayImage(natural)
        }
      }
      drawSymbol(name, next)
    }
  }
  private func drawSymbol(_ name: String, _ drawing: SymbolDrawing) {
    let symbolName = name.hasPrefix("sf/") ? String(name.dropFirst(3)) : name
    // Feeding the placed frame into AppKit's measurement can make the next frame grow.
    var cfg = NSImage.SymbolConfiguration(pointSize: drawing.pointSize, weight: drawing.weight)
    if let paint = drawing.paint { cfg = cfg.applying(paint) }
    guard
      let img = NSImage(systemSymbolName: symbolName, accessibilityDescription: axLabel)?
        .withSymbolConfiguration(cfg)
    else {
      if currentImage == nil { onNatural?(nil) }
      return
    }
    let refSize = drawing.size
    let targetSize = refSize.width > 1 && refSize.height > 1 ? refSize : img.size
    // Untinted template SF Symbols default to adaptive light/dark foreground ink instead of
    // hard black so they remain legible in dark mode (`Wave 3b Bug #6`).
    let effectiveTint =
      drawing.tint
      ?? (drawing.appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        ? Self.darkSymbolInk : Self.lightSymbolInk)
    if let cg = symbolBitmap(
      img, size: targetSize, tint: drawing.paint == nil ? effectiveTint : nil)
    {
      (symbolDrawing, currentImage) = (drawing, cg)
      displayImage(img.size)
    } else {
      // Keep the previous pixels visible but retry even if placement is unchanged.
      symbolDrawing = nil
    }
  }
  // The symbol bitmap already fills the layer. Fit the glyph inside it before
  // rasterizing, so a crop only allocates pixels for the visible box.
  private func symbolRect(_ natural: CGSize, in box: CGRect) -> CGRect {
    guard natural.width > 0, natural.height > 0 else { return box }
    let (x, y) = (box.width / natural.width, box.height / natural.height)
    let factor: CGFloat
    switch fit {
    case 2: factor = min(x, y)
    case 3: factor = max(x, y)
    case 4: factor = 1
    case 5: factor = min(1, x, y)
    default: return box
    }
    let (w, h) = (natural.width * factor, natural.height * factor)
    return CGRect(x: box.midX - w / 2, y: box.midY - h / 2, width: w, height: h)
  }
  // AppKit can choose a single-resolution bitmap when drawing without a context.
  private func symbolBitmap(_ image: NSImage, size: CGSize, tint: NSColor?) -> CGImage? {
    guard let space = Self.srgbSpace else { return nil }
    return macDrawBitmap(size, displayScale, space) { context in
      let rect = NSRect(origin: .zero, size: size)
      image.draw(in: symbolRect(image.size, in: rect))
      if let tint {
        context.setBlendMode(.sourceIn)
        context.setFillColor(tint.cgColor)
        context.fill(rect)
      }
    }
  }
  override func layout() {
    if backdrop != nil && edgeBinding?.isActive != true { remountEdges() }
    super.layout()
    updateDisplayScale()
    edgeLayers?.layout(self)
    if kind == 2 && !source.isEmpty && bounds.width > 1 && bounds.height > 1
      && (bounds.size != lastSymbolBounds || displayScale != symbolDrawing?.scale)
    {
      renderSymbol(source, tint: tintColor, hintSize: bounds.size)
      return
    }
    if rasterTarget != nil && bounds.width > 0 && bounds.height > 0 { sizeRaster(bounds.size) }
    applyImageLayer()
  }
  func applyBoxChrome(_ paint: ExactScenePaint?, dark: Bool) {
    applySurfacePaint(paint, dark: dark, curve: .circular)
    updateClip()
  }
  private func tintedRasterImage(_ cg: CGImage, tint: CGColor) -> CGImage {
    let (w, h) = (cg.width, cg.height)
    guard w > 0, h > 0, let cs = Self.srgbSpace, let ctx = macBitmapContext(w, h, 1, cs)
    else { return cg }
    let rect = CGRect(x: 0, y: 0, width: w, height: h)
    ctx.draw(cg, in: rect)
    ctx.setBlendMode(.sourceIn)
    ctx.setFillColor(tint)
    ctx.fill(rect)
    return ctx.makeImage() ?? cg
  }
  // Core retires the size on a generation change. Keep valid pixels, but
  // wait for a successful drawing before reporting a replacement's size.
  private func displayImage(_ size: CGSize) {
    if natural != size { (natural, needsMeasurement) = (size, true) }
    applyImageLayer()
    if needsMeasurement, let onNatural, size.width > 0, size.height > 0 {
      needsMeasurement = false
      onNatural(size)
    }
  }
  private func applyImageLayer() {
    let scale = displayScale
    if imageLayer.frame != bounds { imageLayer.frame = bounds }
    // The layer already holds the tinted pixels. Layout only changes how they fit.
    if let cg = currentImage, kind != 2, let tint = tintColor?.cgColor {
      if renderedTint != tint || imageLayer.contents == nil {
        let result = tintedRasterImage(cg, tint: tint)
        imageLayer.contents = result
        renderedTint = result === cg ? nil : tint
      }
    } else {
      renderedTint = nil
      if imageLayer.contents as AnyObject? !== currentImage { imageLayer.contents = currentImage }
    }
    let usesCenter =
      fit == 4
      || (fit == 5 && natural.width <= bounds.width && natural.height <= bounds.height)
    let nextScale = usesCenter && kind != 2 ? 1.0 : scale
    if layerScale != nextScale {
      layerScale = nextScale
      imageLayer.contentsScale = usesCenter && kind != 2 ? 1.0 : scale
    }
    let tag: UInt8 =
      fit == 2 || fit == 5 ? (usesCenter ? 3 : 1) : (fit == 3 ? 2 : (fit == 4 ? 3 : 0))
    if layerGravityTag != tag {
      layerGravityTag = tag
      imageLayer.contentsGravity =
        tag == 1 ? .resizeAspect : (tag == 2 ? .resizeAspectFill : (tag == 3 ? .center : .resize))
    }
  }
  override func isAccessibilityElement() -> Bool { !axHidden && !axLabel.isEmpty }
  override func accessibilityRole() -> NSAccessibility.Role? { .image }
  override func accessibilityLabel() -> String? { axLabel.isEmpty ? nil : axLabel }
}

@MainActor @inline(__always)
func mountImageEdges<T: NSView>(_: T, _: UInt32) -> (NSView, NSView)? { nil }
