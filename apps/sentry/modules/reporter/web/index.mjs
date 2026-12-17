import {
  BrowserClient, Scope, captureFeedback, defaultStackParser, logger, makeFetchTransport, metrics,
  startInactiveSpan, withActiveSpan, withScope,
} from '@sentry/browser';

function fields(attributes) {
  return Object.fromEntries(attributes.map(({ key, value }) => [key, value]));
}

export function implementation() {
  return createReporter(makeFetchTransport);
}

export function createReporter(transport) {
  const active = new Map();
  let client;
  let tags;

  function start(deployment) {
    if (client) return;
    const next = new BrowserClient({
      dsn: 'http://public@127.0.0.1:48761/1',
      environment: deployment?.environment ?? 'development',
      release: deployment?.release ?? undefined,
      dist: deployment?.dist ?? undefined,
      transport,
      stackParser: defaultStackParser,
      integrations: [],
      sendDefaultPii: false,
      tracesSampleRate: 1,
    });
    next.init();
    tags = fields(deployment?.tags ?? []);
    client = next;
  }

  function newScope() {
    start();
    const scope = new Scope();
    scope.setClient(client);
    scope.setTags(tags);
    return scope;
  }

  function inTrace(trace, callback) {
    if (!trace) return callback(newScope());
    const running = active.get(trace.spanId);
    if (!running || running.traceId !== trace.traceId) throw new Error('Inactive trace');
    // keep the sdk's ambient scope limited to the synchronous call that records the item.
    return withScope(running.scope.clone(), () => withActiveSpan(running.span, callback));
  }

  function applyDetails(scope, { userId, tags, breadcrumbs }) {
    if (userId) scope.setUser({ id: userId });
    for (const { key, value } of tags) scope.setTag(key, value);
    for (const crumb of breadcrumbs) scope.addBreadcrumb(crumb);
  }

  return {
    async initialize({ deployment }) {
      start(deployment);
    },
    async beginTrace({ name, operation }) {
      if (active.size >= 64) throw new Error('Too many active traces');
      const scope = newScope();
      const startedAt = Date.now();
      const span = withScope(scope, () => startInactiveSpan({
        name, op: operation, scope, forceTransaction: true, parentSpan: null,
      }));
      const { traceId, spanId } = span.spanContext();
      active.set(spanId, { span, scope, traceId });
      return { name, operation, traceId, spanId, startedAt };
    },
    async finishTrace({ trace, failed, attributes }) {
      inTrace(trace, () => {
        const { span } = active.get(trace.spanId);
        active.delete(trace.spanId);
        span.setAttributes(fields(attributes));
        span.setStatus(failed ? { code: 2, message: 'internal_error' } : { code: 1 });
        span.end();
      });
    },
    async captureException({ name, message, code, details, frames }) {
      const value = { type: name, value: message };
      if (frames.length) {
        value.stacktrace = {
          frames: frames.map(frame => ({
            filename: frame.file, function: frame.functionName || undefined,
            lineno: frame.line, colno: frame.column, in_app: true,
          })),
        };
      }
      return inTrace(details.trace, scope => {
        applyDetails(scope, details);
        scope.setContext('error', { code });
        return scope.captureEvent({ level: 'error', exception: { values: [value] } });
      });
    },
    async captureMessage({ message, details }) {
      return inTrace(details.trace, scope => {
        applyDetails(scope, details);
        return scope.captureEvent({ message, level: 'info' });
      });
    },
    async log({ level, message, attributes, trace }) {
      if (!['trace', 'debug', 'info', 'warn', 'error', 'fatal'].includes(level)) {
        throw new Error('Unknown log level');
      }
      inTrace(trace, scope => logger[level](message, fields(attributes), { scope }));
    },
    async metric({ kind, name, value, attributes, trace }) {
      if (!['count', 'gauge', 'distribution'].includes(kind) || !Number.isFinite(value)) {
        throw new Error('Invalid metric');
      }
      if (kind === 'count' && (!Number.isSafeInteger(value) || value < 0)) {
        throw new Error('A count must be a nonnegative integer');
      }
      inTrace(trace, scope => metrics[kind](name, value, { attributes: fields(attributes), scope }));
    },
    async feedback({ eventId, message }) {
      if (!/^[0-9a-f]{32}$/.test(eventId) || /^0+$/.test(eventId) || !message.trim()) {
        throw new Error('Feedback needs an event ID and a message');
      }
      captureFeedback({ message, associatedEventId: eventId, source: 'custom' }, {}, newScope());
    },
    destroy() {
      for (const { span, scope } of active.values()) {
        span.setStatus({ code: 2, message: 'cancelled' });
        withScope(scope, () => span.end());
      }
      active.clear();
      return client?.close(2000);
    },
  };
}
