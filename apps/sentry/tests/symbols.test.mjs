import { expect, test } from 'bun:test';
import { createHash } from 'node:crypto';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { nativeSymbols } from '../symbols.mjs';

function fixture(run) {
  const directory = mkdtempSync(join(tmpdir(), 'reporter-symbols-'));
  const bytecode = join(directory, 'installed.ibc');
  const bundle = "export function report() { throw new Error(); }\n";
  const map = JSON.stringify({ version: 3, sources: ['app.ts'], names: [], mappings: 'AAAA' });
  const hash = text => createHash('sha256').update(text).digest('hex');
  try {
    writeFileSync(bytecode, 'IBC0-example');
    writeFileSync(join(directory, 'app.bundle.json'), JSON.stringify({
      bundle_sha256: hash(bundle), bytecode_sha256: hash('IBC0-example'), source_map_sha256: hash(map),
    }));
    writeFileSync(join(directory, 'app.bundle.mjs'), bundle);
    writeFileSync(join(directory, 'app.bundle.mjs.map'), map);
    run({ directory, bytecode, bundle, map });
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

test('native symbols require the matching bundle, bytecode and map', () => {
  fixture(({ directory, bytecode, bundle, map }) => {
    expect(nativeSymbols(directory, bytecode)).toEqual({ bundle, map: JSON.parse(map) });
    for (const [path, original] of [
      [bytecode, 'IBC0-example'],
      [join(directory, 'app.bundle.mjs'), bundle],
      [join(directory, 'app.bundle.mjs.map'), map],
    ]) {
      writeFileSync(path, original + ' ');
      expect(() => nativeSymbols(directory, bytecode)).toThrow(/does not match/);
      writeFileSync(path, original);
    }
  });
});
