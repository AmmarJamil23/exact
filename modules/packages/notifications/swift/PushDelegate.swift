@_spi(Host) import ExactNotifications
import UIKit

extension AppDelegate {
  func application(
    _ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken token: Data
  ) {
    answerPushRegistration(.success(token), environment: exactPushEnvironment)
  }

  func application(
    _ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error
  ) {
    answerPushRegistration(.failure(error), environment: exactPushEnvironment)
  }
}
