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

### Look up a browser error locally

Add `--map` to the build command above. Keep the JSON result outside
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
The browser SDK can still report a count of discarded spans.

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

### Time the first screen

Open the sample and look for the `Checkout` navigation trace. It has
two children. `ui.load.initial_display` ends at the first frame callback.
`ui.load.full_display` ends at the first frame with the buttons ready.
The two times can be equal. Look for `time_to_initial_display` and
`time_to_full_display` in milliseconds on the root. They measure frame
callbacks. Only an outside observer can verify presentation on screen.

The [Contract](app.contract) takes one timestamp for each milestone.
Each task stops as soon as it records that frame. The [app](app.ts)
passes these times to `reportDisplay` after the content is ready.
On a fresh native launch the starting point is process creation.
On the web it is the app's clock origin, so embedding the app late
doesn't charge the surrounding page's load time to the screen.

For subsequent screens, pass a stable screen name and set `startedAt`
to `clock.epochAtZero + performanceNow()` in the action that opens
the screen. Use the same clock for `initialAt` and `fullAt`. Keep
`epochAtZero` from `exactTime()` and gate the second task on the content
the user needs. Incomplete or out-of-order frames and loads over 30
seconds are skipped. Use live traces for profiling and for nesting
network requests.

### Trace navigation and HTTP requests

Give each screen a stable name. Pass its trace as `parent` to
`withTrace`, `reportAction` or `traceRequest` to see the work underneath
it. Await each child before leaving the parent. Finishing a parent
cancels any of its unfinished spans. Omit `parent` for independent work.
Here `sendRequest` calls the app's HTTP provider and returns a numeric
`status` with the response.

```ts
import { beginTrace, captureException, finishTrace, traceHeaders } from 'local/reporter';
import { withTrace, traceRequest } from './report';

export async function openCheckout(orderUrl: string) {
  const checkout = { name: 'Checkout', operation: 'navigation' };
  const recorder = { beginTrace, finishTrace, traceHeaders };
  return withTrace(recorder, checkout, screen => traceRequest(recorder, {
    parent: screen,
    method: 'GET',
    route: '/orders/:id',
    url: orderUrl,
    trustedOrigins: ['https://api.example.test'],
    captureFailures: { captureException },
  }, (url, headers) => sendRequest({ url, headers })));
}
```

Use a route template without customer data. Only the method, template
and status go into the HTTP trace. The provider gets the original URL.
It also gets `headers` for a trusted HTTPS origin or a listed loopback
test server. For other destinations it gets `null`. Map `sentryTrace`
to the `sentry-trace` header and pass `baggage` when present. Refuse
cross-origin redirects before forwarding these headers. On the web the
server must allow the headers in its CORS policy.

For a service using W3C Trace Context, import `traceparent` from
[`report.ts`](report.ts) and send `traceparent(headers)` as the
`traceparent` header when both values are present. Use the same origin
allowlist for every tracing header.

Leave out `captureFailures` to record only the HTTP span. Including it
also reports a handled `HttpClientError` for a trusted response with a
status of 500 through 599. Use `captureFailures: { captureException,
statusCodes: [429, [500, 599]] }` to select individual codes and inclusive
ranges. The helper returns the original response even if reporting fails.

If the transport rejects or uses status zero for a connection failure,
set `networkErrors: true` in `captureFailures` to report that too. The
helper groups those failures separately and omits the response status.
It rethrows the original rejection. Leave this off for opaque responses
or if you already report the rejection in `reportAction`. Use `beforeSend`
to filter expected cancellations.

Check `contexts.response.status_code` on the event and compare its span
ID with the outgoing `sentry-trace` header. The event groups by method,
route template and status. Its `request.url` contains the template alone.
Use an uppercase method and a stable path beginning with a single slash.
Keep the origin, query, fragments, raw IDs and credentials out of the
template. Headers and body data stay with the HTTP provider.

Pass `addBreadcrumb` with `traceHeaders` to remember trusted requests in
completion order. Each step has a method, route template and the status
when available. Pass `getBreadcrumbs` in `captureFailures` to include
those steps in the HTTP error itself. The two choices are independent.

### Identify GraphQL operations

