// When a commit's new top takes the browser entry of the visit shown rather than pushing one (routes.js `commit`): a
// detail giving way to the next beside its list (LLP 1127), as a web page swaps a split's detail with `replaceState`,
// so history keeps no entry of the visit replaced and ends as the router's stack does. Everything else pushes, as a
// commit did before: what the commit's `visits`, `roots` and `tab` cannot vouch for, a tab switch (a history entry of
// its own on the web, LLP 1038 D12), entries ahead (only a push drops them), and entries or frames this page did not
// write or cannot see.

/** Where `op`'s top stands, which a stamp records: its tab, by name, and the visits beneath it there, none at a root. */
export function placeOf({ top, visits, roots, tab }, stamp = false) {
  const at = visits?.findIndex(([id]) => id === top) ?? -1;
  const root = at < 0 || !roots ? -1 : visits.findLastIndex(([id], i) => i <= at && roots.includes(id));
  if (root < 0) return {};
  if (root === at) return { tab, beneath: undefined };
  const stack = visits.slice(root, at);
  const place = { tab, beneath: stack.map(([id]) => id).join() };
  // Forward can skip several entries. Record the whole location of each visit it may need to recreate.
  if (stamp) place.under = stack.map(([, location]) => location);
  return place;
}

/** Whether `entry`'s stamp places its visit elsewhere than `op` does: a restored router can mint its id again there. */
export function misplaced(entry, op) {
  const place = placeOf(op);
  return entry.tab !== place.tab || entry.beneath !== place.beneath;
}

/**
 * Whether `op`'s top takes the entry at `cursor` of `written`, this page's mirror of its session history (`nid`, the
 * entry as written: the browser's id for it, or "memory"). `memory`: writes go to memory alone. `traversing`: a
 * traversal the agent asked for has not settled. `canonicalOf`: the router's canonical form of a location.
 */
export function replaces(op, { written, cursor, memory, traversing }, canonicalOf) {
  const place = placeOf(op), shown = written[cursor], beneath = written[cursor - 1];
  // A new visit (none the router held before this change, none an entry holds) directly on its tab's root, as a split's
  // detail stands beside its list, which the route table resolves to that root, at its address and in its tab, and
  // itself (`chain`), so a step back to its address rebuilds the same stack (deeper, an app's own link handler or a
  // nested route can rebuild another); on the root the shown one stood on when its entry was written, whose entry
  // beneath is of that tab too
  if (place.beneath === undefined || place.beneath.includes(",") || op.chain?.length !== 2) return false;
  if (op.held?.has(String(op.top)) !== false || !shown || !beneath) return false;
  if (Object.values(written).some((e) => e.id === op.top)) return false;
  if (shown.tab !== place.tab || beneath.tab !== place.tab || shown.beneath !== place.beneath) return false;
  // The shown visit gone, and the entry beneath its parent's, at that visit's address; the top at an address no visit
  // beneath it in its tab has, which a step back to it would otherwise find there (the router's `go`)
  const visits = op.visits, at = visits.findIndex(([id]) => id === op.top), [parent, location] = visits[at - 1];
  const address = location.split("#", 1)[0];
  if (visits.some(([id]) => id === shown.id) || parent !== beneath.id) return false;
  if (canonicalOf(beneath.url.split("#")[0]) !== address || op.chain[0][0] !== address || op.chain[0][1] !== place.tab) return false;
  if (address === visits[at][1].split("#", 1)[0]) return false;
  // No entry ahead, which only a push drops: this page's, or one the browser lists (a reload left it)
  const index = memory ? null : globalThis.navigation?.currentEntry?.index ?? null;
  const listed = index === null ? null : globalThis.navigation.entries();
  if (Object.keys(written).some((k) => Number(k) > cursor) || listed && index < listed.length - 1) return false;
  // No frame, whose steps share the session history unlisted, and no traversal in flight
  if (globalThis.top !== globalThis || window.length || document.querySelector("iframe")) return false;
  if (globalThis.navigation?.transition || traversing) return false;
  // Only the entries this page wrote, as the browser lists them (another module's would be overwritten)
  if (memory) return shown.nid !== undefined && beneath.nid !== undefined;
  return listed !== null && listed[index]?.id === (shown.nid ?? NaN) && listed[index - 1]?.id === (beneath.nid ?? NaN);
}

// What the history owner (routes.js) tells the JS target's runtime about the page's place in each entry (LLP 1048.003
// D4; host/web-js/document-scroll.js `Places`). The wasm host gives the owner no `places`, so these do nothing there.

/** A location without its query and fragment: the page an entry holds. */
const pathOf = (url) => url.split(/[?#]/)[0];

/** Whether `next` holds another page than an entry at `url`. */
const anotherPage = (url, next) => pathOf(url) !== pathOf(next);

/** Whether `record`, at `url` now, shows a page not yet displayed in that entry: replaced while covered (`unshown`) or
 * replaced at another path with the navigation back (`replace(back(r), u)`). */
export const firstDisplay = (record, url) => !!record && (!!record.unshown || anotherPage(record.url, url));

/** Entry `at`, at `url`, is written again at `next`: one at another path is a new page, which goes back to no place
 * of the old one's. Returns whether the path changed. */
export function restamped(places, at, url, next) {
  if (!anotherPage(url, next)) return false;
  places?.renewed(at, at);
  return true;
}

/** The history has come back to entry `j`, `record` as this document wrote it, now at `url` on visit `id`, by a Back
 * or Forward whose tree update has run (`now`) or by the app's own `back`, whose echo comes later: the page goes back
 * to its place there, or, where `url` holds another page than the entry did, as a navigation that replaced it with the
 * Back (`replace(back(r), u)`) or while it was covered (`push(replace(r, u), ...)`), stays where its app has put it.
 * An entry this document has not written, such as one a reload left ahead of it, is the browser's to place. */
export function landed(places, record, j, url, now, id) {
  if (firstDisplay(record, url)) places?.replaced(j, now, id);
  else places?.arrived(j);
}
