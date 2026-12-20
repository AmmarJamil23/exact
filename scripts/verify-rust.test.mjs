// Tests for `scripts/verify-rust.mjs` (#2696): formatting, clippy, and unit tests
// for an app's own Rust crates via `verify` and `bun exact.mjs test rust`.
import assert from 'node:assert/strict';
import { test } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { createApp } from '../game/new.mjs';
import { ownRustCrates, rustVerify } from './verify-rust.mjs';
import { resolveApp } from './app.mjs';
import { ensureShells } from './app-shells.mjs';
import { linkCheckout } from './paths.mjs';

const ROOT = realpathSync(resolve(import.meta.dir, '..'));
const fixtureEnv = { ...process.env, EXACT: ROOT, EXACT_FEEDBACK: '0' };

function runApp(dir, args, env = fixtureEnv) {
  return spawnSync(process.execPath, [resolve(dir, 'exact.mjs'), ...args], { cwd: dir, env, encoding: 'utf8' });
}

function workspaceMember(dir, member, workspace) {
  const crate = resolve(dir, member);
  mkdirSync(crate, { recursive: true });
  writeFileSync(resolve(crate, 'Cargo.toml'), `[package]
name = "rustapp-${member}"
version = "0.1.0"
edition = "2021"
workspace = "../.exact/${workspace}"
build = false
[lib]
path = "lib.rs"
`);
  writeFileSync(resolve(crate, 'lib.rs'), '#[test]\nfn runs() {}\n');
}

function makeApp(parent, name, options) {
  const dir = resolve(parent, name);
  createApp(dir, options);
  return dir;
}

test('pure TypeScript apps report no own Rust crates and skip rustVerify', async () => {
  const parent = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-verify-rust-ts-')));
  try {
    const dir = makeApp(parent, 'tsapp');
    assert.deepEqual(ownRustCrates(dir), []);
    const app = resolveApp(dir);
    const run = rustVerify(app, { strict: true });
    assert.equal(await run.done, null);
    const cli = runApp(dir, ['test', 'rust']);
    assert.equal(cli.status, 2, cli.stdout + cli.stderr);
    assert.match(cli.stderr, /no authored Rust crates/);

    // Without a device leg only the semantics check needs Cargo.
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ ...app.manifest, deploy: undefined, host: { macos: {} } }));
    const verify = runApp(dir, ['verify', '--json'], { ...fixtureEnv, PATH: dir, CARGO_HOME: parent });
    assert.equal(verify.status, 1, verify.stdout + verify.stderr);
    const { host, semantics } = JSON.parse(verify.stdout);
    assert.equal(host, null);
    assert.equal(semantics.exit, 1);
    assert.match(semantics.output, /cargo/i);
  } finally {
    rmSync(parent, { recursive: true, force: true });
  }
});

