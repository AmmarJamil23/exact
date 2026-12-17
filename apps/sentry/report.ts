import type {
  ReportAnr, ReportBreadcrumb, ReportCause, ReportContext, ReportDeployment, ReportFields, ReportFrame, ReportHeaders, ReportNumber,
  ReportBox, ReportLayout, ReportParent, ReportRequest, ReportTag, ReportTrace, ReportUser, ReportWebProfile,
} from 'local/reporter';
import { bundleDebugId } from './build-id';

export function reportingOptions(
  options: Pick<ReportDeployment, 'dsn' | 'environment'> & Omit<Partial<ReportDeployment>, 'androidAnr'> & {
    replaysSessionQuality?: 'low' | 'medium' | 'high' | null;
    metricKitHangReportingMode?: 'legacy' | 'flamegraphAttachment' | null;
    androidAnr?: Omit<ReportAnr, 'nonFatalThresholdMs'> & { nonFatalThresholdMs?: number | null } | null;
  },
): ReportDeployment {
  const { androidAnr, ...settings } = options;
  return {
    release: null, dist: null, trackSessions: false, sessionTrackingIntervalMillis: null, shutdownTimeout: 2000,
    maxBreadcrumbs: 100, enableAppLifecycleBreadcrumbs: false,
    maxCacheItems: null, maxQueueSize: null, webOfflineCache: true,
    sendClientReports: true, enableLogs: true, enableMetrics: true,
    errorSampleRate: 1, tracesSampleRate: 0, nativeProfileSampleRate: 0, manualProfiling: false,
    enableAppStartTracking: false, enablePreWarmedAppStartTracing: false,
    mobileViewHierarchy: false, reportAccessibilityIdentifier: false, iosScreenshots: false,
    appleMetricKit: false, enableMetricKitRawPayload: false, metricKitHangReportingMode: null,
    enableMemoryIntrospection: false,
    attachThreads: false, attachAllThreads: false,
    enableNativeCrashHandling: true, enableTombstone: true, enableHistoricalTombstoneReporting: false,
    enableAppHangTracking: true, appHangTimeoutInterval: null, enableWatchdogTerminationTracking: true,
    enableAnrFingerprinting: true, androidAnr: androidAnr ? { nonFatalThresholdMs: null, ...androidAnr } : null,
    webProfile: null, webInteractions: false, mobileReplay: null, replaysSessionQuality: null, webReplay: null,
    tags: [], contexts: [], ...settings,
  };
}

type Span = { name: string; operation: string; parent?: ReportTrace | null; remote?: ReportParent | null };
const statuses = Object.freeze([
  'ok', 'deadline_exceeded', 'unauthenticated', 'permission_denied', 'not_found',
  'resource_exhausted', 'invalid_argument', 'unimplemented', 'unavailable', 'internal_error',
  'unknown_error', 'cancelled', 'already_exists', 'failed_precondition', 'aborted', 'out_of_range', 'data_loss',
] as const);
export type ReportStatus = typeof statuses[number];
type Outcome = { status: ReportStatus; attributes: ReportFields | null };
export type Tracing = {
  tracingSuppressed?: boolean;
  tracesSampler?(context: Pick<Span, 'name' | 'operation'>): number | boolean | null;
  beginTrace(span: Span & { parent: ReportTrace | null; remote: ReportParent | null; sampleRate: number | null }): Promise<ReportTrace>;
  finishTrace(outcome: Outcome & { trace: ReportTrace }): Promise<void>;
};

// the caller authenticates the source. never import baggage, arbitrary attributes or user data.
export function remoteParent(header: string | null): ReportParent | null {
  if (!header || header.length > 55) return null;
  const sentry = /^([0-9a-f]{32})-([0-9a-f]{16})(?:-([01]))?$/.exec(header);
  const w3c = /^00-([0-9a-f]{32})-([0-9a-f]{16})-([0-9a-f]{2})$/.exec(header);
  const match = sentry ?? w3c;
  if (!match || match[0] !== header || /^0+$/.test(match[1]) || /^0+$/.test(match[2])) return null;
  const sampled = match[3] == null ? null : /[13579bdf]$/.test(match[3]);
  return { traceId: match[1], parentSpanId: match[2], sampled };
}

export function traceparent(headers: ReportHeaders): string | null {
  const value = remoteParent(headers.sentryTrace);
  if (!value) return null;
  return '00-' + value.traceId + '-' + value.parentSpanId + (value.sampled ? '-01' : '-00');
}

// suppression travels with the recorder. other requests may be running at the same time.
export function suppressTracing<R extends Tracing, T>(recorder: R, run: (silent: R) => T): T {
  return run({ ...recorder, tracingSuppressed: true });
}

function rootSampleRate(recorder: Tracing, { name, operation, parent, remote }: Span): number | null {
  if (parent || remote?.sampled != null || !recorder.tracesSampler) return null;
  try {
    const rate = recorder.tracesSampler({ name, operation });
    if (rate === null) return null;
    if (typeof rate === 'boolean') return rate ? 1 : 0;
    if (Number.isFinite(rate) && rate >= 0 && rate <= 1) return rate;
  } catch {}
  return 0;
}

// a failed recorder must never change the result of the operation being measured.
export async function withTrace<T>(
  recorder: Tracing,
  span: Span,
  run: (trace: ReportTrace | null, outcome: Outcome) => T | Promise<T>,
): Promise<T> {
  let trace: ReportTrace | null = null;
  const { name, operation } = span;
  try {
    if (!recorder.tracingSuppressed) {
      trace = await recorder.beginTrace({
        name, operation, parent: span.parent ?? null, remote: span.remote ?? null,
        sampleRate: rootSampleRate(recorder, span),
      });
    }
  } catch {}
  const outcome: Outcome = { status: 'ok', attributes: null };
  try {
    return await run(trace, outcome);
  } catch (error) {
    if (outcome.status === 'ok') outcome.status = 'internal_error';
    throw error;
  } finally {
    if (trace) {
      try {
        const status = statuses.includes(outcome.status) ? outcome.status : 'internal_error';
        await recorder.finishTrace({ trace, status, attributes: outcome.attributes });
      } catch {}
    }
  }
}

