//! Auto-wiring SDUI publisher for `exact-static-web` (`LLP 1210.000` D5, `P9`).
//!
//! Inspects a compiled `Plan` for `as remote X3RS` fetches (`Accept: application/vnd.exact.x3rs+bin`)
//! or built-in `<remote-surface>` / `<widget-surface>` view slots.
//! - Apps that use none (`hello`, static sites, `apps/notes/app.contract`) emit **0 bytes** and
//!   **0 extra files** (`P9`).
//! - Apps that declare them receive the build-closed `<script type="importmap">`, external
//!   `async` `sdui/exact-stream.mjs` (`<= 512 B Br`), lazy opt-in SDUI ES modules with SHA-256 SRI,
//!   and `sdui-csp.json` carrying strict hash-only HTTP `Content-Security-Policy` headers.

use crate::chunk_api::{build_document_csp_v2, DocumentCspPolicy};
use crate::sanitize::tag_end;
use crate::sdui::stream::{sha256_b64, EXACT_STREAM_MJS};
use crate::sdui::webview::WEBVIEW_BRIDGE_MJS;
use crate::sdui::{
    emit_module_js, CELL_GRAPH_MJS, CHART_MJS, DIAGRAM_MJS, HOST_CORE_MJS, MATH_MJS,
    SURFACE_HOST_MJS,
};
use std::collections::{BTreeMap, BTreeSet};

fn surface(plan: &crate::plan::Plan, site: usize) -> Option<&'static str> {
    let tag =
        crate::projection::props::literal(plan, site, exact_kernel_style::PropId::SemanticTag)?;
    match tag.as_str() {
        "remote-surface" => Some("remote"),
        "widget-surface" => Some("widget"),
        _ => None,
    }
}

/// Mark remote and widget surfaces for hydration with `data-exact-surface`.
pub(crate) fn push_surface_attr(plan: &crate::plan::Plan, site: usize, attrs: &mut Vec<String>) {
    if let Some(kind) = surface(plan, site) {
        attrs.push(format!("'data-exact-surface':\"{kind}\""));
    }
}

/// An X3RS remote fetch or either surface kind needs the SDUI modules.
pub(crate) fn plan_uses_sdui(plan: &crate::plan::Plan) -> bool {
    plan.fetches.iter().any(|f| {
        plan.fetch_parts(f.headers)
            .any(|(k, v)| k.eq_ignore_ascii_case("Accept") && v == "application/vnd.exact.x3rs+bin")
    }) || (0..plan.nodes.len()).any(|site| surface(plan, site).is_some())
}

