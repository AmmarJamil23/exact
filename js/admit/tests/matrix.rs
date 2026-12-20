//! Matrix tests covering every cell of the LLP 1192 D3.1 `(origin × position × guard)` table,
//! regex literals, JS line terminators, cooked string escapes, probe termination,
//! computed/aliased capability access, `.constructor` dynamic code, and lazy-trap rewriting.
use exact_js_admit::*;

#[test]
fn seeded_native_intl_distinguishes_type_names_and_runtime_values() {
    let check = |src: &str| check_standalone(src, GrantedCapabilities::default());
    check("export function read(Intl: string): string { return Intl; }").unwrap();
    check("export function read(f: Intl.NumberFormat) { return f.format(1); }").unwrap();
    for expression in [
        "globalThis.Intl.NumberFormat",
        "globalThis['Intl'].DateTimeFormat",
        "Intl.DateTimeFormat",
        "value.toLocaleDateString('en-US')",
        "value.toLocaleTimeString('en-US')",
    ] {
        let source = format!("export function read(value: Date) {{\n  return {expression};\n}}");
        let finding = check(&source).expect_err(expression);
        assert_eq!(finding.line, 2);
        assert!(finding.reason.contains("formatDate"), "{finding:?}");
    }
}

#[test]
fn only_cooked_fetch_grant_lines_reach_the_app_check() {
    let source = r#"
        const example = "net.fetch https:";
        export const grants = `clock
            # net.fetch https:
            secret.keep net.fetch
            net.fetchExtra https:
            net\u002efetch https://api.example.test
            net.fetch http:`;
    "#;
    let export = check_app_grants(source).unwrap().unwrap();
    assert_eq!(
        export.fetch,
        ["net.fetch https://api.example.test", "net.fetch http:"]
    );
    assert!(source[export.range].starts_with("export const grants"));
}

#[test]
fn function_prototype_refusal_points_to_an_own_property_check() {
    let source = "const hasOwn = Function.prototype.call.bind(Object.prototype.hasOwnProperty);";
    for origin in [ModuleOrigin::AppAuthored, ModuleOrigin::NodeModules] {
        let report = admit_source(source, origin, Default::default());
        assert_eq!(report.findings.len(), 1);
        let finding = &report.findings[0];
        assert_eq!(&source[finding.byte_start..finding.byte_end], "Function");
        assert!(finding.reason.contains("Object.hasOwn"), "{finding:?}");
        let fixed = "const hasOwn = Object.hasOwn;";
        assert!(admit_source(fixed, origin, Default::default()).passed());
    }
}

