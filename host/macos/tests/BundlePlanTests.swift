import Foundation

@main
struct BundlePlanTests {
  static func main() throws {
    let plain = try Data(contentsOf: URL(fileURLWithPath: "plain"), options: .mappedIfSafe)
    let frame = try Data(contentsOf: URL(fileURLWithPath: "plan.bin"), options: .mappedIfSafe)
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

    func refuse(_ data: Data) {
      let result: Bool? = withDecodedPlanBytes(data) { _ in
        preconditionFailure("Invalid plan reached the session")
      }
      precondition(result == nil)
    }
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
  }
}
