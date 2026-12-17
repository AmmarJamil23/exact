import { expect, test } from 'bun:test';
import { getClient } from '@sentry/browser';
import { createReporter } from '../modules/reporter/web/index.mjs';

function receiver() {
  const items = [];
  const reporter = createReporter(() => ({
    async send([, envelope]) {
      items.push(...envelope);
      return { statusCode: 200 };
    },
    async flush() {
      return true;
    },
  }));
  return { reporter, items };
}

const anonymous = { tags: [], breadcrumbs: [], userId: null };

test('concurrent reports keep their own identity, breadcrumbs and deployment tags', async () => {
  const previous = getClient();
  const { reporter, items } = receiver();
  const details = {
    userId: 'user-7',
    tags: [{ key: 'ota_updates.channel', value: 'preview' }, { key: 'screen', value: 'cart' }],
    breadcrumbs: [{ category: 'ui.action', message: 'Apply coupon' }],
  };
  const [first, second] = await Promise.all([
    reporter.captureException({ name: 'CouponError', message: 'Expired', code: 42, details }),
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
  expect(error.tags).toMatchObject({ screen: 'cart', 'ota_updates.channel': 'preview' });
  expect(error.breadcrumbs).toMatchObject(details.breadcrumbs);
  expect(message.message).toBe('Ready');
  expect(message.user?.id).toBeUndefined();
  expect(message.tags?.screen).toBeUndefined();
  expect(message.breadcrumbs ?? []).toHaveLength(0);
});
