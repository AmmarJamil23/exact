#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation
@testable import ExactNativeViews

extension TabHandoffEdge2IOSTests {
    private func settleTabs(_ nav: NavigationHost) {
        waitForMainQueue()
        waitFor("tab sync has drained") { !nav.syncScheduled && !nav.syncOwed }
    }

    private func beginReappearance(_ owner: UIViewController) {
        owner.beginAppearanceTransition(false, animated: false)
        owner.endAppearanceTransition()
        owner.beginAppearanceTransition(true, animated: false)
    }

    func testColdActivationKeepsTabStacksWithTheirOwnerUntilAppearanceFinishes() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "appearing-tabs", natives: stub)
        let navigation = session.presenter.navigationHost
        let tabs = try XCTUnwrap(navigation.tabController)
        let selected = try XCTUnwrap(tabs.selectedViewController)
        settleTabs(navigation)
        beginReappearance(tabs)
        XCTAssertFalse(navigation.syncScheduled)
        stub.activate()
        navigation.replayHatches()
        XCTAssertTrue(stub.offeredTabNodes.isEmpty)
        XCTAssertTrue(selected.parent === tabs)
        XCTAssertTrue(navigation.syncScheduled)
        XCTAssertTrue(navigation.syncOwed)
        tabs.endAppearanceTransition()
        settleTabs(navigation)
        XCTAssertEqual(stub.offeredTabNodes.count, 1)
        XCTAssertTrue(navigation.tabController === tabs)
        XCTAssertTrue(tabs.selectedViewController === selected)
    }

    private func adoptingTabs(_ stub: TabContainerStub) -> UITabBarController {
        let destination = UITabBarController()
        stub.makeContainer = { stacks in
            destination.setViewControllers(stacks, animated: false)
            return destination
        }
        return destination
    }

    func testColdActivationTransfersTheSelectedStackExactlyOnceAfterAppearance() throws {
        let stub = TabContainerStub()
        // A retained UITab pins its controller. Drain UIKit's temporary references before the offer.
        let nav = try autoreleasepool {
            let (session, _) = try bootLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "adopt-tabs", natives: stub)
            return session.presenter.navigationHost
        }
        let tabs = try XCTUnwrap(nav.tabController)
        let selected = try XCTUnwrap(nav.tabStack(nav.routerTab))
        let destination = adoptingTabs(stub)
        settleTabs(nav)
        autoreleasepool {
            beginReappearance(tabs)
            stub.activate()
            nav.replayHatches()
            XCTAssertTrue(stub.offeredTabNodes.isEmpty)
            XCTAssertTrue(selected.parent === tabs)
            XCTAssertTrue(nav.syncScheduled)
            XCTAssertTrue(nav.syncOwed)
            tabs.endAppearanceTransition()
        }
        settleTabs(nav)
        XCTAssertEqual(stub.offeredTabNodes.count, 1)
        XCTAssertTrue(nav.tabOwner === destination)
        XCTAssertTrue(destination.selectedViewController === selected)
        XCTAssertTrue(selected.parent === destination)
        nav.replayHatches()
        settleTabs(nav)
        XCTAssertEqual(stub.offeredTabNodes.count, 1)
    }

    func testDirectTabOfferDuringAppearanceTransfersTheStacksSynchronously() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "direct-tabs", natives: stub)
        let navigation = session.presenter.navigationHost
        let tabs = try XCTUnwrap(navigation.tabController)
        let destination = adoptingTabs(stub)
        settleTabs(navigation)
        beginReappearance(tabs)
        stub.connect()
        XCTAssertEqual(stub.offeredTabNodes.count, 1)
        XCTAssertTrue(navigation.tabOwner === destination)
        XCTAssertTrue(destination.selectedViewController?.parent === destination)
        tabs.endAppearanceTransition()
        settleTabs(navigation)
        XCTAssertEqual(stub.offeredTabNodes.count, 1)
    }

    private func drawnOwner(_ stub: TabContainerStub) throws -> (NavigationHost, DrawnTabContainer) {
        let (session, _) = try bootLaunch("EXACT_MORE_TABS_PLAN", label: "appearing-drawn-tabs", natives: stub)
        let nav = session.presenter.navigationHost
        settleTabs(nav)
        let tablist = try XCTUnwrap(nav.adoptedTablist)
        session.presenter.apply(wireBatch([["op": "style", "id": Int(tablist),
                                            "style": ["appearance": "none", "written": ["appearance"]]]]))
        waitFor("DrawnTabContainer installed") { nav.tabOwner is DrawnTabContainer }
        settleTabs(nav)
        return (nav, try XCTUnwrap(nav.tabOwner as? DrawnTabContainer))
    }

    func testColdActivationWaitsForDrawnTabsToFinishShowingTheirSelectedStack() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "requires hosted window scene") }
        let stub = TabContainerStub()
        let (nav, drawn) = try drawnOwner(stub)
        let selected = try XCTUnwrap(drawn.selectedViewController)
        let destination = UIViewController()
        stub.makeContainer = { stacks in
            for stack in stacks {
                destination.addChild(stack)
                stack.didMove(toParent: destination)
            }
            return destination
        }
        beginReappearance(drawn)
        XCTAssertFalse(nav.syncScheduled)
        stub.activate()
        XCTAssertTrue(selected.parent === drawn)
        XCTAssertTrue(nav.syncScheduled)
        drawn.endAppearanceTransition()
        settleTabs(nav)
        XCTAssertEqual(stub.offeredTabNodes.count, 1)
        XCTAssertTrue(nav.tabOwner === destination)
        XCTAssertTrue(selected.parent === destination)
    }

    func testColdActivationWaitsForAnInterruptedDrawnAppearanceToFinishDisappearing() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "requires hosted window scene") }
        let stub = TabContainerStub()
        let (nav, drawn) = try drawnOwner(stub)
        let selected = try XCTUnwrap(drawn.selectedViewController)
        beginReappearance(drawn)
        stub.activate()
        drawn.beginAppearanceTransition(false, animated: false)
        nav.replayHatches()
        waitForMainQueue()
        XCTAssertTrue(stub.offeredTabNodes.isEmpty)
        XCTAssertTrue(selected.parent === drawn)
        XCTAssertTrue(nav.syncOwed)
        drawn.endAppearanceTransition()
        settleTabs(nav)
        XCTAssertEqual(stub.offeredTabNodes.count, 1)
    }

    func testColdActivationWaitsForDisappearanceStartedByTheAppearingChild() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "requires hosted window scene") }
        try checkReversedAppearance(appearing: true)
    }

    func testColdActivationWaitsForAppearanceStartedByTheDisappearingChild() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "requires hosted window scene") }
        try checkReversedAppearance(appearing: false)
    }

    private func checkReversedAppearance(appearing: Bool) throws {
        let stub = TabContainerStub()
        let (nav, drawn) = try drawnOwner(stub)
        let child = DisappearReenteringController()
        drawn.setViewControllers(drawn.controllers + [child], selected: drawn.controllers.count)
        stub.makeContainer = { _ in
            XCTAssertEqual(child.willAppear, child.didAppear)
            XCTAssertEqual(child.willDisappear, child.didDisappear)
            return nil
        }
        if appearing {
            beginReappearance(drawn)
            child.onDidAppear = { [weak drawn] in drawn?.beginAppearanceTransition(false, animated: false) }
        } else {
            drawn.beginAppearanceTransition(false, animated: false)
            child.onDidDisappear = { [weak drawn] in drawn?.beginAppearanceTransition(true, animated: false) }
        }
        stub.activate()
        XCTAssertTrue(stub.offeredTabNodes.isEmpty)
        drawn.endAppearanceTransition()
        XCTAssertNil(child.onDidAppear)
        XCTAssertNil(child.onDidDisappear)
        XCTAssertEqual(child.willAppear - child.didAppear, appearing ? 0 : 1)
        XCTAssertEqual(child.willDisappear - child.didDisappear, appearing ? 1 : 0)
        nav.replayHatches()
        XCTAssertTrue(stub.offeredTabNodes.isEmpty)
        XCTAssertTrue(nav.syncOwed)
        waitForMainQueue()
        drawn.endAppearanceTransition()
        settleTabs(nav)
        XCTAssertEqual(stub.offeredTabNodes.count, 1)
        XCTAssertEqual(child.willAppear, child.didAppear)
        XCTAssertEqual(child.willDisappear, child.didDisappear)
    }

    func testColdActivationWaitsForAppearanceAfterTheSheetDefersTheOffer() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "a sheet needs a hosted window") }
        let stub = TabContainerStub()
        let (session, _) = try bootLaunch("EXACT_FIXTURE_PLAN", label: "sheet-over-tabs", natives: stub)
        let nav = session.presenter.navigationHost
        let tabs = try XCTUnwrap(nav.tabController)
        settleTabs(nav)
        try tapNode(session, "sheet")
        waitFor("sheet presented") {
            !nav.presentedNavigations.isEmpty && !nav.inTransition && !session.presenter.modalHost.inTransition
        }
        stub.activate()
        XCTAssertFalse(stub.activationQueued)
        XCTAssertTrue(stub.offeredTabNodes.isEmpty)
        beginReappearance(tabs)
        session.presenter.press(try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == "close-sheet" }).id)
        waitFor("sheet dismissed") {
            nav.presentedNavigations.isEmpty && !nav.inTransition && !session.presenter.modalHost.inTransition
        }
        nav.replayHatches()
        XCTAssertTrue(stub.offeredTabNodes.isEmpty)
        XCTAssertTrue(nav.syncScheduled)
        tabs.endAppearanceTransition()
        settleTabs(nav)
        XCTAssertEqual(stub.offeredTabNodes.count, 1)
    }

    func testColdActivationFromAnEarlyModuleConnectionHoldsTheAppearingStack() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "early-tabs", natives: stub)
        let nav = session.presenter.navigationHost
        let tabs = try XCTUnwrap(nav.tabController)
        settleTabs(nav)
        beginReappearance(tabs)
        let module = NativeViews()
        module.connectHatches({ _, _, _, _ in 0 }, { _, _, _, _, _, _, _ in }, nil, { _, _, _, _, _ in nil }, nil, nil)
        XCTAssertFalse(module.activationQueued)
        _ = nav.prepareTabContainerHandoff(natives: module)
        XCTAssertFalse(nav.tabContainerAsked)
        XCTAssertTrue(nav.syncScheduled)
        module.activated()
        stub.connect()
        XCTAssertTrue(stub.offeredTabNodes.isEmpty)
        tabs.endAppearanceTransition()
        settleTabs(nav)
        XCTAssertEqual(stub.offeredTabNodes.count, 1)
    }

    @available(iOS 18.0, *)
    func testColdOfferWaitsForDisappearanceStartedWhileUnpinningTheSelectedTab() throws {
        try checkUnpinDuringActivation(accept: false)
    }

    @available(iOS 18.0, *)
    func testColdAdoptionWaitsForDisappearanceStartedWhileUnpinningTheSelectedTab() throws {
        try checkUnpinDuringActivation(accept: true)
    }

    @available(iOS 18.0, *)
    private func checkUnpinDuringActivation(accept: Bool) throws {
        let stub = TabContainerStub()
        let (session, _) = try bootLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "unpin-appearance", natives: stub)
        let nav = session.presenter.navigationHost
        let tabs = try XCTUnwrap(nav.tabController)
        settleTabs(nav)
        let destination = accept ? adoptingTabs(stub) : tabs
        let selection = nav.routerTab
        var retained: UITab?
        var started = false
        stub.onTabs = { controller, event in
            if event == 0 { retained = (controller as? UITabBarController)?.selectedTab }
        }
        stub.onNavigation = { _, built in
            guard built, retained != nil, !started else { return }
            started = true
            tabs.beginAppearanceTransition(false, animated: false)
        }
        defer {
            stub.onNavigation = nil
            stub.onTabs = nil
            stub.makeContainer = nil
        }
        stub.activate()
        waitFor("selected tab unpinned", giveUp: { !stub.offeredTabNodes.isEmpty }) { started }
        XCTAssertTrue(stub.offeredTabNodes.isEmpty)
        XCTAssertTrue(nav.tabOwner === tabs)
        XCTAssertEqual(nav.routerTab, selection)
        XCTAssertTrue(tabs.selectedViewController === nav.tabStack(selection))
        XCTAssertTrue(nav.syncOwed)
        if started { tabs.endAppearanceTransition() }
        settleTabs(nav)
        XCTAssertEqual(stub.offeredTabNodes.count, 1)
        XCTAssertTrue(nav.tabOwner === destination)
        let selected = try XCTUnwrap(nav.tabStack(selection))
        XCTAssertTrue(destination.selectedViewController === selected)
        XCTAssertTrue(selected.parent === destination)
        nav.replayHatches()
        settleTabs(nav)
        XCTAssertEqual(stub.offeredTabNodes.count, 1)
        withExtendedLifetime(retained) {}
    }

    func testRetiringAColdTabOwnerCancelsItsAppearanceRetry() throws {
        let stub = TabContainerStub()
        let (session, _) = try bootLaunch("EXACT_SEARCH_TAB_FORMS_PLAN", label: "retiring-tabs", natives: stub)
        let nav = session.presenter.navigationHost
        let tabs = try XCTUnwrap(nav.tabController)
        settleTabs(nav)
        beginReappearance(tabs)
        stub.activate()
        XCTAssertTrue(nav.syncScheduled)
        XCTAssertTrue(nav.syncOwed)
        nav.retireTabs()
        XCTAssertNil(nav.tabOwner)
        XCTAssertFalse(nav.syncScheduled)
        tabs.endAppearanceTransition()
        XCTAssertFalse(nav.syncScheduled)
        XCTAssertTrue(stub.offeredTabNodes.isEmpty)
    }
}
#endif
