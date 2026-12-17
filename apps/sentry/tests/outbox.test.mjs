import { expect, setSystemTime, test } from 'bun:test';
import { IDBFactory } from 'fake-indexeddb';
import { offlineTransport, outbox } from '../modules/reporter/web/outbox.mjs';

const event = id => [{ event_id: id }, [[{ type: 'event' }, { message: id }]]];

test('replays go directly to the receiver without being persisted on failure', async () => {
  const platform = Object.assign(new EventTarget(), { indexedDB: new IDBFactory() });
  const lifetime = new AbortController();
  const sent = [];
  const transport = offlineTransport(() => ({
    async send(envelope) {
      sent.push(envelope);
      throw new Error('offline');
    },
  }), 'sample', lifetime.signal, platform)({});
  const replay = [{}, [[{ type: 'replay_event' }, {}], [{ type: 'replay_recording' }, new Uint8Array([1])]]];
  await expect(transport.send(replay)).rejects.toThrow('offline');
  expect(sent).toEqual([replay]);
  expect(await outbox(platform.indexedDB, 'sample', lifetime.signal).shift()).toBeUndefined();
  lifetime.abort();
});

test('binary attachments keep their bytes and event identity through a retry', async () => {
  const store = outbox(new IDBFactory(), 'sample', new AbortController().signal);
  const envelope = event('checkout');
  const bytes = new Uint8Array([0, 10, 13, 255, 0]);
  envelope[1].push([{ type: 'attachment', filename: 'test.bin', length: bytes.length }, bytes]);
  await store.push(envelope);
  await store.unshift(await store.shift());
  expect(await store.shift()).toEqual(envelope);
});

test('a failed retry keeps the original deadline', async () => {
  const store = outbox(new IDBFactory(), 'sample', new AbortController().signal);
  const start = Date.now();
  const hour = 60 * 60 * 1000;
  try {
    await store.push(event('early'));
    setSystemTime(start + 23 * hour);
    await store.unshift(await store.shift());
    await store.push(event('later'));
    setSystemTime(start + 25 * hour);
    expect(await store.shift()).toEqual(event('later'));
    expect(await store.shift()).toBeUndefined();
  } finally {
    setSystemTime();
  }
});

test('two tabs claim each queued report once and keep destinations separate', async () => {
  const db = new IDBFactory();
  const first = new AbortController();
  const second = new AbortController();
  const a = outbox(db, 'project-a', first.signal);
  const b = outbox(db, 'project-a', second.signal);
  await a.push(event('one'));
  await a.push(event('two'));
  expect(await outbox(db, 'project-b', second.signal).shift()).toBeUndefined();
  const claims = await Promise.all([a.shift(), b.shift()]);
  expect(claims.map(([header]) => header.event_id).sort()).toEqual(['one', 'two']);
  await b.push(event('three'));
  await a.unshift(claims[0]);
  first.abort();
  expect(await a.shift()).toBeUndefined();
  expect(await b.shift()).toEqual(claims[0]);
  expect(await b.shift()).toEqual(event('three'));
  expect(await b.shift()).toBeUndefined();
});

test('storage limits bound offline retries without blocking reporting', async () => {
  const signal = new AbortController().signal;
  const store = outbox(new IDBFactory(), 'sample', signal);
  await store.push(event('ø'.repeat(128 * 1024)));
  for (let id = 0; id < 31; id++) await store.push(event(String(id)));
  for (let id = 0; id < 30; id++) expect(await store.shift()).toEqual(event(String(id)));
  expect(await store.shift()).toBeUndefined();
  const denied = outbox({ open() { throw new Error('blocked'); } }, 'sample', signal);
  await denied.push(event('denied'));
  expect(await denied.shift()).toBeUndefined();
});
