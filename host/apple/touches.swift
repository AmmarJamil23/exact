// The touch runner (LLP 1080.000 D1): one XCTest UI test that taps the device's screen, so a touch comes from
// the HID system and reaches the app through UIKit's own hit-testing and
// gesture recognizers. A phone accepts one drive over the CoreDevice tunnel.
// A simulator connects to the driver, announces a loopback port and answers
// JSON lines. After hangup it waits on that port for another session, which opens with
// `{"token":T,"app":bundle id}`, and ends after ten idle minutes or `quit`.
//   {"op":"tap","point":[x,y],"screen":[x,y]?,"display":[w,h]?,"double":bool?}
//                                a tap at a point in the app's scene, points
//                                → {"done":true,"injected":{"start":ms,"end":ms,"via":…}}
//                                `screen` may instead be two to five points: that
//                                many fingers, down together and lifted together
//                                (a four-finger tap opens the dev menu)
//   {"op":"drag","point":[x,y],"to":[x,y],"press":s,"velocity":v,"hold":s,"screen":[x,y]?,"screenTo":[x,y]?,"display":[w,h]?}
//                                one whole gesture (LLP 1080.000 §11): press,
//                                one straight drag at `v` points per second
//                                (the header says pixels; on the simulator a
//                                drag at v covers v points a second, measured
//                                at 3x), hold, lift; `to` equal to `point` is
//                                a still press for `press + hold`
//                                → {"done":true,"injected":{"start":ms,"end":ms,"via":…}}
//                                A drag with `screen` may give `path`, one to eight
//                                legs {"to":[x,y],"over":s,"hold":s} in place of `to`
//   {"op":"fingers","fingers":[{"screen":[x,y],"down":s?,"press":s,"path":[leg,…]},…],"display":[w,h]}
//                                one to five fingers in one record, each on its
//                                own clock: down `down` seconds after the start
//                                (default 0), still for `press`, along its legs as
//                                a drag's path, and lifted at their end, all within
//                                10 s. XCTest also plays a finger that lands later
//                                as an instant tap at its point as the record
//                                starts, so give `down` only where that tap is
//                                harmless. Of two fingers, list first the one that
//                                lifts last, or their touches trade paths at the
//                                first lift (`Synthesizer.fingers`, Xcode 27.2)
//                                → {"done":true,"injected":{"start":ms,"end":ms,"via":"synthesizer"}}
//   {"op":"foreground"}          → {"state":"runningForeground"|…}
//   {"op":"orientation","to":O}  turns the device (portrait, portraitUpsideDown,
//                                landscapeLeft, landscapeRight) → {"device":O}
//   {"op":"springboard","action":"home"|"lock"|"tap"|"hold"|"swipe"|"tree"|"find",
//    "point":[x,y]?,"to":[x,y]?,"seconds":s?,"label":exactLabel?}
//                                → {"done":true}, {"tree":snapshot} or {"elements":[snapshot,…]}
//                                snapshot: label, identifier, type, frame [x,y,w,h], children
//   SpringBoard gestures with `screen` and `display` use the same synthesizer
//   as app gestures: fixed portrait screen points on the named display. A tap's
//   `screen` may be several fingers, as an app tap's.
//   A swipe also needs `screenTo`; `velocity` (points/s, default 1000) and
//   `hold` (seconds, default 0) control its move and hold before lifting.
//   {"op":"tree","max":n?}       the app's accessibility hierarchy from one snapshot, in document order
//                                → {"elements":[{depth,type,identifier?,label?,title?,placeholder?,value?,
//                                   frame:[x,y,w,h],enabled,selected,hasFocus},…],"truncated":bool,"frame":[…]}
//                                at most `max` (default 1,500) elements; frames in the app's points
//   {"op":"type","text":s}       key presses to whatever has keyboard focus (`Synthesizer.type`),
//                                at most 500 characters → {"done":true}
//   {"op":"screen"}              → {"displays":[[short,long],…],"orientation":O}, each display's
//                                size as a gesture's `display` names it
//   {"op":"quit"}                ends the test
// `tap {back:true}` locates UIKit's Back button through XCTest and taps it.
// A tap's `screen`, the same point in the screen's fixed, portrait space,
// sends it through XCTest's own event synthesizer (`Synthesizer`), and a
// drag's `screen` and `screenTo` send it there too, built as XCTest's own
// drag is, a still press, then one move, and held as a finger holds it
// (`Synthesizer.drag`). A named display must match; a refused or unfinished
// synthesis fails without a coordinate fallback. A request with only scene
// coordinates uses `XCUICoordinate` only on a single-screen device.
// SpringBoard archive operations (LLP 1126.001 WP14) use the same session.
// It never launches, activates or terminates the app: the driver owns its lifecycle.
import XCTest
import UIKit
import Foundation

