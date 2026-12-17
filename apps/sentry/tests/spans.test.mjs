import { expect, test } from 'bun:test';
import { reportFields, withTrace } from '../report.ts';
import { readyReceiver } from './receiver.mjs';

const root = { name: 'Cart', operation: 'checkout' };
const spans = items => items.filter(([header]) => header.type === 'span').flatMap(([, data]) => data.items);

test('attributes stay on the selected span and cannot change sdk attribution', async () => {
  const { reporter, items } = await readyReceiver();
  const parent = await reporter.beginTrace(root);
  const trace = await reporter.beginTrace({ name: 'Price', operation: 'cart.price', parent });
  const fields = {
    'sentry.op': 'forged', 'sentry.profiler_id': 'forged', 'sentry.status.message': 'forged',
    'thread.id': 'forged', 'thread.name': 'forged', 'user.id': 'forged', 'report.span': 'forged',
    price: 2.75, discounted: false, stage: 'start',
  };
  const update = attributes => reporter.setSpanAttributes({ trace, attributes: reportFields(attributes) });
  await update(fields);
  await update({ price: 3 });
  for (const name of ['thread.id', 'user.id', 'sentry.op', 'report.span', 'report.trace']) {
    await expect(reporter.setMeasurement({ trace, name, value: 9 })).rejects.toThrow();
  }
  await reporter.finishTrace({ trace, failed: false, attributes: reportFields({ stage: 'done' }) });
  await expect(update({ price: 0 })).rejects.toThrow();
  await reporter.finishTrace({ trace: parent, failed: false });
  await reporter.destroy();
  const all = spans(items);
  expect(all).toHaveLength(2);
  expect(JSON.stringify(all)).not.toContain('forged');
  const child = all.find(span => span.span_id === trace.spanId);
  expect(child.attributes['sentry.op'].value).toBe('cart.price');
  expect(child.attributes.price.value).toBe(3);
  expect(child.attributes.stage.value).toBe('done');
  expect(child.attributes.discounted.value).toBe(false);
  const other = all.find(span => span.span_id === parent.spanId);
  for (const key of ['discounted', 'price', 'stage']) expect(other.attributes[key]).toBeUndefined();
});

test('sampling is readable on both handles and the sdk owns the decision', async () => {
  const { reporter, items } = await readyReceiver();
  for (const sampled of [true, false]) {
    const remote = { traceId: (sampled ? 'a' : 'b').repeat(32), parentSpanId: '1'.repeat(16), sampled };
    await withTrace(reporter, { ...root, remote }, async trace => {
      expect(trace.sampled).toBe(sampled);
      const parent = { ...trace, sampled: !sampled };
      const span = { name: 'Totals', operation: 'cart.total', parent };
      await withTrace(reporter, span, async child => {
        expect(child.sampled).toBe(sampled);
        const headers = await reporter.traceHeaders({ trace: child });
        expect(headers.sentryTrace).toEndWith(sampled ? '-1' : '-0');
      });
    });
  }
  await reporter.destroy();
  expect(spans(items).map(span => span.trace_id)).toEqual(['a'.repeat(32), 'a'.repeat(32)]);
});
