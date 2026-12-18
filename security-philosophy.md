# Exact Security Philosophy

Exact is an all-platform application framework that compiles declarative UI ([Contract](docs/contract-for-humans.md)) and typed data logic to native platform hosts (AppKit on macOS, UIKit on iOS, Material 3 and Android Canvas on Android, painted hosts on Linux and Windows) and to a ~20 KB ES module over the browser DOM on the web.

This document states the principles behind Exact's security design, defines its adversary model and trust boundaries, details the mechanisms enforced in this repository today versus those planned in `exact3` and `ibex3`, and describes how Exact combines formal verification with automated testing. For vulnerability reporting, see [SECURITY.md](SECURITY.md).

## Principles

1. **Shrink the attack surface.**
   The strongest control is code that is never linked. Native Exact apps ship a `#![forbid(unsafe_code)]` Rust core over real platform views—no Chromium, no V8 JIT, no Node.js runtime, no JavaScript engine at all when unused, no updater or WebKit when unused, and fail-closed production builds that compile out development and agent instrumentation.

2. **Enforce capability security everywhere.**
   Authority is carried, never ambient. Views are pure, typed declarations with no I/O and no raw HTML sinks. Every external capability—network origins, filesystem subtrees, SQLite databases, secrets, child processes, device sensors—is default-deny, declared once in `grants`, enforced in Rust below JavaScript, compiled into OS entitlements and render-server security headers, and bounded by a baked grant ceiling in production binaries. Next, in Exact 3's Rust JavaScript engine (`ibex3`), we are moving per-package object-capability confinement inside the JS VM itself.