test('Rust checks settle generated locks and report failures across workspaces (#3684)', async () => {
  const parent = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-verify-rust-locks-')));
  try {
    const dir = makeApp(parent, 'rustapp', { rust: true, with: ['ios'] });
    const env = fixtureEnv;
    // Keep both workspace graphs, with no build dependencies for the crates being tested.
    workspaceMember(dir, 'data', 'shells');
    workspaceMember(dir, 'gpu', 'gpu');
    const { workspace } = ensureShells(dir);
    const shellLock = resolve(workspace, 'Cargo.lock');
    const locked = spawnSync('cargo', ['update', '--workspace', '--offline'], { cwd: workspace, env, encoding: 'utf8' });
    assert.equal(locked.status, 0, locked.stderr || locked.error?.message);
    const derived = readFileSync(shellLock, 'utf8');
    const cargoHome = resolve(parent, 'cargo-home');
    const index = resolve(env.CARGO_HOME ?? resolve(homedir(), '.cargo'), 'registry/index');
    mkdirSync(resolve(cargoHome, 'registry'), { recursive: true });
    symlinkSync(index, resolve(cargoHome, 'registry/index'), 'junction');
    const cli = runApp(dir, ['test', 'rust'], { ...env, CARGO_HOME: cargoHome, CARGO_NET_OFFLINE: 'true' });
    assert.equal(cli.status, 0, cli.stdout + cli.stderr);
    assert.equal(readFileSync(shellLock, 'utf8'), derived);

    const appleManifest = resolve(workspace, 'apple/Cargo.toml');
    const current = readFileSync(appleManifest, 'utf8');
    writeFileSync(appleManifest, current + '\n# stale generated manifest\n');
    const cold = runApp(dir, ['test', 'rust'], { ...env, CARGO_HOME: resolve(parent, 'empty-cargo-home'), CARGO_NET_OFFLINE: 'true' });
    assert.equal(cold.status, 1, cold.stdout + cold.stderr);
    assert.match(cold.stderr, /no matching package named/);
    assert.equal(readFileSync(appleManifest, 'utf8'), current);
    assert.ok(readFileSync(shellLock, 'utf8') === derived, cold.stderr);

    const seed = readFileSync(resolve(ROOT, 'Cargo.lock'));
    writeFileSync(resolve(dir, 'Cargo.lock'), derived);
    writeFileSync(resolve(dir, 'Cargo.gpu.lock'), seed);
    writeFileSync(resolve(dir, 'data/lib.rs'), '#[test]\nfn runs(){assert_eq!(1, 2, "data test failed");}\n');
    const failed = await rustVerify(resolveApp(dir), { strict: true }).done;
    assert.equal(failed.exit, 1);
    assert.equal(failed.fmt.ok, false, failed.lines.join('\n'));
    const lines = failed.lines.join('\n');
    assert.match(lines, /data test failed/);
    assert.match(lines, /cannot update the lock file .*\.exact[/\\]gpu[/\\]Cargo\.lock/);

    const failedCli = runApp(dir, ['test', 'rust'], env);
    assert.equal(failedCli.status, 1, failedCli.stdout + failedCli.stderr);
    assert.match(failedCli.stderr, /formatting differs/);
    assert.match(failedCli.stdout, /data test failed/);
    assert.match(failedCli.stderr, /cannot update the lock file .*\.exact[/\\]gpu[/\\]Cargo\.lock/);

    rmSync(resolve(dir, 'Cargo.gpu.lock'));
    const gpuManifest = resolve(dir, 'gpu/Cargo.toml');
    const helper = resolve(dir, 'gpu/helper');
    mkdirSync(helper);
    writeFileSync(resolve(helper, 'Cargo.toml'), '[package]\nname = "helper"\nversion = "0.1.0"\nedition = "2021"\n[lib]\npath = "lib.rs"\n');
    writeFileSync(resolve(helper, 'lib.rs'), '');
    writeFileSync(gpuManifest, `${readFileSync(gpuManifest, 'utf8')}\n[dependencies]\nhelper = { path = "helper", features = ["missing-feature"] }\n`);
    writeFileSync(resolve(dir, 'data/lib.rs'), '#[test]\nfn runs() {}\n');
    writeFileSync(resolve(dir, 'gpu/lib.rs'), '#[test]\nfn runs( ){}\n');
    const setup = await rustVerify(resolveApp(dir), { strict: true }).done;
    assert.match(setup.lines.join('\n'), /\.exact[/\\]gpu[/\\]Cargo\.toml: cargo update --workspace[^]*missing-feature/);
    assert.equal(setup.fmt.ok, false, setup.lines.join('\n'));
    assert.match(setup.fmt.output, /fn runs\( \)\{\}/);
    assert.equal(setup.clippy.ok, false);
    assert.match(setup.clippy.output, /blocked for rustapp-gpu/);
    const blockedCli = runApp(dir, ['test', 'rust'], env);
    assert.equal(blockedCli.status, 1, blockedCli.stdout + blockedCli.stderr);
    assert.match(blockedCli.stderr, /test rust \(rustapp-gpu\): formatting differs[^]*cargo update --workspace/);
  } finally { rmSync(parent, { recursive: true, force: true }); }
}, 180_000);

test('GPU-only Rust checks hold the selected checkout until Cargo finishes (#3684)', async () => {
  const parent = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-verify-gpu-lease-')));
  try {
    const dir = makeApp(parent, 'rustapp'), next = resolve(parent, 'next-exact');
    workspaceMember(dir, 'gpu', 'gpu');
    mkdirSync(resolve(next, 'scripts'), { recursive: true });
    writeFileSync(resolve(next, 'scripts/app-cli.mjs'), '');
    const gpu = resolve(dir, '.exact/gpu');
    const run = rustVerify(resolveApp(dir), { strict: true });
    try { assert.throws(() => linkCheckout(dir, undefined, next), /Stop that build or dev loop/); }
    finally {
      const verified = await run.done;
      assert.equal(verified.exit, 0, verified.lines.join('\n'));
    }
    assert.equal(existsSync(resolve(dir, '.exact/shells')), false);
    assert.equal(linkCheckout(dir, undefined, next).retargeted, true);
    const manifest = resolve(gpu, 'Cargo.toml'), lock = resolve(gpu, 'Cargo.lock');
    const selected = readFileSync(manifest, 'utf8') + '\n# generated by the selected checkout\n';
    const selectedLock = readFileSync(lock, 'utf8') + '\n# resolved by the selected checkout\n';
    writeFileSync(manifest, selected);
    writeFileSync(lock, selectedLock);
    const stale = await rustVerify(resolveApp(dir), { strict: true }).done;
    assert.equal(stale.exit, 1);
    assert.match(stale.lines.join('\n'), /From the app, run `EXACT=.* bun exact.mjs <verb>`/);
    assert.equal(readFileSync(manifest, 'utf8'), selected);
    assert.equal(readFileSync(lock, 'utf8'), selectedLock);
    assert.equal(linkCheckout(dir, undefined, ROOT).retargeted, true);
  } finally { rmSync(parent, { recursive: true, force: true }); }
}, 60_000);

