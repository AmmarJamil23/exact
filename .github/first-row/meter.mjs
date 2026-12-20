import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { once } from 'node:events';
import { closeSync, constants as F, fstatSync, mkdirSync, openSync, readFileSync, realpathSync, writeFileSync, writeSync } from 'node:fs';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { setTimeout as sleep } from 'node:timers/promises';
import { here, identify, stamp } from './capture.mjs';

export function meterFor(mode, tmp, dir, library = join(here, 'meter.dylib')) {
  const stacks = ['stacks', 'calibrate'].includes(mode);
  if (!stacks && !['display', 'profile'].includes(mode)) return;
  const name = randomUUID();
  assert.equal(realpathSync(tmp), tmp);
  const box = join(tmp, name), control = join(box, 'step');
  mkdirSync(box, 0o700);
  writeFileSync(control, Uint8Array.of(0), { mode: 0o600, flag: 'wx' });
  const env = {
    SIMCTL_CHILD_DYLD_INSERT_LIBRARIES: realpathSync(library),
    SIMCTL_CHILD_FIRST_REPLY_STACKS: stacks ? mode : 'off',
    SIMCTL_CHILD_FIRST_REPLY_METER: name,
    SIMCTL_CHILD_FIRST_REPLY_CLOCK_MARKS: mode === 'profile' ? '1' : '0',
  };
  async function read(file, max) {
    for (const end = performance.now() + 60_000;; await sleep(20)) {
      let fd;
      try { fd = openSync(join(box, file), F.O_RDONLY | F.O_NOFOLLOW | F.O_NONBLOCK); }
      catch (e) {
        if (e.code === 'ENOENT' && performance.now() < end) continue;
        throw e;
      }
      try {
        const stat = fstatSync(fd);
        assert(stat.isFile() && stat.size > 0 && stat.size <= max);
        const bytes = readFileSync(fd);
        assert.equal(bytes.length, stat.size);
        writeFileSync(join(dir, file), bytes, { flag: 'wx' });
        return bytes;
      } finally { closeSync(fd); }
    }
  }
  async function request(step, identity, log) {
    const before = stamp(), fd = openSync(control, F.O_RDWR | F.O_NOFOLLOW);
    try {
      const info = fstatSync(fd);
      assert(info.isFile() && info.size === 1);
      assert.deepEqual([...readFileSync(fd)], [step - 1]);
      assert.equal(writeSync(fd, Uint8Array.of(step), 0, 1, 0), 1);
    } finally { closeSync(fd); }
    const sent = stamp();
    const file = (step === 1 ? 'station' : 'table') + '-count.json';
    const count = JSON.parse(await read(file, 1_000_000));
    assert.equal(count.visit, name);
    assert.equal(count.pid, identity.pid);
    assert.equal(count.profile_span.length, mode === 'profile' ? 2 : 0);
    if (step === 2) {
      if (stacks) {
        const samples = JSON.parse(await read('samples.json', 48_000_000));
        assert.equal(samples.visit, name);
        assert.equal(samples.pid, identity.pid);
      }
      assert.equal((await read('frames.bin', 32 * 40000)).length, count.callbacks * 32);
      assert.equal((await read('touches.bin', 64 * 80)).length, count.contacts * 64);
    }
    log({ inventory: file, before, sent });
  }
  async function start(identity, phone, log) {
    const stop = mode === 'profile' ? await profile(identity, phone, dir, log) : null;
    try {
      await request(1, identity, log);
      await sleep(1200);
    } catch (e) {
      await stop?.();
      throw e;
    }
    return async () => {
      try { await request(2, identity, log); }
      finally { await stop?.(); }
    };
  }
  return { env, start, name };
}

async function profile(identity, phone, dir, log) {
  assert.deepEqual(await identify(identity.pid, identity.path), identity);
  const args = [join(here, 'time_this_visit.py'), JSON.stringify(identity), phone, dir, join(dir, '../product/symbols.json')];
  const child = spawn('python3', args, { stdio: ['pipe', 'pipe', 'ignore'] });
  const lines = createInterface({ input: child.stdout });
  const end = once(child, 'close');
  let lost;
  child.stdin.on('error', e => { lost = e; });
  const stop = async () => {
    child.stdin.end('finish\n');
    const [code, signal] = await end;
    log({ profiled: identity.pid, code, signal });
    if (lost) throw lost;
    assert.deepEqual([code, signal], [0, null], 'expected a profile of this app');
  };
  try {
    const reply = await Promise.race([once(lines, 'line'), end]);
    assert.deepEqual(reply, ['ready'], 'expected Instruments to start recording');
    log({ profiling: identity.pid });
    return stop;
  } catch (e) {
    child.stdin.end();
    await end;
    throw e;
  } finally { lines.close(); }
}
