import Flutter
import UIKit
import UserNotifications

@main
@objc class AppDelegate: FlutterAppDelegate, FlutterImplicitEngineDelegate {
  private var pendingTokenResult: FlutterResult?

  override func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
  ) -> Bool {
    UNUserNotificationCenter.current().delegate = self
    return super.application(application, didFinishLaunchingWithOptions: launchOptions)
  }

  func didInitializeImplicitFlutterEngine(_ engineBridge: FlutterImplicitEngineBridge) {
    GeneratedPluginRegistrant.register(with: engineBridge.pluginRegistry)

    let channel = FlutterMethodChannel(
      name: "relay.spike/push",
      binaryMessenger: engineBridge.applicationRegistrar.messenger()
    )
    channel.setMethodCallHandler { [weak self] call, result in
      guard call.method == "registerForPush" else {
        result(FlutterMethodNotImplemented)
        return
      }
      self?.requestApnsToken(result: result)
    }
  }

  private func requestApnsToken(result: @escaping FlutterResult) {
    if pendingTokenResult != nil {
      result(FlutterError(
        code: "registration_in_progress",
        message: "APNs token registration already in progress",
        details: nil
      ))
      return
    }
    pendingTokenResult = result

    UNUserNotificationCenter.current().requestAuthorization(
      options: [.alert, .sound, .badge]
    ) { [weak self] granted, error in
      if let error = error {
        DispatchQueue.main.async {
          self?.finishPendingResult(FlutterError(
            code: "permission_error",
            message: error.localizedDescription,
            details: nil
          ))
        }
        return
      }
      guard granted else {
        DispatchQueue.main.async {
          self?.finishPendingResult(FlutterError(
            code: "permission_denied",
            message: "Notification permission denied by user",
            details: nil
          ))
        }
        return
      }
      DispatchQueue.main.async {
        UIApplication.shared.registerForRemoteNotifications()
      }
    }
  }

  override func application(
    _ application: UIApplication,
    didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data
  ) {
    let hexToken = deviceToken.map { String(format: "%02x", $0) }.joined()
    finishPendingResult(hexToken)
    super.application(application, didRegisterForRemoteNotificationsWithDeviceToken: deviceToken)
  }

  override func application(
    _ application: UIApplication,
    didFailToRegisterForRemoteNotificationsWithError error: Error
  ) {
    finishPendingResult(FlutterError(
      code: "apns_registration_failed",
      message: error.localizedDescription,
      details: nil
    ))
    super.application(application, didFailToRegisterForRemoteNotificationsWithError: error)
  }

  private func finishPendingResult(_ value: Any) {
    guard let result = pendingTokenResult else { return }
    pendingTokenResult = nil
    result(value)
  }
}
