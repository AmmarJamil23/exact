// Fixed-path frozen-input snapshots and immutable generation artifact copies
// (LLP 1183.008.007 U6, LLP 1183.009 O7/O11, LLP 1229 D4 Slice 2).
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  chmodSync,
  copyFileSync,
  existsSync,
  lstatSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  readlinkSync,
  realpathSync,
  rmdirSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { dirname, join, relative, resolve, sep } from 'node:path';
import { ownManifest, seedLock } from './new.mjs';
import { assertLock, checkCargo, readGame, sourced } from './line.mjs';

/** A delivery may compile data from dist even when the web page writes elsewhere. */
function collectTree(root, mode, output, dir = root, out = new Map()) {
  const entries = readdirSync(dir, { withFileTypes: true }).sort((a, b) =>
    a.name.localeCompare(b.name),
  );
  for (const entry of entries) {
    const full = join(dir, entry.name);
    const rel = relative(root, full).split(sep).join('/');
    if (rel === output) continue;
    const reserved = rel.toLowerCase();
    if ((reserved === 'engine' || reserved === 'target') &&
        (rel === reserved || lstatSync(join(root, reserved), { throwIfNoEntry: false })?.ino === lstatSync(full).ino)) continue;
    if (entry.isDirectory()) {
      if (mode !== 'existing' && (rel === '.git' || rel === 'node_modules')) continue;
      if (mode === 'preview' && /^(web\/)?dist(-kept)?$/.test(rel)) continue;
      if (mode === 'delivery') out.set(rel + '/', Buffer.alloc(0));
      collectTree(root, mode, output, full, out);
      if (mode === 'existing') out.set(rel, 'directory');
    } else if (mode === 'existing') {
      out.set(rel, entry.isSymbolicLink() ? 'link' : 'file');
    } else if (entry.isFile()) {
      if (entry.name !== '.DS_Store') out.set(rel, readFileSync(full));
    } else if (mode === 'delivery') {
      throw new Error(`cannot freeze ${rel} for delivery; fix: replace the link or special file with an ordinary file`);
    }
  }
  return out;
}

/** Refresh Cargo’s mtime fingerprint when either bytes or executable bits change. */
function writeIfChanged(file, bytes, execute) {
  const current = lstatSync(file, { throwIfNoEntry: false });
  const sameMode = execute === undefined || (current?.mode & 0o111) === execute;
  if (current?.isFile() && sameMode && readFileSync(file).equals(bytes)) return false;
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, bytes);
  if (execute !== undefined) chmodSync(file, 0o644 | execute);
  return true;
}

function ensureSymlink(linkPath, target) {
  const current = lstatSync(linkPath, { throwIfNoEntry: false });
  if (current?.isSymbolicLink() && resolve(dirname(linkPath), readlinkSync(linkPath)) === target) return;
  if (current) rmSync(linkPath, { recursive: true });
  symlinkSync(target, linkPath);
}

/**
 * Captures a consistent snapshot of `game.dir` into the fixed-path `snapshotDir` strictly
 * outside `game/`. Unchanged source files retain their mtime so Cargo's incremental cache stays warm;
 * deleted files are removed; `engine` is kept as a symlink; and workspace-member games
 * (`!game.own`) have their standalone `Cargo.toml`, `rust-toolchain.toml`, and `Cargo.lock`
 * prepared as for a new game so both forms share one locked build path.
 */
