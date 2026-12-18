#if os(iOS)
import UIKit
import XCTest
@testable import ExactDialogs
@testable import ExactKit
@testable import ExactNavigation

extension NavigationBarIOSTests {
    func testSegmentedTitleWithoutAHeadingUsesTheRouteName() throws {
        let session = try fixture("segmented-route-name", module: false)
        let p = session.presenter
        let route = try XCTUnwrap(p.navigationHost.primaryNavigation?.topViewController as? RouteController)
        let item = route.navigationItem
        let control = try XCTUnwrap(item.titleView as? UISegmentedControl)
        let header = try node(session, "header-home")
        let heading = try node(session, "title-home")
        let children = header.childNodes.map { Int($0.id) }
        func name(_ title: String) {
            p.apply(wireBatch([["op": "props", "id": route.node.id, "set": ["headTitle": title]]]))
        }
        name("Diary")
        XCTAssertEqual(item.title, "Fixture", "an authored heading still wins")
        p.apply(wireBatch([["op": "children", "id": header.id, "ids": children.filter { $0 != Int(heading.id) }]]))
        XCTAssertEqual(item.title, "Diary")
        XCTAssertEqual(item.backButtonTitle, "Diary")
        if let nav = p.navigationHost.primaryNavigation {
            p.navigationHost.reconcileBackHistory(in: nav)
            XCTAssertEqual(item.backButtonTitle, "Diary", "reconcileBackHistory keeps headTitle when there is no heading")
            XCTAssertEqual(item.backButtonDisplayMode, .generic)
        }
        name("Journal")
        XCTAssertEqual(item.title, "Journal", "a change to the head alone updates the item")
        XCTAssertTrue(item.titleView === control)
        XCTAssertEqual(control.numberOfSegments, 2)
        p.apply(wireBatch([["op": "props", "id": route.node.id, "clear": ["headTitle"]]]))
        XCTAssertEqual(item.title, "")
        XCTAssertNil(item.backButtonTitle)
    }
}

extension NavigationBasicsIOSTests {
    func setCoveredBackHistoryTitle(_ session: ExactSession, route: RouteController) throws {
        let photo = try node(session, "photo-back")
        let heading = try node(session, "title-chat")
        session.presenter.apply(wireBatch([
            ["op": "props", "id": photo.id, "clear": ["id"]],
            ["op": "props", "id": heading.id, "set": ["text": ""]],
            ["op": "props", "id": route.node.id, "set": ["headTitle": "Conversation"]]
        ]))
    }

    func testLocalizedBackHistorySurvivesPlanHandoffAndClears() throws {
        let session = try fixture("localized-back-history", plan: "EXACT_NAVIGATION_BARS_PLAN")
        let nav = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation)
        let start = try XCTUnwrap(nav.topViewController as? RouteController)
        let item = start.navigationItem
        func setLocale(_ locale: String) {
            session.launchPlace = LaunchPlace(environment: [
                "EXACT_AGENT": "1", "EXACT_AGENT_LOCALE": locale, "EXACT_AGENT_SEED": "7"
            ])
            session.tellTime()
        }
        setLocale("en-US")
        XCTAssertNil(item.backButtonTitle)
        setLocale("fr-FR")
        XCTAssertEqual(item.backButtonTitle, "Sections en français")
        XCTAssertEqual(item.backButtonDisplayMode, .generic)

