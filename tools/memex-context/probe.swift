// memex-context probe: permissions and window metadata, one JSON line per call.
// Build: swiftc -O probe.swift -o .build/probe
import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

func now() -> Double { Date().timeIntervalSince1970 }
func ms(_ t0: Double) -> Double { ((now() - t0) * 1000 * 100).rounded() / 100 }

var out: [String: Any] = [:]
var timing: [String: Double] = [:]

var t = now()
out["screen_recording"] = CGPreflightScreenCaptureAccess()
out["accessibility"] = AXIsProcessTrusted()
timing["preflight_ms"] = ms(t)

// 1. Front app: NSWorkspace, needs no permission.
t = now()
let app = NSWorkspace.shared.frontmostApplication
out["app"] = app?.localizedName ?? ""
out["bundle"] = app?.bundleIdentifier ?? ""
let pid = app?.processIdentifier ?? 0
timing["front_app_ms"] = ms(t)

// 2. Window list: owner names always; kCGWindowName only with Screen Recording.
t = now()
var cgTitle = ""
var named = 0, total = 0
if let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] {
  for w in list where (w[kCGWindowLayer as String] as? Int) == 0 {
    total += 1
    let name = w[kCGWindowName as String] as? String ?? ""
    if !name.isEmpty { named += 1 }
    if cgTitle.isEmpty, (w[kCGWindowOwnerPID as String] as? Int32) == pid, !name.isEmpty { cgTitle = name }
  }
}
out["cg_title"] = cgTitle
out["cg_windows"] = total
out["cg_windows_named"] = named
timing["cg_window_list_ms"] = ms(t)

// 3. AX focused window title: needs Accessibility.
t = now()
var axTitle = ""
if pid != 0 {
  let el = AXUIElementCreateApplication(pid)
  var win: CFTypeRef?
  if AXUIElementCopyAttributeValue(el, kAXFocusedWindowAttribute as CFString, &win) == .success, let w = win {
    var title: CFTypeRef?
    if AXUIElementCopyAttributeValue(w as! AXUIElement, kAXTitleAttribute as CFString, &title) == .success {
      axTitle = title as? String ?? ""
    }
  }
}
out["ax_title"] = axTitle
timing["ax_title_ms"] = ms(t)

// 4. Idle seconds since last input: no permission.
t = now()
out["idle_s"] = (CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: CGEventType(rawValue: ~0)!) * 10).rounded() / 10
timing["idle_ms"] = ms(t)

// 5. Pasteboard change count: no permission.
t = now()
out["pb_change"] = NSPasteboard.general.changeCount
out["pb_types"] = (NSPasteboard.general.types ?? []).prefix(4).map { $0.rawValue }
timing["pasteboard_ms"] = ms(t)

out["timing"] = timing
let data = try! JSONSerialization.data(withJSONObject: out, options: [.sortedKeys])
print(String(data: data, encoding: .utf8)!)