final class ExactTouches: XCTestCase {
    func testDrive() throws {
        let env = ProcessInfo.processInfo.environment
        guard let token = env["EXACT_TOUCH_TOKEN"], var app = env["EXACT_TOUCH_APP"] else {
            XCTFail("EXACT_TOUCH_TOKEN and EXACT_TOUCH_APP are required"); return
        }
        signal(SIGPIPE, SIG_IGN) // a driver that hung up mid-reply ends its session, not the runner
        #if targetEnvironment(simulator)
        guard let endpoint = env["EXACT_TOUCH_CONNECT"] else { XCTFail("EXACT_TOUCH_CONNECT is required"); return }
        let parts = endpoint.split(separator: ":")
        guard parts.count == 2, let port = UInt16(parts[1]) else { XCTFail("bad endpoint \(endpoint)"); return }
        let listener: Listener? = try Listener()
        var link: Link? = try Link(host: String(parts[0]), port: port)
        #else
        let listener: Listener? = nil
        var link: Link? = try Listener.phoneDriver(env)
        #endif
        var hello: [String: Any] = ["ready": true, "token": token, "pid": getpid()]
        if let listener { hello["listen"] = Int(listener.port) }
        link?.send(hello)
        while true {
            guard let session = link else {
                // The next session's first line is the token and its app.
                guard let listener, let next = listener.accept(idle: 600) else { return }
                guard let line = next.next(), let hello = (try? JSONSerialization.jsonObject(with: Data(line.utf8))) as? [String: Any],
                      hello["token"] as? String == token, let named = hello["app"] as? String else { next.close(); continue }
                app = named
                next.send(["ready": true, "token": token, "pid": getpid(), "listen": Int(listener.port), "app": named])
                link = next
                continue
            }
            guard let line = session.next() else { session.close(); link = nil; continue }
            guard let req = (try? JSONSerialization.jsonObject(with: Data(line.utf8))) as? [String: Any], let op = req["op"] as? String else {
                session.send(["error": "unreadable request"]); continue
            }
            // Socket reads block this run loop. Deliver pending lifecycle notifications before
            // XCTest reads app state, including a fresh launch after Home or the Lock Screen.
            for _ in 0..<64 { if CFRunLoopRunInMode(.defaultMode, 0, true) != .handledSource { break } }
            // Fresh each request: the app is launched after the runner starts.
            let target = XCUIApplication(bundleIdentifier: app)
            switch op {
            case "springboard":
                do { session.send(try Self.springboard(req)) }
                catch { session.send(["error": String(describing: error)]) }
            case "foreground":
                session.send(["state": Self.name(target.state)])
            case "tap":
                if req["back"] as? Bool == true {
                    guard target.state == .runningForeground else { session.send(["error": "Native Back requires the app in the foreground; reopen its agent session and retry"]); continue }
                    guard let container = req["container"] as? String, !container.isEmpty else { session.send(["error": "Native Back requires its navigation container; rebuild the app and retry"]); continue }
                    let containers = target.descendants(matching: .any).matching(identifier: container)
                    let owners = containers.count
                    guard owners == 1 else { session.send(["error": "Native Back found \(owners) navigation containers; settle the route and give each container a unique accessibility identifier"]); continue }
                    let buttons = containers.element.buttons.matching(identifier: "BackButton")
                    let count = buttons.count
                    guard count == 1 else { session.send(["error": "Native Back found \(count) Back buttons; settle a pushed route with a native bar and retry"]); continue }
                    buttons.element.tap()
                    session.send(["done": true]); continue
                }
                guard let p = req["point"] as? [Double], p.count == 2, p.allSatisfy(\.isFinite) else { session.send(["error": "tap needs a finite point"]); continue }
                guard target.state == .runningForeground else { session.send(["error": "the app is \(Self.name(target.state)), not in the foreground"]); continue }
                let start = Date().timeIntervalSince1970 * 1000
                var via = "synthesizer"
                let destination: (points: [CGPoint], id: Int)?
                do { destination = try Displays.fingers(req) }
                catch { session.send(["error": String(describing: error)]); continue }
                let size = (req["display"] as? [Double]).flatMap { $0.count == 2 ? CGSize(width: $0[0], height: $0[1]) : nil }
                let double = req["double"] as? Bool == true
                switch destination.map({ Synthesizer.tap($0.points, display: $0.id, double: double, bounds: size) }) ?? .missing {
                case .injected: break
                // An unfinished touch may still land, so never replay it
                case .unfinished: session.send(["error": "XCTest's event synthesizer did not finish the tap in 5 s; nothing more was injected"]); continue
                case .missing, .refused:
                    guard destination == nil else { session.send(["error": "XCTest could not inject the tap on the requested display; no coordinate fallback was sent"]); continue }
                    via = "coordinate"
                    let at = target.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: p[0], dy: p[1]))
                    if double { at.doubleTap() } else { at.tap() }
                }
                session.send(["done": true, "injected": ["start": start, "end": Date().timeIntervalSince1970 * 1000, "via": via]])
            case "drag":
                guard let p = req["point"] as? [Double], p.count == 2, let q = req["to"] as? [Double], q.count == 2, (p + q).allSatisfy(\.isFinite),
                      let press = req["press"] as? Double, let hold = req["hold"] as? Double, let velocity = req["velocity"] as? Double,
                      [press, hold, velocity].allSatisfy({ $0.isFinite && $0 >= 0 }) else { session.send(["error": "drag needs finite points and non-negative press, hold and velocity"]); continue }
                guard target.state == .runningForeground else { session.send(["error": "the app is \(Self.name(target.state)), not in the foreground"]); continue }
                let start = Date().timeIntervalSince1970 * 1000
                let destination: (point: CGPoint, id: Int)?
                do { destination = try Displays.target(req) }
                catch { session.send(["error": String(describing: error)]); continue }
                let fixed = { (key: String) in (req[key] as? [Double]).flatMap { $0.count == 2 && $0.allSatisfy(\.isFinite) ? CGPoint(x: $0[0], y: $0[1]) : nil } }
                let size = (req["display"] as? [Double]).flatMap { $0.count == 2 ? CGSize(width: $0[0], height: $0[1]) : nil }
                if req["path"] != nil {
                    guard let destination else { session.send(["error": "path needs a screen start and one to eight legs"]); continue }
                    guard let points = Self.legs(req["path"]), press + points.reduce(0, { $0 + $1.1 + $1.2 }) <= 10 else { session.send(["error": "invalid path or duration past 10 s"]); continue }
                    let outcome = Synthesizer.path(from: destination.point, legs: points, press: press, display: destination.id, bounds: size)
                    guard outcome == .injected else { session.send(["error": "XCTest's synthesizer did not inject the complete path; no fallback was injected"]); continue }
                    session.send(["done": true, "injected": ["start": start, "end": Date().timeIntervalSince1970 * 1000, "via": "synthesizer"]]); continue
                }
                if let destination {
                    guard let to = fixed("screenTo") else { session.send(["error": "drag needs a finite screenTo on the requested display"]); continue }
                    let outcome = Synthesizer.drag(from: destination.point, to: to, press: press, velocity: velocity, hold: hold, display: destination.id, bounds: size)
                    if outcome == .unfinished { session.send(["error": "XCTest's event synthesizer did not finish the drag in time; nothing more was injected"]); continue }
                    if outcome == .injected { session.send(["done": true, "injected": ["start": start, "end": Date().timeIntervalSince1970 * 1000, "via": "synthesizer"]]); continue }
                    session.send(["error": "XCTest could not inject the drag on the requested display; no coordinate fallback was sent"]); continue
                }
                let zero = target.coordinate(withNormalizedOffset: .zero)
                let from = zero.withOffset(CGVector(dx: p[0], dy: p[1]))
                if p == q { from.press(forDuration: press + hold) }
                else { from.press(forDuration: press, thenDragTo: zero.withOffset(CGVector(dx: q[0], dy: q[1])), withVelocity: XCUIGestureVelocity(velocity), thenHoldForDuration: hold) }
                session.send(["done": true, "injected": ["start": start, "end": Date().timeIntervalSince1970 * 1000, "via": "coordinate"]])
            case "fingers":
                guard target.state == .runningForeground else { session.send(["error": "the app is \(Self.name(target.state)), not in the foreground"]); continue }
                guard let list = req["fingers"] as? [[String: Any]], (1...5).contains(list.count),
                      let dimensions = req["display"] as? [Double], dimensions.count == 2, dimensions.allSatisfy({ $0.isFinite && $0 > 0 }) else {
                    session.send(["error": "fingers needs one to five fingers and the display's size"]); continue
                }
                let size = CGSize(width: dimensions[0], height: dimensions[1])
                guard let display = Displays.showing(size) else { session.send(["error": "the gesture's display does not match exactly one XCTest display; no touch was injected"]); continue }
                let fingers = list.compactMap { finger -> Synthesizer.Finger? in
                    guard let at = Displays.points(finger["screen"]), at.count == 1, let press = finger["press"] as? Double,
                          press.isFinite, press >= 0, let down = finger["down"] == nil ? 0 : finger["down"] as? Double,
                          down.isFinite, down >= 0, let legs = Self.legs(finger["path"]) else { return nil }
                    return Synthesizer.Finger(at: at[0], down: down, press: press, legs: legs)
                }
                guard fingers.count == list.count, fingers.allSatisfy({ $0.end <= 10 }) else {
                    session.send(["error": "each finger needs one finite screen point, a non-negative press, a non-negative down if it has one and one to eight legs, the gesture ending within 10 s; no touch was injected"]); continue
                }
                let start = Date().timeIntervalSince1970 * 1000
                switch Synthesizer.fingers(fingers, display: display, bounds: size) {
                case .injected: session.send(["done": true, "injected": ["start": start, "end": Date().timeIntervalSince1970 * 1000, "via": "synthesizer"]])
                case .unfinished: session.send(["error": "XCTest's event synthesizer did not finish the fingers' gesture in time; nothing more was injected"])
                case .missing, .refused: session.send(["error": "XCTest could not inject the fingers' gesture on the requested display"])
                }
            case "pinch":
                // Two fingers, each from `screen` to `screenTo` (fixed screen points, as a drag's ends).
                guard let from = req["screen"] as? [[Double]], let to = req["screenTo"] as? [[Double]], from.count == 2, to.count == 2,
                      (from + to).allSatisfy({ $0.count == 2 && $0.allSatisfy(\.isFinite) }),
                      let over = req["over"] as? Double, over.isFinite, over > 0, over <= 2 else { session.send(["error": "pinch needs two fingers' finite screen and screenTo points and over in (0, 2] s"]); continue }
                guard target.state == .runningForeground else { session.send(["error": "the app is \(Self.name(target.state)), not in the foreground"]); continue }
                let destination: (points: [CGPoint], id: Int)?
                do { destination = try Displays.fingers(req) }
                catch { session.send(["error": String(describing: error)]); continue }
                let start = Date().timeIntervalSince1970 * 1000
                let size = (req["display"] as? [Double]).flatMap { $0.count == 2 ? CGSize(width: $0[0], height: $0[1]) : nil }
                let point = { (p: [Double]) in CGPoint(x: p[0], y: p[1]) }
                switch Synthesizer.pinch(from: from.map(point), to: to.map(point), press: 0.05, over: over, hold: 0.05, display: destination?.id, bounds: size) {
                case .injected: session.send(["done": true, "injected": ["start": start, "end": Date().timeIntervalSince1970 * 1000, "via": "synthesizer"]])
                case .unfinished: session.send(["error": "XCTest's event synthesizer did not finish the pinch in time; nothing more was injected"])
                case .missing, .refused: session.send(["error": "XCTest could not inject the pinch on the requested display"])
                }
            case "orientation":
                let names: [String: UIDeviceOrientation] = ["portrait": .portrait, "portraitUpsideDown": .portraitUpsideDown, "landscapeLeft": .landscapeLeft, "landscapeRight": .landscapeRight]
                guard let to = (req["to"] as? String).flatMap({ names[$0] }) else { session.send(["error": "orientation: one of \(names.keys.sorted())"]); continue }
                XCUIDevice.shared.orientation = to
                session.send(["device": names.first { $0.value == XCUIDevice.shared.orientation }?.key ?? "other"])
            case "tree":
                guard target.state == .runningForeground else { session.send(["error": "the app is \(Self.name(target.state)), not in the foreground"]); continue }
                do {
                    let root = try target.snapshot()
                    let cap = max(1, min((req["max"] as? Int) ?? 1500, 5000))
                    var elements: [[String: Any]] = []
                    let window = Tree.window(of: root)
                    Tree.walk(root, depth: 0, window: window, cap: cap, into: &elements)
                    session.send(["elements": elements, "truncated": elements.count >= cap, "frame": Tree.rect(window)])
                } catch { session.send(["error": "the app's accessibility snapshot failed: \(error)"]) }
            case "type":
                guard let text = req["text"] as? String else { session.send(["error": "type needs text"]); continue }
                guard target.state == .runningForeground else { session.send(["error": "the app is \(Self.name(target.state)), not in the foreground"]); continue }
                guard text.count <= 500 else { session.send(["error": "type takes at most 500 characters at a time"]); continue }
                switch Synthesizer.type(text) {
                case .injected: session.send(["done": true])
                case .unfinished: session.send(["error": "XCTest's event synthesizer did not finish typing in time; part of the text may have been typed"])
                case .refused: session.send(["error": "XCTest's event synthesizer refused the keystrokes"])
                case .missing:
                    // XCUIElement.typeText instead, which needs an element its snapshot shows focused and ends the test without one.
                    guard target.descendants(matching: .any).matching(NSPredicate(format: "hasKeyboardFocus == true")).count > 0 else {
                        session.send(["error": "no element has keyboard focus; tap a text field first"]); continue
                    }
                    target.typeText(text)
                    session.send(["done": true])
                }
            case "screen":
                session.send(["displays": Displays.sizes, "orientation": Self.orientation(XCUIDevice.shared.orientation)])
            case "quit":
                session.send(["done": true]); session.close(); return
            default:
                session.send(["error": "unknown op \(op)"])
            }
        }
    }

    /// A path's legs, one to eight `{"to":[x,y],"over":s,"hold":s}` in fixed screen points, each finite with
    /// non-negative times; nil for anything else.
    static func legs(_ value: Any?) -> [(CGPoint, Double, Double)]? {
        guard let legs = value as? [[String: Any]], (1...8).contains(legs.count) else { return nil }
        let points = legs.compactMap { leg -> (CGPoint, Double, Double)? in
            guard let to = leg["to"] as? [Double], to.count == 2, to.allSatisfy(\.isFinite),
                  let over = leg["over"] as? Double, let held = leg["hold"] as? Double,
                  [over, held].allSatisfy({ $0.isFinite && $0 >= 0 }) else { return nil }
            return (CGPoint(x: to[0], y: to[1]), over, held)
        }
        return points.count == legs.count ? points : nil
    }

    static func name(_ s: XCUIApplication.State) -> String {
        switch s {
        case .runningForeground: return "runningForeground"
        case .runningBackground: return "runningBackground"
        case .runningBackgroundSuspended: return "runningBackgroundSuspended"
        case .notRunning: return "notRunning"
        default: return "unknown"
        }
    }

    static func orientation(_ o: UIDeviceOrientation) -> String {
        switch o {
        case .portrait: return "portrait"
        case .portraitUpsideDown: return "portraitUpsideDown"
        case .landscapeLeft: return "landscapeLeft"
        case .landscapeRight: return "landscapeRight"
        case .faceUp: return "faceUp"
        case .faceDown: return "faceDown"
        default: return "unknown"
        }
    }

    static func springboard(_ request: [String: Any]) throws -> [String: Any] {
        let spring = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        func refuse(_ why: String) -> NSError { NSError(domain: "ExactTouches", code: 1, userInfo: [NSLocalizedDescriptionKey: why]) }
        if request["screen"] != nil || request["display"] != nil || request["screenTo"] != nil {
            func fixed(_ key: String) throws -> CGPoint {
                guard let xy = request[key] as? [Double], xy.count == 2, xy.allSatisfy(\.isFinite) else { throw refuse("SpringBoard needs a finite \(key) in fixed portrait screen points") }
                return CGPoint(x: xy[0], y: xy[1])
            }
            guard let dimensions = request["display"] as? [Double], dimensions.count == 2,
                  dimensions.allSatisfy({ $0.isFinite && $0 > 0 }),
                  let display = Displays.showing(CGSize(width: dimensions[0], height: dimensions[1])) else {
                throw refuse("SpringBoard display does not match an XCTest display; supply its screen size in points")
            }
            let started = Date().timeIntervalSince1970 * 1000
            let outcome: Synthesizer.Outcome
            let size = CGSize(width: dimensions[0], height: dimensions[1])
            switch request["action"] as? String {
            case "tap":
                guard let fingers = Displays.points(request["screen"]) else { throw refuse("SpringBoard tap needs one finite screen point, or two to five, in fixed portrait screen points") }
                outcome = Synthesizer.tap(fingers, display: display, bounds: size)
            case "hold":
                guard let seconds = request["seconds"] as? Double, seconds.isFinite, seconds > 0, seconds <= 5 else { throw refuse("SpringBoard hold needs seconds in 0...5") }
                let from = try fixed("screen")
                outcome = Synthesizer.drag(from: from, to: from, press: seconds, velocity: 0, hold: 0, display: display, bounds: size)
            case "swipe":
                guard let velocity = (request["velocity"] ?? 1000.0) as? Double, velocity.isFinite, velocity > 0,
                      let hold = (request["hold"] ?? 0.0) as? Double, hold.isFinite, hold >= 0, hold <= 5 else {
                    throw refuse("SpringBoard swipe needs a positive velocity and hold in 0...5 seconds")
                }
                let from = try fixed("screen"), to = try fixed("screenTo")
                // Leave the synthesizer's five-second completion allowance within the driver's 15-second request limit
                let duration = 0.1 + Double(hypot(to.x - from.x, to.y - from.y)) / velocity + hold
                guard duration.isFinite, duration <= 9 else { throw refuse("SpringBoard swipe exceeds 9 seconds; increase velocity or reduce the distance or hold") }
                outcome = Synthesizer.drag(from: from, to: to, press: 0.1, velocity: velocity, hold: hold, display: display, bounds: size)
            default: throw refuse("SpringBoard screen coordinates need tap, hold or swipe")
            }
            switch outcome {
            case .injected: return ["done": true, "injected": ["start": started, "end": Date().timeIntervalSince1970 * 1000, "via": "synthesizer", "display": display]]
            case .unfinished: throw refuse("XCTest's event synthesizer did not finish the SpringBoard gesture; nothing more was injected")
            case .missing, .refused: throw refuse("XCTest's event synthesizer could not inject the SpringBoard gesture on the requested display; no coordinate fallback was sent")
            }
        }
        func point(_ key: String) throws -> XCUICoordinate {
            guard let xy = request[key] as? [Double], xy.count == 2, xy.allSatisfy(\.isFinite) else { throw refuse("SpringBoard needs a finite \(key)") }
            return spring.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: xy[0], dy: xy[1]))
        }
        func tree(_ node: any XCUIElementSnapshot) -> [String: Any] {
            let frame = node.frame
            return ["label": node.label, "identifier": node.identifier, "type": node.elementType.rawValue,
                    "frame": [frame.minX, frame.minY, frame.width, frame.height], "children": node.children.map(tree)]
        }
        switch request["action"] as? String {
        case "home": XCUIDevice.shared.press(.home)
        case "lock":
            let selector = NSSelectorFromString("pressLockButton")
            guard XCUIDevice.shared.responds(to: selector) else { throw refuse("this XCTest has no pressLockButton for the locked archive read") }
            _ = XCUIDevice.shared.perform(selector)
        case "tap": try point("point").tap()
        case "hold":
            guard let seconds = request["seconds"] as? Double, seconds.isFinite, seconds > 0, seconds <= 5 else { throw refuse("SpringBoard hold needs seconds in 0...5") }
            try point("point").press(forDuration: seconds)
        case "swipe": try point("point").press(forDuration: 0.1, thenDragTo: point("to"))
        case "tree": return ["tree": tree(try spring.snapshot())]
        case "find":
            guard let label = request["label"] as? String else { throw refuse("SpringBoard find needs an exact label") }
            let elements = spring.descendants(matching: .any).matching(NSPredicate(format: "label == %@", label)).allElementsBoundByIndex
            return ["elements": try elements.map { tree(try $0.snapshot()) }]
        default: throw refuse("unknown SpringBoard action")
        }
        return ["done": true]
    }
}

