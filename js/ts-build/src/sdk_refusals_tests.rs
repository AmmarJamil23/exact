//! LLP 1209.001 D3. Use the same frozen installation as the SDK replay matrix.
//! SDK_MATRIX points to the directory containing package.json and node_modules.
use crate::admit::decode_line_origins_compact;
use crate::{build_with_output, BuildMode, BuildRequest, Tools};
use exact_js_admit::Bundle;
use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::{env, fs, path::Path};

const WORKLOADS: &[(&str, &str)] = &[
    (
        "viem",
        r#"import { keccak256, toHex } from "viem";
export function run(n: string) { return keccak256(toHex(n)); }"#,
    ),
    (
        "viem-esm",
        r#"import { keccak256, toHex } from "./leaves.js";
export function run(n: string) { return keccak256(toHex(n)); }"#,
    ),
    (
        "@noble/hashes",
        r#"import { sha256 } from "@noble/hashes/sha256";
export function run(n: string) { return sha256(n).at(0) ?? 0; }"#,
    ),
    (
        "@noble/curves",
        r#"import { secp256k1 } from "@noble/curves/secp256k1";
export function run(n: string) { return secp256k1.getPublicKey(n).length; }"#,
    ),
    (
        "zod",
        r#"import { z } from "zod";
export function run(n: string) { return z.object({name: z.string()}).parse({name:n}).name; }"#,
    ),
    (
        "fuse.js",
        r#"import Fuse from "fuse.js";
export function run(n: string) { return new Fuse(["alpha", "beta"]).search(n).length; }"#,
    ),
    (
        "date-fns/addDays",
        r#"import { addDays } from "date-fns";
export function run(n: number) { return addDays(n, 1).getTime(); }"#,
    ),
    (
        "date-fns/format",
        r#"import { format } from "date-fns";
export function run(n: number) { return format(n, "yyyy-MM-dd"); }"#,
    ),
];

#[test]
#[ignore = "needs the frozen SDK matrix packages and native TypeScript tools"]
fn release_refusals() {
    let tools = Tools::resolve().unwrap();
    let deps = env::var_os("SDK_MATRIX").expect("set SDK_MATRIX to the installed SDK matrix");
    let mut ledger = String::from(
        "workload\tcause\tfallback on denial\tcount\tsource\tmapped line@bundle line:byte (Node uses source line:column)\n",
    );
    for &(name, source) in WORKLOADS {
        ledger.push_str(&release(&tools, Path::new(&deps), name, source));
    }
    let expected = include_str!("../../ibex/sdk-matrix/refusals.tsv");
    assert!(
        ledger == expected,
        "Review changed sites and guards\n{ledger}"
    );
}

fn release(tools: &Tools, deps: &Path, name: &str, source: &str) -> String {
    let app = tempfile::tempdir().unwrap();
    fs::write(app.path().join("app.ts"), source).unwrap();
    if name == "viem-esm" {
        // The public import stops before admission. Use the installed ESM files
        // with the package's public types to isolate the two utilities.
        fs::write(
            app.path().join("leaves.js"),
            r#"
export { toHex } from "./node_modules/viem/_esm/utils/encoding/toHex.js";
export { keccak256 } from "./node_modules/viem/_esm/utils/hash/keccak256.js";
"#,
        )
        .unwrap();
        fs::write(
            app.path().join("leaves.d.ts"),
            r#"export { toHex, keccak256 } from "viem";"#,
        )
        .unwrap();
    }
    let req = BuildRequest {
        app_dir: app.path(),
        entry_file: "app.ts",
        contract_dts: "export type TypeScriptSources = {run: typeof import('./app').run};",
        expected_sources: &["run".into()],
        dep_root: Some(deps),
        grants: Default::default(),
        mode: BuildMode::Release,
    };
    let rows = OnceCell::new();
    let err = build_with_output(tools, &req, &|cmd| {
        if !cmd.get_args().any(|a| a == "--bundle") {
            return cmd.output();
        }
        // Only change the diagnostic limit. Read the temporary output before
        // the release builder reports its first refusal and drops the stage.
        let result = cmd.arg("--log-limit=0").output()?;
        if result.status.success() {
            let stage = cmd.get_current_dir().unwrap();
            let raw = fs::read_to_string(stage.join(crate::BUNDLE_FILENAME))?;
            let map = fs::read_to_string(stage.join("app.bundle.mjs.map"))?;
            let meta = crate::checked_metafile(stage).unwrap();
            let inputs = meta.inputs.keys().map(String::as_str).collect::<Vec<_>>();
            let digest = crate::sha256_hex(raw.as_bytes());
            let sites = census(name, &raw, &map, &inputs);
            rows.set(format!("# {name} sha256 {digest}\n{sites}"))
                .unwrap();
        }
        Ok(result)
    })
    .unwrap_err();
    if name == "viem" {
        assert_eq!(err.code, "contract-ts-bundle", "{err}");
        node_errors(&err.message)
    } else {
        assert_eq!(err.code, "contract-ts-admission", "{name}: {err}");
        rows.into_inner().unwrap()
    }
}

