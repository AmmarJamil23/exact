import { expect, test } from 'bun:test';
import { reportingOptions, reportMessage } from '../report.ts';
import { defaults, receiver } from './receiver.mjs';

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