#[test]
fn seeded_sqlite_open_is_refused_only_as_a_grant() {
    let parse = |text: &str| entry_source("app.ts".as_ref(), text, Default::default());
    let control = r#"
        const example = "sqlite.open app:/data/items.db";
        export const grants = `clock
            # sqlite.open app:/data/items.db
            secret.keep sqlite.open
            crypto.random`;
    "#;
    let (_, granted) = parse(control).unwrap();
    assert!(granted.clock && granted.crypto_random);
    for entry in [
        r#"export const grants = "sqlite.open app:/data/items.db";"#,
        r#"export const grants = `clock
            sqlite.open\tapp:/data/items.db
            crypto.random`;"#,
        r#"export const grants = 'clock\nsqlite\u002eopen app:/data/items.db';"#,
    ] {
        let error = parse(entry).unwrap_err();
        assert!(
            error.contains("sqlite.open") && error.contains("Remove"),
            "{error}"
        );
    }
}

#[test]
fn guarded_probes_safe_math_and_granted_e14_globals_admitted_across_origins() {
    let src = r#"
        export const hasWindow = typeof window !== "undefined";
        export const hasCrypto = "crypto" in globalThis;
        export const hasProvider = typeof ((crypto)) === "object";
        export const hasBytes = typeof (crypto.getRandomValues) === "function";
        export const hasFetch = typeof globalThis.fetch === "function";
        export const safeMath = Math.floor(10 / 2) + Math.max(1, 2) + .5;
        export const objKey = { window: 1, document: 2, with: 3 };
        export const schema = { with(...checks) { return checks; } };
        export const reader = { get process() { return schema; } };
        export class Parser { process(input) { return schema.with(input); } }
        export const member = ({ import: { meta: "import.meta" } }).import.meta;
        export const tern = (ok, item) => [ok ? [item] : [], ok ? "constructor" : ""];
        export const arrAndDestruct = (xs, i) => {
            if (!xs) { return []; }
            [xs[0]].forEach(() => {});
            const [first] = xs;
            for (const x of [first, xs[0]]) {
                void x;
            }
            return [first, xs[0], xs[i | 0], xs[i >>> 0]];
        };
        export function* gen(item) { yield [item]; }
        export async function load(item) { return await [item]; }
        export function factory(item) { return async () => await [item]; }
        export function parenAsync(item) { return (async function () { return await [item]; }); }
        export const wrap = (params, constructor) => (key, ...args) => constructor(key, ...args);
        export const Cls = (class { x = 1
            constructor(v) { this.v = v; }
            static constructor() { return 1; }
        });
        export class Outer extends (class Inner { constructor() { this.x = 1; } }) {
            constructor() { super(); }
        }
        export function id() {
            const now = Date.now();
            const uuid = crypto.randomUUID();
            setTimeout(() => {}, 10);
            return `${now}-${uuid}`;
        }
    "#;
    let grants = GrantedCapabilities {
        clock: true,
        timers: true,
        crypto_random: true,
    };
    for origin in [ModuleOrigin::AppAuthored, ModuleOrigin::NodeModules] {
        let rep = admit_source(src, origin, grants);
        assert!(rep.passed(), "expected pass for {origin:?}: {rep:?}");
        assert_eq!(rep.guarded_probes.len(), 5);
        assert_eq!(rep.bridged_e14.len(), 3);
    }
}

#[test]
fn seeded_stateless_entry_refuses_timer_grants() {
    let path = std::path::Path::new("app.ts");
    let delay = r#"export const grants = "clock\ntimers\ncrypto.random";
        export async function delay() {
            return new Promise(done => setTimeout(() => done("ready"), 10));
        }"#;
    let error = check_app_grants(delay).unwrap_err();
    assert_eq!(&delay[error.range], delay.lines().next().unwrap());
    assert!(error.message.contains("timers") && error.message.contains("stateless"));
    assert!(error.message.contains("after("));

    let supplied = GrantedCapabilities {
        timers: true,
        ..Default::default()
    };
    for (source, grants) in [
        (delay, Default::default()),
        ("export const grants = `timers`;", Default::default()),
        ("export function run() {}", supplied),
    ] {
        assert_eq!(
            entry_source(path, source, grants).unwrap_err(),
            error.message
        );
    }
}

#[test]
fn seeded_ungranted_globals_and_lazy_trap_rewrite() {
    let top_level = "export const host = window.location;";
    assert!(!admit_source(top_level, ModuleOrigin::AppAuthored, Default::default()).passed());
    assert!(!admit_source(top_level, ModuleOrigin::NodeModules, Default::default()).passed());

    let in_fn = "export function maybeDom() { const cfg = { window: 1 }; return window.innerWidth + cfg.window; }";
    let app_rep = admit_source(in_fn, ModuleOrigin::AppAuthored, Default::default());
    assert!(!app_rep.passed());
    assert!(!app_rep.passed_after_trap_rewrite());
    assert_eq!(app_rep.findings[0].disposition, Disposition::Refused);

    // node_modules in-function site: strict passed() is FALSE until trap-rewritten!
    // Object-literal key `{ window: 1 }` MUST remain untouched valid JS!
    let dep_rep = admit_source(in_fn, ModuleOrigin::NodeModules, Default::default());
    assert!(
        !dep_rep.passed(),
        "unrewritten trap must fail strict passed()"
    );
    assert!(dep_rep.passed_after_trap_rewrite());
    assert_eq!(dep_rep.admitted_traps.len(), 1);

    let (rewritten, rep) =
        admit_and_rewrite_traps(in_fn, ModuleOrigin::NodeModules, Default::default()).unwrap();
    assert_eq!(rep.admitted_traps.len(), 1);
    assert!(rewritten.contains("{ window: 1 }"));
    assert!(rewritten.contains("globalThis.Error(\"window\")"));

    // Shorthand object property `{ window }` in node_modules rewrites to valid `window: <trap>`.
    let shorthand_fn =
        "export function snap(Error, ExactForbiddenGlobalError) { return { window, ok: 1 }; }";
    let (sh_rewritten, sh_rep) =
        admit_and_rewrite_traps(shorthand_fn, ModuleOrigin::NodeModules, Default::default())
            .unwrap();
    assert_eq!(sh_rep.admitted_traps.len(), 1);
    assert!(sh_rep.admitted_traps[0].shorthand_key);
    let check = r#"
        import {throws} from "node:assert/strict";
        throws(snap, e => e instanceof Error && e.name === "ExactForbiddenGlobalError" && e.message === "window");
    "#;
    assert!(std::process::Command::new("bun")
        .args(["-e", &format!("{sh_rewritten}\n{check}")])
        .status()
        .unwrap()
        .success());

    // Assignment/update/destructuring LHS targets are refused rather than emitting invalid JS.
    for op in "= += -= *= /= %= &= |= ^= **= <<= >>= &&= ||= ??= >>>=".split_whitespace() {
        let src = format!("export function mutate() {{ window {op} 1; }}");
        assert!(
            admit_and_rewrite_traps(&src, ModuleOrigin::NodeModules, Default::default()).is_err()
        );
    }
    for lhs_fn in [
        "export function mutate(x) { [{ a: [window] }] = x; }",
        "export function mutate() { ++window; }",
        "export function mutate() { Math.random = 1; }",
        "export function mutate(x) { ({ window } = x); }",
        "export function mutate(x) { ({ a: { window } } = x); }",
        "export function mutate(x) { ({ a: { window }, b = function(){;} } = x); }",
        "export function mutate(x) { [window] = x; }",
    ] {
        assert!(
            admit_and_rewrite_traps(lhs_fn, ModuleOrigin::NodeModules, Default::default()).is_err(),
            "LHS target must be refused: {lhs_fn}"
        );
    }
}

#[test]
fn seeded_residual_dynamic_regex_terminator_escape_probe_and_constructor_bypasses_refused() {
    let cr_eval = "// comment\reval(\"1\");";
    let ls_eval = "// comment\u{2028}eval(\"1\");";
    let ps_eval = "// comment\u{2029}eval(\"1\");";
    let cases: &[(&str, &str)] = &[
        ("computed method", "class Parser { [process]() {} }"),
        ("shorthand read", "const opts = { process };"),
        ("method body", "const obj = { with() { return process; } };"),
        ("method default", "class C { process(p = process) {} }"),
        ("dynamic scope", "with (value) {}"),
        ("free call after a parameter", "const f = constructor => constructor(); constructor();"),
        ("parameter and member", "function f(constructor) { return constructor.constructor; }"),
        ("parameter and assignment", "function f(constructor) { ({constructor} = f); }"),
        ("regex quote before eval", "let x = /\"/; eval(\"code\");"),
        (
            "regex char class quote before eval",
            "let x = /[/\"]/g; eval(\"code\");",
        ),
        (
            "postfix ++ division before eval",
            "let n = 1; n++ / eval(\"2\") / 1;",
        ),
        (
            "postfix -- division before eval",
            "let n = 1; n-- / eval(\"2\") / 1;",
        ),
        (
            "if-header regex quote before eval",
            "if (ok) /\"/; eval(\"1\");",
        ),
        (
            "while-header regex quote before eval",
            "while (ok) /\"/; eval(\"1\");",
        ),
        ("CR line comment terminator before eval", cr_eval),
        ("U+2028 line terminator before eval", ls_eval),
        ("U+2029 line terminator before eval", ps_eval),
        (
            "unicode escaped builtin import",
            "import \"n\\u006fde:fs\";",
        ),
        (
            "hex escaped computed eval",
            "export function f() { return this[\"\\x65val\"](\"1\"); }",
        ),
        (
            "in globalThis.eval probe spoof",
            "export const x = \"k\" in globalThis.eval(\"({})\");",
        ),
        (
            "typeof globalThis.eval.call probe spoof",
            "export const x = typeof globalThis.eval.call(null, \"1\");",
        ),
        (
            "array constructor.constructor dynamic code",
            "export function f() { return [].constructor.constructor(\"return process\")(); }",
        ),
        (
            "arrow function constructor dynamic code",
            "export function f() { return (() => {}).constructor(\"return 1\")(); }",
        ),
        (
            "optional chain constructor dynamic code",
            "export function f(x) { return x?.constructor(\"return 1\")(); }",
        ),
        (
            "this['eval'] computed dynamic code",
            "export function f() { return this[\"eval\"](\"code\"); }",
        ),
        (
            "this['Function'] computed dynamic code",
            "export function f() { return this[\"Function\"](\"return 1\")(); }",
        ),
        (
            "template literal computed eval",
            "export function f() { return this[`eval`](\"code\"); }",
        ),
        (
            "parenthesized computed Function",
            "export function f() { return this[(\"Function\")](\"return 1\")(); }",
        ),
        (
            "template literal constructor chain",
            "export function f() { return [][`constructor`][`constructor`](\"return 1\")(); }",
        ),
        (
            "optional chain template constructor",
            "export function f(x) { return x?.[`constructor`](\"return 1\")(); }",
        ),
        (
            "arrow fn concat computed constructor",
            "export function f() { return (() => {})[\"con\" + \"structor\"](\"return 1\")(); }",
        ),
        (
            "arrow fn interpolated template constructor",
            "export function f() { return (() => {})[`${\"con\"}structor`](\"return 1\")(); }",
        ),
        (
            "arrow fn dynamic variable bracket",
            "export function f(k) { return (() => {})[k](\"return 1\")(); }",
        ),
        (
            "function expr dynamic variable bracket",
            "export function f(k) { return (function() {})[k](\"return 1\")(); }",
        ),
        (
            "template Math.random",
            "export const x = `${Math.random()}`;",
        ),
        ("template eval", "export const x = `${eval('1')}`;"),
        (
            "nested template import",
            "export const x = `${`a${import('node:fs')}`}`;",
        ),
        ("restricted typeof operand", "const tag = typeof globalThis.require;"),
        ("restricted typeof key operand", "const tag = map[typeof x.require];"),
        ("typeof call", "export const x = typeof Math.random();"),
        ("grouped call", "typeof (crypto.randomUUID)();"),
        ("grouped receiver", "typeof (crypto).randomUUID();"),
        ("method named typeof", "sink.typeof(crypto);"),
        ("comma in probe", "typeof (crypto, 0);"),
        ("restricted probe", "typeof (globalThis.constructor);"),
        (
            "bare Function",
            "export function f(s) { return Function('return ' + s)(); }",
        ),
        (
            "new Function",
            "export function f() { return new Function('return 1')(); }",
        ),
        (
            "globalThis.eval",
            "export function f() { return globalThis.eval('1'); }",
        ),
        (
            "globalThis.Function",
            "export function f() { return globalThis.Function('1'); }",
        ),
        (
            "globalThis.document",
            "export function f() { return globalThis.document; }",
        ),
        (
            "globalThis[k]",
            "export function f(k) { return globalThis[k]; }",
        ),
        (
            "dynamic import",
            "export async function f() { return import('node:fs'); }",
        ),
        (
            "import.meta",
            "export const here = () => import /* comment */ . meta.url;",
        ),
        (
            "static vm import",
            "import vm from 'vm'; export const v = vm;",
        ),
        (
            "worker_threads",
            "import wt from 'worker_threads'; export const w = wt;",
        ),
        (
            "unicode escaped eval",
            "export function f() { return \\u0065val('1'); }",
        ),
        (
            "unicode escaped Function",
            "export function f() { return \\u{46}unction('1')(); }",
        ),
        (
            "contextual keyword of division before eval",
            "const of = 1; of / eval(\"2\") / 1;",
        ),
        (
            "contextual keyword await division before eval",
            "export function f() { const await = 1; return await / eval(\"2\") / 1; }",
        ),
        (
            "property-call .if() division before eval",
            "({if:()=>1}).if() / eval(\"2\") / 1;",
        ),
        (
            "property access .return division before eval",
            "export function f(obj) { return obj.return / eval(\"2\") / 1; }",
        ),
        (
            "dynamic bracket on allowed Math.abs",
            "export function f() { const k = \"con\" + \"structor\"; return Math.abs[k](\"return 1\")(); }",
        ),
        (
            "dynamic bracket on aliased Math.abs",
            "export function f(k) { const g = Math.abs; return g[k](\"return 1\")(); }",
        ),
        (
            "dotted top.Function",
            "export function pwn() { return top.Function(\"return 1\")(); }",
        ),
        (
            "dotted this.Function",
            "export function pwn() { return this.Function(\"return 1\")(); }",
        ),
        (
            "parenthesized require builtin",
            "export const fs = require((\"node:fs\"));",
        ),
        (
            "template require builtin",
            "export const cp = require(`child_process`);",
        ),
        (
            "concatenated require builtin",
            "export const cp = require(\"child\" + \"_process\");",
        ),
        (
            "dynamic require variable",
            "export function load(m) { return require(m); }",
        ),
        (
            "aliased require",
            "export function load() { const r = require; return r(\"node:fs\"); }",
        ),
        (
            "parenthesized require",
            "export const fs = (require)(\"node:fs\");",
        ),
        (
            "numeric literal double-dot constructor",
            "export function f() { return 0..constructor.constructor(\"return 1\")(); }",
        ),
        (
            "statement block slash regex before eval",
            "{} /\"/; eval(\"2\"); /\"/;",
        ),
        (
            "ternary numeric suffix bypass",
            "export function f() { return Math.abs[true ? \"constructor\" : 0 | 0](\"return 1\")(); }",
        ),
        (
            "nullish numeric suffix bypass",
            "export function f() { return Math.abs[\"constructor\" ?? 0 | 0](\"return 1\")(); }",
        ),
        (
            "logical-or numeric suffix bypass",
            "export function f() { return Math.abs[\"constructor\" || 0 >>> 0](\"return 1\")(); }",
        ),
        (
            "contextual of variable dynamic bracket",
            "export function f() { const of = Math.abs; const k = \"constructor\"; return of[k](\"return 1\")(); }",
        ),
        (
            "destructured constructor from Math.abs",
            "export function f() { const { constructor: make } = Math.abs; return make(\"return 1\")(); }",
        ),
        (
            "shorthand destructured constructor",
            "export function f() { const { constructor } = Math.abs; return constructor(\"return 1\")(); }",
        ),
        (
            "quoted destructured constructor",
            "export function f() { const { \"constructor\": make } = Math.abs; return make(\"return 1\")(); }",
        ),
        (
            "computed destructured dynamic key",
            "export function f(k) { const { [k]: make } = Math.abs; return make(\"return 1\")(); }",
        ),
        (
            "function-expression RBrace dynamic bracket",
            "export function f() { const k = \"constructor\"; return function(){}[k](\"return 1\")(); }",
        ),
        (
            "unicode identifier division before eval",
            "const \u{03C0} = 1; \u{03C0} / eval(\"2\") / 1;",
        ),
        (
            "member module.require builtin",
            "export const fs = module.require(\"node:fs\");",
        ),
        (
            "computed module['require'] builtin",
            "export const cp = module[\"require\"](\"child_process\");",
        ),
        (
            "class field initializer calling constructor",
            "export class C { x = constructor(\"return 1\")(); }",
        ),
        (
            "with-scoped class default constructor call",
            "with (Math.abs) { class C { constructor(a = constructor(\"return 1\")()) { this.a = a; } } new C(); }",
        ),
        (
            "malformed numeric separator 0x_",
            "export const x = 0x_1;",
        ),
        (
            "malformed numeric separator 1__2",
            "export const x = 1__2;",
        ),
        (
            "malformed binary digit 0b12",
            "export const x = 0b12;",
        ),
        (
            "malformed decimal BigInt 1.0n",
            "export const x = 1.0n;",
        ),
        (
            "malformed numeric separator before multibyte unicode",
            "const x = 1_\u{03C0};",
        ),
        (
            "strict-mode leading zero separator 0_1",
            "export const x = 0_1;",
        ),
        (
            "strict-mode leading zero BigInt 01n",
            "export const x = 01n;",
        ),
        (
            "non-ident unicode escape in identifier",
            "const a\\u002Eb = 1;",
        ),
        (
            "for header condition typeof of[k] bypass",
            "const of = Math.abs, k = \"constructor\"; for (; typeof of[k](\"return 1\")(); ) break;",
        ),
    ];
    for &(label, src) in cases {
        for origin in [ModuleOrigin::AppAuthored, ModuleOrigin::NodeModules] {
            let rep = admit_source(src, origin, GrantedCapabilities::default());
            assert!(
                !rep.passed_after_trap_rewrite(),
                "case `{label}` must be build-refused for {origin:?}: {rep:?}"
            );
        }
    }

    // Pathologically deep parenthesized key folding must refuse cleanly without stack overflow.
    let deep = format!(
        "export const x = obj[{}\"constructor\"{}];",
        "(".repeat(20_000),
        ")".repeat(20_000)
    );
    for input in [&deep, &format!("const type = 1 < 2; {deep}")] {
        assert!(!admit_source(input, ModuleOrigin::NodeModules, Default::default()).passed());
    }
}