test('Rust checks refuse alternate spellings of generated workspace membership (#3684)', async () => {
  const parent = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-verify-workspace-path-')));
  try {
    const dir = makeApp(parent, 'rustapp', { rust: true }), next = resolve(parent, 'next-exact');
    workspaceMember(dir, 'data', 'shells');
    ensureShells(dir);
    mkdirSync(resolve(next, 'scripts'), { recursive: true });
    writeFileSync(resolve(next, 'scripts/app-cli.mjs'), '');
    linkCheckout(dir, undefined, next);
    workspaceMember(dir, 'data', './shells');
    const result = await rustVerify(resolveApp(dir), { strict: true }).done;
    assert.equal(result.exit, 1, result.lines.join('\n'));
    assert.match(result.lines.join('\n'), /workspace = "\.\.\/\.exact\/shells"/);
  } finally { rmSync(parent, { recursive: true, force: true }); }
}, 60_000);

test('rustVerify and `test rust` format, lint, and unit-test a --rust app data crate (#2696)', async () => {
  const parent = realpathSync(mkdtempSync(resolve(tmpdir(), 'exact-verify-rust-')));
  try {
    const dir = makeApp(parent, 'rustapp', { rust: true });
    const crates = ownRustCrates(dir);
    assert.deepEqual(crates.map((c) => c.name), ['rustapp-data']);

    // Add a passing unit test to data/src/lib.rs.
    const libPath = resolve(dir, 'data/src/lib.rs');
    const cleanSource = `${readFileSync(libPath, 'utf8')}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greeting_answers_name() {
        let mut src = Rustapp;
        let out = src.query("greeting", &[Value::str("Exact")]).unwrap();
        assert_eq!(
            out,
            Greeting {
                text: "Hello from Exact.".into(),
            }
            .to_value()
        );
    }
}
`;
    writeFileSync(libPath, cleanSource);

    // 1. Clean pass under both `test rust` and `rustVerify`.
    const cleanCli = runApp(dir, ['test', 'rust']);
    assert.equal(cleanCli.status, 0, cleanCli.stdout + cleanCli.stderr);

    const app = resolveApp(dir);
    const cleanRes = await rustVerify(app, { strict: true }).done;
    assert.equal(cleanRes.problems, 0, JSON.stringify(cleanRes));
    assert.equal(cleanRes.exit, 0);
    assert.match(cleanRes.summary, /rust \(rustapp-data\): clean/);

    // 2. Unformatted file + clippy warning: non-strict reports problems with exit 0; strict and `test rust` exit 1.
    const messySource = cleanSource
      .replace('let mut src = Rustapp;', 'let mut src=Rustapp;')
      .replace('Ok(Greeting {', 'return Ok(Greeting {')
      .replace('.to_value())', '.to_value());');
    writeFileSync(libPath, messySource);

    const nonStrict = await rustVerify(app, { strict: false }).done;
    assert.equal(nonStrict.fmt.ok, false);
    assert.equal(nonStrict.clippy.ok, false);
    assert.equal(nonStrict.test.ok, true);
    assert.equal(nonStrict.problems, 2);
    assert.equal(nonStrict.exit, 0);

    const strictRes = await rustVerify(app, { strict: true }).done;
    assert.equal(strictRes.exit, 1);

    const messyCli = runApp(dir, ['test', 'rust']);
    assert.equal(messyCli.status, 1);

    // 3. Failing unit test: fails both non-strict verify and `test rust`.
    writeFileSync(libPath, cleanSource.replace('"Hello from Exact."', '"Wrong"'));
    const failing = await rustVerify(app, { strict: false }).done;
    assert.equal(failing.test.ok, false);
    assert.equal(failing.exit, 1);
  } finally {
    rmSync(parent, { recursive: true, force: true });
  }
}, 240_000);
