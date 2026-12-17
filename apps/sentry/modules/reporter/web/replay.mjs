import { createEnvelope, uuid4 } from '@sentry/core';
import { click, layout } from './layout.mjs';

const budget = 192 * 1024;

export function sendSegment(client, replay, recording) {
  const { environment, release, dist } = client.getOptions();
  const { name, version, settings } = client.getSdkMetadata().sdk;
  const { replay_id: event_id, segment_id } = replay;
  const event = {
    type: 'replay_event', platform: 'javascript', event_id, environment, release, dist,
    sdk: { name, version, settings }, timestamp: Date.now() / 1000, ...replay,
  };
  const bytes = new TextEncoder().encode(JSON.stringify({ segment_id }) + '\n' + JSON.stringify(recording));
  const envelope = createEnvelope({ event_id, sent_at: new Date().toISOString() }, [
    [{ type: 'replay_event' }, event],
    [{ type: 'replay_recording', length: bytes.length }, bytes],
  ]);
  client.sendEnvelope(envelope).catch(() => {});
}

export function webReplay(client, options, mount) {
  if (!options || !mount || typeof MutationObserver === 'undefined') return;
  const session = Math.random() < options.sessionSampleRate;
  if (!session && !options.onErrorSampleRate) return;
  const selector = ':scope > [data-testid="sentry-replay"]';
  const roots = mount.querySelectorAll(selector);
  if (roots.length !== 1) return;
  const root = roots[0];
  const lifetime = new AbortController();
  const { signal } = lifetime;
  const replayId = uuid4();
  const started = Date.now();
  let lastInput = started;
  let streaming = session;
  let startTime, timer;
  let segment = 0;
  let rows = [];
  const errors = new Set(), traces = new Set();

  // each row starts with a full snapshot. trimming never leaves a click without its target.
  function active() {
    if (signal.aborted) return false;
    const now = Date.now();
    if (!root.isConnected || root.parentNode !== mount || !root.matches('[data-testid="sentry-replay"]') ||
        now - started >= 3_600_000 || now - lastInput >= 900_000) {
      stop();
      return false;
    }
    return true;
  }

  function sample(event) {
    if (!active() || document.hidden || !navigator.onLine) return;
    let picture;
    try { picture = layout(root); } catch { return stop(); }
    if (!picture) return;
    const now = Date.now();
    const key = JSON.stringify(picture);
    const last = rows.at(-1);
    if (!last || key !== last.key || now - last.timestamp >= 5000) {
      rows.push({ key, timestamp: now, events: picture.map(item => ({ ...item, timestamp: now })) });
    }
    if (event) {
      const hit = click(root, event);
      if (hit && rows.at(-1).events.length < 64) rows.at(-1).events.push({ ...hit, timestamp: now });
    }
    let used = 0;
    for (let i = rows.length - 1; i >= 0; i--) {
      used += rows[i].key.length + rows[i].events.length * 160;
      if (now - rows[i].timestamp > 60_000 || used > budget) {
        rows.splice(0, i + 1);
        break;
      }
    }
  }

  function flush() {
    if (!active() || !streaming || !rows.length || !navigator.onLine) return;
    startTime ??= rows[0].timestamp / 1000;
    sendSegment(client, {
      replay_id: replayId, replay_type: session ? 'session' : 'buffer', segment_id: segment++,
      replay_start_timestamp: startTime, error_ids: [...errors], trace_ids: [...traces],
    }, rows.flatMap(row => row.events));
    rows = [];
    errors.clear();
    traces.clear();
  }

  function stop() {
    lifetime.abort();
    unsubscribe();
    observer.disconnect();
    clearTimeout(timer);
    clearInterval(interval);
    rows = [];
  }

  function changed() {
    if (timer || signal.aborted) return;
    timer = setTimeout(() => {
      timer = undefined;
      sample();
    }, 200);
  }

  function activity() {
    if (active()) lastInput = Date.now();
  }

  const observer = new MutationObserver(changed);
  observer.observe(root, {
    subtree: true, childList: true, characterData: true, attributes: true,
    attributeFilter: ['style', 'class', 'hidden', 'disabled', 'data-testid'],
  });
  observer.observe(mount, { childList: true });
  const interval = setInterval(flush, 5000);
  root.addEventListener('click', event => {
    activity();
    sample(event);
  }, { signal, capture: true });
  root.addEventListener('input', activity, { signal });
  root.addEventListener('scroll', activity, { signal, capture: true });
  root.addEventListener('scroll', changed, { signal, capture: true });
  window.addEventListener('resize', changed, { signal });
  document.addEventListener('visibilitychange', () => document.hidden ? flush() : changed(), { signal });
  const unsubscribe = client.on('beforeSendEvent', event => {
    if (!event.exception || !active() || !navigator.onLine) return;
    if (!streaming && Math.random() >= options.onErrorSampleRate) return;
    sample();
    if (!rows.length) return;
    streaming = true;
    event.tags = { ...event.tags, replayId };
    if (errors.size < 100) errors.add(event.event_id);
    const traceId = event.contexts?.trace?.trace_id;
    if (traceId && traces.size < 100) traces.add(traceId);
  });
  sample();
  return { flush, stop };
}
