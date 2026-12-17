import { lstatSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { parseArgs } from 'node:util';

// only inspect the public names. app code runs inside exact, never in the build process.
export function entryPoint(operations, skip = []) {
  const ts = new Bun.Transpiler({ loader: 'ts' });
  const names = ts.scan(operations).exports.sort();
  if (!names.length) throw new Error('Export named source functions from operations.ts');
  for (const name of names) {
    if (!/^[a-zA-Z_][a-zA-Z_0-9]*$/.test(name) || name === 'grants' || name === 'default') {
      throw new Error('Use reportAction directly for this entry point: ' + name);
    }
  }
  for (const name of skip) {
    if (!names.includes(name)) throw new Error('Unknown operation: ' + name);
  }
  if (names.every(name => skip.includes(name))) throw new Error('No operations selected');

  // named imports and ordinary functions work with both static web and native admission.
  const imports = names.map(name => '  ' + name + ' as $op_' + name + ',').join('\n');
  const functions = names.map(name => {
    const call = '$op_' + name + '(...args)';
    const body = skip.includes(name) ? call : "$record('" + name + "', () => " + call + ")";
    return `export function ${name}(...args: Parameters<typeof $op_${name}>) {
  return ${body};
}`;
  });
  const output = `// generated from operations.ts. edit the operations and regenerate for export changes.
import { beginTrace as $begin, captureException as $capture, finishTrace as $finish } from 'local/reporter';
import { reportAction as $report } from './report';
import {
${imports}
} from './operations';

function $record<T>(name: string, run: () => T | Promise<T>): Promise<T> {
  const recorder = { beginTrace: $begin, captureException: $capture, finishTrace: $finish };
  return $report(recorder, { name, operation: 'app.source' }, run);
}

${functions.join('\n\n')}
`;
  ts.scan(output);
  return output;
}

export function instrument(app, skip) {
  const input = join(app, 'operations.ts');
  if (!lstatSync(input).isFile()) throw new Error('Expected a regular operations.ts file');
  const output = entryPoint(readFileSync(input, 'utf8'), skip);
  writeFileSync(join(app, 'app.ts'), output, { flag: 'wx' });
}

if (import.meta.main) {
  const { positionals, values } = parseArgs({
    args: process.argv.slice(2), allowPositionals: true,
    options: { skip: { type: 'string', multiple: true } },
  });
  if (positionals.length !== 1) throw new Error('Usage: bun instrument.mjs <app-directory> [--skip <name>]...');
  instrument(positionals[0], values.skip);
}
