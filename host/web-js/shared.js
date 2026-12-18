// Shared elements on the web (LLP 1013.000 D7, LLP 1013.004 D1): CSS View
// Transitions, the browser's own, for commits that hand a `sharedElement` name
// from one element to another. Loaded after first paint with presence-glue.js,
// by a plan that names a `sharedElement`, declares a route's own entrance or
// exit, or calls `startViewTransition()` (pieces.js `useShared`); until then a
// commit cuts.
//
// In-page handoffs collect named elements inside each region or list about to
// rerun as leavers; cross-route flights on mounted stacks (LLP 1013.004 D1)
// collect each name held once by the leaving route and once by the arriving
// route on a single-route push or pop (excluding explicit cuts, sheets, and
// `navigationSource` zooms). Leavers get a `view-transition-name` before the
// browser captures the old state; in the update, after the flush, each pair's
// arriver gets the same name, its group the pair's curve (authored
// `-exact-layout-transition` on either end, or the default cross-route curve
// for route pairs; a spring as `linear()`), and is scrolled into view. With no
// pair and no playing route part the transition is skipped and the update still
// runs. Later commits' updates wait behind an unrun callback in order.
//
// A route's own entrance and exit (LLP 1013.001) share that call. Only the
// route a push adds or a pop removes takes part, under a name it holds on one
// side of the change alone: a popped route whose exit is declared is named
// before the old state is captured, and a pushed route whose entrance is
// declared after the flush, in the new state. The root stays unnamed, so the
// page beneath is the live page; the route beneath a pushed one is held shown,
// and the pushed one inert, until the transition ends (navigation.js
// `holdRoutes`). A push in a commit that needs no transition otherwise starts
// one after its flush: the old state then names nothing, and the browser shows
// nothing of the new until it has run the update.

import { hold, within } from './focus.js';
import { rt as Link, probe } from './rt-link.js';
import { rowKey } from './rows.js';
import { shownStacks, holdRoutes, navTabsOf, panelsOf, navigationRoots, visitOf, selectorOf, selectIn, siblingRoutesOf, viewParent } from './navigation.js';

const NAME = '[data-shared-element]';
// Default web cross-route shared-element flight curve (LLP 1013.004 D1) when neither endpoint
// declares `-exact-layout-transition`.
const DEFAULT_ROUTE_FLIGHT = { duration: 320, delay: 0, timing: 'cubic-bezier(0.32, 0.72, 0, 1)' };
let pending = null; // the tails waiting for a transition's update
let active = null; // { t, stop, routes, stacks, isRoute, isFade } for the transition in flight, if any
let style = null;
let hostStyle = null;
let serial = 0;
let transitionId = 0;
let latestReady = Promise.resolve();

const clearActive = rec => { if (active === rec) active = null; };
const isReducedMotion = () =>
  typeof document.startViewTransition !== 'function'
  || (typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches);

function ensureHostStyle() {
  if (hostStyle || typeof document === 'undefined' || !document.head) return;
  hostStyle = document.head.appendChild(document.createElement('style'));
  // Transparent mask hides the paired source and its descendants immediately (even with
  // `transition: all` or explicit `visibility: visible` children) without starting CSS
  // transitions or altering computed `visibility`/`opacity`.
  hostStyle.textContent =
    '[data-exact-flight-hidden]{mask-image:linear-gradient(transparent,transparent)!important;-webkit-mask-image:linear-gradient(transparent,transparent)!important}';
}

function stacksDiffer(a, b) {
  if (!a || !b || a.size !== b.size) return a?.size !== b?.size;
  for (const [nav, was] of a) {
    const now = b.get(nav);
    if (!now || now.length !== was.length || was.some((r, i) => now[i] !== r)) return true;
  }
  return false;
}

function stopActive() {
  transitionId++;
  const cur = active;
  active = null;
  try { cur?.t?.skipTransition(); } catch {}
  try { cur?.stop?.(); } catch (err) { console.error(err); }
  if (style && !active) style.textContent = '';
}

function drainPendingAll() {
  for (let steps = 0; steps < INPUT_LIMIT && pending && !pending.draining; steps++) {
    if (!finishPending()) break;
  }
}

/** Flush all queued pending transitions (including reentrant fade promotions) ahead of a
 * synchronous browser-animated traversal (`hasUAVisualTransition`) whenever a route/fade
 * transition is active or the traversal itself mutates DOM/commands (`hasWork`). */
export function beforeTraversal(hasWork = true) {
  if (!pending || pending.draining || !active) return;
  if (active.isRoute || active.isFade || hasWork) drainPendingAll();
}

/** Cancel any active transition superseded by navigation or a browser-animated traversal (`traversal = true`). */
export function cut(traversal = false) {
  if (!active) return;
  const root = document.getElementById('exact-root');
  const nowStacks = root ? shownStacks(root) : new Map();
  const routeCovered = active.routes.some(r => !stillTop(root, r));
  const stacksChanged = stacksDiffer(active.stacks, nowStacks);
  const fadeChanged = active.isFade && stacksChanged;
  const traversalCancel = traversal && (stacksChanged || active.isRoute || (active.isFade && nowStacks.size > 0));
  if (!routeCovered && !fadeChanged && !traversalCancel) return;
  if (pending && !pending.draining) drainPendingAll();
  else stopActive();
}

const reducedMotionQuery = typeof matchMedia === 'function' ? matchMedia('(prefers-reduced-motion: reduce)') : null;
reducedMotionQuery?.addEventListener?.('change', () => {
  if (!reducedMotionQuery.matches) return;
  if (pending && !pending.draining) drainPendingAll();
  else if (active) stopActive();
});

// What waits for the commits a transition holds to have run (input-glue.js: a tapped file input's own picker).
(globalThis.exact ??= {}).afterCommit = run => { if (pending) pending.after.push(run); else run(); };

/** Whether an effect in `queue` will run during `flush()` (rt.js `fresh` / `due`).
 * Mock region entries without a reactive state (`s === undefined`) are treated as due. */
const effectDue = n => !n.gone && (n.s === undefined || n.s === 2 || (n.s === 1 && !!n.src?.some(s => s.fn && s.s !== 0)));

const depthOf = n => {
  let d = 0;
  for (let u = n.up; u; u = u.up) d++;
  return d;
};

const doomed = (n, scopes) => {
  if (!scopes.size) return false;
  for (let u = n.up; u; u = u.up) if (scopes.has(u)) return true;
  return false;
};

/** Walk the DOM nodes inside `[a, b]` (exclusive when `!inclusive`, inclusive when `inclusive`). */
function forEachInRange(range, visit) {
  const [a, b, inclusive] = range;
  if (!a || !b || !a.parentNode || a.parentNode !== b.parentNode) return;
  if (inclusive) {
    for (let e = a; e; e = e.nextSibling) {
      visit(e);
      if (e === b) break;
    }
    return;
  }
  for (let e = a.nextSibling; e && e !== b; e = e.nextSibling) visit(e);
}

function findRange(ranges, el) {
  for (const r of ranges) {
    let hit = false;
    forEachInRange(r, e => {
      if (e === el || (e.nodeType === 1 && e.contains?.(el))) hit = true;
    });
    if (hit) return r;
  }
  return null;
}

const inRanges = (ranges, el) => !!findRange(ranges, el);

/** Merge a region's `sharedElement` arrival spec:
 * `0` none, `1` dynamic (may have curve), `2` dynamic (no curve),
 * `string[]` literal names (all curved), `[...names, 0]` (none curved), `[...names, curvedNames]` (mixed). */
