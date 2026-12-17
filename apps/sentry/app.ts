import { captureException, captureMessage, feedback, log, metric, type ReportContext } from 'local/reporter';

export async function applyCoupon(): Promise<string> {
  const details: ReportContext = {
    userId: 'demo-customer',
    tags: [{ key: 'screen', value: 'checkout' }],
    breadcrumbs: [{ category: 'ui.action', message: 'Apply coupon' }],
  };

  const eventId = await captureException({
    name: 'CheckoutError',
    code: 42,
    message: 'The coupon has expired.',
    details,
  });
  const attributes = [{ key: 'reason', value: 'expired' }];
  await log({ level: 'warn', message: 'Coupon rejected', attributes });
  await metric({ kind: 'count', name: 'checkout.coupon_rejected', value: 1, attributes });
  return eventId;
}

export async function sendFeedback(eventId: string, message: string): Promise<string> {
  await feedback({ eventId, message });
  return eventId;
}

export async function sendMessage(): Promise<string> {
  return captureMessage({
    message: 'Checkout opened',
    details: { userId: null, tags: [], breadcrumbs: [] },
  });
}
