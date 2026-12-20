#[test]
fn reply_only_list_maximum_stays_within_its_brotli_ceiling() {
    use std::fs;
    let rows: toml::Value =
        toml::from_str(include_str!("../ratchets/list_maximum_reply.toml")).unwrap();
    let limit = rows["list_maximum_reply"]["brotli_delta"]
        .as_integer()
        .unwrap() as usize;
    let fixture = include_str!("../tests/fixtures/list-maximum-reply.contract");
    assert_eq!(fixture.matches("Row[2]").count(), 2);
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    fs::create_dir(&app).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Bounds","app":{"id":"dev.exact.bounds","name":"Bounds"}}"#,
    )
    .unwrap();
    let publish = |name: &str, source: &str, development| {
        let out = dir.path().join(name);
        fs::write(app.join("app.contract"), source).unwrap();
        let built = crate::build_unmeasured(&crate::Build {
            app: app.clone(),
            out: out.clone(),
            development,
            fragment: None,
        });
        assert_eq!(built.exit_code, 0, "{:?}", built.findings);
        fs::read(out.join("index.html")).unwrap()
    };
    let unbounded = fixture.replace("Row[2]", "Row[]");
    for (mode, development) in [("release", false), ("development", true)] {
        let before = publish(&format!("{mode}-unbounded"), &unbounded, development);
        let bounded = publish(&format!("{mode}-bounded"), fixture, development);
        let base = super::brotli_bytes(&before).unwrap();
        let size = super::brotli_bytes(&bounded).unwrap();
        let added = size.saturating_sub(base);
        eprintln!(
            "{mode}: raw {} -> {}, Brotli {base} -> {size} (+{added})",
            before.len(),
            bounded.len(),
        );
        if !development {
            let within_limit = |delta| delta <= limit;
            assert!(within_limit(added), "release Brotli delta exceeds {limit}");
            let mut seed = bounded;
            seed.extend_from_slice(
                b"<!-- 377106d75b735c96e821bac7af85ea64d74947c42b406ec210b2aa32d7407c1f -->",
            );
            let grown = super::brotli_bytes(&seed).unwrap().saturating_sub(base);
            assert!(
                !within_limit(grown),
                "seeded growth must exceed the ceiling"
            );
            eprintln!("seeded release Brotli delta +{grown} exceeds +{limit}");
        }
    }
}

#[test]
fn a_baked_reply_names_the_bounded_list_in_its_refusal() {
    use crate::app_data::rust_plan::Entry;
    use exact_plan::Value;

    let plan = contract::compile(
        "component App\n  resource rows = count() as shape number[2] else empty()\n  view\n    text rows.length.toString()\n",
    )
    .unwrap();
    let entry = Entry::new(&plan).unwrap();
    assert!(entry
        .evaluate(|_| Ok(Value::list(vec![Value::Number(1.0); 2])))
        .is_ok());
    let error = entry
        .evaluate(|_| Ok(Value::list(vec![Value::Number(1.0); 3])))
        .unwrap_err();
    assert_eq!(error.id, "web.rust-bake-type");
    assert!(
        error
            .detail
            .contains("list: list length 3 exceeds the declared maximum 2"),
        "{error:?}"
    );
}

#[test]
fn a_generated_route_cannot_replace_a_referenced_asset() {
    for path in ["assets/item/index.html", "assets/Item/index.html"] {
        refuse_asset_overlapping_a_route(path);
    }
}

#[test]
fn a_route_directory_cannot_overlap_a_referenced_file() {
    for (asset, route) in [
        ("icon", "ICON"),
        ("É", "é"),
        ("ς", "σ/bar"),
        ("e\u{301}", "é/bar"),
        ("k", "K"),
    ] {
        refuse_asset_overlap(
            asset,
            &format!("  item \"/assets/{route}\" render=build\n"),
            None,
            &format!("Publication paths overlap: assets/{asset} and assets/{route}/index.html"),
        );
    }
}

#[test]
fn folded_names_ignore_case_and_canonical_equivalence_only() {
    use crate::output::folded;
    assert_eq!(folded("assets/\u{e9}.png"), folded("ASSETS/e\u{301}.PNG"));
    assert_eq!(folded("\u{212b}"), folded("\u{c5}"));
    // Uppercasing keeps these apart (SS and the capital sharp s); case folding does not.
    assert_eq!(folded("assets/\u{df}.png"), folded("assets/\u{1e9e}.png"));
    assert_ne!(folded("e.png"), folded("\u{e9}.png"));
    assert_ne!(folded("\u{e9}"), folded("\u{e8}"));
}

