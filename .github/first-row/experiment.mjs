import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { check, forRun } from './orders.mjs';
import { mkdirSync, readFileSync, realpathSync } from 'node:fs';
import { join } from 'node:path';
import { visit } from './visit.mjs';
import { here, id, identify, save, sim, stamp } from './capture.mjs';

async function experiment(udid, out, visits, previous) {
  const receipts = join(out, 'product');
  const trials = visits.map(v => v.trial);
  save(out + '/plan.json', { trials, start: stamp(), udid, recipe: process.env.GITHUB_SHA });
  const verify = verb => execFileSync('python3', [here + '/installed.py', verb, receipts, id, udid], { timeout: 300_000 });
  verify('install');
  try {
    const app = realpathSync(await sim(['get_app_container', udid, id, 'app']));
    const data = realpathSync(await sim(['get_app_container', udid, id, 'data']));
    assert(app.includes('/' + udid + '/') && data.includes('/' + udid + '/') && app.endsWith('.app'));
    if (previous) {
      assert.notEqual(data, previous.data, 'reused the first install’s data directory');
      assert.notEqual(app, previous.app, 'reused the first install’s bundle path');
    }
    const { executable } = JSON.parse(readFileSync(receipts + '/install.json'));
    const binary = realpathSync(join(app, executable));
    assert.equal(binary, join(app, 'First Visit'));
    const { openTouches } = await import(process.env.TRAIN_TOUCH_DRIVER);
    const start = stamp();
    const touches = await openTouches({ udid, appId: id });
    try {
      save(out + '/setup.json', { start, end: stamp(), binary, data });
      // Startup may already have opened the station. Give every push a new process.
      const launch = await sim(['launch', udid, id]);
      const pid = Number(launch.match(/: (\d+)$/)?.[1]);
      save(out + '/before-trials.json', await identify(pid, binary));
      await sim(['terminate', udid, id]);
      const errors = {};
      let point = null;
      for (const [i, trial] of trials.entries()) {
        const dir = join(out, 'trial-' + i);
        mkdirSync(dir);
        const { series } = visits[i];
        console.log('Visit', i, JSON.stringify({ series, ...trial }));
        try { point = await visit({ udid, touches, binary, tmp: data + '/tmp' }, trial, dir, point, series); }
        catch (e) {
          errors[i] = e.stack ?? String(e);
          console.error(i, e);
          if (!point) break;
        }
      }
      save(out + '/errors.json', errors);
      return { errors, data, app };
    } finally {
      try { await touches.end(); } finally { await touches.close(); }
    }
  } finally {
    try { verify('after'); } finally { await sim(['uninstall', udid, id]); }
  }
}

export function blockForRun(out, index, env = process.env) {
  assert.match(index, /^[0-5]$/);
  const blocks = check(JSON.parse(readFileSync(join(out, 'both-visits.json'))));
  assert.deepEqual(blocks, forRun(env));
  return blocks[Number(index)];
}
if (import.meta.main) {
  const [udid, out, index] = process.argv.slice(2);
  const b = blockForRun(out, index);
  const failures = {};
  let previous;
  for (const arm of b.order) {
    previous = await experiment(udid, join(out, arm), b.visits, previous);
    if (Object.keys(previous.errors).length) failures[arm] = previous.errors;
  }
  assert.deepEqual(failures, {});
}