#[test]
fn unpaired_surrogate_escapes_are_admitted_in_strings_alone() {
    for origin in [ModuleOrigin::AppAuthored, ModuleOrigin::NodeModules] {
        let admit = |src: &str| admit_source(src, origin, GrantedCapabilities::default());
        for literal in [
            r#""\uD800""#,
            r#""\uDFFF""#,
            r#""\u{D800}""#,
            r#""\uD800\u0041""#,
            r"`\uDC00${c}\uD800`",
        ] {
            let src = format!("export function f(c) {{ return c >= {literal}; }}");
            let report = admit(&src);
            assert!(report.passed(), "{literal} {origin:?}: {report:?}");
            let report = admit(&format!("{src} eval(\"1\");"));
            assert!(
                !report.passed_after_trap_rewrite(),
                "{literal} hides eval from {origin:?}"
            );
        }
        for malformed in [
            r#"const s = "\u{110000}";"#,
            r#"const s = "\uD800\uZZZZ";"#,
            r"const a\uD800 = 1;",
        ] {
            let report = admit(malformed);
            assert!(
                !report.passed_after_trap_rewrite(),
                "{malformed} {origin:?}: {report:?}"
            );
        }
    }
}

#[test]
fn seeded_computed_and_aliased_capability_access_refused_in_app_authored() {
    let cases = [
        ("Date.now", "export function t() { return Date.now(); }"),
        (
            "Date['now']",
            "export function t() { return Date['now'](); }",
        ),
        (
            "Math['random']",
            "export function r() { return Math['random'](); }",
        ),
        (
            "Math[`random`] template",
            "export function r() { return Math[`random`](); }",
        ),
        (
            "Math['ran'+'dom'] concat",
            "export function r() { return Math['ran' + 'dom'](); }",
        ),
        (
            "Math.valueOf non-allowlisted property",
            "export function r() { return Math.valueOf(); }",
        ),
        (
            "Math['valueOf'] non-allowlisted property",
            "export function r() { return Math['valueOf'](); }",
        ),
        (
            "Math.__proto__ non-allowlisted property",
            "export function r() { return Math.__proto__; }",
        ),
        (
            "Math alias",
            "export function r() { const m = Math; return m.random(); }",
        ),
        (
            "crypto['randomUUID']",
            "export function u() { return crypto['randomUUID'](); }",
        ),
        (
            "crypto alias",
            "export function u() { const c = crypto; return c.randomUUID(); }",
        ),
    ];
    for (label, src) in cases {
        let rep = admit_source(
            src,
            ModuleOrigin::AppAuthored,
            GrantedCapabilities::default(),
        );
        assert!(
            !rep.passed(),
            "app-authored `{label}` without grants must be refused: {rep:?}"
        );
        assert!(
            !rep.findings.is_empty(),
            "app-authored `{label}` must emit a Refused finding: {rep:?}"
        );
    }
}

