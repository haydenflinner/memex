import Foundation
import UIKit

// r[impl host.window.cap-manifest]
// r[impl host.window.home-landing]
// r[impl host.window.origin-gate]
/// Mirrors the `memex.host.v1` JSON protocol on iPadOS behind the existing
/// `isMainFrame` + loopback origin gate in `MemexWebView.swift`.
final class HostBridge: @unchecked Sendable {
  static let protocolVersion = "memex.host.v1"
  private static let homeDefaultsKey = "memex.window.home"

  private let queue = DispatchQueue(label: "memex.host")
  private var home: [String: Any]
  private var visible = true
  private var focused = true

  init() {
    if let data = UserDefaults.standard.data(forKey: Self.homeDefaultsKey),
      let saved = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
    {
      self.home = saved
    } else {
      self.home = [
        "page": "notes",
        "x": 0.0,
        "y": 0.0,
        "zoom": 1.15,
        "mode": "document",
      ]
    }
  }

  static func capabilities() -> [[String: Any]] {
    [
      [
        "name": "window.state",
        "scope": "window",
        "params_schema": "{}",
        "description": "Read current page, viewport, and focus state.",
        "available": true,
      ],
      [
        "name": "window.set_home",
        "scope": "window",
        "params_schema": "{\"page\":\"str\",\"x\":\"f64\",\"y\":\"f64\",\"zoom\":\"f64\",\"mode\":\"str\"}",
        "description": "Persist the durable landing frame in UserDefaults.",
        "available": true,
      ],
      [
        "name": "clipboard",
        "scope": "clipboard",
        "params_schema": "{\"op\":\"read|write\",\"text\":\"str?\"}",
        "description": "Read or write UIPasteboard.",
        "available": true,
      ],
      [
        "name": "share.sheet",
        "scope": "share",
        "params_schema": "{\"url\":\"str\"}",
        "description": "Present UIActivityViewController share sheet.",
        "available": true,
      ],
      [
        "name": "haptics",
        "scope": "haptics",
        "params_schema": "{\"style\":\"light|medium|heavy|soft|rigid\"}",
        "description": "Trigger UIImpactFeedbackGenerator pulse with requested style.",
        "available": true,
      ],
      [
        "name": "notify",
        "scope": "notify",
        "params_schema": "{\"title\":\"str\",\"body\":\"str\"}",
        "description": "Schedule a local UNUserNotification (not yet wired in HostBridge).",
        "available": false,
      ],
      [
        "name": "camera.pick",
        "scope": "camera",
        "params_schema": "{}",
        "description": "Open camera or photo library picker (not yet wired in HostBridge).",
        "available": false,
      ],
      [
        "name": "pencil.metrics",
        "scope": "pencil",
        "params_schema": "{}",
        "description": "Served via dedicated PencilBridge channel (not memexHost cap.invoke).",
        "available": false,
      ],
      [
        "name": "llm.ane",
        "scope": "llm",
        "params_schema": "{\"prompt\":\"str\"}",
        "description": "Served via dedicated memexLlm channel (not memexHost cap.invoke).",
        "available": false,
      ],
      [
        "name": "llm.lan_peer",
        "scope": "llm",
        "params_schema": "{\"prompt\":\"str\"}",
        "description": "Served via dedicated memexLlm channel (not memexHost cap.invoke).",
        "available": false,
      ],
    ]
  }

  func request(_ message: String, reply: @escaping (Any?, String?) -> Void) {
    queue.async {
      do {
        guard
          let args = try JSONSerialization.jsonObject(with: Data(message.utf8)) as? [String: Any],
          let op = args["op"] as? String
        else {
          throw HostBridgeError("Invalid memexHost request.")
        }
        let result = try self.handle(op, args)
        let bytes = try JSONSerialization.data(withJSONObject: result, options: .fragmentsAllowed)
        DispatchQueue.main.async {
          reply(String(decoding: bytes, as: UTF8.self), nil)
        }
      } catch {
        DispatchQueue.main.async {
          reply(nil, error.localizedDescription)
        }
      }
    }
  }

