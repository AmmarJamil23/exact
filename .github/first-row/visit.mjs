// #1375. Give each app the same cold pushes in the same order within a pair.
import assert from 'node:assert/strict';
import { spawn, spawnSync, execFileSync } from 'node:child_process';
import { once } from 'node:events';
import { appendFileSync, closeSync, copyFileSync, mkdirSync, openSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { setTimeout as sleep } from 'node:timers/promises';

const host = process.env.EXACT + '/host/apple';
const { openTouches } = await import(process.env.TRAIN_TOUCH_DRIVER || host + '/touches.mjs');
const { readTree, tapPoint } = await import(host + '/elements.mjs');
const { recorderEnv, finish, play } = await import(host + '/feel/probe.mjs');
const appId = 'org.example.rowvisit';

function sim(args, env) {
  const r = spawnSync('xcrun', ['simctl', ...args], { env: { ...process.env, ...env }, encoding: 'utf8', timeout: 60000 });
  if (r.status !== 0 && args[0] !== 'terminate') throw Error(args.join(' ') + ' ' + (r.error ?? r.stderr));
  return r.stdout?.trim();
}

export function marks(events, url, tap) {
  assert.equal(events.some(e => e.kind === 'navigation.launch' && e.url === '/'), true);
  const pair = events.filter(e => e.kind === 'navigation');
  assert.deepEqual(pair.map(e => e.name), ['cold_ttr', 'tti']);
  assert(Number.isFinite(tap.start) && Number.isFinite(tap.end) && tap.start <= tap.end);
  for (const e of pair) {
    assert.equal(e.url, url);
    assert.equal(e['exact.nav.cause'], 'input');
    assert.equal(e['exact.tti.failed'], undefined);
    assert(e.value > 0 && Number.isFinite(e.value) && e.wall * 1000 >= tap.start - 1);
  }
  assert(pair[1].value >= pair[0].value);
  return { render_ms: pair[0].value * 1000, interactive_ms: pair[1].value * 1000 };
}

async function visit(touches, udid, out, tmp, days, kind, count, mode) {
  const link = [count + ' trains', days, kind].join(', '), url = '/departures/' + [days, kind, count].join('/');
  const dir = out + '/' + [mode, days, kind, count].join('-');
  mkdirSync(dir);
  const tracePath = dir + '/trace.jsonl';
  const log = o => appendFileSync(dir + '/steps.jsonl', JSON.stringify({ wall: Date.now(), ...o }) + '\n');
  // Screen captures can stall the simulator. Take them only on diagnostic visits.
  const shot = name => {
    if (mode !== 'marks') sim(['io', udid, 'screenshot', dir + '/' + name + '.png']);
  };
  let tree;
  async function locate(label) {
    for (const until = Date.now() + 20000; ; await sleep(200)) {
      try {
        const start = Date.now();
        tree = await readTree(req => touches.ask(req));
        const end = Date.now();
        let aim;
        try {
          aim = tapPoint(tree, label);
        } finally {
          log({ lookup: label, start, end, found: Boolean(aim) });
        }
        assert.equal(aim.e.label, label);
        log({ label, aim });
        return [aim.x, aim.y];
      } catch (e) { if (Date.now() > until) throw e; }
    }
  }
  let stop, played;
  try {
    sim(['terminate', udid, appId]);
    const env = mode !== 'feel' ? {} : Object.fromEntries(Object.entries(recorderEnv(tracePath, { hold: 60 }))
      .map(([k, v]) => ['SIMCTL_CHILD_' + k, v]));
    const launched = sim(['launch', udid, appId], env);
    log({ launched, link, mode });
    const pid = Number(launched.match(/: (\d+)$/)?.[1]);
    assert(pid > 0);
    await sleep(2500);
    const { displays: [display] } = await touches.ask({ op: 'screen' });
    async function tap(point) {
      const r = await touches.ask({ op: 'tap', point, screen: point, display });
      log(r);
      assert(r.injected && !r.error);
      return r.injected;
    }
    const point = await locate(link);
    shot('home');
    if (mode === 'video' || mode === 'sample') {
      const [cmd, args] = mode === 'video' ? ['xcrun', ['simctl', 'io', udid, 'recordVideo', dir + '/visit.mp4']]
        : ['sample', [String(pid), '12', '1', '-file', dir + '/sample.txt']];
      const fd = openSync(dir + '/capture.log', 'w');
      log({ starting: cmd, args });
      const p = spawn(cmd, args, { stdio: ['ignore', fd, fd], timeout: 120000 });
      closeSync(fd);
      const end = once(p, 'close');
      stop = async () => {
        if (mode === 'video') p.kill('SIGINT');
        const capture = await end;
        log({ capture });
        if (mode === 'sample') assert.equal(capture[0], 0);
      };
      await once(p, 'spawn');
      await sleep(1500);
      assert.equal(p.exitCode, null);
    }
    let injection;
    if (mode === 'feel') {
      played = await play({ touches, tracePath, steps: 'measure tap ' + point });
      injection = played.gestures.find(g => g.kind === 'tap');
    } else injection = await tap(point);

    // Probe the tree during the push only in this separate trial.
    if (mode === 'tree') await locate('Board 1');
    let metrics;
    for (const end = Date.now() + 90000; ; await sleep(100)) {
      const file = readdirSync(tmp).find(f => f.startsWith('first-visit-' + pid + '-') && f.endsWith('.jsonl'));
      if (file) {
        const lines = readFileSync(tmp + '/' + file, 'utf8');
        writeFileSync(dir + '/navigation.jsonl', lines);
        metrics = marks(lines.trim().split('\n').map(JSON.parse), url, injection);
        break;
      }
      if (Date.now() > end) throw Error('No interactive mark for ' + url);
    }
    if (mode === 'sample') {
      await stop();
      stop = undefined;
    }
    const board = await locate('Board 1');
    shot('first-row');
    await tap(board);
    await locate('On train 1');
    shot('boarded');
    return { mode, link, pid, ...metrics };
  } catch (e) {
    log({ error: String(e), tree });
    try { shot('failure'); } catch (capture) { log({ captureError: String(capture) }); }
    throw e;
  } finally {
    try { await stop?.(); } finally { sim(['terminate', udid, appId]); }
    if (played) assert.equal(finish(dir, appId, played, udid).verdict, 'measured');
  }
}

function primary([days, , count]) {
  return days === 'fortnight' && count === 80;
}

export function schedule(segment) {
  assert(['primary', 'pairs-a', 'pairs-b', 'diagnostics'].includes(segment));
  const plain = [];
  for (const days of ['today', 'fortnight'])
    for (const kind of ['icons', 'boxes'])
      for (const n of [5, 20, 40, 80]) plain.push([days, kind, n, 'marks']);

  const diagnostics = [];
  for (const mode of ['tree', 'feel', 'sample', 'video'])
    for (const kind of ['icons', 'boxes']) diagnostics.push(['fortnight', kind, 80, mode]);

  const blocks = [];
  for (let pair = 0; pair < 10; pair++) {
    let cases;
    if (pair >= 8) {
      if (segment !== 'diagnostics') continue;
      cases = pair === 8 ? diagnostics : [...diagnostics].reverse();
    } else if (segment === 'primary') {
      // Balance which page comes first independently of which build goes first.
      cases = plain.filter(primary);
      if (pair % 4 >= 2) cases.reverse();
    } else {
      if (segment !== (pair < 4 ? 'pairs-a' : 'pairs-b')) continue;
      cases = plain.map((_, i) => plain[(5 * i + 2 * pair) % plain.length]).filter(row => !primary(row));
    }
    for (const arm of pair % 2 ? ['lookup', 'stock'] : ['stock', 'lookup'])
      blocks.push({ pair, arm, cases });
  }
  return blocks;
}

async function block(udid, root, session, { pair, arm, cases }) {
  const out = root + '/' + pair + '-' + arm;
  mkdirSync(out);
  for (const f of ['bundle.json', 'build.json']) copyFileSync(root + '/' + arm + '/' + f, out + '/' + f);
  const verify = verb => execFileSync('python3', [import.meta.dir + '/bundle.py', verb, out, appId, udid]);
  verify('install');
  try {
    const tmp = sim(['get_app_container', udid, appId, 'data']) + '/tmp';
    const touches = await session();
    for (const args of cases) {
      const start = Date.now();
      const value = await visit(touches, udid, out, tmp, ...args);
      const row = JSON.stringify({ pair, arm, start, end: Date.now(), ...value });
      console.log(row);
      appendFileSync(out + '/times.jsonl', row + '\n');
    }
  } finally {
    try { verify('after'); }
    finally { sim(['uninstall', udid, appId]); }
  }
}

if (import.meta.main) {
  const [udid, out] = process.argv.slice(2);
  const segment = process.env.TRAIN_SEGMENT;
  const plan = { segment, primary: ['fortnight', 'icons', 80, 'marks', 'interactive_ms'], blocks: schedule(segment) };
  writeFileSync(out + '/plan.json', JSON.stringify(plan), { flag: 'wx' });
  let touches;
  async function session() {
    if (!touches) {
      const start = performance.now();
      try { touches = await openTouches({ udid, appId }); }
      finally {
        writeFileSync(out + '/tap-setup.json', JSON.stringify({ ready: Boolean(touches), ms: performance.now() - start }));
      }
    }
    return touches;
  }
  try {
    for (const entry of plan.blocks) await block(udid, out, session, entry);
  } finally {
    if (touches) {
      await touches.end();
      await touches.close();
    }
  }
}