#[test]
fn digest_requires_a_direct_call_and_crypto_grant() {
    let grants = GrantedCapabilities {
        crypto_random: true,
        ..Default::default()
    };
    for origin in [ModuleOrigin::AppAuthored, ModuleOrigin::NodeModules] {
        for (call, span_text) in [
            ("crypto.subtle.digest('SHA-256', bytes)", "crypto.subtle.digest"),
            (
                "export async function h(b) { return await crypto.subtle?.digest('SHA-256', b); }",
                "crypto.subtle?.digest",
            ),
            (
                "export async function h(b) { return await crypto?.subtle?.digest?.('SHA-256', b); }",
                "crypto?.subtle?.digest",
            ),
            (
                "export async function h(b) { return await crypto.subtle['digest']('SHA-256', b); }",
                "crypto.subtle['digest']",
            ),
        ] {
            let report = admit_source(call, origin, grants);
            assert!(report.passed(), "{origin:?}: {call}: {report:?}");
            let mark = &report.bridged_e14[0];
            assert_eq!(&call[mark.byte_start..mark.byte_end], span_text);
            assert!(!admit_source(call, origin, Default::default()).passed());
        }
        for value in [
            "crypto.subtle",
            "crypto.subtle.digest",
            "crypto.subtle.sign()",
            "crypto.subtle.digest = other",
            "crypto.subtle.digest(crypto)",
            "crypto.subtle.digest.call(null, 'SHA-256', bytes)",
            "crypto.subtle.digest?.call(null, 'SHA-256', bytes)",
            "crypto.subtle[method]('SHA-256', bytes)",
            "crypto.subtle.constructor",
        ] {
            let report = admit_source(value, origin, grants);
            assert!(!report.passed(), "{origin:?}: {value}");
            if origin == ModuleOrigin::AppAuthored {
                let in_fn = format!("export function f() {{ return {value}; }}");
                assert!(
                    !admit_source(&in_fn, origin, grants).passed_after_trap_rewrite(),
                    "AppAuthored in-fn must refuse: {value}"
                );
            }
        }
    }
    let ungranted_dep =
        "export async function h(b) { return await crypto?.subtle?.digest?.('SHA-256', b); }";
    let (rewritten, report) =
        admit_and_rewrite_traps(ungranted_dep, ModuleOrigin::NodeModules, Default::default())
            .unwrap();
    assert!(report.passed_after_trap_rewrite(), "{report:?}");
    assert!(
        rewritten.contains("globalThis.Error(\"crypto.subtle.digest\")"),
        "{rewritten}"
    );
}

