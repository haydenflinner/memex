import UIKit

// r[impl host.ipad.pencil]
// Leave the actual touches with WebKit. A second stroke recognizer would
// duplicate samples and break pointer capture during a streamed stroke.
final class PencilBridge: NSObject, UIPencilInteractionDelegate {
  var toggle: (() -> Void)?

  func attach(to view: UIView) {
    let interaction = UIPencilInteraction()
    interaction.delegate = self
    view.addInteraction(interaction)
  }

  func pencilInteraction(
    _ interaction: UIPencilInteraction, didReceiveTap tap: UIPencilInteraction.Tap
  ) {
    toggle?()
  }

  func pencilInteraction(
    _ interaction: UIPencilInteraction, didReceiveSqueeze squeeze: UIPencilInteraction.Squeeze
  ) {
    if squeeze.phase == .ended { toggle?() }
  }
}
