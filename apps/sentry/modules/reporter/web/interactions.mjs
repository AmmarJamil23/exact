import { startInactiveSpan, withScope } from './sdk.generated.mjs';

const marker = '[data-testid="sentry-replay"]';

export function appSurface(mount) {
  const roots = mount?.querySelectorAll(':scope > ' + marker);
  if (roots?.length !== 1) return;
  const root = roots[0];
  const attached = () => root.isConnected && root.parentNode === mount && root.matches(marker);
  return { root, attached };
}

// event timing covers the whole page. require the same target and timestamp at dispatch and at paint.
export function webInteractions(surface, newScope) {
  if (!surface || !globalThis.PerformanceObserver?.supportedEntryTypes?.includes('event')) return;
  const { root, attached } = surface;
  const pending = new WeakMap();
  const lifetime = new AbortController();
  let current;
  function capture(event) {
    if (!event.isTrusted || !attached() || event.target?.closest?.(marker) !== root) return;
    const list = pending.get(event.target) ?? [];
    const item = { start: event.timeStamp, name: event.type, links: [] };
    list.push(item);
    if (list.length > 16) list.shift();
    pending.set(event.target, list);
    current = { event, item };
    setTimeout(() => { if (current?.item === item) current = undefined; }, 0);
  }

  function report(entry) {
    const { target, name, startTime, duration, processingStart, processingEnd } = entry;
    if (!entry.interactionId || duration < 40 || !attached() || target?.closest?.(marker) !== root) return;
    const list = pending.get(target);
    const index = list?.findIndex(item => item.name === name && item.start === startTime) ?? -1;
    if (index < 0) return;
    const [{ links }] = list.splice(index, 1);
    const scope = newScope();
    const start = (performance.timeOrigin + startTime) / 1000;
    const attributes = {
      'ui.input_delay_ms': Math.max(0, processingStart - startTime),
      'ui.processing_ms': Math.max(0, processingEnd - processingStart),
      'ui.presentation_delay_ms': Math.max(0, startTime + duration - processingEnd),
    };
    withScope(scope, () => {
      const span = startInactiveSpan({
        name: name === 'click' ? 'Click' : 'Key press', op: 'ui.interaction.' + name, scope,
        parentSpan: null, forceTransaction: true, startTime: start, attributes, links,
      });
      span.end(start + duration / 1000);
    });
  }

  const observer = new PerformanceObserver(list => {
    if (!lifetime.signal.aborted) for (const entry of list.getEntries()) report(entry);
  });
  try { observer.observe({ type: 'event', durationThreshold: 40 }); } catch { return; }
  for (const type of ['click', 'keydown']) {
    root.addEventListener(type, capture, { signal: lifetime.signal, capture: true });
  }
  return {
    link(context) {
      if (current?.event.eventPhase && current.item.links.length < 8) current.item.links.push({ context });
    },
    stop() {
      lifetime.abort();
      observer.disconnect();
      current = undefined;
    },
  };
}