On a trusted endpoint, add `graphql: { type: 'mutation', name: 'PlaceOrder' }`
to the request. Use `query`, `mutation` or `subscription` and a stable
operation name. For a persisted query use `{ type: 'persisted', name:
'GetCart', sha256, version: 1 }` with the document's 64-character lowercase
hash. The span and any HTTP breadcrumbs identify the operation. Errors
group separately for each operation on the same route. Invalid metadata
falls back to ordinary HTTP reporting. Query text and variables stay in
the transport. HTTP 200 with GraphQL errors still needs app handling.

### Continue a trusted upstream trace

If an authenticated host or queue supplies a `sentry-trace` or version
00 `traceparent` value, pass it to the first action only. Here `processJob`
receives the new trace so it can start child spans.

```ts
import { beginTrace, finishTrace } from 'local/reporter';
import { remoteParent, withTrace } from './report';

export async function receive(header: string) {
  const action = { name: 'Receive order', operation: 'queue.process', remote: remoteParent(header) };
  return withTrace({ beginTrace, finishTrace }, action, processJob);
}
```

Use either `remote` or a local `parent`. The helper accepts nonzero,
lowercase hexadecimal IDs and an optional sampling decision. Missing or
malformed headers start a fresh trace. A local `tracesSampleRate` of 0
always keeps recording off. Otherwise the upstream decision wins when
present. Never trust an arbitrary URL or deep link to supply this data.
The helper ignores incoming baggage. Each SDK builds its own outgoing
baggage from the local transaction.

### Measure work inside a trace

Inside `withTrace`, check `trace?.sampled` before doing expensive work
for a span. The SDK makes the sampling decision. To annotate just this
span as work progresses, import `setSpanAttributes` from `local/reporter`.

```ts
if (trace?.sampled) {
  await setSpanAttributes({ trace, attributes: reportFields({ cache_hit: true }) });
}
```

Later writes, including `outcome.attributes`, replace matching keys.
Declare a new span for a child operation. Avoid the reserved `sentry.`
and `thread.` prefixes. Keep app logic independent of recording.

Set `outcome.status` to a `ReportStatus` such as `'cancelled'` or
`'deadline_exceeded'` when you know why the action ended. A thrown error
changes `'ok'` to `'internal_error'` and preserves a more specific reason.
The browser records cancellation as `ok` with `sentry.status.message`
set to `cancelled`. Native spans keep the status directly. `traceRequest`
maps HTTP responses to the same statuses on all four targets.

Use `setMeasurement` from `local/reporter` before finishing a trace.
For example, pass the size of the response body after a request.

```ts
if (trace) {
  await setMeasurement({ trace, name: 'cart.payload', value: byteCount, unit: 'byte' });
}
```

Even if `trace` identifies a child span, the measurement goes on the
root. Look for `measurements['cart.payload']` on a native transaction
or the numeric `cart.payload` and string `cart.payload.unit` attributes
on a streamed browser span. Use up to ten stable names per transaction.
Start each name with a letter and use up to 64 ASCII letters, digits,
dots, underscores or hyphens. Keep `sentry.` reserved for the SDK.
The iOS and Android SDKs can also include `frames_total`, `frames_slow`
and `frames_frozen` when the transaction spans display frames.

### Logs, metrics and feedback

The module accepts counters, gauges and distributions. Use a nonnegative
whole number for a count. Pass a unit such as `'millisecond'`, `'byte'`
or `'percent'` on a metric or measurement, or `unit: null` for no unit.
Custom units start with a lowercase letter and use at most 15 lowercase
ASCII letters, digits or underscores.
Use `attributes: reportFields({ reason: 'expired', applied: false, attempt: 1 })`
on a log, metric or action, or pass `attributes: null` to the module for
none. Inside `withTrace`, assign the fields to `outcome.attributes` before
returning. The reporter ignores `user.id`, `report.trace` and `report.span`
in these attributes so they cannot change the identity or trace.
Keep customer IDs, free text and other high-cardinality values out of
metric attributes.

Feedback includes `contexts.feedback.associated_event_id`. Compare it with
the ID shown when you sent the note. The sample sends the text you enter,
without a name, email address or screenshot. Use synthetic data. A queued
report can still fail in transit.

