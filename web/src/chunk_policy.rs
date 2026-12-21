//! Digests and per-document CSP for a static publication.
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// A chunk's SHA-256 in unpadded base64url: its file name, and after `sha256-` its import
/// map `integrity`, so each map entry repeats text the document already holds.
pub fn digest(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(bytes))
}

/// The SHA-256 of an inline script in standard base64, as the policy names it.
pub fn inline_digest(bytes: &[u8]) -> String {
    STANDARD.encode(Sha256::digest(bytes))
}

/// The bodies of a finished document's inline scripts the browser runs or reads as its import
/// map, in order. Comments and the text of raw-text elements are passed whole and attribute
/// values are read quoted, so no markup inside them is taken for a tag.
pub(super) fn inline_scripts(html: &str) -> Result<Vec<&str>, String> {
    const RAW: [&str; 8] = [
        "script", "style", "textarea", "title", "noscript", "iframe", "xmp", "noembed",
    ];
    let lower = html.to_ascii_lowercase();
    let (mut scripts, mut at) = (Vec::new(), 0);
    while let Some(open) = lower[at..].find('<').map(|i| at + i + 1) {
        let rest = &lower[open..];
        if rest.starts_with("!--") {
            at = open + rest.find("-->").ok_or("A comment is not closed")? + 3;
            continue;
        }
        at = open;
        if !rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!') {
            continue;
        }
        let tag = &rest[..crate::sanitize::tag_end(rest).ok_or("A tag is not closed")?];
        let (name, attributes) = tag.split_at(tag.find(char::is_whitespace).unwrap_or(tag.len()));
        at = open + tag.len() + 1;
        if !RAW.contains(&name) {
            continue;
        }
        let close = at
            + lower[at..]
                .find(&format!("</{name}"))
                .ok_or("An element is not closed")?;
        let mut read = attributes
            .split_whitespace()
            .map(|a| a.split_once('=').unwrap_or((a, "")));
        let src = read.clone().any(|(key, _)| key == "src");
        let kind = read
            .find(|(key, _)| *key == "type")
            .map(|(_, v)| v.trim_matches(['"', '\'']));
        if name == "script"
            && !src
            && matches!(
                kind,
                None | Some("module" | "importmap" | "text/javascript")
            )
        {
            scripts.push(&html[at..close]);
        }
        at = close;
    }
    Ok(scripts)
}

/// Each import map's exact range and digest in its document.
pub(crate) type ImportMap = BTreeMap<String, (std::ops::Range<usize>, String)>;

pub(crate) fn reader_policies(
    documents: &[String],
    files: &BTreeMap<String, Vec<u8>>,
    map: &ImportMap,
    plan: &crate::plan::Plan,
    manifest: &serde_json::Value,
) -> Result<(serde_json::Value, Option<String>), String> {
    let worker = match manifest.get("web_source_worker") {
        None => None,
        Some(value) => {
            let name = value.as_str().unwrap_or_default();
            if !plan.facts.app_module.has_owned_sources()
                || name == "index.mjs"
                || !name.strip_suffix(".mjs").is_some_and(|stem| {
                    !stem.is_empty()
                        && stem
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                })
                || !files.contains_key(&format!("exact-app-modules/{name}"))
            {
                return Err(
                    "web_source_worker must name an app-sources worker in modules/web".into(),
                );
            }
            Some(name.to_string())
        }
    };
    let rows = policies(documents, files, map, false, true, worker.is_some())?;
    Ok((rows, worker))
}

