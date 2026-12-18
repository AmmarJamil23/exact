// Unit tests for mounted-stack cross-route `sharedElement` flights (LLP 1013.004 D1):
// preflight tab/visit selection, reduced motion and browser-animated traversal cuts,
// reentrant `stopActive()` FIFO ordering, list-wrapped fallbacks, and in-commit `gone` route ownership.
import { expect, test } from 'bun:test';
import { navMock } from './shared-nav-fixture.mjs';
import { rt as rtLink } from './rt-link.js';

function createRouteSharedHarness() {
  const prev = {
    document: globalThis.document,
    matchMedia: globalThis.matchMedia,
    exact: globalThis.exact,
    CSS: globalThis.CSS,
    invocation: rtLink.Invocation,
  };
  rtLink.Invocation ??= { id: 0, pending: new Set() };
  globalThis.CSS = { escape: s => s };
  const style = navMock.style;
  style.textContent = '';
  const transitions = [];
  const makeEl = (name, extra = {}) => ({
    nodeType: 1,
    isConnected: true,
    style: {
      viewTransitionName: '',
      getPropertyValue: k => (k === '--exact-layout-transition' ? (extra.curve ?? '1000ms linear') : extra.css?.[k] ?? ''),
    },
    matches: sel => sel === '[data-shared-element]' && name != null,
    hasAttribute: k => (k === 'data-shared-element' ? name != null : extra.attrs?.[k] !== undefined),
    getAttribute: k => (k === 'data-shared-element' ? name : extra.attrs?.[k] ?? null),
    querySelectorAll: () => extra.children ?? [],
    closest: () => null,
    contains: () => false,
    scrollIntoView() {},
  });
  const rootEl = { querySelectorAll: () => [] };
  globalThis.document = {
    head: { appendChild: el => el },
    createElement: () => style,
    getElementById: id => (id === 'exact-root' ? rootEl : null),
    querySelectorAll: () => [],
    startViewTransition(update) {
      let resolveReady, resolveFinished, resolveUpdate;
      const entry = {
        skipped: false,
        finishUpdate() { update(); resolveUpdate(); },
        finishAll() { resolveReady(); resolveFinished(); },
      };
      transitions.push(entry);
      return {
        ready: new Promise(r => { resolveReady = r; }),
        finished: new Promise(r => { resolveFinished = r; }),
        updateCallbackDone: new Promise(r => { resolveUpdate = r; }),
        skipTransition() { entry.skipped = true; },
      };
    },
  };
  globalThis.matchMedia = () => navMock.reducedMotion;
  globalThis.exact = navMock.afterCommit ? { afterCommit: navMock.afterCommit } : {};
  const teardown = () => {
    navMock.afterCommit ??= globalThis.exact?.afterCommit ?? null;
    navMock.reducedMotion.matches = false;
    navMock.shownStacks = () => new Map();
    navMock.holdRoutes = () => () => {};
    navMock.navTabsOf = () => [];
    navMock.panelsOf = () => [];
    navMock.navigationRoots = () => [];
    rtLink.Invocation = prev.invocation;
    if (prev.CSS === undefined) delete globalThis.CSS; else globalThis.CSS = prev.CSS;
    if (prev.document === undefined) delete globalThis.document; else globalThis.document = prev.document;
    if (prev.matchMedia === undefined) delete globalThis.matchMedia; else globalThis.matchMedia = prev.matchMedia;
    if (prev.exact === undefined) delete globalThis.exact; else globalThis.exact = prev.exact;
  };
  return { style, transitions, makeEl, teardown };
}

