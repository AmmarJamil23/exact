import ExactAppModules
import Foundation
import Sentry

import struct ExactModules.CallContext

final class ReporterModule: ExactModule {
  func report(context: CallContext, args: LocalReporter_ReportArgs) async throws -> String {
    if !SentrySDK.isEnabled {
      SentrySDK.start { options in
        options.dsn = "http://public@127.0.0.1:48761/1"
        options.enableAutoSessionTracking = false
        options.sendDefaultPii = false
      }
    }
    let error = NSError(
      domain: "CheckoutError", code: 42,
      userInfo: [NSLocalizedDescriptionKey: "The coupon has expired."])
    let id = SentrySDK.capture(error: error)
    guard id != SentryId.empty else { throw error }
    return id.sentryIdString
  }
}
