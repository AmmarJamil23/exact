import UIKit
import XCTest

final class Observe: XCTestCase {
  @MainActor func testPortrait() { visit(.portrait) }
  @MainActor func testLeft() { visit(.landscapeLeft) }
  @MainActor func testRight() { visit(.landscapeRight) }
  @MainActor func testHomeLeft() { visit(.landscapeLeft, throughHome: true) }
  @MainActor func testHomeRight() { visit(.landscapeRight, throughHome: true) }

  @MainActor private func visit(_ pose: UIDeviceOrientation, throughHome: Bool = false) {
    continueAfterFailure = false
    let device = XCUIDevice.shared
    let app = XCUIApplication(bundleIdentifier: "org.example.glassvisit")
    let turn = XCUIApplication(bundleIdentifier: "org.example.measureturn")
    var events = [[String: Any]]()

    func mark(_ name: String, _ facts: [String: Any] = [:]) {
      events.append([
        "name": name, "at": Date().timeIntervalSince1970,
        "uptime": ProcessInfo.processInfo.systemUptime,
        "facts": facts,
      ])
    }
    func capture(_ name: String) {
      mark(name + "-start")
      keep(name, XCTAttachment(screenshot: XCUIScreen.main.screenshot()))
      mark(name + "-end")
    }
    defer {
      if let data = try? JSONSerialization.data(
        withJSONObject: events, options: [.prettyPrinted, .sortedKeys])
      {
        keep("events", XCTAttachment(data: data, uniformTypeIdentifier: "public.json"))
      } else {
        XCTFail("Could not save launch times")
      }
    }
    app.terminate()
    XCTAssertTrue(app.wait(for: .notRunning, timeout: 10))
    turn.launch()
    device.orientation = pose
    let gauge: String
    switch pose {
    case .portrait: gauge = "Portrait-402-874"
    case .landscapeLeft: gauge = "Left-874-402"
    case .landscapeRight: gauge = "Right-874-402"
    default: return XCTFail("Unsupported starting pose")
    }
    XCTAssertTrue(turn.staticTexts[gauge].waitForExistence(timeout: 8), turn.debugDescription)
    mark("pose", ["gauge": gauge, "frame": rect(turn), "throughHome": throughHome])
    capture("pose")
    let home = XCUIApplication(bundleIdentifier: "com.apple.springboard")
    if throughHome {
      device.press(.home)
      XCTAssertTrue(home.icons["FirstSave"].waitForExistence(timeout: 8))
      capture("home")
    }
    XCTAssertEqual(app.state, .notRunning)
    XCTAssertEqual(device.orientation, pose)
    mark("launch", ["state": app.state.rawValue, "pose": device.orientation.rawValue])
    if throughHome {
      home.icons["FirstSave"].tap()
    } else {
      app.launch()
    }
    XCTAssertTrue(app.wait(for: .runningForeground, timeout: 15))
    mark("foreground")
    capture("launched")
    XCTAssertTrue(app.staticTexts["Saved 0"].waitForExistence(timeout: 10))
    mark("zero", ["frame": rect(app)])
    keep("tree-at-zero", XCTAttachment(string: app.debugDescription))
    capture("zero")
    let compare = app.buttons["Compare"]
    XCTAssertFalse(app.buttons["fresh-account"].exists)
    mark("compare", ["frame": rect(compare)])
    compare.tap()
    XCTAssertTrue(app.buttons["fresh-account"].waitForExistence(timeout: 8))
    capture("compared")
    keep("tree-compared", XCTAttachment(string: app.debugDescription))
    for (i, name) in ["first-account", "fresh-account", "first-save", "fresh-save"].enumerated() {
      let button = app.buttons[name]
      XCTAssertTrue(button.isHittable)
      mark("tap", ["id": name, "title": button.label, "frame": rect(button)])
      button.tap()
      let receipt = "Saved \(i + 1)"
      XCTAssertTrue(app.staticTexts[receipt].waitForExistence(timeout: 5))
      mark(receipt)
    }
    capture("four")
    XCTAssertEqual(app.frame.size, CGSize(width: 402, height: 874))
    XCTAssertEqual(app.buttons["fresh-account"].frame.size, CGSize(width: 318, height: 58))
    app.terminate()
    XCTAssertTrue(app.wait(for: .notRunning, timeout: 8))
    mark("quit")
  }

  private func keep(_ name: String, _ file: XCTAttachment) {
    file.name = name
    file.lifetime = .keepAlways
    add(file)
  }

  @MainActor private func rect(_ element: XCUIElement) -> [Double] {
    let f = element.frame
    return [f.minX, f.minY, f.width, f.height]
  }
}
