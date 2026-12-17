# Trace and profile with Sentry

[Run the checkout example](README.md#start-the-receiver) on one target
and send a test error. Match its `contexts.trace.trace_id` to the
`Apply coupon` trace, the warning log and the rejection counter.
Keep the same checkout, receiver and `$work` directory for these tests.
The examples use synthetic data on a local receiver. Review the
[collection settings](README.md#before-using-a-hosted-project) before
pointing the app at a hosted project.

## Time the first screen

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

### Identify a cold or warm launch

For a mobile build, set `enableAppStartTracking: true` alongside a
positive `tracesSampleRate` in [app.ts](app.ts). Pass `startedAt: null`
for the first screen only. In a sampled launch, look for `ui.load` on
the screen transaction, a child named `Cold Start` or `Warm Start` and
the [app start measurement](https://docs.sentry.io/platforms/react-native/tracing/instrumentation/automatic-instrumentation/)
`app_start_cold` or `app_start_warm` in milliseconds.

On iOS, Sentry Cocoa supplies the launch type and start time. The
measurement ends at Exact's first frame callback. The SDK can detect a
prewarmed app that waited in memory before opening. To measure those
launches too, set `enablePreWarmedAppStartTracing: true`. Their start
time is module initialization, which excludes the earlier wait.

On Android 15 and later, the provider checks the system's
[startup record](https://developer.android.com/reference/android/app/ApplicationStartInfo)
for the app process. The launch runs from the system launch timestamp
to the first drawn frame. Initial and full display times cannot precede
that draw. Compare the original frame callbacks in `exact.initial_frame_ms`
and `exact.ready_frame_ms` on the transaction. To check the duration
locally, run `adb shell dumpsys activity start-info dev.exact.sentrysample`
after a cold launch. Subtract timestamp 0 from timestamp 4 and divide
the difference by one million to get milliseconds.

Only the first eligible screen can carry the launch. A missing,
unmatched or unfinished record leaves the ordinary screen trace in
place. The web, macOS and older Android versions use that same fallback.

## Trace a press or gesture

Wrap the work triggered by a control. Use a stable screen name and a
control ID such as its static `testId`. Keep the text on the control,
input values and user IDs out of both names.

```ts
import { addBreadcrumb, beginTrace, finishTrace } from 'local/reporter';
import { traceInteraction } from './report';

export async function retryPayment() {
  const recorder = { beginTrace, finishTrace, addBreadcrumb };
  return traceInteraction(recorder, { screen: 'Cart', elementId: 'retry' }, submitPayment);
}
```

Look for `Cart.retry` with the operation `ui.action.touch`. The callback
gets the trace for any child spans. Pass `gesture` for a `tap`,
`longPress`, `pan`, `swipe`, `pinch` or `rotation`. With `addBreadcrumb`
the helper records a touch or the beginning and end of the gesture's
work. Pass `getBreadcrumbs` when reporting an error to include these
steps. Only actions wired in the app are observed.

Both names must start with a letter or underscore, followed by up
to 63 letters, digits, hyphens or underscores. An invalid label runs
the action with a null trace. Failures end the span and propagate to
the caller. Use `reportAction` inside the callback to report a failure.

### Find repeated presses

To flag repeated presses, also import `addTap` from `local/reporter`
and pass it alongside `addBreadcrumb`. For example, on the third press
of `Cart.retry` within one second, look for a `ui.multiClick` breadcrumb
with `clickCount: 3`. This counts the actions that reached the helper.
It cannot detect touches on a disabled button.

Set `rageTapThreshold` from 2 through 20 and `rageTapTimeWindow` from
1 through 10000 milliseconds on the recorder to change the defaults.
Each window tracks one sequence using a monotonic clock. A different
target, a recorded navigation or gesture, a completed burst, clearing
breadcrumbs or closing the session resets the count. An invalid policy
records ordinary touches only. With `maxBreadcrumbs: 0`, neither touches
nor counts are kept. The `beforeBreadcrumb` filter can drop the touch
before counting or drop just the repeated-press marker.

## Trace navigation and HTTP requests

Use `traceNavigation` for a screen change. Pass a route name from
`top(nav).name` and the path template declared in Contract. Give the
recorder `addBreadcrumb` to remember the transition for later events.
For a [custom link](../../modules/AUTHORING.md#open-a-link-in-the-app)
passed to `/open?source=%s`, read `searchParam(top(nav), "source")` and
handle it in the app. After validating the destination, supply the
original link only as `url` to check it against a fixed template.

```ts
import { addBreadcrumb, beginTrace, finishTrace } from 'local/reporter';
import { traceNavigation } from './report';

export async function openOrder(url: string) {
  return traceNavigation({ addBreadcrumb, beginTrace, finishTrace }, {
    name: 'Order', from: 'Cart', path: '/orders/:id',
    deepLink: { url, template: 'shop://orders/:id' },
  }, loadOrder);
}
```

Only a match attaches `deeplink.url` and a deep-link breadcrumb. Both
contain the template. The helper ignores query strings and fragments
and matches each `:parameter` to a single alphanumeric segment with
optional underscores, hyphens or tildes. Other paths still get an
ordinary navigation trace. Never use a raw URL or a customer name for
`path`, `template`, `name` or `from`. The matcher only labels telemetry.
Keep link authorization in the app.

Pass `seen` if the app knows whether this route was visited before,
and `deepLink.dispatchDelayMs` if it measured the time from receiving
the link to dispatching navigation. Each call describes one transition.
The helper never looks for a link on the next screen.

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

### Sample different operations at different rates

With a positive deployment `tracesSampleRate`, use a synchronous
`tracesSampler` on the recorder passed to `withTrace`, `reportAction` or
`traceRequest`. For example, sample one in ten reads and all checkouts.

```ts
const recorder = {
  beginTrace, finishTrace,
  tracesSampler({ name, operation }: { name: string; operation: string }) {
    if (name === 'Checkout') return 1;
    if (operation === 'cart.read') return 0.1;
    return null;
  },
};
```

Return a number from 0 to 1, a boolean, or `null` for the deployment
rate. An exception or invalid result requests zero. The SDK draws the
sample and sends the decision in trace headers. Children and incoming
traces with an explicit decision skip the callback. A deployment rate
of zero always disables recording. This callback runs in the app, so
automatic SDK spans and `reportDisplay` use the deployment rate.

### Skip tracing for an operation

Pass the recorder from `suppressTracing` to `withTrace`, `reportAction`
or `traceRequest`. Those calls run with a null trace and send no trace
headers, even with an explicit parent. For example, a health check can
still report failures.

```ts
return suppressTracing(recorder, quiet => traceRequest(quiet, {
  method: 'GET', route: '/health', url: 'https://api.example.test/health',
  trustedOrigins: ['https://api.example.test'], captureFailures: quiet,
}, (url, headers) => sendRequest({ url, headers })));
```

Use `import { suppressTracing } from './report'` and include
`captureException` on `recorder` in this example. Other operations,
breadcrumbs, raw module calls and automatic SDK instrumentation keep
their own settings. Pass the quiet recorder to each nested operation.

## Measure work inside a trace

Wrap an asynchronous [module operation](../../modules/AUTHORING.md)
with `traceModule`. For example, the Shop sample's item code provider
normalizes a submitted code. Measure the call from TypeScript like this.

```ts
import { normalize } from 'local/item-code';
import { addBreadcrumb, beginTrace, captureException, finishTrace, getBreadcrumbs } from 'local/reporter';
import { traceModule } from './report';

export function normalizeCode(value: string) {
  const recorder = { beginTrace, finishTrace, captureException, addBreadcrumb, getBreadcrumbs };
  return traceModule(recorder, {
    module: 'local/item-code', method: 'normalize', captureFailures: recorder,
  }, () => normalize({ value }));
}
```

Use a static package and method name. The `exact.module` span covers
the round trip through the provider. Pass `parent` to nest it under
the action. A rejected call keeps its original error. The optional
`captureFailures` reports a `ModuleError` with the TypeScript caller,
package and method. Omit it if an outer handler already reports the
error. Arguments, results and provider error text stay out of the
report. The helper skips calls to the reporter itself.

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

## Trace a database query

Wrap an app's existing provider call with `traceQuery` to record a
[database span](https://develop.sentry.dev/sdk/telemetry/traces/modules/queries/).
Here `loadOrders` runs the query and returns a Supabase result.

```ts
import { addBreadcrumb, beginTrace, captureException, finishTrace, getBreadcrumbs } from 'local/reporter';
import { traceQuery } from './report';

export function orders() {
  const recorder = { beginTrace, finishTrace, addBreadcrumb, getBreadcrumbs, captureException };
  return traceQuery(recorder, {
    system: 'supabase', operation: 'select', table: 'orders', schema: 'public',
    captureFailures: recorder,
  }, loadOrders);
}
```

Use `select`, `insert`, `upsert`, `update` or `delete`. Keep table and
optional schema names static. The span uses a summary such as
`SELECT public.orders`. The helper never reads SQL, filter values,
bodies or returned rows. It only observes the call you pass it.

For a [Supabase response](https://supabase.com/docs/reference/javascript/select),
the helper checks `error` and `status` even when the promise resolves.
Sentry sees the database as PostgreSQL. Choose `postgresql`, `mysql`
or `sqlite` for a provider that throws on failure. The same result or
throw reaches the caller. Passing `captureFailures` reports a
`DatabaseError` at the TypeScript call site. Use the
[same scope](README.md#share-context-for-one-operation) on the outer
action to avoid reporting a rethrown error twice.

## Trace an AI operation

Run [setup](README.md#use-the-pattern-in-an-app) with `--ai` and a
positive `tracesSampleRate` in your app. Use the optional
[traceAI helper](report-ai.ts) around your existing model call. The
last callback reads usage from a successful result. For example,
`ask` below returns a model name and token counts alongside the reply.

```ts
import { beginTrace, finishTrace } from 'local/reporter';
import { traceAI } from './report-ai';

export async function search() {
  const recorder = { beginTrace, finishTrace };
  const agent = 'ShopAssistant';
  return traceAI(recorder, { operation: 'invoke_agent', agent }, async parent => {
    return traceAI(recorder, {
      operation: 'chat', agent, parent, provider: 'example', model: 'shop-2',
    }, ask, reply => ({
      responseModel: reply.model,
      inputTokens: reply.inputTokens,
      outputTokens: reply.outputTokens,
    }));
  });
}
```

For a tool call use `{ operation: 'execute_tool', tool: 'findOrder',
agent, parent }`. For a streamed result, await the whole stream inside
the callback and pass `streaming: true` and the measured `firstChunkMs`.
Use inclusive token counts. Break them down with `cacheReadTokens`,
`cacheWriteTokens` and `reasoningTokens` if the provider reports them.
The helper skips the usage callback on unsampled calls and ignores
inconsistent subtotals. A failed operation retains its error.

Use static identifiers for providers, agents, tools, pipelines and
models. To group spans, pass the same opaque `conversationId` to each
call, either a UUID or 32 hexadecimal digits. Never use a user ID, a
credential or prompt text as a label. These
[Sentry AI spans](https://develop.sentry.dev/sdk/telemetry/traces/modules/ai-agents/)
omit prompts, responses, tool arguments and results. They can show
timings and usage without a transcript. The app supplies the metadata
explicitly and chooses which calls to trace.

For final provider responses you can import a reader alongside
`traceAI`. For example, use `traceAI(recorder, request, ask, openAIUsage)`
if `ask` returns an OpenAI Responses or Chat Completions result. Use
`anthropicUsage` for Anthropic Messages, `googleGenAIUsage` for Gemini
GenerateContent, and `langChainUsage` for a LangChain message with
`usage_metadata`. Each reader selects the model name and usage fields
without reading message content. Anthropic reports
[cache hits and writes separately](https://platform.claude.com/docs/en/build-with-claude/prompt-caching),
so its reader adds both to the input count. Gemini includes cache hits
in the [prompt count](https://ai.google.dev/api/generate-content#UsageMetadata).
Its reader adds thinking tokens to the output count and keeps the
provider's total when it includes additional work such as tool use.

## Logs, metrics and feedback

The sample explicitly calls `log` and `metric` when the coupon fails.
To skip either stream across the app, set `enableLogs: false` or
`enableMetrics: false` in `reportingOptions` before startup. Valid calls
then return without sending that data. Errors, feedback, spans and
measurements on spans still use their own settings.

The module accepts counters, gauges and distributions. Use a nonnegative
whole number for a count. Pass a unit such as `'millisecond'`, `'byte'`
or `'percent'` on a metric or measurement, or `unit: null` for no unit.
Custom units start with a lowercase letter and use at most 15 lowercase
ASCII letters, digits or underscores.
Use `attributes: reportFields({ reason: 'expired', applied: false, attempt: 1 })`
on a log, metric or action, or pass `attributes: null` to the module for
none. Inside `withTrace`, assign the fields to `outcome.attributes` before
returning. The reporter ignores `user.id`, `report.trace`, `report.span` and SDK keys beginning with `sentry.` or `thread.`
in these attributes so they cannot change the identity or trace.
Keep customer IDs, free text and other high-cardinality values out of
metric attributes.

For an operation with shared fields, use `withScope` with `reportLog`
and `reportMetric` from [report.ts](report.ts). These helpers take a
plain attribute object. One entry can override a shared value. Use
`beforeSendLog` or `beforeSendMetric` to edit that entry before the
module receives it.

```ts
import { log, metric } from 'local/reporter';
import { type LogReport, reportLog, reportMetric, withScope } from './report';

export async function recordAttempt(attempt: number) {
  const recorder = {
    log, metric,
    beforeSendLog(item: LogReport) {
      return item.level === 'debug' ? null : item;
    },
  };
  await withScope(recorder, async scoped => {
    scoped.scope.setAttribute('screen', 'checkout');
    await reportLog(scoped, { level: 'info', message: 'Retry', attributes: { attempt } });
    await reportMetric(scoped, { kind: 'count', name: 'checkout.retry', value: 1 });
  });
}
```

A filter can return a promise. Returning `null` or throwing skips that
item. Pass `trace` on the entry to link it to the current action.
These helpers ignore delivery errors. The direct `log` and `metric`
calls take typed fields and bypass the app filters.

To search for retries across different attempt numbers, import
`formatLog` from [report.ts](report.ts). Inside the example above, use
a tagged template for the message.

```ts
await reportLog(scoped, { level: 'info', message: formatLog`Retry ${attempt}` });
```

The log includes the rendered text, `sentry.message.template` with
`Retry %s` and the numeric `sentry.message.parameter.0`. Strings,
booleans, safe integers and fractions keep their types. Only use
parameters you can send. The filter receives the rendered message.
Replacing it drops the original template and parameters.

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
[error attachments](README.md#attach-a-diagnostic-file).

```ts
import { feedback } from 'local/reporter';

export async function suggest(message: string, replyTo: string | null): Promise<void> {
  await feedback({ eventId: null, message, name: null, email: replyTo, attachments: [] });
}
```

## Profile work on a native host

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

## Check rendering during a trace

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

## Investigate a frozen screen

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

For a known blocking operation on Apple, call
`await controlAppHangTracking({ paused: true })` from `local/reporter`.
Resume with `paused: false` in a `finally` block. The pause applies to
the whole process until every window that requested it resumes or
closes. Repeated pauses from one window count once. This API returns
`false` when unavailable, including on Android, web, a disabled
detector or a client using MetricKit. It controls the legacy detector
in Sentry Cocoa 9. The SDK has deprecated it in favor of MetricKit.

On iOS and macOS, `appleMetricKit: true` switches from the SDK's older
hang detector to [Apple's hang reports](https://docs.sentry.io/platforms/apple/guides/ios/responsiveness/).
It requests launch, CPU, disk write and memory diagnostics plus launch,
hang and animation metrics where available. The module leaves crashes
to the regular crash handler. Apple controls which reports arrive and
when. A successful simulator launch only verifies SDK setup.

Leave `metricKitHangReportingMode` unset or choose `'legacy'` for a
flattened call stack. Set it to `'flamegraphAttachment'` to attach the
aggregated call trees for a hang when the SDK can construct a flame
graph. Check for `metricKitHangFlamegraphAttachment` in `sdk.features`
on a test error. The SDK falls back to the flattened stack if needed.
Raw diagnostic attachments require the separate
`enableMetricKitRawPayload: true` option. Review an example payload
before enabling this in a release. Both options require `appleMetricKit`.

The extra sampling settings use experimental SDK APIs. Try them on test
devices before choosing rates and reviewing the resulting error volume.

## Profile a web action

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

## Include a diagram of selected controls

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
[attachment budget](README.md#attach-a-diagnostic-file) and leave both filenames
free. A browser that blocks canvas readback can still send the tree.
The native settings below take precedence for their respective files.
The next anonymous message should carry neither file.

### Inspect a mobile error's screen

For a test app with synthetic data, set `mobileViewHierarchy: true` in
[app.ts](app.ts) and rebuild. On iOS or Android, send the test error.
Look for an attachment named `view-hierarchy.json` with type
`event.view_hierarchy`. The anonymous message should have none.
The SDK reports native view types, positions and dimensions. iOS omits
accessibility identifiers by default. To include them, also set
`reportAccessibilityIdentifier: true` after checking that all identifiers
are free of personal data. Look for `send` and `message` on the sample's
buttons. Android can include resource identifiers.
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

### Leave a sensitive screen out of one report

Set `details: { excludeScreen: true }` on a report to skip the diagram,
the native view hierarchy and the iOS screenshot together. For a shared
rule, add `beforeScreenshot` to the recorder. For example, allow screen
files only for the checkout demo's synthetic error.

```ts
import { beginTrace, captureException, finishTrace } from 'local/reporter';
import type { ExceptionReport } from './report';

export function includeScreen(event: ExceptionReport) {
  return event.name === 'CheckoutError';
}

const recorder = { beginTrace, finishTrace, captureException, beforeScreenshot: includeScreen };
```

Pass this recorder to `reportAction`. The hook receives the event and
the original thrown value, if any, before `beforeSend`. It can return a
promise. Only `true` allows the configured screen files. A refusal or
an exception leaves the report intact. A later filter cannot restore
those files. Screen checks apply to reports through these helpers.
They leave replay, files you
supply yourself and the SDK's own crash reports alone. If a screen must
never be captured, leave automatic capture disabled and provide only
reviewed [diagrams](#include-a-diagram-of-selected-controls).

## Record a masked mobile replay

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