test('mounted-stack cross-route sharedElement respects navTabsOf, visit selection, push and pop', async () => {
  const { transitions, makeEl, teardown } = createRouteSharedHarness();
  try {
    const { commit } = await import('./shared.js');
    const navRoot = makeEl(null, { attrs: { navigationKey: 'home' } });
    const ownedTab = makeEl(null, { attrs: { role: 'tab', 'aria-controls': 'panel-b', 'aria-selected': 'false' } });
    const secondListTab = makeEl(null, { attrs: { role: 'tab', 'aria-controls': 'sub-panel', 'aria-selected': 'false' } });
    const listOption = makeEl(null, { attrs: { role: 'option', 'aria-selected': 'false' } });
    const homeCard = makeEl('hero');
    const detailCard = makeEl('hero');
    const detailVisitCard = makeEl('hero');
    const routeHome = Object.assign(makeEl(null, { attrs: { navigationKey: 'home' } }), {
      querySelectorAll: () => [homeCard],
      contains: n => n === homeCard,
    });
    const routeDetail = Object.assign(makeEl(null, { attrs: { navigationKey: 'detail' } }), {
      querySelectorAll: () => [detailCard],
      contains: n => n === detailCard,
    });
    const routeDetailVisit3 = Object.assign(makeEl(null, { attrs: { navigationKey: 'detail', 'data-exact-visit': '3' } }), {
      querySelectorAll: () => [detailVisitCard],
      contains: n => n === detailVisitCard,
    });
    const stackParent = { children: [routeHome, routeDetail, routeDetailVisit3] };
    routeHome.parentElement = routeDetail.parentElement = routeDetailVisit3.parentElement = stackParent;
    homeCard.parentElement = routeHome;
    detailCard.parentElement = routeDetail;
    detailVisitCard.parentElement = routeDetailVisit3;
    let mountedStack = [routeHome];
    navMock.shownStacks = () => new Map([[navRoot, mountedStack]]);
    navMock.navTabsOf = nav => (nav === navRoot ? [ownedTab] : []);
    const inflight = { n: 0 };

    // Owned navigation tab switch must not capture cross-route shared elements.
    commit(() => true, [
      { gone: false, s: 2, $tabAttr: [ownedTab, 'aria-selected', () => 'true'] },
      { gone: false, s: 2, $tabAttr: [navRoot, 'navigationKey', () => 'detail'] },
    ], inflight, [], false);
    expect(transitions.length).toBe(0);

    // A tab in a second non-navigation tablist and an in-route option must not suppress push.
    commit(() => { mountedStack = [routeHome, routeDetail]; return true; }, [
      { gone: false, s: 2, $tabAttr: [secondListTab, 'aria-selected', () => 'true'] },
      { gone: false, s: 2, $tabAttr: [listOption, 'aria-selected', () => 'true'] },
      { gone: false, s: 2, $tabAttr: [navRoot, 'navigationKey', () => 'detail'] },
    ], inflight, [], false);
    expect(transitions.length).toBe(1);
    const heroVtName = homeCard.style.viewTransitionName;
    expect(heroVtName).not.toBe('');
    transitions[0].finishUpdate();
    expect(homeCard.style.viewTransitionName).toBe('');
    expect(detailCard.style.viewTransitionName).toBe(heroVtName);
    transitions[0].finishAll();
    await globalThis.exact.viewTransition();
    expect(detailCard.style.viewTransitionName).toBe('');

    // Static unvisited top route must not shadow a pushed visited sibling.
    commit(() => { mountedStack = [routeHome, routeDetail, routeDetailVisit3]; return true; }, [
      { gone: false, s: 2, $tabAttr: [navRoot, 'navigationKey', () => 'detail'] },
      { gone: false, s: 2, $tabAttr: [navRoot, 'data-exact-visit', () => '3'] },
    ], inflight, [], false);
    expect(transitions.length).toBe(2);
    const visitVtName = detailCard.style.viewTransitionName;
    expect(visitVtName).not.toBe('');
    transitions[1].finishUpdate();
    expect(detailCard.style.viewTransitionName).toBe('');
    expect(detailVisitCard.style.viewTransitionName).toBe(visitVtName);
    transitions[1].finishAll();
    await globalThis.exact.viewTransition();
    expect(detailVisitCard.style.viewTransitionName).toBe('');

    // Pre-mounted sibling pop flies `detailVisitCard -> detailCard`.
    commit(() => { mountedStack = [routeHome, routeDetail]; return true; }, [
      { gone: false, s: 2, $tabAttr: [navRoot, 'navigationKey', () => 'detail'] },
      { gone: false, s: 2, $tabAttr: [navRoot, 'data-exact-visit', () => null] },
    ], inflight, [], false);
    expect(transitions.length).toBe(3);
    const backVtName = detailVisitCard.style.viewTransitionName;
    expect(backVtName).not.toBe('');
    transitions[2].finishUpdate();
    expect(detailVisitCard.style.viewTransitionName).toBe('');
    expect(detailCard.style.viewTransitionName).toBe(backVtName);
    transitions[2].finishAll();
    await globalThis.exact.viewTransition();
    expect(detailCard.style.viewTransitionName).toBe('');
    expect(inflight.n).toBe(0);
  } finally {
    teardown();
  }
});

