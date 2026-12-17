import { expect, test } from 'bun:test';
import { getActiveSpan, getClient } from '@sentry/browser';
import { createReporter } from '../modules/reporter/web/index.mjs';
import { clientOptions, defaults, readyReceiver, receiver } from './receiver.mjs';
import {
  remoteParent, reportAction, reportBreadcrumb, reportContractFailure, reportException, reportFields, reportMessage, reportingOptions,
  traceparent, traceRequest, withErrorReporting, withExpoUpdate, withTrace,
} from '../report.ts';

const anonymous = {
  tags: [], contexts: [], featureFlags: [], attachments: [], fingerprint: [], breadcrumbs: [], user: null, trace: null,
};

test('a minimal deployment records errors with fresh metadata and no optional telemetry', async () => {
  const { reporter, items } = receiver();
  const options = { dsn: clientOptions.dsn, environment: 'test' };
  const previous = reportingOptions({ ...options, tracesSampleRate: 1 });
  expect(previous.tracesSampleRate).toBe(1);
  previous.tags.push({ key: 'private', value: 'data' });
  previous.contexts.push({ name: 'private' });
  const deployment = reportingOptions(options);
  expect(deployment).toEqual({
    ...options, release: null, dist: null, trackSessions: false, sessionTrackingIntervalMillis: null, shutdownTimeout: 2000,
    maxBreadcrumbs: 100, enableAppLifecycleBreadcrumbs: false,
    maxCacheItems: null, maxQueueSize: null, webOfflineCache: true,
    sendClientReports: true, enableLogs: true, enableMetrics: true,
    errorSampleRate: 1, tracesSampleRate: 0, nativeProfileSampleRate: 0, manualProfiling: false,
    enableAppStartTracking: false, enablePreWarmedAppStartTracing: false,
    mobileViewHierarchy: false, reportAccessibilityIdentifier: false, iosScreenshots: false,
    appleMetricKit: false, enableMetricKitRawPayload: false, metricKitHangReportingMode: null,
    enableMemoryIntrospection: false, androidAnr: null,
    attachThreads: false, attachAllThreads: false,
    enableNativeCrashHandling: true, enableTombstone: true, enableHistoricalTombstoneReporting: false,
    enableAppHangTracking: true, appHangTimeoutInterval: null, enableWatchdogTerminationTracking: true,
    enableAnrFingerprinting: true,
    webProfile: null, webInteractions: false, mobileReplay: null, replaysSessionQuality: null, webReplay: null,
    tags: [], contexts: [],
  });
  await reporter.initialize({ deployment });
  const action = { name: 'Sync', operation: 'sync' };
  const id = await reportAction(reporter, action, () => { throw new Error(); }, id => id);
  await reporter.destroy();
  expect(items.map(([header]) => header.type)).toEqual(['event', 'client_report']);
  expect(items[1][1].discarded_events).toEqual([{ reason: 'sample_rate', category: 'span', quantity: 1 }]);
  expect(items[0][1]).toMatchObject({ event_id: id, environment: 'test' });
});

test('lastEventId only tracks this mount\'s returned error and message IDs until shutdown', async () => {
  const { reporter } = receiver();
  const other = await readyReceiver();
  expect(await reporter.lastEventId()).toBeNull();
  await reporter.initialize({ deployment: defaults });
  const id = await reportException(reporter, new Error());
  await reporter.feedback({ eventId: id, message: 'Follow up' });
  await withTrace(reporter, { name: 'Save', operation: 'task' }, () => 7);
  const filtered = { ...reporter, beforeSend: () => null };
  await expect(reportMessage(filtered, 'skip')).rejects.toThrow('filtered');
  expect(await reporter.lastEventId()).toBe(id);
  expect(await other.reporter.lastEventId()).toBeNull();
  const next = await reportMessage(reporter, 'Next');
  expect(next).not.toBe(id);
  expect(await reporter.lastEventId()).toBe(next);
  await reporter.shutdown();
  expect(await reporter.lastEventId()).toBeNull();
  await reporter.initialize({ deployment: { ...defaults, errorSampleRate: 0 } });
  await expect(reportMessage(reporter, 'skip')).rejects.toThrow('sampled');
  expect(await reporter.lastEventId()).toBeNull();
  await reporter.destroy();
  await other.reporter.destroy();
});

test('a caught error keeps safe frames, causes and an event ID without starting a trace', async () => {
  const { reporter, items } = await readyReceiver();
  const cause = new RangeError('private cause');
  const original = new TypeError('private value', { cause });
  original.name = 'private name';
  original.stack = 'private name: private value\n    at save (app.bundle.mjs:19:2)';
  const id = await reportException(reporter, original);
  await reportException(reporter, 'private string', {
    error: { name: 'PaymentError', message: 'Card declined', code: 42 },
    details: { level: 'warning', tags: [{ key: 'screen', value: 'cart' }] },
  });
  const dropped = { ...reporter, beforeSend: (_, value) => {
    expect(value).toBe(original);
    return null;
  } };
  await expect(reportException(dropped, original)).rejects.toThrow('filtered');
  await reporter.destroy();
  expect(items.map(([h]) => h.type)).toEqual(['event', 'event']);
  const [first, second] = items.map(([, event]) => event);
  expect(first.event_id).toBe(id);
  expect(first.exception.values.map(v => v.type)).toEqual(['RangeError', 'TypeError']);
  expect(first.exception.values.at(-1)).toMatchObject({
    value: 'Handled application error',
    mechanism: { type: 'generic', handled: true },
    stacktrace: { frames: [{ function: 'save', filename: 'app.bundle.mjs', lineno: 19, colno: 2 }] },
  });
  expect(second).toMatchObject({ level: 'warning', tags: { screen: 'cart' }, contexts: { error: { code: 42 } } });
  expect(second.exception.values.at(-1)).toEqual({
    type: 'PaymentError', value: 'Card declined', mechanism: { type: 'generic', handled: true },
  });
  expect(JSON.stringify(items)).not.toContain('private');
});

test('settled Contract failures expose a stable subject and infrastructure code without private details', async () => {
  const { reporter, items } = await readyReceiver();
  for (const code of ['offline', 'timeout', 'refused', 'shape', 'storage', 'error', 'private']) {
    const expected = code === 'private' ? 'domain' : code;
    const failure = { kind: 'write', subject: 'saved', code, message: 'private', reason: 'private' };
    const id = await reportContractFailure(reporter, failure, { level: 'warning' });
    const event = items.at(-1)[1];
    expect(event).toMatchObject({
      event_id: id, level: 'warning', tags: { 'exact.failure': expected },
      contexts: { contract: { kind: 'write', subject: 'saved', code: expected } },
      fingerprint: ['exact.contract', 'write', 'saved', expected],
    });
    expect(event.exception.values[0].stacktrace).toBeUndefined();
  }
  const failure = { kind: 'resource', subject: 'cart', code: 'timeout' };
  await expect(reportContractFailure(reporter, { ...failure, subject: 'private input' })).rejects.toThrow('name');
  await expect(reportContractFailure(reporter, { ...failure, kind: 'private' })).rejects.toThrow('name');
  await expect(reportContractFailure({ ...reporter, beforeSend: () => null }, failure)).rejects.toThrow('filtered');
  await reporter.destroy();
  expect(items).toHaveLength(7);
  expect(JSON.stringify(items)).not.toContain('private');
});

test('beforeSend can redact the final report without transmitting the original error', async () => {
  const { reporter, items } = await readyReceiver();
  const original = new Error('private error');
  const action = { name: 'Save', operation: 'save', details: { user: { email: 'private@example.test' } } };
  const recorder = {
    ...reporter,
    async beforeSend(event, thrown) {
      expect(thrown).toBe(original);
      expect(event.details.breadcrumbs.at(-1).message).toBe('Save');
      return { ...event, message: 'Retry', details: { ...event.details, user: null, breadcrumbs: [] } };
    },
  };
  const id = await reportAction(recorder, action, () => { throw original; }, id => id);
  await reportMessage({
    ...reporter, beforeSend: event => ({ ...event, message: 'Public message' }),
  }, 'private message', { level: 'warning' });
  await reporter.destroy();
  const events = items.filter(([h]) => h.type === 'event').map(([, data]) => data);
  expect(events).toHaveLength(2);
  expect(events[0].event_id).toBe(id);
  expect(events[0].exception.values.at(-1).value).toBe('Retry');
  expect(events[0].breadcrumbs ?? []).toHaveLength(0);
  expect(events[1]).toMatchObject({ level: 'warning', message: 'Public message' });
  expect(JSON.stringify(items)).not.toContain('private');
});

