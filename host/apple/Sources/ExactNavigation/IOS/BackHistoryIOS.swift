// @ref LLP 1075.003 §9.10 — UIKit reads each history row from the route's own item.
#if os(iOS)
import CExact.BackHistory
import ExactKit
import UIKit

struct BackHistory {
    var title: String?
    var mode: UINavigationItem.BackButtonDisplayMode = .default

    private static func usable(_ label: String?) -> String? {
        guard let label, !label.unicodeScalars.allSatisfy({ exact_history_blank_scalar($0.value) != 0 }) else { return nil }
        return label
    }

    init(authored: String?, heading: String?, head: String?, fillFromHeading: Bool = false) {
        if authored == "" { mode = .minimal }
        // The iPhone Duo's vertical bar (iOS 27.1) reads only `backButtonTitle`
        // for its Back's accessibility label; elsewhere UIKit reads the route's
        // title itself and `backButtonTitle` stays nil until authored.
        else { title = authored ?? (fillFromHeading ? Self.usable(heading) : nil) }
        if Self.usable(heading) == nil, Self.usable(authored) == nil, let head = Self.usable(head) {
            title = head
            if mode == .default { mode = .generic }
        }
    }
}

extension NavigationHost {
    /// The control `navigationBack` names in `route`, which UIKit's back button stands for on a pushed route.
    func namedBackControl(in route: RouteController) -> NodeView? {
        guard let name = backName else { return nil }
        return presenter.carrying("id").first { $0.props["id"] == name && presenter.authored($0, inside: route.node) }
    }

    /// Whether `from` is leaving `nav` during an animated pop onto `to` (even while iOS 27.2 still lists `from`
    /// inside `nav.viewControllers` ahead of `to` during `setViewControllers(..., animated: true)` or `show(_:)`).
    private func isOutgoing(_ from: UIViewController, to: UIViewController, in nav: UINavigationController) -> Bool {
        let live = stackWrites[ObjectIdentifier(nav)]?.routes ?? nav.viewControllers
        if !live.contains(where: { $0 === from }) { return true }
        if let route = from as? RouteController,
           route.ended || controllers[route.node.id] !== route || presenter.views[route.node.id] !== route.node {
            return true
        }
        if let columns = split?.list === nav ? split : tabSplits.values.first(where: { $0.list === nav }) {
            if from === columns.detail { return true }
            if from === columns.supplementary, to !== columns.detail { return true }
        }
        return false
    }

    /// Whether `nav` (or a collapsed split's parent stack) is currently animating a pop onto `route`.
    private func isPopping(onto route: RouteController, in nav: UINavigationController) -> Bool {
        if let transition = Self.pushOrPop(on: nav),
           transition.viewController(forKey: .to) === route,
           let from = transition.viewController(forKey: .from),
           from !== route,
           isOutgoing(from, to: route, in: nav) {
            return true
        }
        if nav.topViewController === route,
           let parent = nav.navigationController,
           let transition = Self.pushOrPop(on: parent),
           transition.viewController(forKey: .to) === nav,
           let from = transition.viewController(forKey: .from),
           from !== nav,
           isOutgoing(from, to: nav, in: parent) {
            return true
        }
        return false
    }

    /// Whether `route` still sits beneath another controller in UIKit's live stack (including a nested detail column
    /// beside a collapsed triple-column split's supplementary column) and is about to back an outgoing pop.
    private func hasLiveSuccessor(_ route: RouteController, in nav: UINavigationController) -> Bool {
        let items = nav.viewControllers
        if let idx = items.firstIndex(where: { $0 === route }), idx + 1 < items.count { return true }
        if items.first === route,
           let columns = split?.supplementary === nav ? split : tabSplits.values.first(where: { $0.supplementary === nav }),
           columns.controller.isCollapsed, !columns.adapting, columns.detailNested, !columns.detailRoutes.isEmpty {
            return true
        }
        return false
    }

