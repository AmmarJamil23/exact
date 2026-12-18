import { expect, mock, test } from 'bun:test';
import { open } from '../../scripts/agent.mjs';
import { checkOp, ratio } from '../../scripts/agent-check.mjs';
import { startNet } from '../../host/web-js/conformance/net.mjs';

test('location request failures remain visible when permission status has not changed', async () => {
  const net = await startNet();
  let session;
  try {
    session = await open({ host: 'web', app: 'weatherlight',
      env: { ...net.env, EXACT_AGENT_EPHEMERAL_PORT: '1' } });
    await session.prefer({ 'permission.geolocation': 'granted' });
    for (const code of ['PERMISSION_DENIED', 'POSITION_UNAVAILABLE']) {
      await session.prefer({ extension: `geolocation.watchPosition=${JSON.stringify({ error: code })}` });
      await session.tap('use-location');
      await session.clock('settle');
      expect((await session.state()).resources.location.state).toBe('granted');
      const message = await session.carrier.evaluate('document.querySelector(\'[data-testid="location-error"]\')?.textContent');
      expect(message).toContain(code === 'PERMISSION_DENIED' ? 'Location access was denied' : "Couldn't get your location");
      await session.tap('city-london');
      await session.clock('settle');
      expect(await session.carrier.evaluate('document.querySelector(\'[data-testid="location-error"]\') === null')).toBe(true);
    }
    await session.prefer({ extension: 'geolocation.watchPosition={"coords":{"latitude":37.7749,"longitude":-122.4194,"accuracy":50}}' });
    await session.tap('use-location');
    await session.clock('settle');
    expect((await session.state()).slots.following).toBe(true);
    expect(await session.carrier.evaluate('document.querySelector(\'[data-testid="location-error"]\') === null')).toBe(true);
  } finally {
    await session?.close();
    await net.close();
  }
}, 30000);

// These controls have flat fills. Include every translucent ancestor when
// comparing a selection with its track; comparing CSS colour strings misses it.
async function backgrounds(session, ids) {
  const read = ids => {
    const painted = element => {
      if (!element) return [255, 255, 255];
      const colour = getComputedStyle(element).backgroundColor.match(/[\d.]+/g).map(Number);
      const alpha = colour[3] ?? 1, behind = painted(element.parentElement);
      return colour.slice(0, 3).map((channel, i) => channel * alpha + behind[i] * (1 - alpha));
    };
    return Object.fromEntries(ids.map(id => {
      const element = document.querySelector(`[data-testid="${id}"]`);
      return [id, { fill: painted(element), behind: painted(element.parentElement) }];
    }));
  };
  return session.carrier.evaluate(`(${read.toString()})(${JSON.stringify(ids)})`);
}

test('selected units and sibling controls stand out in both schemes', async () => {
  const net = await startNet();
  let session;
  try {
    session = await open({ host: 'web', app: 'weatherlight', size: [1180, 1000],
      env: { ...net.env, EXACT_AGENT_EPHEMERAL_PORT: '1' } });
    await session.prefer({ 'permission.geolocation': 'granted',
      extension: 'geolocation.watchPosition={"coords":{"latitude":37.7749,"longitude":-122.4194,"accuracy":50}}' });
    await session.clock('+1000');
    await session.clock('settle');
    expect((await session.state()).resources.forecast.ready).toBe(true);
    const prominence = colour => ratio(colour.fill, colour.behind);
    const failures = [];
    for (const scheme of ['light', 'dark']) {
      await session.prefer({ 'prefers-color-scheme': scheme });
      expect((await session.op({ op: 'check' })).scheme).toBe(scheme);
      for (const units of ['F', 'C']) {
        await session.tap(`unit-${units.toLowerCase()}`);
        await session.clock('settle');
        expect((await session.state()).slots.units).toBe(units);
        const colours = await backgrounds(session, ['unit-f', 'unit-c']);
        const selected = prominence(colours[`unit-${units.toLowerCase()}`]);
        const inactive = prominence(colours[units === 'F' ? 'unit-c' : 'unit-f']);
        if (selected < 1.2 || selected <= inactive + 0.05) failures.push({ scheme, units, selected, inactive });
        const checked = await checkOp(session, [scheme]);
        expect(checked.check[0].scheme).toBe(scheme);
        expect(checked.check[0].findings.filter(f => f.kind === 'contrast')).toEqual([]);
      }
      const cities = ['city-sf', 'city-london', 'city-tokyo', 'city-reykjavik'];
      for (const city of cities) {
        await session.tap(city);
        await session.clock('settle');
        const colours = await backgrounds(session, cities);
        for (const other of cities.filter(id => id !== city)) {
          expect(prominence(colours[city])).toBeGreaterThan(prominence(colours[other]) + 0.05);
        }
      }
      const inactive = (await backgrounds(session, ['use-location']))['use-location'];
      await session.tap('use-location');
      await session.clock('settle');
      expect((await session.state()).slots.following).toBe(true);
      const following = (await backgrounds(session, ['use-location']))['use-location'];
      expect(prominence(following)).toBeGreaterThan(prominence(inactive) + 0.05);
      const hour = `hour-${(await session.state()).resources.outlook.hours[0].id}`;
      for (const selected of [hour, 'hour-now']) {
        await session.tap(selected);
        await session.clock('settle');
        expect((await session.state()).slots.selected).toBe(selected.slice(5));
        const colours = await backgrounds(session, [hour, 'hour-now']);
        expect(prominence(colours[selected])).toBeGreaterThan(
          prominence(colours[selected === hour ? 'hour-now' : hour]) + 0.05);
      }
    }
    expect(net.unanswered).toEqual([]);
    expect(failures).toEqual([]);
  } finally {
    await session?.close();
    await net.close();
  }
}, 30000);

