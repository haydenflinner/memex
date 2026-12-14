import Foundation

struct ProjectError: LocalizedError {
  let errorDescription: String?
  init(_ message: String) { errorDescription = message }
}

final class Selection {
  let url: URL
  let scoped: Bool

  init(_ url: URL) {
    self.url = url
    scoped = url.startAccessingSecurityScopedResource()
  }

  deinit { if scoped { url.stopAccessingSecurityScopedResource() } }
}

// r[impl host.ipad.projectfs]
// One serial queue owns the selection, revision and all provider I/O.
final class ProjectFsBridge {
  private let queue = DispatchQueue(label: "memex.project")
  private var active: Project?
  private var pending: Selection?
  private let events: EventLog

  init(events: EventLog) { self.events = events }

  func select(_ url: URL) {
    let selection = Selection(url)
    queue.async { self.pending = selection }
  }

  func restore() {
    queue.async {
      var stale = false
      guard let data = UserDefaults.standard.data(forKey: "projectBookmark"),
        let url = try? URL(resolvingBookmarkData: data, bookmarkDataIsStale: &stale)
      else { return }
      self.pending = Selection(url)
    }
  }

  func request(_ message: String, reply: @escaping (Any?, String?) -> Void) {
    queue.async {
      do {
        guard let args = try JSONSerialization.jsonObject(with: Data(message.utf8)) as? Object,
          let op = args["op"] as? String
        else { throw ProjectError("Invalid request.") }
        let result = try self.handle(op, args)
        let bytes = try JSONSerialization.data(withJSONObject: result, options: .fragmentsAllowed)
        DispatchQueue.main.async { reply(String(decoding: bytes, as: UTF8.self), nil) }
      } catch {
        DispatchQueue.main.async { reply(nil, error.localizedDescription) }
      }
    }
  }

  private func handle(_ op: String, _ args: Object) throws -> Any {
    switch op {
    case "userEvent": return try events.handle(args)
    case "activate":
      guard let chosen = pending else { throw ProjectError("Choose a folder.") }
      pending = nil
      active = try Project(chosen)
      let bookmark = try? chosen.url.bookmarkData(options: .minimalBookmark)
      UserDefaults.standard.set(bookmark, forKey: "projectBookmark")
    case "cancel": pending = nil
    case "close":
      active = nil
      UserDefaults.standard.removeObject(forKey: "projectBookmark")
    case "poll":
      if pending != nil { return ["pending": true] }
      return try active?.poll(args) ?? [:]
    default:
      guard let active else { throw ProjectError("Open a project first.") }
      return try active.request(op, args)
    }
    return NSNull()
  }
}

final class Project {
  private let selection: Selection
  private let root: URL
  private let single: String?
  private let session = UUID().uuidString
  private var generation = 0
  private var files = Set<String>()
  private var paths = [String]()
  private var rescan = Date.distantPast
  private var page: (path: String, bytes: Data, revision: String)?

  init(_ selection: Selection) throws {
    self.selection = selection
    let url = selection.url
    if try url.resourceValues(forKeys: [.isDirectoryKey]).isDirectory == true {
      root = url
      single = nil
    } else {
      guard url.pathExtension == "memex" else { throw ProjectError("Choose a Memex page.") }
      root = url.deletingLastPathComponent()
      single = url.lastPathComponent
    }
  }

  private func scan(
    _ dir: URL, _ prefix: String, _ inherited: [(String, Bool)], into result: inout Set<String>
  ) throws {
    var rules = inherited
    let ignore = dir.appendingPathComponent(".gitignore")
    if (try? ignore.resourceValues(forKeys: [.isSymbolicLinkKey]).isSymbolicLink) == false,
      let text = try? String(contentsOf: ignore, encoding: .utf8)
    {
      for line in text.split(whereSeparator: \.isNewline) where !line.hasPrefix("#") {
        let pattern = line.trimmingCharacters(in: .whitespaces)
        let part = pattern.drop(while: { $0 == "!" }).trimmingCharacters(
          in: CharacterSet(charactersIn: "/"))
        if !part.isEmpty {
          rules.append(
            (
              (pattern.hasPrefix("/") || part.contains("/")) ? prefix + part : part,
              !pattern.hasPrefix("!")
            ))
        }
      }
    }
    let keys: Set<URLResourceKey> = [.isSymbolicLinkKey, .isDirectoryKey, .isRegularFileKey]
    for url in try FileManager.default.contentsOfDirectory(
      at: dir, includingPropertiesForKeys: Array(keys), options: .skipsHiddenFiles)
    {
      let name = url.lastPathComponent
      let path = prefix + name
      if ["node_modules", "target", "dist"].contains(name) { continue }
      if rules.last(where: { fnmatch($0.0, $0.0.contains("/") ? path : name, FNM_PATHNAME) == 0 })?
        .1 == true
      {
        continue
      }
      let info = try url.resourceValues(forKeys: keys)
      if info.isSymbolicLink == true { continue }
      if info.isDirectory == true {
        try scan(url, path + "/", rules, into: &result)
      } else if info.isRegularFile == true && ["memex", "lina"].contains(url.pathExtension) {
        result.insert(path)
      }
    }
  }

