import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'bun:test';

const source = (await readFile('game/web/wire.mjs', 'utf8')).replaceAll('BRIDGE', 'true');
const codec = new Function(source.replaceAll('export ', '') + '\nreturn { encode, decode, encodedSize };')();
const shapes = ['Bool', 'U8', 'U16', 'U32', 'U64', 'I8', 'I16', 'I32', 'I64', 'F32', 'F64', 'Str', { record: [['count', 'U32'], ['label', 'Str']] }, { variants: [[2, 'Count', [['value', 'U32']]]] }, { option: 'U32' }, { array: [2, 'U32'] }, { seq: 'U32' }];
const values = [true, 255, 65535, 123456, 99n, -128, -32768, -123456, -99n, 1.25, 1.5, '世界', { count: 7, label: 'score' }, { name: 'Count', value: 8 }, 9, [1, 2], [3, 4, 5]];
const fixtures = JSON.parse(await readFile('game/web/tests/fixtures/publication-wire.json', 'utf8'));
function canonical(encoder) {
  for (let i = 0; i < shapes.length; i++) {
    assert.deepEqual([...encoder(values[i], shapes[i])], fixtures[i], 'bytes match the Rust encoder');
    assert.deepEqual(codec.decode(Uint8Array.from(fixtures[i]), shapes[i]), values[i]);
  }
  assert.deepEqual([...encoder(null, { option: 'U32' })], fixtures.at(-1));
}
test('every kind agrees with canonical bytes written by Rust', () => canonical(codec.encode));
test('matching wrong endianness at both ends still fails the Rust fixture', () => {
  const badSource = source.replaceAll(', true)', ', false)');
  const bad = new Function(badSource.replaceAll('export ', '') + '\nreturn { encode, decode };')();
  assert.equal(bad.decode(bad.encode(123456, 'U32'), 'U32'), 123456);
  assert.throws(() => canonical(bad.encode), /bytes match the Rust encoder/);
});
test('malformed values and bytes refuse before they cross', () => {
  assert.throws(() => codec.encode({ count: '7', label: 'score' }, shapes[12]));
  assert.throws(() => codec.decode(new Uint8Array([2]), 'Bool'));
  assert.throws(() => codec.decode(new Uint8Array([1, 0]), 'U8'));
  assert.throws(() => codec.decode(new Uint8Array([1]), 'U32'));
});

test('declared capacities and exact fields refuse before input', () => {
  for (const [value, shape] of [['éé', { str: 3 }], [[1, 2], { seq: 'U8', max: 1 }], [{ count: 1, label: 'x', extra: 0 }, shapes[12]], [1e100, 'F32'], ['', { seq: 'U8' }]]) assert.throws(() => codec.encode(value, shape));
  assert.equal(codec.decode(codec.encode('é', { str: 2 }), { str: 2 }), 'é');
});

test('a payload is measured against the remaining budget before encoding', () => {
  assert.equal(codec.encodedSize({ text: 'é' }, { record: [['text', { str: 3 }]] }, 6), 6);
  assert.throws(() => codec.encodedSize('éé', { str: 3 }, 65536), /capacity/);
  assert.throws(() => codec.encodedSize([1n, 2n], { seq: 'U64', max: 2 }, 19), /budget/);
  assert.throws(() => codec.encodedSize(Array(257).fill(0), { seq: 'U8', max: 256 }, 65536), /capacity/);
});

test('non-finite raw float payloads are refused at admission', () => {
  for (const [bytes, shape] of [[[0, 0, 192, 127], 'F32'], [[0, 0, 0, 0, 0, 0, 240, 127], 'F64']]) assert.throws(() => codec.decode(Uint8Array.from(bytes), shape), /finite/);
});