// Build first with `bun host/web/build.mjs weatherlight --render js`.
for (const offline of [false, true]) {
  test(`Weatherlight contrast in both schemes with ${offline ? 'failed' : 'loaded'} weather`, async () => {
    const net = await startNet();
    let session;
    try {
      session = await open({ host: 'web', app: 'weatherlight', size: [1180, 1000],
        env: { ...net.env, EXACT_AGENT_EPHEMERAL_PORT: '1' },
        ...(offline ? { failFetch: 'https://api.open-meteo.com' } : {}) });
      const failures = [];
      const check = async screen => {
        const result = await checkOp(session, ['both']);
        expect(result.check.map(report => report.scheme)).toEqual(['light', 'dark']);
        for (const report of result.check) {
          failures.push(...report.findings.filter(f => f.kind === 'contrast')
            .map(f => ({ screen, scheme: report.scheme, ...f })));
        }
      };
      expect((await session.state()).resources.forecast.ready).toBe(false);
      await check('empty forecast');
      await session.tap('change-city');
      expect((await session.state()).slots.searching).toBe(true);
      await session.tree('search-panel');
      await check('search');
      await session.tap('close-search');
      await session.clock('+1000');
      await session.clock('settle');
      expect((await session.state()).resources.forecast.ready).toBe(!offline);
      if (offline) {
        expect((await session.state()).resources.forecast.message).not.toBe('');
        await session.tree('network-notice');
        await check('network notice');
      } else {
        expect((await session.state()).resources.outlook.hours).toHaveLength(24);
        await check('loaded forecast');
        // Exercise illuminated sky even when WebGPU falls back to the darker solid fill.
        const sky = [80, 110, 130];
        for (const scheme of ['light', 'dark']) {
          await session.prefer({ 'prefers-color-scheme': scheme });
          const ink = await session.carrier.evaluate(`getComputedStyle(document.querySelector('[data-testid="selected-label"]')).color.match(/[\\d.]+/g).map(Number)`);
          const alpha = ink[3] ?? 1;
          const painted = sky.map((channel, i) => ink[i] * alpha + channel * (1 - alpha));
          expect(ratio(painted, sky)).toBeGreaterThanOrEqual(3);
        }
        const hour = (await session.state()).resources.outlook.hours[0].id;
        await session.tap(`hour-${hour}`);
        await session.clock('settle');
        expect((await session.state()).slots.selected).toBe(hour);
        await session.tree('back-now');
        await check('selected hour');
        const hours = (await session.state()).resources.forecast.hours;
        const scenes = new Set([
          ...[0, 6, 12, 18].map(hour => hours.find(h => h.hour === hour)),
          hours.reduce((a, b) => a.cloud < b.cloud ? a : b),
          hours.reduce((a, b) => a.cloud > b.cloud ? a : b),
          hours.find(h => h.rain > 0),
        ]);
        for (const scene of scenes) {
          expect(scene).toBeDefined();
          await session.tap(`hour-${scene.id}`);
          await session.clock('settle');
          const { cloud, rain, day, hour } = (await session.state()).resources.outlook;
          expect({ cloud, rain, day, hour }).toEqual({
            cloud: scene.cloud, rain: scene.rain, day: scene.day, hour: scene.hour,
          });
          for (const elapsed of [0, 15000, 60000]) {
            if (elapsed) await session.clock(`+${elapsed}`);
            await check(`hour ${scene.id}, animation +${elapsed}ms`);
          }
        }
        await session.tap('pause-sky');
        await session.clock('+60000');
        expect((await session.state()).slots.skyChoice).toBe('pause');
        await check('paused sky');
      }
      await session.prefer({ 'permission.geolocation': 'denied' });
      await session.clock('settle');
      expect((await session.state()).resources.location.state).toBe('denied');
      await session.tree('location-denied');
      await check('location denied');
      expect(net.unanswered).toEqual([]);
      expect(failures).toEqual([]);
    } finally {
      await session?.close();
      await net.close();
    }
  }, 30000);
}

