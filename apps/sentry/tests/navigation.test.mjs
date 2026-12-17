import { expect, test } from 'bun:test';
import { reportMessage, traceNavigation } from '../report.ts';
import { readyReceiver } from './receiver.mjs';

const order = { name: 'Order', from: 'Cart', path: '/orders/:id', seen: true };
const template = 'shop://orders/:id';

test('navigation associates only a matched template with the current screen', async () => {
  const { reporter, items } = await readyReceiver();
  const deepLink = { url: 'shop://orders/private-42?signature=secret#note', template, dispatchDelayMs: 25 };
  const id = await traceNavigation(reporter, { ...order, deepLink }, trace =>
    reportMessage(reporter, 'Order opened', { trace }));
  const next = await traceNavigation(reporter, { name: 'Home', path: '/', seen: false }, trace => trace);
  await reporter.destroy();
  const event = items.find(([header]) => header.type === 'event')[1];
  expect(event.event_id).toBe(id);
  expect(event.breadcrumbs).toMatchObject([
    { category: 'deeplink', type: 'navigation', message: template, data: { url: template } },
    { category: 'navigation', type: 'navigation', data: { to: 'Order', from: 'Cart' } },
  ]);
  const spans = items.filter(([header]) => header.type === 'span').flatMap(([, data]) => data.items);
  const opened = spans.find(item => item.span_id === event.contexts.trace.span_id);
  const home = spans.find(item => item.span_id === next.spanId);
  expect(opened.name).toBe('Order');
  expect(opened.attributes).toMatchObject({
    'sentry.op': { value: 'navigation' }, 'route.name': { value: 'Order' },
    'route.path': { value: '/orders/:id' }, 'route.has_been_seen': { value: true },
    'previous_route.name': { value: 'Cart' }, 'navigation.trigger': { value: 'deeplink' },
    'deeplink.url': { value: template }, 'deeplink.dispatch_delay_ms': { value: 25 },
  });
  expect(home.attributes['route.path'].value).toBe('/');
  expect(home.attributes['route.has_been_seen'].value).toBe(false);
  expect(home.attributes['deeplink.url']).toBeUndefined();
  expect(home.attributes['previous_route.name']).toBeUndefined();
  expect(JSON.stringify(items)).not.toMatch(/private|signature|secret|#note/);
});

test('unmatched or ambiguous links cannot describe a navigation', async () => {
  const { reporter, items } = await readyReceiver();
  for (const url of [
    'shop://orders.evil/secret', 'shop://orders@evil/secret', 'shop://orders:99/secret',
    'shop://evil@orders/secret', 'shop://orders/secret/detail', 'other://orders/secret',
    'shop://orders//secret', 'shop://orders/secret%2Fdetail', 'shop://orders/',
    'shop://orders/..', 'shop://orders/secret\\detail', 'shop://orders/secret\n',
    'shop://orders/secret?' + 'x'.repeat(4096),
  ]) {
    expect(await traceNavigation(reporter, { ...order, deepLink: { url, template } }, () => 3)).toBe(3);
  }
  for (const template of ['shop://orders/42', 'shop://orders/:id?secret', 'shop://orders/:id#secret', '/raw']) {
    await traceNavigation(reporter, {
      name: '/private', from: 'Cart?secret', path: '/orders/42', deepLink: { url: 'shop://orders/42', template },
    }, () => true);
  }
  const history = await reporter.getBreadcrumbs();
  expect(history.every(step => step.category === 'navigation')).toBe(true);
  await reporter.destroy();
  expect(JSON.stringify([items, history])).not.toMatch(/private|secret|evil|deeplink|orders\/42/);
});

test('navigation keeps the original rejection and honors breadcrumb filtering', async () => {
  const { reporter, items } = await readyReceiver();
  const deepLink = { url: 'https://shop.test/cart?private', template: 'https://shop.test/cart', dispatchDelayMs: -1 };
  const recorder = { ...reporter, beforeBreadcrumb: item => item.category === 'deeplink' ? null : item };
  const failure = new Error('private');
  await expect(traceNavigation(recorder, { ...order, deepLink }, () => { throw failure; })).rejects.toBe(failure);
  expect((await reporter.getBreadcrumbs()).map(item => item.category)).toEqual(['navigation']);
  await reporter.destroy();
  const span = items.find(([header]) => header.type === 'span')[1].items[0];
  expect(span.attributes['deeplink.url'].value).toBe(deepLink.template);
  expect(span.attributes['deeplink.dispatch_delay_ms']).toBeUndefined();
  expect(span.attributes['sentry.status.message'].value).toBe('internal_error');
  expect(JSON.stringify(items)).not.toContain('private');
});
