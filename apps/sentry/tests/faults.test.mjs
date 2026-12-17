import { expect, test } from 'bun:test';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { parseEnvelope } from '@sentry/core';
import { exportFault } from '../faults.mjs';

function fixture(run) {
  const directory = mkdtempSync(join(tmpdir(), 'exact-fault-'));
  const record = join(directory, 'fault.json');
  const symbols = join(directory, 'symbols.json');
  const digest = { bundle_digest: 'test-bundle', binary_digest: 'test-binary' };
  const identity = { ...digest, release_id: 'store@1.2', platform: 'ios', target_arch: 'arm64' };
  const site = { file: '/private/code/app.contract', symbol: 'submit', line: 22, column: 3 };
  try {
    writeFileSync(symbols, JSON.stringify({
      ...digest, plan_sites: { 1: site },
      ibex_offsets: {
        '2:30': { ...site, file: 'C:\\private\\app.ts', line: 42, symbol: 'pay' },
        '2:15': { ...site, file: 'private/report.ts', symbol: 'do not share this' },
      },
      rust_files: { 3: '/private/src/lib.rs' }, game_sites: { 5: { ...site, file: 'game.rs' } },
    }));
    run((fault, patch = {}) => {
      writeFileSync(record, JSON.stringify({
        identity: { ...identity, ...patch }, timestamp_ms: 1700000000123, fault,
      }));
      const envelope = exportFault(record, symbols);
      expect(envelope).not.toMatch(/private|do not share|test-binary|test-bundle|manifest_sha256/);
      const [meta, [[item, event]]] = parseEnvelope(envelope);
      expect(item.type).toBe('event');
      expect(event).toMatchObject({
        event_id: meta.event_id, timestamp: 1700000000.123, release: 'store@1.2',
        tags: { 'exact.fault': fault.kind, 'exact.platform': 'ios', 'exact.arch': 'arm64' },
      });
      return event;
    });
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

test('offline export uses digest-matched locations and supplies the throwing frame last', () => {
  fixture(capture => {
    const plan = capture({ kind: 'contract-plan-site', site_id: 1, refusal_code: 'E_EXPIRED' });
    expect(plan.exception.values[0]).toMatchObject({
      type: 'ContractRefusal', value: 'E_EXPIRED',
      stacktrace: { frames: [{ filename: 'app.contract', lineno: 22, colno: 3, function: 'submit' }] },
    });
    const js = capture({
      kind: 'ibex-bytecode', module_id: 2, bytecode_offsets: [30, 15], error_code: 'TypeError',
    });
    const frames = js.exception.values[0].stacktrace.frames;
    expect(frames.map(frame => frame.filename)).toEqual(['report.ts', 'app.ts']);
    expect(frames[0].function).toBeUndefined();
    expect(frames[1]).toMatchObject({ function: 'pay', lineno: 42 });
    const panic = capture({ kind: 'rust-panic', file_id: 3, line: 19, column: 5 });
    expect(panic.level).toBe('fatal');
    expect(panic.exception.values[0].stacktrace.frames[0].filename).toBe('lib.rs');
    const game = capture({ kind: 'game-fatal', frame: 1000, site_id: 5, code: 'E_LOAD' });
    expect(game.level).toBe('fatal');
    expect(game.contexts.game.frame).toBe(1000);
    expect(game.exception.values[0].type).toBe('GameFatal');
    const rollback = capture({
      kind: 'ota-rollback', reason: 'RepeatedAbnormalExitWithinStabilityWindow',
      demoted_release: { sequence: 5, manifest_sha256: 'ab'.repeat(32) },
      recovered_to: 'Embedded', abnormal_exit_count: 2,
    });
    expect(rollback.level).toBe('warning');
    expect(rollback.exception).toBeUndefined();
    expect(rollback.contexts.rollback).toEqual({ sequence: 5, abnormal_exit_count: 2 });
  });
});

test('offline export refuses unknown sites, mismatched releases and free-form error codes', () => {
  fixture(capture => {
    const fault = { kind: 'contract-plan-site', site_id: 1, refusal_code: 'E_EXPIRED' };
    expect(() => capture(fault, { bundle_digest: 'other' })).toThrow(/symbolicate/);
    expect(() => capture(fault, { binary_digest: 'other' })).toThrow(/symbolicate/);
    expect(() => capture({ ...fault, site_id: 2 })).toThrow(/symbolicate/);
    expect(() => capture({ ...fault, refusal_code: 'user@private.example' })).toThrow(/code/);
  });
});