function addArrives(arrives, spec) {
  if (!spec) return;
  if (spec === 1) { arrives.any = arrives.anyCurved = true; return; }
  if (spec === 2) { arrives.any = true; return; }
  const last = spec.at(-1);
  const hasTail = last === 0 || Array.isArray(last);
  const end = hasTail ? spec.length - 1 : spec.length;
  for (let i = 0; i < end; i++) {
    arrives.names.add(spec[i]);
    if (!hasTail) arrives.curved.add(spec[i]);
  }
  if (Array.isArray(last)) for (const name of last) arrives.curved.add(name);
}

/** Preflight an `armRegion` descriptor (`mount.js`) without mutating DOM. */
function inspectArm(d) {
  const { a, b, arm, s, matched, bound, a0, a1, subject, ready, sh } = d;
  if (!b) return {};
  const untracked = Link.untracked ?? (f => f());
  const catchUp = Link.catchUp ?? (f => f());
  try {
    return untracked(() => {
      const want = ready ? catchUp(() => ready()).want : (() => {
        const v = subject(), w = (matched ? v != null : v) ? 0 : a1 ? 1 : -1;
        if (w === arm && matched && v != null) catchUp(() => Link.write(bound.n, v));
        return w;
      })();
      if (want === arm) return {};
      const hasArm = want === 0 ? !!a0 : want === 1 && !!a1;
      return {
        ranges: arm >= 0 ? [[a, b, false, hasArm]] : [],
        scopes: s ? [s] : [],
        arrives: hasArm ? (Link.sharedRegions ? (sh?.[want] ?? 0) : 1) : 0,
        insertAt: hasArm ? a : null,
      };
    });
  } catch {
    return { trapped: true };
  }
}

/** Preflight an `each` descriptor (`mount.js`) without mutating DOM. */
function inspectEach(d) {
  const { a, b, rows, order, pure, list, key, prepared, sh, lazy } = d;
  if (!b) return {};
  // While this list still holds unadopted lazy SSR rows (`!r.s`), never write new item/index
  // values before its update adopts them (mount.js `each`), reading the server-rendered branch; fall back conservatively.
  if (lazy && [...rows.values()].some(r => !r.s)) return { ranges: [[a, b, false, false]], scopes: [], arrives: 1 };
  const untracked = Link.untracked ?? (f => f());
  const catchUp = Link.catchUp ?? (f => f());
  try {
    return untracked(() => {
      const rowArrives = Link.sharedRegions ? (sh ?? 0) : 1;
      if (prepared) {
        const res = catchUp(() => prepared());
        if (!res) return {};
        const { next, gone } = res;
        let adds = false;
        for (const k of next.keys()) if (!rows.has(k)) { adds = true; break; }
        return {
          ranges: [...gone.values()].map(r => [r.start, r.end, true, adds]),
          scopes: [...gone.values()].map(r => r.s).filter(Boolean),
          arrives: adds ? rowArrives : 0,
          insertAt: adds ? a : null,
        };
      }
      const items = list();
      const keys = pure ? null : items.map((item, i) => key(() => item, () => i));
      const keyAt = i => (keys ? keys[i] : key(() => items[i], () => i));
      if (pure && order && items.length === order.length) {
        let i = 0;
        for (; i < items.length; i++) {
          const item = items[i], r = order[i];
          if (r.item.n.v === item) continue;
          if (rowKey(keyAt(i)) !== r.k) break;
          catchUp(() => Link.writeItem(r.item.n, item));
        }
        if (i === items.length) return {};
      }
      const next = new Map(), gone = new Map(rows), seen = new Map();
      let adds = false;
      for (let i = 0; i < items.length; i++) {
        const item = items[i], k = rowKey(keyAt(i), next, seen);
        const r = rows.get(k);
        if (r && !r.s?.gone) {
          gone.delete(k);
          catchUp(() => {
            if (!Object.is(r.item.n.v, item)) Link.writeItem(r.item.n, item);
            if (r.index.n.v !== i) Link.write(r.index.n, i);
          });
        } else {
          adds = true;
        }
        next.set(k, r ?? true);
      }
      return {
        ranges: [...gone.values()].map(r => [r.start, r.end, true, adds]),
        scopes: [...gone.values()].map(r => r.s).filter(Boolean),
        arrives: adds ? rowArrives : 0,
        insertAt: adds ? a : null,
      };
    });
  } catch {
    return { trapped: true };
  }
}

function emptyArrives() {
  return { any: false, anyCurved: false, loaded: false, names: new Set(), curved: new Set() };
}

const emptyInspect = () => ({ old: new Map(), ranges: [], insertAnchors: [], tabAttrs: new Map(), arrives: emptyArrives() });

function loadExtraArrives(arrives, ranges, tabAttrs, scrollIds) {
  if (arrives.loaded || arrives.anyCurved) return;
  arrives.loaded = true;
  for (const sh of Link.waitingShared?.(tabAttrs, r => inRanges(ranges, r)) ?? []) addArrives(arrives, sh);
  for (const sh of Link.listsShared?.(scrollIds) ?? []) addArrives(arrives, sh);
}

const isExcludedRoute = (r, tabAttrs = null) => {
  const read = tabAttrs ? attrReader(tabAttrs) : (el, name) => el?.getAttribute?.(name) ?? null;
  return ['modal', 'popover'].includes(read(r, 'navigationPresentation')) || !!read(r, 'navigationSource');
};
const attrReader = tabAttrs => (el, name) => {
  const m = tabAttrs.get(el);
  return m?.has(name) ? m.get(name) : el?.getAttribute?.(name) ?? null;
};
const readSelector = (el, tabAttrs) => selectorOf(el, attrReader(tabAttrs));
const selectRoute = (list, sel, tabAttrs) => selectIn([list], sel, attrReader(tabAttrs))?.route ?? null;

/** Whether `tabAttrs` switches one of `nav`'s own navigation tabs (`routes.js` `tabsOf`). */
function isNavTabSwitch(nav, tabAttrs) {
  if (!tabAttrs.size) return false;
  for (const tab of navTabsOf(nav)) {
    const attrs = tabAttrs.get(tab);
    if (attrs?.get('aria-selected') === 'true' && tab.getAttribute('aria-selected') !== 'true') return true;
  }
  return false;
}

const computedStyle = el => (typeof getComputedStyle === 'function' && typeof Element === 'function' && el instanceof Element
  ? getComputedStyle(el)
  : null);

/** Whether `el` only reports a hidden/zero style at `t = 0` because removing `[data-exact-route-hidden]`
 * started an authored CSS transition toward the visible resting value. */
function hasRevealTransition(el, prop, targetVal) {
  if (typeof CSSTransition !== 'function' || typeof el.getAnimations !== 'function') return false;
  return el.getAnimations().some(
    a => a instanceof CSSTransition && a.transitionProperty === prop && a.playState === 'running'
      && a.effect?.getKeyframes?.().at(-1)?.[prop] === targetVal,
  );
}

function routeBoxVisible(route) {
  if (!route?.isConnected || route.hidden || route.hasAttribute?.('data-exiting')
    || route.hasAttribute?.('data-exact-route-hidden') || route.style?.display === 'none') return false;
  if (computedStyle(route)?.display === 'none') return false;
  return true;
}

