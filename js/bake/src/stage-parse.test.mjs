import { expect, test } from 'bun:test';
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '../../..');
const MODULES = [['typescript.mjs', '__exact_config.mjs'], ...['binding', 'env', 'facts', 'launch_setting', 'portable'].map(name => [`__exact_${name}.mjs`, `__exact_${name}.mjs`])];

// A producer runs typescript.mjs as a copy in a stage under the temp directory (lib.rs `Scratch::new(&temp_dir())`,
// resident.rs `write_config`), where `createRequire(import.meta.url)` finds no node_modules and a build machine has no
// network to install one. It hands `configure` the parser it resolved from the repository root: the app's sources are
// read with that one.
test('a staged typescript.mjs reads the app\'s sources with the parser configure was handed', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-stage-parse-'));
  try {
    const stage = resolve(dir, 'stage'), app = resolve(dir, 'app');
    mkdirSync(stage); mkdirSync(app);
    for (const [from, to] of MODULES) copyFileSync(resolve(here, from), resolve(stage, to));
    writeFileSync(resolve(app, 'app.contract'), 'screen Home\n');
    writeFileSync(resolve(app, 'app.ts'), "import pad from 'left-pad';\nimport { word } from './word.ts';\nexport const out = pad(word, 4);\n");
    writeFileSync(resolve(app, 'word.ts'), "import { z } from 'zod';\nexport const word = String(z);\n");
    const staged = await import(pathToFileURL(resolve(stage, '__exact_config.mjs')).href);
    const { parseSync } = createRequire(resolve(root, 'package.json'))('rolldown/utils');
    // configure refuses this bare stage further on; the parser is taken first.
    await staged.configure(stage, false, parseSync).catch(() => {});
    expect([...staged.usedPackages(app).names].sort()).toEqual(['left-pad', 'zod']);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});
