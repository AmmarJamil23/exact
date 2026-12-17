import { createHash, randomUUID } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';

function verified(file, expected) {
  const data = readFileSync(file);
  if (!data.length || createHash('sha256').update(data).digest('hex') !== expected) {
    throw new Error(file + ' does not match the symbol manifest. Rebuild with --map.');
  }
  return data;
}

export function webSymbols(report, asset) {
  const file = basename(asset);
  const record = JSON.parse(readFileSync(report, 'utf8')).result?.app_source_maps?.['assets/' + file];
  if (!/^app\.[0-9a-f]{12}\.mjs$/.test(file) || !record?.map || !record.sha256?.startsWith(file.slice(4, 16))) {
    throw new Error('No matching web app map. Rebuild with --map --json.');
  }
  return { bundle: verified(asset, record.sha256).toString(), map: record.map };
}

export function nativeSymbols(directory, bytecode, recordedDigest) {
  const manifest = JSON.parse(readFileSync(join(directory, 'app.bundle.json'), 'utf8'));
  if (recordedDigest !== undefined && manifest.bytecode_sha256 !== recordedDigest) {
    throw new Error('The recording is from a different build. Use the matching bytecode and map.');
  }
  verified(bytecode, manifest.bytecode_sha256);
  const bundle = verified(join(directory, 'app.bundle.mjs'), manifest.bundle_sha256);
  const map = verified(join(directory, 'app.bundle.mjs.map'), manifest.source_map_sha256);
  return { bundle: bundle.toString(), map: JSON.parse(map.toString()) };
}

// the compiler records both state and mutations as slots. verify the declaration in the
// supplied source before returning a location. never open a path taken from the map.
export function contractLocation(mapFile, plan, source, kind, subject) {
  const map = JSON.parse(readFileSync(mapFile, 'utf8'));
  verified(plan, map.digest);
  const group = kind === 'mutation' ? map.slots : kind === 'resource' ? map.resources : null;
  if (!group || !/^[A-Za-z_][A-Za-z_0-9]{0,127}$/.test(subject) || !Object.hasOwn(group, subject)) {
    throw new Error('Expected the name of a mapped resource or mutation.');
  }
  const { file, line, col, component } = group[subject];
  const record = map.sources.find(entry => entry.file === file);
  if (!record || ![line, col].every(n => Number.isSafeInteger(n) && n > 0)) {
    throw new Error('Missing Contract source location.');
  }
  const text = verified(source, record.sha256).toString();
  const declaration = text.split('\n')[line - 1]?.slice(col - 1);
  const match = /^(resource|mutation)[ \t]+([A-Za-z_]\w*)\b/.exec(declaration ?? '');
  if (!match || match[1] !== kind || match[2] !== subject) {
    throw new Error('The source at that location does not declare this request.');
  }
  return { filename: basename(source), component, lineno: line, colno: col };
}

export function createBuildId(file) {
  const id = randomUUID();
  writeFileSync(file, "export const bundleDebugId: string | null = '" + id + "';\n", { flag: 'wx' });
  return id;
}

export function stageNative(idFile, directory, bytecode, out) {
  stage(idFile, nativeSymbols(directory, bytecode), 'app.bundle.mjs', out);
}

export function stageWeb(idFile, report, asset, out) {
  stage(idFile, webSymbols(report, asset), basename(asset), out);
}

function stage(idFile, { bundle, map }, file, out) {
  const text = readFileSync(idFile, 'utf8');
  const id = /^export const bundleDebugId: string \| null = '([0-9a-f-]{36})';\n$/.exec(text)?.[1];
  if (!id || !bundle.includes(id)) throw new Error('The build identifier is missing from this bundle.');
  if (map.version !== 3 || map.sourcesContent) throw new Error('Expected a version 3 map without source text.');
  // append in the upload copy only. inserting before the code would shift frame positions.
  mkdirSync(out, { mode: 0o700 });
  writeFileSync(join(out, file), bundle + '\n//# debugId=' + id + '\n//# sourceMappingURL=' + file + '.map\n');
  writeFileSync(join(out, file + '.map'), JSON.stringify({ ...map, file, debug_id: id }));
}

if (import.meta.main) {
  const [command, ...args] = process.argv.slice(2);
  if (command === 'create' && args.length === 1) createBuildId(args[0]);
  else if (command === 'stage' && args.length === 4) stageNative(...args);
  else if (command === 'stage-web' && args.length === 4) stageWeb(...args);
  else throw new Error('Use create <build-id.ts>, stage <build-id.ts> <symbols> <installed.ibc> <new directory> or stage-web <build-id.ts> <build.json> <asset.mjs> <new directory>');
}
