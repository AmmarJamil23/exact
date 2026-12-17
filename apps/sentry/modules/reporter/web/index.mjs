import { captureException, init } from '@sentry/browser';

init({
  dsn: 'http://public@127.0.0.1:48761/1',
  defaultIntegrations: false,
  sendDefaultPii: false,
});

export async function report() {
  const error = new Error('The coupon has expired.');
  error.name = 'CheckoutError';
  return captureException(error);
}
