import Foundation
import Network
import UniformTypeIdentifiers

typealias Object = [String: Any]

struct Response {
  let code: Int
  let body: Data
  let type: String

  init(_ code: Int, _ body: Data = Data(), _ type: String = "text/plain") {
    self.code = code
    self.body = body
    self.type = type
  }

  var headers: String {
    [
      "HTTP/1.1 \(code) \(code == 200 ? "OK" : "Error")",
      "Cross-Origin-Opener-Policy: same-origin",
      "Cross-Origin-Embedder-Policy: require-corp",
      "Cross-Origin-Resource-Policy: same-origin",
      "X-Content-Type-Options: nosniff",
      "Content-Type: \(type)",
      "Content-Length: \(body.count)",
      "Cache-Control: no-store",
      "Connection: close", "", "",
    ].joined(separator: "\r\n")
  }
}

// r[impl host.ipad.bundle]
final class MemexServer {
  private let root: URL
  private let queue = DispatchQueue(label: "memex.http")
  private var listener: NWListener?
  let secret = UUID().uuidString
  private(set) var origin: URL?
  let events = EventLog()

  init(root: URL) { self.root = root }

  func start(_ completion: @escaping (Result<URL, Error>) -> Void) {
    let parameters = NWParameters.tcp
    // Persist the port because WebKit keys IndexedDB by origin.
    let saved = UserDefaults.standard.integer(forKey: "editorPort")
    let port = NWEndpoint.Port(rawValue: UInt16(clamping: saved)) ?? .any
    parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: port)
    parameters.allowLocalEndpointReuse = true
    do {
      let listener = try NWListener(using: parameters)
      self.listener = listener
      listener.newConnectionHandler = { [weak self] client in
        guard let self else { return }
        client.start(queue: self.queue)
        self.queue.asyncAfter(deadline: .now() + 30) { [weak client] in client?.cancel() }
        self.receive(client, Data())
      }
      listener.stateUpdateHandler = { [weak self, weak listener] state in
        guard let self, let listener else { return }
        switch state {
        case .ready:
          guard let port = listener.port else { return }
          UserDefaults.standard.set(Int(port.rawValue), forKey: "editorPort")
          let url = URL(string: "http://127.0.0.1:\(port.rawValue)")!
          self.origin = url
          completion(.success(url))
        case .failed(let error): completion(.failure(error))
        default: break
        }
      }
      listener.start(queue: queue)
    } catch { completion(.failure(error)) }
  }

  deinit { listener?.cancel() }

  private func receive(_ client: NWConnection, _ data: Data) {
    client.receive(minimumIncompleteLength: 1, maximumLength: 65536) {
      [weak self] part, _, done, error in
      guard let self, let part, error == nil else {
        client.cancel()
        return
      }
      let request = data + part
      guard let response = self.parse(request) else {
        if done { client.cancel() } else { self.receive(client, request) }
        return
      }
      client.send(content: Data(response.headers.utf8), completion: .idempotent)
      client.send(content: response.body, completion: .contentProcessed { _ in client.cancel() })
    }
  }

  private func parse(_ data: Data) -> Response? {
    guard let end = data.range(of: Data("\r\n\r\n".utf8)) else {
      return data.count > 16384 ? Response(400) : nil
    }
    let lines = String(decoding: data[..<end.lowerBound], as: UTF8.self).components(
      separatedBy: "\r\n")
    let request = lines[0].split(separator: " ")
    guard request.count == 3 else { return Response(400) }
    var fields = [String: String]()
    for line in lines.dropFirst() {
      guard let i = line.firstIndex(of: ":") else { continue }
      fields[line[..<i].lowercased()] = line[line.index(after: i)...].trimmingCharacters(
        in: .whitespaces)
    }
    guard let origin, "http://" + (fields["host"] ?? "") == origin.absoluteString else {
      return Response(403)
    }
    let path = String(request[1].prefix { $0 != "?" })
    if path == "/user/event" {
      guard fields["x-memex-key"] == secret else { return Response(403) }
      guard let length = Int(fields["content-length"] ?? "0"), (0...12_000_000).contains(length)
      else { return Response(413) }
      let body = data[end.upperBound...]
      if body.count < length { return nil }
      do {
        var args: Object = ["offset": Int(fields["x-memex-offset"] ?? "") ?? 0]
        if request[0] == "POST" {
          args["event"] = try JSONSerialization.jsonObject(with: body)
        } else if request[0] != "GET" {
          return Response(405)
        }
        return Response(200, Data(try events.handle(args).utf8), "application/x-ndjson")
      } catch { return Response(400) }
    }
    guard request[0] == "GET" else { return Response(405) }
    return asset(path)
  }

  func asset(_ raw: String) -> Response {
    guard let path = raw.removingPercentEncoding, path.hasPrefix("/"),
      !path.contains("\0"), !path.contains("\\"),
      !path.split(separator: "/").contains("..")
    else { return Response(403) }
    var file = root.appendingPathComponent(path)
    if file.pathExtension.isEmpty { file = root.appendingPathComponent("index.html") }
    guard file.resolvingSymlinksInPath().path.hasPrefix(root.resolvingSymlinksInPath().path + "/"),
      var data = try? Data(contentsOf: file, options: .mappedIfSafe)
    else { return Response(404) }
    let ext = file.pathExtension
    let mime = [
      "wasm": "application/wasm", "js": "text/javascript", "mjs": "text/javascript",
      "css": "text/css", "html": "text/html; charset=utf-8", "json": "application/json",
    ]
    if path == "/library.json",
      var library = try? JSONSerialization.jsonObject(with: data) as? Object,
      let original = library["relay"] as? String,
      var relay = URLComponents(
        string: UserDefaults.standard.string(forKey: "relay") ?? "https://relay.vannevar.tech"),
      relay.scheme == "https", relay.host != nil
    {
      if relay.query == nil {
        relay.percentEncodedQuery = URLComponents(string: original)?.percentEncodedQuery
      }
      library = ["relay": relay.string ?? "", "owner": "nina"]
      data = (try? JSONSerialization.data(withJSONObject: library)) ?? data
    }
    return Response(
      200, data,
      mime[ext] ?? UTType(filenameExtension: ext)?.preferredMIMEType ?? "application/octet-stream")
  }
}

