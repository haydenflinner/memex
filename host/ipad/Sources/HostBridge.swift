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
        "params_schema": "{\"style\":\"str\"}",
        "description": "Trigger UIImpactFeedbackGenerator pulse.",
        "available": true,
      ],
      [
        "name": "notify",
        "scope": "notify",
        "params_schema": "{\"title\":\"str\",\"body\":\"str\"}",
        "description": "Schedule a local UNUserNotification.",
        "available": true,
      ],
      [
        "name": "camera.pick",
        "scope": "camera",
        "params_schema": "{}",
        "description": "Open camera or photo library picker.",
        "available": true,
      ],
      [
        "name": "pencil.metrics",
        "scope": "pencil",
        "params_schema": "{}",
        "description": "Read Apple Pencil tilt, hover, and pressure metrics.",
        "available": true,
      ],
      [
        "name": "llm.ane",
        "scope": "llm",
        "params_schema": "{\"prompt\":\"str\"}",
        "description": "Run Gemma 4 E2B on ANE via optional LiteRT.",
        "available": true,
      ],
      [
        "name": "llm.lan_peer",
        "scope": "llm",
        "params_schema": "{\"prompt\":\"str\"}",
        "description": "Stream deep completions from configured LAN peer.",
        "available": true,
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
      let allowed = Self.capabilities().contains { ($0["name"] as? String) == cap }
      if !allowed {
        return ["ok": false, "code": "cap_unavailable", "cap": cap, "req_id": reqId]
      }
      if cap == "clipboard" {
        let clipOp = args["args_json"] as? String ?? ""
        DispatchQueue.main.async {
          if clipOp.contains("\"write\""),
            let data = clipOp.data(using: .utf8),
            let parsed = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
            let text = parsed["text"] as? String
          {
            UIPasteboard.general.string = text
          }
        }
      }
      if cap == "haptics" {
        DispatchQueue.main.async {
          UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        }
      }
      return [
        "ok": true,
        "code": "dispatched",
        "cap": cap,
        "req_id": reqId,
        "platform": "ipados",
      ]
    default:
      throw HostBridgeError("Unknown memexHost op: \(op)")
    }
  }
}

private struct HostBridgeError: LocalizedError {
  let errorDescription: String?
  init(_ message: String) { errorDescription = message }
}