function routeElementVisible(el, route, ancestorCache = null) {
  if (!el?.isConnected || !routeBoxVisible(route)) return false;
  if (typeof el.getBoundingClientRect === 'function') {
    const rect = el.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return false;
  }
  const csRoute = computedStyle(route);
  if (csRoute && Number(csRoute.opacity) < 0.01 && !hasRevealTransition(route, 'opacity', '1')) return false;
  // Evaluate CSS `visibility` on the endpoint itself so a `visibility: visible` child inside an
  // ordinary `visibility: hidden` wrapper remains eligible (CSS 2.2 §11.2), while ancestors still
  // gate display, opacity, and host route masks.
  if (el.style?.visibility === 'hidden') return false;
  const csEl = computedStyle(el);
  if (csEl?.visibility === 'hidden' && !hasRevealTransition(el, 'visibility', 'visible')) return false;
  if (el === route) return true;
  const chain = [];
  let ok = true;
  for (let p = el; p && p !== route; p = p.parentElement) {
    if (ancestorCache?.has(p)) { ok = ancestorCache.get(p); break; }
    chain.push(p);
    if (p.hidden || p.hasAttribute?.('data-exiting') || p.hasAttribute?.('data-exact-route-hidden')
      || p.style?.display === 'none') { ok = false; break; }
    const cs = p === el ? csEl : computedStyle(p);
    if (cs && (cs.display === 'none' || Number(cs.opacity) < 0.01)) { ok = false; break; }
  }
  if (ancestorCache) for (const node of chain) ancestorCache.set(node, ok);
  return ok;
}

function forEachRouteNamed(route, visit) {
  if (!route) return;
  if (route.matches?.(NAME)) visit(route);
  for (const el of route.querySelectorAll?.(NAME) ?? []) visit(el);
}

/** Visible `sharedElement` endpoints in `route`, grouped by name without mutating the DOM. */
function routeNamedBuckets(route) {
  const buckets = new Map();
  if (!routeBoxVisible(route)) return buckets;
  const ancestorCache = new Map();
  forEachRouteNamed(route, el => {
    if (!routeElementVisible(el, route, ancestorCache)) return;
    const name = el.getAttribute('data-shared-element');
    if (name) {
      let list = buckets.get(name);
      if (!list) buckets.set(name, (list = []));
      list.push(el);
    }
  });
  return buckets;
}

/** Unique rendered `sharedElement` endpoints in `route` (LLP 1013.004 D1). */
function uniqueRouteNamed(route) {
  const unique = new Map();
  for (const [name, list] of routeNamedBuckets(route)) if (list.length === 1) unique.set(name, list[0]);
  return unique;
}

/** Raw DOM `[data-shared-element]` sets in `route` (safe to read on covered routes without style probing). */
function rawRouteNamedBuckets(route) {
  const buckets = new Map();
  forEachRouteNamed(route, el => {
    const name = el.getAttribute('data-shared-element');
    if (name) {
      let set = buckets.get(name);
      if (!set) buckets.set(name, (set = new Set()));
      set.add(el);
    }
  });
  return buckets;
}

const routeNamedSet = route => new Set(rawRouteNamedBuckets(route).keys());

/** Inspect queued region effects top-down before `flush()` (without mutating the DOM) to find
 * the exact leaving ranges, leaving `[data-shared-element]` nodes that can pair, and pending
 * navigation/tab attribute updates. */
function inspect(queue, scrollIds) {
  const ranges = [];
  const insertAnchors = [];
  const leavingScopes = new Set();
  const arrives = emptyArrives();
  const raw = new Map();
  const counts = new Map();
  const tabAttrs = new Map();
  const visited = new Set();
  const todo = [];
  let cursor = 0;

  const addRaw = (el, name) => {
    if (name && !raw.has(el)) { raw.set(el, name); counts.set(name, (counts.get(name) ?? 0) + 1); }
  };

  const enqueue = () => {
    for (; cursor < queue.length; cursor++) {
      const n = queue[cursor];
      if (!visited.has(n) && (n.$r || n.$listPlan || n.$sharedProp || n.$scroll || n.$tabAttr)) todo.push(n);
    }
    if (todo.length > 1) todo.sort((a, b) => depthOf(a) - depthOf(b));
  };

  enqueue();
  while (todo.length) {
    const n = todo.shift();
    if (visited.has(n)) continue;
    visited.add(n);
    if (!effectDue(n) || doomed(n, leavingScopes)) continue;
    if (n.$sharedProp) {
      if (Array.isArray(n.$sharedProp)) {
        const [e, f] = n.$sharedProp;
        let v;
        try { v = (Link.untracked ?? (g => g()))(!globalThis.__exactProduction ? () => probe(f) : f); } catch { return emptyInspect(); }
        const prev = e.isConnected ? e.getAttribute('data-shared-element') || null : null;
        const next = v == null ? null : String(v) || null;
        if (prev !== next) {
          if (prev) addRaw(e, prev);
          if (next) addArrives(arrives, [next]);
        }
      } else {
        arrives.any = arrives.anyCurved = true;
      }
      continue;
    }
    if (n.$tabAttr) {
      const [e, name, f] = n.$tabAttr;
      let v;
      try { v = (Link.untracked ?? (g => g()))(!globalThis.__exactProduction ? () => probe(f) : f); } catch { return emptyInspect(); }
      let map = tabAttrs.get(e);
      if (!map) tabAttrs.set(e, (map = new Map()));
      map.set(name, v == null ? null : String(v));
      continue;
    }
    if (n.$scroll) {
      const sh = n.$scroll.$list?.sharedSpec?.();
      if (sh) addArrives(arrives, sh);
      continue;
    }
    let plan;
    if (n.$listPlan) {
      plan = n.$listPlan();
    } else {
      const desc = n.$r();
      if (Array.isArray(desc)) {
        ranges.push([desc[0], desc[1], false, false]);
        arrives.any = arrives.anyCurved = true;
        continue;
      }
      plan = 'arm' in desc ? inspectArm(desc) : 'rows' in desc ? inspectEach(desc) : desc;
    }
    if (plan.trapped) return emptyInspect();
    if (plan.scopes) for (const s of plan.scopes) leavingScopes.add(s);
    if (plan.ranges) for (const r of plan.ranges) ranges.push(r);
    if (plan.insertAt) insertAnchors.push(plan.insertAt);
    if (plan.arrives) addArrives(arrives, plan.arrives);
    if (cursor < queue.length) enqueue();
  }

  // A portal mover placed inside a leaving range is rescued unless its own declaration anchor leaves too.
  const rescued = (el, stop) => {
    for (let p = el; p && p !== stop; p = p.parentNode) {
      if (p.$portal && !inRanges(ranges, p.$portal.anchor)) return true;
    }
    return false;
  };
  const collectSubtree = rootEl => {
    if (!rootEl || rootEl.nodeType !== 1) return;
    if (rootEl.matches(NAME)) addRaw(rootEl, rootEl.getAttribute('data-shared-element'));
    for (const d of rootEl.querySelectorAll(NAME)) {
      if (!rescued(d, rootEl)) addRaw(d, d.getAttribute('data-shared-element'));
    }
  };
  for (const r of ranges) {
    forEachInRange(r, e => {
      if (e.nodeType === 8 && e.$portal) {
        collectSubtree(e.$portal.e);
        return;
      }
      if (e.nodeType !== 1) return;
      if (e.$portal && !inRanges(ranges, e.$portal.anchor)) return;
      collectSubtree(e);
    });
  }
  // Portal declarations nested inside elements of a leaving range also remove their movers.
  if (ranges.length) {
    for (const m of Link.portalMovers?.() ?? []) {
      if (inRanges(ranges, m.anchor)) collectSubtree(m.e);
    }
  }

  const old = new Map();
  if (raw.size) {
    loadExtraArrives(arrives, ranges, tabAttrs, scrollIds);
    for (const [el, name] of raw) {
      if (counts.get(name) !== 1) continue;
      const canPair = curve(el)
        ? arrives.any || arrives.names.has(name)
        : arrives.anyCurved || arrives.curved.has(name);
      if (canPair) old.set(el, name);
    }
  }
  return { old, ranges, insertAnchors, tabAttrs, arrives };
}