        let plan = try fixturePlan("NAVIGATION_BARS")
        waitFor("navigation is available for plan replacement") { !Agent(session: session).nativeInFlight() }
        XCTAssertTrue(session.apply(plan))
        let kept = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation?.topViewController)
        XCTAssertEqual(kept.navigationItem.backButtonTitle, "Sections en français")
        setLocale("en-US")
        XCTAssertNil(kept.navigationItem.backButtonTitle)
        XCTAssertEqual(kept.navigationItem.backButtonDisplayMode, .default)
    }

    func testAnUndimmedDialogsHeadLeavesTheRouteLabelAlone() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "UIKit presents the standalone dialog in a window scene") }
        let session = try fixture("undimmed-back-history", plan: "EXACT_NAVIGATION_BARS_PLAN")
        let agent = Agent(session: session), p = session.presenter
        XCTAssertTrue(session.navigate("/detail"))
        XCTAssertEqual(agent.clock(["settle": true])["settled"] as? Bool, true)
        let route = try XCTUnwrap(p.navigationHost.primaryNavigation?.topViewController as? RouteController)
        let item = route.navigationItem
        let heading = try XCTUnwrap(HeaderShape.bar(of: route.node)?.heading)
        p.apply(wireBatch([
            ["op": "props", "id": heading.id, "set": ["text": ""]],
            ["op": "props", "id": route.node.id, "set": ["headTitle": "Details"]]
        ]))
        XCTAssertEqual(item.backButtonTitle, "Details")
        p.press(try node(session, "open-history-dialog").id)
        XCTAssertEqual(agent.clock(["settle": true])["settled"] as? Bool, true)
        let dialog = try XCTUnwrap(p.dialogHost.top as? DialogSheetController)
        let sheet = try XCTUnwrap((dialog.navigationController ?? dialog).sheetPresentationController)
        XCTAssertEqual(sheet.largestUndimmedDetentIdentifier, sheet.detents.last?.identifier)
        XCTAssertEqual(item.backButtonTitle, "Details")
        p.press(try node(session, "close-history-dialog").id)
        XCTAssertEqual(agent.clock(["settle": true])["settled"] as? Bool, true)
        XCTAssertEqual(item.backButtonTitle, "Details")
    }

    func testBackHistoryIsOnTheBlankLargeItemBeforePushAndUpdatesFieldByField() throws {
        let session = try fixture("blank-large-back-history")
        let p = session.presenter
        let nav = try XCTUnwrap(p.navigationHost.primaryNavigation)
        let home = try XCTUnwrap(nav.topViewController as? RouteController)
        let item = home.navigationItem
        let heading = try XCTUnwrap(HeaderShape.bar(of: home.node)?.heading)
        XCTAssertEqual(item.largeTitleDisplayMode, .always)
        p.apply(wireBatch([
            ["op": "props", "id": heading.id, "set": ["text": ""]],
            ["op": "props", "id": home.node.id, "set": ["headTitle": "Sections"]]
        ]))
        XCTAssertEqual(item.title, "")
        XCTAssertEqual(item.largeTitleDisplayMode, .always)
        XCTAssertEqual(item.backButtonTitle, "Sections")
        XCTAssertEqual(item.backButtonDisplayMode, .generic)
        var beforePush = false
        try withNavigationStackWrites(shouldRefuse: { navigation, target in
            if navigation === nav, target.count == 2 {
                beforePush = true
                XCTAssertTrue(target.first?.navigationItem === item)
                XCTAssertEqual(item.title, "")
                XCTAssertEqual(item.backButtonTitle, "Sections")
                XCTAssertEqual(item.backButtonDisplayMode, .minimal)
            }
            return false
        }) {
            p.press(try node(session, "detail").id)
            waitFor("the push settles") { nav.viewControllers.count == 2 && nav.transitionCoordinator == nil }
        }
        XCTAssertTrue(beforePush)

        item.backButtonDisplayMode = .default
        p.apply(wireBatch([["op": "props", "id": home.node.id, "set": ["headTitle": "Chapters"]]]))
        XCTAssertEqual(item.backButtonTitle, "Chapters")
        XCTAssertEqual(item.backButtonDisplayMode, .default, "a title-only write preserves the mode override")
        item.backButtonTitle = "Hook title"
        p.apply(wireBatch([["op": "props", "id": home.node.id, "set": ["headTitle": "Chapters", "testId": "changed-home"]]]))
        XCTAssertEqual(item.backButtonTitle, "Hook title")
        p.apply(wireBatch([["op": "props", "id": home.node.id, "clear": ["headTitle"]]]))
        XCTAssertNil(item.backButtonTitle)
        XCTAssertEqual(item.backButtonDisplayMode, .default)
    }
}

