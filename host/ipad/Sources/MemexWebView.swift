import UIKit
import WebKit

@main
final class App: UIResponder, UIApplicationDelegate {
  // PushKit must have its delegate before launch ends: iOS starts the app
  // in the background to deliver a VoIP push.
  func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil
  ) -> Bool {
    CallPush.shared.start()
    return true
  }
}

// r[impl host.ipad.files]
enum Route: Equatable {
  case file(URL)
  case editor(URL)

  init?(_ url: URL) {
    if url.isFileURL && url.pathExtension == "memex" {
      self = .file(url)
      return
    }
    guard var parts = URLComponents(url: url, resolvingAgainstBaseURL: false),
      parts.user == nil, parts.password == nil, parts.port == nil
    else { return nil }
    if parts.scheme == "memex" {
      if let host = parts.host, !["", "open", "app.vannevar.tech"].contains(host) {
        parts.path = "/" + host + parts.path
      }
      parts.scheme = "https"
      parts.host = "app.vannevar.tech"
    }
    guard parts.scheme == "https", parts.host == "app.vannevar.tech", let target = parts.url else {
      return nil
    }
    self = .editor(target)
  }
}

final class Scene: UIResponder, UIWindowSceneDelegate {
  var window: UIWindow?
  let editor = MemexWebView()

  func scene(
    _ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions
  ) {
    guard let scene = scene as? UIWindowScene else { return }
    let window = UIWindow(windowScene: scene)
    self.window = window
    window.rootViewController = editor
    CallPush.shared.open = { [weak editor] url in editor?.open(url) }
    CallPush.shared.tokenChanged = { [weak editor] in editor?.event("nina-push-endpoint") }
    var initial = options.urlContexts.first?.url ?? options.userActivities.first?.webpageURL
    #if DEBUG
      if initial == nil, let route = UserDefaults.standard.string(forKey: "editorURL"),
        route.hasPrefix("memex://")
      {
        initial = URL(string: route)
      }
    #endif
    if let initial { editor.open(initial) } else { editor.project.restore() }
    window.makeKeyAndVisible()
  }

  func scene(_ scene: UIScene, openURLContexts contexts: Set<UIOpenURLContext>) {
    if let url = contexts.first?.url { editor.open(url) }
  }

  func scene(_ scene: UIScene, continue userActivity: NSUserActivity) {
    if let url = userActivity.webpageURL { editor.open(url) }
  }
}

