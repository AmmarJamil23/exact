import { spawnSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { createEventEnvelope, serializeEnvelope } from '@sentry/core';

function label(value) {
  if (typeof value !== 'string' || !/^[a-zA-Z0-9_][a-zA-Z0-9_.:-]{0,79}$/.test(value)) {
    throw new Error('Use a short fault code, platform and architecture without personal data.');
  }
  return value;
}

function frame(location) {
  const { line, column, symbol } = location;
  const name = location.file.split(/[\\/]/).at(-1);
  if (!Number.isInteger(line) || line < 1 || !Number.isInteger(column) || column < 1) {
    throw new Error('Expected one-based source locations.');
  }
  return {
    filename: /^[\w$.-]{1,128}$/.test(name) ? name : '<source>',
    function: symbol && /^[\w$.:<>-]{1,128}$/.test(symbol) ? symbol : undefined,
    lineno: line, colno: column, in_app: true,
  };
}

function describe(fault) {
  switch (fault.kind) {
    case 'contract-plan-site': return ['ContractRefusal', label(fault.refusal_code), 'error'];
    case 'ibex-bytecode': return ['IbexException', label(fault.error_code), 'error'];
    case 'rust-panic': return ['RustPanic', 'Rust panic', 'fatal'];
    case 'game-fatal': return ['GameFatal', label(fault.code), 'fatal'];
    case 'ota-rollback': return ['UpdateRollback', label(fault.reason), 'warning'];
    default: throw new Error('Unknown Exact fault.');
  }
}

// let exact verify the release digests and resolve every site before creating an envelope.
export function exportFault(record, archive) {
  const input = readFileSync(record, 'utf8');
  const run = spawnSync('exact', ['symbolicate', resolve(record), '--symbols', resolve(archive), '--json'], {
    encoding: 'utf8',
  });
  if (run.error) throw run.error;
  if (run.status !== 0 || readFileSync(record, 'utf8') !== input) {
    throw new Error('Cannot resolve this fault. Check the record with exact symbolicate.');
  }
  const { identity, timestamp_ms, fault } = JSON.parse(input);
  const { result, verdict } = JSON.parse(run.stdout);
  if (verdict !== 'pass' || result.release_id !== identity.release_id ||
      !/^[\w@.+-]{1,200}$/.test(result.release_id) || !Number.isSafeInteger(timestamp_ms)) {
    throw new Error('Invalid release or timestamp.');
  }
  const [type, value, level] = describe(fault);
  const event = {
    event_id: randomUUID().replaceAll('-', ''), timestamp: timestamp_ms / 1000,
    platform: 'other', level, release: result.release_id,
    tags: {
      'exact.fault': fault.kind, 'exact.platform': label(identity.platform),
      'exact.arch': label(identity.target_arch),
    },
  };
  if (fault.kind === 'ota-rollback') {
    const { sequence } = fault.demoted_release;
    if (!Number.isSafeInteger(sequence)) throw new Error('Invalid update sequence.');
    event.message = 'Update rollback (' + value + ')';
    event.contexts = { rollback: {
      sequence, abnormal_exit_count: fault.abnormal_exit_count,
    } };
  } else {
    if (fault.kind === 'game-fatal' && Number.isSafeInteger(fault.frame)) {
      event.contexts = { game: { frame: fault.frame } };
    }
    const exception = { type, value };
    // ibex records the innermost call first. sentry expects the throwing frame last.
    const frames = result.frames.slice(0, 32).reverse().map(frame);
    if (frames.length) exception.stacktrace = { frames };
    event.exception = { values: [exception] };
  }
  return serializeEnvelope(createEventEnvelope(event));
}

if (import.meta.main) {
  const args = process.argv.slice(2);
  if (args.length !== 3) throw new Error('Usage: bun faults.mjs <fault.json> <symbols.json> <new.envelope>');
  writeFileSync(args[2], exportFault(args[0], args[1]), { flag: 'wx', mode: 0o600 });
}