test('reduced motion and browser-animated traversal cut pending and running route flights cleanly', async () => {
  const { transitions, makeEl, teardown } = createRouteSharedHarness();
  try {
    const { commit, cut, beforeTraversal } = await import('./shared.js');
    const navRoot = makeEl(null, { attrs: { navigationKey: 'home' } });
    const homeCard = makeEl('hero');
    const detailCard = makeEl('hero');
    const routeHome = Object.assign(makeEl(null, { attrs: { navigationKey: 'home' } }), {
      querySelectorAll: () => [homeCard],
      contains: n => n === homeCard,
    });
    const routeDetail = Object.assign(makeEl(null, { attrs: { navigationKey: 'detail' } }), {
      querySelectorAll: () => [detailCard],
      contains: n => n === detailCard,
    });
    const stackParent = { children: [routeHome, routeDetail] };
    routeHome.parentElement = routeDetail.parentElement = stackParent;
    homeCard.parentElement = routeHome;
    detailCard.parentElement = routeDetail;
    let mountedStack = [routeHome];
    navMock.shownStacks = () => new Map([[navRoot, mountedStack]]);
    const inflight = { n: 0 };

    // Enabling reduced motion while a push transition is pending drains queued updates in FIFO order
    // without starting a promoted fade transition or writing names/scrolls when the skipped callback fires.
    let scrolledCancelled = false;
    detailCard.scrollIntoView = () => { scrolledCancelled = true; };
    const rmOrder = [];
    commit(() => { rmOrder.push('push'); mountedStack = [routeHome, routeDetail]; return true; }, [
      { gone: false, s: 2, $tabAttr: [navRoot, 'navigationKey', () => 'detail'] },
    ], inflight, [], false);
    expect(transitions.length).toBe(1);
    const pendingPush = transitions[0];
    navMock.reducedMotion.matches = true;
    commit(() => { rmOrder.push('fade-after-rm'); return true; }, [], inflight, [], true);
    expect(transitions.length).toBe(1);
    expect(pendingPush.skipped).toBe(true);
    expect(rmOrder).toEqual(['push', 'fade-after-rm']);
    pendingPush.finishUpdate();
    expect(detailCard.style.viewTransitionName).toBe('');
    expect(scrolledCancelled).toBe(false);
    pendingPush.finishAll();
    await globalThis.exact.viewTransition();
    expect(inflight.n).toBe(0);
    navMock.reducedMotion.matches = false;

    // `cut(true)` cancels a PENDING (pre-callback) route push on browser-animated traversal.
    mountedStack = [routeHome];
    commit(() => { mountedStack = [routeHome, routeDetail]; return true; }, [
      { gone: false, s: 2, $tabAttr: [navRoot, 'navigationKey', () => 'detail'] },
    ], inflight, [], false);
    expect(transitions.length).toBe(2);
    const pendingUa = transitions[1];
    mountedStack = [routeHome];
    cut(true);
    expect(pendingUa.skipped).toBe(true);
    expect(homeCard.style.viewTransitionName).toBe('');
    pendingUa.finishUpdate();
    expect(detailCard.style.viewTransitionName).toBe('');
    pendingUa.finishAll();
    await globalThis.exact.viewTransition();
    expect(inflight.n).toBe(0);

    // `cut(true)` also cancels a RUNNING (post-callback) route flight whose destination is no longer top.
    mountedStack = [routeHome];
    commit(() => { mountedStack = [routeHome, routeDetail]; return true; }, [
      { gone: false, s: 2, $tabAttr: [navRoot, 'navigationKey', () => 'detail'] },
    ], inflight, [], false);
    expect(transitions.length).toBe(3);
    const runningUa = transitions[2];
    runningUa.finishUpdate();
    expect(detailCard.style.viewTransitionName).not.toBe('');
    mountedStack = [routeHome];
    cut(true);
    expect(runningUa.skipped).toBe(true);
    expect(detailCard.style.viewTransitionName).toBe('');
    runningUa.finishAll();
    await globalThis.exact.viewTransition();
    expect(inflight.n).toBe(0);

    // `beforeTraversal()` drains a pending route commit BEFORE a synchronous UA traversal runs,
    // preserving FIFO commit order, and `cut(true)` cancels a running route-changing crossFade.
    const uaOrder = [];
    mountedStack = [routeHome];
    commit(() => { uaOrder.push('commit1-push'); mountedStack = [routeHome, routeDetail]; return true; }, [
      { gone: false, s: 2, $tabAttr: [navRoot, 'navigationKey', () => 'detail'] },
    ], inflight, [], false);
    const pendingOrderEntry = transitions.at(-1);
    beforeTraversal();
    uaOrder.push('commit2-ua-back');
    mountedStack = [routeHome];
    cut(true);
    expect(pendingOrderEntry.skipped).toBe(true);
    expect(uaOrder).toEqual(['commit1-push', 'commit2-ua-back']);
    pendingOrderEntry.finishAll();
    await globalThis.exact.viewTransition();

    // Running route-changing crossFade interrupted by UA Back back to the original stack is cancelled.
    mountedStack = [routeHome];
    commit(() => { mountedStack = [routeHome, routeDetail]; return true; }, [], inflight, [], true);
    const fadeEntry = transitions.at(-1);
    fadeEntry.finishUpdate();
    mountedStack = [routeHome];
    cut(true);
    expect(fadeEntry.skipped).toBe(true);
    fadeEntry.finishAll();
    await globalThis.exact.viewTransition();

    // Ordinary (non-UA) Back that changes stacks also cancels a running route-changing crossFade.
    mountedStack = [routeHome];
    commit(() => { mountedStack = [routeHome, routeDetail]; return true; }, [], inflight, [], true);
    const ordFade = transitions.at(-1);
    ordFade.finishUpdate();
    commit(() => { mountedStack = [routeHome]; return true; }, [], inflight, [], false);
    expect(ordFade.skipped).toBe(true);
    ordFade.finishAll();
    await globalThis.exact.viewTransition();

    // Pending in-page shared flight on a routed app drains ahead of a UA traversal (`beforeTraversal`).
    const inPageEl = makeEl('pill');
    const inPageParent = {};
    const inA = { parentNode: inPageParent, nextSibling: inPageEl };
    const inB = { parentNode: inPageParent, nextSibling: null };
    inPageEl.parentNode = inPageParent;
    inPageEl.nextSibling = inB;
    const inPageOrder = [];
    mountedStack = [routeHome];
    commit(() => { inPageOrder.push('in-page'); return true; }, [
      { gone: false, s: 2, $r: () => ({ ranges: [[inA, inB, false, true]], scopes: [], arrives: ['pill'] }) },
    ], inflight, [], false);
    const pendingInPage = transitions.at(-1);
    beforeTraversal();
    inPageOrder.push('ua-back');
    expect(pendingInPage.skipped).toBe(true);
    expect(inPageOrder).toEqual(['in-page', 'ua-back']);
    pendingInPage.finishAll();
    await globalThis.exact.viewTransition();
    expect(inflight.n).toBe(0);
  } finally {
    teardown();
  }
});