    @discardableResult
    func projectBack(_ route: RouteController, before successor: RouteController?, heading: String?,
                     in nav: UINavigationController, preservesOutgoing: Bool = false, settling: Bool = false) -> Bool {
        guard controllers[route.node.id] === route, presenter.views[route.node.id] === route.node else { return false }
        // Keep the predecessor item's Back title and display mode intact while a departing successor's nodes are
        // already torn down or a pop transition is in flight so UIKit does not snap the Back button mid-animation.
        if let successor {
            guard !successor.ended, controllers[successor.node.id] === successor,
                  presenter.views[successor.node.id] === successor.node else { return false }
        } else {
            if !settling && isPopping(onto: route, in: nav) { return false }
            if preservesOutgoing && hasLiveSuccessor(route, in: nav) { return false }
        }
        let control = barShows(nav) ? successor.flatMap { namedBackControl(in: $0) } : nil
        control?.rejectNativeActiveProperties(on: "UIKit back button")
        let vertical = route.inVerticalBar || nav.traitCollection.placesVerticalBar
            || (tabController?.tabBar.traitCollection.placesVerticalBar ?? false)
        let desired = BackHistory(authored: control.map { HeaderShape.Item($0).title },
                                  heading: heading, head: route.node.props["headTitle"],
                                  fillFromHeading: vertical)
        let old = route.backHistory
        // Leave UIKit's item alone until there is a title or mode to project.
        let titleChanged = old?.title != desired.title
        let modeChanged = (old?.mode ?? .default) != desired.mode
        guard titleChanged || modeChanged else { return false }
        route.backHistory = desired
        if titleChanged { route.navigationItem.backButtonTitle = desired.title }
        if modeChanged { route.navigationItem.backButtonDisplayMode = desired.mode }
        route.projected = nil
        return true
    }

    /// A nested detail controller and UIKit's More items are native neighbors,
    /// with no authored successor control of their own; a split's list root
    /// carries its detail's first route's (`splitFirstDetail`).
    func reconcileBackHistory(in nav: UINavigationController, settling: Bool = false) {
        guard stacks[ObjectIdentifier(nav)] != nil else { return }
        let items = nav.viewControllers
        for (index, item) in items.enumerated() {
            if let nested = item as? UINavigationController, nested !== nav {
                reconcileBackHistory(in: nested, settling: settling)
                continue
            }
            guard let route = item as? RouteController, let source = route.projectedSource else { continue }
            let successor = (items.indices.contains(index + 1) ? items[index + 1] as? RouteController : nil) ?? (index == 0 ? splitFirstDetail(of: nav) : nil)
            let heading = source.bar == .hidden || source.heading == nil ? nil : source.title
            if projectBack(route, before: successor, heading: heading, in: nav, settling: settling) {
                hatchRoute(route, in: nav, source: source, scroll: contentScrollView(of: route))
            }
        }
    }

    /// Reconcile back history after `SplitIOS.show(_:animated:)` finishes an unanimated pop or when its animated
    /// collapsed reveal transition ends (even if a modal or tab switch unfollows `columns.list` mid-pop).
    func reconcileBackHistory(afterSplitShow columns: SplitIOS, animated: Bool) {
        if let transition = Self.pushOrPop(on: columns.list) {
            let queued = transition.animate(alongsideTransition: nil) { [weak self, weak presenter = livePresenter, weak columns] _ in
                guard let self, presenter != nil, let columns else { return }
                if !self.syncing {
                    for nav in columns.columnNavigations { self.reconcileBackHistory(in: nav, settling: true) }
                } else {
                    DispatchQueue.main.async { [weak self, weak presenter = self.livePresenter, weak columns] in
                        guard let self, presenter != nil, let columns else { return }
                        for nav in columns.columnNavigations { self.reconcileBackHistory(in: nav) }
                    }
                }
            }
            if !queued {
                DispatchQueue.main.async { [weak self, weak presenter = livePresenter, weak columns] in
                    guard let self, presenter != nil, let columns else { return }
                    for nav in columns.columnNavigations { self.reconcileBackHistory(in: nav) }
                }
            }
        } else if !animated && !columns.inTransition {
            for nav in columns.columnNavigations { reconcileBackHistory(in: nav) }
        } else {
            DispatchQueue.main.async { [weak self, weak presenter = livePresenter, weak columns] in
                guard let self, presenter != nil, let columns else { return }
                for nav in columns.columnNavigations { self.reconcileBackHistory(in: nav) }
            }
        }
    }
}
#endif