extension NavigationMoreIOSTests {
    func checkBackHistoryTransfer(_ session: ExactSession, tabs: UITabBarController, own: UINavigationController,
                                  more: UINavigationController, deeper: RouteController) throws {
        let root = try XCTUnwrap(more.viewControllers.dropLast().last as? RouteController)
        let moreList = try XCTUnwrap(more.viewControllers.first)
        let moreTitle = moreList.navigationItem.backButtonTitle
        XCTAssertTrue(more === tabs.moreNavigationController)
        XCTAssertTrue(more.topViewController === deeper)
        XCTAssertFalse(own.viewControllers.contains(root))
        XCTAssertTrue(more.navigationBar.backItem === root.navigationItem)
        XCTAssertEqual(root.navigationItem.backButtonTitle, "Back")
        let p = session.presenter
        let control = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "back-deeper" })
        p.apply(wireBatch([["op": "props", "id": control.id, "clear": ["id"]]]))
        XCTAssertEqual(root.navigationItem.backButtonTitle, "Five history")
        XCTAssertEqual(root.navigationItem.backButtonDisplayMode, .generic)
        XCTAssertEqual(moreList.navigationItem.backButtonTitle, moreTitle)
    }
}

extension NavigationBarIOSTests {
    func testBackHistoryWritesRunTheRouteHatchOnce() throws {
        let session = try fixture("back-history-hatch", module: true)
        let p = session.presenter
        let home = try XCTUnwrap(p.navigationHost.primaryNavigation?.topViewController as? RouteController)
        let heading = try XCTUnwrap(HeaderShape.bar(of: home.node)?.heading)
        func journal() -> String { session.agent(#"{"op":"logs","since":0}"#) }
        waitFor("the route hatch is connected") { journal().contains("hatch route \(home.key): built") }
        func changes() -> Int { journal().components(separatedBy: "hatch route \(home.key): changed").count }
        let before = changes()
        p.apply(wireBatch([
            ["op": "props", "id": heading.id, "set": ["text": ""]],
            ["op": "props", "id": home.node.id, "set": ["headTitle": "Sections"]]
        ]))
        XCTAssertEqual(home.navigationItem.backButtonTitle, "Sections")
        XCTAssertEqual(changes(), before + 1)
        home.navigationItem.backButtonTitle = "Hook override"
        p.apply(wireBatch([["op": "props", "id": home.node.id, "set": ["testId": "unrelated"]]]))
        XCTAssertEqual(home.navigationItem.backButtonTitle, "Hook override")
        XCTAssertEqual(changes(), before + 1)
    }

    /// LLP 1115 D5: a covered route's item keeps the Back its own route
    /// allows. Detail's Back control turned off, then Plain pushed over it:
    /// Plain goes back by the root's `navigate`, but Detail's item still
    /// hides Back, so popping to Detail does not bring a Back in with it.
    func testACoveredRouteKeepsItsOwnBackWhileTheRouteAboveCanGoBack() throws {
        let session = try fixture("bar-back-covered", module: false)
        let p = session.presenter
        XCTAssertNil(Agent(session: session).tap(["id": Int(try node(session, "detail").id)])["error"])
        let nav = try XCTUnwrap(p.navigationHost.primaryNavigation)
        until("Detail is pushed") { nav.viewControllers.count == 2 && nav.transitionCoordinator == nil }
        let detail = try XCTUnwrap(nav.topViewController)
        p.apply(wireBatch([["op": "props", "id": Int(try node(session, "back").id), "set": ["disabled": "true"]]]))
        until("Detail refuses Back") { detail.navigationItem.hidesBackButton }
        p.press(try node(session, "open-plain").id)
        until("Plain is pushed over Detail") { nav.viewControllers.count == 3 && nav.transitionCoordinator == nil }
        XCTAssertTrue(p.navigationHost.canInvokeBack, "Plain goes back")
        XCTAssertTrue(detail.navigationItem.hidesBackButton, "Detail's own Back stays off while it is covered")
        XCTAssertFalse(try XCTUnwrap(nav.topViewController).navigationItem.hidesBackButton)
    }

    /// LLP 1013.001: a route whose entrance plays nothing (`animation: none`)
    /// arrives without UIKit's animation, and UIKit's bar keeps following
    /// the stack after it: the next push shows its own item, not the last one's.
    func testARouteWhosePartPlaysNothingArrivesAtOnceAndTheBarFollowsTheStack() throws {
        let session = try fixture("bar-cut-part", module: false)
        let p = session.presenter
        p.press(try node(session, "transition").id)
        let nav = try XCTUnwrap(p.navigationHost.primaryNavigation)
        p.press(try node(session, "open-plain").id)
        until("Plain is pushed") { nav.viewControllers.count == 2 && nav.transitionCoordinator == nil }
        XCTAssertTrue(nav.navigationBar.topItem === nav.topViewController?.navigationItem, "the bar shows Plain's item")
        nav.popViewController(animated: true)
        until("Home again") { nav.viewControllers.count == 1 && nav.transitionCoordinator == nil }
        XCTAssertNil(Agent(session: session).tap(["id": Int(try node(session, "detail").id)])["error"])
        until("Detail is pushed") { nav.viewControllers.count == 2 && nav.transitionCoordinator == nil }
        XCTAssertTrue(nav.navigationBar.topItem === nav.topViewController?.navigationItem, "the bar follows the next push")
        XCTAssertEqual(nav.navigationBar.topItem?.title, "Detail")
    }

    /// A refused history jump from the bar's Back, the agent's `back`, or a tab reselect
    /// must not leave `projectionHeld` set, while a refused UIKit pop/swipe still holds
    /// projection so `runHeldSync()` restores the declared stack.
    func testRefusedHistorySelectionClearsProjectionHeldExceptSwipeRestore() throws {
        let session = try fixture("bar-back-refusal", module: false)
        let p = session.presenter
        let navHost = p.navigationHost
        let nav = try XCTUnwrap(navHost.primaryNavigation)
        XCTAssertNil(Agent(session: session).tap(["id": Int(try node(session, "detail").id)])["error"])
        until("Detail is pushed") { nav.viewControllers.count == 2 && nav.transitionCoordinator == nil }
        p.press(try node(session, "open-plain").id)
        // UIKit may clear its coordinator before the host finishes projecting
        // the push. Refuse Back only once that earlier work has settled.
        until("Plain is pushed over Detail and its projection settles") {
            nav.viewControllers.count == 3 && nav.transitionCoordinator == nil && !navHost.pendingSync && !navHost.inTransition
        }
        let home = try XCTUnwrap(nav.viewControllers.first as? RouteController)
        let detail = try XCTUnwrap(nav.viewControllers[1] as? RouteController)
        let plain = try XCTUnwrap(nav.topViewController as? RouteController)
        XCTAssertFalse(navHost.projectionHeld)

        // 1. Non-transition path (bar Back / agent back / split tab reselect): destination has no router visit.
        navHost.goBack(from: plain.key, to: "missing-router-visit")
        XCTAssertFalse(navHost.projectionHeld, "refused non-transition jump must not leave projectionHeld set")
        XCTAssertFalse(navHost.pendingSync)
        XCTAssertFalse(navHost.inTransition)

        // 2. Non-transition path under a root with no `navigate` handler: runner refuses `hostBack(from:to:)` with no batch.
        let root = try XCTUnwrap(navHost.container)
        let hadNavigate = root.handlers.remove("navigate") != nil
        defer { if hadNavigate { root.handlers.insert("navigate") } }
        navHost.goBack(from: "mismatched-source", to: home.key)
        XCTAssertFalse(navHost.projectionHeld, "refused hostBack without transition must not leave projectionHeld set")
        XCTAssertFalse(navHost.pendingSync)
        XCTAssertFalse(navHost.inTransition)

        // 3. Swipe / pop path (`holdOnRefusal: true`): refusal keeps `projectionHeld` set until `runHeldSync()` restores UIKit's popped stack.
        let delegate = nav.delegate
        nav.delegate = nil
        nav.setViewControllers([home], animated: false)
        nav.delegate = delegate
        detail.held = false
        plain.held = false
        XCTAssertEqual(nav.viewControllers.count, 1)
        XCTAssertEqual(navHost.shownKeys.count, 3)
        navHost.goBack(from: "mismatched-source", to: home.key, holdOnRefusal: true)
        XCTAssertTrue(navHost.projectionHeld, "refused swipe pop holds projection so transition end restores the stack")
        XCTAssertTrue(navHost.runHeldSync())
        until("runHeldSync restores the declared stack after a refused swipe") {
            nav.viewControllers.count == 3 && nav.transitionCoordinator == nil && !navHost.projectionHeld
        }
        XCTAssertFalse(navHost.projectionHeld)
        XCTAssertEqual(nav.viewControllers.count, 3, "runHeldSync restores the declared stack after a refused swipe")
    }
}

extension NavigationBackIOSTests {
    /// Regression for #4427: popping a route must keep the predecessor's `backButtonTitle` and
    /// `backButtonDisplayMode` intact until the pop transition completes (including mid-pop refreshes),
    /// then clear them when the pop settles — and clear immediately on an unanimated pop.
    func testPopPreservesPredecessorBackHistoryUntilTransitionEnds() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "animated pop transitions require a hosted window scene")
        }
        let (session, _, nav) = try fixture(scene)
        let host = session.presenter.navigationHost
        let unauthored: String? = nav.traitCollection.placesVerticalBar ? "Sessions" : nil
        session.presenter.press(try XCTUnwrap(node("mode-pop")).id)
        session.presenter.press(try XCTUnwrap(node("toggle-titled")).id)

