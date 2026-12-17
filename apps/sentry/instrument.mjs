import { lstatSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { parseSync } from 'oxc-parser';

// match the entry compiler's standalone grant declaration without evaluating app code.
function grantDeclaration(source) {
  const parsed = parseSync('operations.ts', source);
  const declarations = parsed.program.body
    .filter(node => node.type === 'ExportNamedDeclaration')
    .map(node => node.declaration)
    .filter(node => node?.type === 'VariableDeclaration' && node.kind === 'const' && !node.declare &&
      node.declarations.length === 1 && node.declarations[0].id.name === 'grants');
  const literal = declarations[0]?.declarations[0].init;
  const string = literal?.type === 'Literal' && typeof literal.value === 'string';
  const template = literal?.type === 'TemplateLiteral' && !literal.expressions.length &&
    typeof literal.quasis[0].value.cooked === 'string';
  if (parsed.errors.length || declarations.length !== 1 || !(string || template)) {
    throw new Error('Declare grants as a standalone export const grants with a string literal');
  }
  return 'export const grants = ' + source.slice(literal.start, literal.end) + ';\n\n';
}

export function entryPoint(operations, skip = [], breadcrumbs = false) {
  const ts = new Bun.Transpiler({ loader: 'ts' });
  const exports = ts.scan(operations).exports;
  const grants = exports.includes('grants') ? grantDeclaration(operations) : '';
  const names = exports.filter(name => name !== 'grants').sort();
  if (!names.length) throw new Error('Export named source functions from operations.ts');
  for (const name of names) {
    if (!/^[a-zA-Z_][a-zA-Z_0-9]*$/.test(name) || name === 'default') {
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
  const methods = ['beginTrace', 'captureException', 'finishTrace'];
  if (breadcrumbs) methods.push('addBreadcrumb', 'getBreadcrumbs');
  const output = `// generated from operations.ts. edit the operations and regenerate for export changes.
import {
${methods.map(name => '  ' + name + ' as $' + name + ',').join('\n')}
} from 'local/reporter';
import { reportAction as $report } from './report';
import {
${imports}
} from './operations';

${grants}function $record<T>(name: string, run: () => T | Promise<T>): Promise<T> {
  const recorder = {
${methods.map(name => '    ' + name + ': $' + name + ',').join('\n')}
  };
  return $report(recorder, { name, operation: 'app.source' }, run);
}

${functions.join('\n\n')}
`;
  ts.scan(output);
  return output;
}

export function instrument(app, skip, breadcrumbs) {
  const input = join(app, 'operations.ts');
  if (!lstatSync(input).isFile()) throw new Error('Expected a regular operations.ts file');
  const output = entryPoint(readFileSync(input, 'utf8'), skip, breadcrumbs);
  writeFileSync(join(app, 'app.ts'), output, { flag: 'wx' });
}

if (import.meta.main) {
  const { positionals, values } = parseArgs({
    args: process.argv.slice(2), allowPositionals: true,
    options: { skip: { type: 'string', multiple: true }, breadcrumbs: { type: 'boolean' } },
  });
  if (positionals.length !== 1) {
    throw new Error('Usage: bun instrument.mjs <app-directory> [--breadcrumbs] [--skip <name>]...');
  }
  instrument(positionals[0], values.skip, values.breadcrumbs);
}