/// Each scripted document's policy names its inline scripts and shared map.
pub(crate) fn policies(
    documents: &[String],
    files: &BTreeMap<String, Vec<u8>>,
    map: &ImportMap,
    verified_template_modules: bool,
    links_wasm: bool,
    owned_worker: bool,
) -> Result<serde_json::Value, String> {
    let mut policies = serde_json::Map::new();
    for file in documents {
        let html = &files[file];
        let mut digests = Vec::new();
        let read = |digests: &mut Vec<String>, bytes: &[u8]| -> Result<(), String> {
            let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
            digests.extend(
                inline_scripts(text)?
                    .into_iter()
                    .map(|script| inline_digest(script.as_bytes())),
            );
            Ok(())
        };
        if let Some((range, digest)) = map.get(file) {
            read(&mut digests, &html[..range.start])?;
            digests.push(digest.clone());
            read(&mut digests, &html[range.end..])?;
        } else {
            read(&mut digests, html)?;
        }
        // A routed reader can have a scriptless not-found document.
        if links_wasm && digests.is_empty() {
            continue;
        }
        let digests: Vec<_> = digests.iter().map(String::as_str).collect();
        let policy = document_csp(
            &digests,
            ChunkCapabilities {
                links_wasm,
                ..Default::default()
            },
            verified_template_modules,
            owned_worker,
        )
        .map_err(|e| format!("The policy of {file}: {e:?}"))?;
        policies.insert(file.clone(), policy.into());
    }
    Ok(policies.into())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChunkCapabilities {
    pub links_wasm: bool,
    pub links_verified_workers: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CspError {
    InvalidDigest,
    InvalidFrameOrigin,
}

/// Complete per-document Content-Security-Policy configuration (`LLP 1210.000` S0.4, D5.3).
///
/// Supports 0-script static pages (`script-src 'none'`), strict hash-only streaming pages
/// (importmap + external module scripts with SRI), hashed `<style>` blocks, and optional
/// strict-HTTPS `frame-src` origins for out-of-process Tier 2b artifact sandboxes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DocumentCspPolicy<'a> {
    pub inline_script_digests: &'a [&'a str],
    pub allow_self_scripts: bool,
    pub inline_style_digests: &'a [&'a str],
    pub frame_origins: &'a [&'a str],
    pub caps: ChunkCapabilities,
}

fn is_strict_sha256_base64(s: &str) -> bool {
    // A 32-byte SHA-256 digest uses 44 standard base64 characters. The decoder
    // checks the final '=' and the two zero padding bits in sextet 43 (RFC 4648).
    s.len() == 44 && STANDARD.decode_slice(s, &mut [0; 32]) == Ok(32)
}

/// Builds the exact per-document Content-Security-Policy header (LLP 1191 D2.3,
/// LLP 1177.023 §5.6), validating that each inline digest is a strict canonical
/// 32-byte SHA-256 standard base64 digest so directive injection is impossible:
/// - `script-src 'self' 'sha256-<boot>' 'sha256-<import map>'`, with `'wasm-unsafe-eval'`
///   for Wasm. A blocked import map is silently ignored, so its digest is as necessary as
///   the boot's.
/// - `worker-src blob:` emitted ONLY when pre-verified self-contained workers are linked.
pub fn build_document_csp(
    inline_sha256_b64: &[&str],
    caps: ChunkCapabilities,
) -> Result<String, CspError> {
    document_csp(inline_sha256_b64, caps, false, false)
}

/// Validates a strict single-origin `connect-src` token (no wildcards, whitespace, quotes,
/// semicolons, paths, or unsafe schemes; `LLP 1209.001` D2).
fn is_strict_connect_origin(origin: &str) -> bool {
    let Some((scheme, rest)) = origin.split_once("://") else {
        return false;
    };
    matches!(scheme, "https" | "http" | "wss" | "ws")
        && !rest.is_empty()
        && !rest.bytes().any(|b| {
            b.is_ascii_whitespace()
                || matches!(b, b'*' | b';' | b'\'' | b'"' | b'/' | b'?' | b'#' | b'\\')
                || b.is_ascii_control()
        })
}