test('a message stack identifies its caller and leaves the session healthy', async () => {
  const { reporter, items } = receiver();
  await reporter.initialize({ deployment: { ...defaults, release: 'local', trackSessions: true } });
  const record = { ...reporter, attachStacktrace: true };
  async function purchase() { return await reportMessage(record, 'Received'); }
  const id = await purchase();
  await reportMessage({ ...record, beforeSend: event => ({ ...event, frames: [] }) }, 'Stripped');
  await reportMessage(reporter, 'Next');
  await reporter.destroy();
  const events = items.filter(([h]) => h.type === 'event').map(([, data]) => data);
  expect(events).toHaveLength(3);
  expect(events[0]).toMatchObject({ message: 'Received', level: 'info', event_id: id });
  expect(events[0].exception).toBeUndefined();
  const [thread] = events[0].threads.values;
  expect(thread).toMatchObject({ id: 0, current: true, crashed: false });
  expect(thread.stacktrace.frames.at(-1)).toMatchObject({ filename: 'reporter.test.mjs', function: 'purchase' });
  expect(events[1].threads).toBeUndefined();
  expect(events[2].threads).toBeUndefined();
  const sessions = items.filter(([h]) => h.type === 'session');
  expect(sessions.length).toBeGreaterThan(0);
  for (const [, session] of sessions) expect(session.errors).toBe(0);
});

test('a message links the private map only when it has a matching bundle frame', async () => {
  const { reporter, items } = await readyReceiver();
  const bundleDebugId = '58d1405b-46c5-4b00-b2df-815584510a3f';
  const frame = { file: 'app.92ff012a4431.mjs', functionName: 'buy', line: 3, column: 9 };
  for (const frames of [[frame], [], [{ ...frame, file: 'unrelated.js' }]]) {
    await reporter.captureMessage({ message: 'Order', details: anonymous, frames, bundleDebugId });
  }
  await reporter.destroy();
  const events = items.filter(([h]) => h.type === 'event').map(([, data]) => data);
  const path = 'app:///' + frame.file;
  expect(events[0].threads.values[0].stacktrace.frames[0].abs_path).toBe(path);
  expect(events[0].debug_meta.images).toEqual([{ type: 'sourcemap', code_file: path, debug_id: bundleDebugId }]);
  expect(events[1].debug_meta).toBeUndefined();
  expect(events[2].debug_meta).toBeUndefined();
});

test('a dropped report or a broken filter cannot trigger recovery or change the original result', async () => {
  const { reporter, items } = await readyReceiver();
  const failure = new Error('original');
  let recovered = false;
  const response = { status: 503 };
  for (const beforeSend of [() => null, async () => { throw new Error('filter'); }]) {
    const recorder = { ...reporter, beforeSend };
    const action = { name: 'Save', operation: 'save' };
    await expect(reportAction(recorder, action, () => { throw failure; }, () => { recovered = true; }))
      .rejects.toBe(failure);
    await expect(reportMessage(recorder, 'skip')).rejects.toThrow();
    const request = {
      method: 'GET', url: 'https://api.test/orders', trustedOrigins: ['https://api.test'], route: '/orders',
      captureFailures: recorder,
    };
    expect(await traceRequest(recorder, request, async () => response)).toBe(response);
  }
  await reporter.destroy();
  expect(recovered).toBe(false);
  expect(items.map(([h]) => h.type)).toEqual(['span', 'span', 'span', 'span']);
});

test('severity overrides apply only to a single error or message', async () => {
  const { reporter, items } = await readyReceiver();
  const send = level => reporter.captureMessage({ message: 'Save', details: { ...anonymous, level } });
  await expect(send('warn')).rejects.toThrow(/level/);
  const levels = ['debug', 'info', 'log', 'warning', 'error', 'fatal'];
  for (const level of levels) await send(level);
  const error = { name: 'Failure', message: 'Save failed', code: 1, frames: [], causes: [] };
  await reporter.captureException({ ...error, details: { ...anonymous, level: 'warning' } });
  await reporter.captureException({ ...error, details: anonymous });
  await send(null);
  await reporter.destroy();
  expect(items.map(([, event]) => event.level)).toEqual([...levels, 'warning', 'error', 'info']);
});

test('event extras do not set user identity or persist on a shared trace', async () => {
  const { reporter, items } = await readyReceiver();
  const trace = await reporter.beginTrace({ name: 'Review', operation: 'review' });
  const extra = { 'report.user': 'not-an-id', applied: false, count: 3 };
  await reportMessage(reporter, 'One', { trace, extra: reportFields(extra), user: { id: 'customer' } });
  await reportMessage(reporter, 'Two', { trace, extra: reportFields(extra) });
  await reportMessage(reporter, 'Three', { trace });
  await reporter.finishTrace({ trace, status: 'ok', attributes: null });
  await reporter.destroy();
  const [one, two, three] = items.filter(([h]) => h.type === 'event').map(([, data]) => data);
  expect(one.user.id).toBe('customer');
  expect(one.extra).toEqual(extra);
  expect(two.extra).toEqual(extra);
  expect(two.user?.id).toBeUndefined();
  expect(three.extra).toBeUndefined();
  expect(three.user?.id).toBeUndefined();
});

test('only explicit user fields travel with an event and never with release health', async () => {
  const { reporter, items } = receiver();
  await reporter.initialize({ deployment: { ...defaults, release: 'shop@1', trackSessions: true } });
  const data = [{ key: 'tier', value: 'silver' }];
  const user = { username: 'shopper', email: 'reporter@example.test', ipAddress: '192.0.2.29', data };
  const first = await reportMessage(reporter, 'Order', { user });
  await reportMessage(reporter, 'Review', { user: { email: user.email } });
  await reportMessage(reporter, 'Anonymous', { user: { id: '', data } });
  await reporter.feedback({ eventId: first, message: 'Test' });
  await reporter.destroy();
  const [one, two, three] = items.filter(([h]) => h.type === 'event').map(([, e]) => e);
  expect(one.user).toEqual({
    username: 'shopper', email: user.email, ip_address: user.ipAddress, data: { tier: 'silver' },
  });
  expect(two.user).toEqual({ email: user.email });
  expect(three.user).toBeUndefined();
  for (const [header, item] of items) {
    if (header.type !== 'event') expect(JSON.stringify(item)).not.toMatch(/shopper|silver|reporter@|192\.0\.2\.29/);
  }
});

test('only successful calls add steps and a failed recorder preserves the original result', async () => {
  const { reporter, items } = await readyReceiver();
  const action = { name: 'viewCart', operation: 'app.source' };
  const result = { order: 'private' };
  expect(await reportAction({ ...reporter, addBreadcrumb: undefined }, action, () => result)).toBe(result);
  expect(await reportAction({ ...reporter, addBreadcrumb() { throw new Error(); } }, action, () => result)).toBe(result);
  expect(await reportAction(reporter, action, async () => result)).toBe(result);
  const error = new Error('private');
  await expect(reportAction(reporter, { ...action, name: 'submit' }, async () => { throw error; })).rejects.toBe(error);
  expect((await reporter.getBreadcrumbs()).map(b => b.message)).toEqual(['viewCart']);
  await reporter.destroy();
  const event = items.find(([h]) => h.type === 'event')[1];
  expect(event.breadcrumbs.map(b => [b.category, b.message])).toEqual([
    ['app.source', 'viewCart'], ['ui.action', 'submit'],
  ]);
  expect(JSON.stringify(items)).not.toContain('private');
});

