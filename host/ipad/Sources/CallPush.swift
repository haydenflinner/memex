import CallKit
import PushKit
import UIKit

// Push wake for calls on iPad. The keeper sends a PushKit VoIP push for a
// ring, and iOS wakes the app (even after it was closed or the iPad
// restarted). iOS requires a VoIP push to report a CallKit call at once, so
// the app shows the system call screen. Answer opens the dial page, which
// reads the ring from the keeper and takes the call.
//
// The push carries only the number. The page registers the token with the
// keeper as the device's signed `push.<device>` object, so the token waits
// here until the page asks for it.
// r[impl push.ring.ipad]
final class CallPush: NSObject, PKPushRegistryDelegate, CXProviderDelegate {
  static let shared = CallPush()
  private static let tokenKey = "voipToken"
  private let registry = PKPushRegistry(queue: .main)
  private let provider: CXProvider
  private var calls: [UUID: String] = [:]
  /// Opens a URL in the editor: the dial page after Answer.
  var open: ((URL) -> Void)?
  /// The token changed: the page registers it again.
  var tokenChanged: (() -> Void)?

  private override init() {
    let config = CXProviderConfiguration()
    config.supportsVideo = false
    config.maximumCallsPerCallGroup = 1
    config.maximumCallGroups = 1
    config.supportedHandleTypes = [.generic]
    provider = CXProvider(configuration: config)
    super.init()
    provider.setDelegate(self, queue: .main)
  }

  func start() {
    registry.delegate = self
    registry.desiredPushTypes = [.voIP]
    #if DEBUG
      // `xcrun simctl push` reaches UserNotifications, never PushKit, so a
      // Simulator check rings through the same path with
      // `simctl spawn <device> defaults write tech.vannevar.memex.ipad simulateRing 0`.
      if let ext = UserDefaults.standard.string(forKey: "simulateRing") {
        UserDefaults.standard.removeObject(forKey: "simulateRing")
        DispatchQueue.main.asyncAfter(deadline: .now() + 2) {
          self.ring(["t": "ring", "ext": ext], completion: {})
        }
      }
    #endif
  }

  /// The number in a ring push: one to six digits, else nil.
  static func number(_ payload: [AnyHashable: Any]) -> String? {
    guard payload["t"] as? String == "ring", let ext = payload["ext"] as? String,
      (1...6).contains(ext.count), ext.allSatisfy({ ("0"..."9").contains($0) })
    else { return nil }
    return ext
  }

  /// The value the page signs into `push.<device>`, or nil before iOS gives a token.
  var registration: String? {
    guard let token = UserDefaults.standard.string(forKey: Self.tokenKey), !token.isEmpty,
      let bundle = Bundle.main.bundleIdentifier,
      let data = try? JSONSerialization.data(withJSONObject: [
        "kind": "apns", "token": token, "topic": bundle + ".voip",
      ])
    else { return nil }
    return String(data: data, encoding: .utf8)
  }

  func pushRegistry(
    _ registry: PKPushRegistry, didUpdate credentials: PKPushCredentials, for type: PKPushType
  ) {
    let hex = credentials.token.map { String(format: "%02x", $0) }.joined()
    UserDefaults.standard.set(hex, forKey: Self.tokenKey)
    tokenChanged?()
  }

  func pushRegistry(_ registry: PKPushRegistry, didInvalidatePushTokenFor type: PKPushType) {
    UserDefaults.standard.removeObject(forKey: Self.tokenKey)
    tokenChanged?()
  }

  func pushRegistry(
    _ registry: PKPushRegistry, didReceiveIncomingPushWith payload: PKPushPayload,
    for type: PKPushType, completion: @escaping () -> Void
  ) {
    ring(payload.dictionaryPayload, completion: completion)
  }

  private func ring(_ payload: [AnyHashable: Any], completion: @escaping () -> Void) {
    // iOS ends an app that takes a VoIP push without reporting a call, so
    // even a push we cannot read reports one, and ends it at once.
    let ext = Self.number(payload)
    let uuid = UUID()
    let update = CXCallUpdate()
    update.remoteHandle = CXHandle(type: .generic, value: ext ?? "0")
    update.localizedCallerName = ext == nil || ext == "0" ? "Operator 0" : "Call to #\(ext!)"
    update.hasVideo = false
    calls[uuid] = ext ?? "0"
    provider.reportNewIncomingCall(with: uuid, update: update) { _ in completion() }
    if ext == nil {
      end(uuid, .failed)
      return
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + 30) { [weak self] in
      self?.end(uuid, .unanswered)
    }
  }

  private func end(_ uuid: UUID, _ reason: CXCallEndedReason) {
    guard calls.removeValue(forKey: uuid) != nil else { return }
    provider.reportCall(with: uuid, endedAt: nil, reason: reason)
  }

  func providerDidReset(_ provider: CXProvider) { calls.removeAll() }

  func provider(_ provider: CXProvider, perform action: CXAnswerCallAction) {
    let ext = calls.removeValue(forKey: action.callUUID) ?? "0"
    action.fulfill()
    // The page takes the call over WebRTC, so the system call ends here.
    provider.reportCall(with: action.callUUID, endedAt: nil, reason: .answeredElsewhere)
    if let url = URL(string: "memex://open/#/dial/\(ext)") { open?(url) }
  }

  func provider(_ provider: CXProvider, perform action: CXEndCallAction) {
    calls[action.callUUID] = nil
    action.fulfill()
  }
}