  private func handle(_ op: String, _ args: [String: Any]) throws -> [String: Any] {
    switch op {
    case "manifest":
      return [
        "protocol": Self.protocolVersion,
        "host_kind": "ipad",
        "window_id": "win-ipad",
        "label": "iPad",
        "caps": Self.capabilities(),
      ]
    case "window.state":
      return [
        "protocol": Self.protocolVersion,
        "host_kind": "ipad",
        "window_id": "win-ipad",
        "label": "iPad",
        "visible": visible,
        "focused": focused,
        "home": home,
      ]
    case "window.get_home":
      return ["ok": true, "home": home]
    case "window.set_home":
      guard let raw = (args["home"] as? [String: Any]) ?? (args["page"] != nil ? args : nil),
        let page = (raw["page"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines),
        !page.isEmpty
      else {
        throw HostBridgeError("Invalid WindowHome payload.")
      }
      let rawZoom = raw["zoom"] as? Double ?? 1.0
      let zoom = min(max(rawZoom, 0.25), 4.0)
      var next: [String: Any] = [
        "page": page,
        "x": raw["x"] as? Double ?? 0.0,
        "y": raw["y"] as? Double ?? 0.0,
        "zoom": zoom,
        "mode": (raw["mode"] as? String) ?? "document",
      ]
      if let bounds = raw["bounds"] as? [String: Any] {
        next["bounds"] = bounds
      }
      home = next
      if let data = try? JSONSerialization.data(withJSONObject: next) {
        UserDefaults.standard.set(data, forKey: Self.homeDefaultsKey)
      }
      return ["ok": true, "home": next]
    case "cap.invoke":
      let cap = args["cap"] as? String ?? ""
      let reqId = args["req_id"] as? String ?? ""
      let allowed = Self.capabilities().contains {
        ($0["name"] as? String) == cap && ($0["available"] as? Bool) == true
      }
      if !allowed {
        return ["ok": false, "code": "cap_unavailable", "cap": cap, "req_id": reqId]
      }
      let rawArgs = args["args_json"] as? String ?? "{}"
      let params =
        (try? JSONSerialization.jsonObject(with: Data(rawArgs.utf8)) as? [String: Any]) ?? [:]
      switch cap {
      case "window.state":
        var state = try handle("window.state", params)
        state["ok"] = true
        state["cap"] = cap
        state["req_id"] = reqId
        return state
      case "window.set_home":
        var saved = try handle("window.set_home", params)
        saved["cap"] = cap
        saved["req_id"] = reqId
        return saved
      case "clipboard":
        let clipOp = (params["op"] as? String ?? "read").lowercased()
        if clipOp == "write" {
          let text = params["text"] as? String ?? ""
          DispatchQueue.main.sync {
            UIPasteboard.general.string = text
          }
          return ["ok": true, "cap": cap, "req_id": reqId, "bytes": text.utf8.count]
        } else {
          let text: String = DispatchQueue.main.sync {
            UIPasteboard.general.string ?? ""
          }
          return ["ok": true, "cap": cap, "req_id": reqId, "text": text]
        }
      case "share.sheet":
        guard let urlStr = params["url"] as? String,
          let shareUrl = URL(string: urlStr),
          shareUrl.scheme == "https"
        else {
          return [
            "ok": false,
            "code": "invalid_url",
            "error": "share.sheet requires an https URL.",
            "cap": cap,
            "req_id": reqId,
          ]
        }
        let presented: Bool = DispatchQueue.main.sync {
          guard
            let scene = UIApplication.shared.connectedScenes
              .compactMap({ $0 as? UIWindowScene })
              .first(where: { $0.activationState == .foregroundActive }),
            let root = scene.windows.first(where: { $0.isKeyWindow })?.rootViewController
          else {
            return false
          }
          var top = root
          while let next = top.presentedViewController { top = next }
          let activity = UIActivityViewController(
            activityItems: [shareUrl], applicationActivities: nil)
          activity.popoverPresentationController?.sourceView = top.view
          activity.popoverPresentationController?.sourceRect = CGRect(
            x: top.view.bounds.midX, y: top.view.bounds.midY, width: 1, height: 1)
          top.present(activity, animated: true)
          return true
        }
        if !presented {
          return [
            "ok": false,
            "code": "no_presenter",
            "error": "No active window presenter available for share sheet.",
            "cap": cap,
            "req_id": reqId,
          ]
        }
        return ["ok": true, "cap": cap, "req_id": reqId]
      case "haptics":
        let styleName = (params["style"] as? String ?? "medium").lowercased()
        let feedbackStyle: UIImpactFeedbackGenerator.FeedbackStyle
        switch styleName {
        case "light": feedbackStyle = .light
        case "heavy": feedbackStyle = .heavy
        case "soft": feedbackStyle = .soft
        case "rigid": feedbackStyle = .rigid
        default: feedbackStyle = .medium
        }
        DispatchQueue.main.async {
          let gen = UIImpactFeedbackGenerator(style: feedbackStyle)
          gen.prepare()
          gen.impactOccurred()
        }
        return ["ok": true, "cap": cap, "req_id": reqId, "style": styleName]
      default:
        return [
          "ok": false,
          "code": "unsupported_capability",
          "cap": cap,
          "req_id": reqId,
          "platform": "ipados",
        ]
      }
    default:
      throw HostBridgeError("Unknown memexHost op: \(op)")
    }
  }
}

private struct HostBridgeError: LocalizedError {
  let errorDescription: String?
  init(_ message: String) { errorDescription = message }
}
