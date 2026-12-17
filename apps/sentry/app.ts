import { captureException, captureMessage, type ReportContext } from 'local/reporter';

export async function applyCoupon(): Promise<string> {
  const details: ReportContext = {
    userId: 'demo-customer',
    tags: [{ key: 'screen', value: 'checkout' }],
    breadcrumbs: [{ category: 'ui.action', message: 'Apply coupon' }],
  };

  return captureException({
    name: 'CheckoutError',
    code: 42,
    message: 'The coupon has expired.',
    details,
  });
}

export async function sendMessage(): Promise<string> {
  return captureMessage({
    message: 'Checkout opened',
    details: { userId: null, tags: [], breadcrumbs: [] },
  });
}