test('breadcrumb history is bounded, isolated and visible to the filter before capture', async () => {
  const { reporter, items } = await readyReceiver();
  const other = await readyReceiver();
  const entry = (message, extra = {}) => ({
    item: reportBreadcrumb({ category: 'step', message, ...extra }),
  });
  for (let i = 0; i < 101; i++) await reporter.addBreadcrumb(entry(String(i), { timestampMs: i }));
  const data = reportFields({ valid: false });
  const start = Date.now();
  await reporter.addBreadcrumb(entry('cart', { data }));
  data.flags[0].value = true;
  const history = await reporter.getBreadcrumbs();
  expect(history).toHaveLength(100);
  expect(history[0].message).toBe('2');
  expect(history.at(-1).timestampMs).toBeGreaterThanOrEqual(start);
  expect(history.at(-1).data.flags[0].value).toBe(false);
  history.at(-1).message = 'mutated';
  await expect(reporter.addBreadcrumb(entry('bad', { timestampMs: -1 }))).rejects.toThrow('timestamp');
  expect(await other.reporter.getBreadcrumbs()).toEqual([]);
  await reportMessage({ captureMessage: reporter.captureMessage }, 'No history');
  await reportAction({
    ...reporter,
    beforeSend(event) {
      const steps = event.details.breadcrumbs;
      expect(steps).toHaveLength(100);
      expect(steps[0].message).toBe('3');
      expect(steps.slice(-2).map(step => step.message)).toEqual(['cart', 'save']);
      return { ...event, details: { ...event.details, breadcrumbs: steps.slice(-1) } };
    },
  }, { name: 'save', operation: 'save' }, () => { throw new Error(); }, id => id);
  await reportMessage(reporter, 'With history');
  await reporter.clearBreadcrumbs();
  await reportMessage(reporter, 'Signed out');
  await reporter.addBreadcrumb(entry('new'));
  await reporter.shutdown();
  await expect(reporter.addBreadcrumb(entry('closed'))).rejects.toThrow('inactive');
  await reporter.initialize({ deployment: defaults });
  expect(await reporter.getBreadcrumbs()).toEqual([]);
  await reporter.destroy();
  await other.reporter.destroy();
  const steps = items.filter(([h]) => h.type === 'event').map(([, e]) => e.breadcrumbs ?? []);
  expect(steps.map(group => group.length)).toEqual([0, 1, 100, 0]);
  expect(steps[1][0].message).toBe('save');
  expect(steps[2].at(-1).message).toBe('cart');
});

test('typed breadcrumbs keep their original time on one event and leave space for the action', async () => {
  const { reporter, items } = await readyReceiver();
  const history = Array.from({ length: 100 }, (_, i) => ({ category: 'step', message: String(i) }));
  const typed = {
    category: 'checkout', kind: 'navigation', message: 'Viewed cart', timestampMs: 1700000000123,
    level: 'warning', data: reportFields({ stage: 'cart', redeemed: false, items: 2 }),
  };
  const details = { breadcrumbs: [...history, typed] };
  const action = { name: 'Submit', operation: 'checkout', details };
  await reportAction(reporter, action, () => { throw new Error(); }, id => id);
  await reportMessage(reporter, 'Next');
  await reporter.destroy();
  const [error, message] = items.filter(([h]) => h.type === 'event').map(([, data]) => data);
  expect(error.breadcrumbs).toHaveLength(100);
  expect(error.breadcrumbs[0].message).toBe('2');
  expect(error.breadcrumbs.at(-2)).toEqual({
    category: 'checkout', type: 'navigation', message: 'Viewed cart', timestamp: 1700000000.123,
    level: 'warning', data: { stage: 'cart', redeemed: false, items: 2 },
  });
  expect(error.breadcrumbs.at(-1)).toMatchObject({ category: 'ui.action', message: 'Submit' });
  expect(message.breadcrumbs ?? []).toHaveLength(0);
  expect(details.breadcrumbs).toHaveLength(101);
});

test('invalid breadcrumb times and severities reject before capture', async () => {
  for (const value of [Infinity, NaN, { value: 2 }, undefined]) {
    expect(() => reportFields({ value })).toThrow('finite number');
  }
  const { reporter, items } = await readyReceiver();
  const send = fields => reportMessage(reporter, 'Report', {
    breadcrumbs: [{ message: 'Retry', category: 'request', ...fields }],
  });
  for (const timestampMs of [NaN, -1, 1.2, 253402300800000]) {
    await expect(send({ timestampMs })).rejects.toThrow('timestamp');
  }
  await expect(send({ level: 'unknown' })).rejects.toThrow('level');
  await send({ level: 'critical' });
  await reporter.destroy();
  expect(items).toHaveLength(1);
  expect(items[0][1].breadcrumbs[0].level).toBe('fatal');
});

test('attachments are copied into one event and excluded from the next capture on the same trace', async () => {
  const { reporter, items } = await readyReceiver();
  const trace = await reporter.beginTrace({ name: 'Submit', operation: 'checkout' });
  const data = new Uint8Array([10, 0, 255]);
  const file = { filename: 'details.bin', contentType: 'application/octet-stream', data };
  const details = { ...anonymous, trace, attachments: [file] };
  const sent = reporter.captureMessage({ message: 'One', details });
  data.fill(1);
  const id = await sent;
  await reporter.captureMessage({ message: 'Two', details: { ...anonymous, trace } });
  await reporter.finishTrace({ trace, status: 'ok', attributes: null });
  await reporter.destroy();
  expect(items[0][1].event_id).toBe(id);
  const files = items.filter(([header]) => header.type === 'attachment');
  expect(files).toHaveLength(1);
  expect(files[0][0]).toMatchObject({ filename: file.filename, content_type: file.contentType, length: 3 });
  expect(files[0][1]).toEqual(new Uint8Array([10, 0, 255]));
});

test('attachments reject paths, active content, empty files and excess bytes before capture', async () => {
  const { reporter, items } = await readyReceiver();
  const file = { filename: 'debug.txt', contentType: 'text/plain', data: new Uint8Array([42]) };
  const send = attachments => reporter.captureMessage({ message: 'Test', details: { ...anonymous, attachments } });
  for (const change of [
    { filename: '../log' }, { filename: 'subdir/log' }, { filename: 'notes\n' }, { filename: 'a'.repeat(129) },
    { contentType: 'text/html' }, { data: new Uint8Array() }, { data: 'not bytes' },
  ]) {
    await expect(send([{ ...file, ...change }])).rejects.toThrow(/attachment/);
  }
  const limit = { ...file, data: new Uint8Array(128 * 1024) };
  await expect(send([limit, file])).rejects.toThrow(/attachment/);
  await expect(send(Array(5).fill(file))).rejects.toThrow(/attachment/);
  expect(items).toHaveLength(0);
  await send([limit]);
  await reporter.destroy();
  expect(items[1][1].length).toBe(128 * 1024);
});

test('flushing drains buffered items and leaves the reporter available', async () => {
  const { reporter, items } = await readyReceiver();
  expect(await reporter.crashedLastRun()).toBeNull();
  for (const timeoutMs of [NaN, 0, -1, 1.5, 10_001]) {
    await expect(reporter.flush({ timeoutMs })).rejects.toThrow();
  }
  await reporter.flush({ timeoutMs: 500 });
  expect(items).toHaveLength(0);
  await reporter.log({ level: 'info', message: 'Before update', attributes: null, trace: null });
  await reporter.metric({ kind: 'count', name: 'update', value: 1, attributes: null, trace: null });
  await reporter.flush({ timeoutMs: 500 });
  expect(items.map(([item]) => item.type).sort()).toEqual(['log', 'trace_metric']);
  const id = await reporter.captureMessage({ message: 'Restart pending', details: anonymous });
  await reporter.destroy();
  expect(items.at(-1)[1].event_id).toBe(id);
});

test('no operation can start reporting before initialization or after unmount', async () => {
  const { reporter, items } = receiver();
  async function inactive() {
    expect(await reporter.isEnabled()).toBe(false);
    const details = anonymous;
    const fields = { name: 'Save', attributes: null, message: 'Early', details };
    await expect(reporter.beginTrace({ name: 'Save', operation: 'task' })).rejects.toThrow('inactive');
    await expect(reporter.captureMessage(fields)).rejects.toThrow('inactive');
    await expect(reporter.captureException({ ...fields, frames: [], causes: [] })).rejects.toThrow('inactive');
    await expect(reporter.log({ ...fields, level: 'info' })).rejects.toThrow('inactive');
    await expect(reporter.metric({ ...fields, kind: 'count', value: 1 })).rejects.toThrow('inactive');
    await expect(reporter.feedback({ message: 'Note', eventId: null })).rejects.toThrow('inactive');
    expect(await reportAction(reporter, { name: 'Save', operation: 'task' }, () => 7)).toBe(7);
    const failure = new Error('Save failed');
    await expect(reportAction(reporter, { name: 'Save', operation: 'task' }, () => { throw failure; }))
      .rejects.toBe(failure);
    expect(items).toHaveLength(0);
  }
  await inactive();
  await reporter.initialize({ deployment: defaults });
  expect(await reporter.isEnabled()).toBe(true);
  await reporter.destroy();
  await inactive();
  await expect(reporter.initialize({ deployment: defaults })).rejects.toThrow('destroyed');
});

