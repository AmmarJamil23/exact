/**
 * Compiled registry and checkout crates, kept for the machine (LLP 1036.000 §11,
 * amended 2026-12-02 for #2901 across Apple, Android, Linux, and Windows).
 *
 * Nine of ten crates under an app are from the registry, and a checkout's own
 * path crates (runner, kernel, hosts, JavaScript engine) are most of an app's
 * build. Under development trust (`EXACT_UPDATE_TRUST !== 'production'`), a
 * build keeps what Cargo compiled of them in `~/.cache/exact/kept-crates`, and
 * a fresh worktree or target directory starts as a copy-on-write clone of what
 * is kept (`cp -c` on APFS, `cp --reflink=auto` on Linux, plain copy fallback;
 * never hardlinks).
 *
 * Cargo decides whether a unit may be used, by its own fingerprint (compiler,
 * profile, features, target, flags, and every crate under it) and the order of
 * its files' times, as it would had the directory been moved. So what is kept
 * is always one target directory's units, whole and with their times (a
 * generation), never units of two directories together. Cargo puts each unit
 * in `<profile>/build/<package>/<hash>/`. rustc's dep-info (`out/*.d`) names
 * the target directory it was written in, and the bake's receipt
 * reads it as evidence of what a unit was compiled from (`scripts/app.mjs`),
 * so it is kept with `@exact-target@` and rewritten with the taker's path.
 *
 * An app's own crates, and anything above them, are never kept, and only an
 * app's own target keeps or takes the checkout scope. A `CARGO_TARGET_DIR`
 * keeps nothing, registry crates included, and takes only the registry scope.
 * A production-trust build (`EXACT_UPDATE_TRUST=production`) compiles
 * everything it ships and neither takes nor keeps.
 *
 * `EXACT_KEPT_CRATES=0` disables the store; `EXACT_KEEP_CHECKOUT=0` (or legacy
 * `EXACT_APPLE_KEEP_CHECKOUT=0`) disables the checkout scope.
 */
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, realpathSync, renameSync, rmSync, statSync, utimesSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { basename, dirname, resolve } from 'node:path';

/** What stands for the target directory in a kept `.d` file. */
const TOKEN = '@exact-target@';
/** Generations kept: the newest, and the one a build may still be cloning. */
const GENERATIONS = 2;
/** A checkout's scope unused this long, or whose checkout is gone, is removed. */
const UNUSED_MS = 14 * 24 * 3_600_000;
const TRIPLE = /^[a-z0-9_]+-[a-z0-9_]+-[a-z0-9_-]+$/;
const BAKE_PROFILES = new Set(['host-dev', 'release', 'size', 'balanced']);

const text = (path) => { try { return readFileSync(path, 'utf8'); } catch { return null; } };
const names = (dir) => { try { return readdirSync(dir); } catch { return []; } };
const changed = (path) => { try { return statSync(path).mtimeMs; } catch { return 0; } };
/** A path with its existing part's links resolved, so two spellings of one directory compare equal. */
function realOf(path) {
  const at = resolve(path);
  try { return realpathSync(at); } catch { return at === dirname(at) ? at : resolve(realOf(dirname(at)), at.slice(dirname(at).length + 1)); }
}
/** Unit identities relative to a profile's `build` directory. */
export function cargoUnits(profileDir) {
  const build = resolve(profileDir, 'build');
  return names(build).flatMap(pkg => names(resolve(build, pkg))
    .filter(hash => /^[0-9a-f]{16}$/.test(hash) && existsSync(resolve(build, pkg, hash, 'fingerprint')))
    .map(hash => `${pkg}/${hash}`));
}

