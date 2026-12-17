import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { chromium } from 'playwright-core';

const sample = join(import.meta.dir, '..');
const origin = 'http://127.0.0.1:48761';

function compile(app, site) {
  execFileSync('exact', ['--static-web', 'build', app, '--out', site, '--json']);
}

function recipe(root) {
  const file = join(sample, '../../contract/reference/docs/recipes/sentry.md');
  const guide = readFileSync(file, 'utf8');
  const ts = [...guide.matchAll(/^```ts\n([\s\S]*?)^```$/gm)].map(match => match[1]);
  const contract = guide.match(/^```contract\n([\s\S]*?)^```$/m)[1];
  const app = join(root, 'recipe');
  mkdirSync(app);
  for (const path of ['app.json', 'modules', 'report.ts', 'build-id.ts']) {
    cpSync(join(sample, path), join(app, path), { recursive: true });
  }
  writeFileSync(join(app, 'app.contract'), contract);
  writeFileSync(join(app, 'app.ts'), ts[0] + '\n' + ts.at(-1));
  execFileSync('exact', ['check', join(app, 'app.contract'), '--strict']);
  execFileSync('contract', ['build', join(app, 'app.contract'), '--target', 'android', '-o', join(root, 'app.plan')]);
  return app;
}

// serve the published assets and collect the real sdk's requests without opening a socket.
async function open(browser, site, width, colorScheme) {
  const page = await browser.newPage({ viewport: { width, height: 640 }, colorScheme, serviceWorkers: 'block' });
  page.setDefaultTimeout(6000);
  const reports = [], errors = [];
  let offline = false;
  page.on('pageerror', error => errors.push(error.message));
  await page.route('**/*', route => {
    const request = route.request();
    const url = new URL(request.url());
    if (url.origin !== origin) {
      errors.push('unexpected origin');
      return route.abort();
    }
    if (url.pathname === '/api/1/envelope/' && request.method() === 'POST') {
      const lines = request.postData().split('\n');
      const type = JSON.parse(lines[1]).type;
      if (type === 'event' || type === 'feedback') reports.push({ type, event: JSON.parse(lines[2]) });
      return offline ? route.abort('connectionrefused') : route.fulfill({ json: {} });
    }
    const path = join(site, url.pathname === '/' ? 'index.html' : url.pathname);
    return route.fulfill({ path, contentType: path.endsWith('.mjs') ? 'text/javascript' : undefined });
  });
  await page.goto(origin);
  return {
    page, reports, disconnect() { offline = true; },
    async close() {
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width);
      assert.deepEqual(errors, []);
      await page.close();
    },
  };
}

async function testFailure(browser, site) {
  const { page, reports, disconnect, close } = await open(browser, site, 320, 'light');
  const save = page.getByRole('button', { name: 'Save order' });
  for (const offline of [false, false, true, true]) {
    if (offline) disconnect();
    const sent = page.waitForRequest(r => r.postData()?.includes('ContractFailure'));
    await save.click();
    await sent;
    await page.getByText('Couldn’t save your order. Try again.').waitFor();
    assert(await save.isEnabled());
  }
  await close();
  const events = reports.map(row => row.event);
  assert.equal(new Set(events.map(e => e.event_id)).size, 4);
  for (const event of events) {
    assert.deepEqual(event.contexts.contract, { kind: 'mutation', subject: 'saved', code: 'error' });
    assert.equal(event.tags['exact.failure'], 'error');
    assert.deepEqual(event.fingerprint, ['exact.contract', 'mutation', 'saved', 'error']);
    assert.equal(event.exception.values[0].type, 'ContractFailure');
    assert.doesNotMatch(JSON.stringify(event), /Example failure/);
  }
}

const root = mkdtempSync(join(tmpdir(), 'exact-sentry-site-'));
const browser = await chromium.launch();
try {
  const failure = join(root, 'failure');
  compile(recipe(root), failure);
  await testFailure(browser, failure);
} finally {
  await browser.close();
  rmSync(root, { recursive: true, force: true });
}