test('shutdown drains a mount once and rejects its old traces after restarting', async () => {
  const { reporter, items } = receiver();
  const other = await readyReceiver();
  await reporter.shutdown();
  await reporter.initialize({ deployment: {
    ...defaults, release: 'shop@1', trackSessions: true, tags: [{ key: 'first', value: 'yes' }],
  } });
  const trace = await reporter.beginTrace({ name: 'Save', operation: 'task' });
  await reporter.log({ level: 'info', message: 'Pending', trace, attributes: null });
  const closed = reporter.shutdown();
  expect(await reporter.isEnabled()).toBe(false);
  await Promise.all([closed, reporter.shutdown()]);
  await expect(reporter.captureMessage({ message: 'No', details: anonymous })).rejects.toThrow('inactive');
  expect(await other.reporter.isEnabled()).toBe(true);
  await other.reporter.captureMessage({ message: 'Separate', details: anonymous });
  await other.reporter.destroy();
  expect(other.items).toHaveLength(1);
  await reporter.initialize({ deployment: { ...defaults, release: 'shop@2' } });
  await expect(reporter.traceHeaders({ trace })).rejects.toThrow('Inactive trace');
  await reporter.captureMessage({ message: 'New', details: anonymous });
  await reporter.destroy();
  const find = type => items.filter(([h]) => h.type === type).map(([, data]) => data);
  expect(find('session').map(item => item.status)).toEqual(['ok', 'exited']);
  expect(find('span')[0].items[0].attributes['sentry.status.message'].value).toBe('cancelled');
  expect(find('log')[0].items[0].body).toBe('Pending');
  expect(find('event')).toHaveLength(1);
  expect(find('event')[0].release).toBe('shop@2');
  expect(find('event')[0].tags?.first).toBeUndefined();
});

test('startup sets release metadata once per app without sending anything', async () => {
  const { reporter, items } = receiver();
  const deployment = {
    ...clientOptions,
    environment: 'staging', release: 'shop@1.0', dist: '12', trackSessions: false, contexts: [],
    tags: [{ key: 'expo-update-id', value: 'checkout-test' }],
  };
  await reporter.initialize({ deployment });
  await reporter.initialize({ deployment });
  expect(items).toHaveLength(0);
  const eventId = await reporter.captureMessage({ message: 'Ready', details: anonymous });
  await reporter.feedback({ eventId, message: 'OK' });
  await reporter.destroy();
  expect(items).toHaveLength(2);
  for (const [, event] of items) {
    expect(event).toMatchObject({
      release: 'shop@1.0', dist: '12', environment: 'staging', tags: { 'expo-update-id': 'checkout-test' },
    });
    expect(event.user?.id).toBeUndefined();
  }
});

test('rejects invalid hang sampling rates before starting the client', async () => {
  const { reporter, items } = receiver();
  const deployment = { ...clientOptions, tags: [], contexts: [] };
  const rates = { nonFatalSampleRate: 1, profileSampleRate: 0 };
  for (const key of Object.keys(rates)) {
    for (const value of [-0.01, 1.01, NaN, Infinity]) {
      const androidAnr = { ...rates, [key]: value };
      await expect(reporter.initialize({ deployment: { ...deployment, androidAnr } }))
        .rejects.toThrow('Invalid sample rate');
    }
  }
  for (const mode of ['', 'graph', 'LEGACY', 1, true]) {
    await expect(reporter.initialize({ deployment: { ...deployment, metricKitHangReportingMode: mode } }))
      .rejects.toThrow('Invalid MetricKit hang mode');
    expect(await reporter.isEnabled()).toBe(false);
  }
  for (const metricKitHangReportingMode of ['legacy', 'flamegraphAttachment']) {
    await reporter.initialize({ deployment: {
      ...deployment, androidAnr: rates, appleMetricKit: true, metricKitHangReportingMode, enableMetricKitRawPayload: true,
    } });
    await reporter.shutdown();
  }
  await reporter.destroy();
  expect(items).toHaveLength(0);
});

test('hang settings keep platform units explicit and preserve the SDK thresholds when omitted', async () => {
  const { reporter } = receiver();
  const rates = { nonFatalSampleRate: 1, profileSampleRate: 0 };
  const options = { ...defaults, androidAnr: rates };
  expect(reportingOptions(options).androidAnr).toEqual({ ...rates, nonFatalThresholdMs: null });
  for (const seconds of [0, -1, 0.099, NaN, Infinity, 2 ** 31]) {
    const deployment = reportingOptions({ ...options, appHangTimeoutInterval: seconds });
    await expect(reporter.initialize({ deployment })).rejects.toThrow('Invalid hang timeout');
  }
  for (const ms of [0, 299, 333.3, NaN, Infinity, 2 ** 53]) {
    const deployment = reportingOptions({ ...defaults, androidAnr: { ...rates, nonFatalThresholdMs: ms } });
    await expect(reporter.initialize({ deployment })).rejects.toThrow('Invalid ANR threshold');
  }
  expect(await reporter.isEnabled()).toBe(false);
  const deployment = reportingOptions({
    ...defaults, androidAnr: { ...rates, nonFatalThresholdMs: 300 },
    appHangTimeoutInterval: 0.1, enableWatchdogTerminationTracking: false,
    enableAppHangTracking: false, enableAnrFingerprinting: false,
  });
  expect(deployment.androidAnr.nonFatalThresholdMs).toBe(300);
  await reporter.initialize({ deployment });
  await reporter.destroy();
});

test('all three providers check the same public DSN syntax', async () => {
  const source = file => Bun.file(new URL('../modules/reporter/' + file, import.meta.url)).text();
  const web = await source('web/index.mjs');
  const pattern = /const destination = \/\^(.+)\$\/;/.exec(web)?.[1].replaceAll('\\/', '/');
  expect(pattern).toBeTruthy();
  expect(await source('apple/Reporter.swift')).toContain('#"^' + pattern + '\\z"#');
  expect(await source('android/Reporter.kt')).toContain('Regex("""' + pattern + '""")');
});

test('one client owns a public destination until shutdown', async () => {
  const endpoints = [];
  const reporter = createReporter(options => {
    endpoints.push(new URL(options.url));
    return { send: async () => ({ statusCode: 200 }), flush: async () => true };
  });
  const init = dsn => reporter.initialize({ deployment: { ...defaults, dsn } });
  const hosted = 'https://test@ingest.example.org/prefix/123';
  for (const dsn of [
    '', undefined, 'http://public@ingest.example.org/1', 'https://key:secret@ingest.example.org/1',
    'http://public@127.0.0.1.evil.example.org/1', 'http://public@127.0.0.1:77777/1',
    hosted + '?token=private', hosted + '\n', 'https://public@ingest.example.org',
  ]) {
    await expect(init(dsn)).rejects.toThrow();
    expect(await reporter.isEnabled()).toBe(false);
  }
  expect(endpoints).toEqual([]);
  await init(hosted);
  await init(hosted);
  await expect(init(defaults.dsn)).rejects.toThrow('already active');
  await reporter.shutdown();
  await init(defaults.dsn);
  await reporter.destroy();
  expect(endpoints.map(url => url.origin + url.pathname)).toEqual([
    'https://ingest.example.org/prefix/api/123/envelope/', 'http://127.0.0.1:48761/api/1/envelope/',
  ]);
});

test('sampling out errors and messages preserves traces, feedback and application failures', async () => {
  const { reporter, items } = receiver();
  await reporter.initialize({ deployment: { ...defaults, errorSampleRate: 0 } });
  const failure = new Error('expired');
  await expect(reportAction(reporter, { name: 'Pay', operation: 'checkout' }, () => { throw failure; }))
    .rejects.toBe(failure);
  await expect(reporter.captureMessage({ message: 'Away', details: anonymous })).rejects.toThrow('sampled out');
  await reporter.feedback({ message: 'Standalone', eventId: null });
  await reporter.destroy();
  expect(items.map(([header]) => header.type).sort()).toEqual(['client_report', 'feedback', 'span']);
  const report = items.find(([header]) => header.type === 'client_report')[1];
  expect(report.discarded_events).toEqual([{ category: 'error', quantity: 2, reason: 'sample_rate' }]);
});

