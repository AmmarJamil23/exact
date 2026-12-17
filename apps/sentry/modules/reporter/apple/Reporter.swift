import ExactAppModules
import Foundation
import Sentry

import struct ExactModules.CallContext

final class ReporterModule: ExactModule {
  private func scope(for details: ReportContext) -> Scope {
    if !SentrySDK.isEnabled {
      SentrySDK.start { options in
        options.dsn = "http://public@127.0.0.1:48761/1"
        options.environment = "development"
        options.enableAutoSessionTracking = false
        options.sendDefaultPii = false
        options.beforeSend = { event in
          // the sdk supplies a stable installation id when the app omits a user.
          let id = event.extra?.removeValue(forKey: "report.userId") as? String
          event.user = id.map { User(userId: $0) }
          return event
        }
      }
    }
    let scope = Scope()
    if let id = details.userId, !id.isEmpty { scope.setExtra(value: id, key: "report.userId") }
    for tag in details.tags { scope.setTag(value: tag.value, key: tag.key) }
    for item in details.breadcrumbs {
      let crumb = Breadcrumb(level: .info, category: item.category)
      crumb.message = item.message
      scope.addBreadcrumb(crumb)
    }
    return scope
  }

  private func eventId(_ id: SentryId) throws -> String {
    guard id != SentryId.empty else { throw NSError(domain: "SentryCapture", code: 1) }
    return id.sentryIdString
  }

  func captureException(context: CallContext, args: LocalReporter_CaptureExceptionArgs) async throws
    -> String
  {
    let scope = scope(for: args.details)
    let error = NSError(
      domain: args.name, code: Int(args.code),
      userInfo: [NSLocalizedDescriptionKey: args.message])
    return try eventId(SentrySDK.capture(error: error, scope: scope))
  }

  func captureMessage(context: CallContext, args: LocalReporter_CaptureMessageArgs) async throws
    -> String
  {
    try eventId(SentrySDK.capture(message: args.message, scope: scope(for: args.details)))
  }
}