final class EventLog {
  private let lock = NSLock()

  func handle(_ args: Object) throws -> String {
    lock.lock()
    defer { lock.unlock() }
    let dir = try FileManager.default.url(
      for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
    let file = dir.appendingPathComponent("user-event.jsonl")
    guard let event = args["event"] as? Object else {
      guard FileManager.default.fileExists(atPath: file.path) else { return "" }
      let reader = try FileHandle(forReadingFrom: file)
      defer { try? reader.close() }
      try reader.seek(toOffset: UInt64(clamping: args["offset"] as? Int ?? 0))
      let bytes = try reader.readToEnd() ?? Data()
      guard let end = bytes.lastIndex(of: 10) else { return "" }
      return String(decoding: bytes[...end], as: UTF8.self)
    }
    guard let id = event["id"] as? String,
      id.range(of: "^[a-zA-Z0-9_-]{1,128}$", options: .regularExpression) != nil,
      let kind = event["kind"] as? String, ["ask", "ack", "status", "done", "error"].contains(kind)
    else { throw CocoaError(.fileWriteUnknown) }
    let row = try JSONSerialization.data(withJSONObject: event) + Data([10])
    if !FileManager.default.fileExists(atPath: file.path) {
      try row.write(to: file, options: .atomic)
    } else {
      let writer = try FileHandle(forWritingTo: file)
      defer { try? writer.close() }
      try writer.seekToEnd()
      try writer.write(contentsOf: row)
    }
    return ""
  }
}
