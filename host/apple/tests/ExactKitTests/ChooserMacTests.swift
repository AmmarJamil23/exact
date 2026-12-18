#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

/// LLP 1021 "The chooser" on AppKit: an alertdialog popover is an NSMenu
/// against its invoker, an item per action, and a chosen item presses its
/// own row once, on the next turn, only while the menu still shows what is there.
final class ChooserMacTests: XCTestCase {
    private var windows: [NSWindow] = []
    override func tearDown() { windows.forEach { $0.close() }; windows.removeAll() }

    private func attachWindow(to presenter: Presenter) {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 500, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = presenter.viewport
        windows.append(window)
    }

    private static let providers = ["Apple Maps", "Google Maps", "Waze"]
    private func text(_ id: Int, _ value: String) -> [[String: Any]] {
        [["op": "create", "id": id, "kind": "text", "props": ["text": value]],
         ["op": "frame", "id": id, "x": 0, "y": 0, "w": 180, "h": 20]]
    }
    private func row(_ id: Int, _ label: Int, press: Bool, props: [String: String] = [:]) -> [[String: Any]] {
        [["op": "create", "id": id, "kind": "button", "handlers": press ? ["press"] : [],
          "props": ["popovertarget": "c", "popovertargetaction": "hide"].merging(props) { $1 }],
         ["op": "frame", "id": id, "x": 0, "y": 0, "w": 200, "h": 40],
         ["op": "children", "id": id, "ids": [label]]]
    }
    /// An invoker (1) and its popover (2): three providers (3–5, labels
    /// 13–15) and a cancel (6, label 16), plus `message` text rows from 20.
    private func chooser(_ names: [String] = providers, label: String = "Open location in", message: [String] = [],
                         props: [Int: [String: String]] = [:], cancels: Int = 1) -> Presenter {
        _ = NSApplication.shared
        let p = Presenter()
        attachWindow(to: p)
        var ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "button", "props": ["popovertarget": "c"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["popover": "auto", "id": "c", "accessibilityRole": "alertdialog", "accessibilityLabel": label]],
            ["op": "create", "id": 9, "kind": "view"],
        ]
        var rows: [Int] = []
        for (i, line) in message.enumerated() { ops += text(20 + i, line); rows.append(20 + i) }
        for (i, name) in names.enumerated() {
            ops += text(13 + i, name) + row(3 + i, 13 + i, press: true, props: props[3 + i] ?? [:])
            rows.append(3 + i)
        }
        for c in 0..<cancels { ops += text(16 + c * 10, "Cancel") + row(6 + c * 10, 16 + c * 10, press: false); rows.append(6 + c * 10) }
        ops += [["op": "children", "id": 2, "ids": rows], ["op": "children", "id": 9, "ids": [1, 2]], ["op": "roots", "ids": [9]],
                ["op": "frame", "id": 9, "x": 0, "y": 0, "w": 500, "h": 400],
                ["op": "frame", "id": 1, "x": 20, "y": 20, "w": 120, "h": 30],
                ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 220, "h": 200]]
        p.apply(wireBatch(ops))
        return p
    }
    private func owner(_ p: Presenter) throws -> (MenuHost.Confirmation, NSMenu) {
        let owner = try XCTUnwrap(p.menus.confirmation(of: try XCTUnwrap(p.views[2]), from: try XCTUnwrap(p.views[1])))
        return (owner, p.menus.menu(of: owner))
    }
    private func send(_ item: NSMenuItem) throws {
        NSApp.sendAction(try XCTUnwrap(item.action), to: item.target, from: item)
    }
    /// A chosen item presses on the next main-queue turn: let every turn
    /// queued so far run (the main queue is FIFO).
    private func turn() {
        let turned = expectation(description: "the next turn")
        DispatchQueue.main.async { turned.fulfill() }
        wait(for: [turned], timeout: 5)
    }

    func testAnOpenChooserRejectsNewActivePropertiesWithoutReplacingItsMenu() throws {
        let p = chooser(["One", "Two"], cancels: 0)
        defer { p.menus.reset() }
        p.press(1)
        let entry = try XCTUnwrap(p.menus.entries.last)
        let menu = try XCTUnwrap(entry.menu), item = menu.items[1]
        let row = try XCTUnwrap(p.views[3])
        XCTAssertNil(row.nativeActiveRefusals["NSMenuItem"])
        p.apply(wireBatch([["op": "style", "id": 3, "style": ["press_opacity_to": 0.4]]]))
        XCTAssertTrue(p.menus.entries.last === entry)
        XCTAssertTrue(entry.menu === menu)
        XCTAssertTrue(menu.items[1] === item)
        XCTAssertTrue(row.nativeActiveRefusals["NSMenuItem"]?.contains("opacity") == true)
    }

    func testExplicitSourceWithoutInvokerTargetKeepsTheChooserValid() throws {
        let p = chooser(["One", "Two"], cancels: 0)
        defer { p.menus.reset() }
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["id": "trigger"], "clear": ["popovertarget"]]]))
        p.menus.action("showPopover", ["c", "trigger"])
        let owner = try XCTUnwrap(p.menus.presentedConfirmation)
        XCTAssertTrue(p.menus.valid(owner), "an explicit source need not name the popover")
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        let menu = p.menus.menu(of: owner)
        try send(menu.items[2])
        p.menus.close(try XCTUnwrap(p.views[2]), cancelling: false)
        turn()
        XCTAssertEqual(pressed, [4])
    }

    func testAChooserIsAMenuWithAnItemPerChoice() throws {
        let p = chooser(props: [4: ["accessibilityChecked": "true"], 5: ["disabled": "true"], 3: ["destructive": "true"]])
        defer { p.menus.reset() }
        let (_, menu) = try owner(p)
        XCTAssertTrue(menu.items[0].isSectionHeader, "its aria-label heads a chooser")
        XCTAssertEqual(menu.items.map(\.title), ["Open location in"] + Self.providers, "no Cancel item: Escape is the cancel")
        XCTAssertEqual(menu.items.dropFirst().map(\.state), [.off, .on, .off], "aria-checked")
        XCTAssertEqual(menu.items.dropFirst().map(\.isEnabled), [true, true, false], "Waze authored disabled")
        XCTAssertEqual(menu.items[1].attributedTitle?.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? NSColor, .systemRed)
        p.press(1)
        let pop = try XCTUnwrap(p.views[2])
        XCTAssertTrue(p.menus.isOpen(pop))
        if !ExactEnv.agentMode {
            XCTAssertFalse(p.menus.owns(pop), "presented as a menu, not painted")
            XCTAssertEqual(p.menus.observation?["kind"] as? String, "confirmation")
            XCTAssertEqual(p.menus.observation?["actions"] as? Int, 3)
        }
    }

    func testARIAUnavailableChoiceIsAXDisabledButStillChosen() throws {
        let p = chooser(props: [3: ["accessibilityDisabled": "true"]])
        defer { p.menus.reset() }
        let (_, menu) = try owner(p)
        let item = menu.items[1]
        XCTAssertTrue(item.isEnabled)
        XCTAssertEqual(item.accessibilityAttributeValue(.enabled) as? Bool, false)
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        try send(item)
        turn()
        XCTAssertEqual(pressed, [3])
    }

    func testEachItemPressesItsOwnRowOnce() throws {
        for (index, expected) in [(1, [UInt32(3)]), (2, [4]), (3, [])] {
            let p = chooser(props: [5: ["disabled": "true"]])
            var pressed: [UInt32] = []
            p.onPress = { pressed.append($0) }
            let (_, menu) = try owner(p)
            try send(menu.items[index])
            try send(menu.items[index])
            XCTAssertEqual(pressed, [], "not inside the menu's action")
            turn()
            XCTAssertEqual(pressed, expected, "item \(index), once; a disabled one never")
        }
    }

    func testARowThatChangesItsTitleIsNeverChosenUnderTheOldOne() throws {
        let p = chooser()
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        let (owner, menu) = try owner(p)
        XCTAssertTrue(p.menus.valid(owner))
        p.apply(wireBatch([["op": "props", "id": 14, "set": ["text": "Citymapper"]]]))
        XCTAssertFalse(p.menus.valid(owner), "a row now says something else")
        try send(menu.items[2])
        turn()
        XCTAssertEqual(pressed, [])
    }

    func testAnOpenMenuWhoseRowChangesItsTitleEnds() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent keeps every popover painted (LLP 1021 D4)")
        let q = chooser()
        q.press(1)
        XCTAssertTrue(q.menus.isOpen(try XCTUnwrap(q.views[2])))
        q.apply(wireBatch([["op": "props", "id": 13, "set": ["text": "Citymapper"]]]))
        XCTAssertFalse(q.menus.isOpen(try XCTUnwrap(q.views[2])), "a row now says something else")
    }

    /// A batch between the choice and its turn that hides the chosen row —
    /// its own `display: none`, inert, or a hidden ancestor of the popover —
    /// leaves nothing to press. The popover itself is hidden in place while
    /// its menu presents it, which does not count.
    func testAChoiceHiddenBeforeItsTurnIsNeverPressed() throws {
        let hides: [[[String: Any]]] = [
            [["op": "style", "id": 4, "style": ["display": "none"]]],
            [["op": "props", "id": 4, "set": ["inert": "true"]]],
            [["op": "style", "id": 10, "style": ["display": "none"]]],
        ]
        for hide in hides {
            let p = chooser()
            // The popover authored in its own wrapper (10), beside its invoker.
            p.apply(wireBatch([["op": "create", "id": 10, "kind": "view"], ["op": "children", "id": 10, "ids": [2]],
                               ["op": "frame", "id": 10, "x": 0, "y": 0, "w": 220, "h": 200],
                               ["op": "children", "id": 9, "ids": [1, 10]]]))
            var pressed: [UInt32] = []
            p.onPress = { pressed.append($0) }
            let (owner, menu) = try owner(p)
            XCTAssertTrue(p.menus.valid(owner), "a hidden popover's rows are choosable")
            XCTAssertTrue(menu.items[2].isEnabled)
            try send(menu.items[2])
            p.apply(wireBatch(hide))
            XCTAssertFalse(p.menus.valid(owner), "\(hide)")
            turn()
            XCTAssertEqual(pressed, [], "\(hide)")
        }
    }

    /// A choice awaiting its turn stays under each batch's checks after its
    /// menu has ended: a batch that hides or disables the invoker cancels
    /// it, a retitle undone by the next batch still cancels it for good, and
    /// presenting the popover again leaves the old choice nothing to press
    /// (its hide command would close the new presentation).
    func testAPendingChoiceIsCancelledByAnyBatchThatInvalidatesIt() throws {
        let changes: [(String, (Presenter) -> Void)] = [
            ("untouched", { _ in }),
            ("invoker hidden", { p in p.apply(wireBatch([["op": "style", "id": 1, "style": ["display": "none"]]])) }),
            ("invoker inert", { p in p.apply(wireBatch([["op": "props", "id": 1, "set": ["inert": "true"]]])) }),
            ("retitled, then restored", { p in
                p.apply(wireBatch([["op": "props", "id": 14, "set": ["text": "Citymapper"]]]))
                p.apply(wireBatch([["op": "props", "id": 14, "set": ["text": "Google Maps"]]])) }),
            ("presented again", { p in p.menus.show(p.views[2]!, from: p.views[1]!); p.menus.close(p.views[2]!) }),
        ]
        for (name, change) in changes {
            let p = chooser()
            var pressed: [UInt32] = []
            p.onPress = { pressed.append($0) }
            let (owner, menu) = try owner(p)
            try send(menu.items[2])
            change(p)
            XCTAssertEqual(owner.chosen != nil, name == "untouched", "cancelled as the batch landed: \(name)")
            turn()
            XCTAssertEqual(pressed, name == "untouched" ? [4] : [], name)
            p.menus.reset()
        }
    }

    func testResetEndsTheMenuAndNothingDispatches() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent keeps every popover painted (LLP 1021 D4)")
        let p = chooser()
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        p.press(1)
        let owner = try XCTUnwrap(p.menus.presentedConfirmation)
        let menu = p.menus.menu(of: owner)
        p.menus.reset()
        XCTAssertNil(p.menus.presentedConfirmation)
        try send(menu.items[1])
        turn()
        XCTAssertEqual(pressed, [])
        // Chosen, then reset before its turn: nothing either.
        let q = chooser()
        q.onPress = { pressed.append($0) }
        let (_, chosen) = try self.owner(q)
        try send(chosen.items[1])
        q.menus.reset()
        turn()
        XCTAssertEqual(pressed, [])
    }

    /// Text with no cancel to keep is not the alert's shape (LLP 1115 D6):
    /// it stays the menu, its text the menu's only heading.
    func testTextWithNoCancelStaysAMenuThatShowsItsTextAndNoTitle() throws {
        let p = chooser(["Block"], label: "Block Contact", message: ["Blocked people can't call you."], cancels: 0)
        defer { p.menus.reset() }
        XCTAssertNil(p.alerts.plan(of: try XCTUnwrap(p.views[2]), popover: true))
        let (owner, menu) = try owner(p)
        XCTAssertNil(owner.heading, "a confirmation keeps its text as its only heading")
        XCTAssertEqual(menu.items.map(\.title), ["Blocked people can't call you.", "", "Block"])
        XCTAssertFalse(menu.items[0].isEnabled)
        XCTAssertNotNil(menu.items[0].view, "wrapped to a menu's width")
        XCTAssertTrue(menu.items[1].isSeparatorItem)
    }

    /// The same confirmation with its cancel is the alert's shape, and no
    /// longer a menu: `NSAlert`, a sheet on the window (LLP 1115.000 D7.6;
    /// AlertMacTests holds the alert).
    func testAConfirmationWithACancelIsTheAlertNotAMenu() throws {
        let p = chooser(["Block"], label: "Block Contact", message: ["Blocked people can't call you."])
        defer { p.alerts.reset() }
        p.press(1)
        let pop = try XCTUnwrap(p.views[2])
        XCTAssertFalse(p.menus.isOpen(pop), "no menu, and nothing painted")
        let alert = try XCTUnwrap(p.alerts.presented).alert
        XCTAssertTrue(windows.last?.attachedSheet === alert.window)
        XCTAssertEqual(alert.messageText, "Block Contact")
        XCTAssertEqual(alert.informativeText, "Blocked people can't call you.")
        XCTAssertEqual(alert.buttons.map(\.title), ["Block", "Cancel"])
    }

    func testAShapeTheMenuCannotPresentIsRefusedAndStaysPainted() throws {
        let p = chooser(cancels: 2)
        defer { p.menus.reset() }
        XCTAssertNil(p.menus.confirmation(of: try XCTUnwrap(p.views[2]), from: try XCTUnwrap(p.views[1])))
        p.press(1)
        XCTAssertTrue(p.menus.owns(try XCTUnwrap(p.views[2])), "the painted top layer, as before")
        let none = chooser(props: [3: ["disabled": "true"], 4: ["disabled": "true"], 5: ["disabled": "true"]])
        XCTAssertNil(none.menus.confirmation(of: try XCTUnwrap(none.views[2]), from: try XCTUnwrap(none.views[1])), "every action disabled")
    }

    /// The real popUp: AppKit's own tracking of the menu in its invoker, an
    /// item chosen inside it (`performActionForItem`, AppKit's own send of
    /// the item's action; synthesized clicks need accessibility trust), and
    /// the press doing what Messages' Discard Changes does: its batch
    /// unmounts the invoker the menu was popped up in. The press lands once,
    /// after the tracking has ended, and nothing touches the dead invoker.
    func testAChoiceThatUnmountsTheInvokerPressesOnceAfterTheMenuEnds() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent keeps every popover painted (LLP 1021 D4)")
        let p = chooser()
        let window = try XCTUnwrap(windows.last)
        window.orderFrontRegardless()
        var pressed: [UInt32] = []
        var tracking = false, trackingAtPress: Bool?
        weak var invoker = p.views[1]
        p.onPress = { id in
            pressed.append(id)
            trackingAtPress = tracking
            // The session's apply of the app's batch: navigate back, the
            // whole screen — invoker, popover, rows — gone.
            p.apply(wireBatch([["op": "children", "id": 9, "ids": []]]
                              + [1, 2, 3, 4, 5, 6, 13, 14, 15, 16].map { ["op": "destroy", "id": $0] }))
        }
        var seen: NSMenu?
        let center = NotificationCenter.default
        let begin = center.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { note in
            guard let menu = note.object as? NSMenu, menu.items.contains(where: { $0.title == "Waze" }) else { return }
            seen = menu
            tracking = true
            // Choose Google Maps from inside AppKit's tracking loop.
            RunLoop.current.perform(inModes: [.eventTracking, .default]) {
                menu.performActionForItem(at: 2)
                XCTAssertEqual(pressed, [], "nothing presses inside the tracking")
                menu.cancelTracking()
            }
        }
        let end = center.addObserver(forName: NSMenu.didEndTrackingNotification, object: nil, queue: nil) { note in
            if note.object as? NSMenu === seen { tracking = false }
        }
        defer { center.removeObserver(begin); center.removeObserver(end) }
        p.press(1)
        let done = Date(timeIntervalSinceNow: 5)
        while pressed.isEmpty && Date() < done { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.02)) }
        turn()
        XCTAssertNotNil(seen, "the menu tracked")
        XCTAssertEqual(seen?.items.first?.title, "Open location in")
        XCTAssertEqual(pressed, [4], "Google Maps, once")
        XCTAssertEqual(trackingAtPress, false, "pressed after the menu's tracking ended")
        XCTAssertNil(p.views[1], "the invoker is unmounted")
        XCTAssertNil(invoker?.superview)
        XCTAssertNil(p.menus.presentedConfirmation)
    }

    /// A batch during the tracking that hides the row the user then picks
    /// (`display: none`, its title and handler unchanged) ends the menu, and
    /// the pick presses nothing.
    func testARowHiddenDuringTheTrackingIsNeverPressed() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent keeps every popover painted (LLP 1021 D4)")
        let p = chooser()
        try XCTUnwrap(windows.last).orderFrontRegardless()
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        var seen: NSMenu?, ended = false
        let center = NotificationCenter.default
        let begin = center.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { note in
            guard let menu = note.object as? NSMenu, menu.items.contains(where: { $0.title == "Waze" }) else { return }
            seen = menu
            RunLoop.current.perform(inModes: [.eventTracking, .default]) {
                p.apply(wireBatch([["op": "style", "id": 4, "style": ["display": "none"]]]))
                menu.performActionForItem(at: 2)
                menu.cancelTracking()
            }
        }
        let end = center.addObserver(forName: NSMenu.didEndTrackingNotification, object: nil, queue: nil) { note in
            if note.object as? NSMenu === seen { ended = true }
        }
        defer { center.removeObserver(begin); center.removeObserver(end) }
        p.press(1)
        let done = Date(timeIntervalSinceNow: 5)
        while !ended && Date() < done { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.02)) }
        turn()
        XCTAssertNotNil(seen, "the menu tracked")
        XCTAssertEqual(pressed, [], "a hidden row is not chosen")
        XCTAssertFalse(p.menus.isOpen(try XCTUnwrap(p.views[2])))
    }

    /// The menu pops up where the popover's box would sit (§5): its
    /// `position-area` against the invoker, its margins around the menu.
    func testTheMenuPopsUpByItsPositionArea() throws {
        let p = chooser()
        // Mid-window, so no side clamps a menu of a few rows.
        p.apply(wireBatch([["op": "frame", "id": 1, "x": 20, "y": 200, "w": 120, "h": 30]]))
        let (pop, source) = (try XCTUnwrap(p.views[2]), try XCTUnwrap(p.views[1]))
        let (_, menu) = try owner(p)
        let size = menu.size
        XCTAssertGreaterThan(size.height, 0)
        XCTAssertEqual(p.menus.popUpPoint(menu, pop, in: source), NSPoint(x: 0, y: 30), "none: below, at its left edge")
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["position_area": "top", "margin_bottom": 12.0]]]))
        let top = p.menus.popUpPoint(menu, pop, in: source)
        XCTAssertEqual(top.y, -size.height - 12, "above, a 12-point gap")
        XCTAssertEqual(top.x, max(-20, 60 - size.width / 2), "centred on the invoker, clamped to the viewport")
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["position_area": "center", "margin_bottom": 0.0]]]))
        XCTAssertEqual(p.menus.popUpPoint(menu, pop, in: source).y, 15 - size.height / 2, "centred over it")
    }

    /// The real popUp at a `top` area: the menu's window sits above the
    /// invoker rather than below it.
    func testATopAreaMenuOpensAboveItsInvoker() throws {
        try XCTSkipIf(ExactEnv.agentMode, "the agent keeps every popover painted (LLP 1021 D4)")
        let p = chooser()
        let window = try XCTUnwrap(windows.last)
        window.orderFrontRegardless()
        p.apply(wireBatch([["op": "frame", "id": 1, "x": 20, "y": 340, "w": 120, "h": 30],
                           ["op": "style", "id": 2, "style": ["position_area": "top"]]]))
        let source = try XCTUnwrap(p.views[1])
        let invoker = window.convertToScreen(source.convert(source.bounds, to: nil))
        var frame: NSRect?, seen = false
        let token = NotificationCenter.default.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { note in
            guard let menu = note.object as? NSMenu, menu.items.contains(where: { $0.title == "Waze" }) else { return }
            seen = true
            RunLoop.current.perform(inModes: [.eventTracking, .default]) {
                frame = ContextMenuMacTests.shownMenuFrame()
                menu.cancelTracking()
            }
        }
        defer { NotificationCenter.default.removeObserver(token) }
        waitFor("an earlier test's menu leaves the screen") { ContextMenuMacTests.shownMenuFrame() == nil }
        p.press(1)
        let done = Date(timeIntervalSinceNow: 5)
        while (!seen || p.menus.isOpen(p.views[2]!)) && Date() < done { RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.02)) }
        let menu = try XCTUnwrap(frame, "the menu's window")
        XCTAssertGreaterThanOrEqual(menu.minY, invoker.maxY - 8, "above the invoker (screen y grows up): \(menu) vs \(invoker)")
        XCTAssertEqual(menu.midX, invoker.midX, accuracy: 12, "centred on it")
    }

    func testAMenuRetainsARowWhosePressIsDelegatedToAnAncestor() throws {
        let p = chooser(cancels: 0)
        defer { p.menus.reset() }
        let pop = try XCTUnwrap(p.views[2])
        pop.props["accessibilityRole"] = "menu"
        pop.handlers.insert("press")
        try XCTUnwrap(p.views[3]).handlers.remove("press")
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        let menu = p.menus.menu(of: pop)
        let item = try XCTUnwrap(menu.items.first { $0.title == "Apple Maps" })
        try send(item)
        turn()
        XCTAssertEqual(pressed, [2], "the native row dispatches the same ancestor as a button press")
    }

    func testAMenuIsTitledByItsLabelAndFitsARowsBitmap() throws {
        _ = NSApplication.shared
        let p = Presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "button", "props": ["popovertarget": "m"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["popover": "auto", "id": "m", "accessibilityRole": "menu", "accessibilityLabel": "Open location in"]],
            ["op": "create", "id": 3, "kind": "button", "handlers": ["press"], "props": ["popovertarget": "m", "popovertargetaction": "hide"]],
            ["op": "create", "id": 4, "kind": "image"],
            ["op": "create", "id": 5, "kind": "text", "props": ["text": "Waze"]],
            ["op": "create", "id": 6, "kind": "button", "props": ["popovertarget": "m", "popovertargetaction": "hide"]],
            ["op": "create", "id": 7, "kind": "text", "props": ["text": "Cancel"]],
            ["op": "children", "id": 3, "ids": [4, 5]], ["op": "children", "id": 6, "ids": [7]],
            ["op": "children", "id": 2, "ids": [3, 6]], ["op": "roots", "ids": [1, 2]],
        ]))
        let pop = try XCTUnwrap(p.views[2])
        XCTAssertTrue(p.menus.isMenuShaped(pop), "a row of an img and text is a menu row")
        let menu = p.menus.menu(of: pop)
        XCTAssertTrue(menu.items[0].isSectionHeader)
        XCTAssertEqual(menu.items.map(\.title), ["Open location in", "Waze"], "Escape cancels a native menu")
        try XCTUnwrap(p.views[6]).handlers.insert("press")
        XCTAssertEqual(p.menus.menu(of: pop).items.map(\.title), ["Open location in", "Waze", "Cancel"],
                       "a Cancel action with a handler remains an item")
        let ctx = try XCTUnwrap(CGContext(data: nil, width: 64, height: 32, bitsPerComponent: 8, bytesPerRow: 0,
                                          space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        let image = MenuHost.rowImage(try XCTUnwrap(ctx.makeImage()), template: false)
        XCTAssertEqual(image.size, NSSize(width: 16, height: 8), "fitted to a menu image, its ratio kept")
    }

    private func raster() throws -> any ImageLease {
        final class StubBitmap: ImageBitmap {
            let image: CGImage
            let naturalSize: CGSize
            let headroom: Float = 0
            let isHDR = false
            init(_ image: CGImage) {
                self.image = image
                self.naturalSize = CGSize(width: image.width, height: image.height)
            }
        }
        final class StubLease: ImageLease {
            let id: UInt64 = 1
            let image: any ImageBitmap
            init(_ bitmap: StubBitmap) { image = bitmap }
        }
        let ctx = try XCTUnwrap(CGContext(data: nil, width: 72, height: 72, bitsPerComponent: 8, bytesPerRow: 0,
                                          space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        return StubLease(StubBitmap(try XCTUnwrap(ctx.makeImage())))
    }

    func testAStatusItemTakesALateImageAndKeepsTheAuthoredSize() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "main")
        defer { session.destroy() }
        let p = session.presenter
        attachWindow(to: p)
        var face = ButtonFace()
        face.label = "Recorder"
        p.buttonFace = { _ in face }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "button", "props": ["menuPlacement": "status"]],
            ["op": "create", "id": 2, "kind": "image", "props": ["imageSource": "mic.svg"]],
            ["op": "style", "id": 2, "style": ["width": 18, "height": 18]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
        ]))
        let button = try XCTUnwrap(p.statusItems.items[1]?.button)
        let image = try XCTUnwrap(p.views[2])
        XCTAssertEqual(button.title, "Recorder")
        _ = image.acceptRaster(try raster(), generation: image.loadGeneration)
        XCTAssertEqual(button.title, "")
        XCTAssertEqual(button.image?.size.height, 18)
        XCTAssertEqual(button.image?.isTemplate, true)
        XCTAssertEqual(p.menus.image(of: try XCTUnwrap(p.views[1]))?.size.height, 16)
        image.withdrawRaster()
        XCTAssertNil(button.image)
        XCTAssertEqual(button.title, "Recorder")

        let path = "M 9 0 L 18 9 L 9 18 L 0 9 Z"
        face.symbol = FaceSymbol.token(path: path, viewBox: "0 0 18 18")
        p.apply(wireBatch([["op": "props", "id": 2, "set": [
            "imageSource": "symbol:icon||0 0 18 18|\(path)|rec.svg",
            "symbolName": "", "symbolPath": path, "symbolViewBox": "0 0 18 18",
        ], "clear": []]]))
        for size in [12, 18, 24] {
            p.apply(wireBatch([["op": "style", "id": 2, "style": ["font_size": size]]]))
            XCTAssertEqual(button.image?.size.height, CGFloat(min(size, 18)))
            XCTAssertEqual(button.image?.isTemplate, true)
        }
    }

    func testATintedRasterMenuRowUsesTemplateImageAndUpdatesImageKey() throws {
        _ = NSApplication.shared
        let p = Presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "button", "props": ["popovertarget": "m"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["popover": "auto", "id": "m", "accessibilityRole": "menu"]],
            ["op": "create", "id": 3, "kind": "button", "handlers": ["press"], "props": ["popovertarget": "m", "popovertargetaction": "hide"]],
            ["op": "create", "id": 4, "kind": "image", "props": ["imageSource": "assets/icons/apple-app-store.png"]],
            ["op": "create", "id": 5, "kind": "text", "props": ["text": "View in App Store Connect"]],
            ["op": "children", "id": 3, "ids": [4, 5]],
            ["op": "children", "id": 2, "ids": [3]], ["op": "roots", "ids": [1, 2]],
        ]))
        let pop = try XCTUnwrap(p.views[2])
        let rowView = try XCTUnwrap(p.views[3])
        let img = try XCTUnwrap(p.views[4])
        img.raster = try raster()
        func itemImage() throws -> NSImage { try XCTUnwrap(p.menus.menu(of: pop).items.first?.image) }

        XCTAssertFalse(try itemImage().isTemplate, "untinted raster menu row stays original")
        let untintedKey = p.menus.imageKey(of: rowView)

        p.apply(wireBatch([["op": "style", "id": 4, "style": ["tint_color": [[28, 32, 36, 255], [237, 238, 240, 255]]]]]))
        XCTAssertTrue(try itemImage().isTemplate, "tinted raster menu row renders as template")
        let tintedKey = p.menus.imageKey(of: rowView)
        XCTAssertNotEqual(untintedKey, tintedKey, "imageKey changes when tint_color toggles template mode")

        p.apply(wireBatch([["op": "style", "id": 4, "style": ["tint_color": NSNull()]]]))
        XCTAssertFalse(try itemImage().isTemplate, "null tint_color is treated as untinted")
        XCTAssertEqual(p.menus.imageKey(of: rowView), untintedKey)

        p.apply(wireBatch([["op": "props", "id": 4, "set": ["imageSource": "symbol:sf/square.and.arrow.up", "symbolName": "square.and.arrow.up"], "clear": []]]))
        XCTAssertNotNil(p.menus.image(of: rowView), "symbol row resolves its SF Symbol")
        let symbolKeyUntinted = p.menus.imageKey(of: rowView)
        p.apply(wireBatch([["op": "style", "id": 4, "style": ["tint_color": [28, 32, 36, 255]]]]))
        XCTAssertEqual(p.menus.imageKey(of: rowView), symbolKeyUntinted, "symbol imageKey ignores raster tint_color")
    }
}
#endif
