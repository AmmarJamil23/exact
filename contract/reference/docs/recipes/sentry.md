# Recipe: report a failed action to Sentry

A mutation turns a rejected promise into a result the view can handle.
Report the error inside the TypeScript operation while its stack is
available. Keep the failure path the caller already uses.

Run [the Sentry example](https://github.com/expo/exact/tree/main/apps/sentry)
in an Exact checkout. Start the receiver in its own terminal.

```sh
bunx sentry@4.8.0 local serve --host 127.0.0.1 --port 48761 --format json --attributes
```

Follow `apps/sentry/README.md` for the platform build. Press **Send test
error**. Match the ID on screen to the receiver's `event_id`. Send a
note and check its `contexts.feedback.associated_event_id`. The next
anonymous message should have a different ID and no customer ID.

To add the reporter to your own app, complete the checkout setup in
`apps/sentry/README.md`. From that checkout, run the following for web.

```sh
uv run --no-project python -B apps/sentry/setup_reporter.py /path/to/app --web
```

This registers `local/reporter` and adds its sources. The app owns the
implementation. See the example for other targets. Start reporting once
you have permission. In `app.ts`, begin with the loopback address.

```ts
import { initialize } from 'local/reporter';
import { reportingOptions } from './report';

export async function startReporting(): Promise<boolean> {
  const deployment = reportingOptions({
    dsn: 'http://public@127.0.0.1:48761/1',
    environment: 'development',
    tracesSampleRate: 1,
  });
  await initialize({ deployment });
  return true;
}
```

The example calls `startReporting()` from the `reporting` resource in
`app.contract`. It records all traces locally. Omit `tracesSampleRate`
to skip recording local root traces.

For an existing `saveOrder` that returns the saved order's ID, wrap the
call in `app.ts`. Use a fixed action name. Keep order details, request
bodies and tokens out of the report.

```ts
import { beginTrace, captureException, finishTrace } from 'local/reporter';
import { reportAction } from './report';

export async function submitOrder(): Promise<string> {
  const reporter = { beginTrace, captureException, finishTrace };
  const action = { name: 'Submit order', operation: 'checkout.submit' };
  return reportAction(reporter, action, () => saveOrder());
}
```

The helper records the duration and reports a thrown error or rejection
with the action breadcrumb. It returns the original value on success and
rethrows the original failure even if reporting fails. Only `initialize`
starts reporting. Before initialization, the operation still runs and
the helper sends nothing. Use `await isEnabled()` from `local/reporter`
to check the current state. Release health, profiling and replay are off
by default.

For several operations, the example's `instrument.mjs` generates
`app.ts` from the named functions in `operations.ts` in a fresh build
copy. Skip startup and operations you already report. The example's
README covers the build steps and limitations.
