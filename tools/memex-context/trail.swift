// memex-context trail: a local journal of what you were doing around each copy.
//
// Build:  swiftc -O trail.swift -o .build/trail
// Run:    .build/trail [--journal DIR] [--every SECONDS] [--vlm URL] [--for SECONDS]
//         .build/trail --frame shot.png [--vlm URL]   # distil one stand-in frame, print a record
//         .build/trail --metadata-only --quiet --journal ~/.nina/trail   # the deployed recorder
//
// --metadata-only is the deployed mode (tools/hayden-time/install.lina). It never reads a
// window title, never captures a frame and never stores clipboard text: a clip record
// keeps the length, the types and a 16-hex sha256 (the join key to the clipboard page).
// It refuses --vlm. --quiet stops the stdout copy of each record.
//
// Records (one JSON object per line, in DIR/context-YYYY-MM-DD.jsonl):
//   kind "app"   an app came to the front (event-driven, no polling)
//   kind "tick"  a periodic context sample: app, window title, idle, optional frame line
//   kind "clip"  the pasteboard changed: types, a short preview, sha256, the context before it
//   kind "after" CLIP_AFTER seconds after a clip: the apps and titles seen since the copy
//   kind "sys"   the machine slept or woke, or the screen locked or unlocked
//
// Nothing leaves the machine. The only network call is to --vlm, which must be a
// loopback URL (the bonsai2 serve.py contract: POST /generate {prompt, images}).
// Frames are never written to disk: a frame lives in memory until it is distilled.
import AppKit
import ApplicationServices
import CoreGraphics
import CryptoKit
import Foundation
import ImageIO
import ScreenCaptureKit
import UniformTypeIdentifiers
import Vision

// MARK: options

var journalDir = NSString(string: "~/.memex/context").expandingTildeInPath
var every: Double = 30
var vlmURL: String? = nil
var runFor: Double = 0
var framePath: String? = nil
var metadataOnly = false
var quiet = false
let clipAfter: Double = 15
do {
  var it = CommandLine.arguments.dropFirst().makeIterator()
  while let a = it.next() {
    switch a {
    case "--journal": journalDir = NSString(string: it.next()!).expandingTildeInPath
    case "--every": every = Double(it.next()!)!
    case "--vlm": vlmURL = it.next()!
    case "--for": runFor = Double(it.next()!)!
    case "--frame": framePath = it.next()!
    case "--metadata-only": metadataOnly = true
    case "--quiet": quiet = true
    default: FileHandle.standardError.write("unknown option \(a)\n".data(using: .utf8)!); exit(2)
    }
  }
}
if metadataOnly && (vlmURL != nil || framePath != nil) {
  FileHandle.standardError.write("--metadata-only refuses --vlm and --frame: no pixels in this mode\n".data(using: .utf8)!)
  exit(2)
}
if let v = vlmURL, let host = URL(string: v)?.host, !["127.0.0.1", "localhost", "::1"].contains(host) {
  FileHandle.standardError.write("--vlm must be a loopback URL: frames never leave this machine\n".data(using: .utf8)!)
  exit(2)
}

// MARK: journal

func isoNow() -> String {
  let f = ISO8601DateFormatter(); f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
  return f.string(from: Date())
}
func journalPath() -> String {
  let f = DateFormatter(); f.dateFormat = "yyyy-MM-dd"
  return "\(journalDir)/context-\(f.string(from: Date())).jsonl"
}
func emit(_ rec: [String: Any]) {
  var r = rec; r["ts"] = isoNow()
  let line = String(data: try! JSONSerialization.data(withJSONObject: r, options: [.sortedKeys]), encoding: .utf8)! + "\n"
  if !quiet { print(line, terminator: "") }
  if framePath != nil { return }
  try? FileManager.default.createDirectory(atPath: journalDir, withIntermediateDirectories: true,
                                           attributes: [.posixPermissions: 0o700])
  let p = journalPath()
  if let h = FileHandle(forWritingAtPath: p) { h.seekToEndOfFile(); h.write(line.data(using: .utf8)!); h.closeFile() }
  else { FileManager.default.createFile(atPath: p, contents: line.data(using: .utf8)!, attributes: [.posixPermissions: 0o600]) }
}

