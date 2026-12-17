import { expect, test } from 'bun:test';
import {
  reportAction, reportContractFailure, reportException, reportFields, reportMessage, traceRequest, withScope,
} from '../report.ts';
import { readyReceiver } from './receiver.mjs';

const events = items => items.filter(([header]) => header.type === 'event').map(([, data]) => data);

test('overlapping operations fork independent scopes and nested edits stay local', async () => {
  const { reporter, items } = await readyReceiver();
  await Promise.all(['east', 'west'].map(store => withScope(reporter, async parent => {
    const user = { id: store, data: [{ key: 'plan', value: 'paid' }] };
    const cart = { size: 2 };
    parent.scope.setUser(user);
    parent.scope.setTags({ store, screen: 'orders' });
    parent.scope.setContext('cart', cart);
    parent.scope.setExtras({ discount: 5, open: true });
    parent.scope.setFeatureFlag('coupon', true);
    parent.scope.setFingerprint(['cart', store]);
    parent.scope.setLevel('warning');
    cart.size = 0;
    user.data[0].value = 'mutated';
    await withScope(parent, async child => {
      child.scope.setUser(null);
      child.scope.setTag('screen', 'coupon');
      child.scope.setContext('cart', null);
      child.scope.setExtra('discount', false);
      child.scope.setFeatureFlag('coupon', false);
      await reportMessage(child, store + ' child', {
        level: 'info', extra: reportFields({ discount: 'expired' }), fingerprint: [],
      });
    });
    await reportMessage(parent, store + ' parent');
  })));
  await reportMessage(reporter, 'Unrelated');
  await reporter.destroy();
  const sent = events(items);
  expect(sent).toHaveLength(5);
  for (const store of ['east', 'west']) {
    const parent = sent.find(event => event.message === store + ' parent');
    const child = sent.find(event => event.message === store + ' child');
    expect(parent).toMatchObject({
      tags: { store, screen: 'orders' }, user: { id: store, data: { plan: 'paid' } },
      contexts: { cart: { size: 2 }, flags: { values: [{ flag: 'coupon', result: true }] } },
      extra: { discount: 5, open: true }, fingerprint: ['cart', store], level: 'warning',
    });
    expect(child).toMatchObject({
      tags: { store, screen: 'coupon' }, contexts: { flags: { values: [{ flag: 'coupon', result: false }] } },
      extra: { discount: 'expired', open: true }, level: 'info',
    });
    expect(child.contexts.cart).toBeUndefined();
    expect(child.user?.id).toBeUndefined();
    expect(child.fingerprint).toBeUndefined();
  }
  const following = sent.at(-1);
  expect(following.user?.id).toBeUndefined();
  expect(following.tags?.store).toBeUndefined();
  expect(following.contexts.flags).toBeUndefined();
  expect(following.extra?.discount).toBeUndefined();
});

test('event overrides and filters receive a fresh copy of the scope on all capture paths', async () => {
  const { reporter, items } = await readyReceiver();
  await withScope(reporter, async scoped => {
    scoped.scope.setTag('area', 'cart');
    scoped.scope.setUser({ id: 'customer' });
    scoped.scope.setContext('coupon', { valid: false });
    scoped.scope.setExtra('total', 35);
    const details = {
      tags: [{ key: 'area', value: 'checkout' }], user: null, extra: null,
      contexts: [{ name: 'coupon', ...reportFields({ valid: true }) }],
    };
    await reportException(scoped, new Error(), { details });
    await reportMessage({
      ...scoped,
      beforeSend(event) {
        event.details.tags[0].value = 'changed';
        event.details.user.id = 'changed';
        event.details.contexts[0].flags[0].value = true;
        return event;
      },
    }, 'Filtered');
    const problem = new Error('original');
    const action = { name: 'Pay', operation: 'cart.pay' };
    await expect(reportAction(scoped, action, () => { throw problem; })).rejects.toBe(problem);
    await reportContractFailure(scoped, { subject: 'orders', kind: 'resource', code: 'offline' });
    const origin = 'https://shop.test';
    await traceRequest(scoped, {
      method: 'GET', route: '/cart', url: origin + '/cart', trustedOrigins: [origin], captureFailures: scoped,
    }, async () => ({ status: 503 }));
  });
  await reporter.destroy();
  const [handled, changed, ...other] = events(items);
  expect(handled.tags.area).toBe('checkout');
  expect(handled.user?.id).toBeUndefined();
  expect(handled.extra?.total).toBeUndefined();
  expect(handled.contexts.coupon.valid).toBe(true);
  expect(changed).toMatchObject({ tags: { area: 'changed' }, user: { id: 'changed' } });
  expect(other).toHaveLength(3);
  for (const event of other) {
    expect(event).toMatchObject({
      tags: { area: 'cart' }, user: { id: 'customer' }, extra: { total: 35 }, contexts: { coupon: { valid: false } },
    });
  }
  expect(other[1].contexts.contract.subject).toBe('orders');
  expect(other[2].contexts.response.status_code).toBe(503);
});

