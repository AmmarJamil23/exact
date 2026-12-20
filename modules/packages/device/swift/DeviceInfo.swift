import Foundation

extension DeviceInfo {
  static func current() -> DeviceInfo {
    let cpus = max(1, Int64(ProcessInfo.processInfo.activeProcessorCount))
    #if arch(arm64)
      let arch = "aarch64"
    #elseif arch(x86_64)
      let arch = "x86_64"
    #else
      let arch = "unknown"
    #endif
    #if os(iOS)
      let osName = "ios"
    #elseif os(macOS)
      let osName = "macos"
    #elseif os(tvOS)
      let osName = "tvos"
    #else
      let osName = "apple"
    #endif
    return DeviceInfo(os: osName, arch: arch, logicalCpus: cpus)
  }
}
