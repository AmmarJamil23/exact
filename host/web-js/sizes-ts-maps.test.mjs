import { beforeAll, test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { webCompiler } from './module.mjs';
import { compilerCargo } from '../../scripts/tools.mjs';
import { builtFile } from './content-names.mjs';

const ROOT = resolve(import.meta.dir, '../..');
beforeAll(() => {
  mkdirSync(resolve(ROOT, 'target'), { recursive: true });
  const compiler = webCompiler();
  if (compiler.cmd === 'cargo') {
    const cargo = compilerCargo('build', process.env, process.env.CARGO_TARGET_DIR, { pkg: 'exact-web-js' });
    const built = spawnSync(cargo.cmd, cargo.pre, { cwd: ROOT, env: cargo.env, encoding: 'utf8' });
    if (built.status !== 0) throw new Error(built.stderr || built.error?.message || 'cargo build -p exact-web-js failed');
    compiler.done?.();
  }
}, 300_000);

// A size report maps the app's own TypeScript to its lines: a build that lowered it without a map left all of its bytes
// unmapped, and one that kept only the lowering's map put each line after the injected ts-fetch imports on an earlier one.
test('--sizes maps the app\'s own TypeScript to its source lines past the injected imports', () => {
  const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
  const dir = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-ts-sizes-'))), dist = resolve(dir, 'dist');
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'TsSizes', app: { id: 'test.exact.tssizes', name: 'TsSizes' }, rust: false }));
    writeFileSync(resolve(dir, 'app.contract'), 'component App\n  resource copy = loadCopy("en") as shape string\n  view\n    text copy\n');
    // Date and fetch are injected as imports at the top of this module (scopedModule).
    const helper = ['export const say = async (lang: string): Promise<string> => {', '  const at = Date.now();', '  const r = await fetch(`https://example.test/${lang}`);',
      "  return `${lang}:${at}:${r.status}:HELPER_MARKER_${'b'.repeat(40)}`;", '};', ''];
    writeFileSync(resolve(dir, 'helper-module.ts'), helper.join('\n'));
    writeFileSync(resolve(dir, 'app.ts'), "import { say } from './helper-module';\nexport const grants = 'net.fetch https://example.test';\nexport const answer = async (_source: string, [lang]: [string]) => say(lang);\n");
    const built = spawnSync(process.execPath, ['host/web-js/build.mjs', 'ts-sizes', '--out', dist, '--production', '--render', 'none', '--sizes'], { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir, EXACT_KEEP_SIZES_MAP: '1' }, encoding: 'utf8' });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    const report = built.stdout.split('Minified bytes by source module\n')[1].split('\n').filter(line => /^  \d+ B  /.test(line));
    expect(report.some(line => line.endsWith('helper-module.ts')), report.join('\n')).toBe(true);
    const entry = builtFile(dist, 'app.js'), code = readFileSync(resolve(dist, entry), 'utf8'), map = JSON.parse(readFileSync(resolve(dist, entry + '.map'), 'utf8'));
    const digits = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
    const vlq = (s, i) => { let v = 0, shift = 0, d; do { d = digits.indexOf(s[i++]); v += (d & 31) << shift; shift += 5; } while (d & 32); return [v & 1 ? -(v >> 1) : v >> 1, i]; };
    const at = code.indexOf('HELPER_MARKER'), lineStart = code.lastIndexOf('\n', at) + 1, line = code.slice(0, at).split('\n').length - 1;
    let source = 0, original = 0, found = null;
    map.mappings.split(';').forEach((segments, l) => {
      let column = 0;
      for (const segment of segments.split(',').filter(Boolean)) {
        let i = 0, v;
        [v, i] = vlq(segment, i); column += v;
        if (i >= segment.length) continue;
        [v, i] = vlq(segment, i); source += v;
        [v, i] = vlq(segment, i); original += v;
        if (l === line && lineStart + column <= at) found = [map.sources[source], original];
      }
    });
    expect(found?.[0]).toEndWith('helper-module.ts');
    expect(helper[found[1]]).toContain('HELPER_MARKER');
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 120000);