#[test]
fn seeded_array_annotations_leave_runtime_keys_checked() {
    let src = r#"
        export function collect(key: number, first: string[], ...args: unknown[]): unknown[] {
            const result: unknown[] = [first, ...args];
            for (let i = 0 as number; i < first.length; i++) result[i!] = first![i as number];
            return result;
        }
    "#;
    let check = |source: &str| admit_source(source, ModuleOrigin::AppAuthored, Default::default());
    assert!(check("type Grid = number[][]; type Row = Grid[number];").passed());
    assert!(
        check("function head<T extends string[]>(a: T) { return (a as string[])[0]; }").passed()
    );
    assert!(check(src).passed());
    assert!(check("class Parser { process(x: string) {} }").passed());
    assert!(check("const schema = { with(n: number) {} };").passed());
    assert!(check("interface Chain { with(...checks: string[]): this }").passed());
    assert!(!check("interface Env { process(): void } process()").passed());
    assert!(!check("class Parser { process(x: string = process) {} }").passed());
    let indexed = src.replace("return result", "return [result[key]]");
    for input in [indexed.as_str(), "a![key]"] {
        let [key]: [Finding; 1] = check(input).findings.try_into().unwrap();
        assert_eq!(key.symbol, "[<dynamic>]");
        assert_eq!(&input[key.byte_start..key.byte_end], "[key]");
    }
    assert!(!check("a[key as number]").passed());
    assert!(!check("function f(args) { return args[]; }").passed());
    assert!(!check("declare const i = 0; function f(a: Uint8Array) { return a[i]; }").passed());
}

#[test]
fn template_members_require_a_safe_cooked_suffix() {
    for origin in [ModuleOrigin::AppAuthored, ModuleOrigin::NodeModules] {
        let check = |src| admit_source(src, origin, Default::default());
        let src = "a[`${name}Color`] = b?.[`${key}Variant`];";
        let report = check(src);
        assert!(report.passed(), "{origin:?} {report:?}");
        for bad in [
            r"a[`${name}\u0063tor`]",
            "a[`${name}String`]",
            "a[`Color${name}`]",
            "a[tag`${name}Color`]",
            "a[`${b[key]}Color`]",
            "a[`${name}Color` && key]",
        ] {
            assert!(!check(bad).passed(), "{origin:?} {bad}");
        }
    }
}

