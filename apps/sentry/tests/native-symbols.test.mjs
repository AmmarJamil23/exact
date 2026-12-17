import { expect, test } from 'bun:test';
import { createHash, randomUUID } from 'node:crypto';
import { checkMapping, checkNative } from '../native-symbols.mjs';

test('native line tables must match the shipped object and architecture', () => {
  const symbol = { arch: 'arm64', fileFormat: 'elf', debugId: randomUUID(), codeId: 'abcd', hasDebugInfo: true };
  const binary = { ...symbol, hasDebugInfo: false };
  expect(checkNative([binary], [symbol])).toEqual([{ arch: 'arm64', debugId: symbol.debugId }]);
  for (const change of [{ arch: 'x86_64' }, { debugId: randomUUID() }, { codeId: 'a' }, { hasDebugInfo: false }]) {
    expect(() => checkNative([binary], [{ ...symbol, ...change }])).toThrow(/debug information/);
  }
  expect(() => checkNative([], [])).toThrow(/architecture/);
});

test('mapping checks bind the sdk uuid and the r8 checksum to the same dex', () => {
  const id = randomUUID();
  const body = 'example.App -> a:\n';
  const hash = createHash('sha256').update(body).digest('hex');
  const header = '# compiler: R8\n# pg_map_id: ' + hash + '\n# pg_map_hash: SHA-256 ' + hash + '\n';
  const mapping = Buffer.from(header + body);
  const dex = Buffer.from(id + '\0~~R8{"pg-map-id":"' + hash + '"}\0');
  expect(checkMapping(id, mapping, dex)).toBe(id);
  expect(() => checkMapping(randomUUID(), mapping, dex)).toThrow(/UUID/);
  expect(() => checkMapping('', mapping, dex)).toThrow(/UUID/);
  expect(() => checkMapping(id, mapping, Buffer.from(id))).toThrow(/marker/);
  expect(() => checkMapping(id, Buffer.from(header + 'wrong'), dex)).toThrow(/checksum/);
  expect(() => checkMapping(id, Buffer.from(body), dex)).toThrow(/marker/);
});