function depInfo(unit) {
  // A script run's OUT_DIR contains the script's own files.
  if (existsSync(resolve(unit, 'run'))) return [];
  const out = resolve(unit, 'out');
  return names(out).filter(file => file.endsWith('.d')).map(file => resolve(out, file));
}
const fingerprintTimes = (unit) => {
  const dir = resolve(unit, 'fingerprint');
  return names(dir).sort().map(file => `${file}@${statSync(resolve(dir, file), { bigint: true, throwIfNoEntry: false })?.mtimeNs}`).join('\n');
};
/** Cargo rewrites fingerprint files when it recompiles a unit. */
export function profileFingerprints(profileDir) {
  const hash = createHash('sha256');
  for (const unit of cargoUnits(profileDir).sort()) hash.update(`${unit}\n${fingerprintTimes(resolve(profileDir, 'build', unit))}\n`);
  return hash.digest('hex');
}

function rewriteDepInfo(path, replacements) {
  const stat = statSync(path), original = readFileSync(path, 'utf8');
  let content = original;
  for (const [was, now] of replacements) content = content.replaceAll(was, now);
  if (content !== original) {
    writeFileSync(path, content);
    utimesSync(path, stat.atimeMs / 1000, stat.mtimeMs / 1000);
  }
  return content;
}

/** Clone whole trees into `into` (APFS copy-on-write on macOS, reflink on Linux, plain copy elsewhere; never hardlinks), times kept. */
function clone(sources, into) {
  mkdirSync(into, { recursive: true });
  if (process.platform === 'win32') {
    for (const source of sources) cpSync(source, resolve(into, basename(source)), { recursive: true, preserveTimestamps: true });
    return;
  }
  const cow = process.platform === 'darwin' ? ['-c', '-R', '-p'] : process.platform === 'linux' ? ['--reflink=auto', '-R', '-p'] : null;
  if (cow && spawnSync('cp', [...cow, ...sources, into], { stdio: 'ignore' }).status === 0) return;
  if (spawnSync('cp', ['-R', '-p', ...sources, into], { stdio: 'ignore' }).status !== 0) throw new Error(`cp to ${into} failed`);
}

// GNU cp keeps each source's parent path, so units with identically named files
// can travel together. Copy only selected entries and finish every fingerprint
// before any output. A host without --parents uses the per-unit copy below.
function cloneUnits(target, into, units) {
  if (process.platform !== 'linux' || !units.size) return false;
  mkdirSync(into, { recursive: true });
  const fingerprints = [], outputs = [];
  for (const path of units.keys()) {
    fingerprints.push(`${path}/fingerprint`);
    for (const file of names(resolve(target, path))) if (file !== 'fingerprint') outputs.push(`${path}/${file}`);
  }
  const copy = paths => spawnSync('cp', ['--parents', '--reflink=auto', '-R', '-p', '--', ...paths, into],
    { cwd: target, stdio: 'ignore' }).status === 0;
  // Bound the argument list even for a directory with many targets and profiles.
  for (const paths of [fingerprints, outputs]) {
    for (let i = 0; i < paths.length; i += 512) {
      if (!copy(paths.slice(i, i + 512))) {
        rmSync(into, { recursive: true, force: true });
        return false;
      }
    }
  }
  return true;
}

const generations = (dir) => names(dir).filter(name => name.startsWith('gen-')).sort();

/** Publish whole units from one Cargo build directory. `wanted` selects units by profile. */
export function makeCrateGeneration(into, target, dirs, wanted, replacements) {
  const making = resolve(into, `.making-${process.pid}`);
  rmSync(making, { recursive: true, force: true });
  const before = new Map();
  for (const dir of dirs) {
    for (const unit of wanted(dir)) {
      const path = `${dir}/build/${unit}`;
      before.set(path, fingerprintTimes(resolve(target, path)));
    }
  }
  let made;
  try {
    const cloned = cloneUnits(target, making, before);
    for (const path of before.keys()) {
      const from = resolve(target, path), to = resolve(making, path), stat = statSync(from);
      // Copy fingerprints first so Cargo never sees fresh evidence over older outputs.
      if (!cloned) {
        const contents = ['fingerprint', ...names(from).filter(file => file !== 'fingerprint')];
        clone(contents.map(file => resolve(from, file)), to);
      }
      // Cargo uses root-output to relocate paths in the build script's saved stdout.
      for (const file of depInfo(to)) rewriteDepInfo(file, replacements);
      utimesSync(to, stat.atimeMs / 1000, stat.mtimeMs / 1000);
    }
    for (const [unit, times] of before) {
      if (fingerprintTimes(resolve(target, unit)) !== times) throw new Error(`${unit} was compiled again while it was kept`);
    }
    made = `gen-${Date.now()}-${process.pid}`;
    renameSync(making, resolve(into, made));
  } catch (error) {
    rmSync(making, { recursive: true, force: true });
    throw error;
  }
  for (const old of generations(into).slice(0, -GENERATIONS)) rmSync(resolve(into, old), { recursive: true, force: true });
  for (const left of names(into)) if (left.startsWith('.making-') && Date.now() - changed(resolve(into, left)) > 3_600_000) rmSync(resolve(into, left), { recursive: true, force: true });
  return made;
}