/// XCTest's own event synthesizer, the SPI WebDriverAgent drives
/// (`XCSynthesizedEventRecord`, `XCPointerEventPath`, `XCUIDevice
/// eventSynthesizer`; LLP 1080.000 §1, P3): a tap injected as the public
/// call injects it, without their wait for the app to go idle and
/// their spacing between gestures, which cost 0.4–2 s a tap (§9, P2). The
/// driver's dispatch-log barrier still checks every touch landed.
enum Synthesizer {
    private typealias Alloc = @convention(c) (AnyClass, Selector) -> AnyObject
    private typealias InitPath = @convention(c) (AnyObject, Selector, CGPoint, Double) -> AnyObject
    private typealias Lift = @convention(c) (AnyObject, Selector, Double) -> Void
    private typealias Move = @convention(c) (AnyObject, Selector, CGPoint, Double) -> Void
    private typealias InitRecord = @convention(c) (AnyObject, Selector, NSString, Int) -> AnyObject
    private typealias InitRecordOnDisplay = @convention(c) (AnyObject, Selector, NSString, Int, Int) -> AnyObject
    private typealias Add = @convention(c) (AnyObject, Selector, AnyObject) -> Void
    private typealias Get = @convention(c) (AnyObject, Selector) -> AnyObject?
    private typealias Synthesize = @convention(c) (AnyObject, Selector, AnyObject, @escaping @convention(block) (Bool, NSError?) -> Void) -> Void

