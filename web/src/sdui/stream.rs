//! Strict-CSP Web streaming `<head>` emitter (`LLP 1210.000` D5.1, S4).
//!
//! Emits:
//! 1. One build-closed `<script type="importmap">` first (`sha256` listed in `script-src`,
//!    carrying SRI `integrity` entries for every reachable island/leaf chunk).
//! 2. One static external `<script type="module" async src="..." integrity="sha256-...">`
//!    (`exact-stream.mjs`, `<= 512 B Br`) second.
//! 3. Deferred async chunks flushed as inert `<template data-exact-swap="id">...</template>`
//!    elements (zero inline swap scripts, zero nonces, zero `'unsafe-inline'`, zero `'unsafe-eval'`).

pub use crate::chunk_api::inline_digest as sha256_b64;
use crate::chunk_api::{build_document_csp_v2, ChunkCapabilities, CspError, DocumentCspPolicy};
use crate::sdui::{brotli_size, emit_module_js};
use std::collections::BTreeMap;

/// External streaming slot-swapper & early-island bootstrap (`<= 512 B Br`).
pub const EXACT_STREAM_MJS: &str = include_str!("exact-stream.mjs");
pub const EXACT_STREAM_MAX_BROTLI: usize = 512;

/// Build-closed configuration for a strict-CSP streaming `FirstParty` HTML route.
#[derive(Clone, Debug)]
pub struct StreamingHeadConfig {
    /// Bare module specifier -> `(resolved_url, sha256_b64_digest)`.
    pub import_map: BTreeMap<String, (String, String)>,
    /// Public URL path to `exact-stream.mjs` (e.g. `"/regions/exact-stream.mjs"`).
    pub stream_script_src: String,
    /// Optional static `<head><style>` CSS hashed into `style-src`.
    pub inline_css: Option<String>,
    /// Optional strict HTTPS sandbox iframe origins for `frame-src`.
    pub frame_origins: Vec<String>,
}

/// Emitted `<head>` HTML fragment, HTTP `Content-Security-Policy` header, and SRI metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamingHeadOutput {
    pub head_html: String,
    pub csp_header: String,
    pub import_map_sha256: String,
    pub stream_script_sri: String,
}

pub(super) struct Scripts {
    pub html: String,
    pub map_hash: String,
    pub stream_sri: String,
}

pub(super) fn scripts(
    modules: &BTreeMap<String, (String, String)>,
    src: &str,
    stream: &str,
) -> Scripts {
    let mut imports = serde_json::Map::new();
    let mut integrity = serde_json::Map::new();
    for (spec, (url, digest)) in modules {
        imports.insert(spec.clone(), url.clone().into());
        integrity.insert(url.clone(), format!("sha256-{digest}").into());
    }
    let map = serde_json::json!({ "imports": imports, "integrity": integrity });
    let map = crate::sanitize::escape_inline_script(&map.to_string());
    let stream_sri = format!("sha256-{}", sha256_b64(stream.as_bytes()));
    // The import map must precede the async module (LLP 1210.000 D5.1).
    let src = escape_attr(src);
    let html = format!(
        r#"<script type="importmap">{map}</script><script type="module" async src="{src}" integrity="{stream_sri}"></script>"#
    );
    Scripts {
        html,
        map_hash: sha256_b64(map.as_bytes()),
        stream_sri,
    }
}

/// Emit the build-closed `<head>` tags and matching strict hash-only HTTP CSP header.
pub fn emit_streaming_document_head(
    cfg: &StreamingHeadConfig,
) -> Result<StreamingHeadOutput, CspError> {
    let scripts = scripts(
        &cfg.import_map,
        &cfg.stream_script_src,
        &emit_module_js(EXACT_STREAM_MJS),
    );
    let mut head_html = scripts.html;
    let style_hash = cfg.inline_css.as_ref().map(|css| {
        let css = crate::sanitize::escape_inline_style(css);
        head_html.insert_str(0, &format!("<style>{css}</style>"));
        sha256_b64(css.as_bytes())
    });
    let style_digests: Vec<&str> = style_hash.iter().map(String::as_str).collect();
    let frame_refs: Vec<&str> = cfg.frame_origins.iter().map(String::as_str).collect();

    let csp_header = build_document_csp_v2(&DocumentCspPolicy {
        inline_script_digests: &[&scripts.map_hash],
        inline_style_digests: &style_digests,
        frame_origins: &frame_refs,
        allow_self_scripts: true,
        caps: ChunkCapabilities::default(),
    })?;

    Ok(StreamingHeadOutput {
        head_html,
        csp_header,
        import_map_sha256: scripts.map_hash,
        stream_script_sri: scripts.stream_sri,
    })
}

/// Emit an inert deferred async slot swap chunk (`<template data-exact-swap="id">...</template>`)
/// carrying zero inline `<script>` elements.
pub fn emit_deferred_slot_template(
    slot_id: &str,
    inner_html: &str,
) -> Result<String, &'static str> {
    if slot_id.is_empty()
        || !slot_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("invalid slot_id");
    }
    let lower = inner_html.to_ascii_lowercase();
    if lower.contains("<script") {
        return Err("deferred template must never contain inline <script>");
    }
    if lower.contains("</template") {
        return Err("deferred template must never contain closing </template>");
    }
    Ok(format!(
        "<template data-exact-swap=\"{slot_id}\">{inner_html}</template>"
    ))
}

