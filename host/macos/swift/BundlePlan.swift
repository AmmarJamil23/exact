import Compression
import CryptoKit
import Foundation

private func frameLength(_ raw: UnsafeRawBufferPointer) -> Int? {
  guard raw.count > 16, raw.starts(with: "EXACTZ1\0".utf8) else { return nil }
  let length = UInt64(littleEndian: raw.loadUnaligned(fromByteOffset: 8, as: UInt64.self))
  return (1...(512 * 1024 * 1024)).contains(length) ? Int(length) : nil
}

private func decompressPlan(_ raw: UnsafeRawBufferPointer, length: Int) -> NSData? {
  // A full destination can mean truncation. Leave space for one extra byte.
  let capacity = length + 1
  guard let buffer = mmap(nil, capacity, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0),
    buffer != MAP_FAILED
  else { return nil }
  let out = buffer.bindMemory(to: UInt8.self, capacity: capacity)
  let count = compression_decode_buffer(
    out, capacity, raw.bindMemory(to: UInt8.self).baseAddress! + 16, raw.count - 16, nil,
    COMPRESSION_LZFSE)
  guard count == length, UnsafeBufferPointer(start: out, count: count).starts(with: "EXPL".utf8),
    mprotect(buffer, capacity, PROT_READ) == 0
  else {
    munmap(buffer, capacity)
    return nil
  }
  return NSData(bytesNoCopy: buffer, length: length) { address, _ in munmap(address, capacity) }
}

private func matchesPlan(_ data: NSData, digest: String) -> Bool {
  guard digest.utf8.count == 64 else { return false }
  return withExtendedLifetime(data) {
    var it = digest.utf8.makeIterator()
    let hex: (UInt8) -> UInt8 = { $0 < 10 ? 48 &+ $0 : 87 &+ $0 }
    return SHA256.hash(data: UnsafeRawBufferPointer(start: data.bytes, count: data.length))
      .allSatisfy { it.next() == hex($0 >> 4) && it.next() == hex($0 & 15) }
  }
}

private func mapPlan(_ url: URL, _ n: Int, _ hex: String, _ id: (dev_t, ino_t)? = nil) -> NSData? {
  let fd = open(url.path, O_RDONLY | O_NOFOLLOW)
  guard fd >= 0 else { return nil }
  defer { close(fd) }
  var st = stat()
  guard fstat(fd, &st) == 0, (st.st_mode & S_IFMT) == S_IFREG, st.st_size == off_t(n),
    st.st_mode & 0o222 == 0, let addr = mmap(nil, n, PROT_READ, MAP_PRIVATE, fd, 0),
    addr != MAP_FAILED
  else { return nil }
  let mapped = NSData(bytesNoCopy: addr, length: n) { p, _ in munmap(p, n) }
  return id.map { $0 == (st.st_dev, st.st_ino) } == true || matchesPlan(mapped, digest: hex)
    ? mapped : nil
}

private func writePlan(_ decoded: NSData, to cacheURL: URL) -> (dev_t, ino_t)? {
  let dir = cacheURL.deletingLastPathComponent()
  let tmp = dir.appendingPathComponent(UUID().uuidString)
  var st = stat()
  if (try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)) != nil,
    (try? decoded.write(to: tmp, options: .withoutOverwriting)) != nil,
    chmod(tmp.path, 0o444) == 0, lstat(tmp.path, &st) == 0, rename(tmp.path, cacheURL.path) == 0
  {
    return (st.st_dev, st.st_ino)
  }
  unlink(tmp.path)
  return nil
}

func loadBundledPlan(_ rawData: NSData, cacheDirectory: URL? = nil, digest: String? = nil)
  -> NSData?
{
  withExtendedLifetime(rawData) {
    let raw = UnsafeRawBufferPointer(start: rawData.bytes, count: rawData.length)
    if raw.starts(with: "EXPL".utf8) { return rawData }
    guard let length = frameLength(raw),
      let expected = digest ?? Bundle.main.infoDictionary?["ExactPlanSHA256"] as? String
    else { return nil }
    // Replace one file per bundle. Running versions keep their own inode.
    let url =
      (cacheDirectory
      ?? Bundle.main.bundleIdentifier.flatMap { id in
        guard !id.isEmpty, !id.contains("/"), !id.contains("..") else { return nil }
        return FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first?
          .appendingPathComponent(id, isDirectory: true)
      })?.appendingPathComponent("exact-plan.expl")
    if let url, let mapped = mapPlan(url, length, expected) { return mapped }
    return autoreleasepool {
      guard let decoded = decompressPlan(raw, length: length),
        matchesPlan(decoded, digest: expected)
      else { return nil }
      guard let url, let inode = writePlan(decoded, to: url) else { return decoded }
      return mapPlan(url, length, expected, inode) ?? decoded
    }
  }
}

func withDecodedPlanBytes<T>(_ data: Data, _ body: (UnsafeBufferPointer<UInt8>) -> T?) -> T? {
  data.withUnsafeBytes { raw in
    if raw.starts(with: "EXPL".utf8) { return body(raw.bindMemory(to: UInt8.self)) }
    return autoreleasepool {
      guard let length = frameLength(raw), let decoded = decompressPlan(raw, length: length)
      else { return nil }
      return withExtendedLifetime(decoded) {
        body(UnsafeRawBufferPointer(start: decoded.bytes, count: length).bindMemory(to: UInt8.self))
      }
    }
  }
}
