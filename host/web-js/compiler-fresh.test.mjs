// Whether the web compiler a build would reuse is fresh (module.mjs `freshCompiler`): its dep-info's sources, the
// manifests of the crates they are in and the workspace lockfile, found beside a Windows .exe too.
import { test, expect } from 'bun:test';
import { mkdirSync, mkdtempSync, rmSync, statSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, resolve } from 'node:path';
import { buildScriptDir, crateDir, depInfoOf, fresh, freshCompiler, webCompiler } from './module.mjs';

test('compiler reuse is invalidated by dependency manifests and the workspace lockfile', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-compiler-fresh-'));
  const product = resolve(dir, 'compiler'), crate = resolve(dir, 'dep'), source = resolve(crate, 'src/lib.rs');
  const lock = resolve(import.meta.dir, '../../Cargo.lock'), previous = statSync(lock), fast = process.env.EXACT_WEB_COMPILER;
  try {
    mkdirSync(resolve(crate, 'src'), { recursive: true });
    writeFileSync(source, 'pub fn run() {}'); writeFileSync(resolve(crate, 'Cargo.toml'), `[package]\nname="fixture"\nversion="0.1.0"\nworkspace=${JSON.stringify(resolve(import.meta.dir, '../..'))}\n`);
    expect(crateDir(source)).toBe(crate);
    const built = Date.now() / 1000 + 10;
    for (const path of [`${product}.exe`, product]) {
      writeFileSync(path, 'compiler fixture', { mode: 0o755 });
      writeFileSync(`${product}.d`, `${path}: ${source}\n`);
      utimesSync(path, built, built);
      process.env.EXACT_WEB_COMPILER = path;
      expect(freshCompiler(path)).toBe(true); expect(webCompiler().cmd).toBe(path);
    }
    for (const input of [resolve(crate, 'Cargo.toml'), lock]) {
      utimesSync(input, built + 1, built + 1);
      expect(fresh(product, `${product}.d`)).toBe(false);
      expect(freshCompiler(product)).toBe(false); expect(webCompiler().cmd).not.toBe(product);
      utimesSync(input, built - 1, built - 1);
    }
  } finally {
    utimesSync(lock, previous.atime, previous.mtime);
    if (fast === undefined) delete process.env.EXACT_WEB_COMPILER; else process.env.EXACT_WEB_COMPILER = fast;
    rmSync(dir, { recursive: true, force: true });
  }
});

test('compiler dependency paths follow Cargo on Unix and Windows', () => {
  expect(depInfoOf('C:\\t\\debug\\exact-web-js.exe')).toBe('C:\\t\\debug\\exact-web-js.d');
  expect(depInfoOf('/t/debug/exact-web-js')).toBe('/t/debug/exact-web-js.d');
  expect(crateDir('C:\\w\\Cargo.lock')).toBe(null);
  // A build script's output is no crate's source, even under a checkout or app folder named `src`.
  expect(crateDir('/a/exact/src/target/release/build/data/0123456789abcdef/out/shapes.rs')).toBe(null);
  expect(crateDir('C:\\a\\exact\\src\\target\\release\\build\\data\\0123456789abcdef\\out\\shapes.rs')).toBe(null);
  expect(buildScriptDir('/t/debug/build/kernel/0123456789abcdef/out/tables.rs')).toBe('/t/debug/build/kernel/0123456789abcdef');
  expect(buildScriptDir('C:\\t\\debug\\build\\kernel\\0123456789abcdef\\out\\tables.rs')).toBe('C:\\t\\debug\\build\\kernel\\0123456789abcdef');
});

test('compiler freshness includes a dependency workspace manifest and lockfile', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-module-fresh-'));
  const product = resolve(dir, 'module.wasm'), crate = resolve(dir, 'dep'), workspace = resolve(dir, 'workspace');
  try {
    mkdirSync(resolve(crate, 'src'), { recursive: true }); mkdirSync(workspace);
    const source = resolve(crate, 'src/lib.rs'), manifest = resolve(workspace, 'Cargo.toml'), lock = resolve(workspace, 'Cargo.lock');
    writeFileSync(source, '');
    writeFileSync(resolve(crate, 'Cargo.toml'), '[package]\nname="fixture"\nworkspace="../workspace"\n');
    writeFileSync(manifest, '[workspace]\n'); writeFileSync(lock, '');
    writeFileSync(product, ''); writeFileSync(`${product}.d`, `${product}: ${source}\n`);
    const built = Date.now() / 1000 + 10;
    utimesSync(product, built, built);
    expect(fresh(product, `${product}.d`)).toBe(true);
    for (const path of [resolve(crate, 'Cargo.toml'), manifest, lock]) {
      utimesSync(path, built + 1, built + 1);
      expect(fresh(product, `${product}.d`)).toBe(false);
      utimesSync(path, built - 1, built - 1);
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('a backdated product stays fresh over build-script outputs written before its dep-info', () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-backdated-fresh-'));
  try {
    const product = resolve(dir, 'compiler'), dep = `${product}.d`;
    const crate = resolve(dir, 'dep'), source = resolve(crate, 'src/lib.rs'), table = resolve(crate, 'schema.json');
    const buildOut = resolve(dir, 'build/target/debug/build/fixture/0123456789abcdef/out'), generated = resolve(buildOut, 'schema.rs');
    mkdirSync(resolve(crate, 'src'), { recursive: true });
    mkdirSync(buildOut, { recursive: true });
    writeFileSync(resolve(crate, 'Cargo.toml'), "[package]\nname='fixture'\nversion='0.1.0'\n");
    writeFileSync(source, ''); writeFileSync(table, '{}'); writeFileSync(generated, '');
    mkdirSync(resolve(buildOut, '../run'));
    writeFileSync(resolve(buildOut, '../run/stdout'), 'cargo:rerun-if-changed=schema.json\n');
    // The build directory names the package but two versions can watch the same relative path.
    const second = resolve(dir, 'dep2'), other = resolve(second, 'src/lib.rs'), schema = resolve(second, 'schema.json');
    mkdirSync(dirname(other), { recursive: true });
    writeFileSync(resolve(second, 'Cargo.toml'), '[package]\nname="fixture"\nversion="0.2.0"\n');
    writeFileSync(other, ''); writeFileSync(schema, '{}');
    writeFileSync(product, ''); writeFileSync(dep, `${product}: ${other} ${source} ${generated}\n`);
    const started = Date.now() / 1000 + 10;
    for (const p of [resolve(crate, 'Cargo.toml'), source, table]) utimesSync(p, started - 5, started - 5);
    utimesSync(product, started, started);
    utimesSync(generated, started + 2, started + 2);
    utimesSync(dep, started + 4, started + 4);
    expect(fresh(product, dep)).toBe(true);
    // An edit to a rerun-if-changed source during the build invalidates the product.
    for (const input of [table, schema]) {
      utimesSync(input, started + 1, started + 1);
      expect(fresh(product, dep)).toBe(false);
      utimesSync(input, started - 5, started - 5);
      expect(fresh(product, dep)).toBe(true);
    }
    // An absolute watch needs no crate source in the dep-info.
    writeFileSync(dep, `${product}: ${generated}\n`);
    utimesSync(dep, started + 4, started + 4);
    expect(fresh(product, dep)).toBe(false);
    writeFileSync(resolve(buildOut, '../run/stdout'), `cargo:rerun-if-changed=${table}\n`);
    expect(fresh(product, dep)).toBe(true);
    // A build-script output rewritten after the build finished invalidates the product.
    utimesSync(generated, started + 5, started + 5);
    expect(fresh(product, dep)).toBe(false);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});
