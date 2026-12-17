import { expect, test } from 'bun:test';
import { reportMessage, traceInteraction } from '../report.ts';
import { readyReceiver } from './receiver.mjs';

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