const hasSelectorAttr = (el, tabAttrs) => {
  const m = tabAttrs.get(el);
  return !!(m?.has('navigationKey') || m?.has('data-exact-visit'));
};

/** The single-route pop pending on `nav`, or `null` when this commit does not pop its eligible top route. */
function singlePop(nav, was, ranges, tabAttrs) {
  const top = was.at(-1), prev = was.at(-2);
  if (!top || !prev || isExcludedRoute(top, tabAttrs) || was.slice(0, -1).some(r => inRanges(ranges, r))) return null;
  const hasSel = hasSelectorAttr(nav, tabAttrs) || was.some(r => hasSelectorAttr(r, tabAttrs));
  const topRange = findRange(ranges, top);
  const navSel = readSelector(nav, tabAttrs);
  const topStatic = { key: top.getAttribute('navigationKey'), visit: visitOf(top) };
  const popped = hasSel
    ? selectRoute(was, navSel, tabAttrs) === prev
      || (!!topRange && !topRange[3] && navSel.key != null && navSel.key === topStatic.key
        && (navSel.visit == null || topStatic.visit == null || navSel.visit === topStatic.visit))
    : !!topRange && !topRange[3];
  return popped ? { top, prev } : null;
}

/** Collect cross-route `sharedElement` leavers (LLP 1013.004 D1) and declared route exits in one pass per root. */
function collectRoutes(routes, ranges, insertAnchors, tabAttrs, arrives, scrollIds) {
  const routeOld = new Map();
  const exits = new Map();
  if (!ranges.length && !tabAttrs.size) return { routeOld, exits };
  for (const [nav, was] of routes) {
    const top = was.at(-1);
    if (!top || isNavTabSwitch(nav, tabAttrs)) continue;
    let target = null, isPop = false;
    const pop = singlePop(nav, was, ranges, tabAttrs);
    if (pop) {
      if (plays(part(pop.top, 'old'))) exits.set(pop.top, ident());
      if (part(top, 'old') === 'none') continue;
      target = pop.prev;
      isPop = true;
    } else {
      const rawSiblings = siblingRoutesOf(top);
      const hasSel = hasSelectorAttr(nav, tabAttrs) || rawSiblings.some(r => hasSelectorAttr(r, tabAttrs));
      if (!hasSel) continue;
      const nextSel = readSelector(nav, tabAttrs);
      if (nextSel.key == null || was.some(r => inRanges(ranges, r))) continue;
      const parent = viewParent(top);
      const siblings = (rawSiblings.length ? rawSiblings : was).filter(c => !inRanges(ranges, c));
      const chosen = selectRoute(siblings, nextSel, tabAttrs);
      if (chosen && chosen !== top) {
        if (was.includes(chosen) || siblings.indexOf(chosen) !== siblings.indexOf(top) + 1) continue;
        target = chosen;
      } else if (chosen === top) {
        const topSel = readSelector(top, tabAttrs);
        // If `top` matched only as a static unvisited fallback while a due region in `parent`
        // can mount an exact visited sibling, let the push capture and pair after flush.
        const inParent = a => a?.parentNode === parent || parent?.contains?.(a);
        const staticFallback = nextSel.visit != null && topSel.visit == null
          && (ranges.some(([a]) => inParent(a)) || insertAnchors.some(inParent));
        if (!staticFallback) continue;
      }
      if (target && (isExcludedRoute(target, tabAttrs) || part(target, 'new') === 'none')) continue;
    }
    const fromMap = uniqueRouteNamed(top);
    if (!fromMap.size) continue;
    if (isPop) {
      const prevBuckets = rawRouteNamedBuckets(target);
      for (const [name, el] of fromMap) {
        const expectedTo = prevBuckets.get(name) ?? null;
        if (expectedTo) {
          routeOld.set(el, { name, route: top, isPop: true, expectedTo });
        } else {
          loadExtraArrives(arrives, ranges, tabAttrs, scrollIds);
          if (arrives.any || arrives.names.has(name)) {
            routeOld.set(el, { name, route: top, isPop: true, expectedTo: null });
          }
        }
      }
    } else {
      const targetNames = target ? routeNamedSet(target) : null;
      loadExtraArrives(arrives, ranges, tabAttrs, scrollIds);
      for (const [name, el] of fromMap) {
        if (targetNames?.has(name) || arrives.any || arrives.names.has(name)) {
          routeOld.set(el, { name, route: top, isPop: false, expectedTo: null });
        }
      }
    }
    // A portal mover living inside the leaving route can teleport to an unannotated target slot on the arriving route.
    for (const m of Link.portalMovers?.() ?? []) {
      const mover = m.e;
      if (!mover?.isConnected || !top.contains?.(mover)) continue;
      const include = n => {
        const name = n.getAttribute('data-shared-element');
        if (name && fromMap.get(name) === n && !routeOld.has(n)) routeOld.set(n, { name, route: top, isPop, expectedTo: null });
      };
      if (mover.matches?.(NAME)) include(mover);
      for (const d of mover.querySelectorAll?.(NAME) ?? []) include(d);
    }
  }
  return { routeOld, exits };
}

/** A `-exact-layout-transition` as the group's duration, delay and timing
 * function. The row is carried as the host writes it: times in
 * milliseconds without a unit (`300 0 ease`), or with one as authored, its
 * words in any ASCII case (motion/src/word.rs). */
export function curve(el) {
  const text = el?.style.getPropertyValue('--exact-layout-transition').trim().replace(/[A-Z]+/g, c => c.toLowerCase());
  if (!text || text === 'none') return null;
  const decl = text.split(/,(?![^(]*\))/).pop().trim(); // the last declaration; an easing's commas are inside it
  const times = [];
  let timing = 'ease';
  for (const t of decl.match(/(?:cubic-bezier|steps|linear)\([^)]*\)|\S+/g) ?? []) {
    const ms = /^(-?[\d.]+)(ms|s)?$/.exec(t);
    if (ms) { times.push(+ms[1] * (ms[2] === 's' ? 1000 : 1)); continue; }
    if (t !== 'all') timing = t;
  }
  return times[0] > 0 ? { duration: times[0], delay: times[1] ?? 0, timing } : null;
}

function ident() { return `exact-se-${++serial}`; }

const PARTS = { new: '--exact-view-transition-new', old: '--exact-view-transition-old' };
/** A route's entrance or exit (LLP 1013.001 D1): its `animation` as CSS, `none` (the author's cut), or '' when it
 * declares none. */
const part = (route, which) => route.style.getPropertyValue(PARTS[which]).trim();
const plays = css => css !== '' && css !== 'none';

/** The eligible route changes between two `shownStacks` (LLP 1013.001 D2): at each root, one route pushed onto the
 * selected stack or popped off it, never a sheet's or a zoom's. A tab switch or a swap changes the stack otherwise. */
function routeChanges(before, after) {
  const out = [];
  for (const [nav, was] of before) {
    const now = after.get(nav) ?? [];
    let change = null;
    if (was.length && now.length === was.length + 1 && was.every((r, i) => now[i] === r)) change = { owner: now.at(-1), beneath: was.at(-1), which: 'new' };
    else if (now.length && was.length === now.length + 1 && now.every((r, i) => was[i] === r)) change = { owner: was.at(-1), beneath: now.at(-1), which: 'old' };
    if (!change || isExcludedRoute(change.owner)) continue;
    out.push({ ...change, css: part(change.owner, change.which) });
  }
  return out;
}