// The counts kept in app:/data, through the data module's own answers.
mock.module('@exact/geolocation', () => ({ watchPosition: () => { throw new Error('unexpected geolocation call'); } }));
mock.module('@exact/purchases', () => ({
  acknowledge: async () => {}, consume: async () => {},
  unfinishedPurchases: async () => [{ purchaseState: 'purchased', itemId: 'tip.small', purchaseToken: 't2' }],
}));

function store(code) {
  const files = new Map([
    ['app:/data/tips.json', JSON.stringify({ tips: 7, tokens: ['t1'] })],
    ['app:/data/visits.json', JSON.stringify({ days: [1, 2, 3], asked: '' })],
  ]);
  const writes = [];
  const storage = { fs: {
    readFile: async (path) => {
      if (code) throw Object.assign(new Error(`read failed (${code})`), { code });
      const text = files.get(path);
      if (text === undefined) throw Object.assign(new Error('ENOENT'), { code: 'ENOENT' });
      return new TextEncoder().encode(text).buffer;
    },
    atomicWriteFile: async (path) => { writes.push(path); },
  } };
  return { storage, writes };
}

// Only a missing file reads as empty. Any other failed read writes nothing,
// so a count started from empty never replaces the stored one.
test('a failed read writes nothing over the stored counts', async () => {
  const { answer } = await import('./app.ts?case=failed');
  const { storage, writes } = store('failed');
  for (const [source, args] of [['deliverPurchases', []], ['visits', [864000000]], ['reviewAsked', []], ['tips', []]]) {
    await expect(answer(source, args, {}, storage)).rejects.toThrow('read failed');
  }
  expect(writes).toEqual([]);
});

test('malformed JSON in the counts is not overwritten by visits or purchases', async () => {
  const { answer } = await import('./app.ts?case=malformed-json');
  const original = [
    ['app:/data/tips.json', '{"tips":7'],
    ['app:/data/visits.json', '{"days":[1,2,3]'],
  ];
  const files = new Map(original);
  const storage = { fs: {
    readFile: async (path) => new TextEncoder().encode(files.get(path)).buffer,
    atomicWriteFile: async (path, bytes) => { files.set(path, new TextDecoder().decode(bytes)); },
  } };
  for (const [source, args] of [['deliverPurchases', []], ['visits', [864000000]], ['reviewAsked', []]]) {
    const [edit] = await Promise.allSettled([answer(source, args, {}, storage)]);
    expect([...files]).toEqual(original);
    expect(edit).toEqual({ status: 'rejected', reason: expect.any(SyntaxError) });
  }
});

test('a read counts on from the file, and the build reads empty', async () => {
  const { answer } = await import('./app.ts?case=read');
  const { storage } = store();
  expect(await answer('deliverPurchases', [], {}, storage)).toEqual({ tips: 8 });
  expect(await answer('visits', [864000000], {}, storage)).toEqual({ days: 4, ask: false });
  expect(await answer('tips', [], {}, store('bake').storage)).toEqual({ tips: 0 });
});

