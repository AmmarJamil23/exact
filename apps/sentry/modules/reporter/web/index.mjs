import {
  BrowserClient, Scope, SpanBuffer, captureFeedback, captureSpan, closeSession, defaultStackParser,
  featureFlagsIntegration, getRootSpan, isStatusErrorMessageValid, logger, makeFetchTransport, makeSession, metrics,
  spanToBaggageHeader, spanToTraceHeader, startInactiveSpan, updateSession, withActiveSpan, withScope,
} from './sdk.generated.mjs';
import { offlineTransport } from './outbox.mjs';
import { webProfiler } from './profile.mjs';
import { webReplay } from './replay.mjs';
import { appSurface, webInteractions } from './interactions.mjs';
import { addLayout } from './masked-layout.mjs';

const destination = /^(?:https:\/\/[A-Za-z0-9_]{1,128}@[A-Za-z0-9][A-Za-z0-9.-]*|http:\/\/[A-Za-z0-9_]{1,128}@127\.0\.0\.1)(?::[1-9][0-9]{0,4})?\/(?:[A-Za-z0-9_-]+\/)*[0-9]{1,20}$/;

function fields(attributes) {
  return Object.fromEntries(attributes.map(({ key, value }) => [key, value]));
}

function values({ strings, flags, numbers }) {
  return fields([...strings, ...flags, ...numbers]);
}

function reserved(key) {
  return key.startsWith('sentry.') || key.startsWith('thread.') ||
    key === 'user.id' || key === 'report.trace' || key === 'report.span';
}

function telemetryFields(attributes, log = false) {
  const result = attributes ? values(attributes) : {};
  for (const key of Object.keys(result)) {
    if (log && (key === 'sentry.message.template' || /^sentry\.message\.parameter\.[0-9]+$/.test(key))) continue;
    if (reserved(key)) delete result[key];
  }
  return result;
}

function applyStatus(span, status) {
  span.setStatus(status === 'ok' ? { code: 1 } : { code: 2, message: status });
  // streamed spans treat cancellation as ok and drop the reason unless set explicitly.
  if (status === 'cancelled') span.setAttribute('sentry.status.message', status);
}

function checkValue(value, unit) {
  if (!Number.isFinite(value) || (unit != null && !/^[a-z][a-z0-9_]{0,14}$/.test(unit))) {
    throw new Error('Invalid value or unit');
  }
}

function applyContexts(scope, contexts) {
  for (const section of contexts) scope.setContext(section.name, values(section));
}

function severity(level) {
  if (!['debug', 'info', 'log', 'warning', 'error', 'fatal'].includes(level)) throw new Error('Invalid level');
  return level;
}

function breadcrumb({ category, message, kind, level, timestampMs, data }) {
  const result = { category, message, level: level === 'critical' ? 'fatal' : severity(level ?? 'info') };
  if (kind) result.type = kind;
  if (timestampMs != null) {
    if (!Number.isInteger(timestampMs) || timestampMs < 0 || timestampMs > 253402300799999) {
      throw new Error('Invalid breadcrumb timestamp');
    }
    result.timestamp = timestampMs / 1000;
  }
  if (data) result.data = values(data);
  return result;
}

function stacktrace(frames) {
  return {
    frames: frames.map(frame => ({
      filename: frame.file, function: frame.functionName || undefined,
      lineno: frame.line, colno: frame.column, in_app: true,
    })),
  };
}

function exception({ name, frames }, message) {
  const value = { type: name, value: message };
  if (frames.length) value.stacktrace = stacktrace(frames);
  return value;
}

function linkSourceMap(event, values, bundleDebugId) {
  if (!bundleDebugId) return;
  const appFrames = values.flatMap(value => value.stacktrace?.frames ?? [])
    .filter(frame => /^app\.[0-9a-f]{12}\.mjs$/.test(frame.filename));
  if (new Set(appFrames.map(frame => frame.filename)).size !== 1) return;
  const codeFile = 'app:///' + appFrames[0].filename;
  for (const frame of appFrames) frame.abs_path = codeFile;
  event.debug_meta = { images: [{ type: 'sourcemap', code_file: codeFile, debug_id: bundleDebugId }] };
}