/** Holds `inflight.n` and `exact.viewTransition()` until both `t.ready` settles and the deferred tails have run. */
function defer(tails, inflight, run, isFade = false, initialAfter = []) {
  const ownPending = (pending = Object.assign(tails, { after: [...initialAfter], isFade, draining: false, handoff: null }));
  let drained = false, readyDone = false, held = true, superseded = false, resolveDrain, resolveHandoff;
  const drainedPromise = new Promise(r => { resolveDrain = r; });
  const handoffPromise = new Promise(r => { resolveHandoff = r; });
  const releaseInflight = () => {
    if (held && drained && readyDone) {
      held = false;
      inflight.n--;
    }
  };
  inflight.n++;
  const drain = () => {
    if (pending !== ownPending || drained) return;
    ownPending.draining = true;
    const list = ownPending;
    let firstErr, threw = false, idx = 0;
    const fail = err => { if (!threw) { firstErr = err; threw = true; } else console.error(err); };
    try {
      // Keep `pending === list` while draining so reentrant cuts queue at the back
      // in FIFO order instead of overtaking already-queued tails, while a reentrant
      // fade promotion moves `pending` off `list` and carries remaining tails forward.
      while (list.length) {
        const item = list.shift();
        try {
          run(item, idx++);
        } catch (err) {
          fail(err);
        }
        if (pending !== list) break;
      }
    } finally {
      if (pending === list) pending = null;
      try {
        for (const f of list) if (!f.ran) { try { f.release(); } catch (err) { fail(err); } }
        for (const f of list.after) { try { f(); } catch (err) { fail(err); } }
      } finally {
        drained = true;
        resolveDrain();
        releaseInflight();
      }
    }
    if (threw) throw firstErr;
  };
  const onHandoff = cleanup => {
    ownPending.handoff = () => {
      superseded = true;
      try { cleanup(); } catch (err) { console.error(err); }
      drained = true;
      resolveDrain();
      resolveHandoff();
      readyDone = true;
      releaseInflight();
    };
  };
  const settleReady = (t, after) => {
    let ownReady;
    const ready = (ownReady = Promise.race([t.ready, handoffPromise])
      .then(() => {
        for (const f of after ?? []) {
          if (superseded || Link.poisoned?.()) break;
          try { f(); } catch (err) { console.error(err); }
        }
      }, () => {})
      .then(() => drainedPromise)
      .finally(() => { readyDone = true; releaseInflight(); })
      .then(() => (latestReady !== ownReady ? latestReady : undefined)));
    latestReady = ready;
    (globalThis.exact ??= {}).viewTransition = () => latestReady;
  };
  const abort = () => { try { drain(); } finally { readyDone = true; releaseInflight(); } };
  ownPending.finishNow = abort;
  const fallback = () => { try { drain(); } catch (e) { console.error(e); } };
  return { drain, onHandoff, settleReady, abort, fallback, pending: ownPending };
}

/** A DOM default can only be canceled during dispatch. Publish the waiting tree without its animation. */
function finishPending() {
  const tree = pending;
  if (!tree?.finishNow || tree.draining) return false;
  stopActive();
  tree.finishNow();
  return true;
}

let Runtime;
export function installContinuations(runtime) {
  Runtime = runtime;
}

const INPUT_LIMIT = 4096;
const heldInputs = [];
let drainingInputs = false, drainScheduled = false;
export let replayCutoff = null;

export function forgetInputs() {
  for (const item of heldInputs.splice(0)) {
    Runtime.inflight.n--;
    item.pressed?.release();
  }
}
export function wakeInputs() {
  if (!heldInputs.length || drainScheduled || drainingInputs || Link.poisoned() || Link.mutationHeld?.(heldInputs[0].to)) return;
  drainScheduled = true;
  queueMicrotask(() => {
    drainScheduled = false;
    drainInputs(false);
  });
}
function readyInput(to, advance, synchronous) {
  for (let steps = 0; steps < INPUT_LIMIT && !Link.poisoned(); steps++) {
    advance();
    if (Link.poisoned()) return false;
    if (!Link.mutationHeld?.(to)) return true;
    if (!synchronous || !finishPending()) return false;
  }
  return false;
}
function drainInputs(synchronous) {
  if (!heldInputs.length) return true;
  if (drainingInputs || Runtime.busy()) return false;
  drainingInputs = true;
  try {
    // Work due for an older input cannot cancel the event that caused this drain.
    Runtime.withoutEvent(() => {
      for (let steps = 0; steps < INPUT_LIMIT && heldInputs.length && !Link.poisoned(); steps++) {
        const item = heldInputs[0];
        const { to, advance, deliver, after, pressed } = item;
        if (!readyInput(to, advance, synchronous) || heldInputs[0] !== item) break;
        heldInputs.shift();
        Runtime.inflight.n--;
        replayCutoff = to;
        try {
          within(pressed, () => {
            const result = deliver(true);
            after?.(result);
          });
        } finally {
          replayCutoff = null;
        }
      }
    });
  } finally {
    drainingInputs = false;
    wakeInputs();
  }
  return !heldInputs.length && !Link.poisoned();
}

/** A cancellable handler needs its DOM dispatch; older inputs must finish first. */
export function dispatchInput(to, synchronous, advance, deliver, after) {
  if (Link.poisoned()) return deliver(false);
  const nested = replayCutoff != null;
  if (synchronous) {
    if ((nested || drainInputs(true)) && readyInput(to, advance, true)) return deliver(false);
    if (!Link.poisoned()) Runtime.say('refused input: a mutation awaits a deferred tree update');
    return false;
  }
  if ((nested || !heldInputs.length) && readyInput(to, advance, false)) return deliver(false);
  if (Link.poisoned()) return false;
  if (heldInputs.length >= INPUT_LIMIT) {
    Runtime.say('refused input: held input queue is full (4096)');
    return false;
  }
  heldInputs.push({ to, advance, deliver, after, pressed: hold() });
  Runtime.inflight.n++;
  wakeInputs();
  return Runtime.deferred;
}

/** Whether `owner` is still the visible active top route of a shown stack under `root`. */
function stillTop(root, owner) {
  if (!root || !owner.isConnected) return false;
  for (let el = owner; el && el !== root; el = el.parentElement) {
    if (el.hidden || el.getAttribute?.('aria-hidden') === 'true'
      || el.style?.visibility === 'hidden' || el.style?.display === 'none') return false;
  }
  for (const stack of shownStacks(root).values()) if (stack.at(-1) === owner) return true;
  return false;
}

/** Hold `pending` as a temporary staging queue while `run()` executes (e.g. `stopActive()` or `handoff()`),
 * preserving FIFO order for any reentrant commits and returning `null` if a reentrant fade took ownership. */
function staged(tails, initialAfter, isFade, run, captureQueues = false) {
  const box = [...tails];
  box.after = [...initialAfter];
  box.isFade = isFade;
  if (captureQueues) {
    box.reenteredQueues = [];
    box.reenteredScrollIds = [];
  }
  pending = box;
  run();
  if (pending !== box) return null;
  const out = {
    tails: box.splice(0),
    after: box.after.splice(0),
    queues: box.reenteredQueues ?? [],
    scrollIds: box.reenteredScrollIds ?? [],
  };
  pending = null;
  return out;
}

/** After a commit's flush that needed no transition: a push whose route declares its entrance plays it, in a
 * transition started now. */