type FailedRequests = Exceptions & { statusCodes?: (number | [number, number])[]; networkErrors?: boolean };
type BreadcrumbPolicy = { beforeBreadcrumb?(item: ReportBreadcrumb): ReportBreadcrumb | null };
type Steps = BreadcrumbPolicy & { addBreadcrumb?(input: { item: ReportBreadcrumb }): Promise<void> };

function approvedStep(recorder: BreadcrumbPolicy, item: ReportBreadcrumb): ReportBreadcrumb | null {
  try { return recorder.beforeBreadcrumb ? recorder.beforeBreadcrumb(item) : item; }
  catch { return null; }
}

export async function recordBreadcrumb(recorder: Steps, step: Breadcrumb): Promise<void> {
  const item = approvedStep(recorder, reportBreadcrumb(step));
  if (!item) return;
  try { await recorder.addBreadcrumb?.({ item }); } catch {}
}

type Interaction = {
  screen: string;
  elementId: string;
  gesture?: 'tap' | 'longPress' | 'pan' | 'swipe' | 'pinch' | 'rotation';
  parent?: ReportTrace | null;
};

type Touches = Steps & {
  addTap?(input: { item: ReportBreadcrumb; threshold: number; windowMs: number }): Promise<boolean>;
  rageTapThreshold?: number;
  rageTapTimeWindow?: number;
};

async function recordTouch(recorder: Touches, name: string, screen: string, data: ReportFields) {
  const item = approvedStep(recorder, reportBreadcrumb({
    category: 'touch', kind: 'user', level: 'info', message: name, data,
  }));
  if (!item) return;
  try {
    const { rageTapThreshold: threshold = 3, rageTapTimeWindow: windowMs = 1000 } = recorder;
    if (!recorder.addTap || item.message !== name || item.category !== 'touch' ||
        !Number.isInteger(threshold) || threshold < 2 || threshold > 20 ||
        !Number.isInteger(windowMs) || windowMs < 1 || windowMs > 10_000) {
      await recorder.addBreadcrumb?.({ item });
      return;
    }
    if (await recorder.addTap({ item, threshold, windowMs })) {
      await recordBreadcrumb(recorder, {
        category: 'ui.multiClick', kind: 'default', level: 'info', message: name,
        data: reportFields({ clickCount: threshold, metric: true, route: screen }),
      });
    }
  } catch {}
}

export async function traceInteraction<T>(
  recorder: Tracing & Touches, target: Interaction, run: (trace: ReportTrace | null) => T | Promise<T>,
): Promise<T> {
  const { screen, elementId, gesture, parent } = target;
  const valid = (value: string) => typeof value === 'string' && /^[a-zA-Z_][\w-]{0,63}$/.test(value);
  if (!valid(screen) || !valid(elementId) ||
      (gesture !== undefined && !['tap', 'longPress', 'pan', 'swipe', 'pinch', 'rotation'].includes(gesture))) {
    return run(null);
  }
  const name = screen + '.' + elementId;
  const operation = 'ui.action.' + (gesture ?? 'touch');
  return withTrace(recorder, { name, operation, parent }, async (trace, outcome) => {
    const data = reportFields({ 'route.name': screen, 'ui.element_id': elementId, ...(gesture ? { gesture } : {}) });
    outcome.attributes = data;
    if (recorder.addBreadcrumb) {
      if (gesture) await recordBreadcrumb(recorder, {
        category: 'gesture', kind: 'user', level: 'info', message: name + ' begin', data,
      });
      else await recordTouch(recorder, name, screen, data);
    }
    try {
      return await run(trace);
    } finally {
      if (gesture && recorder.addBreadcrumb) await recordBreadcrumb(recorder, {
        category: 'gesture', kind: 'user', level: 'info', message: name + ' end', data,
      });
    }
  });
}

type DeepLink = { url: string; template: string; dispatchDelayMs?: number };

function routePath(path: string): boolean {
  if (path === '/') return true;
  return typeof path === 'string' && path.length <= 200 && path.startsWith('/') &&
    path.slice(1).split('/').every(part => /^(?:[a-zA-Z_][\w-]*|:[a-zA-Z_]\w*)$/.test(part));
}