test('sampling out a trace keeps the error and forwards the sampling decision', async () => {
  const { reporter, items } = receiver();
  const deployment = {
    environment: 'test', release: 'shop@1', dist: null, tags: [], contexts: [], trackSessions: false,
    ...clientOptions, tracesSampleRate: 0,
  };
  for (const field of ['errorSampleRate', 'tracesSampleRate', 'nativeProfileSampleRate']) {
    for (const value of [-0.1, 1.1, NaN]) {
      await expect(reporter.initialize({ deployment: { ...deployment, [field]: value } })).rejects.toThrow();
    }
  }
  await reporter.initialize({ deployment });
  const failure = new Error('expired');
  let header;
  await expect(reportAction(reporter, { name: 'Pay', operation: 'task' }, async trace => {
    header = await reporter.traceHeaders({ trace });
    throw failure;
  })).rejects.toBe(failure);
  await reporter.destroy();
  const event = items.find(([header]) => header.type === 'event')[1];
  expect(header.sentryTrace).toBe(event.contexts.trace.trace_id + '-' + event.contexts.trace.span_id + '-0');
  expect(items.filter(([header]) => header.type === 'span')).toHaveLength(0);
});

test('screen timing uses the recorded frames and stays independent of an overlapping action', async () => {
  const { reporter, items } = receiver();
  await reporter.initialize({ deployment: reportingOptions({
    ...defaults, enableAppStartTracking: true, enablePreWarmedAppStartTracing: true,
  }) });
  const epochAtZero = Date.now() - 1000;
  const trace = await reporter.beginTrace({ name: 'Action', operation: 'task' });
  const launch = {
    name: 'Checkout', epochAtZero, startedAt: null, initialAt: epochAtZero + 35, fullAt: epochAtZero + 230,
  };
  await reporter.reportDisplay(launch);
  await reporter.reportDisplay({
    ...launch, name: 'Detail', startedAt: epochAtZero + 250,
    initialAt: epochAtZero + 311, fullAt: epochAtZero + 587,
  });
  await reporter.finishTrace({ trace, status: 'ok', attributes: null });
  await reporter.destroy();
  const spans = items.filter(([h]) => h.type === 'span').flatMap(([, data]) => data.items);
  expect(spans).toHaveLength(7);
  for (const [name, start, initial, full] of [['Checkout', 0, 35, 230], ['Detail', 250, 61, 337]]) {
    const root = spans.find(item => item.name === name);
    expect(Object.keys(root.attributes).some(key => key.startsWith('app_start_'))).toBe(false);
    expect(root.trace_id).not.toBe(trace.traceId);
    expect(root.attributes['sentry.op'].value).toBe('navigation');
    expect(root.start_timestamp).toBeCloseTo((epochAtZero + start) / 1000, 5);
    expect(root.end_timestamp - root.start_timestamp).toBeCloseTo(full / 1000, 5);
    for (const [stage, duration] of [['initial', initial], ['full', full]]) {
      const key = 'time_to_' + stage + '_display';
      const child = spans.find(item => item.parent_span_id === root.span_id &&
        item.attributes['sentry.op'].value === 'ui.load.' + stage + '_display');
      expect(child.start_timestamp).toBe(root.start_timestamp);
      expect(child.end_timestamp - child.start_timestamp).toBeCloseTo(duration / 1000, 5);
      expect(root.attributes[key].value).toBe(duration);
      expect(root.attributes[key + '.unit'].value).toBe('millisecond');
    }
  }
});

test('incomplete, reversed, late and unsampled screen timings are skipped', async () => {
  const epochAtZero = Date.now() - 60_000;
  const timing = {
    name: 'Checkout', epochAtZero, startedAt: null, initialAt: epochAtZero + 100, fullAt: epochAtZero + 250,
  };
  const { reporter, items } = receiver();
  for (const invalid of [{ fullAt: NaN }, { fullAt: epochAtZero }, { initialAt: epochAtZero - 1 },
    { fullAt: epochAtZero + 30_001 }, { startedAt: 0 }]) {
    await reporter.reportDisplay({ ...timing, ...invalid });
  }
  await reporter.initialize({ deployment: { ...clientOptions, tracesSampleRate: 0 } });
  await reporter.reportDisplay(timing);
  await reporter.destroy();
  expect(items.map(([header]) => header.type)).toEqual(['client_report']);
  expect(items[0][1].discarded_events).toEqual([{ reason: 'sample_rate', category: 'span', quantity: 3 }]);
});

test('measurements belong to the root of the supplied span and metrics retain units', async () => {
  const { reporter, items } = await readyReceiver();
  const start = (name, parent = null) => reporter.beginTrace({ name, operation: 'task', parent });
  const a = await start('Cart');
  const b = await start('Search');
  const child = await start('Query', a);
  const measurement = { name: 'cart.query_time', value: 12.75, unit: 'millisecond', trace: child };
  for (const invalid of [{ name: 'sentry.op' }, { value: NaN }, { unit: 'bad unit' }]) {
    await expect(reporter.setMeasurement({ ...measurement, ...invalid })).rejects.toThrow();
  }
  await reporter.setMeasurement(measurement);
  await reporter.setMeasurement({ name: 'cart.lines', value: 3, unit: null, trace: a });
  const metric = { kind: 'distribution', name: 'cart.size', value: 997, unit: 'byte', attributes: null, trace: a };
  await expect(reporter.metric({ ...metric, unit: '' })).rejects.toThrow();
  await reporter.metric(metric);
  for (const trace of [child, b, a]) await reporter.finishTrace({ trace, status: 'ok', attributes: null });
  await expect(reporter.setMeasurement(measurement)).rejects.toThrow();
  await reporter.destroy();
  const sent = type => items.filter(([h]) => h.type === type).flatMap(([, data]) => data.items);
  const spans = sent('span');
  expect(spans).toHaveLength(3);
  for (const { span_id, attributes } of spans) {
    expect(attributes['cart.query_time']?.value).toBe(span_id === a.spanId ? 12.75 : undefined);
    expect(attributes['cart.query_time.unit']?.value).toBe(span_id === a.spanId ? 'millisecond' : undefined);
    expect(attributes['cart.lines']?.value).toBe(span_id === a.spanId ? 3 : undefined);
    expect(attributes['cart.lines.unit']).toBeUndefined();
  }
  expect(sent('trace_metric')[0]).toMatchObject({ trace_id: a.traceId, value: 997, unit: 'byte' });
});

test('mobile replay settings are validated without starting a browser recording', async () => {
  const { reporter, items } = receiver();
  const deployment = {
    environment: 'test', release: 'shop@1', dist: null, tags: [], contexts: [], trackSessions: true,
    ...clientOptions,
    mobileReplay: { sessionSampleRate: 0, onErrorSampleRate: 1 },
  };
  for (const key of ['sessionSampleRate', 'onErrorSampleRate']) {
    const mobileReplay = { ...deployment.mobileReplay, [key]: -1 };
    await expect(reporter.initialize({ deployment: { ...deployment, mobileReplay } })).rejects.toThrow();
  }
  for (const value of ['', 'MEDIUM', 0, true, 'ultra']) {
    await expect(reporter.initialize({ deployment: { ...deployment, replaysSessionQuality: value } }))
      .rejects.toThrow('Invalid replay quality');
    expect(await reporter.isEnabled()).toBe(false);
  }
  await reporter.initialize({ deployment: { ...deployment, replaysSessionQuality: 'high' } });
  expect(await reporter.controlReplay({ action: 'start' })).toBe(false);
  expect(await reporter.controlAppHangTracking({ paused: true })).toBe(false);
  expect(await reporter.controlAppHangTracking({ paused: false })).toBe(false);
  expect(await reporter.controlReplay({ action: 'flush' })).toBe(false);
  expect(await reporter.replayId()).toBeNull();
  await reporter.destroy();
  expect(items.map(([item]) => item.type)).toEqual(['session', 'session']);
});