function entrance(before, root, inflight, after) {
  if (pending || Link.poisoned?.() || isReducedMotion()) return;
  const change = routeChanges(before, shownStacks(root)).find(c => c.which === 'new' && plays(c.css));
  if (!change) return;
  stopActive();
  if (pending || Link.poisoned?.() || !stillTop(root, change.owner)) return;
  const myId = ++transitionId;
  const id = ident(), { owner } = change;
  const release = holdRoutes(change.beneath, owner);
  // Route projection can synchronously dispatch blur and reenter the runtime (including a tab cut).
  if (transitionId !== myId || pending || Link.poisoned?.() || !stillTop(root, owner)) {
    try { release(); } catch (err) { console.error(err); }
    return;
  }
  let released = false, entered = false;
  const undo = () => {
    if (owner.style.viewTransitionName === id) owner.style.viewTransitionName = '';
    if (!released) { released = true; try { release(); } catch (err) { console.error(err); } }
    if (style && transitionId === myId && !active) style.textContent = '';
  };
  style ??= document.head.appendChild(document.createElement('style'));
  style.textContent = `:root{view-transition-name:none}::view-transition-new(${id}){animation:${change.css}}`;
  const d = defer([], inflight, f => f());
  d.pending.capturedOld = new Set();
  d.pending.capturedRouteOld = new Map();
  d.pending.capturedExits = new Set();
  d.pending.scrollIds = [];
  const rec = { t: null, stop: undo, routes: [owner], stacks: shownStacks(root), isRoute: true, isFade: false };
  active = rec;
  d.onHandoff(() => {
    clearActive(rec);
    undo();
    try { rec.t?.skipTransition(); } catch {}
  });
  let t;
  try {
    t = document.startViewTransition(() => {
      d.drain();
      if (transitionId !== myId || Link.poisoned?.() || !stillTop(root, owner)) { undo(); return; }
      owner.style.viewTransitionName = id;
      entered = true;
    });
  } catch {
    clearActive(rec);
    undo();
    d.abort();
    return;
  }
  rec.t = t;
  if (active !== rec) { try { t.skipTransition(); } catch {} }
  const clean = () => {
    clearActive(rec);
    undo();
    d.fallback();
  };
  d.settleReady(t, after);
  t.updateCallbackDone.then(() => { if (!entered) t.skipTransition(); }, d.fallback);
  t.finished.then(clean, clean);
}

/** `startViewTransition()` (LLP 1013.003): the commit's tree update `runs` inside a transition of the whole page, the
 * root's own cross-fade as the browser plays it; its pushes and pops play nothing of their own. */
function crossFade(runs, inflight, after, initialAfter = []) {
  const list = Array.isArray(runs) ? runs : [runs];
  const held = staged(list, initialAfter, true, stopActive);
  if (!held) return true;
  const root = document.getElementById('exact-root');
  const stacks = root ? shownStacks(root) : new Map();
  const d = defer(held.tails, inflight, f => f(), true, held.after);
  const rec = { t: null, stop: null, routes: [], stacks, isRoute: false, isFade: true };
  active = rec;
  let t;
  try {
    t = document.startViewTransition(() => {
      d.drain();
      const nowStacks = root ? shownStacks(root) : new Map();
      rec.stacks = nowStacks;
      if (stacksDiffer(stacks, nowStacks)) rec.isRoute = true;
    });
  } catch {
    clearActive(rec);
    d.abort();
    return true;
  }
  rec.t = t;
  if (active !== rec) { try { t.skipTransition(); } catch {} }
  d.settleReady(t, after);
  const clean = () => { clearActive(rec); d.fallback(); };
  t.updateCallbackDone.then(null, d.fallback);
  t.finished.then(clean, clean);
  return true;
}

/** Innermost shown top route enclosing `el`, optionally falling back to DOM `[navigationKey]` for routes not yet projected. */
function topRouteOf(stacks, el, fallbackClosest = false) {
  let best = null;
  for (const was of stacks.values()) {
    const top = was.at(-1);
    if (top && (el === top || top.contains?.(el))) {
      if (!best || best.contains?.(top)) best = top;
    }
  }
  return best ?? (fallbackClosest ? el?.closest?.('[navigationKey]:not([navigationBack])') ?? null : null);
}

/** Innermost navigation tab panel enclosing `el`, if any. */
function panelOf(panels, el) {
  let best = null;
  for (const p of panels) {
    if (el === p || p.contains?.(el)) {
      if (!best || best.contains?.(p)) best = p;
    }
  }
  return best;
}

/** Merge departing shared elements and exits from commits that reentered during `stopActive()` or `handoff()`. */
function absorbReentered(held, root, fallbackRoutes, old, routeOld, exits, scrollIds) {
  if (!held.queues.length) return scrollIds;
  const allScrollIds = held.scrollIds.length ? [...scrollIds, ...held.scrollIds] : scrollIds;
  // Re-read live stacks so routes released by `stopActive()` or `handoff()` match the DOM being inspected.
  const liveRoutes = root ? shownStacks(root) : fallbackRoutes;
  const extra = inspect(held.queues.flat(), allScrollIds);
  const extraRoutes = collectRoutes(liveRoutes, extra.ranges, extra.insertAnchors, extra.tabAttrs, extra.arrives, allScrollIds);
  for (const [el, name] of extra.old) if (!old.has(el)) old.set(el, name);
  for (const [el, info] of extraRoutes.routeOld) if (!routeOld.has(el)) routeOld.set(el, info);
  for (const [el, id] of extraRoutes.exits) if (!exits.has(el)) exits.set(el, id);
  return allScrollIds;
}