/** Seed an empty profile from one generation and count the units retained. */
export function takeCrateProfile(from, into, replacements) {
  clone([resolve(from, 'build')], into);
  let retained = 0;
  for (const unit of cargoUnits(into)) {
    const dir = resolve(into, 'build', unit);
    const invalid = depInfo(dir).some(file => {
      const dep = rewriteDepInfo(file, replacements);
      return resolve(dep.slice(0, dep.indexOf(': '))) !== file;
    });
    // Remove the entire unit if its dep-info still names another target (#2694).
    if (invalid) rmSync(dir, { recursive: true, force: true });
    else retained++;
  }
  return retained;
}

const lockPackages = (lock) => Bun.TOML.parse(readFileSync(lock, 'utf8')).package ?? [];
/** The names of `packages` that are not `tainted` and have nothing tainted under them. */
function untainted(packages, tainted) {
  // A lock names a dependency by name, and by version where two share it: by name alone here, so either taints both.
  for (let grew = true; grew;) {
    grew = false;
    for (const p of packages) if (!tainted.has(p.name) && (p.dependencies ?? []).some(dep => tainted.has(dep.split(' ')[0]))) { tainted.add(p.name); grew = true; }
  }
  return new Set(packages.map(p => p.name).filter(name => !tainted.has(name)));
}
/** The registry packages of `lock` that hold nothing of a checkout: see the file comment. */
export function registryPackages(lock) {
  const packages = lockPackages(lock);
  return untainted(packages, new Set(packages.filter(p => !p.source).map(p => p.name)));
}
/** The packages of an app's `lock` a checkout's scope keeps: the registry's, and the `checkout`'s own path packages
 * (by name; see `checkoutCrates`), with no other path package under them. */
export function checkoutPackages(lock, checkout) {
  const packages = lockPackages(lock);
  return untainted(packages, new Set(packages.filter(p => !p.source && !checkout.has(p.name)).map(p => p.name)));
}
/** The path packages of the app's graph that are the checkout's own, by name: resolved by Cargo to a manifest under
 * the checkout, outside the app's directory and outside any app of the repository (a directory with an `app.json` or
 * an `app.contract`). A package of the app's, vendored or a member, named like one of the checkout's, is not. */
export function checkoutCrates(root, app) {
  // Locked: the build never changes an authored lock, and a lock that no longer matches keeps nothing.
  const listed = spawnSync('cargo', ['metadata', '--locked', '--offline', '--format-version', '1'], { cwd: app.workspace, encoding: 'utf8', maxBuffer: 256 << 20 });
  if (listed.status !== 0) throw new Error(`cargo metadata in ${app.workspace} exited ${listed.status}`);
  const real = realOf, top = real(root), own = real(app.dir) + '/';
  const inApp = (dir) => { for (let at = dir; at.startsWith(top + '/'); at = dirname(at)) if (existsSync(resolve(at, 'app.json')) || existsSync(resolve(at, 'app.contract'))) return true; return false; };
  const paths = JSON.parse(listed.stdout).packages.filter(p => !p.source).map(p => ({ name: p.name, dir: real(dirname(p.manifest_path)) }));
  const theirs = paths.filter(p => p.dir.startsWith(top + '/') && !(p.dir + '/').startsWith(own) && !inApp(p.dir));
  // A name the graph also gives a package that is not the checkout's is the app's: by name, it is not shared.
  const others = new Set(paths.filter(p => !theirs.includes(p)).map(p => p.name));
  return new Set(theirs.map(p => p.name).filter(name => !others.has(name)));
}