        // 1. Native Back control tap with authored label ("Agents"): preserved during pop and mid-pop refresh.
        try pushRoute("open-detail", in: nav)
        let home = try XCTUnwrap(nav.viewControllers.first as? RouteController)
        XCTAssertEqual(home.navigationItem.backButtonTitle, "Agents")
        XCTAssertEqual(home.navigationItem.backButtonDisplayMode, .default)

        var wroteBeforePopStarted = false
        var titleDuringPop: String?
        var titleAfterMidPopRefresh: String?
        try withNavigationStackWrites(shouldRefuse: { navigation, target in
            if navigation === nav, target.count == 1 {
                wroteBeforePopStarted = true
                XCTAssertEqual(home.navigationItem.backButtonTitle, "Agents",
                               "backButtonTitle must not clear before setViewControllers starts the pop")
            }
            return false
        }) {
            try pressRenderedBackControl(on: nav)
            until("titled native Back pop begins") { nav.transitionCoordinator != nil || nav.viewControllers.count == 1 }
            XCTAssertNotNil(nav.transitionCoordinator, "animated pop must start a transition coordinator")
            titleDuringPop = home.navigationItem.backButtonTitle
            host.appearanceChanged()
            titleAfterMidPopRefresh = home.navigationItem.backButtonTitle
            until("titled native Back pop settles") {
                nav.viewControllers.count == 1 && nav.transitionCoordinator == nil && !host.transitioning
            }
        }
        XCTAssertTrue(wroteBeforePopStarted)
        XCTAssertEqual(titleDuringPop, "Agents", "backButtonTitle must stay intact while the pop animates")
        XCTAssertEqual(titleAfterMidPopRefresh, "Agents", "mid-pop appearanceChanged must not clear backButtonTitle")
        XCTAssertEqual(home.navigationItem.backButtonTitle, unauthored, "backButtonTitle resets once the pop completes")
        XCTAssertEqual(home.navigationItem.backButtonDisplayMode, .default)

