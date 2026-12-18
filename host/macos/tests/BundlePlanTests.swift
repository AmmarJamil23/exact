import Darwin
import Foundation

@main
struct BundlePlanTests {
  private static func assertReadOnlyCleanMapping(_ mapped: NSData) {
    var addr = vm_address_t(UInt(bitPattern: mapped.bytes))
    var size: vm_size_t = 0
    var ext = vm_region_extended_info_data_t()
    var count = mach_msg_type_number_t(
      MemoryLayout<vm_region_extended_info_data_t>.stride / MemoryLayout<natural_t>.stride)
    var obj: mach_port_t = 0
    let kr = withUnsafeMutablePointer(to: &ext) { ptr in
      ptr.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { intPtr in
        vm_region_64(mach_task_self_, &addr, &size, VM_REGION_EXTENDED_INFO, intPtr, &count, &obj)
      }
    }
    precondition(kr == KERN_SUCCESS, "vm_region_64 failed with \(kr)")
    precondition(
      ext.protection == VM_PROT_READ, "expected read-only mapping, got \(ext.protection)")
    precondition(ext.pages_dirtied == 0, "expected 0 dirty pages, got \(ext.pages_dirtied)")
  }

  private static func assertPreservesBundledPointer(_ mapped: NSData, expected: Data) {
    let expectedPtr = mapped.bytes
    let referenced = Data(referencing: mapped)
    referenced.withUnsafeBytes { raw in
      precondition(raw.baseAddress == expectedPtr, "Data(referencing:) did not keep NSData pointer")
      precondition(raw.count == expected.count)
    }
    let matched: Bool? = withDecodedPlanBytes(referenced) { bytes in
      precondition(
        UnsafeRawPointer(bytes.baseAddress) == expectedPtr,
        "withDecodedPlanBytes did not borrow mapped EXPL pointer directly")
      return bytes.elementsEqual(expected)
    }
    precondition(matched == true)
  }

  static func main() throws {
    let plainURL = URL(fileURLWithPath: "plain")
    let frameURL = URL(fileURLWithPath: "plan.bin")
    let plain = try Data(contentsOf: plainURL, options: .mappedIfSafe)
    let frame = try Data(contentsOf: frameURL, options: .mappedIfSafe)
    func check(_ data: Data, mapped: Bool) {
      data.withUnsafeBytes { source in
        let matches: Bool? = withDecodedPlanBytes(data) { bytes in
          if mapped {
            precondition(bytes.baseAddress == source.bindMemory(to: UInt8.self).baseAddress)
          }
          return bytes.elementsEqual(plain)
        }
        precondition(matches == true)
      }
    }
    check(plain, mapped: true)
    check(frame, mapped: false)

    // Raw EXPL bundle maps directly without creating any cache files.
    let cacheDir = URL(fileURLWithPath: "plan-cache", isDirectory: true)
    let rawMapped = loadBundledPlan(from: plainURL, cacheDirectory: cacheDir)!
    assertReadOnlyCleanMapping(rawMapped)
    assertPreservesBundledPointer(rawMapped, expected: plain)
    precondition(!FileManager.default.fileExists(atPath: cacheDir.path))

    // EXACTZ1 bundle decompresses once into a read-only 0444 file-backed mmap.
    let coldMapped = loadBundledPlan(from: frameURL, cacheDirectory: cacheDir)!
    assertReadOnlyCleanMapping(coldMapped)
    assertPreservesBundledPointer(coldMapped, expected: plain)
    let entries = try FileManager.default.contentsOfDirectory(atPath: cacheDir.path)
    precondition(entries.count == 1, "expected 1 cache file, found \(entries)")
    precondition(entries[0].hasPrefix("exact-plan-") && entries[0].hasSuffix(".expl"))
    let cachedURL = cacheDir.appendingPathComponent(entries[0])
    var coldStat = stat()
    precondition(lstat(cachedURL.path, &coldStat) == 0)
    precondition((coldStat.st_mode & 0o777) == 0o444, "cache file must be read-only 0444")

    // Warm launch reuses the exact cached inode without rewriting.
    let warmMapped = loadBundledPlan(from: frameURL, cacheDirectory: cacheDir)!
    assertReadOnlyCleanMapping(warmMapped)
    assertPreservesBundledPointer(warmMapped, expected: plain)
    var warmStat = stat()
    precondition(lstat(cachedURL.path, &warmStat) == 0)
    precondition(warmStat.st_ino == coldStat.st_ino, "warm launch must reuse cached inode")

    // Corrupted read-only cache file is atomically replaced and remapped cleanly.
    precondition(chmod(cachedURL.path, 0o644) == 0)
    try Data("CORRUPT".utf8).write(to: cachedURL)
    precondition(chmod(cachedURL.path, 0o444) == 0)
    let repairedMapped = loadBundledPlan(from: frameURL, cacheDirectory: cacheDir)!
    assertReadOnlyCleanMapping(repairedMapped)
    assertPreservesBundledPointer(repairedMapped, expected: plain)

    let badCacheDir = URL(fileURLWithPath: "bad-cache", isDirectory: true)
    func refuse(_ data: Data) {
      let result: Bool? = withDecodedPlanBytes(data) { _ in
        preconditionFailure("Invalid plan reached the session")
      }
      precondition(result == nil)
      precondition(loadBundledPlan(data as NSData, cacheDirectory: badCacheDir) == nil)
    }
    refuse(Data())
    refuse(frame.prefix(15))
    refuse(frame.prefix(16))
    refuse(frame.dropLast())
    var corrupt = frame
    corrupt[16] ^= 0xff
    refuse(corrupt)
    let length = UInt64(plain.count)
    for size: UInt64 in [0, length - 1, length + 1, 512 * 1024 * 1024 + 1, UInt64.max] {
      var wrong = frame
      withUnsafeBytes(of: size.littleEndian) { wrong.replaceSubrange(8..<16, with: $0) }
      refuse(wrong)
    }
    precondition(!FileManager.default.fileExists(atPath: badCacheDir.path))
  }
}
