import { createReporter } from '../modules/reporter/web/index.mjs';

export function receiver(context) {
  const items = [];
  const reporter = createReporter(() => ({
    async send([, envelope]) {
      items.push(...envelope);
      return { statusCode: 200 };
    },
    async flush() {
      return true;
    },
  }), false, context);
  return { reporter, items };
}

export const clientOptions = { dsn: 'http://public@127.0.0.1:48761/1', tracesSampleRate: 1, nativeProfileSampleRate: 0 };
export const defaults = { environment: 'test', ...clientOptions };

export async function readyReceiver() {
  const target = receiver();
  await target.reporter.initialize({ deployment: defaults });
  return target;
}