    private static func imp<T>(_ cls: AnyClass?, _ name: String, _ type: T.Type, classMethod: Bool = false) -> (Selector, T)? {
        let sel = NSSelectorFromString(name)
        guard let cls, let method = classMethod ? class_getClassMethod(cls, sel) : class_getInstanceMethod(cls, sel) else { return nil }
        return (sel, unsafeBitCast(method_getImplementation(method), to: type))
    }

    enum Outcome { case injected, refused, unfinished, missing }

    /// Keep fixed portrait screen points strictly inside the display's hittable interior.
    /// On rotated screens (`landscapeLeft`, `portraitUpsideDown`), window edge `x == 0` maps
    /// to `fixed == max`, which BackBoard drops as out-of-bounds (#1942).
    private static func clamp(_ point: CGPoint, to bounds: CGSize?) -> CGPoint {
        guard let bounds, bounds.width > 0, bounds.height > 0 else { return point }
        let w = min(bounds.width, bounds.height), h = max(bounds.width, bounds.height)
        let inset: CGFloat = 0.5
        return CGPoint(
            x: min(max(point.x, inset), max(inset, w - inset)),
            y: min(max(point.y, inset), max(inset, h - inset))
        )
    }

    /// A touch down at each point of `at`, in portrait screen points, all
    /// together, lifted together 50 ms later; `double`, the same again 150 ms
    /// after the first went down, as fingers' double tap.
    static func tap(_ at: [CGPoint], display: Int?, double: Bool = false, bounds: CGSize? = nil) -> Outcome {
        touches(at.map { ($0, 0, [], 0.05) } + (double ? at.map { ($0, 0.15, [], 0.2) } : []), display: display, bounds: bounds, within: 5)
    }

