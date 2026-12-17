import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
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
