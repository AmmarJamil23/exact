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
  const plan = join(root, 'app.plan');
  const source = join(app, 'app.contract');
  execFileSync('contract', ['build', source, '--target', 'android', '--map', '-o', plan]);
  const location = execFileSync('bun', [
    join(sample, 'locate.mjs'), '--contract', plan + '.map.json', plan, source, 'mutation', 'saved',
  ]);
  const lineno = contract.split('\n').findIndex(line => line.includes('mutation saved ')) + 1;
  assert.deepEqual(JSON.parse(location), { filename: 'app.contract', component: 'App', lineno, colno: 3 });
  return { app, setup: ts[0] };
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

async function testFirstAction(browser, root, setup) {
  const app = join(root, 'automatic');
  const site = join(root, 'instrumented');
  mkdirSync(app);
  for (const path of ['app.json', 'modules', 'report.ts', 'build-id.ts']) {
    cpSync(join(sample, path), join(app, path), { recursive: true });
  }
  writeFileSync(join(app, 'operations.ts'), setup + `
import type { ExceptionReport } from './report';
import type { ReportBreadcrumb } from 'local/reporter';
export function filter(event: ExceptionReport): ExceptionReport | null {
  return event.details.trace?.sampled === false ? { ...event, message: 'Order failed' } : null;
}
export function includeScreen(event: ExceptionReport): boolean {
  return event.message !== 'saveOrder';
}
export function redact(item: ReportBreadcrumb): ReportBreadcrumb {
  return { ...item, message: 'Checkout' };
}
export function sample({ name }: { name: string }): boolean {
  return name !== 'saveOrder';
}
export async function saveOrder(): Promise<string> {
  throw new Error('private order details');
}
`);
  const source = join(app, 'app.contract');
  writeFileSync(source, `component App:
  mutation saved as shape string
  action save:
    send saved = saveOrder()
  view:
    column:
      button("Save order", press=save)
      if failed(saved):
        text "Couldn’t save your order."
`);
  execFileSync('bun', [
    join(sample, 'instrument.mjs'), app, '--initialize', 'startReporting', '--breadcrumbs',
    '--before-send', 'filter', '--before-breadcrumb', 'redact', '--before-screenshot', 'includeScreen',
    '--traces-sampler', 'sample',
  ]);
  execFileSync('exact', ['check', source, '--strict']);
  execFileSync('contract', ['build', source, '--target', 'android', '-o', join(root, 'wrapped.plan')]);
  compile(app, site);
  const { page, reports, close } = await open(browser, site, 320, 'light');
  assert.deepEqual(reports, []);
  const sent = page.waitForResponse(r => r.request().postData()?.includes('ActionError'));
  await page.getByRole('button', { name: 'Save order' }).click();
  await sent;
  await page.getByText('Couldn’t save your order.').waitFor();
  await close();
  assert.equal(reports.length, 1);
  const { event } = reports[0];
  const error = event.exception.values.at(-1);
  assert.equal(error.type, 'ActionError');
  assert.equal(error.value, 'Order failed');
  assert(error.stacktrace.frames.at(-1).lineno > 0);
  assert.equal(event.breadcrumbs.at(-1).message, 'Checkout');
  assert.doesNotMatch(JSON.stringify(event), /private order details/);
}

async function testCheckout(browser, site, width, scheme) {
  const { page, reports, close } = await open(browser, site, width, scheme);
  async function press(name, type) {
    const received = page.waitForResponse(r => r.request().postData()?.includes('"type":"' + type + '"'));
    await page.getByRole('button', { name }).click();
    const response = await received;
    assert(response.ok());
    const [header, item, event] = response.request().postData().split('\n').slice(0, 3).map(line => JSON.parse(line));
    assert.equal(item.type, type);
    assert.equal(header.event_id, event.event_id);
    assert.match(event.event_id, /^[a-f0-9]{32}$/);
    if (type === 'event') await page.getByText(event.event_id, { exact: true }).waitFor();
    return event;
  }
  const error = await press('Send test error', 'event');
  const exception = error.exception.values.at(-1);
  assert.equal(exception.type, 'CheckoutError');
  assert.match(exception.stacktrace.frames.at(-1).filename, /^app\.[0-9a-f]{12}\.mjs$/);
  assert.equal(error.breadcrumbs.at(-1).message, 'Apply coupon');
  assert.equal(error.user.id, 'demo-customer');
  assert.equal(error.tags.screen, 'checkout');
  const note = page.getByRole('textbox', { name: 'Feedback' });
  const submit = page.getByRole('button', { name: 'Send feedback' });
  assert(await submit.isDisabled());
  await note.fill('   ');
  assert(await submit.isDisabled());
  await note.fill('  The coupon worked yesterday.  ');
  const feedback = await press('Send feedback', 'feedback');
  await page.getByText('Feedback queued for this event.').waitFor();
  assert.equal(feedback.contexts.feedback.associated_event_id, error.event_id);
  assert.equal(feedback.contexts.feedback.message, 'The coupon worked yesterday.');
  assert.equal(feedback.user?.id, undefined);
  const message = await press('Send anonymous message', 'event');
  assert.notEqual(message.event_id, error.event_id);
  assert.equal(message.message, 'Checkout opened');
  assert.equal(message.user?.id, undefined);
  assert.equal(message.tags?.screen, undefined);
  assert.equal(message.breadcrumbs?.length ?? 0, 0);
  assert.equal(await note.inputValue(), '');
  assert.deepEqual(reports.map(r => r.type), ['event', 'feedback', 'event']);
  await close();
}

const root = mkdtempSync(join(tmpdir(), 'exact-sentry-site-'));
let browser;
try {
  browser = await chromium.launch();
  const failure = join(root, 'failure');
  const { app, setup } = recipe(root);
  compile(app, failure);
  await testFailure(browser, failure);
  await testFirstAction(browser, root, setup);
  const site = join(root, 'checkout');
  compile(sample, site);
  for (const [width, scheme] of [[320, 'light'], [440, 'dark'], [1120, 'light']]) {
    await testCheckout(browser, site, width, scheme);
  }
} finally {
  await browser?.close();
  rmSync(root, { recursive: true, force: true });
}