// MARK: metadata (cheap: no screenshots)

struct Ctx { var app = "", bundle = "", title = "", titleSource = "", idle = 0.0, pid: pid_t = 0 }

func frontContext() -> Ctx {
  var c = Ctx()
  guard let app = NSWorkspace.shared.frontmostApplication else { return c }
  c.app = app.localizedName ?? ""; c.bundle = app.bundleIdentifier ?? ""; c.pid = app.processIdentifier
  c.idle = (CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: CGEventType(rawValue: ~0)!) * 10).rounded() / 10
  if metadataOnly { return c }  // no titles, even when a grant exists
  // Accessibility: the focused window's title.
  if AXIsProcessTrusted() {
    let el = AXUIElementCreateApplication(c.pid)
    var win: CFTypeRef?, title: CFTypeRef?
    if AXUIElementCopyAttributeValue(el, kAXFocusedWindowAttribute as CFString, &win) == .success,
       AXUIElementCopyAttributeValue(win as! AXUIElement, kAXTitleAttribute as CFString, &title) == .success,
       let t = title as? String, !t.isEmpty { c.title = t; c.titleSource = "ax" }
  }
  // Screen Recording: CGWindowList fills kCGWindowName.
  if c.title.isEmpty, let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] {
    for w in list where (w[kCGWindowLayer as String] as? Int) == 0 && (w[kCGWindowOwnerPID as String] as? Int32) == c.pid {
      if let n = w[kCGWindowName as String] as? String, !n.isEmpty { c.title = n; c.titleSource = "cg"; break }
    }
  }
  return c
}
func ctxDict(_ c: Ctx) -> [String: Any] {
  var d: [String: Any] = ["app": c.app, "bundle": c.bundle, "idle_s": Int(c.idle)]
  if !c.title.isEmpty { d["title"] = c.title; d["title_src"] = c.titleSource }
  return d
}

// MARK: frames (needs Screen Recording; never stored)

