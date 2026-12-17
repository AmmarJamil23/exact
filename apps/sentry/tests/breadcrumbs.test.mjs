import { expect, test } from 'bun:test';
import { recordBreadcrumb, reportAction, reportMessage, reportingOptions, traceRequest } from '../report.ts';
import { defaults, readyReceiver, receiver } from './receiver.mjs';

const step = message => ({ category: 'checkout', message });
const names = list => (list ?? []).map(item => item.message);
const events = items => items.filter(([h]) => h.type === 'event').map(([, item]) => item);

test('history and explicit breadcrumbs obey the same limit, including zero', async () => {
  const { reporter, items } = receiver();
  const start = maxBreadcrumbs => reporter.initialize({ deployment: reportingOptions({ ...defaults, maxBreadcrumbs }) });
  for (const limit of [-1, 1.5, NaN, Infinity, 101]) await expect(start(limit)).rejects.toThrow('breadcrumb limit');
  for (const limit of [0, 1, 2, 100]) {
    await start(limit);
    const steps = ['Cart', 'Pay', 'Confirm'].map(step);
    for (const item of steps) await recordBreadcrumb(reporter, item);
    expect(names(await reporter.getBreadcrumbs())).toEqual(names(steps).slice(Math.max(0, steps.length - limit)));
    await reportMessage(reporter, 'Retry', { breadcrumbs: [step('Retry')] });
    await reporter.shutdown();
  }
  await reporter.destroy();
  expect(events(items).map(event => names(event.breadcrumbs))).toEqual([
    [], ['Retry'], ['Confirm', 'Retry'], ['Cart', 'Pay', 'Confirm', 'Retry'],
  ]);
});

test('new steps pass the filter once before storage or capture, including automatic actions and HTTP', async () => {
  const { reporter, items } = await readyReceiver();
  const stored = [];
  const recorder = {
    ...reporter,
    beforeBreadcrumb(item) {
      if (item.message === 'private') return null;
      if (item.message === 'broken') throw new Error('filter failed');
      return { ...item, message: item.category + ' step', data: null };
    },
    async addBreadcrumb({ item }) {
      stored.push(item);
      await reporter.addBreadcrumb({ item });
    },
  };
  for (const message of ['private', 'broken', 'secret']) await recordBreadcrumb(recorder, step(message));
  const action = { name: 'Order', operation: 'cart' };
  expect(await reportAction(recorder, action, () => 'done')).toBe('done');
  const request = { method: 'GET', url: 'https://shop.test/cart', route: '/cart', trustedOrigins: ['https://shop.test'] };
  await traceRequest(recorder, request, async () => ({ status: 200 }));
  expect(names(stored)).toEqual(['checkout step', 'cart step', 'http step']);
  expect(names(await reporter.getBreadcrumbs())).toEqual(names(stored));
  expect(JSON.stringify(stored)).not.toMatch(/private|broken|secret|GET|\/cart/);
  const filtered = {
    ...recorder,
    beforeSend(event) {
      expect(names(event.details.breadcrumbs)).toEqual([...names(stored), 'note step']);
      return event;
    },
  };
  await reportMessage(filtered, 'Visible', { breadcrumbs: [step('private'), step('broken'), { category: 'note', message: 'secret' }] });
  const original = new Error('problem');
  await expect(reportAction(recorder, action, () => { throw original; })).rejects.toBe(original);
  await reporter.destroy();
  const [message, exception] = events(items);
  expect(names(message.breadcrumbs)).toEqual([...names(stored), 'note step']);
  expect(names(exception.breadcrumbs)).toEqual([...names(stored), 'ui.action step']);
});

test('lifecycle events record only state transitions in opted-in live mounts', async () => {
  const page = new EventTarget();
  const mount = { root: { ownerDocument: page } };
  const { reporter, items } = receiver(mount);
  const other = receiver(mount);
  const deployment = reportingOptions({ ...defaults, enableAppLifecycleBreadcrumbs: true });
  const hide = hidden => {
    page.hidden = hidden;
    page.dispatchEvent(new CustomEvent('visibilitychange', { detail: 'private' }));
  };
  await other.reporter.initialize({ deployment: reportingOptions(defaults) });
  await reporter.initialize({ deployment });
  await reporter.initialize({ deployment });
  for (const value of [false, true, true, false, false]) hide(value);
  expect(await other.reporter.getBreadcrumbs()).toEqual([]);
  expect(names(await reporter.getBreadcrumbs())).toEqual(['background', 'foreground']);
  await reportMessage(reporter, 'Resumed');
  await reportMessage({ captureMessage: reporter.captureMessage }, 'Unrelated');
  const [resumed, unrelated] = events(items);
  expect(resumed.breadcrumbs.map(b => [b.category, b.type, b.data])).toEqual([
    ['app.lifecycle', 'navigation', { state: 'background' }],
    ['app.lifecycle', 'navigation', { state: 'foreground' }],
  ]);
  expect(names(unrelated.breadcrumbs)).toEqual([]);
  expect(JSON.stringify(items)).not.toContain('private');
  await reporter.clearBreadcrumbs();
  expect(await reporter.getBreadcrumbs()).toEqual([]);
  await reporter.shutdown();
  hide(true);
  await reporter.initialize({ deployment });
  hide(false);
  expect(names(await reporter.getBreadcrumbs())).toEqual(['foreground']);
  await reporter.shutdown();
  await reporter.initialize({ deployment: { ...deployment, maxBreadcrumbs: 0 } });
  hide(true);
  hide(false);
  expect(await reporter.getBreadcrumbs()).toEqual([]);
  await reporter.destroy();
  await other.reporter.destroy();
  hide(true);
});