final class MemexWebView: UIViewController, WKNavigationDelegate, WKUIDelegate,
  UIDocumentPickerDelegate
{
  let server = MemexServer(root: Bundle.main.bundleURL.appendingPathComponent("dist"))
  lazy var project = ProjectFsBridge(events: server.events)
  let hostBridge = HostBridge()
  lazy var llm = LlmBridge { [weak self] payload in
    guard let self,
      let bytes = try? JSONSerialization.data(withJSONObject: payload, options: []),
      let json = String(data: bytes, encoding: .utf8)
    else { return }
    DispatchQueue.main.async {
      self.web?.evaluateJavaScript("window.__memexNativeLlmEvent?.(\(json))")
    }
  }
  private let pencil = PencilBridge()
  private var web: WKWebView!
  private var destination: URL?
  private var pencilOnly = UserDefaults.standard.bool(forKey: "pencilOnly")

  override func viewDidLoad() {
    super.viewDidLoad()
    view.backgroundColor = .systemBackground
    let configuration = WKWebViewConfiguration()
    configuration.allowsInlineMediaPlayback = true
    configuration.mediaTypesRequiringUserActionForPlayback = []
    let handler = Handler(self)
    configuration.userContentController.addScriptMessageHandler(
      handler, contentWorld: .page, name: "memexProject")
    configuration.userContentController.addScriptMessageHandler(
      handler, contentWorld: .page, name: "memexLlm")
    // r[impl host.window.cap-manifest]
    configuration.userContentController.addScriptMessageHandler(
      handler, contentWorld: .page, name: "memexHost")
    configuration.userContentController.addScriptMessageHandler(
      handler, contentWorld: .page, name: "ipadShare")
    #if DEBUG
      // A simulator check can drive the page: `simctl spawn <device> defaults
      // write tech.vannevar.memex.ipad editorScript '<js>'`. The simulator has
      // no taps from the command line.
      if let script = UserDefaults.standard.string(forKey: "editorScript"), !script.isEmpty {
        configuration.userContentController.addUserScript(
          WKUserScript(source: script, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
      }
    #endif
    web = WKWebView(frame: .zero, configuration: configuration)
    web.navigationDelegate = self
    web.uiDelegate = self
    web.allowsBackForwardNavigationGestures = false
    web.allowsLinkPreview = false
    web.scrollView.contentInsetAdjustmentBehavior = .never
    web.scrollView.bounces = false
    #if DEBUG
      web.isInspectable = true
    #endif
    web.translatesAutoresizingMaskIntoConstraints = false
    view.addSubview(web)
    let guide = view.safeAreaLayoutGuide
    NSLayoutConstraint.activate([
      web.topAnchor.constraint(equalTo: guide.topAnchor),
      web.bottomAnchor.constraint(equalTo: guide.bottomAnchor),
      web.leadingAnchor.constraint(equalTo: guide.leadingAnchor),
      web.trailingAnchor.constraint(equalTo: guide.trailingAnchor),
    ])
    pencil.toggle = { [weak self] in self?.command("erase") }
    pencil.attach(to: web)
    server.start { [weak self] result in
      DispatchQueue.main.async {
        switch result {
        case .success: self?.loadEditor()
        case .failure(let error): self?.show(error)
        }
      }
    }
  }

  /// Tell the page about a change it registers again (the push token).
  func event(_ name: String) {
    web?.evaluateJavaScript("window.dispatchEvent(new Event('\(name)'))")
  }

  private func show(_ error: Error) {
    let alert = UIAlertController(
      title: "Could not open Memex", message: error.localizedDescription, preferredStyle: .alert)
    alert.addAction(UIAlertAction(title: "OK", style: .default))
    present(alert, animated: true)
  }

  func open(_ url: URL) {
    switch Route(url) {
    case .file(let file): project.select(file)
    case .editor(let page):
      destination = page
      loadEditor()
    case nil: break
    }
  }

  private func loadEditor() {
    guard let origin = server.origin,
      var parts = URLComponents(url: destination ?? origin, resolvingAgainstBaseURL: false)
    else { return }
    parts.scheme = origin.scheme
    parts.host = origin.host
    parts.port = origin.port
    if destination == nil { parts.query = "mode=full" }
    if let url = parts.url { web.load(URLRequest(url: url)) }
  }

  func webView(
    _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
    decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
  ) {
    guard let url = action.request.url else {
      decisionHandler(.cancel)
      return
    }
    if action.targetFrame?.isMainFrame == false
      || (url.scheme == "http" && url.host == "127.0.0.1" && url.port == server.origin?.port)
    {
      decisionHandler(.allow)
    } else {
      decisionHandler(.cancel)
      if action.navigationType == .linkActivated {
        if Route(url) != nil {
          open(url)
        } else if ["https", "http", "mailto"].contains(url.scheme) {
          UIApplication.shared.open(url)
        }
      }
    }
  }

  // The editor page asks for the camera to scan a QR code or to film a
  // page or a call. Its own main frame gets it without a second WebKit
  // prompt; iPadOS still asks the person once, with NSCameraUsageDescription.
  // r[impl app.join.scan-qr.camera]
  func webView(
    _ webView: WKWebView, requestMediaCapturePermissionFor origin: WKSecurityOrigin,
    initiatedByFrame frame: WKFrameInfo, type: WKMediaCaptureType,
    decisionHandler: @escaping (WKPermissionDecision) -> Void
  ) {
    let editor =
      frame.isMainFrame && origin.protocol == "http" && origin.host == "127.0.0.1"
      && origin.port == server.origin?.port
    decisionHandler(editor ? .grant : .deny)
  }

  func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
    applyPencilMode()
  }

  func webView(
    _ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!,
    withError error: Error
  ) {
    if (error as NSError).code != NSURLErrorCancelled { show(error) }
  }

  func webViewWebContentProcessDidTerminate(_ webView: WKWebView) { webView.reload() }

  private func command(_ name: String) {
    web.callAsyncJavaScript(
      "window.memexCommand?.(name)", arguments: ["name": name], in: nil, in: .page
    ) { _ in }
  }

  private func applyPencilMode() {
    web.callAsyncJavaScript(
      "window.memexPencilOnly = enabled", arguments: ["enabled": pencilOnly], in: nil, in: .page
    ) { _ in }
  }

  override var keyCommands: [UIKeyCommand]? {
    let commands: [(String, String, UIKeyModifierFlags)] = [
      ("Open Project Folder", "o", [.command, .shift]), ("New Page", "n", .command),
      ("Command Menu", "k", .command), ("Undo", "z", .command), ("Redo", "z", [.command, .shift]),
      ("Ask Agent", "a", .alternate),
      (pencilOnly ? "Allow Finger Ink" : "Pencil Only", "p", [.command, .shift]),
    ]
    return commands.map { title, input, flags in
      let item = UIKeyCommand(input: input, modifierFlags: flags, action: #selector(shortcut(_:)))
      item.discoverabilityTitle = title
      item.wantsPriorityOverSystemBehavior = true
      return item
    }
  }

  @objc private func shortcut(_ key: UIKeyCommand) {
    switch key.input {
    case "o": pick()
    case "n": command("new")
    case "k": command("menu")
    case "z": command(key.modifierFlags.contains(.shift) ? "redo" : "undo")
    case "a": command("ask")
    case "p": togglePencilMode()
    default: break
    }
  }

  private func togglePencilMode() {
    pencilOnly.toggle()
    UserDefaults.standard.set(pencilOnly, forKey: "pencilOnly")
    applyPencilMode()
    UIMenuSystem.main.setNeedsRebuild()
  }

  private func pick() {
    let picker = UIDocumentPickerViewController(forOpeningContentTypes: [.folder], asCopy: false)
    picker.delegate = self
    present(picker, animated: true)
  }

  func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL])
  {
    if let url = urls.first { project.select(url) }
  }

  private final class Handler: NSObject, WKScriptMessageHandlerWithReply {
    weak var editor: MemexWebView?
    init(_ editor: MemexWebView) { self.editor = editor }

    func userContentController(
      _ controller: WKUserContentController, didReceive message: WKScriptMessage,
      replyHandler reply: @escaping (Any?, String?) -> Void
    ) {
      let origin = message.frameInfo.securityOrigin
      guard let editor, message.frameInfo.isMainFrame, origin.protocol == "http",
        origin.host == "127.0.0.1",
        origin.port == editor.server.origin?.port, let body = message.body as? String
      else {
        reply(nil, "Unknown editor.")
        return
      }
      // r[impl host.native.llm-origin-gate]
      if message.name == "memexLlm" {
        editor.llm.request(body, reply: reply)
        return
      }
      // r[impl host.window.origin-gate]
      if message.name == "memexHost" {
        editor.hostBridge.request(body, reply: reply)
        return
      }
      if message.name == "ipadShare" {
        guard let url = URL(string: body), url.scheme == "https" else {
          reply(nil, "Invalid link.")
          return
        }
        let sheet = UIActivityViewController(activityItems: [url], applicationActivities: nil)
        sheet.popoverPresentationController?.sourceView = editor.view
        sheet.popoverPresentationController?.sourceRect = CGRect(
          x: editor.view.bounds.midX, y: editor.view.bounds.midY, width: 1, height: 1)
        editor.present(sheet, animated: true)
        reply(nil, nil)
        return
      }
      let args = try? JSONSerialization.jsonObject(with: Data(body.utf8)) as? Object
      switch args?["op"] as? String {
      case "pushToken":
        // r[impl push.reg.ipad]
        reply(CallPush.shared.registration ?? "null", nil)
      case "pencilOnly":
        editor.togglePencilMode()
        reply("null", nil)
      case "pick":
        editor.pick()
        reply("null", nil)
      case "delete":
        let alert = UIAlertController(
          title: "Delete the open page from Files?", message: args?["path"] as? String,
          preferredStyle: .alert)
        alert.addAction(
          UIAlertAction(title: "Cancel", style: .cancel) { _ in reply(nil, "Cancelled.") })
        alert.addAction(
          UIAlertAction(title: "Delete", style: .destructive) { _ in
            editor.project.request(body, reply: reply)
          })
        editor.present(alert, animated: true)
      default: editor.project.request(body, reply: reply)
      }
    }
  }
}
