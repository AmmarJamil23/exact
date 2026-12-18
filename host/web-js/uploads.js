// The uploads a resource has asked (LLP 1016.000 D10), as the runner keeps
// them (runner/src/runner/uploads.rs): for each, the identifying arguments
// it was asked at (not its `with` context) and how it stands, `t` its
// ticket while on its way, `v` the answer it ended with, `failed`, or
// `gone`, an older one that went out and whose answer is no longer kept.
// Nothing asks an upload again at arguments it has a mark for, and a change
// of context leaves one in flight with the arguments and the mapper of its
// ask; once it ends, the newer context answers from the mark. The marks last
// as long as the page. rt.js reaches them through `data.uploads`, the
// `ledger` ts-data.js installs, since only a TypeScript source uploads.
import { equal } from './shape.js';

export const INTERRUPTED = ['the upload was cut off before its reply; it is not sent again at these arguments', 'error', 'interrupted'];
// How many of a resource's uploads keep the answer each ended with, the newest (the runner's `ANSWERS_KEPT`).
const ANSWERS_KEPT = 32;
const ALREADY_SENT = [`already sent: the upload went out at these arguments, and of a resource's uploads only the newest ${ANSWERS_KEPT} keep their answers; give new arguments to send it again`, 'error', 'already-sent'];
const identity = (r, a) => (r.context ? a.slice(0, a.length - r.context) : a);
const streamLocked = Object.getOwnPropertyDescriptor(ReadableStream.prototype, 'locked').get;
export function refuseStreamBody(body) {
  try { streamLocked.call(body); } catch { return; }
  throw new TypeError('fetch: ReadableStream request bodies are unavailable; collect the bytes with new Response(body).arrayBuffer() first');
}

/** The uploads of `r` whose ticket was let go once that commit stood (rt.js `closeLetGo` closes it): each is cut off
 * if it reached the network, and forgotten if it never did. */
function cutOff(r) {
  for (const t of new Set(r.marks.filter(m => m.t?.closed).map(m => m.t))) uploadEnded(r, t, { failed: INTERRUPTED });
}
/** The upload `r` asked at arguments `a`, if it did. */
export function uploadAt(r, a) {
  cutOff(r);
  return r.marks.findLast(m => equal(m.args, identity(r, a)));
}
/** `r` asked an upload at `a`, on its way as ticket `t`. */
export function uploadSent(r, a, t) {
  cutOff(r);
  const args = identity(r, a);
  r.marks = [...r.marks.filter(m => !equal(m.args, args)), { args, t }];
}
/** Ticket `t`'s upload ended (`{ v }`, or `{ failed: [error, code, reason] }`) once it reached the network (`t.ctl.sent`: its
 * start or its first bytes sent); one that never did is forgotten, an ordinary answer that `refresh` asks again. Of the
 * resource's ended uploads only the newest `ANSWERS_KEPT` keep how they ended. */
export function uploadEnded(r, t, how) {
  if (!t.ctl?.sent) { r.marks = r.marks.filter(m => m.t !== t); return; }
  const marks = r.marks.map(m => m.t === t ? { args: m.args, ...how } : m);
  let over = marks.filter(m => m.v !== undefined || m.failed).length - ANSWERS_KEPT;
  r.marks = marks.map(m => over > 0 && (m.v !== undefined || m.failed) && over-- ? { args: m.args, gone: true } : m);
}
/** What `r` answers at arguments `a` its upload `mark` covers, in place of asking its source: what it shows while the
 * upload goes on, at the arguments it was asked at, or the answer it ended with, while that still fits, or its failure,
 * or that it was sent already. */
export function uploadAnswer(r, mark, a, { take, fails, release }) {
  if (mark.t && mark.t === r.ticket) return r.value;
  if (mark.v === undefined) return fails(a, ...(mark.gone ? ALREADY_SENT : mark.failed ?? INTERRUPTED));
  if (!equal(a, r.settled) || r.ticket) {
    try { take(mark.v, a, r.origin, undefined, mark.madeBy); } catch { return fails(a, "the upload's answer no longer fits the resource's shape; it is not sent again at these arguments", 'shape', 'interrupted'); }
    release();
  }
  return r.value;
}
/** `reply`'s callbacks for resource `r`'s ticket `t` (rt.js `res`), the answer's `f` and the failure's `gone`; for an
 * upload they keep how it ended. Its mark is made now, or, for an answer that opens its upload in a later turn
 * (ts-data.js `late`), when it does (`t.uploading`). */
function ends(r, t, f, next, gone) {
  const marked = () => uploadSent(r, t.args, t);
  if (t.upload) marked(); else t.uploading = marked;
  // An upload that reached the network ends at the arguments its resource asks, as its mark answers them; anything
  // else ends, as every event lands, at those of the ask that mapped it.
  const asks = () => t.upload && t.ctl?.sent ? r.asked : undefined;
  return [(p, o) => { f(p, o, o.more ? undefined : asks()); if (t.upload && !o.more) uploadEnded(r, t, { v: p.v, madeBy: globalThis.__exactRender ? o.ask?.call ?? t.madeBy : undefined }); }, next,
    (error, code, reason, askedArgs) => { if (t.upload) uploadEnded(r, t, { failed: [error, code, reason] }); gone(error, code, reason, asks() ?? askedArgs); }];
}
/** What rt.js's `data.uploads` is once a TypeScript source is installed. */
export const ledger = {
  at: uploadAt,
  answer: uploadAnswer,
  ends,
  /** The same request goes on for newer arguments `a` (D3), mapped from now on by their ask `ans`: an upload's mark covers
   * them too. What `r` shows meanwhile. */
  kept: (r, a, ans) => { if (r.ticket.upload) { r.ticket.madeBy = ans.madeBy; uploadSent(r, a, r.ticket); } return r.value; },
};
/** The identity of an upload's request (`exactUploadProgress`) among `fetch`'s arguments, which the same request for newer
 * arguments shares (D3): its URL, method, headers, body (by length and FNV-1a), file, byte range, deadline, cache mode and redirect mode. */
export function requestKey({ input, init, redirect }) {
  if (init?.exactUploadProgress !== true) return undefined;
  const request = typeof Request === 'function' && input instanceof Request ? input : null, body = init.body;
  refuseStreamBody(body);
  const bytes = body == null ? null : body instanceof ArrayBuffer ? new Uint8Array(body) : ArrayBuffer.isView(body) ? new Uint8Array(body.buffer, body.byteOffset, body.byteLength) : new TextEncoder().encode(String(body));
  let hash = 0x811c9dc5;
  for (const b of bytes ?? []) hash = Math.imul(hash ^ b, 16777619) >>> 0;
  return JSON.stringify([request ? request.url : String(input), init.method ?? request?.method ?? 'GET', [...new Headers(init.headers ?? request?.headers ?? [])].sort(),
    bytes ? [bytes.length, hash] : null, init.exactBodyFrom ?? null,
    init.exactBodyRange?.offset, init.exactBodyRange?.length, init.exactTimeout ?? null, init.cache ?? request?.cache ?? 'default', redirect ?? null]);
}