test('reentrant commits during stopActive holdRoutes release preserve FIFO order and balance inflight.n', async () => {
  const { transitions, makeEl, teardown } = createRouteSharedHarness();
  try {
    const { commit } = await import('./shared.js');
    const navRoot = makeEl(null, { attrs: { navigationKey: 'home' } });
    const homeCard = makeEl('hero');
    const detailCard = makeEl('hero');
    const routeHome = Object.assign(makeEl(null, { attrs: { navigationKey: 'home' } }), {
      querySelectorAll: () => [homeCard],
      contains: n => n === homeCard,
    });
    const routeDetail = Object.assign(makeEl(null, {
      attrs: { navigationKey: 'detail' },
      css: { '--exact-view-transition-new': 'fade-in 300ms ease-out both' },
    }), {
      querySelectorAll: () => [detailCard],
      contains: n => n === detailCard,
    });
    const stackParent = { children: [routeHome, routeDetail] };
    routeHome.parentElement = routeDetail.parentElement = stackParent;
    homeCard.parentElement = routeHome;
    detailCard.parentElement = routeDetail;
    let mountedStack = [routeHome];
    navMock.shownStacks = () => new Map([[navRoot, mountedStack]]);
    const inflight = { n: 0 };

    // Case 1: active entrance's holdRoutes release reenters a fade commit when startShared calls stopActive().
    const order1 = [];
    let releaseAction = null;
    navMock.holdRoutes = () => () => { const fn = releaseAction; releaseAction = null; fn?.(); };
    commit(() => { mountedStack = [routeHome, routeDetail]; return true; }, [], inflight, [], false);
    expect(transitions.length).toBe(1);
    transitions[0].finishUpdate();
    releaseAction = () => {
      commit(() => { order1.push('reentrant-fade'); return true; }, [], inflight, [], true);
    };
    commit(() => { order1.push('outer-pop'); mountedStack = [routeHome]; return true; }, [
      { gone: false, s: 2, $tabAttr: [navRoot, 'navigationKey', () => 'home'] },
    ], inflight, [], false);
    transitions[0].finishAll();
    transitions.at(-1).finishUpdate();
    transitions.at(-1).finishAll();
    await globalThis.exact.viewTransition();
    expect(order1).toEqual(['outer-pop', 'reentrant-fade']);
    expect(inflight.n).toBe(0);

    // Case 2: active entrance's holdRoutes release reenters a plain commit when crossFade calls stopActive().
    const order2 = [];
    mountedStack = [routeHome];
    commit(() => { mountedStack = [routeHome, routeDetail]; return true; }, [], inflight, [], false);
    const ent2 = transitions.at(-1);
    ent2.finishUpdate();
    releaseAction = () => {
      commit(() => { order2.push('reentrant-plain'); return true; }, [], inflight, [], false);
    };
    commit(() => { order2.push('outer-fade'); return true; }, [], inflight, [], true);
    ent2.finishAll();
    transitions.at(-1).finishUpdate();
    transitions.at(-1).finishAll();
    await globalThis.exact.viewTransition();
    expect(order2).toEqual(['outer-fade', 'reentrant-plain']);
    expect(inflight.n).toBe(0);

    // Case 3: active entrance's holdRoutes release reenters a non-fade sharedElement commit during startShared stopActive(),
    // capturing the reentered leaver's viewTransitionName before the snapshot.
    const extraOld = makeEl('extra');
    const extraParent = {};
    const extraA = { parentNode: extraParent, nextSibling: extraOld };
    const extraB = { parentNode: extraParent, nextSibling: null };
    extraOld.parentNode = extraParent;
    extraOld.nextSibling = extraB;
    mountedStack = [routeHome];
    commit(() => { mountedStack = [routeHome, routeDetail]; return true; }, [], inflight, [], false);
    const ent3 = transitions.at(-1);
    ent3.finishUpdate();
    const order3 = [];
    releaseAction = () => {
      commit(() => { order3.push('reentrant-shared'); return true; }, [
        { gone: false, s: 2, $r: () => ({ ranges: [[extraA, extraB, false, true]], scopes: [], arrives: ['extra'] }) },
      ], inflight, [], false);
    };
    commit(() => { order3.push('outer-pop'); mountedStack = [routeHome]; return true; }, [
      { gone: false, s: 2, $tabAttr: [navRoot, 'navigationKey', () => 'home'] },
    ], inflight, [], false);
    expect(extraOld.style.viewTransitionName).not.toBe('');
    ent3.finishAll();
    transitions.at(-1).finishUpdate();
    transitions.at(-1).finishAll();
    await globalThis.exact.viewTransition();
    expect(order3).toEqual(['outer-pop', 'reentrant-shared']);
    expect(extraOld.style.viewTransitionName).toBe('');
    expect(inflight.n).toBe(0);
  } finally {
    teardown();
  }
});