    /// A touch down at `from` (portrait screen points, as `tap`), held `press`
    /// seconds, moved straight to `to` at `velocity` points a second, held
    /// `hold` seconds and lifted, on `display`. As in XCTest's own drag, a
    /// waypoint at `from` at `press` keeps the press still and one at `to`
    /// ends the move; the synthesizer plays the path's last stretch until the
    /// lift, whatever its waypoint's offset. The hold ends as a finger's does:
    /// a waypoint at `to` keeps it still, then in its last 150 ms the finger
    /// steps a point across the drag and back, a waypoint every 33 ms, played
    /// as a move each frame, and UIKit's velocity along the drag is 0 by the
    /// lift. Without the steps the content glides on (a 300-point drag held
    /// 300 ms on a plain UIKit list, Xcode 27.1): with nothing between the
    /// move's waypoint and the lift, the synthesizer stretched the move to the
    /// lift (205 points), and with a still waypoint alone, UIKit had no sample
    /// and kept the move's velocity (516 to 531). A hold under 83 ms has no
    /// room for a step, and the move slows into it. The step goes to the side
    /// that stays on the display, `bounds` either way round, taller than wide
    /// as its fixed portrait space is.
    static func drag(from: CGPoint, to: CGPoint, press: Double, velocity: Double, hold: Double, display: Int?, bounds: CGSize?) -> Outcome {
        let distance = Double(hypot(to.x - from.x, to.y - from.y))
        return path(from: from, legs: [(to, velocity > 0 ? distance / velocity : 0, hold)], press: press, display: display, bounds: bounds)
    }

    /// All legs share one pointer path and one lift. Every hold ends with the same resting samples as a straight drag.
    static func path(from: CGPoint, legs: [(CGPoint, Double, Double)], press: Double, display: Int?, bounds: CGSize?) -> Outcome {
        fingers([Finger(at: from, down: 0, press: press, legs: legs)], display: display, bounds: bounds)
    }

    /// A finger of a gesture: down at `at` (portrait screen points) `down` seconds after the gesture starts, still for
    /// `press`, then along `legs` as `path` moves one, and lifted at their end.
    struct Finger {
        let at: CGPoint, down: Double, press: Double, legs: [(CGPoint, Double, Double)]
        /// When it lifts, in seconds from the gesture's start.
        var end: Double { down + press + legs.reduce(0) { $0 + $1.1 + $1.2 } }
    }

    /// Fingers in one record, so UIKit sees them on the glass together, each down, moved and lifted on its own clock.
    /// XCTest's synthesizer also plays a finger that lands after the record's start as an instant tap at its point as
    /// the record starts, and keeps each touch on its finger's path only until a finger lifts before another: with
    /// two fingers the touches stay on their paths when the one listed first lifts last, else the other finger's
    /// touch ends where the first lifts and the first's goes on along the other's path; with three the touches
    /// trade paths at each lift, in every order tried. Every touch still begins, moves and ends once (Xcode 27.2).
    static func fingers(_ fingers: [Finger], display: Int?, bounds: CGSize?) -> Outcome {
        let paths = fingers.map { finger -> (at: CGPoint, down: Double, moves: [(to: CGPoint, offset: Double)], lift: Double) in
            let moves = waypoints(from: finger.at, legs: finger.legs, press: finger.press, bounds: bounds)
            return (finger.at, finger.down, moves.map { (to: $0.0, offset: finger.down + $0.1) }, finger.end)
        }
        return touches(paths, display: display, bounds: bounds, within: 5 + (fingers.map(\.end).max() ?? 0))
    }

