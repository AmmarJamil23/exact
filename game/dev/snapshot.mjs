// Fixed-path frozen-input snapshots and immutable generation artifact copies
// (LLP 1183.008.007 U6, LLP 1183.009 O7/O11, LLP 1229 D4 Slice 2).
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import * as fs from 'node:fs';
import { dirname, join, relative, resolve, sep } from 'node:path';
import { ownManifest, seedLock } from './new.mjs';
import { assertLock, checkCargo, readGame, sourced } from './line.mjs';

export const engineHead = engineRoot => execFileSync('git', ['-C', engineRoot, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();

export function ignoredPreview(path) {
  const rel = path.replace(/^tests\/(target|engine|dist|dist-kept)(\/|$)/, '');
  return /(?:^|\/)(?:(?:target|dist|dist-kept|node_modules|\.git|engine)\/|\.DS_Store(?:\/|$))/.test(rel);
}

/** A delivery may compile data from dist even when the web page writes elsewhere. */
function collectTree(root, mode, output, dir = root, out = new Map()) {
  const entries = fs.readdirSync(dir, { withFileTypes: true }).sort((a, b) =>
    a.name.localeCompare(b.name),
  );
  for (const entry of entries) {
    const full = join(dir, entry.name);
    const rel = relative(root, full).split(sep).join('/');
    if (rel === output) continue;
    if (mode !== 'existing' && (rel === '.git' || rel === 'node_modules' || entry.name === '.DS_Store')) continue;
    const lower = rel.toLowerCase();
    const known = lower === 'engine' || lower === 'target' || (mode === 'preview' && lower === 'page.mjs');
    const reserved = known && rel !== lower && fs.lstatSync(join(root, lower), { throwIfNoEntry: false })?.ino === fs.lstatSync(full).ino ? lower : rel;
    if (reserved === 'engine' || reserved === 'target') continue;
    if (mode === 'preview' && reserved === 'page.mjs' && !entry.isFile()) throw new Error('page.mjs must be an ordinary file');
    if (entry.isDirectory()) {
      if (mode === 'preview' && ignoredPreview(rel + '/')) continue;
      if (mode === 'delivery') out.set(rel + '/', Buffer.alloc(0));
      collectTree(root, mode, output, full, out);
      if (mode === 'existing') out.set(rel, 'directory');
    } else if (mode === 'existing') {
      out.set(rel, entry.isSymbolicLink() ? 'link' : 'file');
    } else if (entry.isFile()) {
      out.set(rel, fs.readFileSync(full));
    } else if (mode === 'delivery') {
      throw new Error(`cannot freeze ${rel} for delivery; fix: replace the link or special file with an ordinary file`);
    }
  }
  return out;
}

/** Refresh Cargo’s mtime fingerprint when either bytes or executable bits change. */
function writeIfChanged(file, bytes, execute) {
  const current = fs.lstatSync(file, { throwIfNoEntry: false });
  const sameMode = execute === undefined || (current?.mode & 0o111) === execute;
  if (current?.isFile() && sameMode && fs.readFileSync(file).equals(bytes)) return false;
  fs.mkdirSync(dirname(file), { recursive: true });
  fs.writeFileSync(file, bytes);
  if (execute !== undefined) fs.chmodSync(file, 0o644 | execute);
  return true;
}

function ensureSymlink(linkPath, target) {
  const current = fs.lstatSync(linkPath, { throwIfNoEntry: false });
  if (current?.isSymbolicLink() && resolve(dirname(linkPath), fs.readlinkSync(linkPath)) === target) return;
  if (current) fs.rmSync(linkPath, { recursive: true });
  fs.symlinkSync(target, linkPath);
}

// Preserve mtimes for Cargo. Turn workspace members into standalone games for the same locked build.
export function captureSnapshot(game, snapshotDir, { engineCommit, env = process.env, delivery = false, expected, previous, pageFiles, htmlFile, descriptor, keyMap, defaultArgs } = {}) {
  const t0 = performance.now();
  const srcDir = resolve(game.dir);
  const dstDir = resolve(snapshotDir);
  fs.mkdirSync(dstDir, { recursive: true });

  const target = join(srcDir, 'target');
  const output = fs.existsSync(target) ? relative(fs.realpathSync(srcDir), fs.realpathSync(target)).split(sep).join('/') : null;
  if (output === '' || (output && !fs.statSync(target).isDirectory())) throw new Error('target must be a separate Cargo output directory');
  const files = collectTree(srcDir, delivery ? 'delivery' : 'preview', output);
  const engineRoot = fs.realpathSync(game.engine);

  if (!game.own) {
    const commit = engineCommit ?? engineHead(engineRoot);
    const workspace = Bun.TOML.parse(fs.readFileSync(join(engineRoot, 'game/Cargo.toml'), 'utf8'));
    const rawManifest = files.get('Cargo.toml')?.toString('utf8');
    if (!rawManifest) {
      throw new Error(`snapshot source ${srcDir} is missing Cargo.toml`);
    }
    files.set('Cargo.toml', Buffer.from(ownManifest(rawManifest, workspace, commit), 'utf8'));
    const toolchainPath = join(engineRoot, 'rust-toolchain.toml');
    if (fs.existsSync(toolchainPath)) {
      files.set('rust-toolchain.toml', fs.readFileSync(toolchainPath));
    }
    files.delete('Cargo.lock');
  }

  ensureSymlink(join(dstDir, 'engine'), engineRoot);

  const hash = createHash('sha256');
  const record = (path, data, mode, target = hash) => target.update(JSON.stringify([path, mode, data.length])).update(data);
  const changes = { filesChanged: 0, filesDeleted: 0 };

  // Remove the old spelling before writing on a case-insensitive volume.
  for (const [prev, kind] of collectTree(dstDir, 'existing')) {
    const path = join(dstDir, prev);
    if (kind === 'directory') {
      if (!fs.readdirSync(path).length) fs.rmdirSync(path);
    } else if (kind === 'link' || (!files.has(prev) && (game.own || prev !== 'Cargo.lock'))) {
      fs.rmSync(path, { force: true });
      changes.filesDeleted += 1;
    }
  }

  for (const [rel, bytes] of files) {
    const execute = delivery && !rel.endsWith('/') ? fs.lstatSync(join(srcDir, rel)).mode & 0o111 : undefined;
    record(rel, bytes, execute);
    if (rel.endsWith('/')) fs.mkdirSync(join(dstDir, rel), { recursive: true });
    else if (writeIfChanged(join(dstDir, rel), bytes, execute)) changes.filesChanged += 1;
  }

  if (!game.own) {
    // A path dependency can move without changing the workspace lock. Ask
    // Cargo which packages this standalone manifest reaches on each capture.
    const path = join(dstDir, 'Cargo.lock');
    const before = fs.existsSync(path) ? fs.readFileSync(path) : null;
    const frozen = readGame(dstDir);
    checkCargo(frozen.dir, env);
    const packages = seedLock(frozen.dir, engineRoot, env);
    const lock = fs.readFileSync(path);
    const engineLock = fs.readFileSync(join(engineRoot, 'game/Cargo.lock'), 'utf8');
    assertLock(Bun.TOML.parse(lock.toString()).package, Bun.TOML.parse(engineLock).package);
    // The member itself is the one engine package deliberately copied outside the checkout.
    sourced(frozen, packages.filter(p => p.manifest !== frozen.file));
    record('Cargo.lock', lock);
    if (!before?.equals(lock)) changes.filesChanged++;
  }

  const config = join(dstDir, 'page.mjs');
  if (descriptor !== undefined && (fs.existsSync(config) ? fs.readFileSync(config, 'utf8') : null) !== descriptor) {
    throw new Error('page.mjs changed. Restore the file or restart game dev');
  }
  const page = pageFiles && new Map();
  let pageDigest;
  if (page) {
    const assets = createHash('sha256').update(JSON.stringify([descriptor, htmlFile, keyMap, defaultArgs]));
    const names = new Set(pageFiles);
    const index = join(dstDir, 'web/index.html');
    if (htmlFile) names.add(htmlFile);
    else if (fs.statSync(index, { throwIfNoEntry: false })?.isFile()) names.add('web/index.html');
    for (const name of names) {
      const bytes = files.get(name) ?? (name === 'web/index.html' && fs.existsSync(index) ? fs.readFileSync(index) : null);
      if (!bytes) throw new Error(`Missing page file ${name}. Check files in page.mjs`);
      page.set(name, bytes);
      record(name, bytes, undefined, assets);
    }
    pageDigest = assets.digest('hex');
  }
  const digest = hash.digest('hex');
  if (expected && digest !== expected) throw new Error('game inputs changed during the build; write generated files under OUT_DIR or target');
  // An older Cargo profile may have skipped the last edit. Never date its inputs before that edit.
  if (previous?.digest === digest) for (const rel of files.keys()) fs.lutimesSync(join(dstDir, rel), 1, Number(previous.since) / 1000);
  return {
    snapshotDir: dstDir,
    engineRoot,
    manifestPath: join(dstDir, 'Cargo.toml'),
    digest,
    page,
    pageDigest,
    fileCount: game.own ? files.size : files.size + 1,
    ...changes,
    snapshotMs: Math.round((performance.now() - t0) * 100) / 100,
  };
}

// Keep generations immutable for rollback and witness runs.
export function copyGenerationArtifacts(entries, genDir) {
  const outDir = resolve(genDir);
  fs.mkdirSync(outDir, { recursive: true });
  const copied = entries.map(({ from, to }) => {
    const dest = join(outDir, to);
    fs.mkdirSync(dirname(dest), { recursive: true });
    fs.copyFileSync(from, dest);
    return dest;
  });
  return { genDir: outDir, files: copied };
}