test('update context describes the loaded code without changing the binary release', async () => {
  const base = {
    ...clientOptions,
    environment: 'test', release: 'shop@1', dist: '42', tags: [], contexts: [], trackSessions: false,
  };
  const update = {
    updateId: 'AB12', runtimeVersion: 'V5', channel: 'Preview', isEmbeddedLaunch: false,
    isEmergencyLaunch: false, isUsingEmbeddedAssets: true, launchDuration: 0,
    owner: 'sample', slug: 'shop', groupId: 'group',
  };
  const { reporter, items } = receiver();
  await reporter.initialize({ deployment: withExpoUpdate(base, update) });
  await reporter.captureMessage({ message: 'Ready', details: anonymous });
  await reporter.destroy();
  expect(items[0][1]).toMatchObject({
    release: 'shop@1', dist: '42',
    contexts: { ota_updates: {
      update_id: 'ab12', channel: 'preview', runtime_version: 'v5', launch_duration: 0,
      is_enabled: true, is_embedded_launch: false, is_emergency_launch: false,
      is_using_embedded_assets: true,
    } },
    tags: {
      'expo.updates.update_id': 'ab12', 'expo.updates.runtime_version': 'v5', 'expo.updates.channel': 'preview',
      'expo-update-id': 'AB12', 'expo-is-embedded-update': 'false', 'expo-update-group-id': 'group',
      'expo-update-debug-url': 'https://expo.dev/accounts/sample/projects/shop/updates/group',
    },
  });
  const embedded = withExpoUpdate(base, {
    ...update, updateId: null, isEmbeddedLaunch: true, isEmergencyLaunch: true,
  });
  expect(embedded.tags.map(t => t.key)).not.toContain('expo-update-group-id');
  expect(embedded.tags).toContainEqual({ key: 'expo.updates.emergency_launch', value: 'true' });
  expect(embedded.tags.map(t => t.key)).not.toContain('expo-update-id');
  for (const deployment of [embedded, withExpoUpdate(base, { ...update, owner: '../other' })]) {
    expect(deployment.tags.map(t => t.key)).not.toContain('expo-update-debug-url');
  }
  expect(base.tags).toEqual([]);
  expect(base.contexts).toEqual([]);
});

test('release health counts a handled error only in the session that captured it', async () => {
  const left = receiver();
  const right = receiver();
  const deployment = {
    ...clientOptions,
    environment: 'test', release: 'shop@1', dist: null, tags: [], contexts: [], trackSessions: true,
  };
  await left.reporter.initialize({ deployment });
  await left.reporter.initialize({ deployment });
  await right.reporter.initialize({ deployment });
  await left.reporter.captureException({
    name: 'CheckoutError', message: 'Expired', code: 42, details: { ...anonymous, user: { id: 'test' } }, frames: [], causes: [],
  });
  await left.reporter.destroy();
  await right.reporter.destroy();
  const sessions = app => app.items.filter(([header]) => header.type === 'session').map(([, s]) => s);
  const a = sessions(left);
  const b = sessions(right);
  expect(a.map(s => [s.status, s.errors])).toEqual([['ok', 0], ['ok', 1], ['exited', 1]]);
  expect(b.map(s => [s.status, s.errors])).toEqual([['ok', 0], ['exited', 0]]);
  expect(a[0].sid).not.toBe(b[0].sid);
  expect(new Set(a.map(s => s.sid)).size).toBe(1);
  for (const s of [...a, ...b]) {
    expect(s.attrs).toMatchObject({ environment: 'test', release: 'shop@1' });
    expect(s.did).toBeUndefined();
    expect(s.attrs.ip_address).toBeUndefined();
  }
});

test('only an opted-in mount rotates health sessions and an open trace uses the new one', async () => {
  const doc = new EventTarget();
  const mount = { root: { ownerDocument: doc } };
  const app = receiver(mount);
  const other = receiver(mount);
  const deployment = { ...defaults, release: 'shop@1', trackSessions: true };
  const sessions = target => target.items.filter(([h]) => h.type === 'session').map(([, s]) => s);
  function visible(value) {
    doc.hidden = !value;
    doc.dispatchEvent(new Event('visibilitychange'));
  }
  const start = sessionTrackingIntervalMillis => app.reporter.initialize({
    deployment: { ...deployment, sessionTrackingIntervalMillis },
  });
  for (const bad of [-1, 0.5, Number.POSITIVE_INFINITY, Number.MAX_SAFE_INTEGER + 1]) {
    await expect(start(bad)).rejects.toThrow('interval');
  }
  await start(0);
  await other.reporter.initialize({ deployment });
  const trace = await app.reporter.beginTrace({ name: 'Upload', operation: 'upload' });
  visible(true);
  visible(false);
  visible(false);
  visible(true);
  visible(true);
  await reportException(app.reporter, new Error(), { details: { trace } });
  await app.reporter.finishTrace({ trace, status: 'internal_error' });
  await app.reporter.shutdown();
  visible(false);
  visible(true);
  expect(sessions(app).map(s => [s.status, s.errors])).toEqual([
    ['ok', 0], ['exited', 0], ['ok', 0], ['ok', 1], ['exited', 1],
  ]);
  expect(sessions(app)[2].sid).not.toBe(sessions(app)[0].sid);
  expect(sessions(app)[3].sid).toBe(sessions(app)[2].sid);
  expect(sessions(other)).toHaveLength(1);
  await start(120_000);
  visible(false);
  visible(true);
  await app.reporter.destroy();
  await other.reporter.destroy();
  expect(sessions(app)).toHaveLength(7);
  expect(sessions(other)).toHaveLength(2);
});

