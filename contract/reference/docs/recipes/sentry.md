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

To use this in your own app, copy `modules/reporter`, `report.ts` and
`build-id.ts` from the example. Add `"local/reporter"` to `packages`
in `app.json` and prepare the SDK for each target as in the example.
Start with the loopback address. Initialize reporting once when you
have permission to collect reports. See `startReporting` in the example's
`app.ts` and the `reporting` resource in `app.contract`.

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
