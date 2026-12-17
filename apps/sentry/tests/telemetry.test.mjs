import { expect, test } from 'bun:test';
import { formatLog, reportingOptions, reportLog, reportMessage, reportMetric, withScope, withTrace } from '../report.ts';
import { defaults, receiver } from './receiver.mjs';
import { createReporter } from '../modules/reporter/web/index.mjs';

test('collection switches are independent and take effect again after shutdown', async () => {
  const { reporter, items } = receiver();
  for (let mask = 0; mask < 8; mask++) {
    const enableLogs = !!(mask & 1);
    const enableMetrics = !!(mask & 2);
    const sendClientReports = !!(mask & 4);
    await reporter.initialize({ deployment: reportingOptions({
      ...defaults, enableLogs, enableMetrics, sendClientReports, errorSampleRate: 0,
    }) });
    await expect(reportMessage(reporter, 'hidden')).rejects.toThrow('sampled out');
    await reporter.log({ level: 'info', message: 'Retry' });
    await reporter.metric({ kind: 'count', name: 'retry', value: 1 });
    await reporter.feedback({ eventId: null, message: 'Delivered' });
    await reporter.shutdown();
    const expected = ['feedback'];
    if (enableLogs) expected.push('log');
    if (enableMetrics) expected.push('trace_metric');
    if (sendClientReports) expected.push('client_report');
    expect(items.map(([header]) => header.type).sort()).toEqual(expected.sort());
    expect(JSON.stringify(items)).not.toContain('hidden');
    items.length = 0;
  }
  await reporter.destroy();
});

test('log and metric filters see local attributes and cannot change a later item or its trace', async () => {
  const { reporter, items } = receiver();
  await reporter.initialize({ deployment: defaults });
  const traceId = await withTrace(reporter, { name: 'Save', operation: 'task' }, trace =>
    withScope(reporter, async scoped => {
      scoped.scope.setUser({ id: 'private' });
      scoped.scope.setAttributes({ screen: 'cart', total: 9, paid: false });
      const direct = { total: 7 };
      await reportLog({
        ...scoped, beforeSendLog(item) {
          item.attributes.total = 2;
          return { ...item, trace: null, message: 'Attempt' };
        },
      }, { level: 'warn', message: 'private', attributes: direct, trace });
      expect(direct.total).toBe(7);
      await withScope(scoped, async nested => {
        nested.scope.setAttribute('screen', 'receipt');
        await reportMetric({
          ...nested, async beforeSendMetric(item) {
            return { ...item, trace: null, name: 'receipt.duration', unit: 'second', value: 0.1 };
          },
        }, { kind: 'distribution', name: 'private', value: 12, attributes: { paid: true }, trace });
      });
      await reportLog(scoped, { level: 'info', message: 'Parent' });
      return trace.traceId;
    }));
  await reportMetric(reporter, { kind: 'count', name: 'outside', value: 1 });
  await reporter.destroy();
  const batch = type => items.filter(([h]) => h.type === type).flatMap(([, d]) => d.items);
  const [first, parent] = batch('log');
  const [metric, following] = batch('trace_metric');
  expect(first).toMatchObject({ body: 'Attempt', trace_id: traceId, attributes: { total: { value: 2 } } });
  expect(parent.attributes).toMatchObject({ screen: { value: 'cart' }, paid: { value: false }, total: { value: 9 } });
  expect(metric).toMatchObject({
    trace_id: traceId, name: 'receipt.duration', unit: 'second', value: 0.1,
    attributes: { screen: { value: 'receipt' }, paid: { value: true }, total: { value: 9 } },
  });
  expect(following.attributes.screen).toBeUndefined();
  expect(JSON.stringify(items)).not.toContain('private');
});

test('discarded logs and metrics stay in the app even when a filter or provider fails', async () => {
  const calls = [];
  const record = async event => { calls.push(event); throw new Error('offline'); };
  const log = { level: 'info', message: 'Message' };
  const metric = { kind: 'gauge', name: 'queue', value: 1 };
  for (const reject of [() => null, () => { throw new Error(); }, async () => { throw new Error(); }]) {
    await reportLog({ log: record, beforeSendLog: reject }, log);
    await reportMetric({ metric: record, beforeSendMetric: reject }, metric);
  }
  expect(calls).toEqual([]);
  await reportLog({ log: record }, log);
  await reportMetric({ metric: record }, metric);
  expect(calls).toHaveLength(2);
});

