import { expect, test } from 'bun:test';
import { getClient } from '@sentry/browser';
import { createReporter } from '../modules/reporter/web/index.mjs';
import { withErrorReporting } from '../report.ts';

function receiver() {
  const items = [];
  const reporter = createReporter(() => ({
    async send([, envelope]) {
      items.push(...envelope);
      return { statusCode: 200 };
    },
    async flush() {
      return true;
    },
  }));
  return { reporter, items };
}

const anonymous = { tags: [], breadcrumbs: [], userId: null };

test('concurrent reports keep their own identity, breadcrumbs and deployment tags', async () => {
  const previous = getClient();
  const { reporter, items } = receiver();
  const details = {
    userId: 'user-7',
    tags: [{ key: 'ota_updates.channel', value: 'preview' }, { key: 'screen', value: 'cart' }],
    breadcrumbs: [{ category: 'ui.action', message: 'Apply coupon' }],
  };
  const [first, second] = await Promise.all([
    reporter.captureException({ name: 'CouponError', message: 'Expired', code: 42, details, frames: [] }),
    reporter.captureMessage({ message: 'Ready', details: anonymous }),
  ]);
  await reporter.destroy();
  expect(getClient()).toBe(previous);
  const events = items.filter(([item]) => item.type === 'event').map(([, event]) => event);
  expect(events).toHaveLength(2);
  const error = events.find(e => e.event_id === first);
  const message = events.find(e => e.event_id === second);
  expect(error.exception.values[0]).toMatchObject({ type: 'CouponError', value: 'Expired' });
  expect(error.user).toEqual({ id: 'user-7' });
  expect(error.tags).toMatchObject({ screen: 'cart', 'ota_updates.channel': 'preview' });
  expect(error.breadcrumbs).toMatchObject(details.breadcrumbs);
  expect(message.message).toBe('Ready');
  expect(message.exception).toBeUndefined();
  expect(message.user?.id).toBeUndefined();
  expect(message.tags?.screen).toBeUndefined();
  expect(message.breadcrumbs ?? []).toHaveLength(0);
});

test('an application failure keeps its original stack and is rethrown unchanged', async () => {
  const { reporter, items } = receiver();
  const problem = new Error('private input');
  problem.stack = [
    'Error: private input',
    '    at rejectCoupon (app.bundle.mjs:69:9)',
    '    at <async_executor> (app.bundle.mjs)',
    '    at submit (/private/source/app.ts:14:7)',
    'start@https://site.invalid/path/cart.js?user=private:3:12',
  ].join('\n');
  const attempt = withErrorReporting(
    async () => { throw problem; },
    frames => reporter.captureException({
      name: 'CheckoutError', message: 'Coupon expired', code: 42, details: anonymous, frames,
    }),
  );
  await expect(attempt).rejects.toBe(problem);
  await reporter.destroy();
  expect(items).toHaveLength(1);
  const event = items[0][1];
  expect(event.exception.values[0].stacktrace.frames).toEqual([
    { filename: 'cart.js', function: 'start', lineno: 3, colno: 12, in_app: true },
    { filename: 'app.ts', function: 'submit', lineno: 14, colno: 7, in_app: true },
    { filename: 'app.bundle.mjs', function: 'rejectCoupon', lineno: 69, colno: 9, in_app: true },
  ]);
  expect(JSON.stringify(event)).not.toMatch(/private|site\.invalid/);
});

test('success, explicit recovery and transport failures preserve application control flow', async () => {
  const receipt = async () => 'test-id';
  const fail = () => { throw new Error('expired'); };
  expect(await withErrorReporting(() => 12, fail)).toBe(12);
  expect(await withErrorReporting(fail, receipt, id => id)).toBe('test-id');
  const problem = { code: 'timeout' };
  await expect(withErrorReporting(() => { throw problem; }, fail)).rejects.toBe(problem);
  const longStack = new Error();
  longStack.stack = '    at submit (app.ts:1:1)\n'.repeat(80);
  let count = 0;
  await expect(withErrorReporting(() => { throw longStack; }, async frames => {
    count = frames.length;
    return 'test-id';
  })).rejects.toBe(longStack);
  expect(count).toBe(32);
});

test('structured logs, counters, gauges and distributions reach their own transport', async () => {
  const { reporter, items } = receiver();
  const attributes = [{ key: 'screen', value: 'cart' }];
  await reporter.log({ level: 'warn', message: 'Retry', attributes });
  for (const kind of ['count', 'gauge', 'distribution']) {
    await reporter.metric({ kind, name: 'cart.items', value: 2, attributes });
  }
  await reporter.destroy();
  const logs = items.find(([item]) => item.type === 'log')[1].items;
  const metrics = items.find(([item]) => item.type === 'trace_metric')[1].items;
  expect(logs).toHaveLength(1);
  expect(logs[0]).toMatchObject({ level: 'warn', body: 'Retry' });
  expect(metrics.map(item => item.type)).toEqual(['counter', 'gauge', 'distribution']);
  for (const item of [...logs, ...metrics]) {
    expect(item.attributes.screen.value).toBe('cart');
    expect(item.attributes['user.id']).toBeUndefined();
  }
});

test('feedback references the selected event without copying the user', async () => {
  const { reporter, items } = receiver();
  const eventId = await reporter.captureMessage({ message: 'Hi', details: anonymous });
  await reporter.feedback({ eventId, message: 'Retry worked' });
  await reporter.destroy();
  const event = items.find(([item]) => item.type === 'feedback')[1];
  expect(event.contexts.feedback).toMatchObject({
    associated_event_id: eventId, message: 'Retry worked', source: 'custom',
  });
  expect(event.user?.id).toBeUndefined();
});

test('invalid calls fail before queueing telemetry', async () => {
  const { reporter, items } = receiver();
  await expect(reporter.log({ level: 'constructor', message: 'Oops', attributes: [] })).rejects.toThrow();
  for (const [kind, value] of [['sum', 1], ['count', -1], ['count', 0.3], ['gauge', Infinity]]) {
    await expect(reporter.metric({ kind, name: 'test', value, attributes: [] })).rejects.toThrow();
  }
  for (const eventId of ['not-an-id', '0'.repeat(32)]) {
    await expect(reporter.feedback({ eventId, message: 'Feedback' })).rejects.toThrow();
  }
  await expect(reporter.feedback({ eventId: 'a'.repeat(32), message: '   ' })).rejects.toThrow();
  await reporter.destroy();
  expect(items).toHaveLength(0);
});
