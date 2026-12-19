import ExactAppModules
import ExactModules
import PhotosUI
import UIKit

final class ExactPhotosModule: ExactModule {
  private var session: ExactPhotosSession?

  func pickMedia(context call: CallContext, args: ExactPhotos_PickMediaArgs) async throws
    -> [PhotoAsset]
  {
    let picker =
      session ?? ExactPhotosSession(sessionId: call.sessionId, generation: call.generation)
    session = picker
    let items: [ExactPickedPhoto] = try await context.present(call) { presenter, reply in
      let controller = try picker.makePickerViewController(context: call) { result in
        Task { @MainActor in
          switch result {
          case .success(let picked): reply.send(picked)
          case .failure(let error): reply.fail(error)
          }
        }
      }
      presenter.present(controller, animated: true)
      return { picker.cancelPendingPick(requestId: call.requestId) }
    }
    return items.map(\.asset)
  }

  override func destroy() {
    session?.destroy()
  }
}
