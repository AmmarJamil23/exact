import {
  beginTrace, captureException, captureMessage, feedback, finishTrace, initialize, log, metric,
  type ReportContext,
} from 'local/reporter';
import { withErrorReporting, withTrace } from './report';

export async function startReporting(): Promise<boolean> {
  await initialize({
    deployment: {
      environment: 'development', release: 'dev.exact.sentrysample@local', dist: null,
      trackSessions: false,
      tags: [{ key: 'example', value: 'checkout' }],
      contexts: [],
    },
  });
  return true;
}

function rejectCoupon(): never {
  throw new Error('The coupon has expired.');
}

export async function applyCoupon(): Promise<string> {
  const span = { name: 'Apply coupon', operation: 'checkout.coupon' };
  const attributes = [{ key: 'reason', value: 'expired' }];
  return withTrace({ beginTrace, finishTrace }, span, async (trace, result) => {
    const details: ReportContext = {
      trace,
      userId: 'demo-customer',
      tags: [{ key: 'screen', value: 'checkout' }],
      fingerprint: ['{{ default }}', 'coupon-expired'],
      contexts: [{
        name: 'coupon', strings: attributes,
        flags: [{ key: 'applied', value: false }], numbers: [{ key: 'attempt', value: 1 }],
      }],
      breadcrumbs: [{ category: 'ui.action', message: 'Apply coupon' }],
    };
    result.failed = true;
    result.attributes = attributes;
    const eventId = await withErrorReporting(
      rejectCoupon,
      locations => captureException({
        name: 'CheckoutError', code: 42, message: 'The coupon has expired.', details, frames: locations,
      }),
      id => id,
    );
    await log({ level: 'warn', message: 'Coupon rejected', attributes, trace });
    await metric({ kind: 'count', name: 'checkout.coupon_rejected', value: 1, attributes, trace });
    return eventId;
  });
}

export async function sendFeedback(eventId: string, message: string): Promise<string> {
  await feedback({ eventId, message });
  return eventId;
}

export async function sendMessage(): Promise<string> {
  return captureMessage({
    message: 'Checkout opened',
    details: { userId: null, tags: [], contexts: [], fingerprint: [], breadcrumbs: [], trace: null },
  });
}