function startShared(tails, old, routeOld, exits, root, routes, inflight, after, initialAfter = [], scrollIds = []) {
  // Stage `pending` while ending any active transition so reentrant commits from `holdRoutes` release
  // queue in FIFO order (or promote cleanly to a fade) instead of flushing early or leaking `inflight.n`.
  const held = staged(tails, initialAfter, false, stopActive, true);
  if (!held) return true;
  const allScrollIds = absorbReentered(held, root, routes, old, routeOld, exits, scrollIds);
  const before = new Map([...document.querySelectorAll(NAME)].map(e => [e, e.getAttribute('data-shared-element')])); // an arriver did not already hold this name
  const allPanels = stacks => root
    ? [...new Set([...stacks.keys(), ...(navigationRoots?.(root) ?? [])].flatMap(nav => panelsOf?.(nav) ?? []))]
    : [];
  const oldPanels = allPanels(routes);
  const oldRouteOf = new Map();
  const oldPanelOf = new Map();
  for (const el of old.keys()) {
    const r = topRouteOf(routes, el, true);
    if (r) oldRouteOf.set(el, r);
    const p = panelOf(oldPanels, el);
    if (p) oldPanelOf.set(el, p);
  }
  const myId = ++transitionId;
  // Every candidate is captured under its own name; which ones left, and
  // whether a name left once and arrived once, is known after the flush.
  const ids = new Map(), curves = new Map(); // element → ident, its curve
  const captureEl = el => {
    if (ids.has(el)) return ids.get(el);
    const id = ident();
    ids.set(el, id);
    curves.set(el, curve(el));
    el.style.viewTransitionName = id;
    return id;
  };
  for (const el of old.keys()) captureEl(el);
  for (const el of routeOld.keys()) captureEl(el);
  // Reuse the captured name when a popped route root also carries `sharedElement`.
  for (const [el, id] of exits) {
    if (ids.has(el)) exits.set(el, ids.get(el));
    else el.style.viewTransitionName = id;
  }
  // Its own names only: a transition skipped by the next must not clear the
  // names the next just gave.
  const own = new Set([...ids.values(), ...exits.values()]);
  // Only the pairs move: the root and unpaired leavers are not shown.
  style ??= document.head.appendChild(document.createElement('style'));
  style.textContent = ':root{view-transition-name:none}';
  let paired = false, routed = false, result = true;
  const d = defer(held.tails, inflight, (f, i) => {
    const r = f();
    if (i === 0) result = r;
  }, false, held.after);
  d.pending.capturedOld = new Set(old.keys());
  d.pending.capturedRouteOld = new Map(routeOld);
  d.pending.capturedExits = new Set(exits.keys());
  d.pending.scrollIds = [...allScrollIds];
  const rules = [], named = [...new Set([...ids.keys(), ...exits.keys()])], visRestores = [], releases = [];
  const undoNames = () => {
    for (const el of named) if (own.has(el.style.viewTransitionName)) el.style.viewTransitionName = '';
    for (const restore of visRestores.splice(0)) { try { restore(); } catch (err) { console.error(err); } }
    for (const release of releases.splice(0)) { try { release(); } catch (err) { console.error(err); } }
    if (style && transitionId === myId && !active) style.textContent = '';
  };
  const rec = { t: null, stop: undoNames, routes: [], stacks: routes, isRoute: !!(routeOld.size || exits.size), isFade: false };
  active = rec;
  d.onHandoff(() => {
    clearActive(rec);
    undoNames();
    try { rec.t?.skipTransition(); } catch {}
  });
  let t;
  try {
    t = document.startViewTransition(() => {
    d.drain();
    // A tail (or queued fade handoff) may have started a newer transition or poisoned
    // the runner while draining; do not overwrite its stylesheet, names, or route holds.
    if (transitionId !== myId || Link.poisoned?.()) { undoNames(); return; }
    const nowStacks = root ? shownStacks(root) : new Map();
    const changes = root ? routeChanges(routes, nowStacks) : [];
    const poppedRoutes = new Set(changes.filter(c => c.which === 'old').map(c => c.owner));
    const clearOld = [], applyPairs = [], targets = [];
    const pairedOld = new Set(), claimedTo = new Map(), routePairedNames = new Set();
    const recordPair = (el, to, id, ghost, cCurve, { hideInVisible = false, zTop = false } = {}) => {
      pairedOld.add(el);
      claimedTo.set(to, id);
      clearOld.push(() => {
        if (el === to) return;
        if (ghost === el) el.remove();
        else if (ghost) {
          el.style.viewTransitionName = '';
          el.style.visibility = 'hidden';
        } else if (el.isConnected) {
          el.style.viewTransitionName = '';
          if (hideInVisible) {
            ensureHostStyle();
            el.setAttribute?.('data-exact-flight-hidden', '');
            visRestores.push(() => { el.removeAttribute?.('data-exact-flight-hidden'); });
          }
        }
      });
      applyPairs.push(() => {
        to.style.viewTransitionName = id;
        if (!named.includes(to)) named.push(to);
        to.scrollIntoView?.({ block: 'nearest', inline: 'nearest', behavior: 'instant' });
      });
      rules.push(`::view-transition-group(${id}),::view-transition-old(${id}),::view-transition-new(${id}){animation-duration:${cCurve.duration}ms;animation-delay:${cCurve.delay}ms;animation-timing-function:${cCurve.timing}}${zTop ? `::view-transition-group(${id}){z-index:1}` : ''}`);
      paired = true;
    };
    const heldBeneath = new Set(
      changes.filter(c => c.which === 'new' && plays(c.css) && stillTop(root, c.owner)).map(c => c.beneath),
    );
    // Cross-route shared elements (LLP 1013.004 D1): each name held once by the
    // leaving route and once by the arriving route flies across the push or pop,
    // taking precedence over any in-commit handoff of the same name.
    for (const c of changes) {
      if (c.css === 'none') continue;
      const leaving = c.which === 'new' ? c.beneath : c.owner;
      const arriving = c.which === 'new' ? c.owner : c.beneath;
      if (!stillTop(root, arriving)) continue;
      const toBuckets = routeNamedBuckets(arriving);
      const leavingVisible = heldBeneath.has(leaving) || (leaving.isConnected && !leaving.hasAttribute?.('data-exact-route-hidden'));
      for (const [el, info] of routeOld) {
        if (info.route !== leaving || pairedOld.has(el)) continue;
        const candidates = toBuckets.get(info.name) ?? [];
        let to = null;
        if (info.isPop && info.expectedTo) {
          const existing = candidates.filter(e => info.expectedTo.has(e));
          if (existing.length === 1) to = existing[0];
          else if (existing.length === 0 && candidates.length === 1) to = candidates[0];
        } else if (candidates.length === 1) {
          to = candidates[0];
        }
        if (!to || claimedTo.has(to)) continue;
        const id = ids.get(el);
        const cCurve = curve(to) ?? curves.get(el) ?? DEFAULT_ROUTE_FLIGHT;
        routePairedNames.add(info.name);
        targets.push(arriving);
        const ghost = el.isConnected ? el.closest?.('[data-exiting]') : null;
        recordPair(el, to, id, ghost, cCurve, { hideInVisible: leavingVisible && el !== leaving, zTop: true });
      }
    }
    // In-commit handoffs: leavers that left their region or list pair with newly arrived holders,
    // never crossing an excluded presentation (sheet/zoom, including replace or chrome outside routes),
    // retargeting a held pop, or duplicating a route-paired name.
    const gone = new Map();
    for (const [el, name] of old) {
      if (pairedOld.has(el)) continue;
      const routeInfo = routeOld.get(el);
      if (routeInfo?.expectedTo && poppedRoutes.has(routeInfo.route)) {
        if (!exits.has(el)) {
          clearOld.push(() => { if (el.isConnected) el.style.viewTransitionName = ''; });
          rules.push(`::view-transition-group(${ids.get(el)}){display:none}`);
        }
        continue;
      }
      const ghost = el.isConnected ? el.closest('[data-exiting]') : null;
      if (el.isConnected && !ghost && el.getAttribute('data-shared-element') === name) { rules.push(`::view-transition-group(${ids.get(el)}),::view-transition-old(${ids.get(el)}),::view-transition-new(${ids.get(el)}){animation:none}`); continue; }
      gone.set(name, [...(gone.get(name) ?? []), [el, ghost]]);
    }
    const nowPanels = [...new Set([...oldPanels, ...allPanels(nowStacks)])];
    for (const [name, left] of gone) {
      const arrivers = routePairedNames.has(name)
        ? []
        : [...document.querySelectorAll(`[data-shared-element="${CSS.escape(name)}"]`)].filter(e => before.get(e) !== name && !claimedTo.has(e));
      const [el, ghost] = left[0];
      const candidate = left.length === 1 && arrivers.length === 1 ? arrivers[0] : null;
      const fromRoute = oldRouteOf.get(el) ?? null;
      const toRoute = candidate ? topRouteOf(nowStacks, candidate, true) : null;
      const crossesExcluded = candidate && fromRoute !== toRoute
        && ((fromRoute && isExcludedRoute(fromRoute)) || (toRoute && isExcludedRoute(toRoute)));
      const fromPanel = oldPanelOf.get(el) ?? null;
      const toPanel = candidate ? panelOf(nowPanels, candidate) : null;
      const crossesTabPanel = !!(fromPanel && toPanel && fromPanel !== toPanel
        && !fromPanel.contains?.(toPanel) && !toPanel.contains?.(fromPanel));
      const to = crossesExcluded || crossesTabPanel ? null : candidate;
      const c = to && (curve(to) ?? curves.get(el));
      if (!c) {
        for (const [e, g] of left) {
          if (exits.has(e)) continue;
          if (e.isConnected && !g) e.style.viewTransitionName = '';
          rules.push(`::view-transition-group(${ids.get(e)}){display:none}`);
        }
        continue;
      }
      if (toRoute && stillTop(root, toRoute)) targets.push(toRoute);
      recordPair(el, to, ids.get(el), ghost, c);
    }
    for (const el of routeOld.keys()) {
      if (pairedOld.has(el) || old.has(el) || exits.has(el)) continue;
      clearOld.push(() => { if (el.isConnected) el.style.viewTransitionName = ''; });
      rules.push(`::view-transition-group(${ids.get(el)}){display:none}`);
    }
    for (const [el, id] of exits) {
      // A popped route is in the old state alone, and plays its exit there.
      const popped = changes.find(c => c.which === 'old' && c.owner === el);
      if (el.isConnected && !pairedOld.has(el)) el.style.viewTransitionName = '';
      if (popped && plays(popped.css)) {
        rules.push(`::view-transition-old(${id}){animation:${popped.css}}`);
        targets.push(popped.beneath);
        routed = true;
      } else if (!pairedOld.has(el)) {
        rules.push(`::view-transition-group(${id}){display:none}`);
      }
    }
    for (const c of changes.filter(c => c.which === 'new' && plays(c.css) && stillTop(root, c.owner))) {
      const existingId = claimedTo.get(c.owner);
      const id = existingId ?? ident();
      if (!existingId) {
        c.owner.style.viewTransitionName = id;
        named.push(c.owner);
        own.add(id);
      }
      releases.push(holdRoutes(c.beneath, c.owner));
      // Route projection can synchronously dispatch blur and switch tabs or start a newer transition.
      if (transitionId !== myId || Link.poisoned?.() || !stillTop(root, c.owner)) { paired = routed = false; undoNames(); return; }
      rules.push(`::view-transition-new(${id}){animation:${c.css}}`);
      targets.push(c.owner);
      routed = true;
    }
    if (transitionId !== myId || Link.poisoned?.()) { paired = routed = false; undoNames(); return; }
    // Clear all connected leavers before assigning any arriver name so two connected elements swapping names ([a, b] -> [b, a]) keep both.
    for (const clear of clearOld) clear();
    for (const applyPair of applyPairs) applyPair();
    rec.routes = targets;
    rec.stacks = nowStacks;
    if (targets.length) rec.isRoute = true;
    style.textContent = `:root{view-transition-name:none}${rules.join('')}`;
    });
  } catch {
    clearActive(rec);
    undoNames();
    d.abort();
    return result;
  }
  rec.t = t;
  if (active !== rec) { try { t.skipTransition(); } catch {} }
  const clean = () => {
    clearActive(rec);
    undoNames();
    d.fallback();
  };
  t.updateCallbackDone.then(() => { if (!paired && !routed && active === rec) stopActive(); }, d.fallback);
  // Its animations exist once it is ready: what runs after a commit's tree
  // (the agent's clock registers and seeks them) runs again then. The agent
  // waits for that before it moves the clock (agent.js).
  d.settleReady(t, after);
  t.finished.then(clean, clean);
  return result;
}