// The delivering task asks again when a consume changes the queue, so a
// second delivery can start while the first is in its loop. Neither may
// write a count that misses a tip the other counted.
test('overlapping deliveries count every tip once', async () => {
  const queue = ['t2', 't3'];
  const held = { unfinished: [], consume: [] };
  const hold = (list, value) => new Promise(resolve => list.push(() => resolve(value())));
  mock.module('@exact/purchases', () => ({
    acknowledge: async () => {},
    consume: ({ purchaseToken }) => hold(held.consume, () => { queue.splice(queue.indexOf(purchaseToken), 1); }),
    unfinishedPurchases: () => hold(held.unfinished, () => queue.map(purchaseToken => ({ purchaseState: 'purchased', itemId: 'tip.small', purchaseToken }))),
  }));
  const { answer } = await import('./app.ts?case=overlap');
  let file = JSON.stringify({ tips: 7, tokens: ['t1'] });
  const storage = { fs: {
    readFile: async () => new TextEncoder().encode(file).buffer,
    atomicWriteFile: async (_path, bytes) => { file = new TextDecoder().decode(bytes); },
  } };
  const settle = () => new Promise(resolve => setTimeout(resolve, 0));
  const release = list => { const next = list.shift(); next?.(); return Boolean(next); };
  // Both deliveries start before either has the queue; the second's queue is
  // read after the first consumed t2 but before it consumed t3.
  const first = answer('deliverPurchases', [], {}, storage);
  await settle();
  const second = answer('deliverPurchases', [], {}, storage);
  await settle();
  release(held.unfinished);
  await settle();
  release(held.consume);
  await settle();
  release(held.unfinished);
  await settle();
  let done = false;
  Promise.all([first, second]).then(() => { done = true; });
  for (let i = 0; i < 50 && !done; i++) {
    if (!release(held.consume)) release(held.unfinished);
    await settle();
  }
  expect(done).toBe(true);
  expect(JSON.parse(file)).toEqual({ tips: 9, tokens: ['t1', 't2', 't3'] });
});

test('a failed tip write leaves the tip unconsumed across overlapping retry passes', async () => {
  const queue = ['t2', 't3'];
  const consumed = [];
  let releaseUnfinished, unfinishedCalled;
  const firstUnfinished = new Promise(resolve => { unfinishedCalled = resolve; });
  let unfinishedCount = 0;
  mock.module('@exact/purchases', () => ({
    acknowledge: async () => {},
    consume: async ({ purchaseToken }) => {
      consumed.push(purchaseToken);
      const i = queue.indexOf(purchaseToken);
      if (i >= 0) queue.splice(i, 1);
    },
    unfinishedPurchases: async () => {
      unfinishedCount++;
      if (unfinishedCount === 1) {
        unfinishedCalled();
        await new Promise(resolve => { releaseUnfinished = resolve; });
      }
      return queue.map(purchaseToken => ({ purchaseState: 'purchased', itemId: 'tip.small', purchaseToken }));
    },
  }));
  const { answer } = await import('./app.ts?case=write-failure');
  let file = JSON.stringify({ tips: 7, tokens: ['t1'] });
  let failT3 = true;
  let writeCalls = 0;
  const storage = { fs: {
    readFile: async () => new TextEncoder().encode(file).buffer,
    atomicWriteFile: async (_path, bytes) => {
      writeCalls++;
      const text = new TextDecoder().decode(bytes);
      if (failT3 && JSON.parse(text).tokens.includes('t3')) {
        throw Object.assign(new Error('ENOSPC'), { code: 'ENOSPC' });
      }
      file = text;
    },
  } };
  const first = answer('deliverPurchases', [], {}, storage);
  await firstUnfinished;
  // Overlapping delivery while the first is active sets askedAgain = true.
  const second = await answer('deliverPurchases', [], {}, storage);
  expect(second).toEqual({ tips: 7 });
  releaseUnfinished();
  const result = await first;
  expect(result).toEqual({ tips: 8 });
  expect(consumed).toEqual(['t2']);
  expect(queue).toEqual(['t3']);
  expect(JSON.parse(file)).toEqual({ tips: 8, tokens: ['t1', 't2'] });
  expect(writeCalls).toBe(3);

  // Once storage recovers, the remaining tip persists and is consumed.
  failT3 = false;
  expect(await answer('deliverPurchases', [], {}, storage)).toEqual({ tips: 9 });
  expect(consumed).toEqual(['t2', 't3']);
  expect(queue).toEqual([]);
  expect(JSON.parse(file)).toEqual({ tips: 9, tokens: ['t1', 't2', 't3'] });
});