test('worker codec specialization preserves canonical encoding and strict reading', async () => {
  const { wireMode } = await import('../build.mjs');
  const load = mode => new Function(wireMode(source, mode).replaceAll('export ', '') + '\nreturn { encode, decode };')();
  const writer = load(false), reader = load(true);
  assert.equal(writer.encode.length, 2);
  canonical(writer.encode);
  for (let i = 0; i < shapes.length; i++) assert.deepEqual(reader.decode(Uint8Array.from(fixtures[i]), shapes[i]), values[i]);
  assert.throws(() => reader.decode(Uint8Array.from([0, 0, 192, 127]), 'F32'), /finite/);
  assert.throws(() => reader.decode(Uint8Array.from(fixtures[11]), { str: 3 }), /capacity/);
});

function byteRun(source) {
  let views = 0;
  class Measured extends DataView { constructor(...args) { super(...args); views++; } }
  const { encode, decode, encodedSize } = new Function('DataView', source.replaceAll('export ', '') + '\nreturn { encode, decode, encodedSize };')(Measured);
  for (const n of [0, 23, 45, 8192]) {
    const shape = { seq: 'U8', max: n }, value = Array.from({ length: n }, (_, i) => i & 255);
    views = 0;
    const bytes = encode(value, shape);
    assert.equal(encodedSize(value, shape, n + 4), bytes.length);
    assert.deepEqual([...bytes], [n & 255, n >> 8, 0, 0, ...value]);
    assert.deepEqual(decode(bytes, shape), value);
    assert(views <= 2, 'a view for each length, none per byte');
    assert.throws(() => decode(bytes.subarray(0, bytes.length - 1), shape), /truncated/);
  }
}
test('a byte sequence allocates views for its lengths alone', () => byteRun(source));
test('the byte check catches a return to per-element conversion', () => {
  assert.throws(() => byteRun(source.replaceAll("s.seq === 'U8'", "s.seq === 'never'")), /none per byte/);
});
test('the byte path preserves bounds and integer checks during sizing and encoding', () => {
  const shape = { seq: 'U8', max: 2 };
  for (const value of [NaN, -1, 256, 2.2, '1', 1n, undefined]) {
    assert.throws(() => codec.encode([0, value], shape), /invalid U8/);
    assert.throws(() => codec.encodedSize([0, value], shape, 100), /invalid U8/);
  }
  assert.throws(() => codec.decode(Uint8Array.from([3, 0, 0, 0, 0, 0, 0]), shape), /capacity/);
});

test('a worker writes a message envelope without a view for every payload byte', async () => {
  const { wireMode } = await import('../build.mjs');
  const raw = await readFile('game/web/wire.mjs', 'utf8');
  let views = 0;
  class Measured extends DataView { constructor(...args) { super(...args); views++; } }
  const write = new Function('DataView', wireMode(raw, false).replaceAll('export ', '') + '\nreturn encode;')(Measured);
  const input = { record: [['at','U64'], ['player','U8'], ['kind',{ variants: [
    [5, 'Message', [['0',{record:[['topic','Str'],['payload',{seq:'U8'}]]}]]],
  ] }]] };
  for (const size of [23, 8192]) {
    const payload = Array.from({length:size}, (_, i) => i & 255);
    const event = {at: 83n, player: 1, kind:{name:'Message',0:{topic:'duo',payload}}};
    views = 0;
    assert.deepEqual(write(event, input), codec.encode(event, input));
    assert.equal(views, 5, 'tick, player, variant and the two lengths');
  }
});

test('a byte run that exceeds the payload budget refuses before reading its first element', () => {
  const bytes = Array(262144).fill(0);
  let reads = 0;
  Object.defineProperty(bytes, 0, {get() { reads++; return 0; }});
  assert.throws(() => codec.encodedSize(bytes, {seq:'U8',max:bytes.length}, 65536), /budget/);
  assert.equal(reads, 0);
});

test('the capacity refusal tells the receiver to rebuild a mismatched page', () => {
  assert.throws(() => codec.decode(Uint8Array.of(3,0,0,0), {seq:'U8',max:2}), /fix: rebuild the page/);
});