test('edits to an event and its attachments leave reusable input and active spans intact', async () => {
  const { reporter, items } = await readyReceiver();
  const trace = await reporter.beginTrace({ name: 'Cart', operation: 'ui.action', parent: null, remote: null });
  const details = {
    user: { id: 'customer', data: [{ key: 'plan', value: 'paid' }] },
    tags: [{ key: 'screen', value: 'cart' }], featureFlags: [{ key: 'coupon', value: true }],
    contexts: [{ name: 'cart', ...reportFields({ total: 35 }) }],
    breadcrumbs: [{ category: 'ui', message: 'Open', data: reportFields({ attempt: 1 }) }],
    extra: reportFields({ shipping: true }), fingerprint: ['cart'], trace,
    attachments: [{ filename: 'report.txt', contentType: 'text/plain', data: new Uint8Array([65]) }],
    layout: { width: 10, height: 10, boxes: [{ x: 0 }], hierarchy: new Uint8Array([123, 125]) },
  };
  const original = structuredClone(details);
  await reportMessage({
    ...reporter,
    beforeBreadcrumb(step) {
      step.data.numbers[0].value = 2;
      return step;
    },
    beforeSend({ details: event, ...rest }) {
      event.user.data[0].value = 'filtered';
      event.tags[0].value = 'checkout';
      event.featureFlags[0].value = false;
      event.contexts[0].numbers[0].value = 0;
      event.extra.flags[0].value = false;
      event.fingerprint[0] = 'checkout';
      event.trace.spanId = '0'.repeat(16);
      event.attachments[0].data.fill(66);
      event.layout.boxes[0].x = 2;
      event.layout.hierarchy.fill(0);
      return { ...rest, details: { ...event, layout: null, trace: null } };
    },
  }, 'Filtered', details);
  expect(details).toEqual(original);
  await reportMessage(reporter, 'Unrelated', { ...details, layout: null });
  await reporter.finishTrace({ trace, status: 'ok', attributes: null });
  await reporter.destroy();
  const [filtered, unrelated] = events(items);
  expect(filtered).toMatchObject({ user: { data: { plan: 'filtered' } }, contexts: { cart: { total: 0 } } });
  expect(unrelated).toMatchObject({ user: { data: { plan: 'paid' } }, contexts: { cart: { total: 35 } } });
  expect(items.filter(([header]) => header.type === 'attachment').map(([, bytes]) => bytes[0])).toEqual([66, 65]);
});

test('screen checks fail closed for one event and keep its error and ordinary attachments', async () => {
  const original = new Error('private');
  const layout = { width: 10, height: 10, boxes: [{ x: 1 }], hierarchy: new Uint8Array([123, 125]) };
  const file = { filename: 'stats.txt', contentType: 'text/plain', data: new Uint8Array([65]) };
  const details = { layout, attachments: [file] };
  const sent = [];
  const capture = async event => { sent.push(event.details); return 'saved'; };
  const recorder = {
    captureMessage: capture, captureException: capture,
    beforeSend: event => ({ ...event, details: { ...event.details, excludeScreen: false, layout } }),
  };
  for (const decision of [false, undefined, 1, 'true', new Error('denied'), true]) {
    let value;
    const beforeScreenshot = async (event, error) => {
      value = [event.name, error];
      event.details.layout.boxes[0].x = 0;
      if (decision instanceof Error) throw decision;
      return decision;
    };
    expect(await reportException({ ...recorder, beforeScreenshot }, original, { details })).toBe('saved');
    expect(value).toEqual(['Error', original]);
    expect(sent.at(-1)).toMatchObject({
      excludeScreen: decision !== true, layout: decision === true ? layout : null, attachments: [file],
    });
    expect(layout.boxes[0].x).toBe(1);
  }
  await withScope(recorder, async child => {
    child.scope.addEventProcessor(event => {
      event.details.excludeScreen = false;
      return event;
    });
    await reportMessage(child, 'Private', { ...details, excludeScreen: true });
    await reportMessage(child, 'Public', details);
  });
  expect(sent.at(-2)).toMatchObject({ excludeScreen: true, layout: null });
  expect(sent.at(-1)).toMatchObject({ excludeScreen: false, layout });
});

