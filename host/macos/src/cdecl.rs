//! Collect app/module `@_cdecl("...")` entry points for macOS release link export preservation.
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) fn is_c_ident(s: &str) -> bool {
    let bytes = s.as_bytes();
    matches!(bytes.first(), Some(b'A'..=b'Z' | b'a'..=b'z' | b'_'))
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_')
}

/// Scan Swift source text for valid C identifiers declared with `@_cdecl("...")`,
/// ignoring line comments, nested block comments, and string literals.
pub fn collect_cdecl_symbols<'a>(sources: impl IntoIterator<Item = &'a str>) -> BTreeSet<String> {
    let mut symbols = BTreeSet::new();
    for src in sources {
        scan_cdecl_symbols(src, &mut symbols);
    }
    symbols
}

pub(crate) fn collect_from_files<'a>(
    paths: impl IntoIterator<Item = &'a Path>,
) -> Result<BTreeSet<String>, String> {
    let mut symbols = BTreeSet::new();
    for path in paths {
        let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        scan_cdecl_symbols(&text, &mut symbols);
    }
    Ok(symbols)
}

pub(crate) fn defined_external_symbols(objects: &[PathBuf]) -> Result<BTreeSet<String>, String> {
    let out = Command::new("/usr/bin/nm")
        .args(["-g", "-U", "-j"])
        .args(objects)
        .output()
        .map_err(|e| format!("invoke nm: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "nm -g -U -j failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.ends_with(':'))
        .filter_map(|line| line.strip_prefix('_').map(str::to_owned))
        .collect())
}

fn scan_cdecl_symbols(src: &str, out: &mut BTreeSet<String>) {
    let b = src.as_bytes();
    let mut i = 0;
    let mut block_depth = 0usize;
    while i < b.len() {
        if block_depth > 0 {
            if b[i..].starts_with(b"/*") {
                block_depth += 1;
                i += 2;
            } else if b[i..].starts_with(b"*/") {
                block_depth -= 1;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if b[i..].starts_with(b"//") {
            i += 2;
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b[i..].starts_with(b"/*") {
            block_depth = 1;
            i += 2;
            continue;
        }
        if b[i] == b'#' || b[i] == b'"' {
            let hashes = b[i..].iter().take_while(|&&c| c == b'#').count();
            if b.get(i + hashes) == Some(&b'"') {
                let triple = b[i + hashes..].starts_with(b"\"\"\"");
                let quote_len = if triple { 3 } else { 1 };
                let delim: &[u8] = if triple { b"\"\"\"" } else { b"\"" };
                i += hashes + quote_len;
                while i < b.len() {
                    let is_escape = b[i] == b'\\'
                        && b.get(i + 1..i + 1 + hashes)
                            .is_some_and(|s| s.iter().all(|&c| c == b'#'));
                    if is_escape {
                        i = (i + 2 + hashes).min(b.len());
                        continue;
                    }
                    let closes = b[i..].starts_with(delim)
                        && b.get(i + quote_len..i + quote_len + hashes)
                            .is_some_and(|s| s.iter().all(|&c| c == b'#'));
                    if closes {
                        i += quote_len + hashes;
                        break;
                    }
                    i += 1;
                }
                continue;
            }
            if hashes > 0 {
                i += hashes;
                continue;
            }
        }
        if b[i..].starts_with(b"@_cdecl") {
            let mut j = i + b"@_cdecl".len();
            if !b
                .get(j)
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
            {
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                if b.get(j) == Some(&b'(') {
                    j += 1;
                    while j < b.len() && b[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if b.get(j) == Some(&b'"') {
                        j += 1;
                        let start = j;
                        while j < b.len() && b[j] != b'"' && b[j] != b'\n' && b[j] != b'\\' {
                            j += 1;
                        }
                        if b.get(j) == Some(&b'"') {
                            let name = &src[start..j];
                            j += 1;
                            while j < b.len() && b[j].is_ascii_whitespace() {
                                j += 1;
                            }
                            if b.get(j) == Some(&b')') && is_c_ident(name) {
                                out.insert(name.to_owned());
                                i = j + 1;
                                continue;
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
}