func scaled(_ img: CGImage, width: Int) -> CGImage {
  let h = img.height * width / img.width
  let ctx = CGContext(data: nil, width: width, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                      space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
  ctx.interpolationQuality = .medium
  ctx.draw(img, in: CGRect(x: 0, y: 0, width: width, height: h))
  return ctx.makeImage()!
}
func jpeg(_ img: CGImage) -> Data {
  let d = NSMutableData()
  let dst = CGImageDestinationCreateWithData(d, UTType.jpeg.identifier as CFString, 1, nil)!
  CGImageDestinationAddImage(dst, img, [kCGImageDestinationLossyCompressionQuality: 0.6] as CFDictionary)
  CGImageDestinationFinalize(dst)
  return d as Data
}
func ocrHead(_ img: CGImage, chars: Int = 240) -> String {
  let req = VNRecognizeTextRequest(); req.recognitionLevel = .fast
  try? VNImageRequestHandler(cgImage: img).perform([req])
  let s = (req.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: " | ")
  return String(s.prefix(chars))
}
// A 64-bit average hash of an 8x8 grey thumbnail: unchanged screens skip the model.
func ahash(_ img: CGImage) -> UInt64 {
  var px = [UInt8](repeating: 0, count: 64)
  let ctx = CGContext(data: &px, width: 8, height: 8, bitsPerComponent: 8, bytesPerRow: 8,
                      space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)!
  ctx.draw(img, in: CGRect(x: 0, y: 0, width: 8, height: 8))
  let mean = px.reduce(0) { $0 + Int($1) } / 64
  return px.enumerated().reduce(UInt64(0)) { $0 | (Int($1.element) > mean ? 1 << UInt64($1.offset) : 0) }
}
var lastHash: UInt64? = nil

// UNTESTED in the spike: this process had no Screen Recording grant (see README).
func captureMain() async -> CGImage? {
  guard CGPreflightScreenCaptureAccess() else { return nil }
  guard let content = try? await SCShareableContent.current, let display = content.displays.first else { return nil }
  let filter = SCContentFilter(display: display, excludingWindows: [])
  let cfg = SCStreamConfiguration()
  cfg.width = 1280; cfg.height = 1280 * display.height / display.width  // capture already downscaled
  cfg.showsCursor = false
  return try? await SCScreenshotManager.captureImage(contentFilter: filter, configuration: cfg)
}

// ctx is nil for a stand-in frame: the live front app did not draw it, and a small
// model trusts a text hint over the pixels (it named the wrong app in the spike).
func describe(_ jpg: Data, ctx: Ctx?) -> String? {
  guard let v = vlmURL, let url = URL(string: v + "/generate") else { return nil }
  var hint = ""
  if let ctx { hint = "Front app: \(ctx.app)."; if !ctx.title.isEmpty { hint += " Window: \(ctx.title)." } }
  let body: [String: Any] = [
    "prompt": "\(hint.isEmpty ? "" : hint + " ")This is a screenshot. In one short line (under 20 words), say what the person is doing: the task and its subject. No preamble.",
    "max_tokens": 40,
    "images": ["data:image/jpeg;base64," + jpg.base64EncodedString()],
  ]
  var req = URLRequest(url: url); req.httpMethod = "POST"; req.timeoutInterval = 30
  req.setValue("application/json", forHTTPHeaderField: "Content-Type")
  req.httpBody = try! JSONSerialization.data(withJSONObject: body)
  let sem = DispatchSemaphore(value: 0); var out: String? = nil
  URLSession.shared.dataTask(with: req) { d, _, _ in
    if let d, let j = try? JSONSerialization.jsonObject(with: d) as? [String: Any] {
      out = (j["text"] ?? j["reply"] ?? j["output"]) as? String
    }
    sem.signal()
  }.resume()
  sem.wait()
  return out.map { $0.split(whereSeparator: \.isNewline).first.map(String.init) ?? $0 }
}

func frameLine(_ img: CGImage, ctx: Ctx?) -> [String: Any] {
  var r: [String: Any] = [:]
  let t0 = CFAbsoluteTimeGetCurrent()
  let small = img.width > 1280 ? scaled(img, width: 1280) : img
  let h = ahash(small)
  if let last = lastHash, (last ^ h).nonzeroBitCount <= 2 { r["frame"] = "unchanged"; return r }
  lastHash = h
  let jpg = jpeg(small)
  r["ocr_head"] = ocrHead(small)
  let t1 = CFAbsoluteTimeGetCurrent()
  if let line = describe(jpg, ctx: ctx) { r["line"] = line }
  let t2 = CFAbsoluteTimeGetCurrent()
  r["frame_ms"] = Int((t1 - t0) * 1000); r["vlm_ms"] = Int((t2 - t1) * 1000); r["jpeg_bytes"] = jpg.count
  return r
}

// MARK: one-shot: distil a stand-in frame

if let p = framePath {
  let src = CGImageSourceCreateWithURL(URL(fileURLWithPath: p) as CFURL, nil)!
  let img = CGImageSourceCreateImageAtIndex(src, 0, nil)!
  var rec: [String: Any] = ["kind": "tick", "standin_frame": (p as NSString).lastPathComponent]
  rec.merge(ctxDict(frontContext())) { a, _ in a }
  rec.merge(frameLine(img, ctx: nil)) { a, _ in a }
  emit(rec)
  exit(0)
}

// MARK: daemon

var recent: [(Date, Ctx)] = []  // context seen recently, for clip before/after
func remember(_ c: Ctx) {
  recent.append((Date(), c)); recent.removeAll { Date().timeIntervalSince($0.0) > 120 }
}
var lastFront = ""
NSWorkspace.shared.notificationCenter.addObserver(forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main) { _ in
  let c = frontContext(); remember(c)
  if c.bundle != lastFront { lastFront = c.bundle; emit(["kind": "app"].merging(ctxDict(c)) { a, _ in a }) }
}

let concealed: Set<String> = ["org.nspasteboard.ConcealedType", "org.nspasteboard.TransientType", "com.agilebits.onepassword"]
var pbCount = NSPasteboard.general.changeCount
var clipSeq = 0
Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { _ in
  let pb = NSPasteboard.general
  guard pb.changeCount != pbCount else { return }
  pbCount = pb.changeCount
  let types = (pb.types ?? []).map(\.rawValue)
  let c = frontContext(); remember(c)
  clipSeq += 1
  let id = "\(Int(Date().timeIntervalSince1970))-\(clipSeq)"
  var rec: [String: Any] = ["kind": "clip", "clip": id, "types": Array(types.prefix(4))]
  if types.contains(where: concealed.contains) {
    rec["concealed"] = true  // password managers mark secrets: record that a copy happened, nothing else
  } else if let s = pb.string(forType: .string) {
    rec["chars"] = s.count
    if !metadataOnly { rec["preview"] = String(s.prefix(80)).replacingOccurrences(of: "\n", with: " ") }
    rec["sha256"] = SHA256.hash(data: Data(s.utf8)).map { String(format: "%02x", $0) }.joined().prefix(16)
  }
  rec["during"] = ctxDict(c)
  if let prev = recent.dropLast().last(where: { $0.1.bundle != c.bundle || $0.1.title != c.title }) {
    rec["before"] = ctxDict(prev.1).merging(["s_ago": Int(Date().timeIntervalSince(prev.0))]) { a, _ in a }
  }
  emit(rec)
  let at = Date()
  DispatchQueue.main.asyncAfter(deadline: .now() + clipAfter) {
    remember(frontContext())
    var seen: [[String: Any]] = []
    var keys = Set<String>()
    for (t, cx) in recent where t >= at {
      let k = cx.bundle + "\u{1}" + cx.title
      if keys.insert(k).inserted { seen.append(ctxDict(cx).merging(["s_after": Int(t.timeIntervalSince(at))]) { a, _ in a }) }
    }
    emit(["kind": "after", "clip": id, "within_s": Int(clipAfter), "seen": seen])
  }
}

Timer.scheduledTimer(withTimeInterval: every, repeats: true) { _ in
  let c = frontContext(); remember(c)
  Task {
    var rec: [String: Any] = ["kind": "tick"]
    rec.merge(ctxDict(c)) { a, _ in a }
    if metadataOnly { /* no frame path at all */ }
    else if c.idle < every, let img = await captureMain() { rec.merge(frameLine(img, ctx: c)) { a, _ in a } }
    else if !CGPreflightScreenCaptureAccess() { rec["frame"] = "no-permission" }
    else { rec["frame"] = "idle" }
    emit(rec)
  }
}

// Sleep, wake, lock and unlock: they tell "away" from "the recorder was off".
for (name, ev) in [(NSWorkspace.willSleepNotification, "sleep"), (NSWorkspace.didWakeNotification, "wake"),
                   (NSWorkspace.screensDidSleepNotification, "screens-sleep"), (NSWorkspace.screensDidWakeNotification, "screens-wake")] {
  NSWorkspace.shared.notificationCenter.addObserver(forName: name, object: nil, queue: .main) { _ in emit(["kind": "sys", "event": ev]) }
}
for (name, ev) in [("com.apple.screenIsLocked", "lock"), ("com.apple.screenIsUnlocked", "unlock")] {
  DistributedNotificationCenter.default().addObserver(forName: Notification.Name(name), object: nil, queue: .main) { _ in
    emit(["kind": "sys", "event": ev])
  }
}

emit(["kind": "start", "mode": metadataOnly ? "metadata-only" : "full", "screen_recording": CGPreflightScreenCaptureAccess(), "accessibility": AXIsProcessTrusted(),
      "every_s": every, "vlm": vlmURL ?? ""])
// The app already in front at start: no activation event announces it.
do { let c = frontContext(); remember(c); lastFront = c.bundle; emit(["kind": "app"].merging(ctxDict(c)) { a, _ in a }) }
if runFor > 0 { DispatchQueue.main.asyncAfter(deadline: .now() + runFor) { exit(0) } }
NSApplication.shared.setActivationPolicy(.prohibited)
RunLoop.main.run()
