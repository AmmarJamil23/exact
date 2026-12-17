import { expect, test } from 'bun:test';
import { parseEnvelope } from '@sentry/core';
import { createHash } from 'node:crypto';
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { contractLocation, createBuildId, nativeSymbols, stageNative, stageWeb, webSymbols } from '../symbols.mjs';
import { profileEnvelopes } from '../ibex-profile.mjs';

function fixture(run) {
  const directory = mkdtempSync(join(tmpdir(), 'reporter-symbols-'));
  const bytecode = join(directory, 'installed.ibc');
  const idFile = join(directory, 'build-id.ts');
  const id = createBuildId(idFile);
  const bundle = "export const id = '" + id + "';\n";
  const map = JSON.stringify({ version: 3, sources: ['app.ts'], names: [], mappings: 'AAAA' });
  const hash = text => createHash('sha256').update(text).digest('hex');
  try {
    writeFileSync(bytecode, 'IBC0-example');
    writeFileSync(join(directory, 'app.bundle.json'), JSON.stringify({
      bundle_sha256: hash(bundle), bytecode_sha256: hash('IBC0-example'), source_map_sha256: hash(map),
    }));
    writeFileSync(join(directory, 'app.bundle.mjs'), bundle);
    writeFileSync(join(directory, 'app.bundle.mjs.map'), map);
    run({ directory, bytecode, bundle, map, idFile, id });
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

test('a contract lookup verifies the plan, the authored file and the kind of declaration', () => {
  fixture(({ directory }) => {
    const source = join(directory, 'app.contract');
    const plan = join(directory, 'installed.plan');
    const map = join(directory, 'app.plan.map.json');
    const hash = text => createHash('sha256').update(text).digest('hex');
    const text = 'component App:\r\n  resource price = fetchPrice() as shape int\r\n  state count = 1\r\n';
    const file = '/build/private/app.contract';
    const location = { file, line: 2, col: 3, component: 'App' };
    writeFileSync(source, text);
    writeFileSync(plan, 'plan');
    writeFileSync(map, JSON.stringify({
      digest: hash('plan'), sources: [{ file, sha256: hash(text) }],
      slots: { count: { ...location, line: 3 } }, resources: { price: location, other: location },
    }));
    const find = (kind, name) => contractLocation(map, plan, source, kind, name);
    expect(find('resource', 'price')).toEqual({ filename: 'app.contract', component: 'App', lineno: 2, colno: 3 });
    expect(() => find('resource', 'other')).toThrow(/declare/);
    expect(() => find('mutation', 'count')).toThrow(/declare/);
    expect(() => find('mutation', 'constructor')).toThrow(/mapped/);
    expect(() => find('write', 'price')).toThrow(/mapped/);
    writeFileSync(source, text + '\n');
    expect(() => find('resource', 'price')).toThrow(/match/);
    writeFileSync(source, text);
    writeFileSync(plan, 'other');
    expect(() => find('resource', 'price')).toThrow(/match/);
  });
});

test('staging keeps line offsets and refuses to reuse an unrelated identifier', () => {
  fixture(({ directory, bytecode, bundle, map, idFile, id }) => {
    const out = join(directory, 'upload');
    const wrong = join(directory, 'other.ts');
    expect(() => createBuildId(idFile)).toThrow();
    createBuildId(wrong);
    expect(() => stageNative(wrong, directory, bytecode, out)).toThrow(/identifier/);
    expect(existsSync(out)).toBe(false);
    stageNative(idFile, directory, bytecode, out);
    expect(readdirSync(out).sort()).toEqual(['app.bundle.mjs', 'app.bundle.mjs.map']);
    const staged = readFileSync(join(out, 'app.bundle.mjs'), 'utf8');
    expect(staged.startsWith(bundle)).toBe(true);
    expect(staged).toContain('//# debugId=' + id);
    const linked = JSON.parse(readFileSync(join(out, 'app.bundle.mjs.map'), 'utf8'));
    expect(linked).toEqual({ ...JSON.parse(map), debug_id: id, file: 'app.bundle.mjs' });
    expect(() => stageNative(idFile, directory, bytecode, out)).toThrow();
    expect(readFileSync(join(directory, 'app.bundle.mjs'), 'utf8')).toBe(bundle);
  });
});

test('web staging accepts only the published asset named and hashed in the build record', () => {
  fixture(({ directory, idFile, id, bundle, map }) => {
    const report = join(directory, 'web.json');
    const sha256 = createHash('sha256').update(bundle).digest('hex');
    const name = 'app.' + sha256.slice(0, 12) + '.mjs';
    const file = join(directory, name);
    const out = join(directory, 'upload');
    const record = { sha256, map: JSON.parse(map) };
    const save = () => writeFileSync(report, JSON.stringify({
      result: { app_source_maps: { ['assets/' + name]: record } },
    }));
    save();
    expect(() => webSymbols(report, 'app.000000000000.mjs')).toThrow(/matching/);
    writeFileSync(file, bundle + ' ');
    expect(() => stageWeb(idFile, report, file, out)).toThrow(/does not match/);
    writeFileSync(file, bundle);
    record.map.sourcesContent = ['private'];
    save();
    expect(() => stageWeb(idFile, report, file, out)).toThrow(/source text/);
    expect(existsSync(out)).toBe(false);
    delete record.map.sourcesContent;
    save();
    expect(webSymbols(report, file)).toEqual({ bundle, map: record.map });
    stageWeb(idFile, report, file, out);
    expect(readdirSync(out).sort()).toEqual([name, name + '.map']);
    expect(JSON.parse(readFileSync(join(out, name + '.map'), 'utf8')).debug_id).toBe(id);
    expect(readFileSync(file, 'utf8')).toBe(bundle);
  });
});

test('native symbols require the matching bundle, bytecode and map', () => {
  fixture(({ directory, bytecode, bundle, map }) => {
    expect(nativeSymbols(directory, bytecode)).toEqual({ bundle, map: JSON.parse(map) });
    for (const [path, original] of [
      [bytecode, 'IBC0-example'],
      [join(directory, 'app.bundle.mjs'), bundle],
      [join(directory, 'app.bundle.mjs.map'), map],
    ]) {
      writeFileSync(path, original + ' ');
      expect(() => nativeSymbols(directory, bytecode)).toThrow(/does not match/);
      writeFileSync(path, original);
    }
  });
});

test('a local ibex profile and transaction share one recording and reject a mismatched build', () => {
  fixture(({ directory, bytecode, map }) => {
    const raw = {
      exact: {
        source: 'checkout', started_us: 1_740_000_000_000_000,
        bytecode_sha256: createHash('sha256').update(readFileSync(bytecode)).digest('hex'),
      },
      startTime: 0, endTime: 2000, samples: [2, 2], timeDeltas: [0, 1000],
      nodes: [
        { id: 1, callFrame: { url: '' }, children: [2] },
        { id: 2, callFrame: { functionName: 'apply', lineNumber: 0, columnNumber: 0, url: 'app.bundle.mjs' } },
      ],
    };
    writeFileSync(join(directory, 'app.ibc'), readFileSync(bytecode));
    const pair = profileEnvelopes(raw, directory);
    expect(pair.error).toBeUndefined();
    const [[header, chunk]] = parseEnvelope(pair.profile)[1];
    const [[meta, trace]] = parseEnvelope(pair.transaction)[1];
    expect(header).toMatchObject({ type: 'profile_chunk', platform: 'javascript' });
    expect(meta.type).toBe('transaction');
    expect(chunk.profiler_id).toBe(trace.contexts.profile.profiler_id);
    expect(chunk.version).toBe('2');
    expect(chunk.release).toBe(trace.release);
    expect(trace.environment).toBe('development');
    expect(trace.transaction).toBe('checkout');
    expect(trace.contexts.trace.status).toBe('ok');
    expect(trace.start_timestamp).toBe(1740000000);
    expect(trace.timestamp).toBe(1740000000.002);
    expect(chunk.profile.frames[0].filename).toBe(JSON.parse(map).sources[0]);
    for (const sample of chunk.profile.samples) {
      expect(sample.thread_id).toBe(trace.contexts.trace.data['thread.id']);
      expect(sample.timestamp).toBeGreaterThanOrEqual(trace.start_timestamp);
      expect(sample.timestamp).toBeLessThan(trace.timestamp);
    }
    raw.exact.failed = true;
    expect(profileEnvelopes(raw, directory).error).toBeUndefined();
    raw.exact.throw_frames = ['thrower', 'caller'].map(functionName => ({
      functionName, url: 'app.bundle.mjs', lineNumber: 0, columnNumber: 0,
    }));
    const failed = profileEnvelopes(raw, directory);
    const failure = parseEnvelope(failed.transaction)[1][0][1];
    expect(failure.contexts.trace.status).toBe('internal_error');
    expect(failure.contexts.profile.profiler_id).toBe(parseEnvelope(failed.profile)[1][0][1].profiler_id);
    const [[item, event]] = parseEnvelope(failed.error)[1];
    expect(item.type).toBe('event');
    expect(event.event_id).not.toBe(failure.event_id);
    expect(event.contexts).toEqual(failure.contexts);
    expect(event.exception.values[0].mechanism.handled).toBe(false);
    expect(event.exception.values[0].stacktrace.frames.map(f => f.function)).toEqual(['caller', 'thrower']);
    raw.exact.throw_frames = [];
    const stackless = parseEnvelope(profileEnvelopes(raw, directory).error)[1][0][1];
    expect(stackless.exception.values[0].stacktrace).toBeUndefined();
    for (const invalid of [null, [{ url: '/private/path' }], Array(17).fill(raw.nodes[1].callFrame)]) {
      raw.exact.throw_frames = invalid;
      expect(() => profileEnvelopes(raw, directory)).toThrow(/recording/);
    }
    raw.exact.throw_frames = [];
    raw.exact.failed = false;
    expect(() => profileEnvelopes(raw, directory)).toThrow(/recording/);
    delete raw.exact.throw_frames;
    raw.exact.failed = 'private detail';
    expect(() => profileEnvelopes(raw, directory)).toThrow(/recording/);
    delete raw.exact.failed;
    raw.exact.bytecode_sha256 = 'a'.repeat(64);
    expect(() => profileEnvelopes(raw, directory)).toThrow(/different build/);
  });
});
