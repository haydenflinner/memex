import XCTest

final class OrientationTests: XCTestCase {
  @MainActor func testRotation() {
    let app = XCUIApplication()
    app.launchArguments = ["-editorURL", "memex://open/#/welcome"]
    app.launch()
    let editor = app.webViews.firstMatch
    XCTAssertTrue(editor.waitForExistence(timeout: 20))
    for orientation in [UIDeviceOrientation.portrait, .landscapeLeft] {
      XCUIDevice.shared.orientation = orientation
      let horizontal = orientation.isLandscape
      let rotated = NSPredicate { _, _ in
        (editor.frame.width > editor.frame.height) == horizontal
      }
      let ready = XCTNSPredicateExpectation(predicate: rotated, object: editor)
      XCTAssertEqual(XCTWaiter.wait(for: [ready], timeout: 10), .completed)
      XCTAssertTrue(app.frame.contains(editor.frame))
    }
  }
}
