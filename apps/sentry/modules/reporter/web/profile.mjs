import { createEnvelope, uuid4 } from './sdk.generated.mjs';

// a self-profile can include unrelated scripts. retain only samples executing this app asset.
// stop unwinding at the first foreign frame and intern surviving frames and stacks again.
export function appSamples(raw, resource, file, timeOrigin) {
  const frames = [], stacks = [], samples = [];
  const byFrame = new Map(), byStack = new Map();
  for (const { stackId, timestamp } of raw.samples) {
    if (stackId == null || !Number.isFinite(timestamp)) continue;
    if (!byStack.has(stackId)) {
      const stack = [];
      for (let node = raw.stacks[stackId]; node && stack.length < 64; node = raw.stacks[node.parentId]) {
        const frame = raw.frames[node.frameId];
        if (raw.resources[frame?.resourceId] !== resource) break;
        if (!byFrame.has(node.frameId)) {
          byFrame.set(node.frameId, frames.length);
          frames.push({
            function: /^[\w.$<>-]{1,128}$/.test(frame.name) ? frame.name : '<anonymous>',
            abs_path: file, lineno: frame.line, colno: frame.column,
          });
        }
        stack.push(byFrame.get(node.frameId));
      }
      byStack.set(stackId, stack.length ? stacks.push(stack) - 1 : null);
    }
    const index = byStack.get(stackId);
    if (index != null) samples.push({ stack_id: index, thread_id: '0', timestamp: (timeOrigin + timestamp) / 1000 });
  }
  return { frames, stacks, samples, thread_metadata: { 0: { name: 'main' } } };
}

// the default browser integration sets the global profile context. one reporter owns this recording.
export function webProfiler(client, options, platform = globalThis) {
  if (!options || !options.sampleRate || typeof platform.Profiler !== 'function' || Math.random() >= options.sampleRate) return;
  const { asset, bundleDebugId, manual } = options;
  if (!/^app\.[0-9a-f]{12}\.mjs$/.test(asset)) return;
  const resource = platform.location.origin + '/assets/' + asset;
  const file = 'app:///' + asset;
  const id = uuid4();
  const roots = new Map();
  let recorder, timer;
  let disabled = false;

  async function collect() {
    clearTimeout(timer);
    const previous = recorder;
    recorder = undefined;
    if (!previous) return;
    try {
      const profile = appSamples(await previous.stop(), resource, file, performance.timeOrigin);
      if (!profile.samples.length) return;
      const { release, environment } = client.getOptions();
      const { name, version } = client.getSdkMetadata().sdk;
      const images = bundleDebugId ? [{ type: 'sourcemap', code_file: file, debug_id: bundleDebugId }] : [];
      const chunk = {
        chunk_id: uuid4(), profiler_id: id, version: '2', platform: 'javascript',
        client_sdk: { name, version }, environment, release: release ?? '', debug_meta: { images }, profile,
      };
      const header = { event_id: uuid4(), sent_at: new Date().toISOString() };
      const item = { type: 'profile_chunk', platform: 'javascript' };
      client.sendEnvelope(createEnvelope(header, [[item, chunk]])).catch(() => {});
    } catch {
      // browser policy, teardown and transport errors must not fail the app action.
    }
  }

  function start() {
    try {
      recorder = new platform.Profiler({ sampleInterval: 10, maxBufferSize: 3000 });
      timer = setTimeout(() => {
        void collect();
        if (manual || roots.size) start();
      }, 30_000);
    } catch {
      disabled = true;
    }
  }

  function end(spanId) {
    if (!roots.has(spanId)) return;
    clearTimeout(roots.get(spanId));
    roots.delete(spanId);
    if (!roots.size) return collect();
  }

  return {
    async control(running) {
      if (!manual || disabled) return false;
      if (running) {
        if (!recorder) start();
        return !!recorder;
      }
      if (!recorder) return false;
      await collect();
      return true;
    },
    begin(spanId, sampled = true) {
      if (disabled) return;
      if (manual) return recorder ? id : undefined;
      if (!sampled) return;
      if (!recorder) start();
      if (!recorder) return;
      roots.set(spanId, setTimeout(() => end(spanId), 300_000));
      return id;
    },
    end,
    close() {
      disabled = true;
      for (const timeout of roots.values()) clearTimeout(timeout);
      roots.clear();
      return collect();
    },
  };
}