  private func checked(_ path: String) throws -> URL {
    guard files.contains(path), !path.hasPrefix("/"), !path.split(separator: "/").contains("..")
    else {
      throw ProjectError("File is outside this project.")
    }
    let url = single == nil ? root.appendingPathComponent(path) : selection.url
    guard
      url.resolvingSymlinksInPath().path
        == root.resolvingSymlinksInPath().appendingPathComponent(path).path,
      try url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true
    else {
      throw ProjectError("The file moved.")
    }
    return url
  }

  private func read(_ path: String) throws -> Data {
    let url = try checked(path)
    var error: NSError?
    var result: Result<Data, Error>?
    NSFileCoordinator().coordinate(readingItemAt: url, options: [], error: &error) { file in
      result = Result { try Data(contentsOf: file) }
    }
    if let error { throw error }
    guard let result else { throw ProjectError("Cannot read this file.") }
    return try result.get()
  }

  func poll(_ args: Object) throws -> Object {
    if Date() >= rescan {
      var found = Set<String>()
      if let single { found.insert(single) } else { try scan(root, "", [], into: &found) }
      files = found
      let next = found.filter { $0.hasSuffix(".memex") }.sorted()
      if generation == 0 || paths != next {
        generation += 1
        paths = next
      }
      rescan = Date().addingTimeInterval(5)
    }
    let current = page.flatMap { try? read($0.path) }
    var answer: Object = [
      "session": session, "generation": generation, "label": root.lastPathComponent,
      "changed": current != page?.bytes, "gone": page != nil && current == nil,
    ]
    let first = args["session"] as? String != session
    if first || args["generation"] as? Int != generation { answer["paths"] = paths }
    if first { answer["open"] = single }
    return answer
  }

  func request(_ op: String, _ args: Object) throws -> Any {
    guard args["session"] as? String == session else { throw ProjectError("Project changed.") }
    let path = args["path"] as? String ?? ""
    if op == "module" && !files.contains(path) { return NSNull() }
    if op == "module" || op == "read" {
      let bytes = try read(path)
      guard let text = String(data: bytes, encoding: .utf8) else {
        throw ProjectError("Expected UTF-8.")
      }
      if op == "module" { return text }
      guard path.hasSuffix(".memex") else { throw ProjectError("Choose a Memex page.") }
      let revision = UUID().uuidString
      page = (path, bytes, revision)
      return ["text": text, "revision": revision]
    }
    guard let previous = page, previous.path == path,
      previous.revision == args["revision"] as? String,
      op == "delete" || (op == "save" && args["text"] is String)
    else { throw ProjectError("Page changed.") }
    let url = try checked(path)
    var error: NSError?
    var result: Result<Void, Error>?
    let bytes = Data((args["text"] as? String ?? "").utf8)
    NSFileCoordinator().coordinate(
      writingItemAt: url, options: op == "delete" ? .forDeleting : .forReplacing, error: &error
    ) { file in
      result = Result {
        guard try Data(contentsOf: file) == previous.bytes else {
          throw ProjectError("File changed on disk.")
        }
        if op == "delete" {
          try FileManager.default.removeItem(at: file)
        } else {
          try bytes.write(to: file, options: .atomic)
        }
      }
    }
    if let error { throw error }
    guard let result else { throw ProjectError("Cannot change this file.") }
    try result.get()
    if op == "delete" {
      page = nil
      rescan = .distantPast
      return NSNull()
    }
    let revision = UUID().uuidString
    page = (path, bytes, revision)
    return ["revision": revision]
  }
}
