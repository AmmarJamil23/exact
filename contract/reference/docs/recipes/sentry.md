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
copy. With the reporting resource above, use `--skip startReporting`.
For an app without that resource, use `--initialize startReporting`.
The wrapper then waits for the function before each operation and
reports only when it returns `true`. Skip operations you already
report. The example's README covers the build steps and limitations.

## Report a request that failed in Contract

When a source has no TypeScript wrapper, the root component can observe
its result. Choose one place to report each failure. Watching a mutation
and wrapping its source with `reportAction` can report the same error twice.

For a small test, keep `startReporting` above. Put these functions beside
it in `app.ts`. Replace `saveOrder` with your real source after testing.

```ts
import { captureException } from 'local/reporter';
import { reportContractFailure } from './report';

export async function saveOrder(): Promise<string> {
  throw new Error('Example failure');
}

export async function recordFailure(code: string): Promise<string> {
  return reportContractFailure({ captureException }, { kind: 'mutation', subject: 'saved', code });
}
```

In `app.contract`, give the reporting call its own mutation. The user
can retry a failed save even if the reporter is offline.

```contract
component App:
  resource reporting = startReporting() as shape bool
  mutation saved as shape string
  mutation incident as shape string
  derive issue = match failure(saved) { case some(f) => f.code, case none => "" }
  task errorSeen when failed(saved) && !pending(reporting) && !failed(reporting) key=1:
    change(reportFailedOrder)
  action reportFailedOrder:
    send incident = recordFailure(issue)
  action save:
    send saved = saveOrder()
  view:
    column padding=20 gap=16 max-width="26rem" margin-left="auto" margin-right="auto":
      text "Checkout" font-size=26 font-weight=600
      button(
        "Save order", press=save, disabled=pending(saved), testId="save",
        height=46, border-radius=10, border-width=0, appearance="none",
        display="flex", align-items="center", justify-content="center",
        font-size=16, font-weight=600, color="light-dark(#ffffff, #17142e)",
        background-color="light-dark(#5342bd, #bcafff)"
      )
      if failed(saved):
        text "Couldn’t save your order. Try again."
```

Press **Save order** twice. Check for two `ContractFailure` events in the
same group. Each time the failure becomes active, `change` runs once.
The task observes the order result, so a failed report cannot trigger a loop.

Use a fixed declaration name for `subject`. Choose `resource`, `mutation`
or `collection` as appropriate. Use `write` for a named write. The helper keeps the standard
`offline`, `timeout`, `refused`, `shape`, `storage` and `error` codes.
Other codes become `domain`. Look in `contexts.contract` and the
`exact.failure` tag. The report omits the message, reason and inputs.
A settled request has no JavaScript stack. Use the TypeScript wrapper
above when you need the original throw site.