export function captureSnapshot(game, snapshotDir, { engineCommit, env = process.env, delivery = false, expected } = {}) {
  const t0 = performance.now();
  const srcDir = resolve(game.dir);
  const dstDir = resolve(snapshotDir);
  mkdirSync(dstDir, { recursive: true });

  const target = join(srcDir, 'target');
  const output = existsSync(target) ? relative(realpathSync(srcDir), realpathSync(target)).split(sep).join('/') : null;
  if (output === '') throw new Error('target points at game source; use a separate Cargo output directory');
  const files = collectTree(srcDir, delivery ? 'delivery' : 'preview', output);
  const engineRoot = realpathSync(game.engine);

  if (!game.own) {
    const commit = engineCommit ?? execFileSync('git', ['-C', engineRoot, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
    const workspace = Bun.TOML.parse(readFileSync(join(engineRoot, 'game/Cargo.toml'), 'utf8'));
    const rawManifest = files.get('Cargo.toml')?.toString('utf8');
    if (!rawManifest) {
      throw new Error(`snapshot source ${srcDir} is missing Cargo.toml`);
    }
    files.set('Cargo.toml', Buffer.from(ownManifest(rawManifest, workspace, commit), 'utf8'));
    const toolchainPath = join(engineRoot, 'rust-toolchain.toml');
    if (existsSync(toolchainPath)) {
      files.set('rust-toolchain.toml', readFileSync(toolchainPath));
    }
    files.delete('Cargo.lock');
  }

  ensureSymlink(join(dstDir, 'engine'), engineRoot);

  const hash = createHash('sha256');
  const record = (path, data, mode) => hash.update(JSON.stringify([path, mode, data.length])).update(data);
  let filesChanged = 0;
  let filesDeleted = 0;

  // Remove the old spelling before writing on a case-insensitive volume.
  for (const [prev, kind] of collectTree(dstDir, 'existing')) {
    const path = join(dstDir, prev);
    if (kind === 'directory') {
      if (!readdirSync(path).length) rmdirSync(path);
    } else if (kind === 'link' || (!files.has(prev) && (game.own || prev !== 'Cargo.lock'))) {
      rmSync(path, { force: true });
      filesDeleted += 1;
    }
  }

  for (const [rel, bytes] of files) {
    const execute = delivery && !rel.endsWith('/') ? lstatSync(join(srcDir, rel)).mode & 0o111 : undefined;
    record(rel, bytes, execute);
    if (rel.endsWith('/')) mkdirSync(join(dstDir, rel), { recursive: true });
    else if (writeIfChanged(join(dstDir, rel), bytes, execute)) filesChanged += 1;
  }

  if (!game.own) {
    // A path dependency can move without changing the workspace lock. Ask
    // Cargo which packages this standalone manifest reaches on each capture.
    const path = join(dstDir, 'Cargo.lock');
    const before = existsSync(path) ? readFileSync(path) : null;
    const frozen = readGame(dstDir);
    checkCargo(frozen.dir, env);
    const packages = seedLock(frozen.dir, engineRoot, env);
    const lock = readFileSync(path);
    const engineLock = readFileSync(join(engineRoot, 'game/Cargo.lock'), 'utf8');
    assertLock(Bun.TOML.parse(lock.toString()).package, Bun.TOML.parse(engineLock).package);
    // The member itself is the one engine package deliberately copied outside the checkout.
    sourced(frozen, packages.filter(p => p.manifest !== frozen.file));
    record('Cargo.lock', lock);
    if (!before?.equals(lock)) filesChanged++;
  }

  const digest = hash.digest('hex');
  if (expected && digest !== expected) throw new Error('game inputs changed during the build; write generated files under OUT_DIR or target');
  return {
    snapshotDir: dstDir,
    manifestPath: join(dstDir, 'Cargo.toml'),
    digest,
    fileCount: game.own ? files.size : files.size + 1,
    filesChanged,
    filesDeleted,
    snapshotMs: Math.round((performance.now() - t0) * 100) / 100,
  };
}

/**
 * Copies built generation outputs into an immutable `genDir` (`LLP 1183.009 O11`), keeping
 * previous generations readable for `back` rollback and post-commit `O9` witness execution.
 * `entries` is an array of `{ from, to }` where `to` is relative to `genDir`.
 */
export function copyGenerationArtifacts(entries, genDir) {
  const outDir = resolve(genDir);
  mkdirSync(outDir, { recursive: true });
  const copied = [];
  for (const { from, to } of entries) {
    const dest = join(outDir, to);
    mkdirSync(dirname(dest), { recursive: true });
    copyFileSync(from, dest);
    copied.push(dest);
  }
  return { genDir: outDir, files: copied };
}
