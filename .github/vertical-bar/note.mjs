// Record Add before anyone touches the app, after the menu closes, and when tapped.
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { appendFileSync, statSync, writeFileSync } from 'node:fs';
import { setTimeout as sleep } from 'node:timers/promises';

const base = process.env.EXACT;
const { openTouches } = await import(base + '/host/apple/touches.mjs');
const { readTree, tapPoint } = await import(base + '/host/apple/elements.mjs');
const { parseSimulatorDisplays } = await import(base + '/host/apple/devices.mjs');
const { hingeHelper } = await import(base + '/scripts/duo/hinge.mjs');

export function parents(elements, item) {
  const path = [item];
  for (let i = elements.indexOf(item) - 1; i >= 0; i--)
    if (elements[i].depth < path[0].depth) path.unshift(elements[i]);
  return path;
}

async function visit(udid, appId, out) {
  const log = o => appendFileSync(out + '/steps.jsonl', JSON.stringify({ wall: Date.now(), ...o }) + '\n');
  const sim = (argv, check = true) => {
    const r = spawnSync('xcrun', ['simctl', ...argv], { timeout: 60000, encoding: 'utf8' });
    log({ argv, status: r.status, stdout: r.stdout, stderr: r.stderr });
    if (check) assert.equal(r.status, 0, r.stderr);
    return r;
  };
  const hinge = hingeHelper(udid);
  hinge('fold', 0);
  hinge.orient('portrait');
  const closed = () => {
    const angle = hinge('angle');
    log({ angle });
    assert(angle && Math.abs(Number(angle)) < 1);
  };
  closed();
  const io = op => ['io', udid, op];
  const list = sim([...io('screenshot'), out + '/surface.png'], false);
  const displays = parseSimulatorDisplays(list.stderr);
  assert.equal(displays.length, 2);
  const [cover, inner] = displays.sort((a, b) => a.width - b.width);
  assert(cover.width < inner.width && cover.height > cover.width);
  const flag = '--display=' + cover.display;
  const shot = name => sim([...io('screenshot'), flag, out + '/' + name + '.png']);

  async function launch(name, exercise) {
    const movie = out + '/' + name + '.mp4';
    const p = spawn('xcrun', ['simctl', ...io('recordVideo'), flag, movie], { stdio: 'inherit', timeout: 180000 });
    const end = once(p, 'close');
    try {
      await once(p, 'spawn');
      await sleep(1000);
      assert.equal(p.exitCode, null);
      sim(['launch', udid, appId]);
      shot(name + '-first');
      await sleep(2000);
      shot(name + '-before-tree');
      await exercise();
      closed();
    } catch (e) {
      log({ name, error: String(e) });
      shot(name + '-failure');
      throw e;
    } finally {
      p.kill('SIGINT');
      log({ name, finished: await end });
      sim(['terminate', udid, appId], false);
      assert(statSync(movie).size > 0);
    }
  }

  // Film the first mount before starting XCTest or querying the app.
  await launch('untouched', async () => {
    await sleep(2000);
    shot('untouched');
  });

  const touches = await openTouches({ udid, appId });
  try {
    sim(['terminate', udid, appId], false);
    let tree;
    let display;
    async function activeScreen() {
      const screens = await touches.ask({ op: 'screen' });
      log({ screens });
      assert.equal(screens.orientation, "portrait");
      const candidates = screens.displays.filter(([w, h]) => w * cover.height === h * cover.width && Number.isInteger(cover.width / w));
      assert.equal(candidates.length, 1);
      [display] = candidates;
    }
    async function see(name, label) {
      for (const until = Date.now() + 12000; ; await sleep(200)) {
        try {
          tree = await readTree(req => touches.ask(req));
          const { x, y, e } = tapPoint(tree, label);
          assert.equal(e.label, label);
          log({ name, path: parents(tree.elements, e) });
          writeFileSync(out + '/' + name + '.json', JSON.stringify(tree, null, 1));
          shot(name);
          return [x, y];
        } catch (e) { if (Date.now() > until) throw e; }
      }
    }
    async function tap(point) {
      const result = await touches.ask({ op: 'tap', point, screen: point, display });
      log({ point, result });
      assert(result.injected && !result.error);
    }
    await launch('menu', async () => {
      await activeScreen();
      await see('before-menu', 'Add note');
      assert.deepEqual(tree.frame, [0, 0, ...display]);
      await see('initial', '2 unread notes');
      await tap(await see('more', 'More'));
      await tap(await see('menu', 'Mark all read'));
      await see('marked', '0 unread notes');
      await sleep(1000);
      await tap(await see('after-menu', 'Add note'));
      await see('added', '1 unread note');
    });
    await launch('add', async () => {
      await activeScreen();
      await see('before-add', '2 unread notes');
      await tap(await see('direct', 'Add note'));
      await see('three', '3 unread notes');
    });
  } finally {
    await touches.close();
  }
}

if (import.meta.main) await visit(...process.argv.slice(2));
