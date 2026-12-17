import { expect, test } from 'bun:test';
import { reportMessage, traceInteraction } from '../report.ts';
import { defaults, readyReceiver } from './receiver.mjs';

const target = { screen: 'Cart', elementId: 'apply-coupon' };
const name = 'Cart.apply-coupon';
const spans = items => items.filter(([header]) => header.type === 'span').flatMap(([, data]) => data.items);

test('touch and gesture spans identify only the named controls and close on failure', async () => {
  const { reporter, items } = await readyReceiver();
  const failure = new Error('private');
  const button = { ...target, text: 'private', value: 'secret', x: 999, y: 888 };
  const id = await traceInteraction(reporter, button, trace => reportMessage(reporter, 'Pressed', { trace }));
  for (const gesture of ['tap', 'longPress', 'pan', 'swipe', 'pinch', 'rotation']) {
    const control = { ...button, gesture };
    await expect(traceInteraction(reporter, control, async () => { throw failure; })).rejects.toBe(failure);
  }
  const history = await reporter.getBreadcrumbs();
  await reporter.destroy();
  expect(history).toHaveLength(13);
  expect(history[0]).toMatchObject({ kind: 'user', category: 'touch', message: name });
  expect(history.at(-2)).toMatchObject({ category: 'gesture', message: name + ' begin' });
  expect(history.at(-1)).toMatchObject({ category: 'gesture', message: name + ' end' });
  const [touch, ...gestures] = spans(items);
  const event = items.find(([header]) => header.type === 'event')[1];
  expect(event.event_id).toBe(id);
  expect(event.contexts.trace.span_id).toBe(touch.span_id);
  expect(touch.name).toBe(name);
  expect(touch.attributes['sentry.op'].value).toBe('ui.action.touch');
  expect(event.breadcrumbs[0].data).toEqual({ 'route.name': 'Cart', 'ui.element_id': 'apply-coupon' });
  expect(gestures).toHaveLength(6);
  for (const span of gestures) {
    expect(span.attributes['sentry.op'].value).toBe('ui.action.' + span.attributes.gesture.value);
    expect(span.attributes['sentry.status.message'].value).toBe('internal_error');
  }
  expect(JSON.stringify([items, history])).not.toMatch(/private|secret|"x":999|"y":888/);
});

test('malformed interaction labels leave the action alone and a breadcrumb rule cannot edit the span', async () => {
  const { reporter, items } = await readyReceiver();
  for (const invalid of [
    { screen: 'private name' }, { elementId: '/orders/22' }, { screen: 'x'.repeat(65) }, { gesture: 'private' },
  ]) {
    const value = await traceInteraction(reporter, { ...target, ...invalid }, trace => ({ trace, result: 3 }));
    expect(value).toEqual({ trace: null, result: 3 });
  }
  await traceInteraction({
    ...reporter,
    beforeBreadcrumb(item) {
      item.data.strings[0].value = 'ignored';
      return null;
    },
  }, target, () => 1);
  expect(await reporter.getBreadcrumbs()).toEqual([]);
  await reporter.destroy();
  expect(spans(items)).toHaveLength(1);
  expect(spans(items)[0].attributes['route.name'].value).toBe('Cart');
});

test('only consecutive taps on the same target count, including across separate helper calls', async () => {
  const { reporter, items } = await readyReceiver();
  const touch = (elementId, recorder = reporter) =>
    traceInteraction(recorder, { screen: 'Cart', elementId }, async () => 3);
  for (const id of ['pay', 'pay', 'retry', 'retry', 'retry', 'retry', 'pay', 'pay']) await touch(id);
  await reportMessage(reporter, 'Burst');
  await reporter.clearBreadcrumbs();
  await touch('pay');
  expect((await reporter.getBreadcrumbs()).map(item => item.category)).toEqual(['touch']);
  const custom = { ...reporter, rageTapThreshold: 2, rageTapTimeWindow: 5000 };
  await touch('pay', custom);
  expect(await reporter.getBreadcrumbs()).toHaveLength(2);
  await touch('pay', custom);
  await reportMessage(reporter, 'Custom');
  await reporter.destroy();
  const bursts = items.filter(([header]) => header.type === 'event')
    .map(([, event]) => event.breadcrumbs.filter(item => item.category === 'ui.multiClick'));
  expect(bursts).toMatchObject([
    [{ message: 'Cart.retry', type: 'default', data: { metric: true, route: 'Cart', clickCount: 3 } }],
    [{ message: 'Cart.pay', data: { clickCount: 2 } }],
  ]);
});

test('navigation, gestures, clock expiry, other windows and shutdown break a burst', async () => {
  const { reporter } = await readyReceiver();
  const second = (await readyReceiver()).reporter;
  const item = { category: 'touch', message: 'Cart.pay', timestampMs: 1 };
  const touch = (windowMs = 1000, r = reporter) => r.addTap({ item, threshold: 2, windowMs });
  for (const category of ['navigation', 'gesture', 'touch']) {
    expect(await touch()).toBe(false);
    await reporter.addBreadcrumb({ item: { category, message: 'Elsewhere' } });
  }
  expect(await touch()).toBe(false);
  expect(await touch(1000, second)).toBe(false);
  expect(await touch()).toBe(true);
  expect(await touch(1)).toBe(false);
  await Bun.sleep(8);
  expect(await touch(1)).toBe(false);
  await reporter.shutdown();
  await expect(touch()).rejects.toThrow('inactive');
  await reporter.initialize({ deployment: defaults });
  expect(await touch(1)).toBe(false);
  await reporter.shutdown();
  await reporter.initialize({ deployment: { ...defaults, maxBreadcrumbs: 0 } });
  for (let i = 0; i < 4; i++) expect(await touch()).toBe(false);
  expect(await reporter.getBreadcrumbs()).toEqual([]);
  await reporter.destroy();
  await second.destroy();
});

test('the filter can drop a touch or the burst, and invalid policies never suppress app work', async () => {
  const { reporter } = await readyReceiver();
  const seen = [];
  const recorder = {
    ...reporter, rageTapThreshold: 2,
    beforeBreadcrumb(step) {
      seen.push(step.category);
      return seen.length === 1 || step.category === 'ui.multiClick' ? null : step;
    },
  };
  for (let i = 0; i < 3; i++) await traceInteraction(recorder, target, () => true);
  expect(seen).toEqual(['touch', 'touch', 'touch', 'ui.multiClick']);
  expect((await reporter.getBreadcrumbs()).map(item => item.category)).toEqual(['touch', 'touch']);
  const tap = { item: { category: 'touch', message: name }, threshold: 3, windowMs: 1000 };
  for (const options of [
    { threshold: 1 }, { threshold: 21 }, { threshold: 2.5 }, { windowMs: 0 }, { windowMs: 10_001 },
    { windowMs: NaN }, { item: { ...tap.item, message: 'private text' } }, { item: { ...tap.item, category: 'other' } },
  ]) await expect(reporter.addTap({ ...tap, ...options })).rejects.toThrow('Invalid tap');
  expect(await traceInteraction({ ...recorder, rageTapThreshold: 0 }, target, () => 4)).toBe(4);
  expect(await reporter.getBreadcrumbs()).toHaveLength(3);
  await reporter.destroy();
});
