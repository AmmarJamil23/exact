import {
  BrowserClient, Scope, captureFeedback, defaultStackParser, logger, makeFetchTransport, metrics,
} from '@sentry/browser';

function fields(attributes) {
  return Object.fromEntries(attributes.map(({ key, value }) => [key, value]));
}

export function implementation() {
  return createReporter(makeFetchTransport);
}

export function createReporter(transport) {
  const client = new BrowserClient({
    dsn: 'http://public@127.0.0.1:48761/1',
    environment: 'development',
    transport,
    stackParser: defaultStackParser,
    integrations: [],
    sendDefaultPii: false,
  });
  client.init();

  function newScope() {
    const scope = new Scope();
    scope.setClient(client);
    return scope;
  }

  function scopeFor({ userId, tags, breadcrumbs }) {
    const scope = newScope();
    if (userId) scope.setUser({ id: userId });
    for (const { key, value } of tags) scope.setTag(key, value);
    for (const crumb of breadcrumbs) scope.addBreadcrumb(crumb);
    return scope;
  }

  return {
    async captureException({ name, message, code, details, frames }) {
      const scope = scopeFor(details);
      scope.setContext('error', { code });
      const value = { type: name, value: message };
      if (frames.length) {
        value.stacktrace = {
          frames: frames.map(frame => ({
            filename: frame.file, function: frame.functionName || undefined,
            lineno: frame.line, colno: frame.column, in_app: true,
          })),
        };
      }
      return scope.captureEvent({ level: 'error', exception: { values: [value] } });
    },
    async captureMessage({ message, details }) {
      return scopeFor(details).captureEvent({ message, level: 'info' });
    },
    async log({ level, message, attributes }) {
      if (!['trace', 'debug', 'info', 'warn', 'error', 'fatal'].includes(level)) {
        throw new Error('Unknown log level');
      }
      logger[level](message, fields(attributes), { scope: newScope() });
    },
    async metric({ kind, name, value, attributes }) {
      if (!['count', 'gauge', 'distribution'].includes(kind) || !Number.isFinite(value)) {
        throw new Error('Invalid metric');
      }
      if (kind === 'count' && (!Number.isSafeInteger(value) || value < 0)) {
        throw new Error('A count must be a nonnegative integer');
      }
      metrics[kind](name, value, { attributes: fields(attributes), scope: newScope() });
    },
    async feedback({ eventId, message }) {
      if (!/^[0-9a-f]{32}$/.test(eventId) || /^0+$/.test(eventId) || !message.trim()) {
        throw new Error('Feedback needs an event ID and a message');
      }
      captureFeedback({ message, associatedEventId: eventId, source: 'custom' }, {}, newScope());
    },
    destroy() {
      return client.close(2000);
    },
  };
}
