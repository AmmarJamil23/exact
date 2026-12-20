import ExactAppModules
import ExactModules
import UIKit
import UserNotifications

// Ask waiting calls to identify themselves. The notification carries no APNs result.
private final class Inquiry {
  static let name = Notification.Name("ExactPendingPushCalls")
  let sender = Thread.current
  var calls: [Registration]? = []
}

@MainActor @_spi(Host) public func answerPushRegistration(
  _ response: Result<Data, Error>, environment: String
) {
  let inquiry = Inquiry()
  NotificationCenter.default.post(name: Inquiry.name, object: inquiry)
  let calls = inquiry.calls ?? []
  inquiry.calls = nil
  guard !calls.isEmpty else { return }
  let result = Result {
    let token = try response.get()
    guard !token.isEmpty else { throw URLError(.badServerResponse) }
    return PushSubscription(
      token: token.map { String(format: "%02x", $0) }.joined(), apnsEnvironment: environment)
  }
  for call in calls { call.finish(result) }
}

@MainActor
private final class Registration {
  private var observer: NSObjectProtocol?
  private var pending: CheckedContinuation<PushSubscription, Error>?
  private var timeout: Task<Void, Never>?
  private var cancelled = false

  func begin() async throws -> PushSubscription {
    let granted = try await UNUserNotificationCenter.current().requestAuthorization(options: [
      .alert, .sound, .badge,
    ])
    try Task.checkCancellation()
    guard !cancelled else { throw CancellationError() }
    guard granted else { throw ModuleCallError.grantDenied(capability: "notifications.push") }
    return try await withCheckedThrowingContinuation { continuation in
      pending = continuation
      observer = NotificationCenter.default.addObserver(
        forName: Inquiry.name, object: nil, queue: nil
      ) { [weak self] event in
        if let self, let inquiry = event.object as? Inquiry, inquiry.sender === Thread.current {
          inquiry.calls?.append(self)
        }
      }
      timeout = Task { [weak self] in
        do { try await Task.sleep(for: .seconds(30)) } catch { return }
        self?.finish(.failure(URLError(.timedOut)))
      }
      UIApplication.shared.registerForRemoteNotifications()
    }
  }

  func cancel() {
    cancelled = true
    finish(.failure(CancellationError()))
  }

  func finish(_ result: Result<PushSubscription, Error>) {
    if let observer { NotificationCenter.default.removeObserver(observer) }
    observer = nil
    timeout?.cancel()
    timeout = nil
    pending?.resume(with: result)
    pending = nil
  }
}

extension ExactNotificationsModule {
  func subscribePush(
    context call: CallContext, args: ExactNotifications_SubscribePushArgs
  ) async throws -> PushSubscription {
    guard cancelPush == nil else { throw ModuleCallError.busy(resource: "push-registration") }
    let registration = Registration()
    cancelPush = { registration.cancel() }
    defer { cancelPush = nil }
    return try await withTaskCancellationHandler {
      try await registration.begin()
    } onCancel: {
      Task { @MainActor in registration.cancel() }
    }
  }

  func unsubscribePush(
    context call: CallContext, args: ExactNotifications_UnsubscribePushArgs
  ) async throws {
    cancelPush?()
    UIApplication.shared.unregisterForRemoteNotifications()
  }
}
