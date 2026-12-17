import { createHash, randomUUID } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

export function nativeSymbols(directory, bytecode) {
  const manifest = JSON.parse(readFileSync(join(directory, 'app.bundle.json'), 'utf8'));
  function verified(file, expected) {
    const data = readFileSync(file);
    if (!data.length || createHash('sha256').update(data).digest('hex') !== expected) {
      throw new Error(file + ' does not match the symbol manifest. Rebuild with --map.');
    }
    return data;
  }
  verified(bytecode, manifest.bytecode_sha256);
  const bundle = verified(join(directory, 'app.bundle.mjs'), manifest.bundle_sha256);
  const map = verified(join(directory, 'app.bundle.mjs.map'), manifest.source_map_sha256);
  return { bundle: bundle.toString(), map: JSON.parse(map.toString()) };
}

export function createBuildId(file) {
  const id = randomUUID();
  writeFileSync(file, "export const bundleDebugId: string | null = '" + id + "';\n", { flag: 'wx' });
  return id;
}

export function stageNative(idFile, directory, bytecode, out) {
  const { bundle, map } = nativeSymbols(directory, bytecode);
  const text = readFileSync(idFile, 'utf8');
  const id = /^export const bundleDebugId: string \| null = '([0-9a-f-]{36})';\n$/.exec(text)?.[1];
  if (!id || !bundle.includes(id)) throw new Error('The build identifier is missing from this bundle.');
  const file = 'app.bundle.mjs';
  // append in the upload copy only. inserting before the code would shift frame positions.
  mkdirSync(out, { mode: 0o700 });
  writeFileSync(join(out, file), bundle + '\n//# debugId=' + id + '\n//# sourceMappingURL=' + file + '.map\n');
  writeFileSync(join(out, file + '.map'), JSON.stringify({ ...map, file, debug_id: id }));
}

if (import.meta.main) {
  const [command, ...args] = process.argv.slice(2);
  if (command === 'create' && args.length === 1) createBuildId(args[0]);
  else if (command === 'stage' && args.length === 4) stageNative(...args);
  else throw new Error('Use create <build-id.ts> or stage <build-id.ts> <symbols> <installed.ibc> <new directory>');
}