#[test]
fn seeded_numeric_indices() {
    let proven = [
        "function f(a, i) { if (typeof i === 'number') return a[i]; }",
        "function f(a, x) { const i = x.pos; return 'bigint' != typeof i || a[i]; }",
        "function f(a, i) { return typeof i == 'number' && a[i + 1]; }",
        "function f(a, i) { return typeof i !== 'number' ? 0 : a[i]; }",
        "function f(a, i) { if (a[i++]) return a[i]; }",
        "function f(a, i) { for (; !a[i++];) return a[i]; }",
        "function f(a, i) { while (a[++i]) return a[i]; }",
        "function f(a, i) { return a[i++] ? 0 : a[i]; }",
        "function f(a, i) { return a[i++] && a[i]; }",
        "function f(a, x) { function read() { const j = typeof i === 'number' ? i : 0; return a[j]; } const i = x.pos; return read(); }",
        "function f(a, x) { const i = x.pos; return a[typeof i === 'number' ? i : 0]; }",
        "function f(a, i, x) { i = x; const j = typeof i === 'number' ? i : 0; return a[j]; }",
        "function f(a, i) { i >>>= 0; return a[i]; }",
        "function f(a, i) { a[i++]; return a[i]; }",
        "function f(a, x) { let i = x; if (a[i++]) return a[i]; a[i] = 1; }",
        "function f(a, x) { let i = x; for (; a[i++];) a[i] = 0; return a[i]; }",
        "function f(a, x) { let i = x; while (a[i++]) a[i] = 0; return a[i]; }",
        "function f(a, x) { let i = x; return a[i++] ? a[i] : a[i + 1]; }",
        "function f(a, x) { let i = x; return a[i++] && a[i]; }",
        "function f(a, x) { let i = x; for (i &= 3; i < 8; i++) a[i] = 0; return a[i]; }",
        "function f(a, x) { let {i} = x; if (i) for (a[i++] = 1; i < 16; i++) a[i] = 0; }",
        "function f(a, x) { let {i} = x; if (i) { a[i++] = 1; for (; i < 16; i++) a[i] = 0; } }",
        "function f(a, i) { return a['number' === typeof i ? i : 0]; }",
        "function f(a, i) { a[typeof i != 'bigint' ? 0n : i] = 1; }",
        "function f(a, i) { return a[typeof i === 'number' ? i : 0]; }",
        "function f(a, i) { return a[typeof i == 'number' ? i : 0]; }",
        "function f(a, i) { return a[typeof i != 'number' ? 0 : i]; }",
        "function f(a, i) { const j = typeof i !== 'number' ? 0 : i; a[j] = 1; }",
        "function f(a, x) { let i = x; return a[(i &= 3) + 1] + a[i]; }",
        "function f(a, x) { let i = x; return parseInt(a[i++], 36) + a[i]; }",
        "function f(a, x) { let i = x; return read(...[a[i++]], a[i]); }",
        "function f(a, x) { let i = x; return [a[i++], a[i]].join(''); }",
        "function f(a, x) { let i = x; const head = a[i++]; return head + a[i]; }",
        "function f(a, x) { let i = x, head; head = a[i++]; return head + a[i]; }",
        "function f(a, x) { let i = x; return a[i++] + a[i]; }",
        "function f(a, x) { let i; return i = x & 7, a[i]; }",
        "function f(a, x) { let i; i = x & 7; return a[i]; }",
        "function f(a, x) { let i = x; i >>>= 1; a[i] = 2; }",
        "function f(a, x) { let {i} = x; a[i++] = 1, x.reset && (i = 0); for (let j = i; j < 8; j++) a[j] = 0; }",
        "function f(a, x) { let i = x; --i; return a[i]; }",
        "function f(a) { let i = 0, j = 0, n = 1; i = j = n; return a[i] + a[j]; }",
        "function pad(s: string, right: boolean) { return s[right ? 'padEnd' : 'padStart'](8, '0'); }",
        "function pad(s: string, r: boolean) { return s[(r ? 'padEnd' as const : 'padStart') satisfies string](8); }",
        "function tag(map, value: unknown) { return map[typeof value as string]; }",
        "function tag(map, value: unknown) { return map[typeof value]; }",
        "function f(a, i) { return a[typeof i]; }",
        "function origin(map, def) { return map[typeof def.value]; }",
        "function pad(s, dir) { return s[dir === 'right' ? 'padEnd' : 'padStart'](8, '0'); }",
        "function f(a, i) { const j = (i + 2) % 10; a[j] = a[(i + 4) % 10]; }",
        "function f(a, i) { a[i / 2] = a[(i >>> 2) + 1] + a[2 * i]; }",
        "function f(a, i, width) { const j = i % width; a[j] = a[i * width]; }",
        "function f(a, i, mask) { return a[(i & mask) + 1] + a[-i.x] + a[~i.y]; }",
        "function scan(a) { let i = 0; while (i < a.length) { let j = i; a[j]; j++; i = j; } }",
        "function f(a) { let i = 1; i = i + 2; return a[i]; }",
        "function f(a) { for (let i = 0; i < 2; i++) { const j = i, k = j + 1; a[j] = a[k]; } }",
        "function f(a) { const i = 1; let j = 0; j += i; return a[j]; }",
        "for (let i = 0; i < 2; i++) a[i] = i;",
        "function f(a) { const start = 1, offset = 2; return a[start + offset]; }",
        "function f(a) { const i = -1; return a[i]; }",
        "function f(a) { for (let i = 0n; i < 3n; i++) a[i] = a[i + 1n]; }",
        "function f(a) { for (var b = a, i = 0; i < 3; i++) a[i] = b[i]; }",
        "function f(a) { for (let i = 2; i >= 0; --i) a[i]++; }",
        "function f(a) { for (let i = 1; i < a.length; i <<= 1) a[i] = a[i] + 1; }",
        "function f(a, i, mask) { let j = 8; j /= mask; return a[i &= mask] + a[j]; }",
        "function f(a) { for (var i = -1, n = a.length; ++i < n;) a[i] = i; }",
        "function f(a) { let i = 0; i += 1; return a?.[i]; }",
        "function f(a) { let i = 0; a[i += 2] = a[i -= 1]; return a[i]; }",
        "function f(a) { const i = 1; return () => a[i]; }",
        "function f(a) { var i = 1; i = 3; i -= 2; return a[i + 1]; }",
        "function f(a) { let i = 0; a[i++] = a[++i]; }",
        "function f(a, i) { return a[i++] + a[~i]; }",
        "function f(a, i, n) { return a[i * 2] + a[i % n] + a[i / 2] + a[i ** 2]; }",
        "function f(a, b) { return a[b.length - 1] + a[-b.at(0)]; }",
        "function f(a, b, i) { for (var c = b.next++; c < 3; c++) a[c] = b[i ^ c]; }",
        "function f(a, cursor) { a[cursor.pos++] = a[--cursor.end]; }",
        "function f(a) { for (let i = a.length - 1; i >= 0; i--) a[i]; }",
        "function f(a, i) { a[i = 0] = a[(i = 1, 2)]; }",
        "function f(a, cursor) { const j = cursor.at = a.length - 1; return a[j]; }",
        "function f(a, x) { const i = +x; a[i || 1] = a[(i && 2) ?? 0]; }",
        "function f(a, x) { let i = x; i &= 3; i += 1; return a[i]; }",
        "function f(a, x) { let i; i = +x; return a[i ||= 1]; }",
        "function f(a, x) { let i = x | 0; a[i ||= 1] = a[i &&= 2]; return a[i ??= 0]; }",
        "function f(a, flag) { return a[flag ? a.length - 1 : 0]; }",
        "function f(a, flag) { if (flag) { var i = 1; a[i] = 2; } }",
        "function f(a, flag) { if (flag) { for (var i = 0; i < 2; i++) {} return a[i]; } }",
        "function f(a, flag) { if (flag) for (var i = 1; i > 0; i--) a[i]; }",
        "function f(a) { let i = 0; { let i = 'word'; i = 'other'; } return a[i]; }",
        "function f(a, i) { a[i++] = a[--i]; }",
        "function f(a, i, n) { return a[i << n] + a[i >> n] + a[i >>> n]; }",
        "function f(a, b, i) { return a[b[0] & 255] + a[i | b[0]] + a[~b[0]]; }",
        "function f(a, b, i) { return a[i - b.length] + a[-b.at(0)] + a[+b[0]]; }",
        "function f(a, b) { return a[++b.next + 1] + a[b.next--]; }",
    ];
    let unknown = [
        "function f(a, i) { if (typeof i === 'number') { let i = a.key; return a[i]; } }",
        "function f(a, i) { if (typeof i === 'number') { g(); return a[i]; } function g() { i = a.key; } }",
        "function f(a, i) { return typeof i === 'number' || a[i]; }",
        "function f(a, i) { if (typeof i === 'number') a[i] = 1; return a[i]; }",
        "function f(a, i, x) { if (x && a[i++]) return 0; return a[i]; }",
        "function f(a, i, x) { if (!(x && a[i++])) return a[i]; }",
        "function f(a, i, x) { x ? a[i++] : 0; return a[i]; }",
        "function f(a, i, x) { while (x) a[i++]; return a[i]; }",
        "function f(a) { const j = typeof i === 'number' ? i : 0; return a[j]; } declare const i: number;",
        "function f(a, x) { let i = x; a[typeof i === 'number' ? i : 0]; return a[i]; }",
        "function f(a, i, x) { i = x; return a[i]; }",
        "function f(a, i, x = i++) { return a[i]; }",
        "function f(a, i) { i++; function set(x) { i = x; } return a[i]; }",
        "function f(a, x) { let i = x; if (x && a[i++]) return; return a[i]; }",
        "function f(a, x) { let i = x; while (x ? a[i++] : false) break; return a[i]; }",
        "function f(a, x) { let i = x; if (x) for (i &= 3; false;) {} return a[i]; }",
        "function f(a, x) { let i = x; for (; false; i++) {} return a[i]; }",
        "function f(a, x) { let i = x; for (; i < 16; i++) a[i] = 0; }",
        "function f(a, x) { let i = x; if (i) { i++; } return a[i]; }",
        "function f(a, x) { let i = x; if (i) { i++; g(); a[i]; } function g() { i = x; } }",
        "function f(a, x) { let i = x; i += 1; return a[i]; }",
        "function f(a, x) { let i = x; if (x) i &= 3; i += 1; return a[i]; }",
        "function f(a, i) { return a['string' == typeof i ? i : 0]; }",
        "function f(a, i, j) { return a[typeof i === 'number' ? j : 0]; }",
        "function f(a, i) { return a[typeof i !== 'number' ? i : 0]; }",
        "function f(a, i) { return a[typeof i === 'number' ? i : i]; }",
        "function f(a, i) { return a[typeof i === 'number' ? (i = 'word') : 0]; }",
        "function f(a, x) { return a[typeof x.i === 'number' ? x.i : 0]; }",
        "function f(a) { return a[typeof i === 'number' ? i : 0]; }",
        "function f(a, x) { let i = x; read?.((i &= 3) + 1); return a[i]; }",
        "function f(a, x) { let i = x; read?.(a[i++]); return a[i]; }",
        "function f(a, x) { let i = x; read?.(...[a[i++]]); return a[i]; }",
        "function f(a, x) { let i = x; return [a[i], a[i++]]; }",
        "function f(a, x) { let i = x; const head = a?.[i++]; return head + a[i]; }",
        "function f(a, x) { let i = x; return x = i, a[i], i = 0; }",
        "function f(a, x) { let i = x, j = 1; i = j; j = x; return a[i]; }",
        "async function f(a, x) { let i = x; const p = (async () => { i += (await 0, 1); })(); i++; await p; return a[i]; }",
        "function f(a, x) { let i = x; function* g() { i += (yield 0, 1); } const it = g(); it.next(); i++; it.next(); return a[i]; }",
        "function f(a, x) { let i = x; if (x) a[i++] = 1; return a[i]; }",
        "function f(a, x) { let i = x; x.done ||= a[i++]; return a[i]; }",
        "function f(a, x) { let i = x; a[i++] = 1; i = x; return a[i]; }",
        "function f(a, x) { let i = x; a[i]; a[i++] = 1; }",
        "function f(a, x) { let i = x; a[i++] = 1; ({i} = x); return a[i]; }",
        "function f(a, x) { let i = x; g(); a[i++] = 1; function g() { i = x; } return a[i]; }",
        "function f(a, x) { let i = x; g(); a[i++] = 1; function g() { return a[i]; } }",
        "function f(a, key) { return a[key || 1]; }",
        "function f(a, key) { return a[1 && key]; }",
        "function f(a, key) { let i = 0, j = 0, n = 1; n = key; i = j = n; return a[j]; }",
        "function f(a, x, y) { let j = x % y; j += x; return a[j]; }",
        "function f(a, x, y) { return a[a[x] * y]; }",
        "function f(a, i: string) { return a[(i ? 'ok' : i) as 'ok']; }",
        "function f(a, i: string) { return a[i ? 'padEnd' : 'constr\\u0075ctor']; }",
        "function f(a, i) { return a[typeof a[i]]; }",
        "function f(a, i) { return a[typeof i + i]; }",
        "function f(a, i) { return a[i ? 'x' : 'constr\\u0075ctor']; }",
        "function f(a, i) { return a[i ? 'toLocaleString' : 'x'](); }",
        "function f(a, i) { return a[i ? 'x' : i]; }",
        "function f(a, i) { return a[a[i] ? 'x' : 'y']; }",
        "function f(a, i) { return a[(i % 10) + 'word']; }",
        "function f(a, i) { return a[i ? i * 2 : 'constructor']; }",
        "function f(a, key) { let i = 0, j = i, k = j; j = key; i = j; return a[k]; }",
        "function f(a) { let i = 0, j = i; function set() { i = 'word'; } i = j; return a[j]; }",
        "function f(a, i) { const j = i; return a[j]; }",
        "function f(a) { let i = 0; const j = i; i = 'word'; return a[j]; }",
        "function f(a) { const i = j, j = i; return a[j]; }",
        "function f(a, i) { return a[i]; }",
        "function f(a) { let i = 0; return i => a[i]; }",
        "function f(a) { let i = 0; a[i]; i = 'word'; }",
        "function f(a) { let i = 0; function set(x) { i = x; } return a[i]; }",
        "function f(a) { let i = 0; i += 's'; return a[i]; }",
        "function f(a, s) { let i = 0; return a[i += s]; }",
        "function f(a, i) { return a[i += 1]; }",
        "function f(a, i, k) { return a[i &= a[k]]; }",
        "function f(a, key) { let i = 0; i ||= key; return a[i]; }",
        "function f(a, key) { let i = 0; return a[i ||= key]; }",
        "function f(a) { let i = 0; [i] = a; return a[i]; }",
        "function f(a) { let i = 0; for (i of a) a[i]; }",
        "function f(a) { const [i] = [0]; return a[i]; }",
        "function f(a) { const i = 0; return i[a]; }",
        "function f(a) { const i = 0; return { [i]: a }; }",
        "function f(a) { var i = 'word'; for (var i = 0; i < 3; i++) a[i]; }",
        "function f(a) { a[i]; for (var i = 0; i < 3; i++) {} }",
        "function f(a) { var i = 0; return () => a[i]; }",
        "function f(a, flag) { if (flag) { var i = 0; } return a[i]; }",
        "function f(a, flag) { for (var j = 0; flag;) var i = 0; return a[i]; }",
        "function f(a, flag) { if (flag) var i = 0; return a[i]; }",
        "function f(a, flag) { if (flag) for (var i = 0; i < 3; i++) {} return a[i]; }",
        "function f(a, i) { var i = 0; return a[i]; }",
        "function f(a, i) { return a[!i]; }",
        "function f(a, i) { return a[i && 1]; }",
        "function f(a, i) { return a[i == 1]; }",
        "function f(a, i) { return a[(i, 'word')]; }",
        "function f(a, i) { return a[i in a]; }",
        "function f(a, i) { return a[i + 1]; }",
        "function f(a, i) { const n = 1n; return a[n + i]; }",
        "function f(a, i) { return a[i++ + 'word']; }",
        "function f(a, i) { return a[a[i]++]; }",
        "function f(a) { let i = 0; ({ i } = a); return a[i]; }",
        "function f(a) { let i = 0; for (i in a) a[i]; }",
        "function f(a) { const i = 0; return a[i + '0']; }",
        "function f(a, i) { return a[i ||= 1]; }",
        "function f(a, i) { return a[i = (0, i)]; }",
        "function f(a, i) { return a[(a[i], 0)]; }",
        "function f(a, i) { return a[i ? 0 : 'word']; }",
        "function f(a, i) { return a[a[i] - 1]; }",
        "let i = 0; function f(a) { return a[i]; }",
        "function f(a) { let i = 0; return a[i];",
        "function f(a, i) { return a[1 + i]; }",
    ];

    for origin in [ModuleOrigin::AppAuthored, ModuleOrigin::NodeModules] {
        for (prefix, valid) in [
            ("const i = 1;\n", true),
            ("const i = key;\n", false),
            ("var i = '~memo';\n", true),
            ("var i = 'constr\\u0075ctor';\n", false),
            ("const i = 'toLocaleString';\n", false),
            ("var i = '~memo'; function set(k) { i = k; }\n", false),
            ("var i = '~memo'; var i = key;\n", false),
        ] {
            let src = format!("{prefix}function copy(a, b) {{ a[i] = b[i]; }}");
            let bundle = Bundle::new(&src);
            let result = bundle.admit_segment(prefix.len()..src.len(), origin, Default::default());
            assert_eq!(result.is_ok(), valid, "{origin:?} {src} {result:?}");
        }
        for src in unknown {
            let report = admit_source(src, origin, Default::default());
            assert!(
                report.findings.iter().any(|f| f.symbol == "[<dynamic>]"),
                "{origin:?} {src} {report:?}"
            );
        }
        for src in proven {
            let (out, report) = admit_and_rewrite_traps(src, origin, Default::default())
                .unwrap_or_else(|e| panic!("{origin:?} {src} {e:?}"));
            assert!(report.passed());
            assert_eq!(out, src);
        }
    }
}