/** Run a commit's tree update `tail`, inside a view transition when its
 * flush may hand a name on. Returns what `tail` returns, or true when it
 * waits for the browser. */
export function commit(tail, queue, inflight, after, fade, scrollIds = []) {
  // A deferred tree update keeps the press that caused it (focus.js), so a field it mounts may still
  // take the focus from the pressed control.
  // A tool call waits for its commit's deferred update, whose commands are the call's (calls.js).
  const deferred = () => {
    const held = hold(), call = { id: Link.Invocation.id }, run = () => { run.ran = true; Link.Invocation.pending.delete(call); return within(held, tail); };
    Link.Invocation.pending.add(call);
    run.release = () => { Link.Invocation.pending.delete(call); held?.release(); tail.unrun?.(); };
    return run;
  };
  if (pending) {
    if (isReducedMotion()) {
      pending.push(deferred());
      if (!pending.draining) drainPendingAll();
      return true;
    }
    if (fade && !pending.isFade) {
      // Promote an unrun non-fade transition (whose `:root` was excluded from its old snapshot)
      // into a whole-page cross-fade carrying every waiting tail and afterCommit hook.
      const next = deferred();
      const oldPending = pending;
      const oldTails = oldPending.splice(0);
      const oldAfter = oldPending.after.splice(0);
      const held = staged([...oldTails, next], oldAfter, true, () => oldPending.handoff?.());
      return held ? crossFade(held.tails, inflight, after, held.after) : true;
    }
    if (!fade && !pending.isFade && !pending.draining && pending.capturedOld && (queue.length || scrollIds.length)) {
      // A second commit arriving before the pending transition flushes may remove additional
      // shared elements or routes that were not captured in the first old-state snapshot.
      const allScrollIds = [...(pending.scrollIds ?? []), ...scrollIds];
      const root = document.getElementById('exact-root');
      const routes = root ? shownStacks(root) : new Map();
      const { old, ranges, insertAnchors, tabAttrs, arrives } = inspect(queue, allScrollIds);
      const { routeOld, exits } = collectRoutes(routes, ranges, insertAnchors, tabAttrs, arrives, allScrollIds);
      const prevRouteOld = pending.capturedRouteOld ?? new Map();
      const hasNew =
        [...old.keys()].some(el => !pending.capturedOld.has(el)) ||
        [...routeOld.keys()].some(el => !prevRouteOld.has(el)) ||
        [...exits.keys()].some(el => !pending.capturedExits.has(el));
      if (hasNew) {
        const mergedRouteOld = new Map([...prevRouteOld, ...routeOld]);
        const next = deferred();
        const oldPending = pending;
        const held = staged([...oldPending.splice(0), next], oldPending.after.splice(0), false, () => oldPending.handoff?.(), true);
        if (!held) return true;
        const mergedScrollIds = absorbReentered(held, root, routes, old, mergedRouteOld, exits, allScrollIds);
        return startShared(held.tails, old, mergedRouteOld, exits, root, routes, inflight, after, held.after, mergedScrollIds);
      }
      if (scrollIds.length) pending.scrollIds = allScrollIds;
    }
    if (pending.reenteredQueues && (queue.length || scrollIds.length)) {
      pending.reenteredQueues.push(queue);
      if (scrollIds.length) pending.reenteredScrollIds.push(...scrollIds);
    }
    pending.push(deferred());
    return true;
  }
  // Under reduce motion every change cuts (LLP 1013.000 D7, LLP 1013.001 D6).
  if (isReducedMotion()) {
    if (active) stopActive();
    return tail();
  }
  if (fade) return crossFade(deferred(), inflight, after);
  const root = document.getElementById('exact-root');
  const routes = root ? shownStacks(root) : new Map();
  const { old, ranges, insertAnchors, tabAttrs, arrives } = inspect(queue, scrollIds);
  const { routeOld, exits } = collectRoutes(routes, ranges, insertAnchors, tabAttrs, arrives, scrollIds);
  if (!old.size && !routeOld.size && !exits.size) {
    const prevActive = active;
    const result = tail();
    if (active && active === prevActive) cut(false);
    if (root && !pending) entrance(routes, root, inflight, after);
    return result;
  }
  return startShared([deferred()], old, routeOld, exits, root, routes, inflight, after, [], scrollIds);
}