/// Unescape HTML character references inside an attribute value before emitting into raw-text `<style>`.
fn unescape_html_attr(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_owned();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';') {
            let ent = &after[..semi];
            let decoded = match ent {
                "quot" => Some('"'),
                "apos" | "#39" | "#x27" | "#X27" => Some('\''),
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                    u32::from_str_radix(&ent[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Return the quoted attribute's full range (including leading space) and its value range.
fn find_tag_attr(
    tag: &str,
    name: &str,
) -> Option<(std::ops::Range<usize>, std::ops::Range<usize>)> {
    let space = |c: char| c.is_ascii_whitespace();
    let boundary = |c| space(c) || matches!(c, '>' | '/');
    let mut rest = &tag[1..];
    rest = &rest[rest.find(boundary)?..];
    loop {
        let start = tag.len() - rest.len();
        rest = rest.trim_ascii_start();
        if rest.starts_with(['>', '/']) {
            return None;
        }
        let key;
        (key, rest) = rest.split_at(rest.find(|c| boundary(c) || c == '=')?);
        rest = rest.trim_ascii_start();
        let Some(value) = rest.strip_prefix('=') else {
            continue;
        };
        rest = value.trim_ascii_start();
        let quote = rest.chars().next()?;
        if !matches!(quote, '"' | '\'') {
            rest = &rest[rest.find(|c| space(c) || c == '>')?..];
            continue;
        }
        rest = &rest[1..];
        let at = tag.len() - rest.len();
        let len = rest.find(quote)?;
        if key.eq_ignore_ascii_case(name) {
            return Some((start..at + len + 1, at..at + len));
        }
        rest = &rest[len + 1..];
    }
}

/// Hoist static HTML `style="..."` attributes into deduplicated `.x3s-N{...}` rules inside
/// `<head><style>` so SDUI documents pass strict hash-only `style-src` CSP v2 with zero
/// `'unsafe-inline'` and zero `'unsafe-hashes'` (`LLP 1210.000` D5.2).
fn hoist_inline_styles(html: &str) -> String {
    let mut rules = BTreeMap::new();
    let mut sheet = String::new();
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        rest = &rest[open..];
        // Script and style bodies can contain text that looks like HTML.
        let raw = ["script", "style"]
            .into_iter()
            .find(|name| rest[1..].starts_with(name));
        if let Some(name) = raw {
            let close = format!("</{name}>");
            if let Some(end) = rest.find(&close) {
                let stop = end + close.len();
                out.push_str(&rest[..stop]);
                rest = &rest[stop..];
                continue;
            }
        }
        let Some(end) = tag_end(rest) else { break };
        let tag;
        (tag, rest) = rest.split_at(end + 1);
        if tag.starts_with("</") || tag.starts_with("<!") {
            out.push_str(tag);
            continue;
        }
        let Some((attr, value)) = find_tag_attr(tag, "style") else {
            out.push_str(tag);
            continue;
        };
        let decl = unescape_html_attr(tag[value].trim());
        let id = rules.len();
        let class = rules.entry(decl).or_insert_with_key(|decl| {
            let class = format!("x3s-{id}");
            sheet.push_str(&format!(".{class}{{{decl}}}"));
            class
        });
        let mut rewritten = tag.to_owned();
        rewritten.replace_range(attr, "");
        if let Some((_, value)) = find_tag_attr(&rewritten, "class") {
            rewritten.insert_str(value.start, &format!("{class} "));
        } else {
            let close = if rewritten.ends_with("/>") { 2 } else { 1 };
            rewritten.insert_str(rewritten.len() - close, &format!(r#" class="{class}""#));
        }
        out.push_str(&rewritten);
    }
    out.push_str(rest);
    if !sheet.is_empty() {
        let css = crate::sanitize::escape_inline_style(&sheet);
        if let Some(at) = out.find("</style>") {
            out.insert_str(at, &css);
        } else if let Some(at) = out.find("</head>") {
            out.insert_str(at, &format!("<style>{css}</style>"));
        }
    }
    out
}

/// Precedes the ordinary attribute guard in both DOM writers (LLP 1210.000 D5).
pub(crate) const STYLE_WRITE: &str = "if(name==='style'){const sv=String(value);const bad=/[\\\\;{}<>]|[\\x00-\\x1f\\x7f]|url\\(|image-set\\(|@import|expression\\(|javascript:|data:|\\/\\*/i;if(node._x3st!==sv){node._x3st=sv;for(let p=node.style.length-1;p>=0;p--)node.style.removeProperty(node.style[p]);for(const d of sv.split(';')){const c=d.indexOf(':');if(c>0){const k=d.slice(0,c).trim(),val=d.slice(c+1).trim();if(k&&val.length<=256&&!bad.test(k)&&!bad.test(val))node.style.setProperty(k,val);}}}}else ";

/// Hash inline blocks in document order, filtering on the opening tag's attributes.
fn inline_hashes<'a>(
    mut html: &'a str,
    tag: &str,
    include: impl Fn(&str) -> bool + 'a,
) -> impl Iterator<Item = String> + 'a {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    std::iter::from_fn(move || loop {
        (_, html) = html.split_once(&open)?;
        if !html.starts_with(['>', ' ', '\t', '\n', '\r']) {
            continue;
        }
        let (attrs, rest) = html.split_at(tag_end(html)?);
        let body;
        (body, html) = rest[1..].split_once(&close)?;
        if include(attrs) {
            return Some(sha256_b64(body.as_bytes()));
        }
    })
}

/// Attach SDUI modules, the integrity map and the document policy.
pub(crate) fn attach(
    document_files: &BTreeSet<String>,
    files: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    let mut modules = BTreeMap::new();
    let mut module_meta = serde_json::Map::new();
    for (name, source) in [
        ("host-core", HOST_CORE_MJS),
        ("cell-graph", CELL_GRAPH_MJS),
        ("chart", CHART_MJS),
        ("math", MATH_MJS),
        ("diagram", DIAGRAM_MJS),
        ("surface-host", SURFACE_HOST_MJS),
        ("webview-bridge", WEBVIEW_BRIDGE_MJS),
    ] {
        let spec = format!("exact-sdui/{name}");
        let path = format!("sdui/{name}.mjs");
        let url = format!("/{path}");
        let emitted = emit_module_js(source);
        let digest = sha256_b64(emitted.as_bytes());
        module_meta.insert(
            spec.clone(),
            serde_json::json!({ "url": url, "integrity": format!("sha256-{digest}"), "bytes": emitted.len() }),
        );
        modules.insert(spec, (url, digest));
        files.insert(path, emitted.into_bytes());
    }

    let stream = emit_module_js(EXACT_STREAM_MJS);
    let scripts = super::stream::scripts(&modules, "/sdui/exact-stream.mjs", &stream);
    files.insert("sdui/exact-stream.mjs".into(), stream.into_bytes());

    let mut policies = serde_json::Map::new();
    for doc_file in document_files {
        let Some(raw) = files.get_mut(doc_file) else {
            continue;
        };
        let Ok(raw_html) = std::str::from_utf8(raw) else {
            continue;
        };
        let mut updated = hoist_inline_styles(raw_html);
        let Some(head_close) = updated.find("</head>") else {
            continue;
        };
        updated.insert_str(head_close, &scripts.html);

        let style_hashes: Vec<_> = inline_hashes(&updated, "style", |_| true).collect();
        let mut script_hashes = vec![scripts.map_hash.clone()];
        for h in inline_hashes(&updated, "script", |attrs| {
            !attrs.contains("src=") && !attrs.contains("type=\"application/json\"")
        }) {
            if !script_hashes.contains(&h) {
                script_hashes.push(h);
            }
        }
        let script_refs: Vec<&str> = script_hashes.iter().map(String::as_str).collect();
        let style_refs: Vec<&str> = style_hashes.iter().map(String::as_str).collect();
        let csp = build_document_csp_v2(&DocumentCspPolicy {
            inline_script_digests: &script_refs,
            inline_style_digests: &style_refs,
            allow_self_scripts: true,
            ..Default::default()
        })
        .map_err(|e| format!("SDUI CSP policy error on {doc_file}: {e:?}"))?;
        policies.insert(doc_file.clone(), serde_json::Value::String(csp));
        *raw = updated.into_bytes();
    }

    let manifest = serde_json::json!({
        "streamScript": { "url": "/sdui/exact-stream.mjs", "integrity": scripts.stream_sri },
        "modules": module_meta,
        "policies": policies,
    });
    files.insert(
        "sdui-csp.json".into(),
        serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
    );
    Ok(())
}