    /// The waypoints of `path`'s finger, in seconds from its touch down.
    private static func waypoints(from: CGPoint, legs: [(CGPoint, Double, Double)], press: Double, bounds: CGSize?) -> [(CGPoint, Double)] {
        // A stationary leg extends the preceding hold, including its resting samples before the lift.
        var segments: [(CGPoint, Double, Double)] = []
        for (to, travel, hold) in legs {
            if let last = segments.last, to == last.0, travel == 0 { segments[segments.count - 1].2 += hold }
            else { segments.append((to, travel, hold)) }
        }
        var moves: [(CGPoint, Double)] = press > 0 ? [(from, press)] : []
        var start = from, offset = press
        for (index, leg) in segments.enumerated() {
            let (to, travel, hold) = leg
            let distance = Double(hypot(to.x - start.x, to.y - start.y))
            let moved = offset + travel, lift = moved + hold, step = 1.0 / 30, still = max(moved, lift - 0.15)
            if distance > 0 { moves.append((to, moved)) }
            if distance > 0 {
                var across = CGPoint(x: to.x - (to.y - start.y) / CGFloat(distance), y: to.y + (to.x - start.x) / CGFloat(distance))
                let fixed = bounds.map { CGSize(width: min($0.width, $0.height), height: max($0.width, $0.height)) }
                if let fixed, !CGRect(origin: .zero, size: fixed).contains(across) { across = CGPoint(x: 2 * to.x - across.x, y: 2 * to.y - across.y) }
                if still > moved { moves.append((to, still)) }
                for t in stride(from: still + step, through: lift - 1.5 * step + 0.001, by: 2 * step) { moves += [(across, t), (to, t + step)] }
            }
            // A following move must start after the hold, rather than stretching back to the previous sample.
            if hold > 0 && index < segments.count - 1 { moves.append((to, lift)) }
            start = to; offset = lift
        }
        return moves
    }

    /// `text` as key presses to whatever has keyboard focus, 60 characters a second, as XCUIElement.typeText
    /// sends them but without its check, against its own snapshot, that an element has focus: a view that
    /// takes text without exposing itself focused still gets it, and with nothing focused the keys go nowhere.
    static func type(_ text: String) -> Outcome {
        typealias InitText = @convention(c) (AnyObject, Selector) -> AnyObject
        typealias TypeText = @convention(c) (AnyObject, Selector, NSString, Double, UInt, Bool) -> Void
        let pathClass: AnyClass? = NSClassFromString("XCPointerEventPath"), recordClass: AnyClass? = NSClassFromString("XCSynthesizedEventRecord")
        guard let alloc = imp(pathClass, "alloc", Alloc.self, classMethod: true), let recordAlloc = imp(recordClass, "alloc", Alloc.self, classMethod: true),
              let initText = imp(pathClass, "initForTextInput", InitText.self), let typeText = imp(pathClass, "typeText:atOffset:typingSpeed:shouldRedact:", TypeText.self),
              let initRecord = imp(recordClass, "initWithName:interfaceOrientation:", InitRecord.self), let add = imp(recordClass, "addPointerEventPath:", Add.self),
              let synthesizer = imp(XCUIDevice.self, "eventSynthesizer", Get.self), let device = synthesizer.1(XCUIDevice.shared, synthesizer.0) else { return .missing }
        let syn = NSSelectorFromString("synthesizeEvent:completion:")
        guard let method = class_getInstanceMethod(object_getClass(device), syn) else { return .missing }
        let path = initText.1(alloc.1(pathClass!, alloc.0), initText.0)
        typeText.1(path, typeText.0, text as NSString, 0, 60, false)
        let record = initRecord.1(recordAlloc.1(recordClass!, recordAlloc.0), initRecord.0, "exact-type" as NSString, UIInterfaceOrientation.portrait.rawValue)
        add.1(record, add.0, path)
        var result: Bool?
        unsafeBitCast(method_getImplementation(method), to: Synthesize.self)(device, syn, record) { ok, _ in DispatchQueue.main.async { result = ok } }
        let deadline = Date().addingTimeInterval(3 + Double(text.count) / 60)
        while result == nil, Date() < deadline { RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.005)) }
        return result.map { $0 ? .injected : .refused } ?? .unfinished
    }

    /// Two fingers down together at `from`, held `press` seconds, moved
    /// straight to `to` over `over` seconds in sixtieths, held `hold` seconds
    /// and lifted together: a pinch, which UIKit's own recognizers read
    /// (a zoomable scroll view's, LLP 1057.001.000 §6).
    static func pinch(from: [CGPoint], to: [CGPoint], press: Double, over: Double, hold: Double, display: Int?, bounds: CGSize? = nil) -> Outcome {
        let steps = max(1, Int((over * 60).rounded()))
        let paths = zip(from, to).map { start, end in
            (start, 0.0, (1...steps).map { i in
                let t = CGFloat(i) / CGFloat(steps)
                return (to: CGPoint(x: start.x + (end.x - start.x) * t, y: start.y + (end.y - start.y) * t), offset: press + over * Double(t))
            } + (hold > 0 ? [(to: end, offset: press + over + hold)] : []), press + over + hold + 0.016)
        }
        return touches(paths, display: display, bounds: bounds, within: 5 + press + over + hold)
    }

    /// Several touches in one record, each down at its point at its offset, moved to each point at its offset in
    /// seconds, and lifted at `lift`. `injected` or `refused` by the completion, `unfinished` when none came `within`
    /// seconds (it may still land), `missing` when this Xcode has no such SPI. The completion comes once the touches
    /// have played. Offsets go in whole milliseconds: at unrounded sixtieths of a second the synthesizer played none of
    /// a drag's hold and lifted 50 ms after its move (Xcode 27.1).
    private static func touches(_ fingers: [(at: CGPoint, down: Double, moves: [(to: CGPoint, offset: Double)], lift: Double)], display: Int?, bounds: CGSize?, within: Double) -> Outcome {
        let pathClass: AnyClass? = NSClassFromString("XCPointerEventPath"), recordClass: AnyClass? = NSClassFromString("XCSynthesizedEventRecord")
        guard let alloc = imp(pathClass, "alloc", Alloc.self, classMethod: true), let recordAlloc = imp(recordClass, "alloc", Alloc.self, classMethod: true),
              let initPath = imp(pathClass, "initForTouchAtPoint:offset:", InitPath.self),
              let up = imp(pathClass, "liftUpAtOffset:", Lift.self), let initRecord = imp(recordClass, "initWithName:interfaceOrientation:", InitRecord.self),
              let add = imp(recordClass, "addPointerEventPath:", Add.self), let synthesizer = imp(XCUIDevice.self, "eventSynthesizer", Get.self),
              let device = synthesizer.1(XCUIDevice.shared, synthesizer.0) else { return .missing }
        let initOnDisplay = imp(recordClass, "initWithName:displayID:interfaceOrientation:", InitRecordOnDisplay.self)
        let moveTo = imp(pathClass, "moveToPoint:atOffset:", Move.self)
        if display != nil, initOnDisplay == nil { return .missing }
        if fingers.contains(where: { !$0.moves.isEmpty }), moveTo == nil { return .missing }
        let syn = NSSelectorFromString("synthesizeEvent:completion:")
        guard let method = class_getInstanceMethod(object_getClass(device), syn) else { return .missing }
        let ms = { (seconds: Double) in (seconds * 1000).rounded() / 1000 }
        let paths = fingers.map { finger in
            let path = initPath.1(alloc.1(pathClass!, alloc.0), initPath.0, clamp(finger.at, to: bounds), ms(finger.down))
            if let moveTo { for move in finger.moves { moveTo.1(path, moveTo.0, clamp(move.to, to: bounds), ms(move.offset)) } }
            up.1(path, up.0, ms(finger.lift))
            return path
        }
        let blank = recordAlloc.1(recordClass!, recordAlloc.0), portrait = UIInterfaceOrientation.portrait.rawValue
        let record = if let display, let initOnDisplay { initOnDisplay.1(blank, initOnDisplay.0, "exact" as NSString, display, portrait) }
            else { initRecord.1(blank, initRecord.0, "exact" as NSString, portrait) }
        for path in paths { add.1(record, add.0, path) }
        var result: Bool?
        unsafeBitCast(method_getImplementation(method), to: Synthesize.self)(device, syn, record) { ok, _ in DispatchQueue.main.async { result = ok } }
        let deadline = Date().addingTimeInterval(within)
        while result == nil, Date() < deadline { RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.005)) }
        return result.map { $0 ? .injected : .refused } ?? .unfinished
    }
}

