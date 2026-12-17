import Compression
import Foundation

func withDecodedPlanBytes<T>(_ data: Data, _ body: (UnsafeBufferPointer<UInt8>) -> T?) -> T? {
  func invalid() -> T? {
    fputs("exact-macos: invalid Resources/plan.bin. Rebuild the app.\n", stderr)
    return nil
  }
  return data.withUnsafeBytes { raw in
    let bytes = raw.bindMemory(to: UInt8.self)
    if bytes.starts(with: "EXPL".utf8) { return body(bytes) }
    guard bytes.count > 16, bytes.starts(with: "EXACTZ1\0".utf8) else { return invalid() }
    let length = UInt64(littleEndian: raw.loadUnaligned(fromByteOffset: 8, as: UInt64.self))
    guard (1...512 * 1024 * 1024).contains(length) else { return invalid() }
    // A full destination can mean truncation. Leave room to detect an extra byte.
    let capacity = Int(length) + 1
    guard let buffer = mmap(nil, capacity, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0),
      buffer != MAP_FAILED
    else { return invalid() }
    defer { munmap(buffer, capacity) }
    let out = buffer.bindMemory(to: UInt8.self, capacity: capacity)
    let count = compression_decode_buffer(
      out, capacity, bytes.baseAddress! + 16, bytes.count - 16, nil, COMPRESSION_LZFSE)
    let decoded = UnsafeBufferPointer(start: out, count: count)
    guard count == length, decoded.starts(with: "EXPL".utf8) else { return invalid() }
    return body(decoded)
  }
}