Use `await lastEventId()` from `local/reporter` to read the latest ID
returned for an error or message in this window. It starts at `null`
and clears on shutdown. Feedback and traces leave the ID unchanged.
When reports can overlap or users can switch accounts, keep the ID
returned by the original call, as the sample does.

For a standalone suggestion, pass `eventId: null`. Only pass contact
details the user explicitly offered for this note. They appear under
`contexts.feedback` on that report. Files follow the same limits as
[error attachments](#attach-a-diagnostic-file).

```ts
import { feedback } from 'local/reporter';

export async function suggest(message: string, replyTo: string | null): Promise<void> {
  await feedback({ eventId: null, message, name: null, email: replyTo, attachments: [] });
}
```

### Profile work on a native host

CPU profiling is off by default. In a test build, set
`nativeProfileSampleRate` to 1 in [app.ts](app.ts) and keep
`tracesSampleRate` at 1. The SDK samples sessions and starts the
profiler for a recorded root transaction. It samples the process,
including other threads. The last recording interval can extend
beyond the transaction.

Press **Send test error**. Leave the app in the foreground for over a
minute to let the SDK finish a chunk. Match `contexts.profile.profiler_id`
on the transaction to `profiler_id` in the `profile_chunk` metadata.
Use a receiver that accepts binary envelopes. Android 15 and later
use Perfetto and the OS can rate limit recordings. See the SDK guides
for [Android](https://docs.sentry.io/platforms/android/profiling/),
[iOS](https://docs.sentry.io/platforms/apple/guides/ios/profiling/)
and [macOS](https://docs.sentry.io/platforms/apple/guides/macos/profiling/).

These profiles show native stacks. Use action traces for the duration
of a specific application operation.

### Start and stop a profile manually

Set `manualProfiling: true` at startup and choose a nonzero session rate
with `nativeProfileSampleRate` or [`webProfile`](#profile-a-web-action).
This replaces automatic profiling for sampled traces. A recording can
cover multiple actions even when `tracesSampleRate` is zero.

```ts
import { controlProfiler } from 'local/reporter';

export async function reviewOrder(): Promise<string> {
  let started = false;
  try { started = await controlProfiler({ running: true }); } catch {}
  try {
    return await loadOrder();
  } finally {
    if (started) {
      try { await controlProfiler({ running: false }); } catch {}
    }
  }
}
```

Use one owner for the recording. Native controls affect the whole
process. A true result means a request was issued. Sampling, OS limits
and a short interval can still leave no samples. Native SDKs can finish
the current chunk after a stop request. Start again if a long break
in the background ended the session.

### Profile a TypeScript call in Ibex

To see the functions behind an action, run its compiled bytecode locally
with [sample replies](tests/checkout.json). The [runner](../../js/ibex/examples/profile_call.rs)
calls `applyCoupon` without contacting any native provider. It checks the
order and shapes of the replies. These timings describe the local run.
They exclude the UI, startup and waits for the provider.

```sh
mkdir "$work/checkout"
contract build apps/sentry/app.contract --target android --map -o "$work/checkout/app.plan"
cargo run --locked -p exact-js-ibex --example profile_call -- "$work/checkout" < apps/sentry/tests/checkout.json > "$work/checkout/call.cpuprofile"
bun apps/sentry/ibex-profile.mjs "$work/checkout" "$work/checkout/call.cpuprofile" "$work/recording"
```

Keep the original CPU profile and build directory private. The
[exporter](ibex-profile.mjs) verifies the bytecode and map, resolves the
samples to their TypeScript files and writes a development transaction
and profile with a shared `profiler_id`. It uses the bytecode hash for
the local release. Look for `rejectCoupon` in `app.ts` in
`profile.envelope`. The exporter omits directories, source text and
native function names. It makes no network requests.

Try the [failed checkout](tests/failed-checkout.json) in place of
`tests/checkout.json`. It rejects the provider call that would have
reported the coupon error. The action rethrows and still finishes its
trace. The exported transaction carries `internal_error`. The fixture
must [expect the failure](../../js/README.md#profile-one-typescript-call-locally).
For an uncaught exception the exporter also writes `error.envelope`,
linked by the trace ID. Its stack points to the VM's throw site, in this
case the rethrow in `report.ts`. A rejection can have no stack.

With Sentry Local running, send the files to the local receiver.

```sh
for item in profile transaction error; do
  test -f "$work/recording/$item.envelope" || continue
  curl -fsS -H 'Content-Type: application/x-sentry-envelope' --data-binary "@$work/recording/$item.envelope" http://127.0.0.1:48761/api/1/envelope/
done
```

### Check rendering during a trace

For a sampled action that animates the screen, look for `frames_total`,
`frames_slow` and `frames_frozen` on its transaction. iOS uses the
SDK's built-in frame tracking. On Android,
[DrawnFrames.kt](modules/reporter/android/DrawnFrames.kt) counts frames
reported by the SDK's window listener during a live span. It records
delay in seconds and counts a frozen frame separately from slow frames.

The Android collector skips a span that finishes before a frame arrives.
Time spent waiting on a static screen would otherwise look like a frozen
frame. These counts cover completed callbacks, so the last draw can fall
outside the span. Use the display measurements for screens timed after
the fact. When upgrading the Android SDK, check the collector APIs and
compare a sampled animation with Android's `Window.OnFrameMetricsAvailableListener` callbacks.

### Time a slow web interaction

Set `webInteractions: true` in [app.ts](app.ts) and keep
`tracesSampleRate` at 1 for testing. Mark one direct child of the app
mount with `testId="sentry-replay"`, as in the [sample](app.contract).
This works with replay off. In a browser with
[Event Timing](https://developer.mozilla.org/en-US/docs/Web/API/PerformanceEventTiming),
look for `ui.interaction.click` or `ui.interaction.keydown` spans when a
click or key press takes at least 40 ms to reach the next paint.

The duration includes waiting for the main thread, processing the input
and presenting the result. Inspect `ui.input_delay_ms`, `ui.processing_ms`
and `ui.presentation_delay_ms` for those phases. Browser rounding affects
the last value. A span can link to a sampled action started during the
same input dispatch. Actions that start later have no inferred link.
These timings omit keys, control labels, selectors and page URLs.
Inputs outside the container and targets removed before measurement
are skipped. Each measurement describes one input event.

### Investigate a frozen screen

Android already checks for [fatal ANRs](https://docs.sentry.io/platforms/android/responsiveness/fatal-anrs/).
On Android 11 or later, set the following in `startReporting` for a local
test. Both rates are independent of transaction sampling.

```ts
androidAnr: { nonFatalSampleRate: 1, profileSampleRate: 1, nonFatalThresholdMs: 1500 },
```

The first rate reports [hangs that recover](https://docs.sentry.io/platforms/android/responsiveness/non-fatal-anrs/).
Look for a warning with mechanism `NonFatalAnr`, the main thread's stack
and `contexts.non_fatal_anr.duration_ms`. Omit `nonFatalThresholdMs` to
use the SDK's 700 ms default. The minimum is 300 ms. To group Android
ANRs with only system frames by their individual stacks, set
`enableAnrFingerprinting: false` at the top level of `reportingOptions`.
The second rate records main-thread samples for a foreground
ANR. After relaunch, compare `contexts.profile.profiler_id` on the
fatal event with the profile chunk. If Android terminates the app long
after sampling stops, the SDK can report the ANR without a profile.
The raw thread dump stays off. Set `androidAnr` back to `null` to
disable both additions.

[ActivityState.kt](modules/reporter/android/ActivityState.kt) supplies
foreground changes to the SDK's hang sampler. Exact's library build
omits AndroidX startup providers. This adapter uses internal APIs in
Sentry Android 8.69.0. Retest it when changing SDK versions. In a
temporary emulator copy only, add this to the end of `initialize` in
`Reporter.kt`. Launch without a debugger. A warning should arrive after
the screen unfreezes. Remove the line after testing.

```kt
Handler(Looper.getMainLooper()).postDelayed({ SystemClock.sleep(3200) }, 2000)
```

On Apple hosts, `appHangTimeoutInterval` is in seconds. The default
is 2 and the minimum here is 0.1. Use `enableAppHangTracking: false`
to turn off the SDK detector. `enableWatchdogTerminationTracking: false`
separately disables watchdog reports on supported devices.

On iOS and macOS, `appleMetricKit: true` switches from the SDK's older
hang detector to [Apple's hang reports](https://docs.sentry.io/platforms/apple/guides/ios/responsiveness/).
It requests launch, CPU, disk write and memory diagnostics plus launch,
hang and animation metrics where available. The regular crash handler
continues to report crashes. The module excludes MetricKit crash reports
and raw payload attachments. Apple controls which reports arrive and
when. A successful simulator launch only verifies SDK setup.

The extra sampling settings use experimental SDK APIs. Try them on test
devices before choosing rates and reviewing the resulting error volume.

### Profile a web action

On a test page you control, opt in to the
[JS Self-Profiling API](https://docs.sentry.io/platforms/javascript/profiling/)
with the HTTP response header `Document-Policy: js-profiling` on the
HTML document. This grants access to scripts on the page. Change
`webProfile(0)` to `webProfile(1)` in [app.ts](app.ts) and rebuild.
Keep `tracesSampleRate` at 1. Use a browser that supports the API.

Run an action with sustained JavaScript work. A quick tap can finish
between samples. Match the `sentry.profiler_id` span attribute to
`profiler_id` in the `profile_chunk`. The reporter records while sampled
root spans are active, in chunks of up to 30 seconds with a five-minute
limit per root. It retains samples executing the current app asset,
drops other scripts and removes the site origin. A private web map
links these frames to the original TypeScript functions. Unsupported
browsers and pages without permission still send errors and traces.

### Include a diagram of selected controls

On any target you can attach the layout of one action without reading
screen pixels. In [app.contract](app.contract), give the outer column
`id="checkout"` and the test error button `id="test"`. Keep the existing
`testId` values. Change the submit action to pass their measured frames.

```contract
send receipt = applyCoupon(frame("checkout"), frame("test"))
```

In [app.ts](app.ts), import `maskedLayout` and the type `ScreenFrame`
from `./report`. Add `root: ScreenFrame, button: ScreenFrame` as parameters
to `applyCoupon`. Add this field to the action's `details`.

```ts
layout: maskedLayout(root, [{ kind: 'button', frame: button }]),
```

Press **Send test error**. Look for a purple rectangle on white in
`screenshot.png` and a `button` in `view-hierarchy.json`. The helper
draws up to 64 boxes in the order supplied, clipped to the root and
scaled to fit 640 pixels. It uses only positions, sizes and the roles
`panel`, `text`, `button`, `field` or `image`. Leave out sensitive
controls. Even a box's presence or size can reveal information.

Unmeasured controls are skipped. Allow room for two files in the
[attachment budget](#attach-a-diagnostic-file) and leave both filenames
free. A browser that blocks canvas readback can still send the tree.
The native settings below take precedence for their respective files.
The next anonymous message should carry neither file.

### Inspect a mobile error's screen

For a test app with synthetic data, set `mobileViewHierarchy: true` in
[app.ts](app.ts) and rebuild. On iOS or Android, send the test error.
Look for an attachment named `view-hierarchy.json` with type
`event.view_hierarchy`. The anonymous message should have none.
The SDK reports native view types, positions and dimensions. iOS omits
accessibility identifiers. Android can include resource identifiers.
Many controls drawn on one `ExactCanvasView` appear as a single view.

On iOS, `iosScreenshots: true` also enables the SDK's
[error screenshots](https://docs.sentry.io/platforms/apple/guides/ios/enriching-events/screenshots/).
Look for `screenshot.png`. Check the actual image for every renderer and
sensitive screen. The configuration masks text, images and Exact's
custom glyph and canvas views. Custom drawing can still show private
information. Android's standard error screenshot mask misses text drawn
on Exact's canvas, so the Android provider keeps screenshots disabled.

Both settings default to off. They apply to the native SDK across the
app and can include other windows and recovered crashes. They work
independently of replay and its pause controls. Review the contents,
consent and storage policy before enabling either one.

### Record a masked mobile replay

The sample leaves recording off. To try it with synthetic data, set
`trackSessions: true` in [app.ts](app.ts) and add the following setting
in the same call to `reportingOptions`.

```ts
mobileReplay: { sessionSampleRate: 0, onErrorSampleRate: 1 },
replaysSessionQuality: 'medium',
```

Choose `'low'`, `'medium'` (the default) or `'high'` for mobile video.
Low reduces resolution. High lets the encoder use a higher bit rate.
This choice leaves masking and sampling unchanged. The web recorder
uses layout events and has no video quality setting.

Rebuild on iOS or Android. On Android, include the optional recorder
when preparing the copy. Use a new directory and keep the loopback
forwarding from the Android setup.

```sh
uv run --no-project python apps/sentry/prepare_android.py "$work/replay" --replay
android/hybrid/build.sh "$work/replay" --core --profile host-dev --allow-cleartext --out "$work/replay.apk"
adb -e install -r "$work/replay.apk"
```

Leave the screen open for a few seconds, then press **Send test error**.
The SDK buffers recent activity before the error. To record a full
session from the start, set `sessionSampleRate: 1`. Look for a
`replay_video` item on a receiver that accepts binary envelopes.
Compare its replay ID with `contexts.replay.replay_id` on the iOS
error or `trace.replay_id` in the Android envelope header.

On iOS, session tracking starts the recording. The provider masks
text, images and Exact's custom glyph and canvas views. On Android it
uses Sentry's experimental canvas recorder to mask drawn text and
bitmaps. Replays can show touch positions, colors, controls and custom
drawing. Check actual recordings of every sensitive screen and review
consent and retention before enabling this in a real app. See the
[iOS](https://docs.sentry.io/platforms/apple/guides/ios/session-replay/)
and [Android](https://docs.sentry.io/platforms/android/session-replay/)
replay guides.

### Record a masked layout replay on the web

The [sample](app.contract) marks a single top-level container with
`testId="sentry-replay"`. The web recorder requires that marker as a
direct child of the mounted app. It never falls back to the page.
Set `webReplay: { sessionSampleRate: 0, onErrorSampleRate: 1 }` to keep
up to a minute of masked layout history in memory until an error. Set
`sessionSampleRate` to 1 to stream from launch. Both modes are off by
default. Use a test page with synthetic data and consent to record.

The recorder turns visible controls and text into colored boxes and
records clicks relative to the marked area. It omits actual text, input
values, images, URLs, console messages and network activity. Layout
and click positions can still reveal behavior. Keep sensitive screens
outside the recording area. Each layout is limited to 256 boxes and
the newest snapshots share a 192 KiB budget. Recording ends after
15 minutes without input, an hour in total, or removal of the container.

Keep the page open for at least five seconds after the error. Match
`tags.replayId` on the error to `replay_id` in the `replay_event`.
Its paired `replay_recording` contains the rrweb timeline. The web
reporter sends recordings online only. To test input timing, masking and playback
locally with Playwright Chromium installed, run the browser fixture.

```sh
bun apps/sentry/tests/replay.browser.mjs
```

### Pause a replay for a sensitive screen

After enabling replay for the platform, import `controlReplay` and
`replayId` from `local/reporter`. In an async function, await the change before showing the
screen. To keep recording the layout while hiding taps on a keypad,
use `pauseTouchTracking` and then `resumeTouchTracking`. A regular
`resume` leaves touches paused, even across a stop and restart.

```ts
const paused = await controlReplay({ action: 'pause' });
// show the sensitive screen only after a successful pause.
// once the screen has been dismissed, resume recording.
if (paused) await controlReplay({ action: 'resume' });
```

The command returns `false` for an unknown action, an unconfigured
recorder or an unsupported platform such as macOS. A `true` result
means the command was issued. It cannot guarantee masking or delivery.
`await replayId()` returns the ID available for linking, or `null`
while unavailable. On Android this reads the pinned SDK's hybrid
scope API. Recheck that call when upgrading the SDK.

`stop` ends the current replay. `start` and `startBuffering` can begin
a fresh session regardless of sampling. `controlReplay({ action: 'flush' })`
sends the buffer and continues recording, or starts a session if
stopped. Use the separate `flush({ timeoutMs: 2000 })` to drain reports
without promoting a buffer. Native SDKs may start a new replay when a
new session begins. Keep replay disabled until the user has consented.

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
`null`. This check covers crashes the SDK detects. A normal exit, an OS
kill or a handled exception can leave no crash marker.

Before replacing the running bundle, call
`await flush({ timeoutMs: 2000 })` from the same module. The timeout
accepts 1 through 10,000 milliseconds. This gives the SDK time to drain
pending reports, including batched logs and metrics, and leaves it
available for subsequent calls. Completion cannot guarantee delivery.
Keep this wait out of interaction handlers and allow the update to
proceed if reporting fails.

## Test crash reporting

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
`it.level = SentryLevel.INFO` in the temporary copy.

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
details. The last 100 entries include the action itself on failure.

To keep selected steps between calls, store them in the reporter module
and pass `getBreadcrumbs` to the helpers that should include them.

```ts
import { addBreadcrumb, captureMessage, clearBreadcrumbs, getBreadcrumbs } from 'local/reporter';
import { reportBreadcrumb, reportMessage } from './report';

export async function openedCart(): Promise<void> {
  const item = reportBreadcrumb({ category: 'navigation', message: 'Opened cart' });
  await addBreadcrumb({ item });
}

export async function reportRetry(): Promise<string> {
  return reportMessage({ captureMessage, getBreadcrumbs }, 'Retried checkout');
}

export async function signedOut(): Promise<void> {
  await clearBreadcrumbs();
}
```

The module timestamps each step and keeps the last 100 in memory.
Pass `getBreadcrumbs` with `captureException` for errors. The helper
prepends the history to event-specific steps before calling `beforeSend`.
Leave it out for an unrelated event. Clear the history when switching
users. Shutdown and session disposal clear it too. Native crashes and
direct SDK calls have no access to this history.

### Cover several TypeScript operations

If your entry point exports only named source functions, the
[instrumentation helper](instrument.mjs) can wrap them together. In a
fresh build copy, keep your functions in `operations.ts` beside
`report.ts`. Generate a new `app.ts` before building. For example, after
[setup](#use-the-pattern-in-an-app) and adding `startReporting` to the
entry point, make a fresh copy outside the app directory.

```sh
staged="$(mktemp -d)/app"
cp -R "$app" "$staged"
mv -n "$staged/app.ts" "$staged/operations.ts"
bun apps/sentry/instrument.mjs "$staged" --skip startReporting
exact check "$staged/app.contract" --strict
```

The helper scans the exports without running your app and refuses to
overwrite an entry point. Use a separate `--skip name` for each function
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

Run the helper on a fresh copy for each build. Use `reportAction`
directly if you declare entry grants, export values other than functions,
need custom filters or must preserve synchronous calls. This covers
errors that reach the wrapped function's caller. Detached work, code
that catches its own errors and failures before startup need separate
handling.

### Observe a failed Contract request

For a resource, mutation, collection or named write that has no
TypeScript wrapper, see the [Contract example](../../contract/reference/docs/recipes/sentry.md#report-a-request-that-failed-in-contract).
It uses `failure(saved)` and a `change` task to report each failed attempt
once. Run `bun apps/sentry/tests/checkout.browser.mjs` with Chromium
installed to compile both apps, test retries online and offline, and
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
Each new window calls `initialize` before reporting. The module checks
the `exact.module` scope tag before joining a running native SDK.
Reserve that tag and keep one native SDK configuration per app.

### Shut down reporting

Call `await shutdown()` from `local/reporter` when the app is done
reporting. It cancels unfinished traces, drains queued work and closes
the SDK. Native shutdown affects every window in the process. On the web
it closes only that mount and removes its observers. Browser spans
expose cancellation in `sentry.status.message`.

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

## Before using a hosted project

The sample waits for startup before enabling its test buttons. Keep
ordinary application work independent of telemetry availability. The
SDK misses crashes before it starts, including failures loading the
first screen. The browser provider disables automatic integrations.
Uploading source maps, native debug symbols and linking a project to the Expo
dashboard are separate setup steps.