        // 2. Icon-only Back button (.minimal) popped programmatically: stays .minimal until pop finishes.
        session.presenter.press(try XCTUnwrap(node("toggle-titled")).id)
        try pushRoute("open-detail", in: nav)
        XCTAssertEqual(home.navigationItem.backButtonDisplayMode, .minimal)
        XCTAssertNil(home.navigationItem.backButtonTitle)

        var modeDuringPop: UINavigationItem.BackButtonDisplayMode?
        var modeAfterMidPopRefresh: UINavigationItem.BackButtonDisplayMode?
        session.presenter.press(try XCTUnwrap(node("back-detail")).id)
        XCTAssertNotNil(nav.transitionCoordinator, "programmatic animated pop must start a transition coordinator")
        modeDuringPop = home.navigationItem.backButtonDisplayMode
        host.appearanceChanged()
        modeAfterMidPopRefresh = home.navigationItem.backButtonDisplayMode
        until("minimal programmatic pop settles") {
            nav.viewControllers.count == 1 && nav.transitionCoordinator == nil && !host.transitioning
        }
        XCTAssertEqual(modeDuringPop, .minimal, "backButtonDisplayMode must stay .minimal while the pop animates")
        XCTAssertEqual(modeAfterMidPopRefresh, .minimal, "mid-pop appearanceChanged must not flip .minimal to .default")
        XCTAssertEqual(home.navigationItem.backButtonDisplayMode, .default, "backButtonDisplayMode resets once the pop completes")

