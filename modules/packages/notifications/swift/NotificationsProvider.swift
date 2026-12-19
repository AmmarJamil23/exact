import ExactAppModules
import ExactModules
import UserNotifications

final class ExactNotificationsModule: ExactModule {
  private var session: ExactNotificationsSession?

  func scheduleLocal(context call: CallContext, args: ExactNotifications_ScheduleLocalArgs)
    async throws
  {
    let allowed: Bool = try await context.present(call) { _, reply in
      UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) {
        granted, error in
        Task { @MainActor in
          if let error {
            reply.fail(error)
          } else {
            reply.send(granted)
          }
        }
      }
      return {}
    }
    guard allowed else {
      throw ModuleCallError.grantDenied(capability: "notifications.deliver")
    }
    // Join the foreground banner router. The two-argument operation has no tap URL.
    let reminders =
      session
      ?? ExactNotificationsSession(
        sessionId: call.sessionId, generation: call.generation,
        allowedSchemes: [], allowedHosts: [], onTap: { _ in })
    session = reminders
    try await reminders.scheduleLocal(context: call, args: args)
  }

  override func destroy() {
    session?.destroy()
  }
}