test('processors inherit the current chain and see history before the final filter', async () => {
  const { reporter, items } = await readyReceiver();
  const thrown = new Error('private');
  const originals = [];
  const recorder = {
    ...reporter,
    async beforeSend(event, original) {
      originals.push(original);
      return { ...event, message: event.message + ' final' };
    },
  };
  await reporter.addBreadcrumb({ item: { category: 'checkout', message: 'Paid' } });
  await withScope(recorder, async parent => {
    parent.scope.addEventProcessor(async (event, original) => {
      await Promise.resolve();
      expect(original).toBe('name' in event ? thrown : undefined);
      expect(event.details.breadcrumbs[0].message).toBe('Paid');
      return { ...event, message: event.message + ' parent' };
    });
    const first = reportMessage(parent, 'First');
    parent.scope.addEventProcessor(event => ({ ...event, message: event.message + ' later' }));
    await first;
    await withScope(parent, async child => {
      child.scope.addEventProcessor(event => {
        event.details.user = null;
        event.message += ' child';
        return event;
      });
      await reportException(child, thrown, { details: { user: { id: 'private' } } });
    });
    await reportMessage(parent, 'Last');
  });
  await reportMessage(reporter, 'Unrelated');
  await reporter.destroy();
  const [first, exception, last, unrelated] = events(items);
  expect(first.message).toBe('First parent final');
  expect(exception.exception.values.at(-1).value).toBe('Handled application error parent later child final');
  expect(exception.user?.id).toBeUndefined();
  expect(last.message).toBe('Last parent later final');
  expect(unrelated.message).toBe('Unrelated');
  expect(originals).toEqual([undefined, thrown, undefined]);
  expect(JSON.stringify(items)).not.toContain('private');
});

test('a rejected, dropped or misclassified event never reaches the final filter or recovery callback', async () => {
  const { reporter, items } = await readyReceiver();
  const thrown = new Error('private');
  const calls = [];
  const source = { ...reporter, beforeSend: event => { calls.push('final'); return event; } };
  for (const processor of [
    () => null, async () => { throw new Error('failed'); },
    ({ name, ...event }) => name ? event : { ...event, name: 'Unexpected' },
  ]) {
    await withScope(source, async scoped => {
      scoped.scope.addEventProcessor(processor);
      await expect(reportMessage(scoped, 'private')).rejects.toThrow();
      await expect(reportAction(scoped, { name: 'Cart', operation: 'ui.action' }, () => { throw thrown; },
        () => calls.push('recover'))).rejects.toBe(thrown);
    });
  }
  await reporter.destroy();
  expect(calls).toEqual([]);
  expect(events(items)).toEqual([]);
});

test('a request rejection rethrown through an action keeps one id and both spans', async () => {
  const { reporter, items } = await readyReceiver();
  const failure = Object.freeze(new Error('private failure'));
  const origin = 'https://shop.test';
  const action = { name: 'Checkout', operation: 'checkout.pay' };
  const request = { method: 'POST', route: '/orders/:id', url: origin + '/orders/private', trustedOrigins: [origin] };
  const id = await withScope(reporter, async scoped => {
    const captureFailures = { ...scoped, networkErrors: true };
    return reportAction(scoped, action, async parent => {
      await traceRequest(scoped, { ...request, captureFailures, parent }, () => Promise.reject(failure));
    }, eventId => eventId);
  });
  await reporter.destroy();
  expect(events(items)).toHaveLength(1);
  const [event] = events(items);
  expect(event.event_id).toBe(id);
  expect(event.exception.values.at(-1).type).toBe('HttpClientError');
  const spans = items.filter(([h]) => h.type === 'span').flatMap(([, data]) => data.items);
  expect(spans.map(span => span.name)).toEqual(['POST /orders/:id', 'Checkout']);
  expect(spans[0].parent_span_id).toBe(spans[1].span_id);
  expect(event.contexts.trace.span_id).toBe(spans[0].span_id);
  expect(JSON.stringify(items)).not.toContain('private');
});

test('one scope shares a pending capture and another scope can report the same frozen object', async () => {
  const { reporter, items } = await readyReceiver();
  const original = Object.freeze(new Error('private'));
  let processed = 0;
  const ids = await Promise.all(['a', 'b'].map(user => withScope(reporter, async scoped => {
    scoped.scope.setUser({ id: user });
    scoped.scope.addEventProcessor(async event => {
      processed++;
      await Promise.resolve();
      return event;
    });
    const [a, b] = await Promise.all([reportException(scoped, original), reportException(scoped, original)]);
    expect(b).toBe(a);
    expect(await reportException(scoped, original)).toBe(a);
    return a;
  })));
  await reporter.destroy();
  expect(processed).toBe(2);
  expect(ids[0]).not.toBe(ids[1]);
  expect(events(items).map(e => [e.user.id, e.event_id]).sort()).toEqual([['a', ids[0]], ['b', ids[1]]]);
});

test('filtering one object also protects its rethrow, without hiding new failures, messages or primitive throws', async () => {
  const { reporter, items } = await readyReceiver();
  const rejected = new Error('private');
  const action = { name: 'Checkout', operation: 'checkout.pay' };
  await withScope(reporter, async scoped => {
    const blocked = { ...scoped, beforeSend: () => null };
    await expect(reportException(blocked, rejected)).rejects.toThrow('filtered');
    await expect(reportAction(scoped, action, () => { throw rejected; }, () => 'wrong')).rejects.toBe(rejected);
    expect(events(items)).toEqual([]);
    for (let i = 0; i < 2; i++) {
      await reportException(scoped, new Error('private'));
      await reportException(scoped, 'private');
      await reportMessage(scoped, 'Retry');
    }
  });
  await reporter.destroy();
  expect(events(items)).toHaveLength(6);
  expect(JSON.stringify(items)).not.toContain('private');
});