#[test]
fn standalone_refuses_unreplaced_settings_with_the_manifest_fix() {
    let source = "export function base(a, i) {
        return [a[typeof i === 'number' ? i : 0], import.meta.env.API_BASE];
    }";
    let finding = check_standalone(source, GrantedCapabilities::default()).unwrap_err();
    assert_eq!(finding.symbol, "import.meta");
    assert!(finding.reason.contains("app.json env"), "{finding:?}");
}

/// A package reads `navigator.userAgent` only after checking that `navigator` exists.
/// No native realm defines it, so the guard is false and the read never runs; refusing
/// it kept common packages out of native builds. Any other use stays refused.
#[test]
fn a_foreign_global_read_behind_its_own_typeof_guard_is_admitted() {
    for origin in [ModuleOrigin::AppAuthored, ModuleOrigin::NodeModules] {
        for src in [
            r#"const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";"#,
            r#"const rn = typeof navigator === "object" && navigator.product === "ReactNative";"#,
            r#"export function f() { return typeof navigator != 'undefined' && navigator.userAgent; }"#,
            r#"const ua = typeof navigator < "u" ? navigator.userAgent : "none";"#,
        ] {
            let report = admit_source(src, origin, GrantedCapabilities::default());
            assert!(report.passed(), "{origin:?} {src}: {:?}", report.findings);
        }
        for src in [
            r#"const ua = navigator.userAgent;"#,
            r#"const ua = typeof navigator === "undefined" && navigator.userAgent;"#,
            r#"const ua = typeof navigator > "u" && navigator.userAgent;"#,
            r#"const ua = typeof navigator !== "undefined" && navigator.userAgent.slice(0);"#,
            r#"const ua = typeof navigator !== "undefined" && navigator.constructor;"#,
            r#"const ua = typeof navigator !== "undefined" && window.userAgent;"#,
            r#"if (typeof navigator !== "undefined") navigator.sendBeacon = 1;"#,
        ] {
            let report = admit_source(src, origin, GrantedCapabilities::default());
            assert!(
                !report.passed() || !report.admitted_traps.is_empty(),
                "{origin:?} {src}"
            );
            assert!(
                report
                    .guarded_probes
                    .iter()
                    .all(|p| p.symbol.starts_with("typeof")),
                "{src}"
            );
        }
    }
}

