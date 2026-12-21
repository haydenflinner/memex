import WebKit
import XCTest

@testable import Memex

final class MemexTests: XCTestCase {
  private let root = FileManager.default.temporaryDirectory.appendingPathComponent(
    UUID().uuidString)

  override func setUpWithError() throws {
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
  }

  override func tearDownWithError() throws {
    try FileManager.default.removeItem(at: root)
  }

  // r[verify host.ipad.bundle]
  func testAssets() throws {
    try Data([0, 97, 115, 109]).write(to: root.appendingPathComponent("code.wasm"))
    let server = MemexServer(root: root)
    let response = server.asset("/code.wasm")
    XCTAssertEqual(response.code, 200)
    XCTAssertTrue(response.headers.contains("Cross-Origin-Opener-Policy: same-origin"))
    XCTAssertTrue(response.headers.contains("Cross-Origin-Embedder-Policy: require-corp"))
    XCTAssertEqual(response.type, "application/wasm")
    for path in ["/../outside", "/%2e%2e%2fsecret", "/a/../file"] {
      XCTAssertEqual(server.asset(path).code, 403)
    }
  }

  // r[verify host.ipad.projectfs]
  func testProject() throws {
    let file = root.appendingPathComponent("page.memex")
    for name in ["page.memex", ".hidden.memex", "ignore.memex", "kit.lina"] {
      try Data("one".utf8).write(to: root.appendingPathComponent(name))
    }
    try Data("ig*.memex\n".utf8).write(to: root.appendingPathComponent(".gitignore"))
    try FileManager.default.createSymbolicLink(
      at: root.appendingPathComponent("link.memex"), withDestinationURL: file)
    let project = try Project(Selection(root))
    let poll = try project.poll([:])
    XCTAssertEqual(poll["paths"] as? [String], ["page.memex"])
    let session = try XCTUnwrap(poll["session"] as? String)
    XCTAssertThrowsError(
      try project.request("read", ["session": session, "path": "../page.memex"]))
    XCTAssertThrowsError(try project.request("read", ["session": session, "path": "link.memex"]))
    XCTAssertEqual(
      try project.request("module", ["session": session, "path": "kit.lina"]) as? String, "one")
    var args: Object = ["session": session, "path": "page.memex"]
    let read = try XCTUnwrap(project.request("read", args) as? Object)
    args["revision"] = read["revision"]
    args["text"] = "two"
    let held = try FileHandle(forReadingFrom: file)
    defer { try? held.close() }
    let saved = try XCTUnwrap(project.request("save", args) as? Object)
    XCTAssertEqual(try held.readToEnd(), Data("one".utf8))
    XCTAssertEqual(try Data(contentsOf: file), Data("two".utf8))
    XCTAssertThrowsError(try project.request("save", args))
    args["revision"] = saved["revision"]
    try Data("external".utf8).write(to: file)
    XCTAssertEqual(try project.poll(args)["changed"] as? Bool, true)
    XCTAssertThrowsError(try project.request("save", args))
    XCTAssertEqual(try Data(contentsOf: file), Data("external".utf8))
  }

  // r[verify host.ipad.files]
  func testLinks() throws {
    let file = root.appendingPathComponent("page.memex")
    XCTAssertEqual(Route(file), .file(file))
    XCTAssertNil(Route(root.appendingPathComponent("file.txt")))
    let target = URL(string: "https://app.vannevar.tech/join?q=1#t=link.test")!
    XCTAssertEqual(Route(target), .editor(target))
    XCTAssertEqual(Route(URL(string: "memex://join?q=1#t=link.test")!), .editor(target))
    XCTAssertNil(Route(URL(string: "https://app.vannevar.tech.example.com/join")!))
    try Data().write(to: file)
    let selection = try Project(Selection(file))
    XCTAssertEqual(try selection.poll([:])["open"] as? String, "page.memex")
  }

  func testDocumentType() throws {
    let info = try XCTUnwrap(Bundle.main.infoDictionary)
    let types = try XCTUnwrap(info["UTExportedTypeDeclarations"] as? [Object])
    let tags = try XCTUnwrap(types.first?["UTTypeTagSpecification"] as? Object)
    XCTAssertEqual(tags["public.filename-extension"] as? [String], ["memex"])
    XCTAssertEqual(types.first?["UTTypeIdentifier"] as? String, "tech.vannevar.memex.page")
    let docs = try XCTUnwrap(info["CFBundleDocumentTypes"] as? [Object])
    XCTAssertEqual(docs.first?["LSItemContentTypes"] as? [String], ["tech.vannevar.memex.page"])
    XCTAssertEqual(info["LSSupportsOpeningDocumentsInPlace"] as? Bool, true)
    XCTAssertEqual(info["UIFileSharingEnabled"] as? Bool, true)
  }

