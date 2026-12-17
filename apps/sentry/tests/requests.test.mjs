import { expect, test } from 'bun:test';
import { traceRequest } from '../report.ts';
import { readyReceiver } from './receiver.mjs';

test('requests use the same trace on the wire and report only the route template', async () => {
  const { reporter, items } = await readyReceiver();
  const request = {
    url: 'https://api.example.test/cart/123?private', method: 'GET', route: '/cart/:id',
    trustedOrigins: ['https://api.example.test'],
  };
  const response = { status: 503 };
  let headers;
  const answer = await traceRequest(reporter, request, async (url, fields) => {
    expect(url).toBe(request.url);
    headers = fields;
    return response;
  });
  expect(answer).toBe(response);
  await reporter.destroy();
  const span = items.find(([item]) => item.type === 'span')[1].items[0];
  expect(span).toMatchObject({ name: 'GET /cart/:id', status: 'error' });
  expect(span.attributes['http.response.status_code'].value).toBe(503);
  expect(headers.sentryTrace).toBe(`${span.trace_id}-${span.span_id}-1`);
  expect(headers.baggage).toContain('sentry-trace_id=' + span.trace_id);
  expect(JSON.stringify([items, headers])).not.toMatch(/private|api\.example|cart\/123/);
});

test('only an explicitly trusted authority receives tracing headers', async () => {
  const origin = 'https://api.example.test';
  let calls = 0;
  const recorder = {
    async beginTrace() { return {}; },
    async finishTrace() {},
    async traceHeaders() { calls++; return { sentryTrace: 'unexpected' }; },
  };
  for (const url of [origin + '.other', origin + ':8443', origin + '@other/', origin + '\\other/',
    'http://api.example.test/', '/relative', 'https://other.test/' + origin, 'https://other.test/']) {
    const request = { url, method: 'GET', route: '/cart', trustedOrigins: [origin] };
    await traceRequest(recorder, request, async (_, headers) => {
      expect(headers).toBeNull();
      return { status: 200 };
    });
  }
  expect(calls).toBe(0);
});

test('failed requests report only opted-in targets, route templates and selected statuses', async () => {
  const { reporter, items } = await readyReceiver();
  const origin = 'https://api.example.test';
  const request = {
    method: 'GET', route: '/orders/:id', url: origin + '/orders/218?private', trustedOrigins: [origin],
    captureFailures: { captureException: reporter.captureException },
  };
  for (const [status, override] of [
    [200, {}], [500, {}], [599, {}], [404, {}],
    [503, { url: origin + '.foreign/private' }], [503, { captureFailures: undefined }],
    [503, { route: '//private/path' }], [503, { method: 'GET private' }], [503, { route: '/?private' }],
    ...[401, 404, 408, 429, 500].map(code => [code, {
      captureFailures: { ...request.captureFailures, statusCodes: [401, [404, 408]] },
    }]),
  ]) {
    const response = { status, body: 'private', headers: { cookie: 'private' } };
    expect(await traceRequest(reporter, { ...request, ...override }, async () => response)).toBe(response);
  }
  await reporter.destroy();
  const events = items.filter(([h]) => h.type === 'event').map(([, e]) => e);
  const spans = items.filter(([h]) => h.type === 'span').flatMap(([, data]) => data.items);
  expect(events.map(e => e.contexts.response.status_code)).toEqual([500, 599, 401, 404, 408]);
  for (const event of events) {
    const { trace, response } = event.contexts;
    const span = spans.find(item => item.span_id === trace.span_id);
    expect(span.trace_id).toBe(trace.trace_id);
    expect(span.attributes['http.response.status_code'].value).toBe(response.status_code);
    expect(event.fingerprint).toEqual(['http.client', 'GET', request.route, String(response.status_code)]);
    expect(event.request).toEqual({ method: 'GET', url: request.route });
    expect(event.exception.values[0]).toMatchObject({
      type: 'HttpClientError', mechanism: { type: 'auto.http.client.exact', handled: true, synthetic: true },
    });
  }
  expect(JSON.stringify(items)).not.toMatch(/private|api\.example|orders\/218/);
});

test('a failed request keeps its response when both tracing and capture fail', async () => {
  const unavailable = async () => { throw new Error('recorder failed'); };
  const origin = 'https://api.example.test';
  const recorder = { beginTrace: unavailable, finishTrace: unavailable, traceHeaders: unavailable };
  const events = [];
  const request = {
    method: 'POST', route: '/order', url: origin, trustedOrigins: [origin],
    captureFailures: { async captureException(event) { events.push(event); await unavailable(); } },
  };
  const response = { status: 503 };
  expect(await traceRequest(recorder, request, async () => response)).toBe(response);
  expect(events).toHaveLength(1);
  expect(events[0].details.trace).toBeNull();
});