/// Builds the full document Content-Security-Policy including grant-derived `connect-src`
/// (`LLP 1209.001` D2). Rejects wildcards, unsafe schemes, paths, or directive injection.
pub fn build_document_csp_with_connect(
    inline_sha256_b64: &[&str],
    caps: ChunkCapabilities,
    connect_origins: &[&str],
) -> Result<String, CspError> {
    let base = build_document_csp(inline_sha256_b64, caps)?;
    let mut connect = String::from("; connect-src 'self'");
    let mut seen = BTreeSet::new();
    for &origin in connect_origins {
        if !is_strict_connect_origin(origin) {
            return Err(CspError::InvalidDigest);
        }
        if seen.insert(origin) {
            connect.push(' ');
            connect.push_str(origin);
        }
    }
    Ok(format!("{base}{connect}"))
}

/// The publication's policy, which adds `blob:` when the shared URL module verifies the
/// template modules.
fn document_csp(
    inline_sha256_b64: &[&str],
    caps: ChunkCapabilities,
    verified_template_modules: bool,
    owned_worker: bool,
) -> Result<String, CspError> {
    if inline_sha256_b64.is_empty() {
        return Err(CspError::InvalidDigest);
    }
    let policy = DocumentCspPolicy {
        inline_script_digests: inline_sha256_b64,
        allow_self_scripts: true,
        caps,
        ..Default::default()
    };
    let directives = policy.script_src(verified_template_modules)?;
    Ok(finish_policy(directives, caps, owned_worker))
}

fn append_hashes(directives: &mut String, hashes: &[&str]) -> Result<(), CspError> {
    use std::fmt::Write;
    for digest in hashes {
        if !is_strict_sha256_base64(digest) {
            return Err(CspError::InvalidDigest);
        }
        write!(directives, " 'sha256-{digest}'").unwrap();
    }
    Ok(())
}

impl DocumentCspPolicy<'_> {
    fn script_src(&self, verified_template_modules: bool) -> Result<String, CspError> {
        let mut src = String::from("script-src");
        if self.allow_self_scripts {
            src.push_str(" 'self'");
        }
        append_hashes(&mut src, self.inline_script_digests)?;
        if verified_template_modules {
            src.push_str(" blob:");
        }
        if self.caps.links_wasm {
            src.push_str(" 'wasm-unsafe-eval'");
        }
        if src == "script-src" {
            src.push_str(" 'none'");
        }
        Ok(src)
    }
}

fn finish_policy(mut directives: String, caps: ChunkCapabilities, owned_worker: bool) -> String {
    directives.push_str(if caps.links_verified_workers {
        "; worker-src blob:"
    } else if owned_worker {
        "; worker-src 'self'"
    } else {
        "; worker-src 'none'"
    });
    directives.push_str("; object-src 'none'; base-uri 'none'; frame-ancestors 'self'");
    directives
}

fn is_strict_https_origin(origin: &str) -> bool {
    let Some(authority) = origin.strip_prefix("https://") else {
        return false;
    };
    if authority.len() > 255 {
        return false;
    }
    let host = if let Some((host, port)) = authority.split_once(':') {
        if port.len() > 5
            || !port.bytes().all(|b| b.is_ascii_digit())
            || port.parse::<u16>().is_err()
        {
            return false;
        }
        host
    } else {
        authority
    };
    host.split('.').all(|label| {
        !label.is_empty()
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// Adds style hashes and approved child frame origins to the document policy (LLP 1210.000).
pub fn build_document_csp_v2(policy: &DocumentCspPolicy<'_>) -> Result<String, CspError> {
    let mut directives = policy.script_src(false)?;
    directives.push_str("; style-src 'self'");
    append_hashes(&mut directives, policy.inline_style_digests)?;
    if !policy
        .frame_origins
        .iter()
        .all(|o| is_strict_https_origin(o))
    {
        return Err(CspError::InvalidFrameOrigin);
    }
    directives.push_str("; frame-src ");
    if policy.frame_origins.is_empty() {
        directives.push_str("'none'");
    } else {
        directives.push_str(&policy.frame_origins.join(" "));
    }
    Ok(finish_policy(directives, policy.caps, false))
}