test('concurrent reports keep their own identity, breadcrumbs and deployment tags', async () => {
  const previous = getClient();
  const { reporter, items } = await readyReceiver();
  const details = {
    ...anonymous,
    user: { id: 'user-7' },
    fingerprint: ['{{ default }}', 'coupon-expired'],
    contexts: [{
      name: 'coupon', strings: [{ key: 'reason', value: 'expired' }],
      flags: [{ key: 'applied', value: false }], numbers: [{ key: 'attempt', value: 1 }],
    }],
    tags: [{ key: 'ota_updates.channel', value: 'preview' }, { key: 'screen', value: 'cart' }],
    breadcrumbs: [{ category: 'ui.action', message: 'Apply coupon' }],
  };
  const [first, second] = await Promise.all([
    reporter.captureException({ name: 'CouponError', message: 'Expired', code: 42, details, frames: [], causes: [] }),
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
  expect(error.fingerprint).toEqual(details.fingerprint);
  expect(error.contexts.coupon).toEqual({ reason: 'expired', applied: false, attempt: 1 });
  expect(error.tags).toMatchObject({ screen: 'cart', 'ota_updates.channel': 'preview' });
  expect(error.breadcrumbs).toMatchObject(details.breadcrumbs);
  expect(message.message).toBe('Ready');
  expect(message.exception).toBeUndefined();
  expect(message.user?.id).toBeUndefined();
  expect(message.tags?.screen).toBeUndefined();
  expect(message.contexts.coupon).toBeUndefined();
  expect(message.fingerprint).toBeUndefined();
  expect(message.breadcrumbs ?? []).toHaveLength(0);
});

test('each trace binds only its own errors, logs and metrics across overlapping calls', async () => {
  const client = getClient();
  const previous = getActiveSpan();
  const { reporter, items } = await readyReceiver();
  const start = name => reporter.beginTrace({ name, operation: 'task' });
  const [a, b] = await Promise.all([start('Checkout'), start('Search')]);
  expect(a.traceId).not.toBe(b.traceId);
  expect(getActiveSpan()).toBe(previous);
  expect(getClient()).toBe(client);
  const attributes = reportFields({
    reason: 'expired', applied: false, attempt: 2.5,
    'user.id': 'untrusted', 'report.trace': 'untrusted', 'report.span': 'untrusted',
  });
  const featureFlags = [{ key: 'coupon', value: true }, { key: 'coupon', value: false }];
  const first = await reporter.captureException({
    name: 'CouponError', message: 'Expired', code: 42, frames: [], causes: [],
    details: { ...anonymous, trace: a, user: { id: 'customer' }, featureFlags },
  });
  const second = await reporter.captureMessage({ message: 'Ready', details: { ...anonymous, trace: b } });
  await reporter.log({ level: 'warn', message: 'Rejected', attributes, trace: a });
  await reporter.metric({ kind: 'count', name: 'reject', value: 1, attributes, trace: a });
  await reporter.finishTrace({ trace: b, status: 'ok', attributes: null });
  await reporter.finishTrace({ trace: a, status: 'internal_error', attributes });
  await expect(reporter.finishTrace({ trace: a, status: 'internal_error', attributes })).rejects.toThrow();
  await reporter.destroy();
  expect(getActiveSpan()).toBe(previous);
  expect(getClient()).toBe(client);
  const eventTrace = id => items.find(([, item]) => item.event_id === id)[1].contexts.trace;
  expect(items.find(([, item]) => item.event_id === first)[1].contexts.flags.values)
    .toEqual([{ flag: 'coupon', result: false }]);
  expect(items.find(([, item]) => item.event_id === second)[1].contexts.flags).toBeUndefined();
  expect(eventTrace(first)).toMatchObject({ trace_id: a.traceId, span_id: a.spanId });
  expect(eventTrace(second)).toMatchObject({ trace_id: b.traceId, span_id: b.spanId });
  const batch = type => items.filter(([header]) => header.type === type).flatMap(([, d]) => d.items);
  const spans = batch('span');
  expect(spans).toHaveLength(2);
  const checkout = spans.find(span => span.span_id === a.spanId);
  expect(checkout).toMatchObject({ trace_id: a.traceId, status: 'error' });
  for (const entry of [checkout, batch('log')[0], batch('trace_metric')[0]]) {
    expect(entry.trace_id).toBe(a.traceId);
    expect(entry.attributes.reason.value).toBe('expired');
    expect(entry.attributes.applied.value).toBeFalse();
    expect(entry.attributes.attempt.value).toBe(2.5);
    for (const name of ['user.id', 'report.trace', 'report.span']) expect(entry.attributes[name]).toBeUndefined();
  }
  expect(checkout.attributes['flag.evaluation.coupon'].value).toBeFalse();
  expect(spans.find(span => span.span_id === b.spanId).attributes['flag.evaluation.coupon']).toBeUndefined();
});

test('nested actions and requests keep their own span IDs in the same trace', async () => {
  const { reporter, items } = await readyReceiver();
  const origin = 'https://api.example.test';
  let header;
  const id = await withTrace(reporter, { name: 'Open', operation: 'navigation' }, screen =>
    reportAction(reporter, { name: 'Load', operation: 'task', parent: screen }, async action => {
      await traceRequest(reporter, {
        parent: action, method: 'GET', route: '/cart', url: origin, trustedOrigins: [origin],
      }, async (_, fields) => {
        header = fields;
        return { status: 200 };
      });
      return reporter.captureMessage({ message: 'Ready', details: { ...anonymous, trace: action } });
    }));
  await reporter.destroy();
  const spans = items.filter(([item]) => item.type === 'span').flatMap(([, batch]) => batch.items);
  expect(spans).toHaveLength(3);
  const screen = spans.find(s => s.name === 'Open');
  const action = spans.find(s => s.name === 'Load');
  const request = spans.find(s => s.name === 'GET /cart');
  expect(action).toMatchObject({ trace_id: screen.trace_id, parent_span_id: screen.span_id });
  expect(request).toMatchObject({ trace_id: screen.trace_id, parent_span_id: action.span_id });
  expect(header.sentryTrace).toBe(`${screen.trace_id}-${request.span_id}-1`);
  const message = items.find(([, event]) => event.event_id === id)[1];
  expect(message.contexts.trace).toMatchObject({ trace_id: screen.trace_id, span_id: action.span_id });
});

test('closing a parent cancels only its own unfinished descendants', async () => {
  const { reporter, items } = await readyReceiver();
  const begin = parent => reporter.beginTrace({ name: 'Task', operation: 'task', parent });
  const one = await begin(null);
  const two = await begin(null);
  const child = await begin(one);
  const nested = await begin(child);
  await expect(begin({ ...one, traceId: two.traceId })).rejects.toThrow();
  await reporter.finishTrace({ trace: one, status: 'ok', attributes: null });
  for (const trace of [one, child, nested]) {
    await expect(reporter.traceHeaders({ trace })).rejects.toThrow();
    await expect(begin(trace)).rejects.toThrow();
  }
  const other = await begin(two);
  expect(other.traceId).toBe(two.traceId);
  await reporter.destroy();
  const spans = items.filter(([item]) => item.type === 'span').flatMap(([, batch]) => batch.items);
  expect(spans.map(s => s.span_id).sort()).toEqual(
    [one, two, child, nested, other].map(trace => trace.spanId).sort()
  );
});

test('unmounting one app closes its abandoned spans without affecting another app', async () => {
  const left = await readyReceiver();
  const right = await readyReceiver();
  const trace = await left.reporter.beginTrace({ name: 'Checkout', operation: 'task' });
  await expect(right.reporter.finishTrace({ trace, status: 'ok', attributes: null })).rejects.toThrow();
  await left.reporter.destroy();
  await right.reporter.destroy();
  expect(left.items.find(([item]) => item.type === 'span')[1].items[0].trace_id).toBe(trace.traceId);
  expect(right.items).toHaveLength(0);
});

test('remote parents accept only well-formed nonzero ids and supported header versions', () => {
  const traceId = '1'.repeat(32), parentSpanId = '2'.repeat(16);
  const ids = traceId + '-' + parentSpanId;
  expect(remoteParent(ids)).toEqual({ traceId, parentSpanId, sampled: null });
  expect(remoteParent(ids + '-0')).toEqual({ traceId, parentSpanId, sampled: false });
  expect(remoteParent('00-' + ids + '-03')).toEqual(remoteParent(ids + '-1'));
  expect(traceparent({ sentryTrace: ids + '-1' })).toBe('00-' + ids + '-01');
  for (const value of [
    null, '', '0'.repeat(32) + '-' + parentSpanId, traceId + '-' + '0'.repeat(16),
    ids + '-2', ids + '-01', ids + '-0\n', '01-' + ids + '-00', ids + ',private', 'z' + ids.slice(1),
  ]) {
    expect(remoteParent(value)).toBeNull();
    expect(traceparent({ sentryTrace: value })).toBeNull();
  }
});

test('remote sampling and parent ids stay on one root and its outgoing children', async () => {
  const { reporter, items } = await readyReceiver();
  const start = async sampled => {
    const remote = remoteParent(sampled.repeat(32).replace(/^0/, 'a') + '-1234567890abcdef-' + sampled);
    const span = { name: 'Receive', operation: 'queue.process', remote };
    return withTrace(reporter, span, async parent => {
      await expect(reporter.beginTrace({ ...span, parent })).rejects.toThrow(/remote/);
      await reportMessage(reporter, sampled, { trace: parent });
      return withTrace(reporter, { name: 'Child', operation: 'task', parent }, async trace => {
        const headers = await reporter.traceHeaders({ trace });
        expect(traceparent(headers)).toBe('00-' + remote.traceId + '-' + trace.spanId + '-0' + sampled);
        expect(headers.baggage).toContain('sentry-trace_id=' + remote.traceId);
      });
    });
  };
  await Promise.all([start('1'), start('0')]);
  await reportMessage(reporter, 'Unrelated');
  await reporter.destroy();
  const spans = items.filter(([h]) => h.type === 'span').flatMap(([, d]) => d.items);
  expect(spans).toHaveLength(2);
  const root = spans.find(span => span.name === 'Receive');
  expect(root.parent_span_id).toBe('1234567890abcdef');
  expect(spans.find(span => span.name === 'Child').parent_span_id).toBe(root.span_id);
  const events = items.filter(([h]) => h.type === 'event').map(([, d]) => d);
  expect(events.find(e => e.message === '1').contexts.trace.trace_id).toBe(root.trace_id);
  expect(events.find(e => e.message === '0').contexts.trace.trace_id).toBe('a' + '0'.repeat(31));
  expect(events.at(-1).contexts.trace.trace_id).not.toBe(root.trace_id);
});

test('a sampled upstream parent cannot override local opt-out', async () => {
  const { reporter, items } = receiver();
  await reporter.initialize({ deployment: { ...defaults, tracesSampleRate: 0 } });
  const remote = remoteParent('a'.repeat(32) + '-1234567890abcdef-1');
  await withTrace(reporter, { name: 'Save', operation: 'task', remote }, async trace => {
    const headers = await reporter.traceHeaders({ trace });
    expect(headers.sentryTrace).toBe(remote.traceId + '-' + trace.spanId + '-0');
  });
  await reporter.destroy();
  expect(items.some(([h]) => h.type === 'span')).toBe(false);
});

test('telemetry failures do not mask application results or change the thrown error', async () => {
  const unavailable = async () => { throw new Error('recorder failed'); };
  const offline = { beginTrace: unavailable, finishTrace: unavailable, traceHeaders: unavailable };
  const span = { name: 'Search', operation: 'navigation' };
  expect(await withTrace(offline, span, trace => trace)).toBeNull();
  const problem = new Error('offline');
  let finished;
  const recorder = {
    ...offline,
    async beginTrace() { return {}; },
    async finishTrace(result) { finished = result; await unavailable(); },
  };
  const request = {
    url: 'https://example.test/data', route: '/data', method: 'GET', trustedOrigins: ['https://example.test'],
  };
  await expect(traceRequest(recorder, request, async (_, headers) => {
    expect(headers).toBeNull();
    throw problem;
  })).rejects.toBe(problem);
  expect(finished).toMatchObject({ status: 'internal_error' });
  expect(await withTrace(recorder, span, () => 7)).toBe(7);
  expect(finished.status).toBe('ok');
});

test('one action reports a rejected promise with safe linked causes and a failed trace', async () => {
  const { reporter, items } = await readyReceiver();
  const action = { name: 'Open cart', operation: 'navigation' };
  const cause = new TypeError('private cart id');
  cause.stack = 'at open (/private/app.ts:7:3)';
  const error = new Error('private message', { cause });
  cause.cause = error;
  await expect(reportAction(reporter, action, async () => { throw error; })).rejects.toBe(error);
  expect(await reportAction(reporter, action, () => 9)).toBe(9);
  await reporter.destroy();
  const events = items.filter(([header]) => header.type === 'event');
  expect(events).toHaveLength(1);
  const event = events[0][1];
  expect(event.breadcrumbs).toMatchObject([{ category: 'ui.action', message: 'Open cart' }]);
  expect(event.exception.values).toMatchObject([
    { type: 'TypeError', stacktrace: { frames: [{ filename: 'app.ts', lineno: 7, colno: 3 }] } },
    { type: 'ActionError', value: 'Open cart' },
  ]);
  expect(JSON.stringify(event)).not.toContain('private');
  const spans = items.filter(([header]) => header.type === 'span').flatMap(([, data]) => data.items);
  expect(spans).toHaveLength(2);
  expect(spans.find(s => s.trace_id === event.contexts.trace.trace_id).status).toBe('error');
  expect(spans.filter(s => s.status === 'ok')).toHaveLength(1);
});

test('cause chains are bounded and inaccessible stacks cannot mask the first error', async () => {
  const { reporter, items } = await readyReceiver();
  let problem = new Error('inner');
  for (let i = 0; i < 12; i++) problem = new Error('outer', { cause: problem });
  Object.defineProperty(problem, 'stack', { get() { throw new Error('unavailable'); } });
  await expect(reportAction(reporter, { name: 'Checkout', operation: 'task' }, () => {
    throw problem;
  })).rejects.toBe(problem);
  await reporter.destroy();
  const event = items.find(([header]) => header.type === 'event')[1];
  expect(event.exception.values).toHaveLength(6);
  expect(event.exception.values.at(-1).stacktrace).toBeUndefined();
  expect(JSON.stringify(event)).not.toMatch(/inner|outer|unavailable/);
});

test('an application failure keeps its original stack and is rethrown unchanged', async () => {
  const { reporter, items } = await readyReceiver();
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
    (frames, causes) => reporter.captureException({
      name: 'CheckoutError', message: 'Coupon expired', code: 42, details: anonymous, frames, causes,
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

test('a web debug ID applies only to matching app frames across the exception chain', async () => {
  const { reporter, items } = await readyReceiver();
  const bundleDebugId = 'bd71e5b8-861c-4c79-ad5e-0883fbe45670';
  const frame = { file: 'app.aabbccddeeff.mjs', functionName: 'pay', line: 2, column: 160 };
  const error = {
    name: 'CheckoutError', message: 'Expired', code: 42, details: anonymous, bundleDebugId,
    frames: [{ ...frame, file: 'lib.js' }, frame], causes: [{ name: 'Error', frames: [frame] }],
  };
  await reporter.captureException(error);
  await reporter.captureException({ ...error, bundleDebugId: null });
  await reporter.captureException({ ...error, frames: [{ ...frame, file: 'app.111111111111.mjs' }] });
  await reporter.destroy();
  const [mapped, plain, ambiguous] = items.map(([, event]) => event);
  const path = 'app:///' + frame.file;
  expect(mapped.debug_meta.images).toEqual([{ code_file: path, debug_id: bundleDebugId, type: 'sourcemap' }]);
  const [cause, latest] = mapped.exception.values;
  expect(cause.stacktrace.frames[0].abs_path).toBe(path);
  expect(latest.stacktrace.frames[1].abs_path).toBe(path);
  expect(latest.stacktrace.frames[0].abs_path).toBeUndefined();
  expect(plain.debug_meta).toBeUndefined();
  expect(ambiguous.debug_meta).toBeUndefined();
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
  const { reporter, items } = await readyReceiver();
  const attributes = reportFields({ screen: 'cart' });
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
  const { reporter, items } = await readyReceiver();
  const eventId = await reporter.captureMessage({ message: 'Hi', details: anonymous });
  await reporter.feedback({ eventId, message: 'Retry worked' });
  await reporter.destroy();
  const event = items.find(([item]) => item.type === 'feedback')[1];
  expect(event.contexts.feedback).toMatchObject({
    associated_event_id: eventId, message: 'Retry worked', source: 'custom',
  });
  expect(event.user?.id).toBeUndefined();
});

test('a standalone note can attach files and a reply address without changing later feedback', async () => {
  const { reporter, items } = await readyReceiver();
  const file = { filename: 'note.txt', contentType: 'text/plain', data: new Uint8Array([65]) };
  const note = {
    eventId: null, name: 'Example', email: 'test@example.invalid', message: 'The spinner stopped',
    attachments: [file],
  };
  await expect(reporter.feedback({
    ...note, attachments: [{ ...file, filename: '../escape' }],
  })).rejects.toThrow('Invalid attachment');
  await reporter.feedback(note);
  file.data.fill(0);
  await reporter.feedback({ eventId: null, message: 'Resolved', name: null, email: null, attachments: [] });
  await reporter.destroy();
  expect(items.map(([h]) => h.type)).toEqual(['feedback', 'attachment', 'feedback']);
  const first = items[0][1].contexts.feedback;
  expect(first).toMatchObject({ message: note.message, name: note.name, contact_email: note.email });
  expect(first.associated_event_id).toBeUndefined();
  expect(items[1][1]).toEqual(new Uint8Array([65]));
  const second = items[2][1];
  expect(second.contexts.feedback.name).toBeUndefined();
  expect(second.contexts.feedback.contact_email).toBeUndefined();
  expect(second.user?.id).toBeUndefined();
});

test('invalid calls fail before queueing telemetry', async () => {
  const { reporter, items } = receiver();
  await expect(reporter.initialize({
    deployment: { ...defaults, release: null, dist: null, tags: [], contexts: [], trackSessions: true },
  })).rejects.toThrow('Release health requires a release');
  await expect(reporter.log({ level: 'constructor', message: 'Oops', attributes: null })).rejects.toThrow();
  for (const [kind, value] of [['sum', 1], ['count', -1], ['count', 0.3], ['gauge', Infinity]]) {
    await expect(reporter.metric({ kind, name: 'test', value, attributes: null })).rejects.toThrow();
  }
  for (const eventId of ['not-an-id', '0'.repeat(32)]) {
    await expect(reporter.feedback({ eventId, message: 'Feedback' })).rejects.toThrow();
  }
  await expect(reporter.feedback({ eventId: 'a'.repeat(32), message: '   ' })).rejects.toThrow();
  await reporter.destroy();
  expect(items).toHaveLength(0);
});