/// The simulator's loopback port or the paired phone's CoreDevice endpoint.
final class Listener {
    let fd: Int32
    let port: UInt16
    init() throws {
        let fd = socket(AF_INET, SOCK_STREAM, 0)
        self.fd = fd
        var addr = sockaddr_in()
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = 0
        inet_pton(AF_INET, "127.0.0.1", &addr.sin_addr)
        var len = socklen_t(MemoryLayout<sockaddr_in>.size)
        let bound = withUnsafeMutablePointer(to: &addr) { a in
            a.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(fd, $0, len) == 0 && listen(fd, 4) == 0 && getsockname(fd, $0, &len) == 0 }
        }
        if !bound { throw NSError(domain: "ExactTouches", code: Int(errno), userInfo: [NSLocalizedDescriptionKey: "listen on loopback failed"]) }
        port = UInt16(bigEndian: addr.sin_port)
    }

    private init(tunnel: String, port: UInt16) throws {
        var addr = sockaddr_in6()
        addr.sin6_family = sa_family_t(AF_INET6)
        addr.sin6_port = port.bigEndian
        guard inet_pton(AF_INET6, tunnel, &addr.sin6_addr) == 1 else { throw POSIXError(.EINVAL) }
        let fd = socket(AF_INET6, SOCK_STREAM, 0)
        let bound = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in6>.size)) }
        }
        guard bound == 0, listen(fd, 1) == 0 else {
            let failure = POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO)
            Darwin.close(fd)
            throw failure
        }
        self.fd = fd
        self.port = port
    }

    deinit { Darwin.close(fd) }

    static func phoneDriver(_ env: [String: String]) throws -> Link {
        guard let host = env["EXACT_TOUCH_HOST"], let port = env["EXACT_TOUCH_PORT"].flatMap(UInt16.init), port > 0,
              let driver = env["EXACT_TOUCH_DRIVER"], driver.utf8.count == 64 else { throw POSIXError(.EINVAL) }
        let listener = try Listener(tunnel: host, port: port)
        guard let link = listener.accept(idle: 30) else { throw POSIXError(.ETIMEDOUT) }
        // Read only the driver's fixed-length greeting before revealing the runner token or accepting commands.
        let expected = Array((driver + "\n").utf8)
        var received = [UInt8](repeating: 0, count: expected.count)
        func timeout(_ seconds: Int) -> Bool {
            var interval = timeval(tv_sec: seconds, tv_usec: 0)
            return setsockopt(link.fd, SOL_SOCKET, SO_RCVTIMEO, &interval, socklen_t(MemoryLayout<timeval>.size)) == 0
        }
        guard timeout(5), recv(link.fd, &received, expected.count, MSG_WAITALL) == expected.count,
              received == expected, timeout(0) else {
            link.close()
            throw POSIXError(.EACCES)
        }
        return link
    }

    /// The next connection, or nil after `idle` seconds without one.
    func accept(idle: Int32) -> Link? {
        var p = pollfd(fd: fd, events: Int16(POLLIN), revents: 0)
        guard poll(&p, 1, idle * 1000) > 0 else { return nil }
        let c = Darwin.accept(fd, nil, nil)
        return c >= 0 ? Link(fd: c) : nil
    }
}

/// One TCP connection, JSON lines both ways, blocking: the test's thread is
/// the main thread and does nothing else.
final class Link {
    let fd: Int32
    var buffer = Data()
    init(fd: Int32) { self.fd = fd }
    init(host: String, port: UInt16) throws {
        fd = socket(AF_INET, SOCK_STREAM, 0)
        var addr = sockaddr_in()
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = port.bigEndian
        inet_pton(AF_INET, host, &addr.sin_addr)
        let ok = withUnsafePointer(to: &addr) { $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { connect(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) } }
        if ok != 0 { throw NSError(domain: "ExactTouches", code: Int(errno), userInfo: [NSLocalizedDescriptionKey: "connect \(host):\(port) failed"]) }
    }
    func send(_ object: [String: Any]) {
        guard var data = try? JSONSerialization.data(withJSONObject: object) else { return }
        data.append(0x0a)
        data.withUnsafeBytes { _ = write(fd, $0.baseAddress, data.count) }
    }
    func close() { Darwin.close(fd) }
    /// The next line, or nil when the driver hung up.
    func next() -> String? {
        while true {
            if let i = buffer.firstIndex(of: 0x0a) {
                let line = String(decoding: buffer[buffer.startIndex..<i], as: UTF8.self)
                buffer.removeSubrange(buffer.startIndex...i)
                return line
            }
            var chunk = [UInt8](repeating: 0, count: 4096)
            let n = read(fd, &chunk, chunk.count)
            if n <= 0 { return nil }
            buffer.append(contentsOf: chunk[0..<n])
        }
    }
}

/// The display a tap goes to on a device with more than one (the iPhone
/// Duo's inner and outer displays): XCTest presses its main display unless
/// an event names another, and the Duo's main display is the outer one.
/// `display` in a tap is the size of the screen the app's window is on, as
/// the host reports it with its aim (not its scene's, which Split View or a
/// smaller window makes smaller); each display's size is read once, from a
/// screenshot (XCUIScreen has no public bounds), and matched to it either
/// way round.
enum Displays {
    private static let screens = XCUIScreen.screens
    private static let displays: [(id: Int, sides: (CGFloat, CGFloat))] = {
        screens.compactMap { screen in
            guard (screen as NSObject).responds(to: NSSelectorFromString("displayID")) else { return nil }
            return ((screen as NSObject).value(forKey: "displayID") as? Int).map { ($0, sides(screen.screenshot().image.size)) }
        }
    }()