#[test]
fn unicode_case_aliases_cannot_replace_referenced_assets() {
    // Canonically equivalent spellings name one file where the filesystem ignores the
    // difference: a precomposed letter and its base letter with a combining accent.
    for (name, alias) in [
        ("É.png", "é.png"),
        ("ς.png", "σ.png"),
        ("µ.png", "μ.png"),
        ("e\u{301}.png", "\u{e9}.png"),
        ("E\u{301}.png", "\u{e9}.png"),
        ("\u{df}.png", "\u{1e9e}.png"),
    ] {
        let hashed_a = crate::assets::hashed_path(
            &format!("assets/{name}"),
            &format!(
                "{:x}",
                <sha2::Sha256 as sha2::Digest>::digest("referenced bytes")
            ),
        );
        let hashed_b = crate::assets::hashed_path(
            &format!("assets/{alias}"),
            &format!(
                "{:x}",
                <sha2::Sha256 as sha2::Digest>::digest("referenced bytes")
            ),
        );
        refuse_asset_overlap(
            name,
            "",
            Some(alias),
            &format!("Publication paths overlap: {hashed_a} and {hashed_b}"),
        );
    }
}

fn refuse_asset_overlap(name: &str, route: &str, alias: Option<&str>, reason: &str) {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    let asset = app.join("assets").join(name);
    std::fs::create_dir_all(asset.parent().unwrap()).unwrap();
    std::fs::write(&asset, "referenced bytes").unwrap();
    let extra_view = alias.map_or_else(String::new, |alias| {
        std::fs::write(app.join("assets").join(alias), "referenced bytes").unwrap();
        format!("      image \"assets/{alias}\" alt=\"Alias\"\n")
    });
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Collision","app":{"id":"dev.exact.collision","name":"Collision"}}"#,
    )
    .unwrap();
    std::fs::write(
        app.join("app.contract"),
        format!(
            r#"routes nav
  home "/" render=build
{route}component App
  view
    column
      image "assets/{name}" alt="Item"
      text top(nav).url
{extra_view}"#
        ),
    )
    .unwrap();
    let out = dir.path().join("uncreated/dist");
    let result = crate::build(&crate::Build {
        app,
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 1, "{:?}", result.findings);
    assert!(
        result
            .findings
            .iter()
            .any(|finding| finding.message.contains(reason)),
        "{:?}",
        result.findings
    );
    assert!(!out.parent().unwrap().exists());
    assert_eq!(std::fs::read_to_string(asset).unwrap(), "referenced bytes");
}

fn refuse_asset_overlapping_a_route(path: &str) {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    let asset = app.join(path);
    std::fs::create_dir_all(asset.parent().unwrap()).unwrap();
    std::fs::write(&asset, "referenced bytes").unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Collision","app":{"id":"dev.exact.collision","name":"Collision"}}"#,
    )
    .unwrap();
    std::fs::write(
        app.join("app.contract"),
        format!(
            r#"routes nav
  home "/" render=build
  item "/assets/item" render=build
component App
  view
    image "{path}" alt="Item"
"#
        ),
    )
    .unwrap();
    let out = dir.path().join("uncreated/dist");
    let result = crate::build(&crate::Build {
        app,
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 1, "{:?}", result.findings);
    assert!(
        result
            .findings
            .iter()
            .any(|finding| finding.message.contains(&format!(
                "Generated document overlaps referenced asset {path}"
            ))),
        "{:?}",
        result.findings
    );
    assert!(!out.parent().unwrap().exists());
    assert_eq!(std::fs::read_to_string(asset).unwrap(), "referenced bytes");
}