function validate(deployment) {
  const { dsn } = deployment;
  if (typeof dsn !== 'string' || dsn.length > 512 || !destination.test(dsn) || !URL.canParse(dsn)) {
    throw new Error('Expected a public HTTPS DSN or a loopback test DSN');
  }
  if (deployment.trackSessions && !deployment.release) {
    throw new Error('Release health requires a release');
  }
  const timeout = deployment.shutdownTimeout ?? 2000;
  if (!Number.isInteger(timeout) || timeout < 1 || timeout > 10_000) throw new Error('Invalid shutdown timeout');
  const interval = deployment.sessionTrackingIntervalMillis;
  if (interval != null && (!Number.isSafeInteger(interval) || interval < 0)) {
    throw new Error('Invalid session interval');
  }
  const steps = deployment.maxBreadcrumbs ?? 100;
  if (!Number.isInteger(steps) || steps < 0 || steps > 100) throw new Error('Invalid breadcrumb limit');
  for (const limit of [deployment.maxCacheItems, deployment.maxQueueSize]) {
    if (limit != null && (!Number.isInteger(limit) || limit < 1 || limit > 100)) {
      throw new Error('Invalid envelope limit');
    }
  }
  const seconds = deployment.appHangTimeoutInterval;
  if (seconds != null && (!Number.isFinite(seconds) || seconds < 0.1 || seconds > 2_147_483_647)) {
    throw new Error('Invalid hang timeout');
  }
  const threshold = deployment.androidAnr?.nonFatalThresholdMs;
  if (threshold != null && (!Number.isSafeInteger(threshold) || threshold < 300)) {
    throw new Error('Invalid ANR threshold');
  }
  const rates = [deployment.errorSampleRate ?? 1, deployment.tracesSampleRate, deployment.nativeProfileSampleRate];
  if (deployment.webProfile) rates.push(deployment.webProfile.sampleRate);
  if (deployment.androidAnr) {
    rates.push(deployment.androidAnr.nonFatalSampleRate, deployment.androidAnr.profileSampleRate);
  }
  const mode = deployment.metricKitHangReportingMode;
  if (mode != null && !['legacy', 'flamegraphAttachment'].includes(mode)) {
    throw new Error('Invalid MetricKit hang mode');
  }
  const quality = deployment.replaysSessionQuality;
  if (quality != null && !['low', 'medium', 'high'].includes(quality)) {
    throw new Error('Invalid replay quality');
  }
  for (const config of [deployment.mobileReplay, deployment.webReplay]) {
    if (config) rates.push(config.sessionSampleRate, config.onErrorSampleRate);
  }
  for (const rate of rates) {
    if (!Number.isFinite(rate) || rate < 0 || rate > 1) throw new Error('Invalid sample rate');
  }
}

// module records have named fields. their property order can differ between callers.
function sameSettings(a, b) {
  if (a === b) return true;
  if (!a || !b || typeof a !== 'object' || typeof b !== 'object' || Array.isArray(a) !== Array.isArray(b)) return false;
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every(key => Object.hasOwn(b, key) && sameSettings(a[key], b[key]));
}

// the sdk sends buffered spans from timers and from a client flush, where this private client is not ambient.
// without the client the sdk omits the envelope's trace header and empties the root's sampling context:
// a hosted server then drops the spans, and later requests lose their baggage.
// so every buffer step runs with the client in scope.
function spanStreaming() {
  return {
    name: 'SpanStreaming',
    setup(client) {
      const scope = new Scope();
      scope.setClient(client);
      class Buffer extends SpanBuffer {
        flush(traceId) {
          withScope(scope, () => super.flush(traceId));
        }
      }
      const buffer = new Buffer(client);
      client.on('afterSpanEnd', span => {
        if (span.spanContext().traceFlags === 1) withScope(scope, () => buffer.add(captureSpan(span, client)));
      });
      client.on('afterSegmentSpanEnd', span => {
        const { traceId } = span.spanContext();
        setTimeout(() => buffer.flush(traceId), 500).unref?.();
      });
    },
  };
}

export function implementation(context) {
  return createReporter(makeFetchTransport, true, context);
}

