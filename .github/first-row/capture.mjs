import assert from 'node:assert/strict';
import { execFile, spawn } from 'node:child_process';
import { once } from 'node:events';
import { closeSync, openSync, writeFileSync } from 'node:fs';
import { setTimeout as sleep } from 'node:timers/promises';
import { promisify } from 'node:util';

const exec = promisify(execFile);
export const id = 'org.example.rowvisit';
export const here = import.meta.dir;
export const stamp = () => ({ wall: Date.now(), mono: String(process.hrtime.bigint()) });
export const save = (path, value) => writeFileSync(path, JSON.stringify(value, null, 2), { flag: 'wx' });
export const sim = async (args, extra = {}) => (await exec('xcrun', ['simctl', ...args],
  { timeout: 180_000, env: { ...process.env, ...extra } })).stdout.trim();

export async function identify(pid, binary) {
  assert(Number.isSafeInteger(pid) && pid > 1);
  const { stdout } = await exec(here + '/inspect', [String(pid)], { timeout: 10_000 });
  const [born, path, tail, ...more] = stdout.split('\n');
  assert.match(born, /^\d+\.\d{6}$/);
  assert.deepEqual([path, tail, ...more], [binary, '']);
  return { pid, born, path };
}

export async function within(promise, ms, label) {
  let timer;
  try {
    return await Promise.race([promise, new Promise((_, reject) => {
      timer = setTimeout(() => reject(Error('Timed out waiting for ' + label)), ms);
    })]);
  } finally { clearTimeout(timer); }
}

export function checkContact(asked, received, reply) {
  assert(!reply.error && reply.done);
  const { start, end, via } = reply.injected;
  assert.equal(via, 'synthesizer');
  assert(Number.isFinite(start) && Number.isFinite(end));
  assert(asked.wall - 1 <= start && start <= end && end <= received.wall + 1);
  return reply.injected;
}

export function captureFrames(shot) {
  let stop = false;
  const done = (async () => {
    let i = 0;
    const start = Date.now();
    while (!stop) {
      const elapsed = Date.now() - start;
      assert(elapsed < 180_000, 'the frame run took over three minutes');
      await shot('frame-' + (++i));
      await sleep(elapsed < 8000 ? 48 : 400);
    }
  })();
  done.catch(() => {});
  return () => { stop = true; return done; };
}

export async function captureCommand({ mode, pid, udid, dir, log }) {
  assert(['film', 'sample'].includes(mode));
  const [cmd, args] = mode === 'film'
    ? ['xcrun', ['simctl', 'io', udid, 'recordVideo', dir + '/push.mp4']]
    : ['sample', [String(pid), '13', '1', '-file', dir + '/sample.txt']];
  const fd = openSync(dir + '/capture.log', 'wx');
  log({ capture: cmd, args });
  const child = spawn(cmd, args, { stdio: ['ignore', fd, fd], timeout: 90_000 });
  closeSync(fd);
  const end = once(child, 'close');
  end.catch(() => {});
  await once(child, 'spawn');
  const wait = async () => {
    if (mode === 'film' && child.exitCode === null && child.signalCode === null) child.kill('SIGINT');
    const [code, signal] = await end;
    log({ captured: cmd, code, signal });
    if (mode === 'sample') assert.equal(code, 0);
  };
  try {
    await sleep(1500);
    assert.equal(child.exitCode, null);
    assert.equal(child.signalCode, null);
    return wait;
  } catch (error) {
    await wait();
    throw error;
  }
}
