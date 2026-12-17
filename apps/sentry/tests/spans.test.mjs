import { expect, test } from 'bun:test';
import { getSpanStatusFromHttpCode } from '@sentry/core';
import { reportAction, reportFields, suppressTracing, traceRequest, withScope, withTrace } from '../report.ts';
import { defaults, readyReceiver, receiver } from './receiver.mjs';

const root = { name: 'Cart', operation: 'checkout' };
const spans = items => items.filter(([header]) => header.type === 'span').flatMap(([, data]) => data.items);

test('every HTTP response maps to the same status as the pinned Sentry SDK', async () => {
  let result;
  const recorder = {
    async beginTrace() { return {}; },
    async finishTrace(value) { result = value; },
  };
  const request = { method: 'GET', route: '/cart', url: 'https://example.test/cart', trustedOrigins: [] };
  for (let status = 100; status < 600; status++) {
    await traceRequest(recorder, request, async () => ({ status }));
    expect(result.status).toBe(getSpanStatusFromHttpCode(status).message ?? 'ok');
    expect(result.attributes.numbers).toEqual([{ key: 'http.response.status_code', value: status }]);
  }
  for (const status of [0, 99, 600, 401.25, NaN, Infinity]) {
    await traceRequest(recorder, request, async () => ({ status }));
    expect(result.status).toBe('internal_error');
    expect(result.attributes.numbers).toEqual([]);
  }
});

test('explicit statuses preserve cancellation, timeouts and errors without arbitrary messages', async () => {
  const { reporter, items } = await readyReceiver();
  const statuses = ['cancelled', 'deadline_exceeded', 'unauthenticated', 'permission_denied', 'not_found',
    'resource_exhausted', 'invalid_argument', 'unimplemented', 'unavailable', 'internal_error', 'unknown_error',
    'already_exists', 'failed_precondition', 'aborted', 'out_of_range', 'data_loss'];
  for (const status of statuses) {
    const result = await withTrace(reporter, { ...root, name: status }, (_, outcome) => {
      outcome.status = status;
      return 7;
    });
    expect(result).toBe(7);
  }
  const trace = await reporter.beginTrace(root);
  await expect(reporter.finishTrace({ trace, status: 'private' })).rejects.toThrow('Invalid span status');
  await reporter.finishTrace({ trace, status: 'ok' });
  const error = new Error('never serialized');
  for (const [name, status] of [['Unexpected', 'ok'], ['Cancel', 'cancelled'], ['Invalid', 'private']]) {
    await expect(withTrace(reporter, { ...root, name }, (_, outcome) => {
      outcome.status = status;
      throw error;
    })).rejects.toBe(error);
  }
  await reporter.destroy();
  const all = spans(items);
  expect(all).toHaveLength(statuses.length + 4);
  expect(JSON.stringify(all)).not.toMatch(/private|never serialized/);
  const byName = name => all.find(s => s.name === name);
  const reason = name => byName(name).attributes['sentry.status.message'].value;
  for (const status of statuses) {
    expect(reason(status)).toBe(status);
    expect(byName(status).status).toBe(status === 'cancelled' ? 'ok' : 'error');
  }
  expect(reason('Unexpected')).toBe('internal_error');
  expect(reason('Cancel')).toBe('cancelled');
  expect(reason('Invalid')).toBe('internal_error');
});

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
  await reporter.finishTrace({ trace, status: 'ok', attributes: reportFields({ stage: 'done' }) });
  await expect(update({ price: 0 })).rejects.toThrow();
  await reporter.finishTrace({ trace: parent, status: 'ok' });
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

test('suppression keeps errors and breadcrumbs without affecting sibling work or sending headers', async () => {
  const { reporter, items } = await readyReceiver();
  const request = { method: 'GET', route: '/cart', url: 'https://shop.test/cart', trustedOrigins: ['https://shop.test'] };
  const original = new Error('private');
  await withTrace(reporter, root, async parent => {
    const [ignored, sent] = await Promise.all([
      suppressTracing(reporter, silent => withScope(silent, async scoped => {
        scoped.scope.setTag('mode', 'quiet');
        const failed = await traceRequest(scoped, { ...request, captureFailures: scoped, parent }, async (_, headers) => {
          expect(headers).toBeNull();
          return { status: 502 };
        });
        expect(failed.status).toBe(502);
        return reportAction(scoped, { name: 'Retry', operation: 'cart.retry', parent },
          () => { throw original; }, (id, trace) => ({ id, trace }));
      })),
      withTrace(reporter, { name: 'Refresh', operation: 'cart.refresh', parent }, trace => trace),
    ]);
    expect(ignored.id).toHaveLength(32);
    expect(ignored.trace).toBeNull();
    expect(sent.traceId).toBe(parent.traceId);
    expect(sent.sampled).toBe(true);
  });
  await reporter.destroy();
  expect(spans(items)).toHaveLength(2);
  const events = items.filter(([header]) => header.type === 'event').map(([, data]) => data);
  expect(events).toHaveLength(2);
  for (const event of events) {
    expect(event.tags.mode).toBe('quiet');
    expect(event.breadcrumbs[0].category).toBe('http');
  }
  expect(events[0].exception.values.at(-1).type).toBe('HttpClientError');
  expect(events[1].exception.values.at(-1).type).toBe('ActionError');
});

