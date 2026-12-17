import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

function inspect(file) {
  const json = execFileSync('bunx', ['sentry@4.8.0', 'debug-files', 'check', '--json', resolve(file)]);
  return JSON.parse(json).objects;
}

export function checkNative(binary, symbols) {
  if (!binary.length || symbols.length !== binary.length) throw new Error('Missing architecture.');
  return binary.map(object => {
    const match = symbols.find(symbol =>
      object.arch === symbol.arch && object.fileFormat === symbol.fileFormat &&
      object.debugId && object.debugId === symbol.debugId && object.codeId === symbol.codeId);
    if (!match?.hasDebugInfo) throw new Error('Missing debug information for ' + object.arch + ' ' + object.debugId);
    return { arch: object.arch, debugId: object.debugId };
  });
}

export function checkMapping(uuid, mapping, dex) {
  if (!/^[a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}$/.test(uuid) ||
      !dex.includes(uuid)) throw new Error('Mapping UUID missing from this DEX.');
  // exact uses the sha-256 of the mapping body as the r8 build marker.
  const header = mapping.subarray(0, 4096).toString('latin1');
  const match = /^# pg_map_id: ([a-f0-9]{64})\n# pg_map_hash: SHA-256 \1\n/m.exec(header);
  if (!match || !dex.includes('"pg-map-id":"' + match[1] + '"')) {
    throw new Error('R8 build marker mismatch.');
  }
  const body = mapping.subarray(match.index + match[0].length);
  if (!body.length || createHash('sha256').update(body).digest('hex') !== match[1]) {
    throw new Error('R8 mapping checksum mismatch.');
  }
  return uuid;
}

if (import.meta.main) {
  const [command, ...args] = process.argv.slice(2);
  if (command === 'check' && args.length === 2) {
    console.log(JSON.stringify(checkNative(inspect(args[0]), inspect(args[1]))));
  } else if (command === 'r8' && args.length === 3) {
    console.log(checkMapping(readFileSync(args[0], 'utf8').trim(), readFileSync(args[1]), readFileSync(args[2])));
  } else {
    throw new Error('Use check <binary> <DWARF file> or r8 <mapping.uuid> <mapping.txt> <classes.dex>');
  }
}