3. **Prove everything we can.**
   Where a language or verifier property can be stated mathematically, we prove it in Lean 4 rather than relying only on tests. Contract has a machine-checked Lean 4 formal semantics proving type soundness, transaction laws, compiler lowering, and component expansion ([`semantics/README.md`](semantics/README.md)), and the Rust expression VM ([`runner/src/machine.rs`](runner/src/machine.rs)) is extracted to Lean 4 via Charon and Aeneas with zero `sorry` ([`semantics/vm-extract/README.md`](semantics/vm-extract/README.md)). In our sibling [`expo/ibex3`](https://github.com/expo/ibex3/tree/main/formal/aristotle) repository, we also use Harmonic's **Aristotle** for code-level release-binary verification audits alongside Lean 4 models.

4. **Use AI and automation aggressively on everything we can't prove.**
   Everything outside formal proofs is exercised continuously by deterministic automation and AI review: differential testing against the Lean 4 oracle, deterministic seekable-clock and seeded-RNG drives (`scripts/agent.mjs`), AI-authored and multi-family AI-reviewed code changes, automated blocking gates (`scripts/gate.mjs`), and hourly cross-platform test and regression-bisection runs (`scripts/async.mjs`).

---

## How Exact thinks about security

Cross-platform application frameworks accumulate security debt when general-purpose layers stack faster than teams can harden them. Modern Electron ships strong defaults (`contextIsolation: true`, `sandbox: true`, `nodeIntegration: false`) and Chromium's multi-process site isolation, yet every app still bundles tens of millions of lines of C++ rendering and JIT code and inherits Chromium's ongoing CVE cadence alongside any bug in preload or IPC handlers. React escapes JSX by default, yet real web apps accumulate sprawling client-side npm trees, raw HTML escape hatches, and manually maintained CSP headers that drift from what the app fetches. React Native avoids Chromium, yet scatters native permissions across platform manifests, config plugins, and third-party native modules with no unified inventory of what the app can reach.

Exact approaches security on two axes: **architecture** (shrink the surface and eliminate ambient authority) and **assurance** (prove core invariants mathematically and test everything else continuously).

- **Structural surface reduction.** Because Contract compiles ahead of time into a static plan with no JavaScript in the view layer, view-layer HTML/script injection is excluded by construction. Because native hosts render with AppKit, UIKit, and a `#![forbid(unsafe_code)]` Rust kernel rather than an embedded browser, desktop and mobile apps omit Chromium, V8, and Node.js. Because optional subsystems—Hermes bytecode execution, `WKWebView`, GPU shaders, and the over-the-air updater—are linked only when used, simpler apps ship strictly less code.
- **Unified, auditable capability manifests.** Every external capability is declared once in `grants`, enforced at a single Rust chokepoint below JavaScript, compiled into OS entitlements, privacy manifests, and render-server CSP/`Permissions-Policy` headers, and summarized in a single `deploy` reach table ([`bake/src/reach.rs`](bake/src/reach.rs)).
- **Explicit honesty about boundaries.** Exact's grant system is an **app-wide capability manifest and defense-in-depth boundary**, not an OS-level multi-tenant sandbox for hostile native code or memory-corrupting C/C++ exploits. Native TypeScript apps run in **one OS process** linking unmodified C++ Hermes (`hermesvmlean`), C `libsqlite3`, platform SDKs, and thin `unsafe` FFI shims. If memory corruption occurs inside those C/C++ or FFI components—or if first-party native code (`data/`, Swift/Kotlin modules, `hatch`) makes direct OS calls—Rust grant checks are bypassed and the **operating system sandbox** is the enforcing boundary.

---

## Adversary model and trust boundaries

### Adversaries in scope

1. **Accidental application bugs.** Unescaped view data, `javascript:` URLs, open `3xx` redirects, path traversal, over-broad entitlements, forgotten production flags, or drifting CSP headers.
2. **Compromised pure-JS dependencies.** A malicious or hijacked pure-JS npm package imported by `app.ts` attempting to read ungranted files, exfiltrate data to undeclared origins, call `eval`/`Function`, or invoke Node/OS APIs. *(Important scope limit: today Rolldown bundles `app.ts` and all npm packages into one JS module sharing the app's full grant set and secrets—a compromised dependency is blocked from reaching **outside** the app's grants, not isolated from the app's **own** grants.)*
3. **Malicious network peers and untrusted content.** Remote APIs issuing cross-origin redirects toward internal or cloud-metadata hosts, malformed JSON crossing the data seam, or untrusted Markdown and links (including LLM-generated text) displayed in the UI.
4. **Compromised update origin or stolen OTA signing key (when `deploy.store = "A"`).** Tampered, replayed, downgraded, equivocating, or grant-widening update bundles, plus explicit modeling of signing-key compromise below.
5. **Localhost DNS-rebinding against the dev loop.** Malicious web pages probing `host/web/dev.mjs`.

### Out of scope (enforced by the OS or external review, not Exact)

1. **In-process C/C++ or `unsafe` FFI memory corruption.** Native hosts share one address space with C++ `hermesvmlean`, C `libsqlite3`, platform frameworks (AppKit/UIKit/WebKit/NSURLSession), and narrow `unsafe` Rust FFI boundaries (`grants/`, `filesystem/`, `update/`, `js/`, `gpu/`). A memory-safety bug in those components bypasses Rust checks; the OS sandbox is the fallback.
2. **Hostile first-party native code.** Custom Rust data crates (`data/`), Swift/Kotlin native modules, and `hatch` views execute with full process privileges.
3. **Compromised host OS or privileged local attacker.** Exact cannot protect local files or keychain items from a compromised kernel or root user.

### Trust boundaries

| Boundary | What Exact protects against | Real enforcer today (`exact2`) |
|---|---|---|
| **View layer (Contract)** | View-layer XSS, raw HTML injection, `javascript:` links, untyped data shapes reaching UI, unsafe HTML in LLM Markdown | Contract compiler (`contract/`), closed `shape` conformance, URL scheme filtering, pure `#![forbid(unsafe_code)]` Rust Markdown parser (`markdown/src/lib.rs`), DOM/native host emitters *(Lean 4 proves language correctness, not host escaping)* |
| **TypeScript logic & pure-JS dependencies** | Ungranted network egress, redirect-laundered SSRF, path traversal and symlink escapes, SQLite filesystem escapes, `eval`/`Function`, ambient Node/OS APIs | App-wide default-deny Rust admission below Hermes (`grants/`, `filesystem/`, `vendor/ibex/`) on native; browser sandbox + render-server CSP on web *(per-package OCap is on the `ibex3` roadmap)* |
| **App process on native OS** | Compromised app code or C/C++ memory corruption reaching user files, hardware, or other apps | iOS/Android app sandboxes; macOS App Sandbox when built with `exact appstore`, `mac --sandbox`, or `exact release --sandbox` *(default `exact release` uses Hardened Runtime without App Sandbox; **no OS process sandbox on Linux or Windows**)* |
| **Secrets and local data** | Token exposure to view code, cross-origin credential leakage on redirects, JS-readable web session tokens | OS Keychain (`secret.keep`, optional biometric `user-presence`) + `{secret:name}` below the seam on native; `HttpOnly; Secure` `__Host-` cookies recommended on web *(SQLite and `app:/data` rely on OS disk encryption, not app-level DB encryption)* |
| **Over-the-air updates (opt-in)** | Tampered bundles, rollbacks, equivocation, crash-loop bricking, plan grant widening | Ed25519 `verify_strict` or composite `MLDSA65-Ed25519-SHA512` (RFC 10073) verification (`update/`), monotonic `seq`, `compatibilityId`, client-side `grantCeiling` enforcement on production boot/load (`runner/src/grants.rs`), or `deploy.store.<platform> = "0"` to omit OTA completely |
| **Custom native code (`data/`, modules, `hatch`)** | *Out of scope for Exact's grant checker* | OS sandbox, code signing, and code review |

---

## Execution surface and memory safety

### Native hosts: single-process TCB and safe Rust core

On macOS and iOS, Exact builds a native Swift executable (`AppKit` on macOS, `UIKit` on iOS, `CoreText` for text) statically linked to Exact's Rust core.

- **No Chromium, no V8, no Node.js.** Native apps omit Chromium's rendering engine, V8 JIT, and Node runtime.
- **On-demand `WKWebView` with explicit mode boundaries.** Apps without `iframe` never link or initialize WebKit. When an app uses `iframe`, WebKit lazy-loads via an on-demand arm ([`host/apple/webarm/WebArm.swift`](host/apple/webarm/WebArm.swift), [`host/apple/Sources/ExactWebViews/WebModule.swift`](host/apple/Sources/ExactWebViews/WebModule.swift)):
  - Bundled app asset pages with `sandbox` load directly with an HTTP `Content-Security-Policy: sandbox ...` header.
  - Unsandboxed `http(s)` URLs (including partitioned web views, which WebKit cannot combine with `sandbox`) load directly as top-level `WKWebView` documents.
  - Sandboxed remote `http(s)` URLs load inside a wrapper document's inner `<iframe>` carrying the HTML `sandbox` attribute.
- **Compiler-enforced memory safety in the core.** The Contract compiler (`contract/*`), plan format ([`plan/src/lib.rs`](plan/src/lib.rs)), layout kernel ([`kernel/src/lib.rs`](kernel/src/lib.rs)), motion evaluator ([`motion/src/lib.rs`](motion/src/lib.rs)), router ([`route/src/lib.rs`](route/src/lib.rs)), Markdown parser ([`markdown/src/lib.rs`](markdown/src/lib.rs)), bake pipeline ([`bake/src/lib.rs`](bake/src/lib.rs)), and non-test runner ([`runner/src/lib.rs`](runner/src/lib.rs)) compile with `#![forbid(unsafe_code)]`. `unsafe` Rust is confined to thin OS/FFI boundaries (the Apple C ABI, Hermes C++ shim, POSIX `*at` syscalls, SQLite bindings, GPU shims, and update store locking).
- **Public Apple SDK APIs only.** Shipped Apple binaries call no private Apple APIs and reference no private class names or undocumented keys ([App Review Guideline 2.5.1](https://developer.apple.com/app-store/review/guidelines/#software-requirements)), checked by [`host/apple/inspect-gate.test.mjs`](host/apple/inspect-gate.test.mjs).

### Optional, bytecode-only JavaScript execution

- **Zero JS when unused.** Apps whose data comes from declarative HTTP/GraphQL `source` blocks in Contract or from Rust data crates link no JavaScript engine at all.
- **JIT-less Hermes bytecode interpreter.** When an app includes `app.ts`, build-time baking bundles TypeScript and pure-JS dependencies with Rolldown and compiles ahead of time via `hermesc` to Hermes bytecode (`.hbc`). Native hosts link `hermesvmlean`—unmodified C++ Hermes compiled without a JIT or JS parser—from SHA-256-pinned bundles authenticated against build receipts ([`vendor/ibex/crates/hermes-lean-sys/src/lib.rs`](vendor/ibex/crates/hermes-lean-sys/src/lib.rs)). This is the same underlying C++ JS engine React Native uses, sharing its C++ memory-safety TCB while removing JIT attack surface.
- **No runtime code generation or Node APIs.** Because `hermesvmlean` links no JS parser/compiler, `eval()` and `new Function()` fail natively; `setTimeout` refuses string callbacks on every host. There is no ambient `fs`, `child_process`, `net`, or host `process.env` in JS—only a minimal frozen `process` shim (`{ env: { NODE_ENV }, versions: {}, release: {} }`). The bundler refuses `.node` native addons, unresolved `node:*` imports, and dynamic `require`/`import`.

---

## Presentation/logic separation, untrusted content, and web security

### Contract views and untrusted / LLM-generated content

- **Pure views, no HTML sinks.** Contract expressions are pure, non-recursive, and have no I/O or DOM access. There is no `innerHTML`, `outerHTML`, `insertAdjacentHTML`, or `dangerouslySetInnerHTML` in Contract or in `host/web-js/`.
- **Closed schema boundary.** Data crosses from `app.ts` or Rust into UI views only as values conforming to declared closed `shape` types (`Value::conforms`).
- **Untrusted Markdown and links.** Apps rendering untrusted or LLM-generated Markdown use Exact's pure `#![forbid(unsafe_code)]` Rust parser ([`markdown/src/lib.rs`](markdown/src/lib.rs)), which treats raw HTML as **inert text** rather than executable markup. Navigation, links, `openURL`, and framed views reject `javascript:` and disallowed URL schemes.

### Web builds, CSP scope, and sessions

- **Minimal client payload.** The default web target (`host/web-js/`) compiles Contract ahead of time into one ES module over a ~20 KB DOM runtime.
- **Where CSP is emitted—and where it is not:**
  - **Exact's render server** ([`host/render/src/csp.rs`](host/render/src/csp.rs), [`host/render/src/serve.rs`](host/render/src/serve.rs)) automatically emits `Permissions-Policy` (denying hardware sensors unless the matching `device.*` grant is declared) and `Content-Security-Policy` ([W3C CSP3](https://www.w3.org/TR/CSP3/)):
    - Strict directives: `default-src 'self'`, `object-src 'none'`, `base-uri 'self'`, `frame-ancestors 'self'`, `connect-src` narrowed to `'self'` plus declared `net.fetch`/`net.websocket` origins, and `script-src` admitting `'self'`, SHA-256 hashes of Exact's baked scripts, and `'wasm-unsafe-eval'` (emitted on every render-server page, without `'unsafe-eval'` or `'unsafe-inline'`).
    - Explicitly permissive defaults to be aware of: `style-src 'self' 'unsafe-inline'`, `img-src 'self' data: blob: https:`, `media-src 'self' blob: https:`, `frame-src 'self' https:`, and `worker-src 'self' blob:`. In addition, `host.web.csp` allows an app manifest to widen directives (including `'unsafe-eval'`) or set `csp: false` to disable CSP.
  - **Static web exports and dev pages:** Static web roots built by `deploy` and local dev pages emit **no CSP headers** ([`docs/reference.md`](docs/reference.md)). Deploy static sites behind a reverse proxy or CDN configured with equivalent CSP and `Permissions-Policy` headers.
- **Web containment honesty.** On the web, `app.ts` and its npm dependencies execute in the browser's JavaScript realm. Exact's web wrappers ([`host/web-js/ts-fetch.js`](host/web-js/ts-fetch.js)) check grants for parity and catch accidental bugs, but cannot stop a compromised npm package from bypassing JS wrappers; the real web boundary is the browser sandbox, Same-Origin Policy, and server-emitted CSP.
- **Credentials and sessions.** On native hosts, `secret.keep <name>` stores secrets in the OS Keychain (supporting optional biometric `user-presence`), and declarative sources can interpolate `{secret:name}` directly into request headers below the UI seam. On the web, Exact recommends server-set `HttpOnly; Secure` `__Host-` cookies ([`docs/recipes/web-sessions.md`](docs/recipes/web-sessions.md), [RFC 6265](https://www.rfc-editor.org/rfc/rfc6265)).

---

## Capability security — today and in `ibex3`

An Exact app declares every external capability in `grants` (for example, `net.fetch https://api.example.com`, `fs.read app:/data`, `sqlite.open app:/data/app.db`, `secret.keep token`, `device.camera purpose.camera`).

### App-wide enforcement below JavaScript (`exact2` today)

On native hosts, every I/O request from `app.ts` or declarative Contract sources passes through Rust admission checks ([`grants/src/lib.rs`](grants/src/lib.rs), [`vendor/ibex/crates/ibex2/src/boundary.rs`](vendor/ibex/crates/ibex2/src/boundary.rs)) before reaching any OS or network API. Today this is an **app-wide default-deny allow-list** shared across the bundled JS module:

- **Network (`net.fetch`, `net.websocket`):**
  - Exact origin tuple matching (`scheme`, normalized `host`, `port`), explicit subdomain wildcards (`https://*.example.com`), or explicit scheme grants (`https:`).
  - **Hop-by-hop redirect validation:** Native HTTP transports disable automatic redirects (for example, `NSURLSession` returns `nil` on redirect in [`vendor/ibex/crates/ibex2/src/transport/darwin_http.mm`](vendor/ibex/crates/ibex2/src/transport/darwin_http.mm)) so Rust validates every `3xx` hop (`admit_hop` in [`vendor/ibex/crates/ibex2/src/stdlib/fetch.rs`](vendor/ibex/crates/ibex2/src/stdlib/fetch.rs)), blocking redirect-laundered cross-origin SSRF. Cross-origin redirects strip `Authorization`, `Cookie`, and `Proxy-Authorization` per the [WHATWG Fetch Standard](https://fetch.spec.whatwg.org/).
  - **Syntactic hostname scope and cloud metadata:** `net.fetch local-network`, `net.fetch http:` and `net.fetch https:` refuse literal cloud metadata addresses (`169.254.169.254`, its IPv4-mapped IPv6 form, and `[fd00:ec2::254]`; [`grants/src/local.rs`](grants/src/local.rs)), and development-only `local-network development` grants are refused in production bakes. Hostname checks are **syntactic** rather than resolved-IP pinning—[`host/executor/src/reach.rs`](host/executor/src/reach.rs) documents the DNS-resolution TOCTOU race, so grant checks alone do not eliminate DNS rebinding. Prefer named origins over scheme-wide grants.
- **Filesystem (`fs.read`, `fs.write`):**
  - Scoped to virtual namespaces (`app:/data`, `app:/cache`, `app:/tmp`, read-only `bundle:/`, user-picked `doc:/`), matched by whole components and rejecting `.`, `..`, backslashes, and NUL bytes ([`grants/src/lib.rs`](grants/src/lib.rs)).
  - Native file operations walk from owned directory file descriptors via `openat`, `mkdirat`, and `unlinkat` with `O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK`, rejecting symlinks, FIFOs, and device nodes ([`filesystem/src/directory.rs`](filesystem/src/directory.rs)).
- **SQLite (`sqlite.open`):**
  - Enforced through SQLite's native authorizer callback ([`vendor/ibex/crates/ibex2-sqlite/src/tests.rs`](vendor/ibex/crates/ibex2-sqlite/src/tests.rs)), refusing `ATTACH`, `DETACH`, `load_extension`, `writable_schema`, `temp_store_directory`, and any `PRAGMA` outside a narrow allow-list.
- **Desktop subprocesses and login environment (`process.spawn`, `env.read login:`):**
  - Desktop apps that explicitly need child processes or login-shell variables declare them by name in `grants` (`process.spawn bundle:/...`, `process.spawn path:<tool>`, `env.read login:<NAME>`; [`grants/src/process.rs`](grants/src/process.rs)). Because `env.read login:` invokes the user's login shell and non-bundle `process.spawn` executes external binaries, both are **refused at build time** in sandboxed macOS builds (`exact appstore`, `exact release --sandbox`).
- **Local data at rest:** SQLite databases, `storage.kv`, `app:/data`, and saved traces/logs are stored without application-layer database encryption; confidentiality at rest relies on OS full-disk encryption and platform file protection. Keep credentials in `secret.keep` (OS Keychain), not ordinary app files.

### OS sandboxing and derived Apple entitlements

Exact rejects arbitrary free-form Apple entitlements and arbitrary Apple-namespace `Info.plist` keys ([`host/apple/plist.mjs`](host/apple/plist.mjs)), deriving them instead from `grants` and typed manifest fields:

| Target / build command | OS sandbox status | Entitlement / manifest derivation |
|---|---|---|
| **macOS Developer ID (`exact release`)** | **Hardened Runtime (`--options runtime`), unsandboxed by default** | Signs inside-out, notarizes, staples, and adds only grant-required Hardened Runtime entitlements (such as `device.audio-input`). |
| **macOS Developer ID sandboxed (`exact release --sandbox`)** | **Hardened Runtime + Apple App Sandbox** | Derives [App Sandbox](https://developer.apple.com/documentation/security/app-sandbox) entitlements strictly from `grants` without dev-server `network.client` ([`host/apple/presence.mjs`](host/apple/presence.mjs), [`host/apple/assets.mjs`](host/apple/assets.mjs), [`scripts/exact.mjs`](scripts/exact.mjs), [`bake/src/sandbox.rs`](bake/src/sandbox.rs)); refuses `home:` paths, absolute paths, `env.read login:`, and non-bundle `process.spawn`. |
| **Mac App Store (`exact appstore`)** | **Apple App Sandbox (mandatory)** | Same strict grant-derived sandbox entitlements ([`host/apple/appstore.mjs`](host/apple/appstore.mjs)); enforces `deploy.store.macos = "0"` unconditionally. |
| **iOS & Android** | **Platform OS app sandbox** | Localized `InfoPlist.strings` usage strings, `PrivacyInfo.xcprivacy` required-reason APIs, and Android manifest permissions derived from `grants` and binary imports. |
| **Desktop Linux & Windows** | **No OS process sandbox** | Rust grant checks enforce the application boundary; OS-level sandboxing (containers, AppArmor/SELinux, AppContainer) must be applied externally if required. |

Note one macOS App Sandbox constraint: Apple's sandbox provides a single coarse `com.apple.security.network.client` entitlement, so **any** declared network origin grant enables outbound TCP/UDP at the OS sandbox layer; per-origin narrowing is enforced by Exact's Rust grant checker.

### Moving object-capability security inside `ibex3` (roadmap)

Today, capability checks wrap unmodified C++ Hermes from below across a single bundled JS module. In Exact 3, we are building **`ibex3`** ([`expo/ibex3`](https://github.com/expo/ibex3)) to enforce per-package object-capability confinement inside Exact's own Rust JS/TS engine ([`llp/0006.005-capability-security-model.rfc.md`](https://github.com/expo/ibex3/blob/main/llp/0006.005-capability-security-model.rfc.md)):

- **Compile-time lexical capability binding per lockfile-pinned `PackageId`:** Packages receive capabilities only via explicit `exact:*` virtual imports (or opt-in `inject_globals`), with package-to-package import edge allow-lists and path confinement—preventing a transitive npm dependency from inheriting the app's full grants.
- **Unforgeable, attenuated, revocable `HostCap` handles:** Host effects cross explicit host-minted handles in a host-owned generational `CapTable` checked against a synchronous `RevocationEpoch` before host commit.
- **Hardened intrinsics and no runtime compiler:** `lockdown_intrinsics` freezes primordials, `Function.prototype.constructor` throws `ForbiddenGlobal`, legacy `RegExp.$1–$9` global channels are absent, and no parser/compiler ships in production runtime binaries.
- **Honest tradeoff — bespoke VM risk:** `ibex3` is not yet wired into `exact2` or `exact3` hosts, has not yet completed Test262 or unmodified real-world JS SDK suites, and introduces a custom VM (own GC, `mmap` cage, `.ibc` verifier, C dispatch loop). Retiring custom-VM memory-corruption risk requires continuous coverage-guided fuzzing, GC-stress and sanitizer runs (`ASan`/`UBSan`), formal verification of critical verifier/value invariants, and external third-party review before production adoption.

---

## Formal verification (Lean 4, Charon/Aeneas, and Aristotle)

Exact distinguishes clearly between **language/VM correctness proofs** and **security-control proofs**:

### What is machine-checked in Lean 4 today (`exact2`)

The repository ships a Lean 4 formal semantics of Contract ([`semantics/README.md`](semantics/README.md)):

- **Operational, big-step, and axiomatic semantics:** Contract expressions, statements, rendering, settlement, routing, and Hoare-logic transaction laws ([`semantics/Contract/Axiomatic.lean`](semantics/Contract/Axiomatic.lean)).
- **Type soundness, arithmetic, lowering, and expansion:** Machine-checked proofs that well-typed Contract programs never go wrong ([`semantics/Contract/StepSound.lean`](semantics/Contract/StepSound.lean), [`semantics/Contract/BootSound.lean`](semantics/Contract/BootSound.lean)), IEEE-754 binary64 rounding ([`semantics/Contract/Binary64Facts.lean`](semantics/Contract/Binary64Facts.lean)), bytecode lowering, and component expansion.
- **Extracted Rust expression VM ([`semantics/vm-extract/README.md`](semantics/vm-extract/README.md)):** [`runner/src/machine.rs`](runner/src/machine.rs) is extracted from Rust MIR to Lean 4 via **Charon** and **Aeneas** and proved to refine [`semantics/Contract/Vm.lean`](semantics/Contract/Vm.lean) with **zero `sorry`** and standard Lean axioms only ([`semantics/vm-extract/check.sh`](semantics/vm-extract/check.sh)).
- **Application invariant proofs:** `contract lean` compiles Contract apps to Lean 4 terms to prove app-level state invariants ([`semantics/Apps/Proofs/`](semantics/Apps/Proofs/)).

**Exact scope limits of these Lean proofs:**
1. They prove **Contract language and VM correctness**—they do **not** currently prove `grants/`, `filesystem/`, SQLite authorization, web CSP generation, OTA cryptography, or host view escaping.
2. `semantics/vm-extract/` instantiates `machine.rs` with modeled `Val`/`Host` types (production `vm.rs` adapters are verified by code reading and differential testing), does **not** prove absence of panics, and is host-optional when pinned `CHARON` is not installed.
3. The proved `runner/src/machine.rs` executes on native hosts and wasm fixtures; it **does not execute on the default web JS target** (`host/web-js/` compiles Contract bytecode to JS, which is verified instead by differential testing against the Lean 4 oracle).

### Harmonic Aristotle verification audits in `expo/ibex3`

In our public sibling repository [`expo/ibex3`](https://github.com/expo/ibex3), we use Harmonic's **Aristotle** alongside `expo/ibex3`'s Lean 4 oracle (`formal/IbexFormal/`) for x86-64 release-binary code-level verification audits, archived under [`formal/aristotle/`](https://github.com/expo/ibex3/tree/main/formal/aristotle) (pinned to `expo/ibex3` commit `4aad5cc`):

- **`ibex3-value-encoding` (`crates/ibex-value`):** 6/7 properties proved; refuted 1 non-canonical immediate (`SmallValue(47)`) and surfaced 1 pointer-alignment bug (`HeapPtr32(1)`), both fixed and regression-tested on `main`.
- **`ibex3-aot-loop-fuel-v3` (`crates/ibex-aot`):** 3/3 concrete partial-correctness and zero-UB proofs plus 2M randomized differential cases; 2 findings fixed on `main`.
- **`ibex3-bc-verifier-v3` (`crates/ibex-bc`):** 6/6 core safety properties proved; refuted 3 concrete verifier boundary bugs (`code_within_code_section`, `exception_handler_try_end_boundary`, `name_str_in_bounds`), all 3 fixed and regression-tested on `main`.

These Aristotle runs are **archived point-in-time release-binary audits in `expo/ibex3`**, not continuous CI gates in `exact2`.

---

## AI and automation for everything we can't prove

### Deterministic verification and adversarial suites

- **Continuous differential testing against the Lean 4 oracle:** `contract-difftest` runs scripted and randomized Contract programs through the Rust runner, the web JS target, and the Lean 4 semantics oracle in the hourly lane (`scripts/async.mjs`), asserting exact step-by-step parity.
- **Deterministic drives and seekable clocks:** `scripts/agent.mjs` drives every host under a seekable clock and seeded randomness to reproduce timing, auth, and navigation edge cases deterministically.
- **Mutating seeded-defect suites (in `exact3`):** `exact3`'s `delivery/` crate pairs its tests with **80 source-mutation patches** (`delivery/tests/seeds/`) injecting concrete security bypasses (skipped signature checks, symlink/FIFO opens, dropped rollback/freshness floors, widened grant envelopes) and asserting every mutation is caught.
- **Automated gates and hourly bisection:** Every change passes [`scripts/gate.mjs`](scripts/gate.mjs) (formatting, file caps, boot invariants, Cargo check, unit suites), while [`scripts/async.mjs`](scripts/async.mjs) runs full cross-platform builds, app drives, XCTests, `inspect-gate.test.mjs`, and automatic regression bisection every hour.
- **Standing gap — coverage-guided fuzzing:** Continuous `cargo-fuzz` / libFuzzer harnesses across binary decoders (`plan/`, `update/`), `markdown/`, `grants/`, `filesystem/`, and `ibex3`'s verifier/GC remain a priority pre-1.0 gap.

### Engineering workflow and build supply chain

Exact is built with an **AI-authored, multi-family AI-reviewed** engineering model: AI agents author code changes and independent blind review panels across multiple model families audit architectural, security, and implementation changes. Exact intentionally does **not** use `CODEOWNERS` or require human approval on every commit.

Organizations evaluating Exact for internal or production use should adopt corresponding supply-chain controls:

- **Pin exact commits.** Exact has no versioned releases, tags, or backported CVE branches yet; apps consume the checkout by path. Pin a specific git commit, inspect diffs, and run your own security checks (including `bun test host/apple/inspect-gate.test.mjs` against production bakes) before updating the pin.
- **Understand build caches.** Local development-trust builds reuse cached artifacts across worktrees under `~/.cache/exact/` ([`scripts/kept-crates.mjs`](scripts/kept-crates.mjs)); **`EXACT_UPDATE_TRUST=production` builds bypass `kept-crates`** and compile cleanly. On CI or shared machines, run production builds in ephemeral clean workspaces with `EXACT_UPDATE_TRUST=production`.

---

## Over-the-air updates and delivery

- **Check `deploy.store.<platform>` explicitly.** `exact new` and first native builds write `"0"`, and absent `android` defaults to `"0"`, whereas [`contract/cli/src/manifest.rs`](contract/cli/src/manifest.rs) defaults an omitted native `deploy.store.<platform>` to `"A"`. Always set `deploy.store.<platform>` explicitly in `app.json`.
- **Zero-OTA builds (`deploy.store.<platform> = "0"` — recommended for high-assurance `exact2` apps):** Omits `exact-update` completely—no updater code is linked, no verification keys are embedded, and no update endpoint is contacted. `exact appstore` enforces `"0"` unconditionally ([App Review Guideline 2.4.5(vii)](https://developer.apple.com/app-store/review/guidelines/#apps-for-mac)).
- **Signed OTA builds (`deploy.store.<platform> = "A"`):**
  - **Strict Ed25519 or composite `MLDSA65-Ed25519-SHA512` verification:** Each binary trusts keys of one kind (all Ed25519 or all composite; mixed tables are refused at bake and load). Ed25519 cohorts verify heads with Ed25519 `verify_strict` ([RFC 8032](https://www.rfc-editor.org/rfc/rfc8032), `ed25519-dalek`); composite cohorts verify heads with `MLDSA65-Ed25519-SHA512` ([RFC 10073](https://www.rfc-editor.org/rfc/rfc10073)), requiring both the ML-DSA-65 and Ed25519 signatures to verify and refusing Ed25519-only or unsigned heads. Signatures cover deterministic canonical JSON ([`update/src/envelope.rs`](update/src/envelope.rs), [`update/src/signing.rs`](update/src/signing.rs)), binding app ID, channel, `compatibilityId`, monotonic `seq`, and SHA-256 digests of the plan, asset index, and module bytecode.
  - **Anti-rollback, equivocation, and crash recovery:** Enforces a monotonic `seq` floor, rejects conflicting digests for the same `seq`, verifies every artifact's SHA-256 before activation, and rolls back automatically on crash loops ([`update/src/store.rs`](update/src/store.rs)).
  - **Grant ceiling enforced on client and publisher:** The app's `grantCeiling`, runtime ABI, and native module roster are hashed into `compatibilityId` ([`bake/src/compat.rs`](bake/src/compat.rs)), and production hosts ([`host/apple/src/host.rs`](host/apple/src/host.rs), [`host/painted/src/delivery.rs`](host/painted/src/delivery.rs), [`runner/src/grants.rs`](runner/src/grants.rs)) verify that every plan-declared `source` origin stays within the binary's baked `grantCeiling` at boot and activation.
  - **What OTA can replace:** When `rustMode == "off"` (the default for Contract-only or TypeScript apps), OTA delivers plans, assets, and Hermes `.hbc` bytecode only. When an app opts into replaceable Rust (`rustMode` = `wasm`, `native`, or `tiered`), signed updates **can** replace the app's Rust module (`rust/app.module.{dylib,so,dll,wasm}`; [`host/apple/Sources/ExactUpdates/Updates.swift`](host/apple/Sources/ExactUpdates/Updates.swift), [`host/painted/src/delivery.rs`](host/painted/src/delivery.rs)).
  - **Signing-key compromise and key custody:** An attacker who can produce a valid update signature for a cohort gains **full execution within the binary's grant ceiling** (access to every granted origin, secret, and local user file). In an Ed25519 cohort, compromising one Ed25519 signing key suffices; in a composite `MLDSA65-Ed25519-SHA512` cohort, forging a head requires both the ML-DSA-65 and Ed25519 halves of a trusted key (Ed25519-only heads are refused). Because `exact2` bakes flat trust roots with no in-place key rotation (offline threshold root rotation is implemented in `exact3`'s `trust/` crate), recovering from a compromised key or moving between Ed25519 and composite keys requires shipping a new signed native binary, which starts a new cohort with its own update stream while installed binaries remain on theirs. For sensitive apps that enable `"A"`, hold signing keys exclusively in HSM/CI secrets, separate keys per channel, and avoid `push --watch`, `deploy.activate: "immediate"`, and accountless AppDrop origins (AppDrop authenticates writes with bare Ed25519 keys only and refuses composite trust roots).

---

## Development and agent surfaces excluded from production

- **Fail-closed Swift compilation on Apple:** [`host/apple/Package.swift`](host/apple/Package.swift) defines `EXACT_AGENT`, `EXACT_INSPECT`, `EXACT_ATTACH`, and `EXACT_WIDGET_GALLERY` **only** when `EXACT_UPDATE_TRUST=development` (or `EXACT_TESTS=1`). Missing or non-development values fail closed to production so inspection, attach listeners, and private-API test hooks cannot leak into shipped binaries by omission. [`host/apple/inspect-gate.test.mjs`](host/apple/inspect-gate.test.mjs) verifies source gating (including the unset-env fail-closed case) and inspects production bakes when present; note that it runs in the hourly async lane rather than the 30-second blocking gate.
- **Production environment stripping:** Production Apple and painted hosts unset development overrides—including `EXACT_AGENT`, `EXACT_STORE`, `EXACT_MODULES`, and dev-plan URLs—before initialization ([`host/apple/Sources/ExactKit/ExactEnv.swift`](host/apple/Sources/ExactKit/ExactEnv.swift), [`host/painted/src/app.rs`](host/painted/src/app.rs)).
- **Dev server DNS-rebinding guard:** [`host/web/dev.mjs`](host/web/dev.mjs) rejects unrecognized `Host` headers with HTTP `421` (`cache-control: no-store`).

---

## Comparison with other application stacks

| Dimension | Electron (macOS) | React (Web) | React Native | Native Swift (macOS) | **Exact (`exact2`)** |
|---|---|---|---|---|---|
| **Rendering / JIT surface** | Bundled Chromium + V8 JIT + Node.js | User's browser | Native views + Hermes (no JIT) + JSI | Native AppKit / SwiftUI | **AppKit/UIKit + Rust core (`#![forbid(unsafe_code)]`)** + optional JIT-less Hermes (`ibex3` roadmap); ~20 KB DOM ES module on web |
| **Process isolation & OS sandbox** | Multi-process Chromium site isolation + renderer sandbox | Browser site isolation | Single process (mobile OS sandbox) | Single process (App Sandbox optional for Developer ID, required for App Store) | **Single native process**: mobile OS sandboxes; macOS App Sandbox via `exact release --sandbox` / `exact appstore` (default `exact release` is Hardened Runtime only); **no OS sandbox on Linux/Windows** |
| **Capability / ambient authority** | Modern defaults (`contextIsolation: true`, `sandbox: true`, `nodeIntegration: false`) isolate renderer; preload/IPC bugs expose full Node/OS | Browser origin sandbox | Exposed via linked native modules | Full OS access (bounded by App Sandbox) | **App-wide default-deny `grants` enforced in Rust**; no Node APIs, no `eval`/`Function` *(per-package OCap on `ibex3` roadmap)* |
| **View injection / XSS** | DOM (escaped by framework, raw HTML sinks exist) | DOM (JSX escaped by default; `dangerouslySetInnerHTML` & npm sprawl) | Native views driven by JS | Native views | **Pure static Contract views**, no raw HTML sinks, closed `shape` validation, inert-HTML Rust Markdown |
| **Permissions & CSP hygiene** | Manual plist, entitlements, and CSP | Manual CSP and `Permissions-Policy` | Scattered manifests / config plugins | Manual plist and entitlements | **Single `grants` manifest** derives entitlements, plist, privacy manifests, reach table, and render-server CSP/`Permissions-Policy` *(static web exports require CDN/proxy headers)* |
| **Verification & adversarial testing** | Massive Chromium fuzzing + VRP + rapid security patching | Unit / integration tests | Unit / integration tests | Compiler type safety + tests | **Lean 4 semantics + Charon/Aeneas Rust VM extraction** (correctness, native/wasm) + Lean difftest + `expo/ibex3` **Aristotle** audits *(fuzzing & security-control proofs are standing gaps)* |
| **Dev tooling in production** | Must strip devtools / inspect flags | Must strip dev builds | Must strip Metro / dev menu | `#if DEBUG` | **Fail-closed `Package.swift` + prod env stripping** (`EXACT_AGENT`/`EXACT_INSPECT`/`EXACT_ATTACH`/`EXACT_STORE`/`EXACT_MODULES`), verified in hourly lane |
| **OTA updates** | Full binary / ASAR auto-updaters | Redeploy origin | JS bundle updates (CodePush / EAS) | Sparkle or App Store | **Recommended `"0"` (omits updater)**; `"A"` Ed25519 or composite `MLDSA65-Ed25519-SHA512`-signed + client-side `grantCeiling` *(flat trust roots without in-place rotation; native Rust replacement only if `rustMode != "off"`)* |
| **Maturity & governance** | Mature, high Chromium CVE volume, fast patching | Mature | Mature | Platform gold standard | **Pre-1.0, MIT, AI-authored/AI-reviewed rolling `main`, no releases/LTS or third-party audit yet** |

---

## Known boundaries, caveats, and current maturity

1. **Single-process C/C++ TCB and native escape hatches.** Native TypeScript apps link unmodified C++ Hermes, C `libsqlite3`, platform SDKs, and thin `unsafe` FFI shims in one OS process. Custom Rust data crates (`data/`), Swift/Kotlin native modules, and `hatch` views run as native code outside Exact's grant checker. Enable macOS App Sandbox (`exact release --sandbox` or `exact appstore`) and review native code at the same bar as a hand-built native app.
2. **App-wide grants vs. per-package isolation.** Today all npm dependencies imported by `app.ts` share the app's full grant set and secrets. Keep dependencies minimal, pin `bun.lock`, and treat per-package capability confinement (`ibex3`) as future roadmap work.
3. **Web CSP coverage.** Only Exact's render server emits CSP and `Permissions-Policy` (and includes `style-src 'unsafe-inline'`, broad `https:` for `img-src`/`media-src`/`frame-src`, and `'wasm-unsafe-eval'`). Static web builds emit no headers and require CDN/reverse-proxy configuration.
4. **Syntactic network checks.** Network grant matching checks written hostnames rather than resolved IPs (so DNS rebinding is not prevented by grants alone). The metadata exclusion applies to local-network and scheme-wide fetch grants. An explicit origin grant still admits its named host.
5. **Formal proof boundaries.** Lean 4 and Charon/Aeneas prove Contract language/compiler/VM *correctness* for `runner/src/machine.rs` (modeled `Val`/`Host`, no panic-freedom proof, not executed on the default `web-js` target); security controls (`grants/`, `filesystem/`, SQLite, CSP, OTA crypto) are tested rather than proved. `expo/ibex3`'s Aristotle runs are archived point-in-time release-binary audits, not CI gates in `exact2`.
6. **OTA key rotation.** `exact2` bakes flat trust roots (all Ed25519 or all composite `MLDSA65-Ed25519-SHA512`) without in-place rotation; compromising a cohort's signing material grants full execution within the binary's grant ceiling until a new binary ships, and changing key kinds requires shipping a new binary cohort. Use `deploy.store.<platform> = "0"` unless OTA is strictly required.
7. **Pre-1.0 maturity, fuzzing, and audits.** Exact is open-source (MIT), moves daily on `main` via an AI-authored/AI-reviewed workflow without versioned releases, LTS security backports, continuous coverage-guided fuzzing, or an external third-party security audit (see [SECURITY.md](SECURITY.md) and [`issues/`](issues/)). Desktop Linux and Windows hosts have no OS process sandbox, and Windows does not yet ship an update store.

---

## Reporting vulnerabilities

Do not open a public issue for a security vulnerability. Follow the disclosure process in [SECURITY.md](SECURITY.md).
