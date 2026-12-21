import Foundation
import UIKit

#if canImport(LiteRT)
  import LiteRT
#endif

// r[impl host.native.llm-bridge]
// r[impl host.native.llm-tiers]
// r[impl host.native.llm-memory-pressure]
/// Mirrors the macOS `memexLlm` JSON protocol on iPadOS.
/// - `gemma-4-e2b` runs on ANE when the optional LiteRT framework is linked (`#if canImport(LiteRT)`).
/// - `muse-glimmer-30b-q4` is desktop Metal-only; deep requests fall back to the configured LAN peer.
final class LlmBridge: @unchecked Sendable {
  private let queue = DispatchQueue(label: "memex.llm")
  private let emit: ([String: Any]) -> Void
  private var lanPeerUrl: String?
  private var activeTasks: [String: Task<Void, Never>] = [:]
  private var cancelledIds: Set<String> = []
  private var lastEviction: String?
  private var memoryObserver: NSObjectProtocol?

  init(emit: @escaping ([String: Any]) -> Void) {
    self.emit = emit
    self.lanPeerUrl = UserDefaults.standard.string(forKey: "memexLanPeerUrl")
    self.memoryObserver = NotificationCenter.default.addObserver(
      forName: UIApplication.didReceiveMemoryWarningNotification,
      object: nil,
      queue: .main
    ) { [weak self] _ in
      self?.handleMemoryWarning()
    }
  }

  deinit {
    if let memoryObserver {
      NotificationCenter.default.removeObserver(memoryObserver)
    }
  }

  private var liteRtFrameworkLinked: Bool {
    #if canImport(LiteRT)
      return true
    #else
      return false
    #endif
  }

  /// LiteRT ANE streaming runtime bindings are not yet wired in this build;
  /// report `false` honestly until inference calls can actually execute.
  private var liteRtAvailable: Bool {
    false
  }

  private func handleMemoryWarning() {
    queue.async {
      for (_, task) in self.activeTasks { task.cancel() }
      self.activeTasks.removeAll()
      self.lastEviction = "iPadOS memory warning"
      self.emit([
        "kind": "pressure_evict",
        "level": "critical",
        "modelId": "gemma-4-e2b",
      ])
    }
  }

