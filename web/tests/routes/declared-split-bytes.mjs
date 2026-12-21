import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { brotliCompressSync, constants } from 'node:zlib';
import { inlineDevelopment } from '../support/route-scripts.mjs';
import { parseAst } from 'rolldown/parseAst';

const quality = 11;
const window = 22;

function activation(html) {
  const scripts = [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)];
  const script = scripts.at(-1);
  assert.ok(script, 'the fixture publishes an inline activation script');
  const { body } = parseAst(script[1]);
  const fn = body[0]?.expression?.callee;
  assert.ok(body.length === 1 && fn?.type === 'ArrowFunctionExpression' && fn.body.type === 'BlockStatement',
    'activation has one outer function body');
  return [fn.body.body, script.index + '<script>'.length];
}

function one(statements, matches, label) {
  const found = statements.filter(matches);
  assert.equal(found.length, 1, 'activation has one ' + label);
  return found[0];
}

export function withoutDevelopmentHost(html) {
  const [statements, offset] = activation(html);
  // The publisher inserts the host between its tables and the development route opener.
  const first = one(statements, node => node.declarations?.[0]?.id.name === 'hostSlots', 'host table');
  const last = one(statements, ({ expression }) => {
    const left = expression?.left;
    return expression?.operator === '=' && left?.property?.name === 'open' &&
      left.object?.property?.name === 'routeCheck' && left.object.object?.name === 'r';
  }, 'host opener');
  assert.ok(first.end <= last.start, 'the development host range is ordered');
  return html.slice(0, offset + first.start) + html.slice(offset + last.end);
}

export function seedPublication(html, kind) {
  const [statements, offset] = activation(html);
  const name = kind === 'host' ? 'hostOpen' : 'routeRestore';
  const fn = one(statements, node => node.type === 'FunctionDeclaration' && node.id.name === name, name);
  const at = offset + fn.body.start + 1;
  return html.slice(0, at) + ' ' + html.slice(at);
}

export function scriptText(html) {
  return blocks(html, 'script');
}

function blocks(html, kind) {
  return [...html.matchAll(new RegExp('<' + kind + '\\b[^>]*>([\\s\\S]*?)</' + kind + '>', 'g'))]
    .map(([, text]) => text).join('');
}

function measure(text, compress) {
  const bytes = Buffer.byteLength(text);
  if (!compress) return { bytes };
  const brotli = brotliCompressSync(text, {
    params: {
      [constants.BROTLI_PARAM_QUALITY]: quality,
      [constants.BROTLI_PARAM_LGWIN]: window,
    },
  }).length;
  return { bytes, brotli };
}

function read(root, dir, profile, seed) {
  const site = resolve(root, dir, profile);
  let html = readFileSync(resolve(site, 'first/index.html'), 'utf8');
  if (profile === 'dev') html = inlineDevelopment(site, html);
  if ((seed === 'host' && profile === 'dev') || (seed === 'route' && dir === 'price-split')) {
    html = seedPublication(html, seed);
  }
  const parts = { document: html, script: scriptText(html), style: blocks(html, 'style') };
  return Object.fromEntries(Object.entries(parts).map(([name, text]) => [name, measure(text, profile === 'release')]));
}

if (import.meta.main) {
  const [root, seed] = process.argv.slice(2);
  const record = { path: '/first', compression: { quality, window }, profiles: {} };
  for (const [profile, name] of [['dev', 'development'], ['release', 'release']]) {
    const baseline = read(root, 'price-unsplit', profile, seed);
    const split = read(root, 'price-split', profile, seed);
    const delta = Object.fromEntries(Object.entries(split).map(([part, counts]) => [part,
      Object.fromEntries(Object.entries(counts).map(([unit, n]) => [unit, n - baseline[part][unit]])),
    ]));
    record.profiles[name] = { delta };
  }
  console.log(JSON.stringify(record, null, 2));
}