test('log templates escape percent signs, type values and disappear when the message changes', async () => {
  const { reporter, items } = receiver();
  await reporter.initialize({ deployment: defaults });
  const attributes = { 'sentry.message.parameter.4': 'private', 'sentry.message.template': 'private' };
  const message = formatLog`Discount 20% ${'expired'} x${3}, paid=${false}`;
  await reportLog(reporter, { level: 'info', message, attributes });
  await reportLog({
    ...reporter, beforeSendLog(item) {
      item.message = 'Replaced';
      return item;
    },
  }, { level: 'warn', message: formatLog`Debug ${'private'}`, attributes });
  await reportLog(reporter, { level: 'debug', message: formatLog`Plain` });
  await reportMetric(reporter, { kind: 'count', name: 'queue', value: 1, attributes });
  await reporter.destroy();
  const logs = items.find(([h]) => h.type === 'log')[1].items;
  expect(logs).toHaveLength(3);
  expect(logs[0]).toMatchObject({
    body: 'Discount 20% expired x3, paid=false',
    attributes: {
      'sentry.message.template': { value: 'Discount 20%% %s x%s, paid=%s' },
      'sentry.message.parameter.0': { type: 'string', value: 'expired' },
      'sentry.message.parameter.1': { type: 'integer', value: 3 },
      'sentry.message.parameter.2': { type: 'boolean', value: false },
    },
  });
  expect(logs[1].body).toBe('Replaced');
  for (const log of logs.slice(1)) expect(JSON.stringify(log)).not.toContain('sentry.message.');
  expect(JSON.stringify(items)).not.toContain('private');
});

test('startup snapshots settings and refuses a silent change to collection on the same project', async () => {
  const { reporter, items } = receiver();
  const deployment = reportingOptions({
    ...defaults, enableLogs: false,
    contexts: [{ name: 'stage', strings: [{ key: 'track', value: 'beta' }], numbers: [], flags: [] }],
  });
  const again = Object.fromEntries(Object.entries(structuredClone(deployment)).reverse());
  await reporter.initialize({ deployment });
  await reporter.initialize({ deployment: again });
  deployment.contexts[0].strings[0].value = 'changed';
  await expect(reporter.initialize({ deployment })).rejects.toThrow('already active');
  const enabled = { ...again, enableLogs: true };
  await expect(reporter.initialize({ deployment: enabled })).rejects.toThrow('already active');
  await reporter.log({ level: 'info', message: 'skipped' });
  await reportMessage(reporter, 'First');
  await reporter.shutdown();
  await reporter.initialize({ deployment: enabled });
  await reporter.log({ level: 'info', message: 'accepted' });
  await reporter.destroy();
  expect(items.map(([h]) => h.type)).toEqual(['event', 'log']);
  expect(items[0][1].contexts.stage.track).toBe('beta');
  expect(items[1][1].items.map(item => item.body)).toEqual(['accepted']);
});

test('shutdown and explicit flush use independent timeouts in milliseconds', async () => {
  const waits = [];
  const reporter = createReporter(() => ({
    async send() { return { statusCode: 200 }; },
    async flush(timeout) { waits.push(timeout); return true; },
  }));
  for (const timeout of [NaN, 0, -1, 1.5, 10_001]) {
    await expect(reporter.initialize({ deployment: { ...defaults, shutdownTimeout: timeout } }))
      .rejects.toThrow('Invalid shutdown timeout');
    expect(await reporter.isEnabled()).toBe(false);
  }
  for (const shutdownTimeout of [1, 385, 10_000]) {
    await reporter.initialize({ deployment: reportingOptions({ ...defaults, shutdownTimeout }) });
    await reporter.flush({ timeoutMs: 405 });
    await reporter.shutdown();
  }
  await reporter.initialize({ deployment: reportingOptions(defaults) });
  await reporter.destroy();
  expect(waits).toEqual([405, 1, 405, 385, 405, 10_000, 2000]);
});
