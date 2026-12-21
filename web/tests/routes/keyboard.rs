//! A pressable on the web is the platform's button: Tab reaches it in the scene's focus order,
//! Enter and Space activate it, a disabled one is skipped and inert, and the accessibility tree
//! gives it the scene's role and name (LLP 1172.023.000 §1 and R8; LLP 1172.011 E6).
//! The runner and the scene define order and eligibility; the browser defines what a native
//! button does, recorded from a plain page built from the same scene nodes.
use super::generate::root;
use exact_engine_api::{Engine, Reply, Verdict};
use exact_kernel_style::PropId;
use exact_scene::{flag, Snapshot};
use serde_json::{json, Value};
use std::path::Path;

/// Each publication the comparison reads, the state it opens, and the replies that reach it.
const CASES: &[(&str, &str, &str)] = &[
    ("notes-list", "apps/notes", "/"),
    ("notes-detail", "apps/notes", "/notes/1"),
    ("notes-not-found", "apps/notes", "/unknown"),
    ("routes-home", "apps/web-fixture/routes", "/"),
    ("routes-item", "apps/web-fixture/routes", "/items/a"),
    ("saves", "apps/web-fixture/saves", "/"),
];

fn replies() -> Value {
    json!({
        "https://notes.example/notes": [{"id":1,"title":"One"},{"id":2,"title":"Two"}],
        "https://notes.example/notes/1": {"id":1,"title":"One"},
        "https://routes.example/items/a": {"id":"a","title":"Item A"},
        "https://feed.example/notes": [{"id":"a","title":"First"}],
    })
}

/// The engine settled at `entry` with every request answered from [`replies`], and the scene
/// walked from it with the router's visits.
fn expected(name: &str, app: &str, entry: &str, site: &Path) -> Value {
    let plan = contract::compile_path(&root().join(app).join("app.contract")).unwrap();
    let mut engine = super::routes::open_engine(&plan, entry).unwrap();
    let answers = replies();
    loop {
        let requests = engine.take_work();
        if requests.is_empty() {
            break;
        }
        for w in requests {
            let body = answers
                .get(&w.url)
                .unwrap_or_else(|| panic!("{name}: no reply for {}", w.url));
            let verdict = engine.deliver(
                &w.capability,
                Reply::Response {
                    status: 200,
                    headers: vec![],
                    body: body.to_string().into_bytes(),
                },
            );
            assert_eq!(verdict, Verdict::Accepted, "{name}: reply to {}", w.url);
        }
    }
    let snap = engine.style_snapshot().unwrap();
    let mut scene = Snapshot::default();
    if let Some(rev) = engine.take_revision().unwrap() {
        scene.apply(&rev).unwrap();
    }
    let id = |node: u32| {
        let props = &snap.node(node).unwrap().props;
        let id = props.str(PropId::TestId);
        id.unwrap_or_else(|| panic!("{name}: node {node} takes input with no testId; give it one"))
            .to_owned()
    };
    let flags = |node: u32| scene.item(node).unwrap().node.flags;
    let takes = |node: u32| flags(node) & (flag::PRESSABLE | flag::FOCUSABLE) != 0;
    let focus: Vec<_> = scene
        .reading_order()
        .into_iter()
        .filter(|&n| flags(n) & flag::FOCUSABLE != 0 && flags(n) & flag::DISABLED == 0)
        .map(id)
        .collect();
    let nodes: Vec<_> = scene.all_reading_order().into_iter().filter(|&n| takes(n)).map(|n| {
        let role = format!("{:?}", scene.role(n).unwrap()).to_lowercase();
        json!({"id": id(n), "role": role, "name": scene.name(n).unwrap_or_default(),
            "pressable": flags(n) & flag::PRESSABLE != 0, "disabled": flags(n) & flag::DISABLED != 0,
            "inert": scene.inert(n)})
    }).collect();
    assert!(
        nodes.iter().any(|n| n["pressable"] == true),
        "{name}: the state holds no pressable"
    );
    json!({"name": name, "subject": app, "site": site, "entry": entry,
        "replies": answers, "focus": focus, "nodes": nodes})
}

/// Seeds: each mutates the emitted pressable, and is judged through the same comparison.
/// (name, the case that judges it, replacements in the publication)
type Seed<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);
const NOTE_ROW: &str = r#"{tag:'button',key:'n4'+k,attrs:{type:"button",'data-testid':kept("#;
const SEEDS: &[Seed<'static>] = &[
    (
        "not-focusable",
        "notes-list",
        &[(
            NOTE_ROW,
            r#"{tag:'button',key:'n4'+k,attrs:{type:"button",tabindex:"-1",'data-testid':kept("#,
        )],
    ),
    (
        "tabindex-reorders",
        "routes-home",
        &[(
            "'data-testid':\"open\"",
            "tabindex:\"1\",'data-testid':\"open\"",
        )],
    ),
    (
        "click-without-keys",
        "notes-list",
        &[(
            NOTE_ROW,
            r#"{tag:'a',key:'n4'+k,attrs:{role:"button",tabindex:"0",'data-testid':kept("#,
        )],
    ),
    (
        "disabled-activates",
        "routes-home",
        &[
            (
                "disabled:\"\",'data-testid':\"unavailable\"",
                "'data-testid':\"unavailable\"",
            ),
            (
                " disabled data-testid=\"unavailable\"",
                " data-testid=\"unavailable\"",
            ),
        ],
    ),
];

/// Build each subject once and seed the files that the publisher selected.
fn publications(dir: &Path) -> Value {
    let mut sites = std::collections::BTreeMap::new();
    let mut cases = Vec::new();
    let mut seeds = serde_json::Map::new();
    for &(name, app, entry) in CASES {
        let (site, files) = sites.entry(app).or_insert_with(|| {
            let out = dir.join(app.replace('/', "-"));
            let built = super::publish(app, &out, true);
            (out, built.result["files"].clone())
        });
        cases.push(expected(name, app, entry, site));
        for &(seed, case, edits) in SEEDS {
            if case == name {
                let out = dir.join(format!("seed-{seed}"));
                super::seed_routes(site, &out, files, edits, false);
                seeds.insert(seed.into(), json!({"case": name, "site": out}));
            }
        }
    }
    assert_eq!(seeds.len(), SEEDS.len());
    json!({"cases": cases, "seeds": seeds})
}

#[test]
fn seeded_keyboard_hostless_comparison() {
    compare(false);
}

#[test]
#[ignore = "Chrome keyboard comparison and its seeds run hourly"]
fn routes_emitted_comparison_awaits_url_lowering_keyboard() {
    compare(true);
}

/// Writes the comparison's input and runs one carrier over it.
fn compare(browser: bool) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("keyboard.json");
    std::fs::write(
        &file,
        serde_json::to_vec(&publications(dir.path())).unwrap(),
    )
    .unwrap();
    if browser {
        return super::chrome("^keyboard comparison in Chrome$", "EXACT_KEYBOARD", &file);
    }
    let status = std::process::Command::new("bun")
        .arg("web/tests/keyboard-hostless.mjs")
        .arg(&file)
        .current_dir(root())
        .status();
    assert!(
        status.unwrap().success(),
        "the keyboard comparison disagrees; see its report above"
    );
}