fn escape_attr(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;")
}

/// Verify `exact-stream.mjs` Brotli size against the strict 512 B ceiling.
pub fn exact_stream_brotli_bytes() -> usize {
    brotli_size(EXACT_STREAM_MJS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn seeded_exact_stream_fits_512b_brotli_and_strict_csp_head_ordering() {
        let br = exact_stream_brotli_bytes();
        assert!(
            br <= EXACT_STREAM_MAX_BROTLI,
            "exact-stream.mjs is {br} B Br, ceiling {EXACT_STREAM_MAX_BROTLI} B"
        );
        let island_code = "export function mount(el){el.textContent='ready';}";
        let mut import_map = BTreeMap::new();
        import_map.insert(
            "exact-island/counter".into(),
            (
                "/regions/counter.mjs".into(),
                sha256_b64(island_code.as_bytes()),
            ),
        );
        let out = emit_streaming_document_head(&StreamingHeadConfig {
            import_map,
            stream_script_src: "/regions/exact-stream.mjs".into(),
            inline_css: Some("exact-slot{display:block}".into()),
            frame_origins: Vec::new(),
        })
        .unwrap();

        let map_pos = out.head_html.find("<script type=\"importmap\">").unwrap();
        let mod_pos = out
            .head_html
            .find("<script type=\"module\" async src=\"/regions/exact-stream.mjs\"")
            .unwrap();
        assert!(
            map_pos < mod_pos,
            "importmap must strictly precede async module script"
        );
        assert!(out
            .csp_header
            .contains(&format!("'sha256-{}'", out.import_map_sha256)));
        assert!(!out.csp_header.contains("unsafe-inline"));
        assert!(!out.csp_header.contains("unsafe-eval"));
        assert!(!out.csp_header.contains("nonce-"));

        // Seeded inline <script> inside deferred template chunk must fail closed.
        assert!(emit_deferred_slot_template("s1", "<script>alert(1)</script>").is_err());
        let tpl = emit_deferred_slot_template(
            "s1",
            "<div data-exact-island=\"exact-island/counter\"></div>",
        )
        .unwrap();
        assert!(tpl.starts_with("<template data-exact-swap=\"s1\">"));
    }

    #[test]
    fn seeded_exact_stream_handles_null_body_early_swap_cold_doors_and_island_import() {
        let script = r#"
import { startStream } from "./web/src/sdui/exact-stream.mjs";

// Simulate cached <head> async module execution while document.body === null!
const templates = [];
const slots = new Map();
const islands = [];
let observerCb = null;
let disconnected = false;
let domReadyCb = null;

class MockObserver {
  constructor(cb) { observerCb = cb; }
  observe(target, opts) {
    if (target !== doc.documentElement) throw new Error("Must observe document.documentElement!");
    if (!opts.childList || !opts.subtree) throw new Error("Must observe childList+subtree!");
  }
  disconnect() { disconnected = true; }
}

const doc = {
  body: null,
  readyState: "loading",
  defaultView: { MutationObserver: MockObserver },
  documentElement: {
    querySelectorAll(sel) {
      if (sel === "template[data-exact-swap]") return templates.slice();
      if (sel === "[data-exact-island]") return islands.slice();
      return [];
    },
    querySelector(sel) {
      const m = /^exact-slot\[data-exact-slot="(.+)"\]$/.exec(sel);
      return m ? (slots.get(m[1]) || null) : null;
    },
  },
  addEventListener(ev, fn) { if (ev === "DOMContentLoaded") domReadyCb = fn; },
};

const mountedIslands = [];
const ctl = startStream(doc, async (spec) => ({
  mount(el, coldLog) { mountedIslands.push({ spec, coldLog }); }
}));

// Stream arrives while HTTP stream is STILL open (readyState === "loading")!
const slot = {
  _log: [["click", "early-tap"]],
  replaced: null,
  replaceChildren(frag) { this.replaced = frag; },
};
slots.set("feed", slot);
const tpl = {
  getAttribute: () => "feed",
  content: { cloneNode: () => ({ nodeType: "fragment", text: "Live feed items" }) },
  remove() { const i = templates.indexOf(this); if (i >= 0) templates.splice(i, 1); },
};
templates.push(tpl);
const islandEl = {
  dataset: {},
  _coldLog: [["input", "typed-before-hydrate"]],
  getAttribute: () => "exact-island/composer",
};
islands.push(islandEl);

// MutationObserver fires while HTTP stream is still open.
observerCb();
await new Promise((r) => setTimeout(r, 10));

if (!slot.replaced || slot.replaced.text !== "Live feed items") throw new Error("Slot did not swap while streaming");
if (templates.length !== 0) throw new Error("Template not removed after swap");
if (!slot._coldLog || slot._coldLog.length !== 1 || slot._log !== null) throw new Error("cold_doors handoff failed");
if (mountedIslands.length !== 1 || mountedIslands[0].spec !== "exact-island/composer") throw new Error("Early island did not mount");
if (mountedIslands[0].coldLog.length !== 1) throw new Error("Island did not receive cold_doors log");
if (disconnected) throw new Error("Observer disconnected before DOMContentLoaded");

domReadyCb();
if (!disconnected) throw new Error("Observer did not disconnect on DOMContentLoaded");
console.log("OK");
"#;
        crate::sdui::tests::run(script);
    }

    #[test]
    fn strict_csp_chunked_streaming_swaps_and_mounts_island_in_headless_chromium() {
        let chrome = std::env::var("CHROME")
            .ok()
            .filter(|p| std::path::Path::new(p).exists())
            .or_else(|| {
                let p = "/usr/bin/google-chrome";
                std::path::Path::new(p).exists().then(|| p.to_string())
            });
        let Some(chrome_path) = chrome else {
            return;
        };
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        if !root.join("node_modules/playwright-core").exists() {
            return;
        }
        let island_js = "export function mount(el){el.setAttribute('data-exact-mounted','yes');el.textContent='IslandReady';}";
        let mut import_map = BTreeMap::new();
        import_map.insert(
            "exact-island/counter".into(),
            (
                "/regions/counter.mjs".into(),
                sha256_b64(island_js.as_bytes()),
            ),
        );
        let head = emit_streaming_document_head(&StreamingHeadConfig {
            import_map,
            stream_script_src: "/regions/exact-stream.mjs".into(),
            inline_css: Some("exact-slot{display:block}".into()),
            frame_origins: Vec::new(),
        })
        .unwrap();
        let stream_js = emit_module_js(EXACT_STREAM_MJS);
        let deferred_chunk = emit_deferred_slot_template(
            "feed",
            "<div id=\"island-root\" data-exact-island=\"exact-island/counter\">Swapped</div>",
        )
        .unwrap();

        let script = r##"
import http from "node:http";
import { chromium } from "playwright-core";

const { chromePath, csp, headHtml, streamJs, islandJs, deferredChunk } = JSON.parse(process.env.EXACT_TEST_CFG);
let finishStream = null;
let streamClosed = false;

const server = http.createServer((req, res) => {
  if (req.url === "/regions/exact-stream.mjs") {
    res.writeHead(200, { "content-type": "text/javascript; charset=utf-8" });
    res.end(streamJs);
    return;
  }
  if (req.url === "/regions/counter.mjs") {
    res.writeHead(200, { "content-type": "text/javascript; charset=utf-8" });
    res.end(islandJs);
    return;
  }
  res.writeHead(200, {
    "content-type": "text/html; charset=utf-8",
    "content-security-policy": csp,
    "transfer-encoding": "chunked",
  });
  res.write(`<!doctype html><html><head>${headHtml}</head><body><exact-slot data-exact-slot="feed">Pending...</exact-slot>`);
  setTimeout(() => {
    res.write(deferredChunk);
  }, 60);
  finishStream = () => {
    if (!streamClosed) {
      streamClosed = true;
      res.end("</body></html>");
    }
  };
});

await new Promise((r) => server.listen(0, "127.0.0.1", r));
const port = server.address().port;
const browser = await chromium.launch({ executablePath: chromePath, headless: true, args: ["--no-sandbox"] });
try {
  const page = await browser.newPage();
  const cspErrors = [];
  page.on("pageerror", (e) => cspErrors.push(String(e)));
  page.on("console", (msg) => {
    if (msg.type() === "error" || msg.text().includes("Content Security Policy")) {
      cspErrors.push(msg.text());
    }
  });
  const nav = page.goto(`http://127.0.0.1:${port}/`, { waitUntil: "commit" });
  await nav;
  // Wait for deferred swap + SRI island mount WHILE the HTTP response is STILL open!
  await page.waitForFunction(() => {
    const el = document.querySelector("#island-root");
    return el && el.getAttribute("data-exact-mounted") === "yes" && el.textContent === "IslandReady";
  }, { timeout: 5000 });
  if (streamClosed) throw new Error("Stream closed before early swap/island mount completed!");
  finishStream();
  await page.waitForLoadState("domcontentloaded");
  if (cspErrors.length) throw new Error(`CSP/page errors: ${cspErrors.join("; ")}`);
  console.log("CHROMIUM_OK");
} finally {
  if (finishStream) finishStream();
  await browser.close();
  server.close();
}
"##;
        let cfg = serde_json::json!({
            "chromePath": chrome_path,
            "csp": head.csp_header,
            "headHtml": head.head_html,
            "streamJs": stream_js,
            "islandJs": island_js,
            "deferredChunk": deferred_chunk,
        })
        .to_string();
        let out = Command::new("node")
            .args(["--input-type=module", "-e", script])
            .env("EXACT_TEST_CFG", cfg)
            .current_dir(&root)
            .output()
            .expect("node must launch Chromium strict-CSP test");
        assert!(
            out.status.success(),
            "Chromium strict-CSP streaming test failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(String::from_utf8_lossy(&out.stdout).contains("CHROMIUM_OK"));
    }
}