#[test]
fn seeded_external_paths_do_not_publish_cold_documents() {
    let source = r#"routes nav:
  home "/" render=build
  item "/items/:id" render=request
  notfound render=build
component App:
  view:
    column:
      head title=top(nav).name
      link href="/docs/read?lang=fr#start":
        text "Read"
      link href="/items/one":
        text "Item"
"#;
    let (_tmp, mut request) = crate::regressions_tests::fixture(source);
    std::fs::write(request.app.join("app.json"), r#"{"app":{"id":"dev.exact.paths","name":"Paths"},"web_routes":{"external_paths":["/docs","/provenance.json"]}}"#).unwrap();
    let refused = crate::build_unmeasured(&request);
    assert!(refused.findings[0]
        .message
        .contains("external_paths covers /provenance.json"));
    assert!(!request.out.exists());
    request.development = false;
    let site = crate::prepare(&request).unwrap();
    let table = std::str::from_utf8(&site.files["routes.json"]).unwrap();
    assert!(table.contains("/items/one"), "{table}");
    assert!(!table.contains("docs"), "{table}");
    let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
    assert!(html.contains(r#"href="/docs/read?lang=fr#start""#));
}

#[test]
fn seeded_external_paths_skip_only_sibling_markdown_links_in_discovery() {
    let (_tmp, request) = crate::regressions_tests::fixture(
        r#"component App:
  view:
    text "[Outside](/outside) [Local](/b#start)" markup="markdown"
"#,
    );
    let (compiled, map) = contract::compile_path_mapped(&request.app.join("app.contract")).unwrap();
    let runner = crate::projection::boot(compiled, "/").unwrap();
    let mut plan = crate::plan::Plan::new(runner.plan());
    plan.facts
        .route_options
        .external_paths
        .push("/outside".into());
    let mut census = crate::census::Census::default();
    census.split_regions = true;
    let page = crate::projection::project_plan(
        plan,
        &runner,
        &map,
        &request.app,
        &[],
        &mut census,
        (false, false),
    )
    .unwrap();
    assert_eq!(page.region_links, ["/b"]);
}

#[test]
fn seeded_external_paths_agree_across_browser_and_publisher() {
    external_cases(false);
}

#[test]
#[ignore = "requires Chromium and Playwright"]
fn seeded_external_paths_stay_on_origin_in_chromium() {
    external_cases(true);
}

fn external_cases(browser: bool) {
    use contract_types::routes::external_link;
    let paths = ["/docs", "/app/page/docs", "/api/v1.0_~-"].map(str::to_owned);
    let mut cases = Vec::new();
    for (name, raw, expected) in [
        ("deferred startup", "/docs/intro", true),
        ("cross-origin window", "https://other.example/docs", false),
        ("leading backslash", r"\docs?q=1#start", false),
        ("relative at canonical page", "docs", false),
        ("published index", "/about/index.html", false),
        ("prefetch", "/docs/two?x=%20#next", true),
        ("shell typo", "typo", false),
        ("query only", "?bogus=1", false),
        ("alternate document", "./docs", false),
        ("space before fragment", "/docs #start", false),
        ("space after dots", "/docs/.. #start", false),
        ("drive into prefix", "/x:/../docs?q=1", false),
        ("drive beyond prefix", "/docs/x:/../../typo", false),
        ("template backslash", r"/docs\two", false),
        ("keyboard", "/docs#start", true),
        ("same-origin absolute", "https://app.example/docs", false),
        ("encoded segment", "/d%6fcs", false),
        ("encoded child", "/docs/a%2fb", false),
        ("partial", "/docs2", false),
        ("redirect", "/old", false),
        ("dot", "/docs/.", false),
        ("double slash", "//docs", false),
        ("nested", "/api/v1.0_~-/a", true),
    ] {
        assert_eq!(external_link(&paths, raw), expected, "{name}");
        cases.push((raw.to_owned(), expected));
    }
    let mut seed = 7067u32;
    let mut next = |n| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as usize % n
    };
    let starts = [
        "", "/", "/doc", "/docs", "/docs/", "/docs/..", &paths[1], &paths[2],
    ];
    let alphabet = b"/\\.%?#: \t\n\x00\x7f/./abcdefghijklmnopqrstuvwxyz";
    for _ in 0..100_000 {
        let mut raw = starts[next(starts.len())].to_owned();
        for _ in 0..8 + next(23) {
            raw.push(alphabet[next(alphabet.len())] as char);
        }
        let answer = external_link(&paths, &raw);
        cases.push((raw, answer));
    }
    let script = format!(
        r#"
function check(pairs) {{
  const external = {}, prefixes = {};
  const routes = ['', '/app/page', '/app/docs', '/local', '/old', '/order', '/about', '/catering', '/detail', '/other'];
  const bases = new Set(routes.flatMap(p => [p||'/',p+'/',p+'/index.html']).concat('/404.html'));
  const origin = 'https://app.example';
  let accepted = 0;
  for (const [s,rust] of pairs) {{
    if (external(s)!==rust) throw Error('Decision for '+JSON.stringify(s));
    if (!rust) continue;
    accepted++;
    const prefix = prefixes.find(p=>s.startsWith(p));
    for (const base of bases) {{
      const u = new URL(s,origin+base);
      if (!prefix || u.origin!==origin || !(u.pathname===prefix || u.pathname.startsWith(prefix+'/')))
        throw Error(JSON.stringify([s,base,u.href]));
    }}
  }}
  if (!accepted) throw Error('No sibling links');
  return [pairs.length,accepted,accepted*bases.size];
}}
const pairs = {};
if ({browser}) {{
  const {{suiteBrowser}} = await import('../tools/browser/launch.mjs');
  const host = await suiteBrowser();
  try {{
    const page = await host.newPage();
    console.log(await page.evaluate('('+check+')('+JSON.stringify(pairs)+')'));
  }} finally {{await host.browser.close()}}
}} else console.log(check(pairs));
"#,
        crate::routes::external_test(&paths).unwrap(),
        serde_json::json!(paths),
        serde_json::to_string(&cases).unwrap()
    );
    let output = crate::tests::bun::run(&script);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    println!("{}", String::from_utf8_lossy(&output.stdout));
}

#[test]
fn seeded_captions_do_not_select_startup_or_navigation_handlers() {
    let source = include_str!("../../apps/web-fixture/delivery-turn/startup/app.contract");
    let mut failed = Vec::new();
    for caption in [
        "data-exact-route-requests",
        "function regionRunLink( function regionEntryChange(",
        "data-exact-viewport",
        "data-exact-height-target",
        "r._focus",
        "document.currentScript",
        "!startupBoundary(activate))activate();",
    ] {
        let source = source.replace(r#"text "Mark""#, &format!(r#"text "{caption}""#));
        let (_temp, mut request) = crate::regressions_tests::fixture(&source);
        request.development = false;
        let built = crate::build_unmeasured(&request);
        assert_eq!(built.exit_code, 0, "{:?}", built.findings);
        let read = |path: &str| std::fs::read_to_string(request.out.join(path)).unwrap();
        let root = read("index.html");
        let arrival = read("routes/1.html");
        let boot = arrival
            .split_once(r#"<script defer src="/"#)
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(path, _)| read(path))
            .unwrap_or_default();
        if !root.contains("function startupBoundary(")
            || !arrival.contains("<script data-exact-route-requests>")
            || !boot.contains(&format!(r#""{caption}""#))
            || !boot.contains("if(_s||!startupBoundary(activate))activate();")
            || !boot.contains("return {nav(e){routeCapture(e);firstLink(e);},ec:firstEntry};")
        {
            failed.push(caption);
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}

#[test]
fn escaped_route_literals_are_checked_before_publication() {
    let manifest =
        r#"{"app":{"id":"test.paths","name":"Paths"},"web_routes":{"reserved_literals":true}}"#;
    for pattern in [
        "/%FF/:id",
        "/%zz/:id",
        "/a%2Fb/x",
        "/a%2Fb/:id",
        "/a%00b/:id",
        "/a%5Cb/:id",
    ] {
        let source = format!(
            r#"routes nav:
  root "/"
    first "{pattern}"
component App:
  view:
    text top(nav).name
"#
        );
        let (_dir, built) = crate::tests::build_app(manifest, &source, false);
        assert_eq!(built.exit_code, 1, "{pattern}");
        let message = &built.findings[0].message;
        assert!(
            message.contains("valid UTF-8 escapes") && message.contains(pattern),
            "{message}"
        );
    }
}

fn check_publication(manifest: &serde_json::Value, source: &str, script: &str) {
    let (dir, built) = crate::tests::build_app(&manifest.to_string(), source, false);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    std::fs::write(
        dir.path().join("out.json"),
        serde_json::to_vec(&built).unwrap(),
    )
    .unwrap();
    let js = format!(
        r#"
import {{staticPublication}} from './serve/static-publication.mjs';
import assert from 'node:assert/strict';
const out={}, serve=staticPublication(out);
{script}
"#,
        serde_json::json!(dir.path().join("out"))
    );
    let output = crate::tests::bun::run(&js);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn escaped_paths_agree_across_web_readers() {
    let source = r#"routes nav:
  root "/"
    exact "/studio/search"
    percent "/100%25/search"
    search "/:ws/search"
    plus "/%2B/:id/detail"
    space "/a%20b/:id/detail"
    unicode "/é/:id/detail"
    colon "/%3Aname/:id/detail"
component App:
  view:
    text top(nav).name
"#;
    let manifest = serde_json::json!({"app":{"id":"test.paths","name":"Paths"},"web_routes":{"reserved_literals":true}});
    let compiled = contract::compile(source).unwrap();
    let mut plan = crate::plan::Plan::new(&compiled);
    crate::routes::codec::read_options(&mut plan, &manifest).unwrap();
    let cases = [
        ("/Studio/search", Some("search")),
        ("/%73tudio/search", Some("exact")),
        ("/studio/%73earch", Some("exact")),
        ("/100%25/search", Some("percent")),
        ("/100%2525/search", Some("search")),
        ("/%31%30%30%25%32%35/%73%65%61%72%63%68", Some("search")),
        ("/a%252Fb/search?ignored=%zz", Some("search")),
        ("/%2B/x/detail", Some("plus")),
        ("/%2b/x/detail", Some("plus")),
        ("/+/x/detail", Some("plus")),
        ("/a%20b/x/detail", Some("space")),
        ("/A%20b/x/detail", None),
        ("/%c3%a9/x/detail", Some("unicode")),
        ("/%C3%89/x/detail", None),
        ("/%3Aname/x/detail", Some("colon")),
        ("/%3ANAME/x/detail", None),
        ("/other/x/detail", None),
        ("/%2E%2E/search", None),
        ("/studio/%2e", None),
        ("/studio%2Freports/search", None),
        ("/studio%5Creports/search", None),
        ("/a%00b/search", None),
        ("/%FF/search", None),
        ("/%zz/search", None),
        ("/%/search", None),
        ("/100%/search", None),
    ];
    for (url, owner) in cases {
        let index = plan.route_pattern(url);
        assert_eq!(index.map(|i| plan.str(plan.routes[i].name)), owner, "{url}");
    }
    let js = format!(
        r#"
import {{matchPattern}} from './serve/route-pattern.js';
import {{readFileSync}} from 'node:fs';
const rows=JSON.parse(readFileSync(out+'/routes.json')).filter(r=>!r.redirect);
{}
for(const [url,owner] of {}){{
  let d;
  try{{d=routeURL(url,true);}}
  catch(e){{if(!['Type','Utf8','Escape','UnknownRoute'].includes(e.reason))throw e;}}
  assert.equal(d?.row.name??null,owner,url);
  if(d)assert.equal(routeURL(d.url).row,d.row,url);
  const index=matchPattern(rows,url);
  assert.equal(routeRows[index]?.name??null,owner,url);
  const res=await serve(url);
  assert.equal(res.status,owner?200:404,url);
  if(owner)assert.equal(res.found.route,'/'+rows[index].document,url);
}}
const search=routeRows.find(r=>r.name==='search');
assert.throws(()=>routePathname(search,{{ws:'100%'}}),e=>e.reason==='UnknownRoute');
assert.equal(routeURL('/a%252Fb/search').params.ws,'a%2Fb');
"#,
        crate::routes::codec::emit_for_plan(&plan),
        serde_json::json!(cases)
    );
    check_publication(&manifest, source, &js);
}

#[test]
fn static_redirects_match_the_source_spelling_before_route_decoding() {
    let source = r#"routes nav:
  root "/" render=build:
    home "/home" render=build
    lit "/a%20b/x" render=build
    item "/items/:id" render=request
  redirect "/old%2Fpath" -> home
  redirect "/old%5Cpath" -> home
  redirect "/old%00path" -> home
  redirect "/old%FF" -> home
  redirect "/old%zz" -> home
  redirect "/old%2Bpath" -> home
  redirect "/old|path" -> home
component App:
  view:
    text top(nav).name
"#;
    let manifest = serde_json::json!({"app":{"id":"test.paths","name":"Paths"}});
    check_publication(
        &manifest,
        source,
        r#"
for (const path of ['/old%2Fpath', '/old%5Cpath', '/old%00path', '/old%FF', '/old%zz',
    '/old%2Bpath', '/old|path', '/old%7Cpath']) {
  assert.deepEqual(await serve(path+'?from=old'), {status:302, redirect:'/home?from=old'}, path);
}
for (const path of ['/old%2fpath', '/old+path', '/old%2bpath', '/old%7cpath',
    '/a/%2e%2e/old%2Fpath', '/a/%2e%2e/routes.json']) {
  assert.equal((await serve(path)).status, 404, path);
}
assert.deepEqual(await serve('/%61%20%62/%78'), {status:308, redirect:'/a%20b/x'});
"#,
    );
}