    static func showing(_ screen: CGSize) -> Int? {
        let want = sides(screen)
        let matches = displays.filter { abs($0.sides.0 - want.0) < 1 && abs($0.sides.1 - want.1) < 1 }
        return matches.count == 1 ? matches[0].id : nil
    }

    static func target(_ request: [String: Any]) throws -> (point: CGPoint, id: Int)? {
        guard let found = try fingers(request) else { return nil }
        guard found.points.count == 1 else { throw NSError(domain: "ExactTouches", code: 1, userInfo: [NSLocalizedDescriptionKey: "This gesture takes one finger's screen point. No touch was injected."]) }
        return (found.points[0], found.id)
    }

    /// The screen points of a gesture's fingers, one or two to five, and its display.
    static func fingers(_ request: [String: Any]) throws -> (points: [CGPoint], id: Int)? {
        guard screens.count > 1 || ["screen", "display", "screenTo", "path"].contains(where: { request[$0] != nil }) else { return nil }
        guard let points = points(request["screen"]),
              let dimensions = request["display"] as? [Double], dimensions.count == 2,
              dimensions.allSatisfy({ $0.isFinite && $0 > 0 }),
              let id = showing(CGSize(width: dimensions[0], height: dimensions[1])) else {
            throw NSError(domain: "ExactTouches", code: 1, userInfo: [NSLocalizedDescriptionKey:
                "The gesture's display does not match exactly one XCTest display; supply finite screen points (one, or two to five fingers) and its display size. No touch was injected."])
        }
        return (points, id)
    }

    /// `[x, y]`, one finger, or `[[x, y], …]`, two to five, all finite.
    static func points(_ value: Any?) -> [CGPoint]? {
        let pairs: [[Double]]
        if let one = value as? [Double] { pairs = [one] }
        else if let many = value as? [[Double]], (2...5).contains(many.count) { pairs = many }
        else { return nil }
        guard pairs.allSatisfy({ $0.count == 2 && $0.allSatisfy(\.isFinite) }) else { return nil }
        return pairs.map { CGPoint(x: $0[0], y: $0[1]) }
    }

    /// Each display's short and long sides in points, as `display` in a request names it.
    static var sizes: [[Double]] { displays.map { [Double($0.sides.0), Double($0.sides.1)] } }

    /// A size's short and long sides, the same whichever way the display is turned
    private static func sides(_ size: CGSize) -> (CGFloat, CGFloat) { (min(size.width, size.height), max(size.width, size.height)) }
}

/// The app's accessibility hierarchy for `tree`, flattened in document order
/// with each element's depth. An element with no area or wholly outside the
/// app's window is left out, but its children are still walked, at its depth.
enum Tree {
    // XCUIElement.ElementType by raw value (XCUIElementTypes.h); Swift cannot name an imported enum's case.
    static let types = ["Any", "Other", "Application", "Group", "Window", "Sheet", "Drawer", "Alert", "Dialog", "Button", "RadioButton",
        "RadioGroup", "CheckBox", "DisclosureTriangle", "PopUpButton", "ComboBox", "MenuButton", "ToolbarButton", "Popover", "Keyboard", "Key",
        "NavigationBar", "TabBar", "TabGroup", "Toolbar", "StatusBar", "Table", "TableRow", "TableColumn", "Outline", "OutlineRow", "Browser",
        "CollectionView", "Slider", "PageIndicator", "ProgressIndicator", "ActivityIndicator", "SegmentedControl", "Picker", "PickerWheel",
        "Switch", "Toggle", "Link", "Image", "Icon", "SearchField", "ScrollView", "ScrollBar", "StaticText", "TextField", "SecureTextField",
        "DatePicker", "TextView", "Menu", "MenuItem", "MenuBar", "MenuBarItem", "Map", "WebView", "IncrementArrow", "DecrementArrow",
        "Timeline", "RatingIndicator", "ValueIndicator", "SplitGroup", "Splitter", "RelevanceIndicator", "ColorWell", "HelpTag", "Matte",
        "DockItem", "Ruler", "RulerMarker", "Grid", "LevelIndicator", "Cell", "LayoutArea", "LayoutItem", "Handle", "Stepper", "Tab",
        "TouchBar", "StatusItem"]

    static func rect(_ r: CGRect) -> [Double] { [r.minX, r.minY, r.width, r.height].map { (Double($0) * 10).rounded() / 10 } }

    /// A string attribute, cut to 300 characters (a text view's value can be a whole document).
    private static func text(_ s: String?) -> String? {
        guard let s, !s.isEmpty else { return nil }
        return s.count > 300 ? String(s.prefix(300)) + "…" : s
    }

    /// The application's frame in the space its elements' frames are in. XCTest can report it in the screen's fixed
    /// space instead: an open iPhone Duo held upright reports 669×951 around a window of 951×669 (iOS 27.1), which
    /// leaves UIKit's Back button in the side strip, past 669 across, outside it. So where a window of the app has
    /// the application's frame turned on its side, that is the frame.
    static func window(of app: any XCUIElementSnapshot) -> CGRect {
        let frame = app.frame, turned = CGRect(x: frame.minX, y: frame.minY, width: frame.height, height: frame.width)
        let near = { (a: CGRect, b: CGRect) in [a.minX - b.minX, a.minY - b.minY, a.width - b.width, a.height - b.height].allSatisfy { abs($0) < 0.5 } }
        return !near(frame, turned) && app.children.contains { $0.elementType == .window && near($0.frame, turned) } ? turned : frame
    }

    static func walk(_ node: any XCUIElementSnapshot, depth: Int, window: CGRect, cap: Int, into out: inout [[String: Any]]) {
        guard out.count < cap else { return }
        let frame = node.frame
        let visible = frame.width > 0 && frame.height > 0 && frame.intersects(window)
        if visible {
            let raw = Int(node.elementType.rawValue)
            var e: [String: Any] = ["depth": depth, "type": raw < types.count ? types[raw] : "Type\(raw)", "frame": rect(frame),
                                    "enabled": node.isEnabled, "selected": node.isSelected, "hasFocus": node.hasFocus]
            if let v = text(node.identifier) { e["identifier"] = v }
            if let v = text(node.label) { e["label"] = v }
            if let v = text(node.title) { e["title"] = v }
            if let v = text(node.placeholderValue) { e["placeholder"] = v }
            if let v = node.value.flatMap({ text("\($0)") }) { e["value"] = v }
            out.append(e)
        }
        for child in node.children { walk(child, depth: visible ? depth + 1 : depth, window: window, cap: cap, into: &out) }
    }
}
