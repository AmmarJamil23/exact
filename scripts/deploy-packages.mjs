// Bun install-root discovery, lockfile selection, override resolution and captured-package checks
// (LLP 1030.000 D3, LLP 1091 D10).
import { existsSync, lstatSync, readFileSync, readdirSync, realpathSync, statSync } from 'node:fs';
import { basename, dirname, isAbsolute, parse, relative, resolve, sep } from 'node:path';
import { physicalPath } from './paths.mjs';
import { refuse } from './deploy-signing.mjs';

const MAX_OVERRIDE_DEPTH = 8;
const DEFAULT_INSTALL_CONFIG = Object.freeze({ dev: true, optional: true, peer: true });
const SEMVER_VERSION = /^[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/;
const SEMVER_TOKEN = /^(?:>=|<=|>|<|=|~|\^|v)?(?:[0-9]+|x|X|\*)(?:\.(?:[0-9]+|x|X|\*))?(?:\.(?:[0-9]+|x|X|\*))?(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/;

export const inside = (root, path) => {
  const rel = relative(root, path);
  return rel === '' || (rel !== '..' && !rel.startsWith(`..${sep}`) && !isAbsolute(rel));
};

export const unixPath = (path) => path.split(sep).join('/');

export function canonicalPath(path) {
  const absolute = resolve(path);
  try { return capturedPath(absolute); } catch {
    const parent = dirname(absolute);
    return parent === absolute ? absolute : resolve(canonicalPath(parent), basename(absolute));
  }
}

export function lstatOrNull(path) {
  try { return lstatSync(path); }
  catch (error) {
    if (error.code === 'ENOENT' || error.code === 'ENOTDIR') return null;
    throw error;
  }
}

// Bun can resolve a POSIX directory named a\b to a different checkout at a/b.
const physical = path => sep === '/' && path.includes('\\') ? physicalPath(path) : realpathSync.native(path);
export const capturedPath = path => physical(path) ?? refuse(`${path}: cannot resolve captured source`);

export function realpathOrNull(path) {
  try { return physical(path); }
  catch (error) {
    if (error.code === 'ENOENT' || error.code === 'ENOTDIR' || error.code === 'ELOOP') return null;
    throw error;
  }
}

const plainObject = (value) => (value && typeof value === 'object' && !Array.isArray(value) ? value : null);
const isBareLocalArchive = (spec) => !/^[a-z][a-z0-9+.-]*:/i.test(spec) && /\.(?:tgz|tar\.gz|tar)$/i.test(spec);
const isValidSemverVersion = (value) => typeof value === 'string' && SEMVER_VERSION.test(value);

function isValidSemverRange(range) {
  if (typeof range !== 'string') return false;
  const trimmed = range.trim();
  if (!trimmed) return false;
  for (const branch of trimmed.split('||')) {
    const normalized = branch.trim().replace(/(>=|<=|>|<|=|~|\^)\s+/g, '$1');
    const tokens = normalized.split(/\s+/).filter(Boolean);
    if (!tokens.length) return false;
    for (let i = 0; i < tokens.length; i++) {
      if (tokens[i] === '-') {
        if (i === 0 || i === tokens.length - 1) return false;
        continue;
      }
      if (!SEMVER_TOKEN.test(tokens[i])) return false;
    }
  }
  return true;
}

function semverMatches(version, range) {
  if (typeof version !== 'string' || !version || !isValidSemverRange(range)) return false;
  try { return Bun.semver.satisfies(version, range); } catch { return false; }
}

/** Extract the filesystem path from a Bun local package specifier (`file:...`, `./...`, `../...`, `.`, `..`,
 * `/...`, `~/...`, a Windows drive/UNC path, or a bare local archive path such as `bundles/pkg.tgz`).
 * Returns null for registry, workspace, link, and URL specs. */
export function localPackagePath(spec) {
  if (typeof spec !== 'string') return null;
  if (spec.startsWith('file:')) return spec.slice(5);
  if (spec === '.' || spec === '..' || /^(?:\.\.?|~)[\\/]/.test(spec) || parse(spec).root !== '' || isBareLocalArchive(spec)) {
    return spec;
  }
  return null;
}

export function isUnrelocatableLocalPath(path) {
  return parse(path).root !== '' || /^~[\\/]/.test(path);
}

export function unrelocatableContractDependency(spec) {
  if (typeof spec !== 'string') return false;
  if (spec.startsWith('link:')) return true;
  const local = localPackagePath(spec);
  return local !== null && isUnrelocatableLocalPath(local);
}

export function installedContractPackage(appDir, packageRoot) {
  return relative(canonicalPath(appDir), packageRoot).split(sep).slice(0, -1).includes('node_modules');
}

/** Lexically normalize a relative path (collapsing `.` and `<seg>/..`), matching Bun, Cargo, and `path.resolve`. */
export function normalizeRelPath(relPath) {
  const parts = [];
  for (const segment of relPath.split(/[\\/]+/)) {
    if (!segment || segment === '.') continue;
    if (segment === '..') {
      if (parts.length && parts[parts.length - 1] !== '..') parts.pop();
      else parts.push('..');
    } else {
      parts.push(segment);
    }
  }
  return parts;
}

export function splitLockPackageKey(key) {
  const parts = key.split('/').filter(Boolean);
  const out = [];
  for (let i = 0; i < parts.length; i++) {
    if (parts[i].startsWith('@') && i + 1 < parts.length) out.push(`${parts[i]}/${parts[++i]}`);
    else out.push(parts[i]);
  }
  return out;
}

export function readPackageJson(root) {
  const manifest = resolve(root, 'package.json');
  if (!existsSync(manifest)) return null;
  const parsed = Bun.JSONC.parse(readFileSync(manifest, 'utf8'));
  return plainObject(parsed);
}

export function readBunLock(root, strict = false) {
  const lockfile = resolve(root, 'bun.lock');
  if (!existsSync(lockfile)) return null;
  try {
    const parsed = Bun.JSONC.parse(readFileSync(lockfile, 'utf8'));
    return plainObject(parsed);
  } catch (error) {
    if (strict) refuse(`${lockfile}: could not parse bun.lock: ${error.message}`);
    return null;
  }
}

/** Read Bun's `[install]` dependency-group toggles from global `.bunfig.toml` and `<root>/bunfig.toml`.
 * `production = true` disables `devDependencies` even when `dev = true` is also set. */
export function readBunInstallConfig(root, env = process.env) {
  let production = false;
  let dev = true;
  let optional = true;
  let peer = true;
  const globalBase = env.XDG_CONFIG_HOME || env.HOME || env.USERPROFILE;
  const files = [
    ...(globalBase ? [[resolve(globalBase, '.bunfig.toml'), false]] : []),
    [resolve(root, 'bunfig.toml'), true],
  ];
  for (const [file, local] of files) {
    if (!existsSync(file)) continue;
    let parsed;
    try { parsed = Bun.TOML.parse(readFileSync(file, 'utf8')); }
    catch (error) {
      if (local) refuse(`${file}: could not parse bunfig.toml: ${error.message}`);
      continue;
    }
    const install = plainObject(parsed?.install);
    if (!install) continue;
    if (typeof install.production === 'boolean') production = install.production;
    if (typeof install.dev === 'boolean') dev = install.dev;
    if (typeof install.optional === 'boolean') optional = install.optional;
    if (typeof install.peer === 'boolean') peer = install.peer;
  }
  return { dev: !production && dev, optional, peer };
}

function workspaceMemberRelDirs(readRoot, pkg, isExcluded = () => false, lock = readBunLock(readRoot)) {
  const members = new Set();
  const addIfAllowed = (relDir) => {
    if (!relDir || relDir === '.') return;
    const memberDir = resolve(readRoot, relDir);
    if (!inside(readRoot, memberDir)) return;
    const norm = unixPath(relative(readRoot, memberDir));
    if (!norm || norm === '.') return;
    const parts = norm.split('/');
    if (parts.includes('node_modules') || parts.includes('.git') || parts.includes('..')) return;
    if (isExcluded(memberDir)) return;
    const manifest = resolve(memberDir, 'package.json');
    if (!isExcluded(manifest) && existsSync(manifest)) members.add(norm);
  };
  const locked = plainObject(lock?.workspaces);
  if (locked) {
    for (const key of Object.keys(locked)) addIfAllowed(key);
  } else {
    const raw = Array.isArray(pkg?.workspaces) ? pkg.workspaces
      : Array.isArray(pkg?.workspaces?.packages) ? pkg.workspaces.packages : [];
    const includes = [];
    const excludes = [];
    for (const entry of raw) {
      if (typeof entry !== 'string') continue;
      const negated = entry.startsWith('!');
      const pattern = (negated ? entry.slice(1) : entry).replace(/^\.\//, '').replace(/\/+$/, '');
      if (!pattern || parse(pattern).root !== '' || pattern.split('/').includes('..')) continue;
      (negated ? excludes : includes).push(pattern);
    }
    const excludeGlobs = excludes.map((pattern) => new Bun.Glob(pattern));
    for (const pattern of includes) {
      const glob = new Bun.Glob(`${pattern}/package.json`);
      for (const match of glob.scanSync({ cwd: readRoot, onlyFiles: true, followSymlinks: false, dot: false })) {
        const member = unixPath(dirname(match));
        if (!excludeGlobs.some((ex) => ex.match(member))) addIfAllowed(member);
      }
    }
  }
  return [...members].sort();
}

/** Inspect enclosing workspaces first so a locked workspace claims the members it installs.
 * Return the remaining roots in the caller's install order (Exact, workspace, app). */
export function discoverPackageRoots(roots, mapPath = (path) => path, excludedFor = () => () => false) {
  const canonical = [];
  const order = new Map();
  for (const root of roots) {
    if (!root) continue;
    const canon = canonicalPath(root);
    if (order.has(canon)) continue;
    order.set(canon, canonical.length);
    canonical.push(canon);
  }
  const parentFirst = [...canonical].sort((a, b) => a.length - b.length || (a < b ? -1 : a > b ? 1 : 0));
  const ownedMembers = new Set();
  const discovered = [];
  for (const liveRoot of parentFirst) {
    if (ownedMembers.has(liveRoot)) continue;
    const readRoot = mapPath(liveRoot);
    if (!readRoot) continue;
    const isExcluded = excludedFor(liveRoot);
    const rootPkg = readPackageJson(readRoot);
    const lock = readBunLock(readRoot);
    const members = [];
    if (rootPkg) {
      for (const relDir of workspaceMemberRelDirs(readRoot, rootPkg, isExcluded, lock)) {
        const readMember = resolve(readRoot, relDir);
        const memberPkg = readPackageJson(readMember);
        const liveMember = canonicalPath(resolve(liveRoot, relDir));
        if (!memberPkg) continue;
        if (lock) ownedMembers.add(liveMember);
        members.push({ liveDir: liveMember, readDir: readMember, relDir, pkg: memberPkg });
      }
    }
    discovered.push({ liveRoot, readRoot, rootPkg, lock, members, isExcluded });
  }
  return discovered.sort((a, b) => order.get(a.liveRoot) - order.get(b.liveRoot));
}

function packageManifests(root, isExcluded = () => false) {
  const rootPkg = readPackageJson(root);
  if (!rootPkg) return [];
  const out = [{ dir: root, pkg: rootPkg }];
  for (const relDir of workspaceMemberRelDirs(root, rootPkg, isExcluded)) {
    const dir = resolve(root, relDir);
    const pkg = readPackageJson(dir);
    if (pkg) out.push({ dir, pkg });
  }
  return out;
}

function isOptionalPeer(pkg, name) {
  if (Array.isArray(pkg?.optionalPeers) && pkg.optionalPeers.includes(name)) return true;
  const meta = plainObject(pkg?.peerDependenciesMeta);
  return plainObject(meta?.[name])?.optional === true;
}

/** Return the dependency entries Bun resolves for a manifest under `config`.
 * At the install root, `optionalDependencies` replaces a duplicate entry in `dependencies` (or in `devDependencies`
 * when `dependencies` omits the name). In workspace members, `dependencies` wins over `optionalDependencies`.
 * Optional peer dependencies (`peerDependenciesMeta.<name>.optional` or lockfile `optionalPeers`) are never
 * auto-installed by Bun and are omitted. */
export function packageDependencies(pkg, isRoot = true, config = DEFAULT_INSTALL_CONFIG) {
  if (!plainObject(pkg)) return [];
  const deps = plainObject(pkg.dependencies);
  const devDeps = plainObject(pkg.devDependencies);
  const optDeps = plainObject(pkg.optionalDependencies);
  const peerDeps = plainObject(pkg.peerDependencies);
  const has = (obj, key) => obj !== null && Object.hasOwn(obj, key);
  const out = [];
  if (deps) {
    for (const [name, spec] of Object.entries(deps)) {
      if (!(isRoot && has(optDeps, name))) out.push([name, spec]);
    }
  }
  if (devDeps && config.dev) {
    for (const [name, spec] of Object.entries(devDeps)) {
      if (!(isRoot && has(optDeps, name) && !has(deps, name))) out.push([name, spec]);
    }
  }
  if (optDeps && config.optional) {
    for (const [name, spec] of Object.entries(optDeps)) {
      if (!(!isRoot && has(deps, name))) out.push([name, spec]);
    }
  }
  if (peerDeps && config.peer) {
    for (const [name, spec] of Object.entries(peerDeps)) {
      if (!isOptionalPeer(pkg, name)) out.push([name, spec]);
    }
  }
  return out;
}

function resolveCatalogSpec(rootPkg, name, spec) {
  if (typeof spec !== 'string' || !spec.startsWith('catalog:')) return spec;
  const catalogName = spec.slice('catalog:'.length);
  if (!catalogName) return rootPkg?.catalog?.[name] ?? rootPkg?.workspaces?.catalog?.[name] ?? spec;
  return rootPkg?.catalogs?.[catalogName]?.[name] ?? rootPkg?.workspaces?.catalogs?.[catalogName]?.[name] ?? spec;
}

function rootOverrideMap(pkg) {
  if (!plainObject(pkg)) return null;
  return plainObject(pkg.overrides) ?? plainObject(pkg.resolutions);
}

function splitNameAndRange(segment) {
  const at = segment.indexOf('@', 1);
  return at === -1
    ? { name: segment, range: null }
    : { name: segment.slice(0, at), range: segment.slice(at + 1) || null };
}

function resolveDollarOverrideSpec(rootPkg, spec) {
  if (!rootPkg || typeof spec !== 'string' || !spec.startsWith('$') || spec.length < 2) return spec;
  const ref = spec.slice(1);
  for (const field of ['optionalDependencies', 'dependencies', 'devDependencies', 'peerDependencies']) {
    const table = plainObject(rootPkg[field]);
    if (table && typeof table[ref] === 'string') return table[ref];
  }
  return spec;
}

// Normalize `overrides`, `resolutions`, and `lock.overrides` into flat rules. Handles nested objects,
// slash-scoped keys (`m@1.0.0/dep`, `@org/m@^1.0.0/@org/dep`), leading `**/`, lockfile `.` self-targets,
// and `$dep` root references.
function parseOverrides(map, rootPkg = null) {
  const rules = [];
  const walk = (value, prefixSegs, prefixLabel, depth) => {
    if (!plainObject(value) || depth > MAX_OVERRIDE_DEPTH) return;
    for (const [key, entry] of Object.entries(value)) {
      const label = prefixLabel ? `${prefixLabel}/${key}` : key;
      const keySegs = splitLockPackageKey(key).filter((seg) => seg !== '**');
      const chain = [...prefixSegs, ...keySegs];
      if (typeof entry === 'string') {
        const normalized = chain.length >= 2 && chain[chain.length - 1] === '.' ? chain.slice(0, -1) : chain;
        if (!normalized.length) continue;
        const spec = resolveDollarOverrideSpec(rootPkg, entry);
        if (normalized.length === 1) {
          const { name: targetName, range: targetRange } = splitNameAndRange(normalized[0]);
          rules.push({ label, parentName: null, parentRange: null, targetName, targetRange, spec, depth: 1 });
        } else {
          const { name: parentName, range: parentRange } = splitNameAndRange(normalized[normalized.length - 2]);
          const { name: targetName, range: targetRange } = splitNameAndRange(normalized[normalized.length - 1]);
          rules.push({ label, parentName, parentRange, targetName, targetRange, spec, depth: normalized.length });
        }
      } else if (plainObject(entry)) {
        walk(entry, chain, label, depth + 1);
      }
    }
  };
  walk(map, [], '', 0);
  return rules;
}

function sameOverrideRule(a, b, rootPkg = null) {
  const specA = rootPkg ? resolveCatalogSpec(rootPkg, a.targetName, a.spec) : a.spec;
  const specB = rootPkg ? resolveCatalogSpec(rootPkg, b.targetName, b.spec) : b.spec;
  return a.parentName === b.parentName
    && a.parentRange === b.parentRange
    && a.targetName === b.targetName
    && a.targetRange === b.targetRange
    && (a.spec === b.spec || specA === specB);
}

function targetSpecMatchesRange(depSpec, targetRange, resolvedVersion = null) {
  if (targetRange === null) return true;
  if (typeof depSpec !== 'string') return false;
  if (depSpec === targetRange) return true;
  if (!isValidSemverRange(targetRange)) return false;
  if (resolvedVersion && semverMatches(resolvedVersion, targetRange)) return true;
  if (localPackagePath(depSpec) !== null || depSpec.startsWith('link:')) return false;
  if (semverMatches(depSpec, targetRange)) return true;
  const sample = depSpec.trim().match(/^(?:>=|<=|>|<|=|~|\^|v)?\s*([0-9]+(?:\.[0-9]+){0,2}(?:-[0-9A-Za-z.-]+)?)/)?.[1];
  if (!sample) return false;
  const parts = sample.split('.');
  const normalized = parts.length === 1 ? `${sample}.0.0` : parts.length === 2 ? `${sample}.0` : sample;
  return semverMatches(normalized, targetRange);
}

/** Find the most specific override rule that applies to `(pkgName, pkgVersion)` requesting `(depName, depSpec)`.
 * Scoped overrides never apply to the install root itself, and Bun applies only single-level nesting. */
function matchOverride(rules, isRoot, pkgName, pkgVersion, depName, depSpec = null, resolvedVersion = null) {
  let best = null;
  let bestPriority = -1;
  for (const rule of rules) {
    if (rule.targetName !== depName || rule.depth > 2) continue;
    if (!targetSpecMatchesRange(depSpec, rule.targetRange, resolvedVersion)) continue;
    let priority;
    if (rule.parentName !== null) {
      if (isRoot || !pkgName || rule.parentName !== pkgName) continue;
      if (rule.parentRange === null) {
        priority = 2;
      } else {
        if (!semverMatches(pkgVersion, rule.parentRange)) continue;
        priority = rule.parentRange === pkgVersion ? 4 : 3;
      }
    } else {
      priority = rule.targetRange !== null ? 1 : 0;
    }
    if (priority > bestPriority) {
      best = rule;
      bestPriority = priority;
    }
  }
  return best;
}

function parseLockPackageId(id) {
  if (typeof id !== 'string') return null;
  const at = id.indexOf('@', 1);
  if (at === -1) return null;
  return { name: id.slice(0, at), resolution: id.slice(at + 1) };
}

function parseLockPackageResolution(id, entry) {
  const parsed = parseLockPackageId(id);
  if (!parsed || !parsed.resolution) return null;
  const { name, resolution } = parsed;
  const meta = plainObject(entry?.[1]) ?? plainObject(entry?.[2]);
  const metaVersion = typeof meta?.version === 'string' ? meta.version : null;
  if (resolution === 'root:') return { name, version: null, kind: 'root', path: '.', meta };
  if (resolution.startsWith('file:')) return { name, version: metaVersion, kind: 'file', path: resolution.slice(5), meta };
  if (resolution.startsWith('link:')) return { name, version: metaVersion, kind: 'link', path: resolution.slice(5), meta };
  if (resolution.startsWith('workspace:')) return { name, version: null, kind: 'workspace', path: resolution.slice('workspace:'.length), meta };
  // Local tarball entries in bun.lock omit the `file:` prefix (e.g. `../pins/pkg.tgz`, `sub/pkg.tgz`).
  if (parse(resolution).root !== ''
    || (!/^[a-z][a-z0-9+.-]*:/i.test(resolution) && /^(?:\.\.?|~)[\\/]/.test(resolution))
    || isBareLocalArchive(resolution)) {
    return { name, version: metaVersion, kind: 'tarball', path: resolution, meta };
  }
  if (isValidSemverVersion(resolution)) return { name, version: resolution, kind: 'registry', path: null, meta };
  return { name, version: metaVersion, kind: 'other', path: null, meta };
}

export function lockPackageResolutions(lock) {
  return Object.entries(lock?.packages ?? {}).flatMap(([key, entry]) => {
    const resolution = parseLockPackageResolution(Array.isArray(entry) ? entry[0] : null, entry);
    return resolution ? [{ key, entry, ...resolution }] : [];
  });
}

function resolveLockPackage(byKey, parentSegments, depName) {
  for (let len = parentSegments.length; len >= 0; len--) {
    const key = len === 0 ? depName : `${parentSegments.slice(0, len).join('/')}/${depName}`;
    const found = byKey.get(key);
    if (found) return found;
  }
  return null;
}

function hasAnyDepTable(obj) {
  if (!plainObject(obj)) return false;
  return Boolean(plainObject(obj.dependencies) || plainObject(obj.devDependencies)
    || plainObject(obj.optionalDependencies) || plainObject(obj.peerDependencies));
}

/** Return the subset of `packages` reachable from `lock.workspaces` under `config` (`bunfig.toml` `[install]`). */
export function selectedLockPackages(root, lock, packages, config = DEFAULT_INSTALL_CONFIG, isExcluded = () => false, readRoot = root) {
  if (!packages.length || (config.dev && config.optional && config.peer)) return packages;
  const workspaces = plainObject(lock?.workspaces);
  if (!workspaces || !Object.keys(workspaces).length) return packages;
  const byKey = new Map(packages.map((pkg) => [pkg.key, pkg]));
  const workspaceKeyByRel = new Map();
  for (const pkg of packages) {
    if (pkg.kind === 'workspace' && pkg.path) workspaceKeyByRel.set(unixPath(pkg.path), pkg.key);
  }
  const selectedKeys = new Set();
  const queue = [];
  const enqueue = (pkg) => {
    if (!pkg || selectedKeys.has(pkg.key)) return;
    selectedKeys.add(pkg.key);
    queue.push(pkg);
  };
  for (const [relDir, ws] of Object.entries(workspaces)) {
    const isRoot = !relDir || relDir === '.';
    const dir = resolve(root, relDir || '.');
    if (!inside(root, dir) || (!isRoot && isExcluded(dir))) continue;
    const normRel = isRoot ? '' : unixPath(relDir);
    const wsKey = isRoot ? null : (workspaceKeyByRel.get(normRel) ?? (typeof ws?.name === 'string' ? ws.name : null));
    if (wsKey && byKey.has(wsKey)) enqueue(byKey.get(wsKey));
    const parentSegs = wsKey ? splitLockPackageKey(wsKey) : [];
    const source = hasAnyDepTable(ws) ? ws : readPackageJson(resolve(readRoot, relDir || '.'));
    for (const [depName] of packageDependencies(source, isRoot, config)) {
      enqueue(resolveLockPackage(byKey, parentSegs, depName));
    }
  }
  const transitiveConfig = { ...config, dev: false };
  for (let head = 0; head < queue.length; head++) {
    const pkg = queue[head];
    if (!pkg.meta) continue;
    const parentSegs = splitLockPackageKey(pkg.key);
    for (const [depName] of packageDependencies(pkg.meta, false, transitiveConfig)) {
      enqueue(resolveLockPackage(byKey, parentSegs, depName));
    }
  }
  return packages.filter((pkg) => selectedKeys.has(pkg.key));
}

// Bun stores file directories relative to the lockfile but leaves local archive paths relative to their
// declaration. Catalog entries and overrides are authored at the root.
export function lockArchiveRefs(root, lock, packages, isExcluded = () => false, config = DEFAULT_INSTALL_CONFIG, readRoot = root) {
  const archives = packages.filter((pkg) => pkg.kind === 'tarball');
  if (!archives.length) return [];
  const originKey = (name, path) => JSON.stringify([name, normalizeRelPath(path).join('/')]);
  const origins = new Map(archives.map(({ key, path }) => [originKey(splitLockPackageKey(key).at(-1), path), new Set()]));
  const byKey = new Map(packages.map((pkg) => [pkg.key, pkg]));
  const add = (dir, name, spec) => {
    if (typeof spec !== 'string') return;
    const path = localPackagePath(resolveCatalogSpec(lock, name, spec));
    if (path === null || isUnrelocatableLocalPath(path)) return;
    origins.get(originKey(name, path))?.add(spec.startsWith('catalog:') ? root : dir);
  };
  const lockRules = parseOverrides(plainObject(lock?.overrides));
  for (const [relDir, ws] of Object.entries(lock?.workspaces ?? {})) {
    const isRoot = !relDir || relDir === '.';
    const dir = resolve(root, relDir || '.');
    if (!inside(root, dir) || (!isRoot && isExcluded(dir))) continue;
    const wsVersion = typeof ws?.version === 'string' ? ws.version : readPackageJson(resolve(readRoot, relDir || '.'))?.version;
    const parentSegs = !isRoot && typeof ws?.name === 'string' && ws.name ? [ws.name] : [];
    for (const [name, spec] of packageDependencies(ws, isRoot, config)) {
      const resolvedChild = resolveLockPackage(byKey, parentSegs, name);
      const resolvedVersion = resolvedChild?.kind === 'registry' ? resolvedChild.version : null;
      const overridden = matchOverride(lockRules, isRoot, ws?.name, wsVersion, name, spec, resolvedVersion);
      if (overridden !== null) add(root, name, overridden.spec);
      else add(dir, name, spec);
    }
  }
  const transitiveConfig = { ...config, dev: false };
  for (const pkg of packages) {
    if (pkg.kind === 'root' || pkg.kind === 'workspace' || !pkg.meta) continue;
    const fileDir = pkg.kind === 'file' && !isUnrelocatableLocalPath(pkg.path) ? resolve(root, pkg.path) : null;
    const parentSegs = splitLockPackageKey(pkg.key);
    for (const [name, spec] of packageDependencies(pkg.meta, false, transitiveConfig)) {
      const resolvedChild = resolveLockPackage(byKey, parentSegs, name);
      const resolvedVersion = resolvedChild?.kind === 'registry' ? resolvedChild.version : null;
      const overridden = matchOverride(lockRules, false, pkg.name, pkg.version, name, spec, resolvedVersion);
      if (overridden !== null) add(root, name, overridden.spec);
      else if (fileDir !== null) add(fileDir, name, spec);
    }
  }
  return archives.flatMap(({ key, path }) => {
    const dirs = origins.get(originKey(splitLockPackageKey(key).at(-1), path));
    return [...(dirs?.size ? dirs : [root])].map((baseDir) => ({ key, baseDir, relPath: path }));
  });
}

function collectLocalSpecs(value, out, depth = 0) {
  if (!plainObject(value) || depth > MAX_OVERRIDE_DEPTH) return;
  for (const entry of Object.values(value)) {
    if (typeof entry === 'string') {
      const target = localPackagePath(entry);
      if (target && !isUnrelocatableLocalPath(target)) out.push(target);
    } else if (plainObject(entry)) {
      collectLocalSpecs(entry, out, depth + 1);
    }
  }
}

export function packageLocalSpecs(pkg, isRoot = true, config = DEFAULT_INSTALL_CONFIG) {
  if (!plainObject(pkg)) return [];
  const specs = [];
  for (const [, spec] of packageDependencies(pkg, isRoot, config)) {
    const target = localPackagePath(spec);
    if (target && !isUnrelocatableLocalPath(target)) specs.push(target);
  }
  if (!isRoot) return specs;
  collectLocalSpecs(rootOverrideMap(pkg), specs);
  collectLocalSpecs(pkg.catalog, specs);
  collectLocalSpecs(pkg.catalogs, specs);
  if (plainObject(pkg.workspaces)) {
    collectLocalSpecs(pkg.workspaces.catalog, specs);
    collectLocalSpecs(pkg.workspaces.catalogs, specs);
  }
  return specs;
}

/** Validate that every dependency selected for `root` (taking `bunfig.toml`, optional peers, and root overrides
 * into account) is relocatable inside a deploy snapshot. Unused overrides that select no package in the graph are
 * ignored, matching `bun install`. */
export function validateInstallRootDependencies(root, rootPkg, lock, members) {
  if (!rootPkg) return;
  const installConfig = readBunInstallConfig(root);
  const rootRules = parseOverrides(rootOverrideMap(rootPkg), rootPkg);
  const hasLockPackages = plainObject(lock?.packages) !== null;
  const lockRules = hasLockPackages ? parseOverrides(plainObject(lock.overrides), rootPkg) : [];
  const allLockPackages = hasLockPackages ? lockPackageResolutions(lock) : [];
  const selectedPackages = hasLockPackages ? selectedLockPackages(root, lock, allLockPackages, installConfig) : [];
  const selectedByKey = new Map(selectedPackages.map((pkg) => [pkg.key, pkg]));
  const hasMatchingLockRule = (rule) => lockRules.some((locked) => sameOverrideRule(locked, rule, rootPkg));

  const checkSelectedOverride = (rule) => {
    const spec = resolveCatalogSpec(rootPkg, rule.targetName, rule.spec);
    if (unrelocatableContractDependency(spec)) {
      refuse(`${resolve(root, 'package.json')}: "${rule.label}": "${spec}" would be read live after the snapshot; use a relative \`file:\` path`);
    }
    return spec;
  };

  const manifests = [
    { dir: root, pkg: rootPkg, isRoot: true },
    ...members.map(({ readDir, pkg }) => ({ dir: readDir, pkg, isRoot: false })),
  ];
  for (const { dir, pkg, isRoot } of manifests) {
    const parentSegs = !isRoot && typeof pkg?.name === 'string' && pkg.name ? [pkg.name] : [];
    for (const [name, rawSpec] of packageDependencies(pkg, isRoot, installConfig)) {
      const resolvedPkg = hasLockPackages ? resolveLockPackage(selectedByKey, parentSegs, name) : null;
      const resolvedVersion = resolvedPkg?.kind === 'registry' ? resolvedPkg.version : null;
      const candidate = matchOverride(rootRules, isRoot, pkg?.name, pkg?.version, name, rawSpec, resolvedVersion);
      let selected = rawSpec;
      if (candidate !== null) {
        const candidateSpec = checkSelectedOverride(candidate);
        if (!hasLockPackages || hasMatchingLockRule(candidate)) selected = candidateSpec;
      }
      const spec = resolveCatalogSpec(rootPkg, name, selected);
      if (unrelocatableContractDependency(spec)) {
        refuse(`${resolve(dir, 'package.json')}: "${name}": "${spec}" would be read live after the snapshot; use a relative \`file:\` path`);
      }
    }
  }

  if (hasLockPackages) {
    const transitiveConfig = { ...installConfig, dev: false };
    for (const pkg of selectedPackages) {
      if (pkg.kind === 'link') {
        refuse(`${resolve(root, 'bun.lock')}: "${pkg.key}": "link:${pkg.path}" would be read live after the snapshot; use a relative \`file:\` path`);
      }
      if ((pkg.kind === 'file' || pkg.kind === 'tarball') && isUnrelocatableLocalPath(pkg.path)) {
        refuse(`${resolve(root, 'bun.lock')}: "${pkg.key}": "${pkg.path}" would be read live after the snapshot; use a relative \`file:\` path`);
      }
      if (pkg.kind === 'root' || pkg.kind === 'workspace' || !pkg.meta) continue;
      const parentSegs = splitLockPackageKey(pkg.key);
      for (const [depName, depSpec] of packageDependencies(pkg.meta, false, transitiveConfig)) {
        const resolvedChild = resolveLockPackage(selectedByKey, parentSegs, depName);
        const resolvedVersion = resolvedChild?.kind === 'registry' ? resolvedChild.version : null;
        const candidate = matchOverride(rootRules, false, pkg.name, pkg.version, depName, depSpec, resolvedVersion);
        if (candidate !== null) checkSelectedOverride(candidate);
      }
    }
  }
}

export function capturedPackageCheck(root, sourceRoot) {
  const captured = capturedPath(sourceRoot), visited = new Set(), checkedCache = new Map();
  const checked = (path) => {
    if (checkedCache.has(path)) return checkedCache.get(path);
    if (!inside(captured, path)) refuse(`${path}: a local package dependency outside the captured snapshot`);
    const file = realpathOrNull(path);
    if (file === null) refuse(`${path}: a local package dependency missing from the captured snapshot`);
    if (!inside(captured, file) || resolve(captured, relative(captured, file)) !== file) {
      refuse(`${path}: a local package dependency outside the captured snapshot`);
    }
    checkedCache.set(path, file);
    return file;
  };
  const walk = (path) => {
    const file = checked(path);
    if (visited.has(file)) return;
    visited.add(file);
    // Bun can link individual files while the package directory stays inside.
    if (statSync(file).isDirectory()) for (const name of readdirSync(file)) walk(resolve(file, name));
  };
  const findInstalled = (startDir, depName) => {
    for (let at = startDir; inside(captured, at); at = dirname(at)) {
      const installed = resolve(at, 'node_modules', depName);
      if (lstatOrNull(installed) !== null) return installed;
    }
    return null;
  };
  const lock = readBunLock(root, true);
  const config = readBunInstallConfig(root);
  const allPackages = lockPackageResolutions(lock);
  const selectedPackages = selectedLockPackages(root, lock, allPackages, config);
  const selectedKeys = new Set(selectedPackages.map((pkg) => pkg.key));
  const checkArchive = ({ baseDir, relPath }) => {
    // An extracted archive in Bun's cache does not prove its input was captured.
    if (isUnrelocatableLocalPath(relPath)) refuse(`${relPath}: a local package archive must use a relative path`);
    const archive = checked(resolve(baseDir, relPath));
    if (!statSync(archive).isFile()) refuse(`${archive}: a local package archive must be a file`);
  };
  for (const ref of lockArchiveRefs(root, lock, selectedPackages, () => false, config)) checkArchive(ref);
  return () => assertInstalledPackageDependencies(root, lock, allPackages, selectedKeys, config, checked, walk, findInstalled, checkArchive);
}

export function assertCapturedPackageDependencies(root, sourceRoot) {
  capturedPackageCheck(root, sourceRoot)();
}

function assertInstalledPackageDependencies(root, lock, packages, selectedKeys, config, checked, walk, findInstalled, checkArchive) {
  if (lock?.packages && typeof lock.packages === 'object') {
    const workspaceDirs = new Map();
    for (const [relDir, ws] of Object.entries(lock.workspaces ?? {})) {
      if (!relDir || relDir === '.') continue;
      if (typeof ws?.name === 'string' && ws.name) workspaceDirs.set(ws.name, resolve(root, relDir));
    }
    for (const { key, kind, path } of packages) {
      if (kind === 'workspace') workspaceDirs.set(key, resolve(root, path));
    }
    const lockKeys = new Set(packages.map((pkg) => pkg.key));
    const memberNodeModules = [...workspaceDirs.entries()].filter(([, dir]) => existsSync(resolve(dir, 'node_modules')));
    for (const pkg of packages) {
      const { key, kind, path } = pkg;
      if (kind === 'root' || kind === 'registry' || kind === 'other') continue;
      const isSelected = selectedKeys.has(key);
      const checkLocalSource = () => {
        if (kind === 'file' || kind === 'workspace') checked(resolve(root, path));
        else if (kind === 'link' && existsSync(resolve(root, path))) checked(resolve(root, path));
      };
      if (isSelected) checkLocalSource();
      const checkInstalled = kind === 'workspace' ? checked : walk;
      const segments = splitLockPackageKey(key);
      if (!segments.length) continue;
      const installedPaths = [];
      if (segments.length === 1) {
        const atRoot = findInstalled(root, segments[0]);
        if (atRoot) installedPaths.push(atRoot);
        for (const [wsName, wsDir] of memberNodeModules) {
          if (lockKeys.has(`${wsName}/${segments[0]}`)) continue;
          const atWs = resolve(wsDir, 'node_modules', segments[0]);
          if (lstatOrNull(atWs) !== null) installedPaths.push(atWs);
        }
      } else {
        const inWorkspace = workspaceDirs.has(segments[0]);
        let curDir = inWorkspace ? workspaceDirs.get(segments[0]) : root;
        const tail = inWorkspace ? segments.slice(1) : segments;
        let installed = null;
        for (const seg of tail) {
          const direct = resolve(curDir, 'node_modules', seg);
          if (lstatOrNull(direct) === null) { installed = null; break; }
          installed = direct;
          curDir = checked(installed);
        }
        if (installed) installedPaths.push(installed);
      }
      if (!installedPaths.length) continue;
      if (!isSelected) {
        checkLocalSource();
        if (kind === 'tarball') {
          for (const ref of lockArchiveRefs(root, lock, packages, () => false, DEFAULT_INSTALL_CONFIG)) {
            if (ref.key === key) checkArchive(ref);
          }
        }
      }
      for (const installed of installedPaths) checkInstalled(installed);
    }
    return;
  }
  const manifests = packageManifests(root);
  const rootPkg = manifests[0]?.pkg;
  for (const { dir, pkg } of manifests) {
    for (const [name, rawSpec] of packageDependencies(pkg, dir === root, config)) {
      const isCatalog = typeof rawSpec === 'string' && rawSpec.startsWith('catalog:');
      const spec = isCatalog ? resolveCatalogSpec(rootPkg, name, rawSpec) : rawSpec;
      if (typeof spec !== 'string') continue;
      const localPath = localPackagePath(spec);
      const isLink = spec.startsWith('link:');
      if (localPath === null && !isLink) continue;
      const specBase = isCatalog ? root : dir;
      const installed = findInstalled(dir, name);
      if (!installed) continue;
      if (localPath !== null) checked(resolve(specBase, localPath));
      walk(installed);
    }
  }
}
