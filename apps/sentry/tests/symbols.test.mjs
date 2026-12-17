import { expect, test } from 'bun:test';
import { createHash } from 'node:crypto';
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createBuildId, nativeSymbols, stageNative, stageWeb, webSymbols } from '../symbols.mjs';

function fixture(run) {
  const directory = mkdtempSync(join(tmpdir(), 'reporter-symbols-'));
  const bytecode = join(directory, 'installed.ibc');
  const idFile = join(directory, 'build-id.ts');
  const id = createBuildId(idFile);
  const bundle = "export const id = '" + id + "';\n";
  const map = JSON.stringify({ version: 3, sources: ['app.ts'], names: [], mappings: 'AAAA' });
  const hash = text => createHash('sha256').update(text).digest('hex');
  try {
    writeFileSync(bytecode, 'IBC0-example');
    writeFileSync(join(directory, 'app.bundle.json'), JSON.stringify({
      bundle_sha256: hash(bundle), bytecode_sha256: hash('IBC0-example'), source_map_sha256: hash(map),
    }));
    writeFileSync(join(directory, 'app.bundle.mjs'), bundle);
    writeFileSync(join(directory, 'app.bundle.mjs.map'), map);
    run({ directory, bytecode, bundle, map, idFile, id });
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

test('staging keeps line offsets and refuses to reuse an unrelated identifier', () => {
  fixture(({ directory, bytecode, bundle, map, idFile, id }) => {
    const out = join(directory, 'upload');
    const wrong = join(directory, 'other.ts');
    expect(() => createBuildId(idFile)).toThrow();
    createBuildId(wrong);
    expect(() => stageNative(wrong, directory, bytecode, out)).toThrow(/identifier/);
    expect(existsSync(out)).toBe(false);
    stageNative(idFile, directory, bytecode, out);
    expect(readdirSync(out).sort()).toEqual(['app.bundle.mjs', 'app.bundle.mjs.map']);
    const staged = readFileSync(join(out, 'app.bundle.mjs'), 'utf8');
    expect(staged.startsWith(bundle)).toBe(true);
    expect(staged).toContain('//# debugId=' + id);
    const linked = JSON.parse(readFileSync(join(out, 'app.bundle.mjs.map'), 'utf8'));
    expect(linked).toEqual({ ...JSON.parse(map), debug_id: id, file: 'app.bundle.mjs' });
    expect(() => stageNative(idFile, directory, bytecode, out)).toThrow();
    expect(readFileSync(join(directory, 'app.bundle.mjs'), 'utf8')).toBe(bundle);
  });
});

test('web staging accepts only the published asset named and hashed in the build record', () => {
  fixture(({ directory, idFile, id, bundle, map }) => {
    const report = join(directory, 'web.json');
    const sha256 = createHash('sha256').update(bundle).digest('hex');
    const name = 'app.' + sha256.slice(0, 12) + '.mjs';
    const file = join(directory, name);
    const out = join(directory, 'upload');
    const record = { sha256, map: JSON.parse(map) };
    const save = () => writeFileSync(report, JSON.stringify({
      result: { app_source_maps: { ['assets/' + name]: record } },
    }));
    save();
    expect(() => webSymbols(report, 'app.000000000000.mjs')).toThrow(/matching/);
    writeFileSync(file, bundle + ' ');
    expect(() => stageWeb(idFile, report, file, out)).toThrow(/does not match/);
    writeFileSync(file, bundle);
    record.map.sourcesContent = ['private'];
    save();
    expect(() => stageWeb(idFile, report, file, out)).toThrow(/source text/);
    expect(existsSync(out)).toBe(false);
    delete record.map.sourcesContent;
    save();
    expect(webSymbols(report, file)).toEqual({ bundle, map: record.map });
    stageWeb(idFile, report, file, out);
    expect(readdirSync(out).sort()).toEqual([name, name + '.map']);
    expect(JSON.parse(readFileSync(join(out, name + '.map'), 'utf8')).debug_id).toBe(id);
    expect(readFileSync(file, 'utf8')).toBe(bundle);
  });
});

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