export function createReporter(transport, retryOffline = false, context) {
  const active = new Map();
  const history = [];
  const taps = [];
  let tapTarget;
  function clearHistory() {
    history.length = 0;
    taps.length = 0;
    tapTarget = undefined;
  }

  function remember(item) {
    if (!client) throw new Error('Reporter is inactive');
    const limit = client.getOptions().maxBreadcrumbs;
    if (limit === 0) return;
    breadcrumb(item);
    history.push(structuredClone({ ...item, timestampMs: item.timestampMs ?? Date.now() }));
    if (history.length > limit) history.shift();
  }
  let lifetime;
  let closing;
  let destroyed = false;
  let client;
  let settings;
  let tags;
  let session;
  let lastId = null;
  let profiler;
  let replay;
  let interactions;

  function start(input) {
    if (destroyed) throw new Error('Reporter destroyed');
    if (closing) throw new Error('Reporter is closing');
    if (client) {
      if (!sameSettings(settings, input)) throw new Error('Different reporting settings are already active');
      return;
    }
    const deployment = structuredClone(input);
    validate(deployment);
    lifetime = new AbortController();
    const next = new BrowserClient({
      dsn: deployment.dsn,
      environment: deployment.environment,
      release: deployment.release ?? undefined,
      dist: deployment.dist ?? undefined,
      transport: retryOffline ? offlineTransport(transport, deployment, lifetime.signal) : transport,
      transportOptions: { bufferSize: deployment.maxQueueSize ?? undefined },
      stackParser: defaultStackParser,
      integrations: [spanStreaming()],
      maxBreadcrumbs: deployment.maxBreadcrumbs ?? 100,
      sendClientReports: deployment.sendClientReports ?? true,
      dataCollection: {
        userInfo: false, cookies: false, httpHeaders: false, httpBodies: [], urlQueryParams: false,
      },
      sampleRate: deployment.errorSampleRate,
      tracesSampleRate: deployment.tracesSampleRate,
      tracesSampler: deployment.tracesSampleRate > 0
        ? ({ attributes, inheritOrSampleWith }) =>
          inheritOrSampleWith(attributes?.['sentry.sample_rate'] ?? deployment.tracesSampleRate)
        : undefined,
    });
    next.init();
    settings = deployment;
    tags = fields(deployment.tags ?? []);
    client = next;
    profiler = webProfiler(client, { ...deployment.webProfile, manual: deployment.manualProfiling });
    if (deployment.webReplay || deployment.webInteractions) {
      const surface = appSurface(context?.root);
      replay = webReplay(client, deployment.webReplay, surface);
      if (deployment.webInteractions && deployment.tracesSampleRate) interactions = webInteractions(surface, newScope);
    }
    const page = context?.root?.ownerDocument;
    if (page && deployment.enableAppLifecycleBreadcrumbs && deployment.maxBreadcrumbs !== 0) {
      let hidden = !!page.hidden;
      page.addEventListener('visibilitychange', () => {
        if (hidden === !!page.hidden) return;
        hidden = !!page.hidden;
        taps.length = 0;
        const state = hidden ? 'background' : 'foreground';
        remember({
          category: 'app.lifecycle', kind: 'navigation', level: 'info', message: state,
          data: { strings: [{ key: 'state', value: state }], flags: [], numbers: [] },
        });
      }, { signal: lifetime.signal });
    }
    if (deployment.trackSessions) {
      const { release, environment, sessionTrackingIntervalMillis: interval } = deployment;
      function begin() {
        session = makeSession({ release, environment });
        next.captureSession(session);
      }
      begin();
      if (interval != null && page) {
        let hiddenAt = page.hidden ? Date.now() : null;
        page.addEventListener('visibilitychange', () => {
          if (page.hidden) {
            hiddenAt ??= Date.now();
            return;
          }
          if (hiddenAt != null && Date.now() - hiddenAt >= interval) {
            const timestamp = Math.max(session.timestamp, hiddenAt / 1000);
            closeSession(session);
            updateSession(session, { timestamp });
            next.captureSession(session);
            begin();
          }
          hiddenAt = null;
        }, { signal: lifetime.signal });
      }
    }
  }

  function newScope() {
    if (!client) throw new Error('Reporter is inactive');
    const scope = new Scope();
    scope.setClient(client);
    scope.setTags(tags);
    applyContexts(scope, settings.contexts ?? []);
    return scope;
  }

  function running(trace) {
    const current = active.get(trace.spanId);
    if (!current || current.traceId !== trace.traceId) throw new Error('Inactive trace');
    return current;
  }

  function inTrace(trace, callback) {
    if (!trace) return callback(newScope());
    const { scope, span } = running(trace);
    // keep the sdk's ambient scope limited to the synchronous call that records the item.
    return withScope(scope.clone(), () => withActiveSpan(span, callback));
  }

  function cancelChildren(parentId) {
    for (const [id, current] of active) {
      if (current.parentId !== parentId) continue;
      cancelChildren(id);
      active.delete(id);
      applyStatus(current.span, 'cancelled');
      withScope(current.scope, () => current.span.end());
    }
  }

  function addAttachments(scope, attachments) {
    if (attachments.length > 4) throw new Error('Too many attachments');
    let remaining = 128 * 1024;
    for (const { filename, contentType, data } of attachments) {
      if (typeof filename !== 'string' || !/^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$/.test(filename) ||
          !['text/plain', 'application/json', 'application/octet-stream', 'image/png', 'image/jpeg'].includes(contentType) ||
          !(data instanceof Uint8Array) || !data.length || data.length > remaining) {
        throw new Error('Invalid attachment');
      }
      remaining -= data.length;
      scope.addAttachment({ filename, contentType, data: new Uint8Array(data) });
    }
  }

  function capture(scope, details, event) {
    // a trace may span a background interval. count the event in the current session.
    if (session) scope.setSession(session);
    const { level, user, tags, contexts, featureFlags, attachments, layout, fingerprint, breadcrumbs } = details;
    if (level != null) event.level = severity(level);
    addAttachments(scope, attachments);
    if (!details.excludeScreen) addLayout(scope, layout, attachments);
    // setting a scope user would also copy its id to the session.
    if (user && (user.id || user.username || user.email || user.ipAddress)) {
      event.user = {};
      if (user.id) event.user.id = user.id;
      if (user.username) event.user.username = user.username;
      if (user.email) event.user.email = user.email;
      if (user.ipAddress) event.user.ip_address = user.ipAddress;
      if (user.data?.length) event.user.data = fields(user.data);
    }
    if (details.extra) event.extra = values(details.extra);
    if (fingerprint.length) event.fingerprint = fingerprint;
    applyContexts(scope, contexts);
    if (featureFlags.length) {
      const flags = featureFlagsIntegration();
      withScope(scope, () => {
        for (const { key, value } of featureFlags) flags.addFeatureFlag(key, value);
      });
    }
    for (const { key, value } of tags) scope.setTag(key, value);
    const limit = client.getOptions().maxBreadcrumbs;
    for (const crumb of breadcrumbs.slice(Math.max(0, breadcrumbs.length - limit))) {
      scope.addBreadcrumb(breadcrumb(crumb));
    }
    const id = scope.captureEvent(event);
    // the browser creates an id even when sampling discards every event. let it update release health.
    if (client.getOptions().sampleRate === 0) throw new Error('Event sampled out');
    lastId = id;
    return id;
  }

  async function drain() {
    const previous = client;
    client = undefined;
    lastId = null;
    clearHistory();
    interactions?.stop();
    interactions = undefined;
    replay?.flush();
    replay?.stop();
    replay = undefined;
    lifetime.abort();
    cancelChildren(undefined);
    await profiler?.close();
    profiler = undefined;
    if (session) {
      closeSession(session);
      previous.captureSession(session);
      session = undefined;
    }
    tags = undefined;
    const timeout = settings.shutdownTimeout ?? 2000;
    settings = undefined;
    return previous.close(timeout);
  }

  function close() {
    if (client) closing = drain().finally(() => { closing = undefined; });
    return closing;
  }

  return {
    async initialize({ deployment }) {
      start(deployment);
    },
    async isEnabled() {
      return !!client;
    },
    async lastEventId() {
      return lastId;
    },
    async shutdown() {
      await close();
    },
    async crashedLastRun() {
      return null;
    },
    async addBreadcrumb({ item }) {
      remember(item);
      if (['navigation', 'gesture', 'touch'].includes(item.category)) taps.length = 0;
    },
    async addTap({ item, threshold, windowMs }) {
      if (item.category !== 'touch' || !/^[a-zA-Z_][\w-]{0,63}\.[a-zA-Z_][\w-]{0,63}$/.test(item.message) ||
          !Number.isInteger(threshold) || threshold < 2 || threshold > 20 ||
          !Number.isInteger(windowMs) || windowMs < 1 || windowMs > 10_000) throw new Error('Invalid tap');
      remember(item);
      if (!client.getOptions().maxBreadcrumbs) return false;
      const target = item.message + ':' + threshold + ':' + windowMs;
      if (tapTarget !== target) taps.length = 0;
      tapTarget = target;
      const now = performance.now();
      while (taps.length && now - taps[0] > windowMs) taps.shift();
      taps.push(now);
      if (taps.length < threshold) return false;
      taps.length = 0;
      return true;
    },
    async getBreadcrumbs() {
      return structuredClone(history);
    },
    async clearBreadcrumbs() {
      clearHistory();
    },
    async controlProfiler({ running }) {
      return client && profiler ? profiler.control(running) : false;
    },
    async controlAppHangTracking() {
      return false;
    },
    async controlReplay({ action }) {
      return replay?.control(action) ?? false;
    },
    async replayId() {
      return replay?.id() ?? null;
    },
    async reportDisplay({ name, epochAtZero, startedAt, initialAt, fullAt }) {
      const startedAtMs = startedAt ?? epochAtZero;
      const initialMs = initialAt - startedAtMs;
      const fullMs = fullAt - startedAtMs;
      if (!(epochAtZero > 0 && startedAtMs > 0 && fullAt <= Date.now() + 1000 &&
          initialMs >= 0 && initialMs <= fullMs && fullMs <= 30_000)) return;
      const scope = newScope();
      withScope(scope, () => {
        const startTime = startedAtMs / 1000;
        const root = startInactiveSpan({ name, op: 'navigation', startTime, scope, forceTransaction: true });
        function mark(stage, label, elapsed) {
          const child = startInactiveSpan({
            name: label, op: 'ui.load.' + stage + '_display', parentSpan: root, startTime, scope,
          });
          const key = 'time_to_' + stage + '_display';
          root.setAttributes({ [key]: elapsed, [key + '.unit']: 'millisecond' });
          child.end(startTime + elapsed / 1000);
        }
        mark('initial', 'Time To Initial Display', initialMs);
        mark('full', 'Time To Full Display', fullMs);
        root.end(startTime + fullMs / 1000);
      });
    },
    async flush({ timeoutMs }) {
      if (!Number.isInteger(timeoutMs) || timeoutMs < 1 || timeoutMs > 10_000) {
        throw new Error('Invalid flush timeout');
      }
      replay?.flush();
      await client?.flush(timeoutMs);
    },
    async beginTrace({ name, operation, parent, remote, sampleRate }) {
      if (sampleRate != null && (!Number.isFinite(sampleRate) || sampleRate < 0 || sampleRate > 1 ||
          parent || remote?.sampled != null)) throw new Error('Invalid trace sample rate');
      if (active.size >= 64) throw new Error('Too many active traces');
      const owner = parent ? running(parent) : null;
      const parentSpan = owner?.span ?? null;
      const scope = newScope();
      if (remote) {
        const { traceId, parentSpanId, sampled } = remote;
        if (parentSpan || !/^[a-f0-9]{32}$/.test(traceId) || /^0+$/.test(traceId) ||
            !/^[a-f0-9]{16}$/.test(parentSpanId) || /^0+$/.test(parentSpanId) ||
            (sampled != null && typeof sampled !== 'boolean')) throw new Error('Invalid remote parent');
        scope.setPropagationContext({
          ...scope.getPropagationContext(), traceId, parentSpanId,
          sampled: client.getOptions().tracesSampleRate === 0 ? false : sampled ?? undefined,
        });
      }
      const span = withScope(scope, () => startInactiveSpan({
        name, op: operation, scope, forceTransaction: !parentSpan, parentSpan,
        attributes: sampleRate != null && settings.tracesSampleRate > 0 ? { 'sentry.sample_rate': sampleRate } : undefined,
      }));
      const { traceId, spanId, traceFlags } = span.spanContext();
      if (!owner && span.isRecording()) interactions?.link(span.spanContext());
      const profileId = owner ? owner.profileId : profiler?.begin(spanId, span.isRecording());
      if (profileId) {
        scope.setContext('profile', { profiler_id: profileId });
        span.setAttributes({ 'thread.id': '0', 'thread.name': 'main', 'sentry.profiler_id': profileId });
      }
      active.set(spanId, { span, scope, traceId, parentId: parent?.spanId, profileId });
      return { traceId, spanId, sampled: traceFlags === 1 };
    },
    async setSpanAttributes({ trace, attributes }) {
      running(trace).span.setAttributes(telemetryFields(attributes));
    },
    async setMeasurement({ trace, name, value, unit }) {
      checkValue(value, unit);
      if (!/^[a-zA-Z][a-zA-Z0-9_.-]{0,63}$/.test(name) || reserved(name)) {
        throw new Error('Invalid measurement name');
      }
      // streamed spans use numeric attributes for custom measurements.
      const root = getRootSpan(running(trace).span);
      root.setAttribute(name, value);
      root.setAttribute(name + '.unit', unit ?? undefined);
    },
    async traceHeaders({ trace }) {
      return inTrace(trace, () => {
        const { span } = active.get(trace.spanId);
        return { sentryTrace: spanToTraceHeader(span), baggage: spanToBaggageHeader(span) ?? null };
      });
    },
    async finishTrace({ trace, status, attributes }) {
      if (status !== 'ok' && !isStatusErrorMessageValid(status)) throw new Error('Invalid span status');
      inTrace(trace, () => {
        const { span } = active.get(trace.spanId);
        cancelChildren(trace.spanId);
        active.delete(trace.spanId);
        span.setAttributes(telemetryFields(attributes));
        applyStatus(span, status);
        span.end();
      });
      await profiler?.end(trace.spanId);
    },
    async captureException({ name, message, code, details, frames, causes, bundleDebugId, request }) {
      const values = causes.map(cause => exception(cause, 'Caused by ' + cause.name));
      const mechanism = request
        ? { type: 'auto.http.client.exact', handled: true, synthetic: true }
        : { type: 'generic', handled: true };
      values.push({ ...exception({ name, frames }, message), mechanism });
      const event = { level: 'error', exception: { values } };
      if (request) event.request = { method: request.method, url: request.route };
      linkSourceMap(event, values, bundleDebugId);
      return inTrace(details.trace, scope => {
        scope.setContext('error', { code });
        return capture(scope, details, event);
      });
    },
    async captureMessage({ message, details, frames = [], bundleDebugId }) {
      const event = { message, level: 'info' };
      if (frames.length) {
        // a synthetic exception for this message would register a release health error.
        event.threads = { values: [{ id: 0, name: 'JavaScript', current: true, crashed: false, stacktrace: stacktrace(frames) }] };
        linkSourceMap(event, event.threads.values, bundleDebugId);
      }
      return inTrace(details.trace, scope => capture(scope, details, event));
    },
    async log({ level, message, attributes, trace }) {
      if (!['trace', 'debug', 'info', 'warn', 'error', 'fatal'].includes(level)) {
        throw new Error('Unknown log level');
      }
      inTrace(trace, scope => {
        if (settings.enableLogs !== false) logger[level](message, telemetryFields(attributes, true), { scope });
      });
    },
    async metric({ kind, name, value, unit, attributes, trace }) {
      checkValue(value, unit);
      if (!['count', 'gauge', 'distribution'].includes(kind)) {
        throw new Error('Invalid metric');
      }
      if (kind === 'count' && (!Number.isSafeInteger(value) || value < 0)) {
        throw new Error('A count must be a nonnegative integer');
      }
      inTrace(trace, scope => {
        if (settings.enableMetrics !== false) metrics[kind](name, value, {
          unit: unit ?? undefined, attributes: telemetryFields(attributes), scope,
        });
      });
    },
    async feedback({ eventId, message, name, email, attachments = [] }) {
      if (!message.trim() || (eventId !== null && (!/^[0-9a-f]{32}$/.test(eventId) || /^0+$/.test(eventId)))) {
        throw new Error('Invalid feedback');
      }
      const scope = newScope();
      addAttachments(scope, attachments);
      captureFeedback({
        message, name: name ?? undefined, email: email ?? undefined, associatedEventId: eventId ?? undefined,
        source: 'custom',
      }, {}, scope);
    },
    async destroy() {
      destroyed = true;
      return close();
    },
  };
}