test('plain-path reentrant fade, traversal fade promotion, list-wrapped fallback, and gone route ownership', async () => {
  const { style, transitions, makeEl, teardown } = createRouteSharedHarness();
  try {
    const { commit, beforeTraversal } = await import('./shared.js');
    const navRoot = makeEl(null, { attrs: { navigationKey: 'home' } });
    const homeCard = makeEl('hero');
    const detailCard = makeEl('hero');
    const routeHome = Object.assign(makeEl(null, { attrs: { navigationKey: 'home' } }), {
      querySelectorAll: () => [homeCard],
      contains: n => n === homeCard,
    });
    const routeDetail = Object.assign(makeEl(null, { attrs: { navigationKey: 'detail' } }), {
      querySelectorAll: () => [detailCard],
      contains: n => n === detailCard,
    });
    const routeTabB = Object.assign(makeEl(null, { attrs: { navigationKey: 'tab-b' } }), {
      querySelectorAll: () => [],
      contains: () => false,
    });
    const stackParent = { children: [routeHome, routeDetail] };
    routeHome.parentElement = routeDetail.parentElement = stackParent;
    homeCard.parentElement = routeHome;
    detailCard.parentElement = routeDetail;
    let mountedStack = [routeHome];
    navMock.shownStacks = () => new Map([[navRoot, mountedStack]]);
    const inflight = { n: 0 };

    // 1. Plain-path `tail()` synchronously starting a new crossFade must NOT be killed by `cut(false)`.
    commit(() => { mountedStack = [routeHome, routeDetail]; return true; }, [
      { gone: false, s: 2, $tabAttr: [navRoot, 'navigationKey', () => 'detail'] },
    ], inflight, [], false);
    const firstFlight = transitions.at(-1);
    firstFlight.finishUpdate();
    let newFade = null;
    commit(() => {
      mountedStack = [routeTabB];
      commit(() => true, [], inflight, [], true);
      newFade = transitions.at(-1);
      return true;
    }, [], inflight, [], false);
    expect(firstFlight.skipped).toBe(true);
    expect(newFade).not.toBeNull();
    expect(newFade.skipped).toBe(false);
    firstFlight.finishAll();
    newFade.finishUpdate();
    newFade.finishAll();
    await globalThis.exact.viewTransition();
    expect(inflight.n).toBe(0);

    // 2. `beforeTraversal()` drains reentrant fade promotions in strict FIFO order.
    const routeEnt = Object.assign(makeEl(null, {
      attrs: { navigationKey: 'ent' },
      css: { '--exact-view-transition-new': 'fade-in 300ms ease-out both' },
    }), { querySelectorAll: () => [], contains: () => false });
    stackParent.children = [routeHome, routeEnt];
    routeEnt.parentElement = stackParent;
    mountedStack = [routeHome];
    const order2 = [];
    let promoteOnce = true;
    navMock.holdRoutes = () => () => {
      if (!promoteOnce) return;
      promoteOnce = false;
      commit(() => { order2.push('reentrant-fade'); return true; }, [], inflight, [], true);
    };
    commit(() => { mountedStack = [routeHome, routeEnt]; order2.push('ent'); return true; }, [], inflight, [], false);
    const entTx = transitions.at(-1);
    entTx.finishUpdate();
    commit(() => { order2.push('pending-pop'); mountedStack = [routeHome]; return true; }, [
      { gone: false, s: 2, $tabAttr: [navRoot, 'navigationKey', () => 'home'] },
    ], inflight, [], false);
    beforeTraversal(true);
    order2.push('ua-back');
    expect(order2).toEqual(['ent', 'pending-pop', 'reentrant-fade', 'ua-back']);
    for (const t of transitions) t.finishAll();
    await globalThis.exact.viewTransition();
    expect(inflight.n).toBe(0);
    navMock.holdRoutes = () => () => {};

    // 3. Static unvisited fallback inside a `<list>` (`data-exact-list-item`) detects insertion anchor via `viewParent(top)`.
    const listWrapHome = Object.assign(makeEl(null, { attrs: { 'data-exact-list-item': '' } }), {
      children: [routeHome],
    });
    const listContainer = { children: [listWrapHome], contains: n => n === listAnchor || n === listWrapHome || n === routeHome };
    const listAnchor = { parentNode: listContainer };
    listWrapHome.parentElement = listContainer;
    routeHome.parentElement = listWrapHome;
    mountedStack = [routeHome];
    const beforeLen = transitions.length;
    commit(() => { mountedStack = [routeHome, routeDetail]; return true; }, [
      { gone: false, s: 2, $tabAttr: [navRoot, 'navigationKey', () => 'home'] },
      { gone: false, s: 2, $tabAttr: [navRoot, 'data-exact-visit', () => '2'] },
      { gone: false, s: 2, $r: () => ({ ranges: [], scopes: [], arrives: ['hero'], insertAt: listAnchor }) },
    ], inflight, [], false);
    expect(transitions.length).toBe(beforeLen + 1);
    const listTx = transitions.at(-1);
    listTx.finishUpdate();
    listTx.finishAll();
    await globalThis.exact.viewTransition();
    expect(inflight.n).toBe(0);

    // 4. `gone` in-commit pair marks `pairedOld` (preserving an exiting element's name) and tracks `toRoute` so plain navigation cancels it.
    routeHome.parentElement = routeDetail.parentElement = stackParent;
    stackParent.children = [routeHome, routeDetail];
    const topGatedFrom = makeEl('card', { curve: '500ms linear' });
    const topGatedTo = makeEl('card', { curve: '500ms linear' });
    const fromParent = {};
    const fromA = { parentNode: fromParent, nextSibling: topGatedFrom };
    const fromB = { parentNode: fromParent, nextSibling: null };
    topGatedFrom.parentNode = fromParent;
    topGatedFrom.nextSibling = fromB;
    topGatedFrom.parentElement = routeHome;
    topGatedTo.parentElement = routeDetail;
    routeHome.contains = n => n === topGatedFrom;
    routeDetail.contains = n => n === topGatedTo;
    mountedStack = [routeHome];
    let liveTo = [];
    globalThis.document.querySelectorAll = sel => (sel === '[data-shared-element="card"]' ? liveTo : []);
    commit(() => {
      topGatedFrom.isConnected = false;
      liveTo = [topGatedTo];
      mountedStack = [routeHome, routeDetail];
      return true;
    }, [
      { gone: false, s: 2, $r: () => ({ ranges: [[fromA, fromB, false, true]], scopes: [], arrives: ['card'] }) },
    ], inflight, [], false);
    const goneTx = transitions.at(-1);
    goneTx.finishUpdate();
    expect(topGatedTo.style.viewTransitionName).not.toBe('');
    expect(style.textContent).not.toContain(`::view-transition-group(${topGatedTo.style.viewTransitionName}){display:none}`);
    // Covering `routeDetail` via a plain commit must cancel the running `gone` flight.
    commit(() => { mountedStack = [routeTabB]; return true; }, [], inflight, [], false);
    expect(goneTx.skipped).toBe(true);
    expect(topGatedTo.style.viewTransitionName).toBe('');
    goneTx.finishAll();
    await globalThis.exact.viewTransition();
    expect(inflight.n).toBe(0);
  } finally {
    teardown();
  }
});