test('network failures are opt-in and share a group without the raw error or a fictitious response', async () => {
  const { reporter, items } = await readyReceiver();
  const origin = 'https://api.example.test';
  const problem = new Error('private address');
  const seen = [];
  const captureFailures = {
    captureException: reporter.captureException, networkErrors: true,
    beforeSend(event, original) { seen.push(original); return event; },
  };
  const request = {
    method: 'POST', route: '/orders/:id', url: origin + '/orders/218?private', trustedOrigins: [origin], captureFailures,
  };
  for (const override of [
    {}, { url: origin + '.other' }, { route: '/?private' },
    { captureFailures: { ...captureFailures, networkErrors: false } },
  ]) {
    const target = { ...request, ...override };
    await expect(traceRequest(reporter, target, async () => { throw problem; })).rejects.toBe(problem);
    const response = { status: 0, body: 'private' };
    expect(await traceRequest(reporter, target, async () => response)).toBe(response);
  }
  expect(seen).toEqual([problem, undefined]);
  await reporter.destroy();
  const events = items.filter(([h]) => h.type === 'event').map(([, d]) => d);
  const spans = items.filter(([h]) => h.type === 'span').flatMap(([, d]) => d.items);
  expect(events).toHaveLength(2);
  for (const event of events) {
    expect(event.contexts.response).toBeUndefined();
    expect(event.exception.values[0].value).toBe('Network failure for POST /orders/:id');
    expect(event.fingerprint).toEqual(['http.client', 'POST', '/orders/:id', 'network']);
    const span = spans.find(s => s.span_id === event.contexts.trace.span_id);
    expect(span.status).toBe('error');
    expect(span.attributes['http.response.status_code']).toBeUndefined();
  }
  expect(JSON.stringify(items)).not.toMatch(/private|api\.example|orders\/218/);
});

test('filtering or failing to capture a rejection keeps the original value', async () => {
  const { reporter, items } = await readyReceiver();
  const origin = 'https://api.example.test';
  const original = { name: 'AbortError' };
  let attempts = 0;
  for (const drop of [true, false]) {
    const request = {
      method: 'GET', route: '/cart', url: origin, trustedOrigins: [origin],
      captureFailures: {
        networkErrors: true,
        beforeSend: (event, error) => drop && error === original ? null : event,
        captureException() { attempts++; throw new Error('unavailable'); },
      },
    };
    await expect(traceRequest(reporter, request, () => { throw original; })).rejects.toBe(original);
  }
  await reporter.destroy();
  expect(attempts).toBe(1);
  expect(items.some(([h]) => h.type === 'event')).toBe(false);
});

test('request history only includes safe templates from trusted origins and explicit recorders', async () => {
  const { reporter, items } = await readyReceiver();
  const origin = 'https://api.example.test';
  const request = { method: 'GET', route: '/cart/:id', url: origin + '/cart/218?private', trustedOrigins: [origin] };
  const send = async () => ({ status: 200 });
  await traceRequest({ ...reporter, addBreadcrumb: undefined }, request, send);
  await traceRequest(reporter, { ...request, trustedOrigins: [] }, send);
  await traceRequest(reporter, { ...request, route: '/cart?private' }, send);
  expect(await reporter.getBreadcrumbs()).toEqual([]);
  await traceRequest(reporter, request, send);
  await traceRequest(reporter, request, async () => ({ status: 404 }));
  const error = new Error('private');
  await expect(traceRequest(reporter, request, async () => { throw error; })).rejects.toBe(error);
  await traceRequest(reporter, { ...request, captureFailures: reporter }, async () => ({ status: 503 }));
  await reporter.destroy();
  const event = items.find(([h]) => h.type === 'event')[1];
  expect(event.breadcrumbs.map(b => [b.level, b.data.status_code])).toEqual([
    ['info', 200], ['warning', 404], ['error', undefined], ['error', 503],
  ]);
  for (const step of event.breadcrumbs) {
    expect(step).toMatchObject({
      category: 'http', type: 'http', message: 'GET /cart/:id', data: { method: 'GET', url: '/cart/:id' },
    });
  }
  expect(JSON.stringify(items)).not.toMatch(/private|api\.example|cart\/218/);
});