        // 3. Unanimated pop (`unanimated = true`) clears backButtonTitle immediately with no coordinator.
        session.presenter.press(try XCTUnwrap(node("toggle-titled")).id)
        try pushRoute("open-detail", in: nav)
        XCTAssertEqual(home.navigationItem.backButtonTitle, "Agents")
        host.unanimated = true
        session.presenter.press(try XCTUnwrap(node("back-detail")).id)
        XCTAssertEqual(nav.viewControllers.count, 1)
        XCTAssertNil(nav.transitionCoordinator)
        XCTAssertEqual(home.navigationItem.backButtonTitle, unauthored,
                       "unanimated pop must clear backButtonTitle immediately")
    }

    func testCollapsedSplitPopPreservesListRootBackHistoryUntilTransitionEnds() throws {
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "collapsed split pop transitions require a hosted window scene")
        }
        let session = try boot("SPLIT_BACK_GUARD", in: scene, compact: true)
        let host = session.presenter.navigationHost
        until("compact split root settled") {
            host.split?.controller.isCollapsed == true && !host.transitioning
        }
        let columns = try XCTUnwrap(host.split)
        let listNav = columns.list
        let unauthored: String? = listNav.traitCollection.placesVerticalBar ? "Library" : nil
        session.presenter.press(try XCTUnwrap(node("split-mode-pop")).id)
        session.presenter.press(try XCTUnwrap(node("open-split-detail")).id)
        until("collapsed split detail pushed") {
            columns.detailNested && columns.detailRoutes.count == 1
                && listNav.transitionCoordinator == nil && !columns.adapting && !host.transitioning
        }
        let listRoot = try XCTUnwrap(listNav.stackRoutes.first as? RouteController)
        XCTAssertEqual(listRoot.navigationItem.backButtonTitle, "Shelves")
        listNav.view.window?.layoutIfNeeded()

        var clearedWhileNestedOrPopping = false
        let obs = listRoot.navigationItem.observe(\.backButtonTitle, options: [.new]) { _, _ in
            if listRoot.navigationItem.backButtonTitle != "Shelves",
               columns.detailNested || listNav.transitionCoordinator != nil {
                clearedWhileNestedOrPopping = true
            }
        }
        defer { obs.invalidate() }
        try pressRenderedBackControl(on: listNav)
        until("collapsed split pop settles") {
            columns.shown.count == 1 && !columns.nested && !columns.showsDetail
                && listNav.transitionCoordinator == nil && !host.transitioning
        }
        XCTAssertFalse(clearedWhileNestedOrPopping,
                       "collapsed split pop must not clear listRoot backButtonTitle while detail is still nested or popping")
        XCTAssertEqual(listRoot.navigationItem.backButtonTitle, unauthored,
                       "collapsed split pop must reset listRoot backButtonTitle once settled")
    }
}
#endif
