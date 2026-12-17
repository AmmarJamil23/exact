import { expect, test } from 'bun:test';
import { traceModule, traceQuery, withTrace } from '../report.ts';
import { readyReceiver } from './receiver.mjs';

const itemCode = { module: 'local/item-code', method: 'normalize' };
const spans = items => items.filter(([h]) => h.type === 'span').flatMap(([, data]) => data.items);

test('module calls keep their return value and report a failure against the app caller', async () => {
  const { reporter, items } = await readyReceiver();
  const input = { value: ' private ' };
  const output = { value: 'PRIVATE' };
  const failure = new Error('sensitive details');
  const seen = [];
  const captureFailures = {
    ...reporter,
    beforeSend(event, original) {
      seen.push(original);
      return event;
    },
  };
  await withTrace(reporter, { name: 'Lookup', operation: 'ui.action' }, async parent => {
    const call = { ...itemCode, parent, captureFailures };
    expect(await traceModule(reporter, call, async () => input.value ? output : null)).toBe(output);
    await expect(traceModule(reporter, call, async () => { throw failure; })).rejects.toBe(failure);
  });
  await reporter.destroy();
  expect(seen).toEqual([failure]);
  const [ok, failed, root] = spans(items);
  for (const span of [ok, failed]) {
    expect(span).toMatchObject({
      name: 'local/item-code.normalize', parent_span_id: root.span_id, trace_id: root.trace_id,
      attributes: {
        'sentry.op': { value: 'exact.module' }, 'code.namespace': { value: 'local/item-code' },
        'code.function.name': { value: 'normalize' },
      },
    });
  }
  expect(failed.attributes['sentry.status.message'].value).toBe('internal_error');
  const event = items.find(([h]) => h.type === 'event')[1];
  expect(event.contexts.trace.span_id).toBe(failed.span_id);
  expect(event.contexts.exact_module).toEqual(itemCode);
  expect(event.fingerprint).toEqual(['exact.module', 'local/item-code', 'normalize']);
  expect(event.breadcrumbs.map(item => item.level)).toEqual(['info', 'error']);
  expect(event.exception.values.at(-1).stacktrace.frames.at(-1).filename).toBe('calls.test.mjs');
  expect(JSON.stringify(items)).not.toMatch(/private|sensitive/i);
});

test('module reporting is explicit, avoids recursion and preserves the original rejection', async () => {
  const { reporter, items } = await readyReceiver();
  const error = new Error('private');
  const reject = async () => { throw error; };
  const recorder = { ...reporter, addBreadcrumb: reject };
  for (const captureFailures of [undefined, { ...reporter, beforeSend: () => null }, { captureException: reject }]) {
    await expect(traceModule(recorder, { module: '@exact/device', method: 'read', captureFailures }, reject))
      .rejects.toBe(error);
  }
  for (const invalid of [
    { module: 'local/reporter' }, { method: 'get?private' }, { module: 'missing' }, { module: 'local/../wrong' },
  ]) {
    const call = { ...itemCode, ...invalid, captureFailures: reporter };
    expect(await traceModule(reporter, call, async () => 42)).toBe(42);
    await expect(traceModule(reporter, call, () => { throw error; })).rejects.toBe(error);
  }
  await reporter.destroy();
  expect(spans(items)).toHaveLength(3);
  expect(items.some(([header]) => header.type === 'event')).toBe(false);
});

test('a Supabase query keeps its result, reports a resolved error and does not inspect returned rows', async () => {
  const { reporter, items } = await readyReceiver();
  const original = { message: 'private database message', details: 'private database data' };
  const query = { system: 'supabase', schema: 'public', table: 'orders' };
  let reads = 0;
  const reply = (status, error) => ({ status, error, get data() { reads++; throw new Error('private row'); } });
  const captureFailures = {
    ...reporter, beforeSend(event, thrown) { expect(thrown).toBe(original); return event; },
  };
  await withTrace(reporter, { name: 'Checkout', operation: 'ui.action' }, async parent => {
    const options = { ...query, parent, captureFailures, body: 'private', filters: ['private'] };
    for (const [operation, response] of [['select', reply(200, null)], ['update', reply(403, original)]]) {
      const builder = { then(resolve) { resolve(response); } };
      expect(await traceQuery(reporter, { ...options, operation }, () => builder)).toBe(response);
    }
  });
  await reporter.destroy();
  expect(reads).toBe(0);
  const [read, failed, parent] = spans(items);
  expect(read.parent_span_id).toBe(parent.span_id);
  expect(failed.parent_span_id).toBe(parent.span_id);
  expect(failed.attributes['sentry.status.message'].value).toBe('permission_denied');
  expect(failed.attributes['sentry.op'].value).toBe('db');
  expect(failed.attributes['db.operation.name'].value).toBe('UPDATE');
  expect(failed.attributes['db.query.summary'].value).toBe('UPDATE public.orders');
  expect(failed.attributes['db.system'].value).toBe('postgresql');
  const events = items.filter(([header]) => header.type === 'event');
  expect(events).toHaveLength(1);
  const [, event] = events[0];
  expect(event.exception.values.at(-1).type).toBe('DatabaseError');
  expect(event.exception.values.at(-1).stacktrace.frames.at(-1).filename).toBe('calls.test.mjs');
  expect(event.fingerprint).toEqual(['db', 'postgresql', 'update', 'public.orders']);
  expect(event.contexts.trace.span_id).toBe(failed.span_id);
  expect(event.breadcrumbs.map(item => item.category)).toEqual(['db.select', 'db.update']);
  expect(JSON.stringify(items)).not.toContain('private');
});

test('query reporting is optional and a reporting failure preserves the rejected value', async () => {
  const { reporter, items } = await readyReceiver();
  const error = new Error('private');
  const base = { system: 'sqlite', operation: 'insert', table: 'orders' };
  const reject = () => { throw error; };
  const broken = { captureException() { throw new Error('report failed'); } };
  await expect(traceQuery(reporter, base, reject)).rejects.toBe(error);
  await expect(traceQuery(reporter, { ...base, captureFailures: broken }, reject)).rejects.toBe(error);
  await expect(traceQuery(reporter, { ...base, captureFailures: reporter }, reject)).rejects.toBe(error);
  const row = { status: 403, error };
  expect(await traceQuery(reporter, { ...base, system: 'mysql', captureFailures: reporter }, () => row)).toBe(row);
  await reporter.destroy();
  expect(spans(items)).toHaveLength(4);
  expect(items.filter(([h]) => h.type === 'event')).toHaveLength(1);
  expect(JSON.stringify(items)).not.toContain('private');
});

test('unsafe query descriptions bypass telemetry and unreadable provider metadata preserves the result', async () => {
  const { reporter, items } = await readyReceiver();
  const base = { system: 'supabase', operation: 'delete', table: 'cart', captureFailures: reporter };
  const result = { get error() { throw new Error('private'); } };
  let calls = 0;
  for (const change of [
    { system: 'private' }, { operation: 'private' }, { table: 'cart where token=private' },
    { schema: 'x.private' }, { table: 'a'.repeat(64) }, { schema: '' }, {},
  ]) {
    expect(await traceQuery(reporter, { ...base, ...change }, () => { calls++; return result; })).toBe(result);
  }
  expect(calls).toBe(7);
  await reporter.destroy();
  expect(spans(items).map(s => s.name)).toEqual(['DELETE cart']);
  expect(items.some(([h]) => h.type === 'event')).toBe(false);
  expect(JSON.stringify(items)).not.toContain('private');
});
