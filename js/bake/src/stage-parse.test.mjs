import { expect, test } from 'bun:test';
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '../../..');
const fromRoot = createRequire(resolve(root, 'package.json'));
const MODULES = [['typescript.mjs', '__exact_config.mjs'], ...['binding', 'env', 'facts', 'launch_setting', 'portable'].map(name => [`__exact_${name}.mjs`, `__exact_${name}.mjs`])];

// A producer runs typescript.mjs as a copy in a stage under the temp directory (lib.rs `Scratch::new(&temp_dir())`,
// resident.rs `write_config`), where rolldown resolved from the module itself finds no node_modules, and a build
// machine has no network to install one. It hands `configure` rolldown and its parser, resolved from the repository root.
const cases = {
  // A source (`greeting`) whose table is composed with a spread: check parses app.ts.
  'source spreads': ['export interface SourceMap {\n  greeting: { text: string };\n}\n', "const base = { greeting: () => ({ text: 'hi' }) };\nexport const sources = { ...base };\n"],
  // Language model tools: check bundles the sources that name them, then parses them.
  'language model tools': ['export type LanguageModelToolSchemas = [];\n', "import { tool } from '@exact/language-model';\nexport const tools = [tool];\n"],
};
for (const [name, [declaration, app]] of Object.entries(cases)) test(`a staged check reads the app with the rolldown configure was handed: ${name}`, async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-stage-parse-'));
  try {
    const stage = resolve(dir, 'stage');
    mkdirSync(stage);
    for (const [from, to] of MODULES) copyFileSync(resolve(here, from), resolve(stage, to));
    writeFileSync(resolve(stage, 'app.contract.d.ts'), declaration);
    writeFileSync(resolve(stage, 'app.ts'), app);
    writeFileSync(resolve(stage, '__exact_entry.ts'), "export * from './app.ts';\n");
    // The compiler's run is not under test: one that finds nothing to say.
    const tsc = resolve(dir, 'tsc');
    writeFileSync(tsc, '#!/bin/sh\nexit 0\n'); chmodSync(tsc, 0o755);
    const libraries = resolve(dirname(fromRoot.resolve(`@typescript/typescript-${process.platform}-${process.arch}/package.json`)), 'lib');
    const staged = await import(pathToFileURL(resolve(stage, '__exact_config.mjs')).href);
    // configure refuses this bare stage further on; it takes the producer's tools first.
    await staged.configure(stage, false, fromRoot('rolldown/utils').parseSync, false, fromRoot('rolldown').rolldown).catch(() => {});
    const checked = await staged.check(stage, tsc, libraries).then(() => null, error => String(error?.message ?? error));
    expect(checked).toBe(null);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});
