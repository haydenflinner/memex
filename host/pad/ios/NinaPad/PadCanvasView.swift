import QuartzCore
import SwiftUI
import UIKit

/// A UIView whose backing layer is a CAMetalLayer — wgpu's Metal backend
/// takes it over entirely (`setDrawableSize` at surface configure), so all
/// this view does is forward size, input and frames.
final class PadCanvasView: UIView {
    override class var layerClass: AnyClass { CAMetalLayer.self }

    var store: DocStore?

    /// Identity of the pad currently owning the engine — a re-load
    /// (`ninapad_load`) must re-attach, not resize.
    private var attachedPad: UnsafeMutableRawPointer?
    private var link: CADisplayLink?
    private var t0 = CACurrentMediaTime()
    private var inkTouch: UITouch?
    private var panTouch: UITouch?
    private var panLast = CGPoint.zero

    override init(frame: CGRect) {
        super.init(frame: frame)
        commonInit()
    }

    required init?(coder: NSCoder) {
        super.init(coder: coder)
        commonInit()
    }

    private func commonInit() {
        isMultipleTouchEnabled = true
        backgroundColor = .clear
        let pinch = UIPinchGestureRecognizer(target: self, action: #selector(onPinch(_:)))
        addGestureRecognizer(pinch)
        let undoTap = UITapGestureRecognizer(target: self, action: #selector(onUndoTap))
        undoTap.numberOfTouchesRequired = 2
        addGestureRecognizer(undoTap)
        let redoTap = UITapGestureRecognizer(target: self, action: #selector(onRedoTap))
        redoTap.numberOfTouchesRequired = 3
        addGestureRecognizer(redoTap)
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        guard link == nil else { return }
        let l = CADisplayLink(target: self, selector: #selector(tick(_:)))
        l.isPaused = true
        l.add(to: .main, forMode: .common)
        link = l
    }

    /// The engine early-outs frames it doesn't need; the link pauses and
    /// every FFI mutation calls `kick()` to run it again.
    func kick() {
        link?.isPaused = false
    }

    @objc private func tick(_ l: CADisplayLink) {
        guard let pad = store?.pad else {
            l.isPaused = true
            return
        }
        if ninapad_render(pad, CACurrentMediaTime() - t0) == 0 {
            l.isPaused = true
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard let pad = store?.pad else { return }
        let scale = Double(window?.screen.scale ?? 1)
        let (w, h) = (bounds.width, bounds.height)
        guard w > 1, h > 1 else { return }
        layer.contentsScale = scale
        if attachedPad != UnsafeMutableRawPointer(pad) {
            let layerPtr = Unmanaged.passUnretained(layer).toOpaque()
            if ninapad_gpu_attach(pad, layerPtr, w, h, scale) == 0 {
                attachedPad = UnsafeMutableRawPointer(pad)
            } else {
                store?.error = String(cString: ninapad_last_error())
                return
            }
        } else {
            ninapad_resize(pad, w, h, scale)
        }
        kick()
    }

    /// Re-attach after the store swaps in a new pad. Called on every
    /// `updateUIView`, so it early-outs when the pointer is unchanged.
    func padChanged() {
        let current = store?.pad.map { UnsafeMutableRawPointer($0) }
        if attachedPad != current {
            attachedPad = nil
            setNeedsLayout()
        }
        kick()
    }

    // ---- input ------------------------------------------------------------

    private func px(_ p: CGPoint) -> (Double, Double) {
        let s = Double(window?.screen.scale ?? 1)
        return (p.x * s, p.y * s)
    }

    private func pressure(_ t: UITouch) -> Double {
        t.maximumPossibleForce > 0 ? Double(t.force / t.maximumPossibleForce) : 0.5
    }

    private func wantsInk(_ t: UITouch) -> Bool {
        t.type == .pencil || (store?.fingerDraws == true && t.type == .direct)
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let pad = store?.pad else { return }
        for t in touches {
            if wantsInk(t), inkTouch == nil {
                inkTouch = t
                let (x, y) = px(t.preciseLocation(in: self))
                ninapad_ink_begin(pad, x, y, pressure(t), t.timestamp * 1000)
            } else if panTouch == nil, t.type != .pencil {
                panTouch = t
                panLast = t.location(in: self)
            }
        }
        kick()
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let pad = store?.pad else { return }
        for t in touches {
            if t === inkTouch {
                // Replay coalesced samples — Pencil batches at ~240Hz while
                // touch delivery ticks at frame rate.
                let moves = event?.coalescedTouches(for: t) ?? [t]
                for m in moves {
                    let (x, y) = px(m.preciseLocation(in: self))
                    ninapad_ink_move(pad, x, y, pressure(m), m.timestamp * 1000)
                }
            } else if t === panTouch {
                let s = Double(window?.screen.scale ?? 1)
                let loc = t.location(in: self)
                ninapad_pan(pad, (loc.x - panLast.x) * s, (loc.y - panLast.y) * s)
                panLast = loc
            }
        }
        kick()
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        finish(touches, cancelled: false)
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        finish(touches, cancelled: true)
    }

    private func finish(_ touches: Set<UITouch>, cancelled: Bool) {
        guard let pad = store?.pad else { return }
        for t in touches {
            if t === inkTouch {
                inkTouch = nil
                if cancelled { ninapad_ink_cancel(pad) } else { ninapad_ink_end(pad) }
            } else if t === panTouch {
                panTouch = nil
                ninapad_set_view(pad)
            }
        }
        store?.refresh()
        kick()
    }

    @objc private func onPinch(_ g: UIPinchGestureRecognizer) {
        guard let pad = store?.pad else { return }
        let (x, y) = px(g.location(in: self))
        ninapad_zoom(pad, x, y, Double(g.scale))
        g.scale = 1
        if g.state == .ended || g.state == .cancelled {
            ninapad_set_view(pad)
        }
        kick()
    }

    @objc private func onUndoTap() {
        if store?.undo() == true { kick() }
    }

    @objc private func onRedoTap() {
        if store?.redo() == true { kick() }
    }
}

struct PadCanvasRepresentable: UIViewRepresentable {
    @ObservedObject var store: DocStore
    /// Bumped by the store when the pad pointer is replaced.
    var generation: Int

    func makeUIView(context: Context) -> PadCanvasView {
        let v = PadCanvasView()
        v.store = store
        return v
    }

    func updateUIView(_ v: PadCanvasView, context: Context) {
        v.store = store
        _ = generation
        v.padChanged()
    }
}