  func request(_ message: String, reply: @escaping (Any?, String?) -> Void) {
    queue.async {
      do {
        guard let args = try JSONSerialization.jsonObject(with: Data(message.utf8)) as? [String: Any],
          let op = args["op"] as? String
        else {
          throw LlmError("Invalid memexLlm request.")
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
    case "status":
      return statusPayload()
    case "catalog":
      return catalogPayload()
    case "cancel":
      let reqId = args["reqId"] as? String ?? ""
      cancelledIds.insert(reqId)
      if let task = activeTasks.removeValue(forKey: reqId) {
        task.cancel()
        return ["ok": true, "reqId": reqId]
      }
      return ["ok": false, "reqId": reqId]
    case "unload":
      for (_, task) in activeTasks { task.cancel() }
      activeTasks.removeAll()
      return ["ok": true, "unloaded": true]
    case "delete":
      let modelId = args["modelId"] as? String ?? ""
      return [
        "ok": false,
        "code": "not_supported",
        "deleted": false,
        "modelId": modelId,
        "error": "On-device model storage is not installed on iPadOS.",
      ]
    case "setLanPeer":
      let raw = (args["url"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
      if raw.isEmpty {
        lanPeerUrl = nil
        UserDefaults.standard.removeObject(forKey: "memexLanPeerUrl")
        return ["ok": true, "url": NSNull(), "healthy": false]
      }
      guard let url = URL(string: raw), url.scheme == "http" || url.scheme == "https" else {
        throw LlmError("Invalid LAN peer URL.")
      }
      lanPeerUrl = raw.hasSuffix("/") ? String(raw.dropLast()) : raw
      UserDefaults.standard.set(lanPeerUrl, forKey: "memexLanPeerUrl")
      return ["ok": true, "url": lanPeerUrl as Any, "healthy": checkLanHealth(lanPeerUrl)]
    case "download":
      let modelId = args["modelId"] as? String ?? ""
      return [
        "ok": false,
        "modelId": modelId,
        "error": liteRtAvailable
          ? "On-device iPadOS model downloads require pinned LiteRT artifact digests; configure a LAN RTX peer or use macOS."
          : "LiteRT framework is not linked in this iPad build; configure a LAN RTX peer for deep inference.",
      ]
    case "generate":
      return try startGenerate(args)
    default:
      throw LlmError("Unknown memexLlm op: \(op)")
    }
  }

  private func statusPayload() -> [String: Any] {
    let litertError: Any =
      liteRtFrameworkLinked
      ? "LiteRT framework is linked, but native C/Swift streaming inference bindings are not enabled in this build."
      : "Build with LiteRT framework linked to enable on-device Gemma 4 E2B ANE."
    let peerUrl: Any = lanPeerUrl ?? NSNull()
    let eviction: Any = lastEviction ?? NSNull()
    return [
      "ok": true,
      "platform": "ipados",
      "idleUnloadSec": 600,
      "llamaServer": NSNull(),
      "litert": [
        "available": liteRtAvailable,
        "detected": liteRtFrameworkLinked,
        "mode": liteRtFrameworkLinked ? "framework_unwired" : "missing",
        "accelerator": "ANE",
        "error": litertError,
      ] as [String: Any],
      "metal": [
        "state": "cold",
        "modelId": NSNull(),
        "error": "Muse Glimmer 30B (~18 GB) requires macOS Metal or a configured LAN RTX peer.",
      ] as [String: Any],
      "lanPeer": [
        "url": peerUrl,
        "healthy": checkLanHealth(lanPeerUrl),
      ] as [String: Any],
      "lastEviction": eviction,
    ]
  }

  private func catalogPayload() -> [String: Any] {
    let peerUrl: Any = lanPeerUrl ?? NSNull()
    let models: [[String: Any]] = [
      [
        "id": "gemma-4-e2b",
        "label": "Gemma 4 E2B · ANE ~2W",
        "tier": "fast",
        "backend": "litert_ane",
        "approxBytes": 1_800_000_000,
        "approxPower": "2-3 W",
        "license": "Gemma",
        "multimodal": true,
        "toolCalling": false,
        "available": liteRtAvailable,
      ],
      [
        "id": "muse-glimmer-30b-q4",
        "label": "Meta Muse Glimmer 30B · Metal ~18 GB",
        "tier": "deep",
        "backend": "llama_metal",
        "approxBytes": 18_500_000_000,
        "approxPower": "18-45 W",
        "license": "Apache-2.0",
        "multimodal": true,
        "toolCalling": true,
        "available": false,
      ],
      [
        "id": "lan-peer",
        "label": "LAN RTX Peer",
        "tier": "deep",
        "backend": "lan_peer",
        "approxBytes": 0,
        "approxPower": "LAN",
        "license": "Remote",
        "multimodal": true,
        "toolCalling": true,
        "url": peerUrl,
        "healthy": checkLanHealth(lanPeerUrl),
      ],
    ]
    return ["ok": true, "models": models]
  }

  private func checkLanHealth(_ base: String?) -> Bool {
    guard let base, let url = URL(string: "\(base)/health") else { return false }
    var ok = false
    let sem = DispatchSemaphore(value: 0)
    var req = URLRequest(url: url, timeoutInterval: 0.6)
    req.httpMethod = "GET"
    URLSession.shared.dataTask(with: req) { _, resp, _ in
      if let http = resp as? HTTPURLResponse {
        ok = http.statusCode == 200 || http.statusCode == 204
      }
      sem.signal()
    }.resume()
    _ = sem.wait(timeout: .now() + 0.8)
    return ok
  }

  private func startGenerate(_ args: [String: Any]) throws -> [String: Any] {
    let prompt = (args["prompt"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    if prompt.isEmpty { throw LlmError("empty prompt") }
    let tier = (args["tier"] as? String ?? "fast").lowercased()
    let requestedModel = (args["modelId"] as? String ?? "").lowercased()
    let reqId = UUID().uuidString
    let started = Date()

    if requestedModel == "gemma-4-e2b" {
      let msg =
        liteRtFrameworkLinked
        ? "LiteRT ANE streaming runtime bindings are not enabled in this iPad build."
        : "LiteRT framework is not linked in this iPad build."
      return ["ok": false, "code": "backend_unavailable", "reqId": reqId, "error": msg]
    }

    guard let peer = lanPeerUrl, let url = URL(string: "\(peer)/v1/chat/completions") else {
      let msg =
        tier == "fast"
        ? "LiteRT ANE is unavailable on this iPad build and no LAN peer is configured."
        : "Configure a LAN RTX peer URL to run Deep inference from iPadOS."
      return ["ok": false, "code": "backend_unavailable", "reqId": reqId, "error": msg]
    }

    var messages: [[String: Any]] = []
    if let sys = args["system"] as? String, !sys.isEmpty {
      messages.append(["role": "system", "content": sys])
    }
    let images = (args["images"] as? [String] ?? []).filter { !$0.isEmpty }
    if images.isEmpty {
      messages.append(["role": "user", "content": prompt])
    } else {
      var parts: [[String: Any]] = [["type": "text", "text": prompt]]
      for img in images {
        parts.append(["type": "image_url", "image_url": ["url": img]])
      }
      messages.append(["role": "user", "content": parts])
    }
    var payload: [String: Any] = [
      "model": args["modelId"] as? String ?? "lan-peer",
      "messages": messages,
      "max_tokens": args["maxTokens"] as? Int ?? 512,
      "stream": true,
    ]
    if let schema = args["jsonSchema"], !(schema is NSNull) {
      payload["response_format"] = [
        "type": "json_schema",
        "json_schema": [
          "name": "memex_schema",
          "schema": schema,
        ],
      ]
    }
    var req = URLRequest(url: url, timeoutInterval: 120)
    req.httpMethod = "POST"
    req.setValue("application/json", forHTTPHeaderField: "Content-Type")
    req.setValue("text/event-stream", forHTTPHeaderField: "Accept")
    req.httpBody = try JSONSerialization.data(withJSONObject: payload)

    let request = req
    let task = Task { [weak self] in
      guard let self else { return }
      do {
        let (bytes, response) = try await URLSession.shared.bytes(for: request)
        guard let http = response as? HTTPURLResponse, http.statusCode == 200 else {
          self.queue.async {
            self.activeTasks.removeValue(forKey: reqId)
            let ms = Int(Date().timeIntervalSince(started) * 1000)
            self.emit(["kind": "error", "reqId": reqId, "error": "LAN peer HTTP failure.", "ms": ms])
          }
          return
        }
        var full = ""
        for try await rawLine in bytes.lines {
          if Task.isCancelled {
            break
          }
          let trimmed = rawLine.trimmingCharacters(in: .whitespaces)
          guard trimmed.hasPrefix("data:") else { continue }
          let jsonPart = trimmed.dropFirst(5).trimmingCharacters(in: .whitespaces)
          if jsonPart == "[DONE]" { break }
          guard
            let obj = try? JSONSerialization.jsonObject(with: Data(jsonPart.utf8)) as? [String: Any],
            let choices = obj["choices"] as? [[String: Any]],
            let delta = choices.first?["delta"] as? [String: Any],
            let tok = delta["content"] as? String, !tok.isEmpty
          else { continue }
          full.append(tok)
          self.emit([
            "kind": "token",
            "reqId": reqId,
            "backend": "lan_peer",
            "modelId": "lan-peer",
            "text": tok,
          ])
        }
        let finalText = full
        let wasCancelled = Task.isCancelled
        self.queue.async {
          self.activeTasks.removeValue(forKey: reqId)
          let ms = Int(Date().timeIntervalSince(started) * 1000)
          if wasCancelled || self.cancelledIds.remove(reqId) != nil {
            self.emit(["kind": "aborted", "reqId": reqId, "ms": ms])
            return
          }
          self.emit([
            "kind": "done",
            "reqId": reqId,
            "backend": "lan_peer",
            "text": finalText,
            "ms": ms,
          ])
        }
      } catch {
        let isCancel =
          (error is CancellationError) || ((error as NSError).code == NSURLErrorCancelled)
        self.queue.async {
          self.activeTasks.removeValue(forKey: reqId)
          let ms = Int(Date().timeIntervalSince(started) * 1000)
          if isCancel || self.cancelledIds.remove(reqId) != nil {
            self.emit(["kind": "aborted", "reqId": reqId, "ms": ms])
          } else {
            self.emit([
              "kind": "error", "reqId": reqId, "error": error.localizedDescription, "ms": ms,
            ])
          }
        }
      }
    }
    activeTasks[reqId] = task
    return ["ok": true, "reqId": reqId]
  }
}

private struct LlmError: LocalizedError {
  let errorDescription: String?
  init(_ message: String) { errorDescription = message }
}
