import Compression
import CryptoKit
import Foundation

private func invalidBundledPlan<T>() -> T? {
  fputs("exact-macos: invalid Resources/plan.bin. Rebuild the app.\n", stderr)
  return nil
}

private func frameLength(_ raw: UnsafeRawBufferPointer, _ bytes: UnsafeBufferPointer<UInt8>) -> Int?
{
  guard bytes.count > 16, bytes.starts(with: "EXACTZ1\0".utf8) else { return invalidBundledPlan() }
  let length = UInt64(littleEndian: raw.loadUnaligned(fromByteOffset: 8, as: UInt64.self))
  return (1...(512 * 1024 * 1024)).contains(length) ? Int(length) : invalidBundledPlan()
}

private func withDecompressedFrame<T>(
  _ bytes: UnsafeBufferPointer<UInt8>,
  _ length: Int,
  _ body: (UnsafeBufferPointer<UInt8>) -> T?
) -> T? {
  // Leave room for one extra byte so a full destination detects truncation.
  let capacity = length + 1
  guard let buffer = mmap(nil, capacity, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0),
    buffer != MAP_FAILED
  else { return invalidBundledPlan() }
  defer { munmap(buffer, capacity) }
  let out = buffer.bindMemory(to: UInt8.self, capacity: capacity)
  let count = compression_decode_buffer(
    out, capacity, bytes.baseAddress! + 16, bytes.count - 16, nil, COMPRESSION_LZFSE)
  let decoded = UnsafeBufferPointer(start: out, count: count)
  guard count == length, decoded.starts(with: "EXPL".utf8) else { return invalidBundledPlan() }
  return body(decoded)
}

private func mapVerifiedPlan(at url: URL, length: Int) -> NSData? {
  var st = stat()
  guard lstat(url.path, &st) == 0, (st.st_mode & S_IFMT) == S_IFREG, st.st_size == off_t(length),
    let mapped = try? NSData(contentsOf: url, options: .mappedIfSafe), mapped.length == length
  else { return nil }
  let ok = withExtendedLifetime(mapped) {
    UnsafeRawBufferPointer(start: mapped.bytes, count: mapped.length)
      .bindMemory(to: UInt8.self)
      .starts(with: "EXPL".utf8)
  }
  return ok ? mapped : nil
}

private func writeReadOnlyPlan(_ decoded: UnsafeBufferPointer<UInt8>, to cacheURL: URL) -> Bool {
  let dir = cacheURL.deletingLastPathComponent()
  guard let base = decoded.baseAddress,
    (try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)) != nil
  else { return false }
  let tmp = dir.appendingPathComponent(
    "\(cacheURL.lastPathComponent).tmp.\(getpid()).\(UInt64.random(in: 0...UInt64.max))")
  let fd = open(tmp.path, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW, 0o600)
  guard fd >= 0 else { return false }
  var cleanup = true
  defer { if cleanup { _ = unlink(tmp.path) } }
  var written = 0
  while written < decoded.count {
    let n = write(fd, base + written, decoded.count - written)
    if n > 0 {
      written += n
    } else if n < 0 && errno == EINTR {
      continue
    } else {
      _ = close(fd)
      return false
    }
  }
  let chmodOK = fchmod(fd, 0o444) == 0
  guard close(fd) == 0 && chmodOK else { return false }
  cleanup = rename(tmp.path, cacheURL.path) != 0
  return !cleanup
}

func loadBundledPlan(_ rawData: NSData, cacheDirectory: URL? = nil) -> NSData? {
  guard rawData.length > 0 else { return invalidBundledPlan() }
  return withExtendedLifetime(rawData) {
    let raw = UnsafeRawBufferPointer(start: rawData.bytes, count: rawData.length)
    let bytes = raw.bindMemory(to: UInt8.self)
    if bytes.starts(with: "EXPL".utf8) { return rawData }
    guard let length = frameLength(raw, bytes) else { return nil }
    let key = SHA256.hash(data: raw).map { String(format: "%02x", $0) }.joined()
    let name = "exact-plan-\(key).expl"
    var dirs = cacheDirectory.map { [$0] } ?? []
    if dirs.isEmpty {
      let id = Bundle.main.bundleIdentifier
      let seg =
        id.flatMap { !$0.isEmpty && !$0.contains("/") && !$0.contains("..") ? $0 : nil } ?? "exact"
      if let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first {
        dirs.append(caches.appendingPathComponent(seg, isDirectory: true))
      }
      dirs.append(URL(fileURLWithPath: NSTemporaryDirectory(), isDirectory: true))
    }
    let targets = dirs.map { $0.appendingPathComponent(name) }
    if let mapped = targets.lazy.compactMap({ mapVerifiedPlan(at: $0, length: length) }).first {
      return mapped
    }
    let published: URL? = autoreleasepool {
      withDecompressedFrame(bytes, length) { decoded in
        targets.first { writeReadOnlyPlan(decoded, to: $0) }
      }
    }
    return published.flatMap { mapVerifiedPlan(at: $0, length: length) }
  }
}

func loadBundledPlan(from url: URL, cacheDirectory: URL? = nil) -> NSData? {
  (try? NSData(contentsOf: url, options: .mappedIfSafe)).flatMap {
    loadBundledPlan($0, cacheDirectory: cacheDirectory)
  }
}

func withDecodedPlanBytes<T>(_ data: Data, _ body: (UnsafeBufferPointer<UInt8>) -> T?) -> T? {
  data.withUnsafeBytes { raw in
    let bytes = raw.bindMemory(to: UInt8.self)
    if bytes.starts(with: "EXPL".utf8) { return body(bytes) }
    return frameLength(raw, bytes).flatMap { withDecompressedFrame(bytes, $0, body) }
  }
}
