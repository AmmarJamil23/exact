import ExactAppModules
import ExactModules

final class ExactMediaCameraModule: ExactModule {
  private let session = ExactMediaCameraSession()
  private var sessionId: UInt64?

  func takePhoto(context call: CallContext, args: ExactMedia_TakePhotoArgs) async throws -> String {
    guard try await context.request(.camera, for: call) else {
      throw ModuleCallError.grantDenied(capability: "media.camera")
    }
    sessionId = call.sessionId
    return try await session.takePhoto(context: call, args: args)
  }

  override func destroy() {
    if let sessionId {
      Task { [session] in await session.destroy(sessionId: sessionId) }
    }
  }
}
