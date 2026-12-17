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