/// Each refused program reads `navigator` when it runs where `navigator` is absent:
/// the comparison is not the whole test, the guard tests for absence or another name,
/// or the read is outside the guarded operand. Admission must report that read.
#[test]
fn seeded_typeof_guard_admits_no_read_that_runs() {
    let admit = |expr: &str, origin| {
        let src = format!("const flag = 1;\nconst r = {expr};");
        admit_source(&src, origin, GrantedCapabilities::default())
    };
    for origin in [ModuleOrigin::AppAuthored, ModuleOrigin::NodeModules] {
        for expr in [
            r#"flag || typeof navigator !== "undefined" ? navigator.x : 0"#,
            r#"flag ?? typeof navigator !== "undefined" ? navigator.x : 0"#,
            r#"flag | typeof navigator !== "undefined" && navigator.x"#,
            r#"!typeof navigator !== "undefined" && navigator.x"#,
            r#"typeof typeof navigator !== "undefined" && navigator.x"#,
            r#"void typeof navigator !== "undefined" && navigator.x"#,
            r#""" + typeof navigator !== "undefined" && navigator.x"#,
            r#"flag === typeof navigator !== "undefined" && navigator.x"#,
            r#"flag == typeof navigator != "undefined" ? navigator.x : 0"#,
            r#"flag || typeof navigator < "u" ? navigator.x : 0"#,
            r#"typeof navigator == "undefined" ? navigator.x : 0"#,
            r#"typeof navigator !== "object" && navigator.x"#,
            r#"typeof navigator != "function" ? navigator.x : 0"#,
            r#""undefined" === typeof navigator ? navigator.x : 0"#,
            r#""undefined" == typeof navigator && navigator.x"#,
            r#"typeof navigator !== "undefined" || navigator.x"#,
            r#"typeof navigator !== "undefined" ? 0 : navigator.x"#,
            r#"typeof window !== "undefined" ? navigator.x : 0"#,
            r#"(typeof navigator !== "undefined" ? navigator.x : 0, navigator.y)"#,
            r#"typeof navigator !== "undefined" && navigator.x && navigator.y"#,
        ] {
            let report = admit(expr, origin);
            let reads = report.findings.iter().filter(|f| f.symbol == "navigator");
            assert_eq!(reads.count(), 1, "{origin:?} {expr}: {report:?}");
        }
        // The comparison is the whole test here, so these stay admitted.
        for expr in [
            r#"flag && typeof navigator !== "undefined" && navigator.x"#,
            r#"flag && typeof navigator !== "undefined" ? navigator.x : 0"#,
            r#"flag ? typeof navigator !== "undefined" ? navigator.x : 1 : 2"#,
            r#"flag ? 0 : typeof navigator < "u" ? navigator.x : 1"#,
            r#"[typeof navigator === "object" && navigator.x]"#,
            r#"(0, typeof navigator != "undefined" && navigator.x)"#,
            r#"() => typeof navigator !== "undefined" && navigator.x"#,
            r#"() => { if (typeof navigator < "u" && navigator.x) return 1; }"#,
        ] {
            let report = admit(expr, origin);
            assert!(report.passed(), "{origin:?} {expr}: {report:?}");
        }
    }
    // In a package function the read that can run keeps its trap.
    let src = r#"function ua(flag) { return flag || typeof navigator < "u" ? navigator.x : 0; }"#;
    let (out, report) =
        admit_and_rewrite_traps(src, ModuleOrigin::NodeModules, Default::default()).unwrap();
    assert_eq!(report.admitted_traps.len(), 1);
    assert!(out.contains(r#"globalThis.Error("navigator")"#));
}

/// The guard exempts one plain read of the name it tests. Everything else in the
/// guarded operand is checked as before, including on a local of the same name,
/// and a name the native runtime defines gets no exemption.
#[test]
fn seeded_typeof_guard_exempts_only_a_plain_read_of_its_own_name() {
    // The finding admission must report, then the expression.
    let cases = r#"
        document      typeof navigator < "u" ? navigator.x + document.title : 0
        window        typeof navigator < "u" && navigator.x === window.name
        Math.random   typeof navigator < "u" && navigator.x && Math.random()
        .require      typeof navigator !== "undefined" && navigator.require
        .require      typeof navigator !== "undefined" && navigator?.require
        ["require"]   typeof window === "object" ? window["require"] : 0
        .require      (navigator) => typeof navigator < "u" && navigator.require
        navigator     typeof navigator !== "undefined" && navigator.sendBeacon()
        navigator     typeof navigator !== "undefined" ? navigator.x = 1 : 0
        navigator     typeof navigator !== "undefined" && navigator.x++
        navigator     typeof navigator !== "undefined" && delete navigator.x
        navigator     typeof navigator !== "undefined" && navigator[key]
        Math.random   typeof Math !== "undefined" ? Math.random : 0
        Date.now      typeof Date !== "undefined" && Date.now
        globalThis.x  typeof globalThis === "object" && globalThis.x
    "#;
    for case in cases.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (symbol, expr) = case.split_once(' ').unwrap();
        let src = format!("const r = {};", expr.trim());
        for origin in [ModuleOrigin::AppAuthored, ModuleOrigin::NodeModules] {
            let report = admit_source(&src, origin, GrantedCapabilities::default());
            let found = report.findings.iter().any(|f| f.symbol == symbol);
            assert!(found, "{origin:?} {src}: {report:?}");
        }
    }
}
