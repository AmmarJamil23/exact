import ExactAppModules
import ExactModules

final class ExactDeviceModule: ExactModule {
  func getInfo(context _: CallContext, args _: ExactDevice_GetInfoArgs) async throws -> DeviceInfo {
    .current()
  }
}
