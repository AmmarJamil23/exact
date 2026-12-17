import { expect, test } from 'bun:test';
import { randomUUID } from 'node:crypto';
import { appSamples, webProfiler } from '../modules/reporter/web/profile.mjs';

const asset = 'app.1a2b3c4d5e6f.mjs';
const origin = 'https://shop.test';
const resource = origin + '/assets/' + asset;
const file = 'app:///' + asset;
const options = { asset, bundleDebugId: randomUUID(), sampleRate: 1 };
const raw = {
  resources: [resource, resource + '?private', 'https://other.test/assets/' + asset],
  frames: [
    { name: 'pay', resourceId: 0, line: 2, column: 14 },
    { name: 'private', resourceId: 1 },
    { name: 'other', resourceId: 2 },
    { name: 'private name', resourceId: 0 },
  ],
  stacks: [
    { frameId: 2 }, { frameId: 1, parentId: 0 }, { frameId: 0, parentId: 1 }, { frameId: 3, parentId: 2 },
  ],
  samples: [undefined, 0, 1, 2, 3, 2].map((stackId, timestamp) => ({ stackId, timestamp })),
};

test('profiling removes foreign samples and stops at the boundary of the running app', () => {
  const profile = appSamples(raw, resource, file, 1000);
  expect(profile.frames).toEqual([
    { function: 'pay', abs_path: file, lineno: 2, colno: 14 },
    { function: '<anonymous>', abs_path: file },
  ]);
  expect(profile.stacks).toEqual([[0], [1, 0]]);
  expect(profile.samples).toEqual([
    { stack_id: 0, thread_id: '0', timestamp: 1.003 },
    { stack_id: 1, thread_id: '0', timestamp: 1.004 },
    { stack_id: 0, thread_id: '0', timestamp: 1.005 },
  ]);
  expect(JSON.stringify(profile)).not.toMatch(/https|private|other/);
});

test('overlapping root spans share one recording until the last span ends', async () => {
  let started = 0;
  const chunks = [];
  const client = {
    getOptions: () => ({ release: 'checkout@1', environment: 'test' }),
    getSdkMetadata: () => ({ sdk: { name: 'sentry.javascript.browser', version: '11' } }),
    async sendEnvelope([, items]) { chunks.push(...items); },
  };
  const profiler = webProfiler(client, options, {
    location: { origin },
    Profiler: class {
      constructor() { started++; }
      async stop() { return raw; }
    },
  });
  try {
    expect(await profiler.control(true)).toBe(false);
    expect(profiler.begin('unsampled', false)).toBeUndefined();
    const id = profiler.begin('first');
    expect(profiler.begin('second')).toBe(id);
    await profiler.end('first');
    expect(started).toBe(1);
    expect(chunks).toHaveLength(0);
    await profiler.end('second');
    expect(chunks).toHaveLength(1);
    expect(chunks[0][0].type).toBe('profile_chunk');
    expect(chunks[0][1]).toMatchObject({
      profiler_id: id, platform: 'javascript', version: '2', release: 'checkout@1',
      debug_meta: { images: [{ type: 'sourcemap', code_file: file, debug_id: options.bundleDebugId }] },
    });
    expect(profiler.begin('next')).toBe(id);
    expect(started).toBe(2);
  } finally {
    await profiler.close();
  }
  expect(chunks).toHaveLength(2);
});

test('manual profiling can cover multiple actions with no sampled spans', async () => {
  const chunks = [];
  let started = 0;
  const profiler = webProfiler({
    getOptions: () => ({ environment: 'test' }),
    getSdkMetadata: () => ({ sdk: { name: 'browser', version: '11' } }),
    async sendEnvelope([, items]) { chunks.push(...items); },
  }, { ...options, manual: true }, {
    location: { origin },
    Profiler: class {
      constructor() { started++; }
      async stop() { return raw; }
    },
  });
  try {
    expect(profiler.begin('sampled')).toBeUndefined();
    expect(await profiler.control(false)).toBe(false);
    expect(await profiler.control(true)).toBe(true);
    expect(await profiler.control(true)).toBe(true);
    const id = profiler.begin('first', false);
    expect(id).toBeTruthy();
    await profiler.end('first');
    expect(profiler.begin('second', false)).toBe(id);
    await profiler.end('second');
    expect(started).toBe(1);
    expect(chunks).toHaveLength(0);
    expect(await profiler.control(false)).toBe(true);
    expect(await profiler.control(false)).toBe(false);
    expect(chunks[0][1].profiler_id).toBe(id);
    expect(profiler.begin('later')).toBeUndefined();
    expect(await profiler.control(true)).toBe(true);
  } finally {
    await profiler.close();
  }
  expect(chunks).toHaveLength(2);
  expect(await profiler.control(true)).toBe(false);
});

test('disabled, unsupported and refused profilers never claim a profile id', async () => {
  let attempts = 0;
  const platform = {
    location: { origin },
    Profiler: class { constructor() { attempts++; throw new Error('policy'); } },
  };
  expect(webProfiler({}, null, platform)).toBeUndefined();
  expect(webProfiler({}, options, {})).toBeUndefined();
  expect(webProfiler({}, { ...options, sampleRate: 0 }, platform)).toBeUndefined();
  expect(webProfiler({}, { ...options, asset: '../elsewhere.mjs' }, platform)).toBeUndefined();
  const profiler = webProfiler({}, options, platform);
  expect(profiler.begin('first')).toBeUndefined();
  expect(profiler.begin('next')).toBeUndefined();
  await profiler.close();
  expect(attempts).toBe(1);
});
