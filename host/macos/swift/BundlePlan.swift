import CommonCrypto
import Compression
import Foundation

private let planMaxDecodedLength: UInt64 = 512 * 1024 * 1024
private let planFrameHeaderLength = 16

private func invalidBundledPlan<T>() -> T? {
  fputs("exact-macos: invalid Resources/plan.bin. Rebuild the app.\n", stderr)
  return nil
}

private func withDecompressedFrame<T>(
  _ raw: UnsafeRawBufferPointer,
  _ bytes: UnsafeBufferPointer<UInt8>,
  _ body: (UnsafeBufferPointer<UInt8>) -> T?
) -> T? {
  guard bytes.count > planFrameHeaderLength, bytes.starts(with: "EXACTZ1\0".utf8) else {
    return invalidBundledPlan()
  }
  let length = UInt64(littleEndian: raw.loadUnaligned(fromByteOffset: 8, as: UInt64.self))
  guard (1...planMaxDecodedLength).contains(length) else { return invalidBundledPlan() }
  // A full destination can mean truncation. Leave room to detect an extra byte.
  let capacity = Int(length) + 1
  guard let buffer = mmap(nil, capacity, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0),
    buffer != MAP_FAILED
  else { return invalidBundledPlan() }
  defer { munmap(buffer, capacity) }
  let out = buffer.bindMemory(to: UInt8.self, capacity: capacity)
  let count = compression_decode_buffer(
    out, capacity, bytes.baseAddress! + planFrameHeaderLength,
    bytes.count - planFrameHeaderLength, nil, COMPRESSION_LZFSE)
  let decoded = UnsafeBufferPointer(start: out, count: count)
  guard count == Int(length), decoded.starts(with: "EXPL".utf8) else { return invalidBundledPlan() }
  return body(decoded)
}

private func planCacheKey(_ raw: UnsafeRawBufferPointer) -> String {
  var ctx = CC_SHA256_CTX()
  CC_SHA256_Init(&ctx)
  if let base = raw.baseAddress {
    var offset = 0
    let chunkMax = Int(UInt32.max)
    while offset < raw.count {
      let count = min(raw.count - offset, chunkMax)
      CC_SHA256_Update(&ctx, base + offset, CC_LONG(count))
      offset += count
    }
  }
  var digest = [UInt8](repeating: 0, count: Int(CC_SHA256_DIGEST_LENGTH))
  CC_SHA256_Final(&digest, &ctx)
  let hex = Array("0123456789abcdef".utf8)
  var out = [UInt8]()
  out.reserveCapacity(digest.count * 2)
  for byte in digest {
    out.append(hex[Int(byte >> 4)])
    out.append(hex[Int(byte & 0x0f)])
  }
  return String(decoding: out, as: UTF8.self)
}

private func planCacheDirectories(override: URL?) -> [URL] {
  if let override { return [override] }
  var dirs: [URL] = []
  if let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first {
    let bundleID = Bundle.main.bundleIdentifier
    let segment =
      bundleID.flatMap { !$0.isEmpty && !$0.contains("/") && !$0.contains("..") ? $0 : nil }
      ?? "exact"
    dirs.append(caches.appendingPathComponent(segment, isDirectory: true))
  }
  dirs.append(URL(fileURLWithPath: NSTemporaryDirectory(), isDirectory: true))
  return dirs
}

private func mapVerifiedPlan(at url: URL, expectedLength: Int) -> NSData? {
  var st = stat()
  guard
    url.withUnsafeFileSystemRepresentation({ path in
      path.map { lstat($0, &st) == 0 } ?? false
    }),
    (st.st_mode & S_IFMT) == S_IFREG,
    st.st_size == off_t(expectedLength)
  else { return nil }
  guard let mapped = try? NSData(contentsOf: url, options: .mappedIfSafe),
    mapped.length == expectedLength
  else { return nil }
  let valid = withExtendedLifetime(mapped) {
    UnsafeRawBufferPointer(start: mapped.bytes, count: mapped.length)
      .bindMemory(to: UInt8.self)
      .starts(with: "EXPL".utf8)
  }
  return valid ? mapped : nil
}

