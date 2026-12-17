# Report errors to Sentry

Press **Send test error** to report an expired coupon as a `CheckoutError`.
Add a short test note and press **Send feedback**. The feedback references
the error by ID. Then press **Send anonymous message**. Check that only
the error carries the sample customer ID, screen tag and breadcrumb.
You can try this without a Sentry account.

The [sample](https://github.com/expo/exact/tree/main/apps/sentry) calls an
[app-owned module](../../modules/AUTHORING.md) from [TypeScript](app.ts).
The [web provider](modules/reporter/web/index.mjs) uses `@sentry/browser`.
The [Apple provider](modules/reporter/apple/Reporter.swift) uses Sentry
Cocoa on iOS and macOS. The [Android provider](modules/reporter/android/Reporter.kt)
uses Sentry Android. All send to a local receiver on the development
machine. Match the ID shown in the app with the `event_id` in the terminal
to confirm delivery.

For an existing app, start the receiver and [install the reporter](#use-the-pattern-in-an-app).
For the demo, choose [web](#run-on-the-web), [Android](#run-on-android)
or [iOS and macOS](#prepare-the-apple-sdk). Once an error arrives, you
can [resolve the line on web](#look-up-a-browser-error-locally) or
[native](#find-the-original-typescript-line-on-native), or
[trace and profile the action](DIAGNOSTICS.md).

## Start the receiver

In one terminal, run [Sentry Local](https://cli.sentry.dev/commands/local/)
and leave it open.

```sh
bunx sentry@4.8.0 local serve --host 127.0.0.1 --port 48761 --format json --attributes
```

In a second terminal, start at the root of an Exact 3 checkout with
[Rust and Bun installed](https://exact.expo.dev/docs/start). Run the setup
once, then choose a platform below.

```sh
bun install --frozen-lockfile
(cd apps/sentry && bun install --frozen-lockfile)
cargo build --locked -p exact-cli -p exact-js-ts-build -p contract --bin exact --bin exact-ts-build --bin contract
export PATH="$PWD/target/debug:$PATH"
work=$(mktemp -d)
ln -s "$PWD/apps/sentry/node_modules" "$work/node_modules"
mkdir "$work/bin"
ln -s "$work/node_modules/.bin/esbuild" "$work/bin/esbuild"
ln -s "$work/node_modules/.bin/tsc" "$work/bin/tsc"
ln -s "$PWD/target/debug/exact-ts-build" "$work/bin/exact-ts-build"
export EXACT_TS_TOOLS_DIR="$work"
exact check apps/sentry/app.contract --strict
contract build apps/sentry/app.contract --target android -o "$work/test.plan"
bun test apps/sentry/tests
```

## Run on the web

The sample's install step [bundles the browser SDK](modules/reporter/web/prepare.mjs)
with a private registry. A second Sentry client on the page can otherwise
add its users, breadcrumbs, processors and files to the app's reports.
If install scripts are disabled, run `bun apps/sentry/modules/reporter/web/prepare.mjs`
after installing dependencies. The generated SDK stays out of Git.

```sh
exact --static-web build apps/sentry --out "$work/web" --json > "$work/web.json"
bun web/serve/serve.mjs --publication "$work/web"
```

Open the loopback URL the server prints. Try the actions above. Look for
two different IDs and the matching events in the first terminal.

## Run on Android

Start one arm64 emulator. With the Android SDK, NDK, JDK 17, Kotlin
compiler and [uv](https://docs.astral.sh/uv/) installed, prepare a copy
and forward the emulator's loopback port to the receiver.

```sh
rustup target add aarch64-linux-android
(cd apps/sentry && uv run --no-project python -B -m unittest discover -s tests)
uv run --no-project python apps/sentry/prepare_android.py "$work/android"
android/hybrid/build.sh "$work/android" --core --profile host-dev --allow-cleartext --out "$work/sentry.apk"
adb -e reverse tcp:48761 tcp:48761
adb -e install -r "$work/sentry.apk"
adb -e shell am start -n dev.exact.sentrysample/exact.android.ExactActivity
```

Use `--allow-cleartext` only for this local HTTP test. A normal Android
build can queue an event and show its ID while the device blocks HTTP.
Use HTTPS for a hosted project.

The [setup script](prepare_android.py) verifies the libraries by SHA-256
and prepares Sentry Android 8.69.0 for manual startup. It omits the two
automatic startup providers and moves the SDK's shrinker rules into its
JAR for R8. The sample uses activity callbacks in place of the AndroidX
process lifecycle provider. It omits the optional AndroidX frame aggregator and
gesture integrations. It declares Internet access in
`app.json`. No SDK binaries go in the checkout.

## Prepare the Apple SDK

On a Mac with Xcode and [uv](https://docs.astral.sh/uv/), prepare a
temporary copy. The [setup helper](setup_reporter.py) verifies the
[Sentry Cocoa 9.37.0 dynamic framework](https://github.com/getsentry/sentry-cocoa/releases/tag/9.37.0)
by SHA-256 and extracts the requested slices.

```sh
mkdir -p "$work/sentry"
cp -R apps/sentry/app.json apps/sentry/app.contract apps/sentry/app.ts apps/sentry/report.ts apps/sentry/build-id.ts apps/sentry/modules "$work/sentry/"
uv run --no-project python -B apps/sentry/setup_reporter.py "$work/sentry" --ios-simulator --macos
reporter="$work/sentry/modules/reporter"
```

### iOS Simulator

On Apple silicon, boot one iPhone simulator. Build the app from source so
the executable links the Swift provider and embeds the framework.

```sh
rustup target add aarch64-apple-ios-sim
cargo run --locked -p exact-apple-tool --bin exact-apple-tool -- build simulator core development --app "$work/sentry/app.contract"
bundle=target/skelios/simulator-sentry-core-development/Hello.app
id=$(plutil -extract CFBundleIdentifier raw "$bundle/Info.plist")
xcrun simctl install booted "$bundle"
xcrun simctl launch booted "$id"
```

Press **Send test error**. The simulator can reach the Mac at `127.0.0.1`.
On a physical phone that address points to the phone itself.

### macOS

```sh
(cd "$work/sentry" && exact build macos --out "$work/mac")
open "$work/mac/SentrySample.app"
```

Press **Send test error** and match the ID as on the web. Look for
`CheckoutError` and the `rejectCoupon` function in the exception frames.

## Check the related reports

The test error also records a warning log and increments
`checkout.coupon_rejected`. The log, metric and action all carry the
same attributes as the error's `coupon` context. Look for the string
`expired`, the boolean `false` and the number `1`. Leave the app
open for the SDK to flush these batches. Match the error's
`contexts.trace.trace_id` to the `Apply coupon` trace, log and metric.
The browser sends a span. The native SDKs send a transaction.

Use [`withTrace`](report.ts) around the work you want to measure.
Pass the supplied trace as `details.trace` on errors or messages, or
`trace` on logs and metrics. The helper calls `finishTrace` on success
and failure. If recording fails, the operation still runs. Use `null`
for an unrelated report. Set `tracesSampleRate` between 0 and 1 at
startup. The sample records every trace. A value of 0 skips local root
traces while keeping errors and the sampling decision on requests.
The SDK can still send a `client_report` with counts and reasons for
discarded items. Set `sendClientReports: false` in `reportingOptions`
to omit those counts.

`errorSampleRate` controls the fraction of errors and messages the SDK
keeps, independently of traces. Leave it at 1 to verify event IDs. At
0, both capture calls reject without an ID. A failed action still sends
its trace if sampled and rethrows the original error. Standalone feedback
also works. This setting can affect native crash reports too. It is a
volume control, so other data such as session counts can still be sent.

With fractional rates, the native SDKs can return an empty ID, which
the provider rejects. The browser SDK can allocate an ID even for an
event it discards. Check the receiver before relying on an ID for
linked feedback. Never retry a failed purchase to get a report.

To connect work across screens, see [navigation and HTTP spans](DIAGNOSTICS.md#trace-navigation-and-http-requests).
You can also [profile a TypeScript call](DIAGNOSTICS.md#profile-a-typescript-call-in-ibex),
[inspect an app hang](DIAGNOSTICS.md#investigate-a-frozen-screen)
or [record a masked replay](DIAGNOSTICS.md#record-a-masked-mobile-replay).

### Retry an offline report

Stop the receiver, send a message and copy the ID. Give the SDK time
to persist the failed request. Restart the receiver and relaunch the app
or reload the page. Look for the original ID without pressing a button.

Set `maxCacheItems` in `reportingOptions` to keep 1 through 100 envelopes
per DSN. The default is 30. New arrivals displace the oldest. The native
SDKs manage their own disk caches. The [web outbox](modules/reporter/web/outbox.mjs)
uses IndexedDB and skips envelopes over 256 KiB. It removes expired items
on the first access after 24 hours. On web and Android, `maxQueueSize`
sets a separate limit of 1 through 100 pending sends in memory.

Retries are best effort.
Closing a page mid-request, a full queue or blocked storage can lose a
report. On Android a startup cache scan can resend an envelope that is
still in flight. Compare event IDs when counting reports at a test receiver.
Feedback and customer IDs can remain on disk. Set `webOfflineCache: false`
at startup to skip reading and writing the web cache. Previously stored
data remains until a later access or the user clears site data.

### Before restarting for an update

After initialization, call `await crashedLastRun()` from `local/reporter`
to decide whether to offer recovery. The native SDKs return `true` or
`false` for a known result. An unknown result, including on web, is
`null`. Disabling native crash handling also returns `null`.
This check covers crashes the SDK detects. A normal exit, an OS
kill or a handled exception can leave no crash marker.

Before replacing the running bundle, call
`await flush({ timeoutMs: 2000 })` from the same module. The timeout
accepts 1 through 10,000 milliseconds. This gives the SDK time to drain
pending reports, including batched logs and metrics, and leaves it
available for subsequent calls. Completion cannot guarantee delivery.
Keep this wait out of interaction handlers and allow the update to
proceed if reporting fails.

## Use the pattern in an app

After the [checkout setup](#start-the-receiver), run the
[setup helper](setup_reporter.py) from the Exact root. Use the directory
containing your app's `app.json` and `app.contract`.

```sh
app=/path/to/your/app
uv run --no-project python -B apps/sentry/setup_reporter.py "$app" --web
```

The first run uses `exact module new reporter` to register the package.
Review and commit `app.json`, `modules/reporter`, [report.ts](report.ts)
and [build-id.ts](build-id.ts) in your app. The helper refuses name
collisions. It leaves your Contract, TypeScript entry point, package
manager and install scripts alone. Repeating the command keeps your
edits to the implementation and checks that the declaration still matches.

Add `--ai` to install [report-ai.ts](report-ai.ts) for
[agent, model and tool spans](DIAGNOSTICS.md#trace-an-ai-operation).
This can also be added later. Omit the flag on subsequent runs if
you customize the helper.

Omit `--web` to install just the sources. With `--web`, the helper
bundles the browser SDK using this sample's pinned dependencies.
Run it again after a fresh checkout to recreate the ignored bundle.
Run `bun apps/sentry/tests/replay.browser.mjs` when upgrading the SDK
to check isolation with a second SDK on the page.

For Android, use `--android`. This adds `android.permission.INTERNET`
to `android.permissions` in `app.json` and stages the same verified
libraries as the [Android example](#run-on-android). Review and commit
the permission. Add `--replay` only for builds that need the recorder.
Use a fresh checkout to switch back to the smaller build. Staging the
library leaves recording off.

```sh
uv run --no-project python -B apps/sentry/setup_reporter.py "$app" --android
```

For Apple, combine `--ios-simulator`, `--ios` (device) and `--macos`
as needed. To reuse an archive from a build cache, include
`--apple-archive /path/to/Sentry-Dynamic.xcframework.zip`. The helper
checks the same digest offline. You can prepare several targets together.

```sh
uv run --no-project python -B apps/sentry/setup_reporter.py "$app" --web --android --ios-simulator --macos
```

The [module declaration](modules/reporter/module.contract) supplies the
TypeScript argument types. Use [`reportingOptions`](report.ts) to set
the public DSN and environment. The defaults keep all reported errors
and messages. Tracing, release health, profiling, screenshots, view
hierarchies, replay and interaction monitoring are opt-in. The sample
also enables tracing. Call `initialize` once you have permission to report.

```ts
import { initialize } from 'local/reporter';
import { reportingOptions } from './report';

export async function startReporting(): Promise<boolean> {
  const deployment = reportingOptions({
    dsn: 'http://public@127.0.0.1:48761/1',
    environment: 'development',
  });
  await initialize({ deployment });
  return true;
}
```

Each call gets a fresh scope. Use a short,
non-sensitive description and omit user IDs unless you intend to send them.

```ts
import { beginTrace, captureException, finishTrace } from 'local/reporter';
import { reportAction } from './report';

export async function submit(): Promise<string> {
  const reporter = { beginTrace, captureException, finishTrace };
  const action = { name: 'Submit order', operation: 'checkout.submit' };
  return reportAction(reporter, action, saveOrder);
}
```

Here `saveOrder` is the function that does the work. Exact turns failures
into mutation or resource results, so a global error handler can miss them.
Wrap each operation at its entry point. The helper times the operation,
adds an action breadcrumb on failure and reports thrown errors and rejected
promises. It rethrows the original failure even if reporting fails.
[The sample](app.ts) supplies a public error description and an optional
fourth argument to recover with the event ID so you can inspect it on screen.

Set `details.level` to change the [severity](https://docs.sentry.io/platforms/react-native/usage/set-level/)
of one report. Use `debug`, `info`, `warning`, `error` or `fatal`. The browser
also supports `log`, which maps to `info` on Apple and Android. Use `null`
for the defaults of `error` on exceptions and `info` on messages. A
severity change leaves the action's return value and failure path alone.

The helper follows up to five linked causes. It keeps up to 32 code
locations per error and omits exception text, directories and URL
parameters. Use a static action name.

When a caller already catches an error, use `reportException` inside
that catch. It returns the event ID without creating another action or
rethrowing the original value. Only report the failure once.

```ts
import { captureException } from 'local/reporter';
import { reportException } from './report';

export async function restoreCart(): Promise<string> {
  try {
    return await loadCart();
  } catch (error) {
    try { await reportException({ captureException }, error); } catch {}
    return 'empty';
  }
}
```

This reports a standard error type and the text `Handled application error`.
For a custom description or an existing trace, pass a third argument
with `error` and `details` as in `reportAction`. Both helpers support
the same [filter](#filter-reports-before-capture). A filtered report
rejects without an ID.

Use tags to filter events and `contexts` to describe the state at the
time of the failure. For example, the sample's `coupon` context keeps
the attempt number, a boolean and a short reason. Leave `fingerprint`
empty for default grouping. Include `{{ default }}` and a stable value
to separate one failure mode within a group. Avoid identifiers specific
to a customer or request.

For extra fields on one failure or message, pass
`extra: reportFields({ step: 'cart', items: 3, applied: false })` in
`details`. Import `reportFields` from `./report`. It accepts strings,
booleans and finite numbers. Keep `code` free for the native error code.

Leave `details.user` unset for an anonymous event. To identify one
customer, supply `user: { id: 'demo-customer' }`. The other optional
fields are `username`, `email`, `ipAddress` and `data` (string key and
value pairs). Supply at least one identifier. Data alone is ignored.
Send only fields you have permission to collect. Review the project's
[IP address settings](https://docs.sentry.io/platforms/react-native/enriching-events/identify-user/)
before relying on omission for privacy. Extra fields cannot set the user.
The next report gets its own fields, even when the two share a trace.

Pass the boolean experiments that affected the action in
`details.featureFlags`. Look for `new-coupon-flow` in
`contexts.flags.values` on the error and `flag.evaluation.new-coupon-flow`
on the action span. The anonymous message has neither. The reporter
does not store these flags on the installation or infer them at crash time.

To include [breadcrumbs](https://docs.sentry.io/platforms/react-native/enriching-events/breadcrumbs/)
in one report, pass them in `details.breadcrumbs`, oldest first. Only
`category` and `message` are required. For example, add this to `details`.

```ts
breadcrumbs: [{
  category: 'checkout', message: 'Viewed cart', kind: 'navigation', level: 'info',
  data: reportFields({ items: 2, redeemed: false }),
}],
```

Use `timestampMs` for the time of the step in whole milliseconds since
the Unix epoch. Otherwise the SDK uses the time of capture. `kind` maps
to the Sentry breadcrumb type. Levels follow event severity with
`critical` also accepted as `fatal`. Keep text and data free of personal
details. `maxBreadcrumbs` in `reportingOptions` sets the limit on stored
and per-event steps, including the action itself on failure. It defaults
to 100. Choose a smaller integer or use 0 to disable both.

To keep selected steps between calls, store them in the reporter module
and pass `getBreadcrumbs` to the helpers that should include them.

```ts
import { addBreadcrumb, captureMessage, clearBreadcrumbs, getBreadcrumbs } from 'local/reporter';
import { recordBreadcrumb, reportMessage } from './report';

export async function openedCart(): Promise<void> {
  await recordBreadcrumb({
    addBreadcrumb,
    beforeBreadcrumb: item => item.category === 'navigation' ? { ...item, data: null } : null,
  }, { category: 'navigation', message: 'Opened cart' });
}

export async function reportRetry(): Promise<string> {
  return reportMessage({ captureMessage, getBreadcrumbs }, 'Retried checkout');
}

export async function signedOut(): Promise<void> {
  await clearBreadcrumbs();
}
```

The module timestamps each step and keeps the newest ones in memory.
Pass `getBreadcrumbs` with `captureException` for errors. The helper
prepends the history to event-specific steps before calling `beforeSend`.
Leave it out for an unrelated event. Clear the history when switching
users. Shutdown and session disposal clear it too. Native crashes and
direct SDK calls have no access to this history.

Set `enableAppLifecycleBreadcrumbs: true` in `reportingOptions` to store
app state changes in this same history. Pass `getBreadcrumbs` to the
reports that need them or use [`--breadcrumbs`](#cover-several-typescript-operations).
On Android and iOS, try leaving the app and reopening it after startup.
Look for `app.lifecycle` steps with `data.state` set to `background` and
`foreground`. On the web those states follow page visibility. Apple
also records changes between `active` and `inactive` on iOS and macOS.
The module stores only the state and time. These steps bypass
`beforeBreadcrumb`. You can still remove them in `beforeSend`.
This works independently of release health.

Use the same synchronous `beforeBreadcrumb` function on calls to
`recordBreadcrumb`, `reportAction` and `traceRequest` to filter new
steps before storing them. The capture helpers also apply the filter to
new steps in `details`. Returning `null` or throwing drops that step.
Previously stored steps are not filtered again. The low-level
`addBreadcrumb` call bypasses this TypeScript filter.

### Share context for one operation

Use [scopes](https://docs.sentry.io/platforms/react-native/enriching-events/scopes/)
when several reports need the same data. Pass the scoped recorder to
the helpers inside the callback.

```ts
import { captureMessage } from 'local/reporter';
import { reportMessage, withScope } from './report';

export async function checkCart(): Promise<string> {
  return withScope({ captureMessage }, async scoped => {
    scoped.scope.setTag('screen', 'checkout');
    scoped.scope.setContext('cart', { items: 2 });
    scoped.scope.addEventProcessor(event => {
      event.details.user = null;
      return event;
    });
    await reportMessage(scoped, 'Checkout opened');
    return reportMessage(scoped, 'Cart ready');
  });
}
```

Each call to `withScope` copies its parent's settings, so overlapping
actions can use different users. Set a user explicitly with `setUser`,
or clear it with `setUser(null)`. Other setters include `setTags`,
`setExtra`, `setExtras`, `setLevel`, `setFeatureFlag` and `setFingerprint`.
Event details override the scope by key or context name. A nested
callback can remove a context with `setContext(name, null)`.

Use [event processors](https://docs.sentry.io/platforms/react-native/enriching-events/event-processors/)
to apply multiple rules to messages and exceptions. The helper takes a
snapshot of the rules when capture begins. After loading breadcrumbs,
it awaits each rule in registration order and passes the result to the
next. A child inherits its parent's rules. The recorder's `beforeSend`
runs last. Each rule gets the report and the original thrown value, if
any. Keep the original private. Return the same kind of report or
`null` to drop it. A rule that throws also stops capture.

Only reports made through that recorder inherit these values. Pass
it as `captureFailures` for HTTP errors. The original recorder, SDK
crash handler, logs, and metrics stay independent. Do not retain the
scoped recorder after the operation.

When a failed HTTP request or module call throws through `reportAction`,
pass the same scoped recorder to both layers. The first handler to
capture the thrown object owns that report. Other handlers in that
scope share its result, including the event ID or a filter's rejection.
This keeps both spans and one error. Avoid reporting the same object
from inside its own processor or filter. Create a fresh scope for a
retry or a different user. New errors with identical messages, thrown
primitives and ordinary messages are separate events.

### Cover several TypeScript operations

For an entry point with named source functions, the
[instrumentation helper](instrument.mjs) can wrap them together. In a
fresh build copy, keep your functions in `operations.ts` beside
`report.ts`. Generate a new `app.ts` before building. For example, after
[setup](#use-the-pattern-in-an-app), add the `startReporting` function
above to your TypeScript entry point. For an app without a reporting
resource, initialize on the first wrapped call.

```sh
staged="$(mktemp -d)/app"
cp -R "$app" "$staged"
mv -n "$staged/app.ts" "$staged/operations.ts"
bun apps/sentry/instrument.mjs "$staged" --initialize startReporting
exact check "$staged/app.contract" --strict
```

With `--initialize`, the generator keeps that function private to
TypeScript. Each wrapped call awaits it before running the operation.
Check permission there. Return `true` after calling `initialize` with
the same settings each time. The reporter reuses the existing client.
Returning `false` or throwing runs the operation once without tracing,
capturing its error or adding a breadcrumb. This skips the wrapper's
reporting only. If permission is withdrawn, also
[shut down the SDK](#shut-down-reporting) to stop background collection.

If your Contract already calls `startReporting()`, as the sample does,
use `--skip startReporting` instead of `--initialize startReporting`.
That keeps startup in the Contract and avoids a check on every call.

The helper scans the exports without running your app and refuses to
overwrite an entry point. It also preserves a standalone `export const
grants` string literal, including a multiline template without
substitutions. A computed or re-exported grant is refused. The same
target restrictions apply after wrapping. For example, the native
`clock` grant permits `Date.now()` in Ibex, while the static web target
still refuses that global.

Use a separate `--skip name` for each function
that already reports its own errors. A skipped call keeps its original
signature. Each wrapped call returns a promise. It reports a thrown
error or rejected promise once at the entry point and preserves the
failure for the resource or mutation. Use stable public function names.
These appear in traces, errors and breadcrumbs. Arguments and exception
text stay out of these reports.

Add `--breadcrumbs` to remember the names of successful operations in
completion order. The next error includes those steps and the failing
action. Skip sensitive operations and account changes with `--skip`.
Clear the history on sign-out. For individual actions, pass
`addBreadcrumb` to `reportAction` to save successful steps and
`getBreadcrumbs` to include them when reporting a failure.

To reuse filters and sampling rules across generated operations, export
named functions from `operations.ts`. Here the first removes a specific
action's automatic error report. The second drops its breadcrumb. The
third samples one in ten traces for the remaining operations.

```ts
import type { ExceptionReport } from './report';
import type { ReportBreadcrumb } from 'local/reporter';

export function filter(event: ExceptionReport) {
  return event.message === 'refreshCart' ? null : event;
}

export function steps(item: ReportBreadcrumb) {
  return item.message === 'refreshCart' ? null : item;
}

export function sample({ name }: { name: string }) {
  return name === 'refreshCart' ? 0 : 0.1;
}
```

Add `--before-send filter --before-breadcrumb steps --traces-sampler sample`
to the generation command. Each flag is optional. Use a distinct name
for each hook and leave it out of `--skip`. The generated entry point
keeps the hooks private. Set a positive `tracesSampleRate` at startup
to enable the [sampler](DIAGNOSTICS.md#sample-different-operations-at-different-rates).
To [withhold screen files](DIAGNOSTICS.md#leave-a-sensitive-screen-out-of-one-report)
use `--before-screenshot includeScreen` and export the rule from
`operations.ts`. Use `--skip refreshCart` to bypass the hooks and
startup check for that operation.

Run the helper on a fresh copy for each build. Use `reportAction`
directly if you export other values or must preserve synchronous calls.
This covers
errors that reach the wrapped function's caller. Detached work, code
that catches its own errors and failures before startup need separate
handling.

### Observe a failed Contract request

For a resource, mutation, collection or named write that has no
TypeScript wrapper, see the [Contract example](../../contract/reference/docs/recipes/sentry.md#report-a-request-that-failed-in-contract).
It uses `failure(saved)` and a `change` task to report each failed attempt
once. Run `bun apps/sentry/tests/checkout.browser.mjs` with Chromium
installed to test first-call initialization, retries online and offline, and
check that feedback links to the correct checkout error.

To find the declaration from a native report, use the `kind` and
`subject` in `contexts.contract`. For the example's `saved` mutation,
take the private [plan map](#find-the-original-typescript-line-on-native)
from the same build, plus the installed plan and the source you used.

```sh
unzip -p "$work/sentry.apk" assets/app.plan > "$work/installed.plan"
bun apps/sentry/locate.mjs --contract "$work/symbols/app.plan.map.json" "$work/installed.plan" path/to/app.contract mutation saved
```

Use `hello.plan` in the iOS bundle or `Contents/Resources/plan.bin`
on macOS. The reader checks both hashes and the declaration before
printing the file, component, line and column. It handles directly named
resources and mutations. Collections and writes have no such map entries.

### Filter reports before capture

Add a `beforeSend` function to the recorder passed to `reportAction`.
It receives the prepared report and the value the app threw. Use
the original only to decide what to send. It can contain private data.

```ts
import { beginTrace, captureException, finishTrace } from 'local/reporter';
import { type ExceptionReport, reportAction } from './report';

export async function submit(): Promise<string> {
  const recorder = {
    beginTrace, captureException, finishTrace,
    beforeSend(event: ExceptionReport, original: unknown) {
      if (original instanceof Error && original.name === 'AbortError') return null;
      return { ...event, details: { ...event.details, user: null, attachments: [], layout: null } };
    },
  };
  return reportAction(recorder, { name: 'Submit order', operation: 'checkout.submit' }, saveOrder);
}
```

The filter can also return a promise. Returning `null` or throwing skips
the report. The action rethrows its original failure and skips recovery.
You can pass the same recorder as `captureFailures` for HTTP status
reports. A rejected transport passes its original error to the filter.
A returned response passes `undefined` and the app still receives its response.

Use `reportMessage({ captureMessage, beforeSend }, message, details)` for
messages. Its filter accepts a `MessageReport` and a dropped message
rejects without an ID. Omit `details` for an anonymous message.
To include the TypeScript caller, pass `attachStacktrace: true` next to
`captureMessage`. The stack appears on the current thread and uses the
same private maps as errors. An informational message leaves the session
error count unchanged. A filter can remove the stack by clearing `frames`.

To inspect the host at capture time, set `attachThreads: true` for
Android or `attachAllThreads: true` for iOS and macOS in `reportingOptions`.
Both default to false. The SDK takes a snapshot of host threads for
errors and messages. With `attachStacktrace` the message also keeps its
Ibex caller and private source map reference. Look for one current
thread named `Ibex` and separate host stacks. The snapshot can pause
other work and includes thread names. Review it locally before enabling
it in a release. The browser ignores these two native options.

This filter runs in the app before the module call. Direct SDK calls,
deployment context, traces, logs, feedback, replay and native crashes
have their own collection settings. Review those independently.

### Attach a diagnostic file

Pass bytes you have reviewed in `details.attachments` on the error or
message. The reporter never opens a file path. Inside the operation,
create the following array to send `{"ok":1}` with one report.

```ts
const attachments = [{
  filename: 'check.json',
  contentType: 'application/json',
  data: new Uint8Array([123, 34, 111, 107, 34, 58, 49, 125]),
}];
```

Use up to four nonempty files totaling at most 128 KiB. A filename
starts with an ASCII letter or digit and can include dots, underscores
and hyphens up to 128 characters. Use `text/plain`, `application/json`,
`application/octet-stream`, `image/png` or `image/jpeg`. Invalid
attachments reject the capture. Files can be retried from offline
storage. Replay masking does not apply to attachments. Never include
credentials, unscreened logs or private screenshots.

### Connect to a hosted project

Set `deployment.dsn` in [app.ts](app.ts) to the
[public DSN](https://docs.sentry.io/concepts/key-terms/dsn-explainer/)
of a test project and rebuild. This one setting selects the destination
on all four targets. Use an HTTPS URL with a public key and numeric
project ID. Plain HTTP is limited to `127.0.0.1` for local testing.
Keep authentication tokens out of the app. Never take the DSN from
user input or a link.

Check that the test event arrives in the intended project before sending
real data. An ID can appear even if the receiver is offline. Changing
the DSN requires [shutdown](#shut-down-reporting) and a fresh
initialization. An attempt to switch while active fails and leaves the
original destination in use.

## Identify a deployment

The `reporting` resource in [app.contract](app.contract) calls
[`startReporting`](app.ts) when the first screen loads. It sets the
environment, release, distribution (`dist`) and tags shared by reports.
Pass `null` for a release or distribution you want the native SDK to
infer. Use the same release and distribution when uploading symbols.
Keep the deployment constant for the life of the app.

Only `initialize` starts reporting. If the app needs consent, call it
after the user opts in. Direct capture calls reject until then.
`reportAction` still runs the operation and preserves its result or
failure. Use `await isEnabled()` from `local/reporter` to decide when to
offer feedback or other actions that depend on the SDK. This reports
local readiness even when the receiver is offline.

Each web mount owns its client. Native windows share the app's SDK.
Each new window calls `initialize` before reporting. Repeating the
same settings is safe. Changing any setting, including a collection
switch, rejects the call and leaves the original settings in force.
To apply a change, wait for `shutdown()`, then start again. A native
window can only join an SDK started by this reporter with the same
settings.

### Shut down reporting

Call `await shutdown()` from `local/reporter` when the app is done
reporting. It cancels unfinished traces, drains queued work and closes
the SDK. Native shutdown affects every window in the process. On the web
it closes only that mount and removes its observers. Browser spans
expose cancellation in `sentry.status.message`.

The SDK gets 2,000 milliseconds by default to flush on shutdown.
Set `shutdownTimeout` in `reportingOptions` to a whole number between
1 and 10,000 milliseconds. This setting controls the SDK's wait.
Ending spans, stopping recorders and other teardown can add time.

Wait for shutdown to finish before calling `initialize` again. The new
client needs its own deployment and fresh traces. Calls in between
cannot restart reporting. Shutdown can wait on I/O. Keep it outside
time-sensitive actions. Use [flush](#before-restarting-for-an-update)
if you need to keep recording.

Shutdown can send already accepted reports and does not delete offline
caches. Decide what the app may collect before startup. Do not rely on
shutdown to retract data or erase an earlier report.

### Identify an Expo Update

If your host supplies the metadata of the **running** update, pass it
to [`withExpoUpdate`](report.ts) before initializing the reporter.
Keep the native release and distribution unchanged. A downloaded update
may still be waiting to launch.

```ts
import { initialize, type ReportDeployment } from 'local/reporter';
import { withExpoUpdate, type RunningUpdate } from './report';

export async function start(deployment: ReportDeployment, running: RunningUpdate | null) {
  await initialize({ deployment: running ? withExpoUpdate(deployment, running) : deployment });
}
```

Filter by `expo.updates.update_id`, `expo.updates.channel` or
`expo.updates.runtime_version`. The `ota_updates` context records the
launch flags. Include `owner`, `slug` and `groupId` for the
[`expo-update-debug-url` tag](https://docs.expo.dev/guides/using-sentry/#usage-with-expo-update)
on a downloaded update. The helper omits this link on embedded launches.
The standalone sample has no update service and sends no update IDs.

When Android recovers a native crash, it rebuilds the update ID,
channel, runtime version and launch flags from the saved tags. Fields
that exist only in memory, such as launch duration, are unavailable.

### Check release health

Session tracking is off by default. The Apple and Android SDKs send a
distinct installation identifier with session reports, even when you
leave the user ID empty. Review your data collection policy before
enabling this in an app.

To try it locally, set `trackSessions: true` in `startReporting` and
rebuild. Set a release explicitly for web. The browser starts a session
for each mounted app and closes it on unmount. Native sessions follow
the app's foreground lifecycle.

To change the background timeout, set `sessionTrackingIntervalMillis`
in `reportingOptions`. Use a whole number of milliseconds, or zero to
start a new session on every return. Native defaults to 30 seconds.
On web, setting this option starts a new session when the app's
document becomes visible after the timeout. Leave it unset for one
session per mount. A session change does not sign out a user or
clear the app's breadcrumb history.

Open the app, press **Send test error** and look for a `session` item
with one error. The session stays open. Repeat the simulator crash test
to see a session with status `crashed` after relaunch.

On Android, switch to another app and return immediately. A second
error should update the same session ID. Leave the app in the background
past the SDK's session timeout and return. If the process stays alive,
look for an `exited` session followed by a new ID. With replay enabled,
the same boundary starts a new sampling decision. Pausing replay manually
keeps it paused across a foreground change.

## Look up a browser error locally

Add `--map` to the [web build](#run-on-the-web). Keep the JSON result outside
the published directory. In a second terminal connected to the local
receiver, run the following and press **Send test error**.

```sh
bunx sentry@4.8.0 local serve --host 127.0.0.1 --port 48761 --format json | bun apps/sentry/locate.mjs --web "$work/web.json" "$work/web"/assets/app.*.mjs
```

The reader verifies the published JavaScript against the full hash in
the report. Look for `original.filename` and `original.lineno` pointing
at the throw in `app.ts`. The build report contains no TypeScript source
text in its [private maps](../../web/README.md#private-typescript-source-maps).

### Stage web artifacts for a hosted project

Run the [release helper](release.py) on the sample or an app that
[uses the reporter](#use-the-pattern-in-an-app). It makes a private copy
with a fresh debug ID, builds the site and prepares a JavaScript and
map pair in `upload`. The original app keeps its empty [build-id.ts](build-id.ts).

```sh
uv run --no-project python -B apps/sentry/release.py web apps/sentry "$work/site"
uv run --no-project python -B apps/sentry/upload.py "$work/site"
```

Match the resolved ID to the `sourcemap` image under
`debug_meta.images` in the browser event. Publish only `$work/site/dist`.
Review the JavaScript and source paths before sending the private upload
directory to Sentry. These commands send no artifacts.

Use a new private directory outside the app for each release. The helper
copies the prepared app and links its local `node_modules`. Keep the same
dependencies available until the build finishes. For hoisted packages,
stage under the same workspace. The copy can include private source and
assets. Keep credentials outside the app and the release directory.

## Find the original TypeScript line on native

The native stack names positions in `app.bundle.mjs`. Build a private map
from the same revision, dependencies, tools and build mode as the app.
Use an output directory outside the app. Keep the bundle, map and
bytecode together and out of the published package.

```sh
mkdir "$work/symbols"
contract build apps/sentry/app.contract --map -o "$work/symbols/app.plan"
```

Set `bytecode` to the file from the app you launched. On iOS use
`bytecode="$bundle/app.ibc"`. On macOS use
`bytecode="$work/mac/SentrySample.app/Contents/Resources/app.ibc"`.
For Android, extract it from the APK.

```sh
bytecode="$work/android.ibc"
unzip -p "$work/sentry.apk" assets/app.ibc > "$bytecode"
```

While the receiver is running, attach a second terminal to the same
port. Press **Send test error** again. The [local reader](locate.mjs)
adds an `original` field with the file, line and column in `app.ts`.
The reader checks the bytecode, bundle and private map against the
hashes in `app.bundle.json`. Rebuild older symbol archives that lack
those hashes. Run only the matching app against this receiver.

```sh
bunx sentry@4.8.0 local serve --host 127.0.0.1 --port 48761 --format json | bun apps/sentry/locate.mjs "$work/symbols" "$bytecode"
```

The map omits source text and generated lines changed by dependency
rewrites. If admission changes the line count, the builder withholds the
map. This procedure leaves the original event in Sentry unchanged.

### Prepare source maps for a hosted project

Give each distinct native TypeScript bundle a fresh debug ID, including
each update. After preparing the SDKs, run this **before** building the
app. Use `"$work/sentry"` for the Apple example or `"$work/android"` for
Android. For an R8 release, [use the Android mode](#android) to generate
a second UUID for the mapping.

```sh
release="$work/native"
uv run --no-project python -B apps/sentry/release.py native "$work/sentry" "$release"
```

Build **`$release/app`** with your native builder, then set `bytecode`
as above. Check that the installed bytecode matches. The helper stages
a private upload directory with the map and a copy of the bundle.
It appends linking comments after the code to preserve frame positions.

```sh
uv run --no-project python -B apps/sentry/upload.py "$release" --bytecode "$bytecode"
```

Expect one resolved map with a debug ID. Compare it to the
`sourcemap` image in the exception's `debug_meta.images` for
`app:///app.bundle.mjs`. The check is local. For a hosted project,
review the staged JavaScript and source paths before using
[Sentry's upload command](https://docs.sentry.io/platforms/javascript/sourcemaps/uploading/cli/)
in CI. Keep credentials and the upload directory outside the app.

## Match native crashes to release symbols

Keep the private symbols from the **same build** as the executable. A
TypeScript update needs its own map and keeps the installed binary's
symbols. The [local checks](native-symbols.mjs) below compare the
architecture and debug IDs and require debug information. Nothing is
uploaded. Keep these files outside the public app and web directory.

### Apple

Build an unsigned release of the temporary Mac app and extract its
private dSYM. Use a fresh output directory.

```sh
(cd "$work/sentry" && exact build macos --release --unsigned --out "$work/release")
unzip -q "$work/release/"*.dSYM.zip -d "$work/private"
binary="$work/release/SentrySample.app/Contents/MacOS/SentrySample"
bun apps/sentry/native-symbols.mjs check "$binary" "$work/private/"*.dSYM/Contents/Resources/DWARF/SentrySample
bunx sentry@4.8.0 debug-files upload --no-upload --no-sources "$work/release/"*.dSYM.zip
```

For a device build, use the `ios-arm64` framework under
`ios/Frameworks/iphoneos`. Match the executable in the archive's
`Products/Applications` to its `dSYMs` entry. Exact's mobile release
tool packages the dSYMs in `symbols.zip`. Collect matching symbols for
embedded frameworks separately. See [Apple debug files](https://docs.sentry.io/platforms/apple/guides/ios/dsym/).

### Android

Prepare a fresh copy with a new mapping UUID for **each** R8 build.
This stamps the identifier into the Kotlin provider. Use the Android
builder with R8 installed. The example stops at the Play inputs before
signing. The Rust profile setting keeps line tables in the private copy.

```sh
release="$work/release-android"
uv run --no-project python -B apps/sentry/release.py android "$work/android" "$release"
play="$work/play"
CARGO_PROFILE_RELEASE_DEBUG=line-tables-only android/hybrid/build.sh "$release/app" --core --profile release --play-input "$play"
cmp "$play/assets/app.ibc" "$release/symbols/app.ibc"
symbols="$play/unstripped/libexact_android.so"
bun apps/sentry/native-symbols.mjs check "$play/lib/arm64-v8a/libexact_android.so" "$symbols"
bunx sentry@4.8.0 debug-files upload --no-upload --no-sources "$symbols"
mapping="$play/unstripped/mapping.txt"
uuid=$(bun apps/sentry/native-symbols.mjs r8 "$release/mapping.uuid" "$mapping" "$play/dex/classes.dex") || exit 1
bunx sentry@4.8.0 debug-files proguard upload --no-upload --require-one --uuid "$uuid" "$mapping"
```

The sample uses a single DEX. Check that the `proguard` image in
`debug_meta.images` has the same UUID. The helper checks the UUID and
R8 build marker in the DEX and recomputes the mapping checksum.
Preserve `mapping.uuid` with `mapping.txt` and the native symbols.
Use the same explicit UUID for the [mapping upload](https://docs.sentry.io/platforms/android/enhance-errors/proguard/)
in CI. Letting the CLI derive one from the file would select another ID.

### Check and upload in CI

[Run the checks](upload.py) once per release. Choose one command below
and use the same private directory you passed to `release.py`. For an
Apple release, build the staged `app` and unpack the dSYM as above.

```sh
uv run --no-project python -B apps/sentry/upload.py "$work/site"
uv run --no-project python -B apps/sentry/upload.py "$work/native" --bytecode "$bytecode"
uv run --no-project python -B apps/sentry/upload.py "$work/native" --apple "$bundle" "$dsym"
uv run --no-project python -B apps/sentry/upload.py "$work/release-android" --play "$play"
```

These commands check without uploading. The helper rebuilds the upload
pair from the private files, compares it to `upload` and verifies the
debug ID with Sentry CLI. Use `--bytecode` for a TypeScript update.
`--apple` also checks the main executable against the unpacked dSYM.
`--play` includes the arm64 library and single-DEX R8 mapping.

To send the files, [configure Sentry CLI](https://docs.sentry.io/platforms/javascript/sourcemaps/uploading/cli/)
in the upload job. Set `SENTRY_ORG`, `SENTRY_PROJECT` and the secret
`SENTRY_AUTH_TOKEN`. Review the generated JavaScript, paths and symbols.
Add **`--upload`** to the chosen command. All checks run before the
first upload. A network failure can still leave some files uploaded.
Retry with the same artifacts. Keep the token out of the app and logs.

## Test crash reporting

Once initialized, the reporter enables native crash handling by
default. To disable it, pass `enableNativeCrashHandling: false` in
`reportingOptions`. This disables the Apple crash and watchdog
handlers and the Android uncaught exception, native crash and ANR
integrations. Explicit reports still work. An app can also choose
[Apple hang tracking](DIAGNOSTICS.md#investigate-a-frozen-screen)
independently. Test on a disposable build with synthetic data. A
report in flight when the process ends can arrive again on relaunch
with the same event ID.

On Apple hosts, leave `enableMemoryIntrospection` off unless you need
the SDK to inspect memory near a native crash. This can help diagnose
memory corruption. It can also put sensitive strings in a crash report,
including the issue title. The option requires native crash handling.
TypeScript filters cannot scrub a native crash.

### iOS Simulator

This optional test deliberately terminates the sample. Use only the
temporary simulator copy. In `$reporter/apple/Reporter.swift`, insert this
line immediately after `let scope = try scope(for: args.details)` in
`captureException`.

```swift
if UserDefaults.standard.bool(forKey: "TriggerTestCrash") { SentrySDK.crash() }
```

Rebuild and reinstall the simulator app with the commands above. Launch
it without a debugger, then press **Send test error** to trigger the crash.

```sh
xcrun simctl launch --terminate-running-process booted "$id" -TriggerTestCrash YES
```

Relaunch with the flag off. Leave the buttons alone. The `reporting`
resource starts the SDK on launch, so it can send the saved crash.
Check the receiver for a `"level":"fatal"` event. Discard the temporary
edit when finished.

```sh
xcrun simctl launch booted "$id" -TriggerTestCrash NO
```

### Android emulator

In the temporary Android copy, insert this line before
`level = SentryLevel.ERROR` in `Reporter.kt`.

```kt
Thread { throw RuntimeException("Sentry local startup test") }.start()
```

Rebuild, install and press **Send test error**. The uncaught exception
on the new thread terminates the sample. Check the receiver for a fatal
`RuntimeException`. Remove the test line.

On Android 12 or later, the SDK also reads native crash records on launch
through `ApplicationExitInfo`. To check this path, insert this line before
`level = SentryLevel.INFO` in the temporary copy.

```kt
android.system.Os.kill(android.os.Process.myPid(), android.system.OsConstants.SIGABRT)
```

Rebuild and install. Press **Send test error** first. Wait for the ID,
then press **Send anonymous message** to terminate the sample. Launch
it again. If Android retained the crash record, look for a fatal
`SIGABRT` with native frames. Only the handled error should have the
checkout trace, screen tag, customer ID and action breadcrumb. The SDK
omits the raw crash file and skips older crashes. Restart once more to
check that the crash appears only once. Reinstall an unmodified build.

To skip Android's saved native crash records, set `enableTombstone: false`.
With this integration enabled, the SDK can read the most recent
retained native crash even if it predates initialization. Only set
`enableHistoricalTombstoneReporting: true` if you also intend to
collect earlier crashes. The app must have permission to send data
from those launches. Historical records have less context and may
come from another release.

### Export an existing Exact fault

If your host already writes a [fault record and matching symbol
archive](../../delivery/src/faults.rs), convert one record on a trusted
machine. Use the `FaultRecord` and `SymbolArchive` JSON formats.
The TypeScript map and `app.plan.map.json` alone cannot substitute for
the archive. The demo does not install a fault sink or Rust panic hook.

```sh
bun apps/sentry/faults.mjs fault.json symbols.json "$work/fault.envelope"
```

The [offline exporter](faults.mjs) runs `exact symbolicate` and refuses
an unknown site or a mismatched binary or bundle digest. It handles
Contract refusals, Ibex exceptions, Rust panics and game failures.
It reports a rollback as a warning. Supply Ibex offsets innermost first.
The exporter keeps up to 32 frames, with one-based lines and columns.
It removes directory prefixes and omits unrecognized symbol names.

Review the file, including the release, codes, file names and symbols,
before forwarding it. To test with the loopback receiver above, use
synthetic data and send the envelope once.

```sh
curl --fail -H 'Content-Type: application/x-sentry-envelope' --data-binary "@$work/fault.envelope" http://127.0.0.1:48761/api/1/envelope/
```

## Before using a hosted project

The sample waits for startup before enabling its test buttons. Keep
ordinary application work independent of telemetry availability. The
SDK misses crashes before it starts, including failures loading the
first screen. The browser provider disables automatic integrations.
Uploading source maps, native debug symbols and linking a project to the Expo
dashboard are separate setup steps.