/** Where kept crates for one host, Rust channel and Cargo profile live on this machine. */
export function keptStoreDir({ env = process.env, channel, profile }) {
  return resolve(env.HOME ?? homedir(), '.cache/exact/kept-crates', `${process.platform}-${process.arch}-${channel}-${profile}`);
}

/**
 * The kept crates for one development-trust build at `profile`. `take(target, kind, triple)`
 * starts a fresh Cargo profile directory (or a missing `<triple>/<profile>` directory) from
 * the newest generation of its kind (`app` and `modules` are different graphs): for an `app`
 * build of `app` ({ dir, workspace }), its checkout's when there is one, else the machine's
 * registry generation. `keep(target, kind, lock)` makes the next generation of the scope the
 * directory started from when it may and has something new.
 */
export function keptCrates({ root, env, profile, app = null, sharedTarget = undefined }) {
  const idle = { take() {}, keep() {} };
  if (typeof Bun === 'undefined' || env.EXACT_UPDATE_TRUST === 'production' || env.EXACT_KEPT_CRATES === '0') return idle;
  const channel = env.RUSTUP_TOOLCHAIN ?? /channel\s*=\s*"([^"]+)"/.exec(text(resolve(root, 'rust-toolchain.toml')) ?? '')?.[1];
  if (!channel || !/^[\w.+-]+$/.test(channel)) return idle;
  const store = keptStoreDir({ env, channel, profile });
  const checkoutRoot = realOf(root);
  const shared = sharedTarget ?? Boolean(env.CARGO_TARGET_DIR);
  const checkoutDisabled = env.EXACT_KEEP_CHECKOUT === '0' || env.EXACT_APPLE_KEEP_CHECKOUT === '0';
  // A checkout's scope: an app build's, the switch not off, into the app's own target (one shared by apps, as the
  // checkout's or a CARGO_TARGET_DIR, may be written by two builds at once, and holds other apps' crates).
  const scopeOf = (kind, target) => {
    if (kind !== 'app' || !app || checkoutDisabled || shared) return null;
    // The app's directory, not its workspace: a workspace outside the checkout may hold several apps and their one target.
    const at = realOf(target), mine = realOf(app.dir);
    if (at.startsWith(checkoutRoot + '/') || mine === checkoutRoot || !at.startsWith(mine + '/')) return null;
    return resolve(store, kind, `checkout-${createHash('sha256').update(checkoutRoot).digest('hex').slice(0, 16)}`);
  };
  // The host's profile directory, and each cross-target triple's beside it (Apple, Android, Linux, Windows).
  const profileDirs = (dir) => [profile, ...names(dir).filter(name => TRIPLE.test(name)).map(triple => `${triple}/${profile}`)].filter(d => existsSync(resolve(dir, d, 'build')));
  // A path rustc would escape in a `.d` is not worth a second spelling: such a target keeps and takes nothing.
  const plain = (target) => /^[\w./+@-]+$/.test(target);
  const stampOf = (target) => resolve(target, `kept-crates-${profile}.json`);
  const warn = (what, error) => console.warn(`kept-crates: ${what} (${error.message}); compiling as usual`);
  /** The scope's record: its checkout, when a build last took from it, and the commit each generation was made at. */
  const record = (scope, change) => {
    const path = resolve(scope, 'checkout.json'), was = JSON.parse(text(path) ?? 'null') ?? { root: checkoutRoot, made: [] };
    const now = change(was) ?? was, at = `${path}.${process.pid}`;
    writeFileSync(at, JSON.stringify(now));
    renameSync(at, path);
  };
  const commitOf = () => {
    const git = (...args) => spawnSync('git', ['--no-optional-locks', '-C', checkoutRoot, ...args], { encoding: 'utf8' });
    const head = git('rev-parse', 'HEAD');
    const status = git('status', '--porcelain', '--untracked-files=no');
    return { commit: head.status === 0 ? head.stdout.trim() : null, dirty: status.status === 0 ? status.stdout.trim().length > 0 : null };
  };
  /** Remove the checkout scopes of `kind` whose checkout is gone or that no build took from or made in `UNUSED_MS`. */
  const prune = (kind) => {
    for (const name of names(resolve(store, kind)).filter(name => name.startsWith('checkout-'))) {
      const scope = resolve(store, kind, name), was = JSON.parse(text(resolve(scope, 'checkout.json')) ?? 'null');
      // A scope being made in has a new entry, so its directory's time is a use too.
      const used = Math.max(was?.used ?? 0, changed(resolve(scope, 'checkout.json')), changed(scope));
      if ((was?.root && !existsSync(was.root)) || Date.now() - used > UNUSED_MS) rmSync(scope, { recursive: true, force: true });
    }
  };
  return {
    take(target, kind, triple = null) {
      const restored = [];
      try {
        const scope = scopeOf(kind, target), scoped = scope ? generations(scope).at(-1) : null;
        const from = scoped ? scope : resolve(store, kind), newest = scoped ?? generations(from).at(-1);
        if (!plain(target) || !newest) return;
        const hostExists = existsSync(resolve(target, profile));
        const wantDir = triple && TRIPLE.test(triple) ? `${triple}/${profile}` : profile;
        if (existsSync(resolve(target, wantDir))) return;
        const kept = resolve(from, newest);
        const dirs = !hostExists
          ? profileDirs(kept)
          : triple && TRIPLE.test(triple) && existsSync(resolve(kept, wantDir, 'build')) ? [wantDir] : [];
        if (!dirs.length) return;
        // Used before it is read, so no build's pruning removes it under this one.
        if (scoped) record(scope, was => ({ ...was, used: Date.now() }));
        let units = 0;
        for (const dir of dirs) {
          const here = resolve(target, dir);
          if (existsSync(here)) continue;
          restored.push(here);
          units += takeCrateProfile(resolve(kept, dir), here, [[TOKEN, target]]);
        }
        // Only a fresh target directory joins this generation's lineage; seeding a missing triple into
        // an existing target preserves its prior lineage so two unrelated builds are never merged.
        if (!hostExists) writeFileSync(stampOf(target), JSON.stringify({ from: newest, scope: scoped ? 'checkout' : 'registry', saw: {} }));
        console.log(`kept-crates: ${target.replace(root + '/', '')} starts with the ${units} ${scoped ? 'registry and checkout' : 'registry'} units this machine has compiled (${kept.replace(homedir(), '~')})`);
      } catch (error) {
        // Half a generation is worse than none: what was restored goes, and Cargo compiles it.
        for (const here of restored) rmSync(here, { recursive: true, force: true });
        warn('no kept crates', error);
      }
    },
    keep(target, kind, lock) {
      try {
        // Every CARGO_TARGET_DIR counts as shared, since the variable cannot tell: one private to a checkout (a CI's,
        // say) keeps nothing either, and its builds feed no generation.
        if (!plain(target) || shared) return;
        const stamp = JSON.parse(text(stampOf(target)) ?? '{}'), dirs = profileDirs(target);
        const scope = scopeOf(kind, target), byCheckout = stamp.scope === 'checkout' && scope !== null;
        // A build of this checkout is a use of its scope, whether or not it keeps anything.
        if (scope && generations(scope).length) record(scope, was => ({ ...was, used: Date.now() }));
        const saw = Object.fromEntries(dirs.map(dir => [dir, profileFingerprints(resolve(target, dir))]));
        if (kind === 'app') prune(kind);
        if (dirs.every(dir => stamp.saw?.[dir] === saw[dir])) return;
        // A directory that took a checkout's generation keeps only in that scope; any other may keep in the registry's.
        const into = byCheckout ? scope : resolve(store, kind);
        let from = stamp.from ?? null;
        if (into) {
          const newest = generations(into).at(-1);
          // A directory that compiled its crates apart from every generation is not of their line: its units with theirs would be the two builds.
          if (stamp.from || !newest) {
            const checkout = byCheckout ? checkoutCrates(root, app) : null;
            const keeps = byCheckout ? checkoutPackages(lock, checkout) : registryPackages(lock);
            // The path packages of this app's graph that are not the checkout's: never kept, nor carried over.
            const owned = byCheckout ? new Set(lockPackages(lock).filter(p => !p.source && !checkout.has(p.name)).map(p => p.name)) : new Set();
            const has = (dir) => new Set(newest ? cargoUnits(resolve(into, newest, dir)) : []);
            // This lock's units, and those it took, which another lock (an app outside the repository) may be the one to use; never an app's.
            const mine = (dir, kept = has(dir)) => cargoUnits(resolve(target, dir)).filter(unit => {
              const pkg = dirname(unit);
              return !owned.has(pkg) && (keeps.has(pkg) || kept.has(unit));
            });
            // A path unit compiled again keeps its name: its fingerprint's times say it is new.
            const same = (dir, unit) => fingerprintTimes(resolve(target, dir, 'build', unit)) === fingerprintTimes(resolve(into, newest, dir, 'build', unit));
            if (dirs.some(dir => { const kept = has(dir); return mine(dir, kept).some(name => !kept.has(name) || !same(dir, name)); })) {
              from = makeCrateGeneration(into, target, dirs, mine, [[target, TOKEN]]);
              if (byCheckout) record(scope, was => ({ ...was, used: Date.now(), made: [...(was.made ?? []), { gen: from, ...commitOf(), at: Date.now() }].slice(-GENERATIONS) }));
            }
          }
        }
        // The checkout's first generation: a directory that started from the registry's, or from nothing, and compiled the checkout's crates.
        let scoped = byCheckout;
        if (!byCheckout && scope && !generations(scope).length) {
          mkdirSync(scope, { recursive: true });
          const keeps = checkoutPackages(lock, checkoutCrates(root, app));
          const mine = (dir) => cargoUnits(resolve(target, dir)).filter(unit => keeps.has(dirname(unit)));
          if (dirs.some(dir => mine(dir).length)) {
            const made = makeCrateGeneration(scope, target, dirs, mine, [[target, TOKEN]]);
            record(scope, was => ({ ...was, used: Date.now(), made: [{ gen: made, ...commitOf(), at: Date.now() }] }));
            from = made; scoped = true;
          }
        }
        writeFileSync(stampOf(target), JSON.stringify({ from, scope: scoped ? 'checkout' : 'registry', saw }));
      } catch (error) { warn('this build\'s crates were not kept', error); }
    },
  };
}

/** Seed and keep crates around a non-Apple development-trust bake (Android, Linux, Windows). */
export function keptForBake(root, app, platform, kind, target, options, env) {
  const idle = { finish() {} };
  const apple = ['apple', 'ios', 'macos', 'tvos'].includes(kind) || ['ios', 'macos', 'tvos'].includes(platform);
  const profile = options.profile ?? (platform === 'web' ? 'web' : 'release');
  if (apple || platform === 'web' || options.check || app.manifest?.game || env.EXACT_UPDATE_TRUST === 'production' || !BAKE_PROFILES.has(profile)) {
    return idle;
  }
  const lock = resolve(app.workspace, 'Cargo.lock');
  if (!existsSync(lock)) return idle;
  // `buildBake` sets `env.CARGO_TARGET_DIR = app.target` for Cargo; inspect `process.env` so only a user-supplied shared target disables keeping.
  const keeper = keptCrates({ root, env, profile, app: { dir: app.dir, workspace: app.workspace }, sharedTarget: Boolean(process.env.CARGO_TARGET_DIR) });
  keeper.take(app.target, 'app', target);
  return { finish() { keeper.keep(app.target, 'app', lock); } };
}
