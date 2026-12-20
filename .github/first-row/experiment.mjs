import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { mkdirSync, readFileSync, realpathSync } from 'node:fs';
import { join } from 'node:path';
import { visit } from './visit.mjs';
import { here, id, identify, save, sim, stamp } from './capture.mjs';

export function plan() {
  const table = { count: 40, days: 'fortnight', kind: 'icons', delay: 400, when: 'reply', offset: 16, mode: 'plain' };
  const display = { ...table, mode: 'display' };
  const stacks = { ...table, mode: 'stacks' };
  return [
    { ...table, count: 1, days: 'week', offset: null },
    { ...table, count: 5, mode: 'calibrate' },
    table,
    display,
    stacks,
    stacks,
    display,
    table,
    { ...stacks, count: 5 },
    { ...stacks, kind: 'boxes' },
    { ...stacks, count: 80 },
  ];
}

async function experiment(udid, out) {
  const receipts = join(out, 'product');
  const trials = plan();
  save(out + '/plan.json', { trials, start: stamp(), udid, recipe: process.env.GITHUB_SHA });
  const verify = verb => execFileSync('python3', [here + '/installed.py', verb, receipts, id, udid], { timeout: 300_000 });
  verify('install');
  try {
    const app = realpathSync(await sim(['get_app_container', udid, id, 'app']));
    const data = realpathSync(await sim(['get_app_container', udid, id, 'data']));
    assert(app.includes('/' + udid + '/') && data.includes('/' + udid + '/') && app.endsWith('.app'));
    const { executable } = JSON.parse(readFileSync(receipts + '/install.json'));
    const binary = realpathSync(join(app, executable));
    assert.equal(binary, join(app, 'First Visit'));
    const { openTouches } = await import(process.env.TRAIN_TOUCH_DRIVER);
    let touches;
    async function close() {
      if (!touches) return;
      const current = touches;
      touches = null;
      try { await current.end(); } finally { await current.close(); }
    }
    async function connect(dir) {
      const start = stamp();
      touches = await openTouches({ udid, appId: id });
      save(dir + '/setup.json', { start, end: stamp(), binary, data, runner: touches.pid });
      const launch = await sim(['launch', udid, id]);
      const pid = Number(launch.match(/: (\d+)$/)?.[1]);
      save(dir + '/reset.json', await identify(pid, binary));
      await sim(['terminate', udid, id]);
    }
    try {
      const used = new Set(), errors = {};
      let point = null;
      for (const [i, trial] of trials.entries()) {
        const dir = join(out, 'trial-' + i);
        mkdirSync(dir);
        let series;
        do { series = randomBytes(2).toString('hex').toUpperCase(); } while (used.has(series));
        used.add(series);
        console.log('Visit', i, JSON.stringify({ series, ...trial }));
        if (!touches) await connect(dir);
        try { point = await visit({ udid, touches, binary, tmp: data + '/tmp' }, trial, dir, point, series); }
        catch (e) {
          errors[i] = e.stack ?? String(e);
          console.error(i, e);
          await close();
          if (!point) break;
        }
      }
      save(out + '/errors.json', errors);
      assert.deepEqual(errors, {});
    } finally {
      await close();
    }
  } finally {
    try { verify('after'); } finally { await sim(['uninstall', udid, id]); }
  }
}

if (import.meta.main) await experiment(...process.argv.slice(2));
