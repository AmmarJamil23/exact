import { expect, test } from 'bun:test';
import { traceModule, withTrace } from '../report.ts';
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
