import { BrowserClient, Scope, defaultStackParser, makeFetchTransport } from '@sentry/browser';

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

  function scopeFor({ userId, tags, breadcrumbs }) {
    const scope = new Scope();
    scope.setClient(client);
    if (userId) scope.setUser({ id: userId });
    for (const { key, value } of tags) scope.setTag(key, value);
    for (const crumb of breadcrumbs) scope.addBreadcrumb(crumb);
    return scope;
  }

  return {
    async captureException({ name, message, code, details }) {
      const error = new Error(message);
      error.name = name;
      const scope = scopeFor(details);
      scope.setContext('error', { code });
      return scope.captureException(error);
    },
    async captureMessage({ message, details }) {
      return scopeFor(details).captureMessage(message);
    },
    destroy() {
      return client.close(2000);
    },
  };
}