test('nested suppression never starts a span and preserves sync and async returns', async () => {
  const calls = [];
  const recorder = { beginTrace() { calls.push('begin'); }, finishTrace() { calls.push('end'); } };
  const original = new Error('workflow failed');
  expect(suppressTracing(recorder, () => 3)).toBe(3);
  expect(() => suppressTracing(recorder, () => { throw original; })).toThrow(original);
  await expect(suppressTracing(recorder, quiet => suppressTracing(quiet, inner => withTrace(inner, root, async () => {
    throw original;
  })))).rejects.toBe(original);
  expect(calls).toEqual([]);
});

test('a root sampler can change the sdk rate without splitting a trace', async () => {
  const { reporter, items } = await readyReceiver();
  const seen = [];
  let sampled = 0;
  for (const rate of [true, false, 0, 1, 0.35, null, NaN, Infinity, -1, 1.5, '1', 'throw']) {
    const recorder = {
      ...reporter,
      tracesSampler(context) {
        seen.push(context);
        if (rate === 'throw') throw new Error('private');
        return rate;
      },
    };
    await withTrace(recorder, root, async trace => {
      const headers = await recorder.traceHeaders({ trace });
      if (rate === 0.35) expect(headers.baggage).toContain('sentry-sample_rate=0.35');
      else expect(trace.sampled).toBe(rate === null || rate === 1 || rate === true);
      if (trace.sampled) sampled++;
      expect(headers.sentryTrace).toEndWith(trace.sampled ? '-1' : '-0');
      await withTrace(recorder, { name: 'Confirm', operation: 'pay', parent: trace }, child => {
        expect(child.sampled).toBe(trace.sampled);
        expect(child.traceId).toBe(trace.traceId);
      });
    });
  }
  expect(seen).toEqual(Array(12).fill(root));
  await reporter.destroy();
  const sent = spans(items);
  expect(sent).toHaveLength(sampled * 2);
  expect(sent.filter(item => item.name === root.name)).toHaveLength(sampled);
  expect(JSON.stringify(items)).not.toContain('private');
});

test('a deployment veto and explicit upstream decisions take precedence over local sampling', async () => {
  for (const tracesSampleRate of [0, 1]) {
    const { reporter, items } = receiver();
    await reporter.initialize({ deployment: { ...defaults, tracesSampleRate } });
    const remote = { traceId: 'a'.repeat(32), parentSpanId: 'b'.repeat(16) };
    const called = [];
    for (const sampled of [true, false, null]) {
      const recorder = { ...reporter, tracesSampler(ctx) { called.push(ctx); return !sampled; } };
      await withTrace(recorder, { ...root, remote: { ...remote, sampled } }, trace => {
        expect(trace.sampled).toBe(tracesSampleRate > 0 && sampled !== false);
        expect(trace.traceId).toBe(remote.traceId);
      });
    }
    expect(called).toEqual([root]);
    const trace = await reporter.beginTrace({ ...root, sampleRate: 1 });
    expect(trace.sampled).toBe(tracesSampleRate === 1);
    for (const sampleRate of [-0.1, NaN, '0', Infinity, 1.25]) {
      await expect(reporter.beginTrace({ ...root, sampleRate })).rejects.toThrow('sample rate');
    }
    await expect(reporter.beginTrace({ ...root, parent: trace, sampleRate: 1 })).rejects.toThrow('sample rate');
    const upstream = { ...remote, sampled: false };
    await expect(reporter.beginTrace({ ...root, remote: upstream, sampleRate: 1 })).rejects.toThrow('sample rate');
    await reporter.finishTrace({ trace, status: 'ok' });
    await reporter.destroy();
    expect(spans(items)).toHaveLength(tracesSampleRate ? 3 : 0);
  }
});

const spanEnvelopes = envelopes => envelopes.filter(([, items]) => items.some(([item]) => item.type === 'span'));

test('span envelopes name their trace on every flush path, so a hosted server keeps the spans', async () => {
  const { reporter, envelopes } = await readyReceiver();
  const expected = trace => ({
    trace_id: trace.traceId, public_key: 'public', environment: 'test', transaction: 'Cart', sampled: 'true',
  });
  // the sdk's timer sends a finished trace.
  const timed = await reporter.beginTrace(root);
  await reporter.finishTrace({ trace: timed, status: 'ok', attributes: null });
  await new Promise(resolve => setTimeout(resolve, 650));
  expect(spanEnvelopes(envelopes)).toHaveLength(1);
  expect(spanEnvelopes(envelopes)[0][0].trace).toMatchObject(expected(timed));
  // an explicit flush sends a finished child while its root is still open.
  const open = await reporter.beginTrace(root);
  const child = await reporter.beginTrace({ name: 'Load prices', operation: 'http.client', parent: open });
  await reporter.finishTrace({ trace: child, status: 'ok', attributes: null });
  await reporter.flush({ timeoutMs: 1000 });
  expect(spanEnvelopes(envelopes)).toHaveLength(2);
  expect(spanEnvelopes(envelopes)[1][0].trace).toMatchObject(expected(open));
  // the open root still propagates its trace to a server after that flush.
  const { baggage } = await reporter.traceHeaders({ trace: open });
  expect(baggage).toContain('sentry-trace_id=' + open.traceId);
  expect(baggage).toContain('sentry-public_key=public');
  // shutdown sends the rest.
  await reporter.finishTrace({ trace: open, status: 'ok', attributes: null });
  await reporter.destroy();
  expect(spanEnvelopes(envelopes)).toHaveLength(3);
  expect(spanEnvelopes(envelopes)[2][0].trace).toMatchObject(expected(open));
});