  // r[verify host.ipad.pencil]
  @MainActor func testEditor() async throws {
    let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first?.delegate as? Scene)
    let editor = scene.editor
    let web = try XCTUnwrap(editor.view.subviews.compactMap { $0 as? WKWebView }.first)
    XCTAssertTrue(web.interactions.contains { $0 is UIPencilInteraction })
    XCTAssertFalse(web.allowsBackForwardNavigationGestures)
    for _ in 0..<120 {
      if let ready = try? await web.evaluateJavaScript("window.memexReady") as? Bool, ready {
        break
      }
      try await Task.sleep(for: .milliseconds(250))
    }
    let ready = try await web.evaluateJavaScript("window.memexReady")
    XCTAssertEqual(ready as? Bool, true)
    let isolated = try await web.evaluateJavaScript("window.crossOriginIsolated")
    XCTAssertEqual(isolated as? Bool, true)
    let buffer = try await web.evaluateJavaScript("typeof SharedArrayBuffer")
    XCTAssertEqual(buffer as? String, "function")
    let origin = try XCTUnwrap(editor.server.origin)
    let (_, response) = try await URLSession.shared.data(from: origin)
    XCTAssertEqual((response as? HTTPURLResponse)?.statusCode, 200)
    let endpoint = origin.appendingPathComponent("user/event")
    let (_, denied) = try await URLSession.shared.data(from: endpoint)
    XCTAssertEqual((denied as? HTTPURLResponse)?.statusCode, 403)
    var request = URLRequest(url: endpoint)
    request.setValue(editor.server.secret, forHTTPHeaderField: "X-Memex-Key")
    let (_, authorized) = try await URLSession.shared.data(for: request)
    XCTAssertEqual((authorized as? HTTPURLResponse)?.statusCode, 200)

    // Exercise the actual editor poll, activation and read through WebKit.
    let defaults = UserDefaults.standard
    let previous = defaults.data(forKey: "projectBookmark")
    defer { defaults.set(previous, forKey: "projectBookmark") }
    let file = root.appendingPathComponent("Orchard.memex")
    try Data("= Orchard harvest".utf8).write(to: file)
    editor.open(file)
    for _ in 0..<30 {
      let result = try await web.find("Orchard.memex", configuration: WKFindConfiguration())
      if result.matchFound { return }
      try await Task.sleep(for: .milliseconds(500))
    }
    XCTFail("The project panel did not show the selected file.")
  }

  // r[verify host.window.cap-manifest]
  func testHostBridgeCapabilitiesAlignAndFailClosed() {
    let caps = HostBridge.capabilities()
    let byName = Dictionary(
      uniqueKeysWithValues: caps.compactMap { entry -> (String, Bool)? in
        guard let name = entry["name"] as? String, let avail = entry["available"] as? Bool else {
          return nil
        }
        return (name, avail)
      })
    for wired in ["window.state", "window.set_home", "clipboard", "share.sheet", "haptics"] {
      XCTAssertEqual(byName[wired], true, "expected \(wired) available")
    }
    for gated in ["notify", "camera.pick", "pencil.metrics", "llm.ane", "llm.lan_peer"] {
      XCTAssertEqual(byName[gated], false, "expected \(gated) unavailable on cap.invoke")
    }

    let bridge = HostBridge()
    let exp = expectation(description: "cap.invoke unavailable fails closed")
    bridge.request(
      #"{"op":"cap.invoke","cap":"notify","req_id":"r-ipad-1","args_json":"{}"}"#
    ) { reply, err in
      XCTAssertNil(err)
      if let str = reply as? String,
        let data = str.data(using: .utf8),
        let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
      {
        XCTAssertEqual(obj["ok"] as? Bool, false)
        XCTAssertEqual(obj["code"] as? String, "cap_unavailable")
      } else {
        XCTFail("invalid JSON reply")
      }
      exp.fulfill()
    }
    wait(for: [exp], timeout: 2.0)
  }
}
