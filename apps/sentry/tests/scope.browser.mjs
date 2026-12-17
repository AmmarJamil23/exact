import assert from 'node:assert/strict';
import { build } from 'esbuild';

export async function testScopeIsolation(browser, reporterScript) {
  // bundle the host independently, using the same sdk version as the mounted app.
  const host = await build({
    stdin: {
      resolveDir: import.meta.dir,
      contents: `
        import { getGlobalScope, getIsolationScope } from '@sentry/browser';
        window.observed = 0;
        window.hostScopes = [getGlobalScope(), getIsolationScope()];
        for (const scope of hostScopes) {
          scope.setUser({ id: 'foreign-user', email: 'foreign@example.test' });
          scope.setTag('source', 'foreign');
          scope.setContext('foreign', { screen: 'other' });
          scope.addBreadcrumb({ message: 'foreign' });
          scope.addAttachment({ filename: 'foreign.txt', data: 'foreign' });
          scope.addEventProcessor(event => { observed++; return event; });
        }
      `,
    },
    write: false, platform: 'browser', bundle: true, minify: true,
  });
  for (const first of [true, false]) {
    const page = await browser.newPage();
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.route('**/*', route => route.abort());
    const loadHost = () => page.addScriptTag({ content: host.outputFiles[0].text });
    if (first) await loadHost();
    await page.addScriptTag({ content: reporterScript });
    await page.evaluate(async () => {
      window.outgoing = [];
      window.reporter = createReporter(() => ({
        async send([, items]) { outgoing.push(...items); return { statusCode: 200 }; },
        async flush() { return true; },
      }));
      await reporter.initialize({ deployment: {
        dsn: 'http://public@127.0.0.1:48761/1', tracesSampleRate: 1, nativeProfileSampleRate: 0, release: 'test@1', environment: 'test',
      } });
    });
    if (!first) await loadHost();
    const result = await page.evaluate(async () => {
      const trace = await reporter.beginTrace({ name: 'Save', operation: 'task' });
      const details = {
        tags: [], contexts: [], featureFlags: [], attachments: [], fingerprint: [], breadcrumbs: [], trace,
      };
      const eventId = await reporter.captureException({
        name: 'SaveError', message: 'Rejected', code: 1, frames: [], causes: [], details,
      });
      await reporter.log({ level: 'info', message: 'Saved', attributes: null, trace });
      await reporter.metric({ kind: 'count', name: 'save', value: 1, attributes: null, trace });
      await reporter.finishTrace({ trace, status: 'internal_error', attributes: null });
      await reporter.feedback({ eventId, message: 'Try again' });
      await reporter.destroy();
      return { outgoing, observed, users: hostScopes.map(scope => scope.getUser().id) };
    });
    assert.deepEqual(result.users, ['foreign-user', 'foreign-user']);
    assert.equal(result.observed, 0);
    assert.deepEqual(result.outgoing.map(([header]) => header.type).sort(),
      ['event', 'feedback', 'log', 'span', 'trace_metric']);
    assert.doesNotMatch(JSON.stringify(result.outgoing), /foreign/);
    assert.deepEqual(errors, []);
    await page.close();
  }
}
