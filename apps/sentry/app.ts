import {
  beginTrace, captureException, captureMessage, feedback, finishTrace, initialize, log, metric,
  reportDisplay,
} from 'local/reporter';
import { reportAction, webProfile } from './report';

export async function startReporting(): Promise<boolean> {
  await initialize({
    deployment: {
      environment: 'development', release: 'dev.exact.sentrysample@local', dist: null,
      trackSessions: false,
      errorSampleRate: 1,
      tracesSampleRate: 1,
      nativeProfileSampleRate: 0,
      mobileViewHierarchy: false,
      iosScreenshots: false,
      appleMetricKit: false,
      androidAnr: null,
      webProfile: webProfile(0),
      webInteractions: false,
      mobileReplay: null,
      webReplay: null,
      tags: [{ key: 'example', value: 'checkout' }],
      contexts: [],
    },
  });
  return true;
}

export async function checkoutDisplayed(epochAtZero: number, initialAt: number, fullAt: number): Promise<boolean> {
  await reportDisplay({ name: 'Checkout', epochAtZero, startedAt: null, initialAt, fullAt });
  return true;
}

function rejectCoupon(): never {
  throw new Error('The coupon has expired.');
}

export async function applyCoupon(): Promise<string> {
  const attributes = [{ key: 'reason', value: 'expired' }];
  const action = {
    name: 'Apply coupon', operation: 'checkout.coupon', attributes,
    error: { name: 'CheckoutError', code: 42, message: 'The coupon has expired.' },
    details: {
      userId: 'demo-customer',
      tags: [{ key: 'screen', value: 'checkout' }],
      featureFlags: [{ key: 'new-coupon-flow', value: true }],
      fingerprint: ['{{ default }}', 'coupon-expired'],
      contexts: [{
        name: 'coupon', strings: attributes,
        flags: [{ key: 'applied', value: false }], numbers: [{ key: 'attempt', value: 1 }],
      }],
    },
  };
  const reporter = { beginTrace, finishTrace, captureException };
  return reportAction(reporter, action, rejectCoupon, async (eventId, trace) => {
    try { await log({ level: 'warn', message: 'Coupon rejected', attributes, trace }); } catch {}
    try {
      await metric({ kind: 'count', name: 'checkout.coupon_rejected', value: 1, unit: null, attributes, trace });
    } catch {}
    return eventId;
  });
}

export async function sendFeedback(eventId: string, message: string): Promise<string> {
  await feedback({ eventId, message, name: null, email: null, attachments: [] });
  return eventId;
}

export async function sendMessage(): Promise<string> {
  return captureMessage({
    message: 'Checkout opened',
    details: {
      level: null, userId: null, tags: [], contexts: [], featureFlags: [], attachments: [], layout: null,
      fingerprint: [], breadcrumbs: [], trace: null,
    },
  });
}
