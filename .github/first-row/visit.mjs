// The server and the injected touch use the same Mac clock. Keep accessibility
// reads, screenshots, video and stack sampling out of the plain timing window.
import assert from 'node:assert/strict';
import { appendFileSync, readFileSync, readdirSync } from 'node:fs';
import { setTimeout as sleep } from 'node:timers/promises';
import { captureCommand, captureFrames, checkContact, id, identify, save, sim, stamp, within } from './capture.mjs';
import { marks } from './prior-visits.mjs';
import { meterFor } from './meter.mjs';
import { supply } from './timetable.mjs';
const host = process.env.EXACT + '/host/apple';
const { readTree, tapPoint } = await import(host + '/elements.mjs');
const { recorderEnv } = await import(host + '/feel/probe.mjs');

export const hasCode = (tree, series) => tree.elements.some(({ label }) =>
  new RegExp('(^|[^0-9A-F])' + series + ' 1($|\\D)').test(label));
const center = ({ x, y }) => [x, y];

export async function visit(phone, trial, dir, point, series) {
  const { binary, tmp, touches, udid } = phone;
  const { days, kind, count, delay, mode, when, offset } = trial;
  const log = fields => appendFileSync(dir + '/steps.jsonl', JSON.stringify({ ...stamp(), ...fields }) + '\n');
  const link = [count + (count === 1 ? ' train' : ' trains'), days, kind].join(', ');
  const url = '/departures/' + [days, kind, count].join('/');
  let asked;
  const request = new Promise(resolve => { asked = resolve; });
  const feed = await supply({ delay, series, mark(e) { log(e); if (e.asked) asked(e.asked); } });
  let identity, stop, last, display;
  async function shot(name) {
    const start = stamp();
    await sim(['io', udid, 'screenshot', dir + '/' + name + '.png']);
    log({ photo: name, start });
  }
  async function contact(tap, xy) {
    const start = stamp();
    const result = await touches.ask({ op: 'tap', point: xy, screen: xy, display });
    const end = stamp();
    log({ tap, point: xy, start, end, result });
    return checkContact(start, end, result);
  }
  async function lookup(state, select) {
    for (const deadline = Date.now() + (count === 80 ? 160_000 : 60_000); ; await sleep(140)) {
      const start = stamp();
      // Keep the time of a slow tree read at rest. Don't retry a spent connection.
      try { last = await readTree(req => touches.ask(req, 60_000)); }
      catch (e) { log({ lookup: state, start, treeError: String(e) }); throw e; }
      try {
        const result = select(last);
        log({ lookup: state, start, found: true, result });
        return result;
      } catch (e) {
        log({ lookup: state, start, found: false, error: String(e) });
        if (Date.now() >= deadline) throw e;
      }
    }
  }
  const labelPoint = label => lookup(label, tree => {
    const aim = tapPoint(tree, label);
    assert.equal(aim.e.label, label);
    return aim;
  });
  const loaded = tree => {
    assert(hasCode(tree, series), 'waiting for the first row of ' + series);
    const board = tapPoint(tree, 'Board 1');
    assert.equal(board.e.label, 'Board 1');
    const values = [...new Set(tree.elements.map(e => e.label).filter(l => /^Tickets: [01]$/.test(l)))];
    assert.equal(values.length, 1);
    return { board, tickets: Number(values[0].at(-1)), aim: tapPoint(tree, values[0]) };
  };
  try {
    save(dir + '/trial.json', { ...trial, series, link, url, point });
    const trace = dir + '/trace.jsonl';
    const meter = meterFor(mode, tmp, dir);
    const extra = mode === 'feel'
      ? Object.fromEntries(Object.entries({ ...recorderEnv(trace, { hold: 25, sample: 0 }), FEEL_STACKS: '0' }).map(([k, v]) => ['SIMCTL_CHILD_' + k, v]))
      : meter?.env ?? {};
    const start = stamp();
    const launch = await sim(['launch', udid, id], extra);
    const pid = Number(launch.match(/: (\d+)$/)?.[1]);
    identity = await identify(pid, binary);
    assert(Number(identity.born) * 1000 >= start.wall);
    log({ launch, start, identity, probed: meter?.name ?? (mode === 'feel') });
    const { displays } = await touches.ask({ op: 'screen' });
    assert.equal(displays.length, 1);
    display = displays[0];
    const target = await labelPoint(link);
    await labelPoint('Station tickets: 0');
    await sleep(1000);
    await shot('station');
    if (['film', 'sample'].includes(mode)) stop = await captureCommand({ mode, pid, udid, dir, log });
    if (mode === 'frames') stop = captureFrames(shot);
    if (meter) stop = await meter.start(identity, udid, log);
    assert.equal(feed.issued(), 0, 'a fetch ran before the push');
    const push = await contact('push', center(target));
    let ticket;
    if (mode === 'tree') await lookup('first in tree', loaded);
    const origin = await within(when === 'empty' ? request : feed.first, 35_000, when);
    if (offset !== null) {
      const anchor = when === 'empty' ? origin.start : origin.end;
      const wait = anchor.wall + offset - Date.now();
      if (wait > 0) await sleep(wait);
      ticket = await contact('during visit', point);
    }
    const response = await within(feed.first, 35_000, 'the first reply');
    assert.equal(response.count, count);
    // Bound the measured window without asking the app for its tree.
    await sleep(count === 80 ? 6000 : 3000);
    log({ endOfTiming: true });
    if (stop && mode !== 'film') { const finish = stop; stop = undefined; await finish(); }

    await lookup('loaded', loaded);
    await sleep(350);
    const observed = await lookup('at rest', loaded);
    save(dir + '/loaded.json', last);
    const resting = center(observed.aim);
    if (point === null) point = resting;
    assert.deepEqual(point, resting, 'the measured press was away from the resting button center');
    if (!ticket) assert.equal(observed.tickets, 0);
    await shot('first-response');

    await contact('control at rest', point);
    await labelPoint('Tickets: ' + (observed.tickets + 1));
    await shot('control');
    await contact('first row', center(await labelPoint('Board 1')));
    await labelPoint('On train 1');
    await shot('boarded');

    const traces = readdirSync(tmp).filter(f => f.startsWith('first-visit-' + pid + '-') && f.endsWith('.jsonl'));
    assert.equal(traces.length, 1);
    const events = readFileSync(tmp + '/' + traces[0], 'utf8').trim().split('\n').map(JSON.parse);
    save(dir + '/nav.json', events);
    const navigation = marks(events, url, push);
    assert.deepEqual(await identify(pid, binary), identity);
    save(dir + '/observed.json', { push, response, ticket, answered: ticket ? observed.tickets === 1 : null,
      replies: feed.log, navigation, identity, series, point });
    return point;
  } catch (error) {
    log({ failure: String(error) });
    if (last) save(dir + '/last-tree.json', last);
    await shot('stopped').catch(e => log({ noPhoto: String(e) }));
    throw error;
  } finally {
    try { await stop?.(); } finally {
      try {
        if (identity) {
          assert.deepEqual(await identify(identity.pid, binary), identity);
          await sim(['terminate', udid, id]);
          log({ stopped: identity });
        }
      } finally { await feed.close(); }
    }
  }
}
