import { createEnvelope, createEventEnvelope, SDK_VERSION, serializeEnvelope, uuid4 } from '@sentry/core';
import { mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { SourceMap } from 'node:module';
import { basename, join } from 'node:path';
import { nativeSymbols } from './symbols.mjs';

function check(valid) {
  if (!valid) throw new Error('Invalid Ibex recording. Record the call again with profile_call.');
}

// the vm emits a call tree with one-based ids and zero-based bundle positions.
// resolve only this app's code. never export runtime labels, raw urls or source directories.
function location(frame, map) {
  if (frame.url === '[native]') return { function: '<native>', in_app: false };
  if (frame.url !== 'app.bundle.mjs') return;
  const { lineNumber: line, columnNumber: column, functionName: name } = frame;
  if (!Number.isInteger(line) || line < 0 || !Number.isInteger(column) || column < 0) return;
  const entry = map.findEntry(line, column);
  if (!entry?.originalSource || entry.generatedLine !== line) return;
  const file = basename(entry.originalSource);
  if (!/^[\w$.-]{1,128}\.[cm]?[jt]sx?$/.test(file)) return;
  return {
    function: typeof name === 'string' && /^[\w.$<>-]{1,128}$/.test(name) ? name : '<anonymous>',
    filename: file, lineno: entry.originalLine + 1, colno: entry.originalColumn + 1,
    in_app: !entry.originalSource.startsWith('node_modules/'),
  };
}

export function ibexSamples(raw, map) {
  const { nodes, samples: ids, timeDeltas, endTime, startTime, exact } = raw;
  check(Array.isArray(nodes) && nodes.length <= 8192 && Array.isArray(ids) && ids.length <= 8192);
  check(Array.isArray(timeDeltas) && timeDeltas.length === ids.length && startTime === 0);
  check(Number.isSafeInteger(endTime) && endTime > 0 && endTime <= 30_000_000);
  check(Number.isSafeInteger(exact?.started_us) && exact.started_us > 0);
  const parents = [], locations = [];
  for (const [i, { id, callFrame, children = [] }] of nodes.entries()) {
    check(id === i + 1 && (id === 1 || parents[id]) && callFrame && Array.isArray(children));
    for (const child of children) {
      check(Number.isInteger(child) && child > id && child <= nodes.length && !parents[child]);
      parents[child] = id;
    }
    locations[id] = location(callFrame, map);
  }

  const frames = [], stacks = [], samples = [];
  const byFrame = new Map(), byStack = new Map(), byNode = new Map();
  function intern(items, table, value) {
    const key = JSON.stringify(value);
    if (!table.has(key)) table.set(key, items.push(value) - 1);
    return table.get(key);
  }
  let elapsed = 0;
  for (const [i, node] of ids.entries()) {
    const delta = timeDeltas[i];
    check(Number.isInteger(node) && node > 0 && node <= nodes.length);
    check(Number.isSafeInteger(delta) && (i === 0 ? delta === 0 : delta > 0));
    elapsed += delta;
    check(elapsed < endTime);
    if (!byNode.has(node)) {
      const stack = [];
      for (let p = node; p && stack.length < 64; p = parents[p]) {
        if (locations[p]) stack.push(locations[p]);
      }
      const index = stack.some(f => f.filename)
        ? intern(stacks, byStack, stack.map(frame => intern(frames, byFrame, frame)))
        : null;
      byNode.set(node, index);
    }
    const index = byNode.get(node);
    if (index != null) samples.push({ stack_id: index, thread_id: '0', timestamp: (exact.started_us + elapsed) / 1e6 });
  }
  if (!samples.length) throw new Error('No mapped JavaScript samples. Try a longer app call.');
  return { frames, stacks, samples, thread_metadata: { 0: { name: 'Ibex' } } };
}

export function profileEnvelopes(raw, directory) {
  const { source, bytecode_sha256: digest, started_us: start, failed = false } = raw.exact ?? {};
  check(typeof failed === 'boolean');
  check(typeof source === 'string' && /^[a-zA-Z_$][\w$]{0,127}$/.test(source));
  check(typeof digest === 'string' && /^[0-9a-f]{64}$/.test(digest));
  const { map } = nativeSymbols(directory, join(directory, 'app.ibc'), digest);
  const locations = new SourceMap(map);
  const profile = ibexSamples(raw, locations);
  const profiler_id = uuid4();
  const shared = { platform: 'javascript', release: 'ibex@' + digest, environment: 'development' };
  const chunk = {
    ...shared, version: '2', chunk_id: uuid4(), profiler_id, profile,
    client_sdk: { name: 'sentry.javascript.core', version: SDK_VERSION },
  };
  const recording = createEnvelope({ event_id: uuid4(), sent_at: new Date().toISOString() }, [
    [{ type: 'profile_chunk', platform: shared.platform }, chunk],
  ]);
  // the timeline counts only work recorded in this local run. give it a separate trace.
  const call = {
    ...shared, transaction: source, timestamp: (start + raw.endTime) / 1e6,
    contexts: {
      profile: { profiler_id },
      trace: {
        trace_id: uuid4(), span_id: uuid4().slice(0, 16), op: 'function',
        status: failed ? 'internal_error' : 'ok',
        data: { 'thread.id': '0', 'thread.name': 'Ibex' },
      },
    },
  };
  const transaction = createEventEnvelope({
    ...call, type: 'transaction', event_id: uuid4(), start_timestamp: start / 1e6, spans: [],
  });
  const output = { profile: serializeEnvelope(recording), transaction: serializeEnvelope(transaction) };
  // only the vm can identify a throw. the last sample can be a finally block or another callback.
  const sites = raw.exact.throw_frames;
  if (sites !== undefined) {
    check(failed && Array.isArray(sites) && sites.length <= 16);
    const frames = sites.map(site => {
      check(site?.url === 'app.bundle.mjs');
      return location(site, locations);
    }).filter(Boolean).reverse();
    const exception = {
      type: 'IbexError', value: 'Uncaught exception in ' + source,
      mechanism: { type: 'auto.ibex', handled: false },
    };
    if (frames.length) exception.stacktrace = { frames };
    output.error = serializeEnvelope(createEventEnvelope({
      ...call, event_id: uuid4(), level: 'error', exception: { values: [exception] },
    }));
  }
  return output;
}

if (import.meta.main) {
  const [directory, file, out, ...extra] = process.argv.slice(2);
  if (!out || extra.length) throw new Error('Usage: bun ibex-profile.mjs <symbols> <call.cpuprofile> <new directory>');
  check(statSync(file).size <= 8 * 1024 * 1024);
  const envelopes = profileEnvelopes(JSON.parse(readFileSync(file, 'utf8')), directory);
  mkdirSync(out, { mode: 0o700 });
  for (const [key, value] of Object.entries(envelopes)) {
    writeFileSync(join(out, key + '.envelope'), value, { flag: 'wx', mode: 0o600 });
  }
}
