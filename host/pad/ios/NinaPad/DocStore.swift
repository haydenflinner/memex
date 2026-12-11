import SwiftUI
import UniformTypeIdentifiers

/// The `.loro` file type — declared as an imported+exported UTI in Info.plist.
let loroType = UTType("com.dsa.nina.loro") ?? UTType(filenameExtension: "loro") ?? .data

/// Owns the Rust `Pad` handle. Every FFI call funnels through here or
/// through `PadCanvasView`'s input handlers — all on the main thread,
/// matching the engine's single-threaded design.
@MainActor
final class DocStore: ObservableObject {
    @Published var title = ""
    @Published var status = ""
    @Published var error: String?
    @Published var pen = "comment" {
        didSet { applyPen() }
    }
    /// Debug affordance for devices without a Pencil (or the simulator).
    @Published var fingerDraws = false

    private(set) var pad: OpaquePointer?

    init() {
        if let url = Bundle.main.url(forResource: "Sample", withExtension: "loro"),
           let data = try? Data(contentsOf: url)
        {
            replace(with: data)
        } else {
            newDoc()
        }
    }

    func newDoc() {
        if let old = pad { ninapad_free(old) }
        pad = ninapad_new()
        refresh()
    }

    func replace(with data: Data) {
        let p: OpaquePointer? = data.withUnsafeBytes {
            ninapad_load($0.baseAddress?.assumingMemoryBound(to: UInt8.self), $0.count)
        }
        if let p {
            if let old = pad { ninapad_free(old) }
            pad = p
            error = nil
            refresh()
        } else {
            error = lastError()
        }
    }

    /// CRDT-merge a picked `.loro` into the open doc — the merge path a
    /// sync client will exercise continuously.
    func merge(with data: Data) {
        guard let pad else { return replace(with: data) }
        let rc = data.withUnsafeBytes {
            ninapad_merge(pad, $0.baseAddress?.assumingMemoryBound(to: UInt8.self), $0.count)
        }
        if rc != 0 { error = lastError() }
        refresh()
    }

    func exportData() -> Data? {
        guard let pad else { return nil }
        var n = 0
        guard let p = ninapad_save(pad, &n) else {
            error = lastError()
            return nil
        }
        defer { ninapad_free_bytes(p, n) }
        return Data(bytes: p, count: n)
    }

    func undo() -> Bool {
        guard let pad, ninapad_undo(pad) != 0 else { return false }
        refresh()
        return true
    }

    func redo() -> Bool {
        guard let pad, ninapad_redo(pad) != 0 else { return false }
        refresh()
        return true
    }

    func refresh() {
        guard let pad else { return }
        if let raw = ninapad_info_json(pad) {
            defer { ninapad_free_str(raw) }
            let info = String(cString: raw)
            if let data = info.data(using: .utf8),
               let j = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
            {
                title = j["title"] as? String ?? "untitled"
                status = "cards \(j["cards"] ?? 0) · strokes \(j["strokes"] ?? 0) · layers \(j["layers"] ?? 0) · undo \(j["undo"] ?? 0)"
            }
        }
        applyPen()
    }

    private func applyPen() {
        pen.withCString { c in
            if let pad { ninapad_set_pen(pad, c) }
        }
    }

    private func lastError() -> String {
        String(cString: ninapad_last_error())
    }
}