fn node_errors(message: &str) -> String {
    let mut rows = Vec::new();
    for error in message.split("[ERROR]").skip(1) {
        assert!(error.contains("is built into node."), "{error}");
        let module = error.split('"').nth(1).unwrap();
        let location = error
            .lines()
            .map(str::trim)
            .find_map(|line| line.strip_prefix("node_modules/"))
            .unwrap()
            .trim_end_matches(':');
        let (file, site) = location.split_once(':').unwrap();
        rows.push(format!("viem\tNode {module}\tno\t1\t{file}\t{site}\n"));
    }
    assert!(
        message.ends_with(&format!("{} errors", rows.len())),
        "{message}"
    );
    rows.sort();
    rows.concat()
}

fn census(name: &str, raw: &str, map: &str, inputs: &[&str]) -> String {
    let lines: Vec<_> = raw.split_inclusive('\n').collect();
    let decoded = decode_line_origins_compact(map, &lines, inputs).unwrap();
    let bundle = Bundle::new(raw);
    let mut groups = BTreeMap::new();
    let (mut line, mut byte) = (0, 0);
    for group in decoded.origins.chunk_by(|a, b| a == b) {
        let (base, start) = (line, byte);
        line += group.len();
        byte += lines[base..line].iter().map(|s| s.len()).sum::<usize>();
        let Err(report) = bundle.admit_segment(start..byte, group[0], Default::default()) else {
            continue;
        };
        for f in report.findings {
            let line = base + f.line;
            let before = &raw[start..start + f.byte_start];
            let col = before.rsplit('\n').next().unwrap().len() + 1;
            let (file, src) = match decoded.locs[line - 1] {
                Some((i, n, _)) => (decoded.sources[i as usize].0.as_ref(), n.to_string()),
                None => ("generated", "-".into()),
            };
            let key = (f.symbol, file);
            groups
                .entry(key)
                .or_insert_with(Vec::new)
                .push(format!("{src}@{line}:{col}"));
        }
    }
    let mut rows = String::new();
    for ((symbol, file), sites) in groups {
        let path = file.strip_prefix("node_modules/").unwrap_or(file);
        let guard = fallback(&symbol, path);
        writeln!(
            rows,
            "{name}\t{symbol}\t{guard}\t{}\t{path}\t{}",
            sites.len(),
            sites.join(" ")
        )
        .unwrap();
    }
    rows
}

// Reviewed against the emitted bundles pinned by digest. A presence or type
// check alone cannot recover from a denied operation.
fn fallback(symbol: &str, path: &str) -> &'static str {
    match (symbol, path) {
        ("Function", "zod/v4/core/util.js") => "yes, allowsEval catches the probe",
        ("Function", "zod/v4/core/doc.js") => "yes, allowsEval gates fast parsing",
        ("Function", "zod/v4/core/compile.js") => "default compile falls back, strict rethrows",
        ("globalThis.crypto", _) => "no, presence check only",
        ("process", "@noble/hashes/esm/sha2.js" | "zod/v4/core/json-schema-generator.js")
        | ("with", "zod/v4/classic/schemas.js") => "n/a, method name",
        (".constructor", "@noble/hashes/esm/utils.js") => "no, isView check only",
        (".constructor", "date-fns/constructFrom.js") => "no, instanceof Date only",
        ("[<dynamic>]", "date-fns/constructFrom.js") => "no, symbol presence only",
        ("[<dynamic>]", "viem/_esm/utils/data/pad.js") => "no, key limited to padStart or padEnd",
        ("[<dynamic>]", "viem/_esm/utils/encoding/toBytes.js") => "no, range check only",
        ("[<dynamic>]", "generated") => "no, __export reads all[name]",
        ("[<dynamic>]" | ".constructor" | "globalThis", _) => "no",
        ("globalThis.__zod_globalConfig" | "globalThis.__zod_globalRegistry", _) => "no",
        _ => panic!("review the guard for {symbol} in {path}"),
    }
}

#[test]
fn seeded_census_keeps_later_segments_and_repeated_sites() {
    let raw = "all[name];\n\
               function f(x, k) { return x[k] + x[k] + x.constructor + window; }\n\
               const crypto = {};\ncrypto.constructor;\n";
    let map = r#"{"version":3,"sources":["node_modules/dep.js"],"mappings":";AAAA;AACA"}"#;
    let rows = census("seed", raw, map, &["node_modules/dep.js"]);
    assert_eq!(
        rows,
        "seed\t.constructor\tno\t1\tgenerated\t-@4:7\n\
         seed\t.constructor\tno\t1\tdep.js\t1@2:42\n\
         seed\t[<dynamic>]\tno, __export reads all[name]\t1\tgenerated\t-@1:4\n\
         seed\t[<dynamic>]\tno\t2\tdep.js\t1@2:28 1@2:35\n"
    );
}
