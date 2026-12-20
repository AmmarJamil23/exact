import assert from 'node:assert/strict';
import { createHash, randomInt } from 'node:crypto';

// Each block visits both fresh installs on one simulator, in the same case
// order and with the same visibly marked trains. Vary install and case order
// across blocks so a warm runner does not favor either product.
export const calibration = 'station';
const cells = new Map([
  [calibration, { days: 'week', count: 1, mode: 'plain', offset: null }],
  ['five', { count: 5 }], ['twenty', { count: 20 }], ['forty', {}], ['eighty', { count: 80 }],
  ['boxes', { kind: 'boxes' }], ['film', { mode: 'film' }], ['plain', { mode: 'plain' }],
]);
const defaults = { count: 40, days: 'fortnight', kind: 'icons', delay: 400, when: 'reply', offset: 16, mode: 'feel' };
const blockCount = 6;
function shuffle(items, take) {
  const out = [...items];
  for (let i = out.length - 1; i > 0; --i) {
    const j = take(i + 1);
    [out[i], out[j]] = [out[j], out[i]];
  }
  return out;
}
export function check(blocks) {
  assert.equal(blocks.length, blockCount);
  const positions = new Map(), used = new Set();
  for (const [i, b] of blocks.entries()) {
    assert.deepEqual([...b.order].sort(), ['pair', 'tag']);
    if (i % 2) assert.deepEqual(b.order, [...blocks[i - 1].order].reverse());
    assert.equal(b.visits[0].name, calibration);
    assert.deepEqual(b.visits.map(v => v.name).sort(), [...cells.keys()].sort());
    for (const [j, v] of b.visits.entries()) {
      assert.deepEqual(v.trial, { ...defaults, ...cells.get(v.name) });
      assert.match(v.series, /^[A-F0-9]{4}$/);
      assert(!used.has(v.series));
      used.add(v.series);
      if (j) {
        if (!positions.has(v.name)) positions.set(v.name, new Set());
        const seen = positions.get(v.name);
        assert(!seen.has(j));
        seen.add(j);
      }
    }
  }
  return blocks;
}
export function draw(take = randomInt) {
  const cases = shuffle([...cells.keys()].filter(k => k !== calibration), take);
  const rotations = shuffle(cases.keys(), take);
  const series = new Set();
  const next = () => {
    let n = take(2 ** 16);
    while (series.has(n)) n = (n + 1) % (2 ** 16);
    series.add(n);
    return n.toString(16).padStart(4, '0').toUpperCase();
  };
  const twoOrders = [['tag', 'pair'], ['pair', 'tag']];
  const orders = Array.from({ length: blockCount / 2 }, () => shuffle(twoOrders, take)).flat();
  return check(orders.map((order, i) => {
    const split = rotations[i];
    const names = [calibration, ...cases.slice(split), ...cases.slice(0, split)];
    return { order, visits: names.map(name => ({
      name, series: next(), trial: { ...defaults, ...cells.get(name) },
    })) };
  }));
}
export function forRun(env) {
  const seed = [env.GITHUB_RUN_ID, env.GITHUB_RUN_ATTEMPT, env.GITHUB_SHA];
  for (const id of seed.slice(0, 2)) assert.match(id, /^[1-9][0-9]*$/);
  assert.match(seed[2], /^[a-f0-9]{40}$/);
  let counter = 0;
  const take = max => {
    const ceiling = 2 ** 32 - 2 ** 32 % max;
    for (;;) {
      const n = createHash('sha256').update([...seed, counter++].join('/')).digest().readUInt32BE();
      if (n < ceiling) return n % max;
    }
  };
  return draw(take);
}
if (import.meta.main) console.log(JSON.stringify(forRun(process.env), null, 2));