// only the app's declared template can leave this function. routing and authentication belong to the app.
function linkTemplate({ url, template }: DeepLink): string | null {
  if (typeof url !== 'string' || typeof template !== 'string' || url.length > 4096 || template.length > 350) return null;
  const match = /^([a-z][a-z0-9+.-]{0,31}:\/\/[a-z0-9][a-z0-9.-]{0,126})(\/.*)?$/.exec(template);
  if (!match || !url.startsWith(match[1]) || /[\s\\]/.test(url)) return null;
  const path = url.split(/[?#]/, 1)[0].slice(match[1].length);
  const pattern = match[2] ?? '';
  if (!pattern) return path === '' ? template : null;
  if (!routePath(pattern)) return null;
  const parts = path.split('/');
  const expected = pattern.split('/');
  if (parts.length !== expected.length) return null;
  const matches = expected.every((part, index) => part.startsWith(':')
    ? /^[a-zA-Z0-9_~-]{1,256}$/.test(parts.at(index) ?? '') : part === parts.at(index));
  return matches ? template : null;
}

export function traceNavigation<T>(
  recorder: Tracing & Steps,
  screen: {
    name: string; from?: string; path?: string; seen?: boolean;
    deepLink?: DeepLink; parent?: ReportTrace | null;
  },
  run: (trace: ReportTrace | null) => T | Promise<T>,
): Promise<T> {
  const valid = (value?: string) => value && /^[a-zA-Z_][\w .-]{0,63}$/.test(value);
  const name = valid(screen.name) ? screen.name : 'Navigation';
  const attributes: Attributes = { 'route.name': name };
  const step: Attributes = { to: name };
  if (screen.from && valid(screen.from)) {
    attributes['previous_route.name'] = screen.from;
    step.from = screen.from;
  }
  if (screen.path && routePath(screen.path)) attributes['route.path'] = screen.path;
  if (typeof screen.seen === 'boolean') attributes['route.has_been_seen'] = screen.seen;
  const link = screen.deepLink && linkTemplate(screen.deepLink);
  if (link) {
    attributes['navigation.trigger'] = 'deeplink';
    attributes['deeplink.url'] = link;
    const delay = screen.deepLink?.dispatchDelayMs;
    if (delay !== undefined && Number.isFinite(delay) && delay >= 0) attributes['deeplink.dispatch_delay_ms'] = delay;
  }
  return withTrace(recorder, { name, operation: 'navigation', parent: screen.parent }, async (trace, outcome) => {
    outcome.attributes = reportFields(attributes);
    if (recorder.addBreadcrumb) {
      if (link) await recordBreadcrumb(recorder, {
        category: 'deeplink', kind: 'navigation', message: link, data: reportFields({ url: link }),
      });
      await recordBreadcrumb(recorder, {
        category: 'navigation', kind: 'navigation', message: 'Navigation to ' + name, data: reportFields(step),
      });
    }
    return run(trace);
  });
}

// measure just the named invocation. arguments, results and provider error text stay with the app.
export function traceModule<T>(
  recorder: Tracing & Steps,
  call: { module: string; method: string; parent?: ReportTrace | null; captureFailures?: Exceptions },
  invoke: () => Promise<T>,
): Promise<T> {
  const { module, method, parent, captureFailures } = call;
  if (typeof module !== 'string' || !/^(?:local|@exact)\/[a-z][a-z0-9-]{0,63}$/.test(module) ||
      module === 'local/reporter' || typeof method !== 'string' || !/^[a-zA-Z_]\w{0,63}$/.test(method)) {
    return Promise.resolve().then(invoke);
  }
  const name = module + '.' + method;
  // a synchronous wrapper contributes exactly one frame on both ibex and the browser.
  const source = captureFailures ? new Error() : null;
  const fields = reportFields({ module, method });
  return withTrace(recorder, { name, operation: 'exact.module', parent }, async (trace, outcome) => {
    outcome.attributes = reportFields({ 'code.namespace': module, 'code.function.name': method });
    async function remember(level: string) {
      if (recorder.addBreadcrumb) await recordBreadcrumb(recorder, {
        category: 'exact.module', message: name, level, data: fields,
      });
    }
    let value: T;
    try {
      value = await invoke();
    } catch (original) {
      await remember('error');
      if (captureFailures && source) {
        try {
          await captureFailure(captureFailures, {
            name: 'ModuleError', message: name + ' failed', code: 0,
            request: null, frames: callerFrames(source), causes: [], bundleDebugId,
            details: context(captureFailures, {
              trace, fingerprint: ['exact.module', module, method],
              contexts: [{ name: 'exact_module', ...fields }],
            }),
          }, original);
        } catch {}
      }
      throw original;
    }
    await remember('info');
    return value;
  });
}

type Query = {
  system: 'sqlite' | 'postgresql' | 'mysql' | 'supabase';
  operation: 'select' | 'insert' | 'upsert' | 'update' | 'delete';
  table: string;
  schema?: string;
  parent?: ReportTrace | null;
  captureFailures?: Exceptions;
};

// supabase normally resolves a failed query. inspect the status and error without reading rows.
function queryFailure(result: unknown) {
  if (!result || typeof result !== 'object') return null;
  try {
    const { error, status } = result as { error?: unknown; status?: number };
    const code = typeof status === 'number' && Number.isInteger(status) && status >= 400 && status <= 599 ? status : 0;
    if (error != null || code || status === 0) return { code, error };
  } catch {}
  return null;
}

export function traceQuery<T>(recorder: Tracing & Steps, query: Query, execute: () => T | PromiseLike<T>): Promise<T> {
  const { system, operation, table, schema, parent, captureFailures } = query;
  const identifier = (value: string) => typeof value === 'string' && /^[a-zA-Z_][a-zA-Z_0-9]{0,62}$/.test(value);
  if (!['sqlite', 'postgresql', 'mysql', 'supabase'].includes(system) ||
      !['select', 'insert', 'upsert', 'update', 'delete'].includes(operation) ||
      !identifier(table) || (schema !== undefined && !identifier(schema))) return Promise.resolve().then(execute);
  const source = captureFailures ? new Error() : null;
  const backend = system === 'supabase' ? 'postgresql' : system;
  const target = schema ? schema + '.' + table : table;
  const verb = operation.toUpperCase();
  const name = verb + ' ' + target;
  const fields = reportFields({
    'db.system': backend, 'db.operation': operation, 'db.table': table, ...(schema ? { 'db.schema': schema } : {}),
    'db.system.name': backend, 'db.operation.name': verb, 'db.collection.name': table, 'db.query.summary': name,
  });
  return withTrace(recorder, { name, operation: 'db', parent }, async (trace, outcome) => {
    outcome.attributes = fields;
    async function finish(failure: { code: number; error: unknown } | null) {
      if (failure) outcome.status = failure.code ? responseStatus(failure.code) : 'internal_error';
      if (recorder.addBreadcrumb) await recordBreadcrumb(recorder, {
        category: 'db.' + operation, kind: system === 'supabase' ? 'supabase' : 'query',
        message: name, level: failure ? 'error' : 'info', data: fields,
      });
      if (!failure || !source || !captureFailures) return;
      try {
        await captureFailure(captureFailures, {
          name: 'DatabaseError', message: name + ' failed', code: failure.code,
          request: null, frames: callerFrames(source), causes: [], bundleDebugId,
          details: context(captureFailures, {
            trace, fingerprint: ['db', backend, operation, target],
            contexts: [{ name: 'db', ...fields }],
          }),
        }, failure.error);
      } catch {}
    }
    let result: T;
    try { result = await execute(); }
    catch (error) {
      await finish({ code: 0, error });
      throw error;
    }
    await finish(system === 'supabase' ? queryFailure(result) : null);
    return result;
  });
}

function matchesStatus(config: FailedRequests, status: number): boolean {
  if (!config.statusCodes) return status >= 500;
  return config.statusCodes.some(code => typeof code === 'number'
    ? status === code : status >= code[0] && status <= code[1]);
}

// use the browser sdk's http mapping on every host, including android's unmapped 4xx codes.
function responseStatus(code: number): ReportStatus {
  if (code < 400) return 'ok';
  switch (code) {
    case 401: return 'unauthenticated';
    case 403: return 'permission_denied';
    case 404: return 'not_found';
    case 409: return 'already_exists';
    case 413: return 'failed_precondition';
    case 429: return 'resource_exhausted';
    case 499: return 'cancelled';
    case 501: return 'unimplemented';
    case 503: return 'unavailable';
    case 504: return 'deadline_exceeded';
    default: return code < 500 ? 'invalid_argument' : 'internal_error';
  }
}

type GraphQL =
  | { type: 'query' | 'mutation' | 'subscription'; name?: string }
  | { type: 'persisted'; name: string; sha256: string; version: number };

// use the operation chosen by the app. never inspect a request body or variables.
function graphQLFields(input?: GraphQL) {
  if (!input) return null;
  const { type, name } = input;
  if (name !== undefined && (typeof name !== 'string' || !/^[A-Za-z_][A-Za-z_0-9]{0,127}$/.test(name))) return null;
  const attributes: Record<string, string | number> = {};
  if (name) attributes['graphql.operation.name'] = name;
  if (type === 'persisted') {
    const { sha256, version } = input;
    if (!name || typeof sha256 !== 'string' || !/^[a-f0-9]{64}$/.test(sha256) || !Number.isSafeInteger(version) || version < 1) {
      return null;
    }
    attributes['graphql.persisted_query.hash.sha256'] = sha256;
    attributes['graphql.persisted_query.version'] = version;
  } else {
    if (!['query', 'mutation', 'subscription'].includes(type)) return null;
    attributes['graphql.operation.type'] = type;
  }
  return { operation: name ? type + ' ' + name : type, attributes };
}

export function traceRequest<T extends { status: number }>(
  recorder: Tracing & Steps & { traceHeaders(input: { trace: ReportTrace }): Promise<ReportHeaders> },
  request: ReportRequest & {
    url: string; trustedOrigins: string[]; parent?: ReportTrace | null; captureFailures?: FailedRequests;
    graphql?: GraphQL;
  },
  send: (url: string, headers: ReportHeaders | null) => Promise<T>,
): Promise<T> {
  const { method, route, url, trustedOrigins, captureFailures } = request;
  const valid = /^[A-Z]{1,16}$/.test(method) && /^\/[a-zA-Z0-9_./:-]{0,199}$/.test(route) && !route.startsWith('//');
  // match a complete authority. the transport must refuse redirects to another origin.
  const origin = /^(https:\/\/[a-zA-Z0-9.-]+(?::[0-9]{1,5})?|http:\/\/127\.0\.0\.1:[0-9]{1,5})(?:\/|$)/.exec(url);
  const trusted = origin && !/[\s\\]/.test(url) && trustedOrigins.includes(origin[1]);
  const graph = trusted && valid ? graphQLFields(request.graphql) : null;
  const name = valid ? method + ' ' + route + (graph ? ' (' + graph.operation + ')' : '') : 'HTTP request';
  const span = { name, operation: 'http.client', parent: request.parent };
  const observe = trusted && valid && (captureFailures || recorder.addBreadcrumb);
  // capture the caller while it is still on the ibex stack.
  const source = observe && captureFailures ? new Error() : null;
  return withTrace(recorder, span, async (trace, result) => {
    if (valid) result.attributes = reportFields({ 'http.request.method': method, ...graph?.attributes });
    let headers: ReportHeaders | null = null;
    if (trace && trusted) {
      try { headers = await recorder.traceHeaders({ trace }); } catch {}
    }
    async function report(code: number | null, original?: unknown) {
      if (code !== null && (!Number.isInteger(code) || code < 100 || code > 599)) return;
      if (recorder.addBreadcrumb) {
        const data: Record<string, string | number> = { method, url: route, ...graph?.attributes };
        if (code !== null) data.status_code = code;
        if (graph) data['graphql.operation'] = graph.operation;
        await recordBreadcrumb(recorder, {
          category: 'http', kind: 'http', message: name,
          level: code === null || code >= 500 ? 'error' : code >= 400 ? 'warning' : 'info',
          data: reportFields(data),
        });
      }
      if (!source || !captureFailures) return;
      if (code === null ? !captureFailures.networkErrors : !matchesStatus(captureFailures, code)) return;
      try {
        await captureFailure(captureFailures, {
          name: 'HttpClientError', code: code ?? 0,
          message: (code === null ? 'Network failure' : 'HTTP ' + code) + ' for ' + name,
          request: { method, route }, frames: callerFrames(source), causes: [], bundleDebugId,
          details: context(captureFailures, {
            trace,
            fingerprint: ['http.client', method, route, ...(graph ? [graph.operation] : []), code === null ? 'network' : String(code)],
            contexts: code === null ? [] : [{ name: 'response', ...reportFields({ status_code: code }) }],
          }),
        }, original);
      } catch {}
    }
    let response: T;
    try {
      response = await send(url, headers);
    } catch (error) {
      if (observe) await report(null, error);
      throw error;
    }
    const { status } = response;
    const code = Number.isInteger(status) && status >= 100 && status <= 599 ? status : null;
    result.status = code === null ? 'internal_error' : responseStatus(code);
    if (code !== null) {
      result.attributes ??= reportFields({});
      result.attributes.numbers.push({ key: 'http.response.status_code', value: code });
    }
    if (observe && (code !== null || status === 0)) await report(code);
    return response;
  });
}

// synthetic errors point at the synchronous helper. keep the app caller at the top instead.
function callerFrames(source: Error) {
  return framesOf(source).slice(0, -1);
}

// keep only code locations. stack headers, directories, origins and query strings can contain data.
function framesOf(error: unknown): ReportFrame[] {
  let stack: string | undefined;
  try { if (error instanceof Error) stack = error.stack; } catch {}
  if (typeof stack !== 'string') return [];
  const locations: ReportFrame[] = [];
  for (const line of stack.slice(0, 16384).split('\n', 64)) {
    const text = line.trim();
    const v8 = text.startsWith('at ');
    const entry = v8 ? text.slice(3) : text;
    const split = v8 ? entry.indexOf(' (') : entry.indexOf('@');
    if (!v8 && split < 0) continue;
    const name = split < 0 ? '' : entry.slice(0, split);
    const location = split < 0 ? entry : entry.slice(split + (v8 ? 2 : 1));
    const position = /:(\d{1,9}):(\d{1,9})\)?$/.exec(location);
    if (!position) continue;
    const path = location.slice(0, position.index).split(/[?#]/, 1)[0];
    const file = path.slice(Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\')) + 1);
    if (!/^[\w.$-]{1,128}\.[cm]?[jt]sx?$/.test(file)) continue;
    const functionName = /^(async )?[\w.$<>-]{1,128}$/.test(name) ? name : '';
    locations.push({ file, functionName, line: Number(position[1]), column: Number(position[2]) });
    if (locations.length === 32) break;
  }
  return locations.reverse();
}

// identify the running bundle from its own frame. never infer it from other scripts on the page.
export function webProfile(sampleRate: number): ReportWebProfile | null {
  if (sampleRate === 0) return null;
  const asset = framesOf(new Error()).at(-1)?.file;
  return asset && /^app\.[0-9a-f]{12}\.mjs$/.test(asset) ? { sampleRate, asset, bundleDebugId } : null;
}

export type ScreenFrame = {
  x: number; y: number; width: number; height: number; unavailable: boolean; provisional: boolean;
};
type Control = { kind: 'text' | 'button' | 'field' | 'image' | 'panel'; frame: ScreenFrame };

function measured(rect: ScreenFrame): boolean {
  return !rect.unavailable && !rect.provisional && rect.width > 0 && rect.height > 0 &&
    Number.isFinite(rect.x + rect.y + rect.width + rect.height);
}

// use only the geometry of controls explicitly selected by the app, never a live bitmap.
export function maskedLayout(root: ScreenFrame, controls: Control[]): ReportLayout | null {
  if (!measured(root) || controls.length > 64) return null;
  const scale = Math.min(1, 640 / Math.max(root.width, root.height));
  const width = Math.round(root.width * scale), height = Math.round(root.height * scale);
  if (!width || !height) return null;
  const boxes: ReportBox[] = [];
  const children = [];
  for (const { kind, frame } of controls) {
    if (!measured(frame) || !['text', 'button', 'field', 'image', 'panel'].includes(kind)) continue;
    const left = (frame.x - root.x) * scale, offsetY = (frame.y - root.y) * scale;
    const x = Math.max(0, Math.round(left)), y = Math.max(0, Math.round(offsetY));
    const w = Math.min(width, Math.round(left + frame.width * scale)) - x;
    const h = Math.min(height, Math.round(offsetY + frame.height * scale)) - y;
    if (w < 1 || h < 1) continue;
    children.push({ type: kind, x, y, width: w, height: h, visibility: 'visible' });
    const inset = kind === 'text' ? Math.floor(h / 4) : 0;
    const color = kind === 'button' ? 0x5342bd : kind === 'field' ? 0xbac9d7 :
      kind === 'image' ? 0x90acb1 : kind === 'text' ? 0x848599 : 0xeeeef5;
    const radius = Math.min(Math.round(9 * scale), Math.floor(Math.min(w, h - inset * 2) / 2));
    boxes.push({ x, y: y + inset, width: w, height: h - inset * 2, color, radius });
  }
  if (!boxes.length) return null;
  const screenBox = { type: 'screen', x: 0, y: 0, width, height, children };
  const json = JSON.stringify({ rendering_system: 'exact', windows: [screenBox] });
  // role names and keys are fixed ascii. ibex does not need a text encoder.
  const hierarchy = new Uint8Array(json.split('').map(c => c.charCodeAt(0)));
  return { width, height, boxes, hierarchy };
}

function errorType(error: unknown): string {
  // custom errors and thrown objects can expose application data through name or getters.
  try {
    if (error instanceof TypeError) return 'TypeError';
    if (error instanceof RangeError) return 'RangeError';
    if (error instanceof SyntaxError) return 'SyntaxError';
    if (error instanceof ReferenceError) return 'ReferenceError';
  } catch {}
  return 'Error';
}

function causesOf(error: unknown): ReportCause[] {
  const result: ReportCause[] = [];
  const seen = [error];
  try {
    while (error instanceof Error && result.length < 5) {
      const cause: unknown = (error as Error & { cause?: unknown }).cause;
      if (!(cause instanceof Error) || seen.includes(cause)) break;
      seen.push(cause);
      result.push({ name: errorType(cause), frames: framesOf(cause) });
      error = cause;
    }
  } catch {}
  return result.reverse();
}

// report before exact converts a thrown error into a failed mutation or resource.
export async function withErrorReporting<T>(
  operation: () => T | Promise<T>,
  capture: (locations: ReportFrame[], causes: ReportCause[], original: unknown) => Promise<string>,
  recover?: (eventId: string) => T | Promise<T>,
): Promise<T> {
  try {
    return await operation();
  } catch (error) {
    let id: string;
    try {
      id = await capture(framesOf(error), causesOf(error), error);
    } catch {
      throw error;
    }
    if (recover) return recover(id);
    throw error;
  }
}

type Description = { name: string; message: string; code: number };
export type MessageReport = {
  message: string; details: ReportContext; frames: ReportFrame[]; bundleDebugId: string | null;
};
export type ExceptionReport = MessageReport & Description & {
  causes: ReportCause[]; request: ReportRequest | null;
};
type Filter<T> = (event: T, original: unknown) => T | null | Promise<T | null>;
type EventProcessor = Filter<MessageReport | ExceptionReport>;
type History = Scoped & BreadcrumbPolicy & { getBreadcrumbs?: () => Promise<ReportBreadcrumb[]> };
type Policy<T> = {
  beforeSend?: Filter<T>;
  beforeScreenshot?: (event: T, original: unknown) => boolean | Promise<boolean>;
};
type Exceptions = History & Policy<ExceptionReport> & {
  captureException(input: ExceptionReport): Promise<string>;
};
type Messages = History & Policy<MessageReport> & {
  captureMessage(event: MessageReport): Promise<string>;
  attachStacktrace?: boolean;
};

export function reportFields(values: Record<string, string | boolean | number>): ReportFields {
  const result: ReportFields = { strings: [], flags: [], numbers: [] };
  for (const [key, value] of Object.entries(values)) {
    if (typeof value === 'string') result.strings.push({ key, value });
    else if (typeof value === 'boolean') result.flags.push({ key, value });
    else if (typeof value === 'number' && Number.isFinite(value)) result.numbers.push({ key, value });
    else throw new Error('Expected a string, boolean or finite number');
  }
  return result;
}

type Breadcrumb = Pick<ReportBreadcrumb, 'category' | 'message'> & Partial<ReportBreadcrumb>;

function copyFields(fields: ReportFields) {
  return {
    strings: fields.strings.map(pair => ({ ...pair })),
    flags: fields.flags.map(pair => ({ ...pair })),
    numbers: fields.numbers.map(pair => ({ ...pair })),
  };
}

export function reportBreadcrumb(item: Breadcrumb): ReportBreadcrumb {
  return { kind: null, level: null, timestampMs: null, ...item, data: item.data ? copyFields(item.data) : null };
}

export type ReportDetails = Omit<Partial<ReportContext>, 'breadcrumbs' | 'user'> & {
  breadcrumbs?: Breadcrumb[];
  user?: Partial<ReportUser> | null;
};

type Attributes = Record<string, string | boolean | number>;
type Scoped = { scope?: ReturnType<typeof createScope> };
type ScopeData = {
  processors: EventProcessor[];
  user: Partial<ReportUser> | null;
  level: string | null;
  fingerprint: string[];
  tags: Map<string, string>;
  flags: Map<string, boolean>;
  contexts: Map<string, Attributes>;
  extras: Map<string, string | boolean | number>;
  attributes: Map<string, string | boolean | number>;
};

function copyUser(user: Partial<ReportUser> | null) {
  return user ? { ...user, data: (user.data ?? []).map(item => ({ ...item })) } : null;
}

// an action owns its scope. no ambient user is installed on the native sdk or the page.
function createScope(parent?: ScopeData) {
  // rethrowing one failure through several handlers should produce one event for this operation.
  const captures = new WeakMap<object, Promise<string>>();
  const data: ScopeData = parent ?? {
    processors: [], user: null, level: null, fingerprint: [],
    tags: new Map(), flags: new Map(), contexts: new Map(), extras: new Map(), attributes: new Map(),
  };
  return {
    captureOnce(original: object, send: () => Promise<string>) {
      const previous = captures.get(original);
      if (previous) return previous;
      const pending = send();
      captures.set(original, pending);
      return pending;
    },
    addEventProcessor(processor: EventProcessor) { data.processors.push(processor); },
    processors() { return data.processors.slice(); },
    setUser(user: Partial<ReportUser> | null) { data.user = copyUser(user); },
    setLevel(level: string | null) { data.level = level; },
    setFingerprint(parts: string[]) { data.fingerprint = [...parts]; },
    setTag(key: string, value: string) { data.tags.set(key, value); },
    setTags(tags: Record<string, string>) {
      for (const [key, value] of Object.entries(tags)) data.tags.set(key, value);
    },
    setFeatureFlag(key: string, value: boolean) { data.flags.set(key, value); },
    setExtra(key: string, value: string | boolean | number) { data.extras.set(key, value); },
    setExtras(values: Attributes) {
      for (const [key, value] of Object.entries(values)) data.extras.set(key, value);
    },
    setAttribute(key: string, value: string | boolean | number) { data.attributes.set(key, value); },
    setAttributes(values: Attributes) {
      for (const [key, value] of Object.entries(values)) data.attributes.set(key, value);
    },
    attributes(): Attributes { return Object.fromEntries(data.attributes); },
    setContext(name: string, values: Attributes | null) {
      if (values) data.contexts.set(name, Object.freeze({ ...values }));
      else data.contexts.delete(name);
    },
    snapshot(): ScopeData {
      return {
        processors: data.processors.slice(),
        user: copyUser(data.user), level: data.level, fingerprint: [...data.fingerprint],
        tags: new Map(data.tags), flags: new Map(data.flags),
        contexts: new Map(data.contexts), extras: new Map(data.extras), attributes: new Map(data.attributes),
      };
    },
  };
}

export function withScope<R extends object, T>(
  recorder: R, run: (scoped: R & { scope: ReturnType<typeof createScope> }) => T,
): T {
  return run({ ...recorder, scope: createScope((recorder as Scoped).scope?.snapshot()) });
}

export type LogReport = {
  level: 'trace' | 'debug' | 'info' | 'warn' | 'error' | 'fatal';
  message: string; attributes: Attributes;
};
export type MetricReport = {
  kind: 'count' | 'gauge' | 'distribution';
  name: string; value: number; unit?: string | null; attributes: Attributes;
};
type Reading<T> = Omit<T, 'attributes'> & { attributes?: Attributes; trace?: ReportTrace | null };
type Before<T> = (item: T) => T | null | Promise<T | null>;

export function formatLog(strings: TemplateStringsArray, ...values: (string | number | boolean)[]) {
  const parts = strings.map((text, index) => text ?? strings.raw.at(index) ?? '');
  const message = values.reduce<string>((body, value, index) => body + String(value) + parts.at(index + 1), parts[0]);
  const template = parts.map(part => part.replace(/%/g, '%%')).join('%s');
  return Object.freeze({ message, template, values: Object.freeze(values) });
}
type LogInput = Omit<LogReport, 'message'> & { message: string | ReturnType<typeof formatLog> };

// filters can edit the new item without changing the scope or redirecting the active trace.
export async function reportLog(
  recorder: Scoped & {
    log(input: { level: string; message: string; attributes: ReportFields; trace: ReportTrace | null }): Promise<void>;
    beforeSendLog?: Before<LogReport>;
  },
  { level, message, attributes, trace = null }: Reading<LogInput>,
): Promise<void> {
  try {
    const body = typeof message === 'string' ? message : message.message;
    const item = { level, message: body, attributes: { ...recorder.scope?.attributes(), ...attributes } };
    const approved = recorder.beforeSendLog ? await recorder.beforeSendLog(item) : item;
    if (!approved) return;
    const fields = new Map(Object.entries(approved.attributes).filter(([key]) => !key.startsWith('sentry.message.')));
    // replacing the rendered message must also remove every original parameter.
    if (typeof message !== 'string' && approved.message === body && message.values.length) {
      fields.set('sentry.message.template', message.template);
      message.values.forEach((value, index) => fields.set('sentry.message.parameter.' + index, value));
    }
    await recorder.log({
      level: approved.level, message: approved.message, attributes: reportFields(Object.fromEntries(fields)), trace,
    });
  } catch {}
}

export async function reportMetric(
  recorder: Scoped & {
    metric(input: {
      kind: string; name: string; value: number; unit: string | null; attributes: ReportFields; trace: ReportTrace | null;
    }): Promise<void>;
    beforeSendMetric?: Before<MetricReport>;
  },
  { kind, name, value, unit, attributes, trace = null }: Reading<MetricReport>,
): Promise<void> {
  try {
    const item = { kind, name, value, unit, attributes: { ...recorder.scope?.attributes(), ...attributes } };
    const approved = recorder.beforeSendMetric ? await recorder.beforeSendMetric(item) : item;
    if (approved) await recorder.metric({
      kind: approved.kind, name: approved.name, value: approved.value, unit: approved.unit ?? null,
      attributes: reportFields(approved.attributes), trace,
    });
  } catch {}
}

function applyScope(scope: ScopeData, event: ReportDetails): ReportDetails {
  const { tags, flags, extras } = scope;
  for (const { key, value } of event.tags ?? []) tags.set(key, value);
  for (const { key, value } of event.featureFlags ?? []) flags.set(key, value);
  const contexts = new Map<string, ReportFields>();
  for (const [name, values] of scope.contexts) contexts.set(name, reportFields(values));
  for (const item of event.contexts ?? []) contexts.set(item.name, item);
  if (event.extra) {
    for (const { key, value } of [...event.extra.strings, ...event.extra.flags, ...event.extra.numbers]) {
      extras.set(key, value);
    }
  }
  return {
    level: scope.level, fingerprint: scope.fingerprint, user: scope.user, ...event,
    tags: Array.from(tags, ([key, value]) => ({ key, value })),
    featureFlags: Array.from(flags, ([key, value]) => ({ key, value })),
    contexts: Array.from(contexts, ([name, fields]) => ({ name, ...fields })),
    extra: event.extra === null || !extras.size ? null : reportFields(Object.fromEntries(extras)),
  };
}

function context(recorder: Scoped & { beforeSend?: unknown; beforeScreenshot?: unknown }, supplied: ReportDetails = {}): ReportContext {
  const scope = recorder.scope?.snapshot();
  const details = scope ? applyScope(scope, supplied) : supplied;
  const user = copyUser(details.user ?? null);
  const breadcrumbs = (details.breadcrumbs ?? []).slice(-100).map(reportBreadcrumb);
  const result: ReportContext = {
    level: null, extra: null, tags: [], contexts: [], featureFlags: [], attachments: [], layout: null,
    fingerprint: [], trace: null, excludeScreen: false, ...details, breadcrumbs,
    user: user ? { id: null, username: null, email: null, ipAddress: null, ...user } : null,
  };
  if (!recorder.beforeSend && !recorder.beforeScreenshot && !scope?.processors.length) return result;
  // a filter can edit nested fields in place. never hand it the caller's buffers or a live trace.
  const { layout } = result;
  return {
    ...result,
    extra: result.extra ? copyFields(result.extra) : null,
    contexts: result.contexts.map(section => ({ name: section.name, ...copyFields(section) })),
    tags: result.tags.map(pair => ({ ...pair })),
    featureFlags: result.featureFlags.map(pair => ({ ...pair })),
    fingerprint: [...result.fingerprint],
    trace: result.trace ? { ...result.trace } : null,
    attachments: result.attachments.map(file => ({ ...file, data: new Uint8Array(file.data) })),
    layout: layout ? {
      ...layout, boxes: layout.boxes.map(box => ({ ...box })), hierarchy: new Uint8Array(layout.hierarchy),
    } : null,
  };
}

async function includeHistory(recorder: History, details: ReportContext) {
  // filter new steps once. the module only returns previously stored steps.
  if (recorder.beforeBreadcrumb) {
    const accepted: ReportBreadcrumb[] = [];
    for (const item of details.breadcrumbs) {
      const step = approvedStep(recorder, item);
      if (step) accepted.push(step);
    }
    details.breadcrumbs = accepted;
  }
  if (!recorder.getBreadcrumbs || details.breadcrumbs.length === 100) return;
  const recent = await recorder.getBreadcrumbs();
  details.breadcrumbs = [...recent, ...details.breadcrumbs].slice(-100);
}

async function processEvent(
  recorder: History, event: MessageReport | ExceptionReport, original?: unknown,
): Promise<MessageReport | ExceptionReport> {
  // freeze the chain before the first await. registration during a capture affects later calls.
  const processors = recorder.scope?.processors() ?? [];
  let exclude = event.details.excludeScreen;
  await includeHistory(recorder, event.details);
  for (const processor of processors) {
    const next = await processor(event, original);
    if (!next) throw new Error('Report filtered');
    exclude = exclude || next.details.excludeScreen;
    event = next;
  }
  return exclude ? { ...event, details: { ...event.details, excludeScreen: true, layout: null } } : event;
}

// a failed screen check still allows the error itself. never enable a disabled sdk option.
async function approve<T extends MessageReport>(policy: Policy<T>, event: T, original?: unknown): Promise<T> {
  let exclude = event.details.excludeScreen;
  if (!exclude && policy.beforeScreenshot) {
    try { exclude = await policy.beforeScreenshot(event, original) !== true; }
    catch { exclude = true; }
  }
  const approved = policy.beforeSend ? await policy.beforeSend(event, original) : event;
  if (!approved) throw new Error('Report filtered');
  if (!exclude && !approved.details.excludeScreen) return approved;
  return { ...approved, details: { ...approved.details, excludeScreen: true, layout: null } };
}

// keep the original thrown value inside the app. only the approved report crosses the module boundary.
function captureFailure(recorder: Exceptions, event: ExceptionReport, original?: unknown): Promise<string> {
  async function send() {
    const prepared = await processEvent(recorder, event, original);
    if (!('name' in prepared)) throw new Error('Expected an exception');
    return recorder.captureException(await approve(recorder, prepared, original));
  }
  if (recorder.scope && original !== null && (typeof original === 'object' || typeof original === 'function')) {
    return recorder.scope.captureOnce(original, send);
  }
  return send();
}

export async function reportException(
  recorder: Exceptions, original: unknown,
  options: { error?: Description; details?: ReportDetails } = {},
): Promise<string> {
  const { name, message, code } = options.error ?? { name: errorType(original), message: 'Handled application error', code: 0 };
  return captureFailure(recorder, {
    name, message, code, frames: framesOf(original), causes: causesOf(original), bundleDebugId, request: null,
    details: context(recorder, options.details),
  }, original);
}

// a settled contract request has a code but no javascript exception or stack.
export async function reportContractFailure(
  recorder: Exceptions,
  failure: { kind: 'resource' | 'mutation' | 'collection' | 'write'; subject: string; code: string },
  details?: ReportDetails,
): Promise<string> {
  const { kind, subject, code: raw } = failure;
  if (!['resource', 'mutation', 'collection', 'write'].includes(kind) ||
      typeof subject !== 'string' || !/^[A-Za-z_][A-Za-z_0-9]{0,127}$/.test(subject)) {
    throw new Error('Expected a Contract request name');
  }
  // a source can put arbitrary text in its domain code. keep only the infrastructure vocabulary.
  const known = ['offline', 'timeout', 'refused', 'shape', 'storage', 'error'];
  const code = known.includes(raw) ? raw : 'domain';
  return captureFailure(recorder, {
    name: 'ContractFailure', message: kind + ' ' + subject + ' failed (' + code + ')',
    code: 0, request: null, frames: [], causes: [], bundleDebugId: null,
    details: context(recorder, {
      fingerprint: ['exact.contract', kind, subject, code], ...details,
      tags: [...(details?.tags ?? []), { key: 'exact.failure', value: code }],
      contexts: [...(details?.contexts ?? []), { name: 'contract', ...reportFields({ kind, subject, code }) }],
    }),
  });
}

async function captureNote(recorder: Messages, event: MessageReport): Promise<string> {
  const prepared = await processEvent(recorder, event);
  if ('name' in prepared) throw new Error('Expected a message');
  return recorder.captureMessage(await approve(recorder, prepared));
}

export function reportMessage(recorder: Messages, message: string, details?: ReportDetails): Promise<string> {
  // keep this synchronous so ibex and the browser both add just this one frame.
  const frames = recorder.attachStacktrace ? callerFrames(new Error()) : [];
  return captureNote(recorder, {
    message, details: context(recorder, details), frames, bundleDebugId: frames.length ? bundleDebugId : null,
  });
}

export function reportAction<T>(
  recorder: Tracing & Exceptions & Steps,
  action: Span & { error?: Description; details?: ReportDetails; attributes?: ReportFields },
  run: (trace: ReportTrace | null) => T | Promise<T>,
  recover?: (eventId: string, trace: ReportTrace | null) => T | Promise<T>,
): Promise<T> {
  const { name, operation, details } = action;
  return withTrace(recorder, action, (trace, result) => withErrorReporting<T>(
    async () => {
      result.attributes = action.attributes ?? null;
      const value = await run(trace);
      if (recorder.addBreadcrumb) await recordBreadcrumb(recorder, { category: operation, message: name });
      return value;
    },
    (locations, causes, original) => {
      result.status = 'internal_error';
      const failure = action.error ?? { name: 'ActionError', message: name, code: 0 };
      return captureFailure(recorder, {
        ...failure, frames: locations, causes, bundleDebugId, request: null,
        details: context(recorder, {
          ...details, trace,
          breadcrumbs: [...(details?.breadcrumbs ?? []), { category: 'ui.action', message: name }],
        }),
      }, original);
    },
    recover ? id => recover(id, trace) : undefined,
  ));
}

// pass the metadata of the update that actually launched. a downloaded update can still be pending.
export type RunningUpdate = {
  updateId: string | null;
  channel: string | null;
  runtimeVersion: string | null;
  isEmbeddedLaunch: boolean;
  isEmergencyLaunch: boolean;
  isUsingEmbeddedAssets: boolean;
  launchDuration?: number;
  checkAutomatically?: string;
  createdAt?: string;
  groupId?: string;
  owner?: string;
  slug?: string;
};

export function withExpoUpdate(deployment: ReportDeployment, update: RunningUpdate): ReportDeployment {
  const flags = [
    { key: 'is_enabled', value: true },
    { key: 'is_embedded_launch', value: update.isEmbeddedLaunch },
    { key: 'is_emergency_launch', value: update.isEmergencyLaunch },
    { key: 'is_using_embedded_assets', value: update.isUsingEmbeddedAssets },
  ];
  const strings: ReportTag[] = [];
  const tags = deployment.tags.slice();
  const numbers: ReportNumber[] = [];
  function identify(key: string, raw: string | null) {
    if (!raw) return;
    const value = raw.toLowerCase();
    strings.push({ key, value });
    tags.push({ key: 'expo.updates.' + key, value });
  }
  identify('update_id', update.updateId);
  identify('runtime_version', update.runtimeVersion);
  identify('channel', update.channel);
  if (update.checkAutomatically) {
    strings.push({ key: 'check_automatically', value: update.checkAutomatically.toLowerCase() });
  }
  if (update.createdAt) strings.push({ key: 'created_at', value: update.createdAt });
  const duration = update.launchDuration;
  if (duration !== undefined && Number.isFinite(duration) && duration >= 0) {
    numbers.push({ key: 'launch_duration', value: duration });
  }

  if (update.updateId) tags.push({ key: 'expo-update-id', value: update.updateId });
  tags.push({ key: 'expo-is-embedded-update', value: String(update.isEmbeddedLaunch) });
  if (update.isEmergencyLaunch) tags.push({ key: 'expo.updates.emergency_launch', value: 'true' });
  const { groupId, owner, slug } = update;
  const segment = /^[a-zA-Z0-9_-]+$/;
  if (!update.isEmbeddedLaunch && groupId && segment.test(groupId)) {
    tags.push({ key: 'expo-update-group-id', value: groupId });
    if (owner && slug && segment.test(owner) && segment.test(slug)) {
      tags.push({
        key: 'expo-update-debug-url',
        value: `https://expo.dev/accounts/${owner}/projects/${slug}/updates/${groupId}`,
      });
    }
  }
  const contexts = deployment.contexts.concat([{ name: 'ota_updates', strings, flags, numbers }]);
  return { ...deployment, tags, contexts };
}