private func writeReadOnlyPlan(_ decoded: UnsafeBufferPointer<UInt8>, to cacheURL: URL) -> Bool {
  guard let base = decoded.baseAddress else { return false }
  let dir = cacheURL.deletingLastPathComponent()
  do {
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
  } catch {
    return false
  }
  let tmpURL = dir.appendingPathComponent(
    "\(cacheURL.lastPathComponent).tmp.\(getpid()).\(UInt64.random(in: 0...UInt64.max))")
  let fd: Int32 = tmpURL.withUnsafeFileSystemRepresentation { path in
    guard let path else { return -1 }
    return open(path, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW, 0o600)
  }
  guard fd >= 0 else { return false }
  var cleanup = true
  defer {
    if cleanup {
      tmpURL.withUnsafeFileSystemRepresentation { path in
        if let path { _ = unlink(path) }
      }
    }
  }
  var written = 0
  while written < decoded.count {
    let count = write(fd, base + written, decoded.count - written)
    if count > 0 {
      written += count
    } else if count < 0 && errno == EINTR {
      continue
    } else {
      _ = close(fd)
      return false
    }
  }
  let chmodOK = fchmod(fd, 0o444) == 0
  let closeOK = close(fd) == 0
  guard chmodOK && closeOK else { return false }
  let renamed = tmpURL.withUnsafeFileSystemRepresentation { src in
    cacheURL.withUnsafeFileSystemRepresentation { dst in
      guard let src, let dst else { return false }
      return rename(src, dst) == 0
    }
  }
  if renamed { cleanup = false }
  return renamed
}

/// Returns a permanent read-only file-backed mapping of raw `EXPL` plan bytes.
/// Framed `EXACTZ1` plans are decompressed once into a read-only cache file so
/// warm launches map directly with zero decompression and zero dirty heap pages.
func loadBundledPlan(_ rawData: NSData, cacheDirectory: URL? = nil) -> NSData? {
  guard rawData.length > 0 else { return invalidBundledPlan() }
  return withExtendedLifetime(rawData) {
    let raw = UnsafeRawBufferPointer(start: rawData.bytes, count: rawData.length)
    let bytes = raw.bindMemory(to: UInt8.self)
    if bytes.starts(with: "EXPL".utf8) { return rawData }
    guard bytes.count > planFrameHeaderLength, bytes.starts(with: "EXACTZ1\0".utf8) else {
      return invalidBundledPlan()
    }
    let length = UInt64(littleEndian: raw.loadUnaligned(fromByteOffset: 8, as: UInt64.self))
    guard (1...planMaxDecodedLength).contains(length) else { return invalidBundledPlan() }
    let expectedLength = Int(length)
    let name = "exact-plan-\(planCacheKey(raw)).expl"
    let dirs = planCacheDirectories(override: cacheDirectory)
    for dir in dirs {
      if let mapped = mapVerifiedPlan(
        at: dir.appendingPathComponent(name), expectedLength: expectedLength)
      {
        return mapped
      }
    }
    let published: URL? = autoreleasepool {
      withDecompressedFrame(raw, bytes) { decoded in
        for dir in dirs {
          let target = dir.appendingPathComponent(name)
          if writeReadOnlyPlan(decoded, to: target) { return target }
        }
        return nil
      }
    }
    guard let published else { return nil }
    return mapVerifiedPlan(at: published, expectedLength: expectedLength)
  }
}

func loadBundledPlan(from url: URL, cacheDirectory: URL? = nil) -> NSData? {
  guard let raw = try? NSData(contentsOf: url, options: .mappedIfSafe) else { return nil }
  return loadBundledPlan(raw, cacheDirectory: cacheDirectory)
}

func withDecodedPlanBytes<T>(_ data: Data, _ body: (UnsafeBufferPointer<UInt8>) -> T?) -> T? {
  data.withUnsafeBytes { raw in
    let bytes = raw.bindMemory(to: UInt8.self)
    if bytes.starts(with: "EXPL".utf8) { return body(bytes) }
    return withDecompressedFrame(raw, bytes, body)
  }
}
