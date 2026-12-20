use crate::{node_module_pkg, AdmitCounts, BuildError};
use exact_js_admit::{Bundle, Finding, GrantedCapabilities, ModuleOrigin};
use exact_js_prelude::check_forbidden_globals;

use oxc_allocator::Allocator;
use oxc_ast::ast::{ExportNamedDeclaration, Expression, Statement};
use oxc_parser::Parser;
use oxc_span::SourceType;
use serde::Deserialize;
use std::collections::BTreeSet;
use std::ops::Range;

fn malformed_map() -> BuildError {
    crate::bundle_error("invalid source map for the immediate bundler inputs")
}

fn decode_segment(segment: &str, offsets: &mut [i64; 5]) -> Option<usize> {
    const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut value, mut shift, mut field) = (0i64, 0, 0);
    for byte in segment.bytes() {
        let digit = B64.iter().position(|&b| b == byte)? as i64;
        if shift > 30 {
            return None;
        }
        value |= (digit & 31) << shift;
        shift += 5;
        if digit & 32 == 0 {
            let n = value >> 1;
            let delta = if value & 1 == 0 { n } else { -n };
            let offset = offsets.get_mut(field)?;
            *offset = offset.checked_add(delta)?;
            if !(0..i64::from(u32::MAX)).contains(offset) || (field == 0 && delta < 0) {
                return None;
            }
            field += 1;
            value = 0;
            shift = 0;
        }
    }
    (shift == 0 && matches!(field, 1 | 4 | 5)).then_some(field)
}

#[derive(Deserialize)]
struct SourceMap {
    version: u8,
    sources: Vec<String>,
    #[serde(default)]
    names: Vec<String>,
    mappings: String,
}

#[derive(Clone)]
struct SourceLine<'a> {
    sources: &'a [String],
    segments: &'a str,
    offsets: [i64; 5],
}

impl SourceLine<'_> {
    // Replay only a refused line. Source maps count UTF-16 code units.
    fn location(&self, code: &str, f: &Finding) -> Option<(&str, u32, u32)> {
        let prefix = code.get(..f.byte_start)?.rsplit('\n').next()?;
        let start = prefix.encode_utf16().count() as i64;
        let span = code.get(f.byte_start..f.byte_end)?.split('\n').next()?;
        let end = start + span.encode_utf16().count() as i64;
        let mut offsets = self.offsets;
        let mut site = None;
        // Prefer the first mark inside the finding. A bracket or dot can precede the marked key.
        for segment in self.segments.split(',') {
            let fields = decode_segment(segment, &mut offsets)?;
            if offsets[0] >= end {
                break;
            }
            site = (fields > 1).then_some(offsets);
            if offsets[0] >= start {
                break;
            }
        }
        let [_, file, line, col, _] = site?;
        let path = &self.sources[file as usize];
        Some((path, line as u32 + 1, col as u32 + 1))
    }
}

fn decode_line_origins<'a>(
    map: &'a SourceMap,
    lines: &[&str],
    inputs: &[&str],
) -> Result<(Vec<ModuleOrigin>, Vec<Option<SourceLine<'a>>>), BuildError> {
    use ModuleOrigin::{AppAuthored, NodeModules};
    let inputs: BTreeSet<_> = inputs.iter().copied().collect();
    if map.version != 3 || map.sources.iter().any(|s| !inputs.contains(s.as_str())) {
        return Err(malformed_map());
    }
    let deps: Vec<_> = map
        .sources
        .iter()
        .map(|s| node_module_pkg(s).is_some())
        .collect();
    let mut resolved = vec![AppAuthored; lines.len()];
    let mut locs = vec![None; lines.len()];
    let mut offsets = [0; 5];
    let mut gap = None;
    for (line, segments) in map.mappings.split(';').enumerate() {
        if segments.is_empty() {
            continue;
        }
        let row = locs.get_mut(line).ok_or_else(malformed_map)?;
        offsets[0] = 0;
        let start = offsets;
        let mut dependency = true;
        for segment in segments.split(',') {
            let fields = decode_segment(segment, &mut offsets).ok_or_else(malformed_map)?;
            if fields == 1 {
                dependency = false;
                continue;
            }
            dependency &= *deps.get(offsets[1] as usize).ok_or_else(malformed_map)?;
            if fields == 5 && map.names.get(offsets[4] as usize).is_none() {
                return Err(malformed_map());
            }
            row.get_or_insert(SourceLine {
                sources: &map.sources,
                segments,
                offsets: start,
            });
        }
        // Include only blank lines between two dependency lines.
        if dependency {
            let from = gap.filter(|&i| lines[i..line].iter().all(|s| s.trim().is_empty()));
            resolved[from.unwrap_or(line)..=line].fill(NodeModules);
            gap = Some(line + 1);
        } else {
            gap = None;
        }
    }
    Ok((resolved, locs))
}

pub fn admit_bundle_with_origins(
    raw: &str,
    map: &str,
    inputs: &[&str],
    grants: GrantedCapabilities,
) -> Result<(String, bool, AdmitCounts), BuildError> {
    let (text, intl, counts) = admit(raw, map, inputs, grants, &Default::default())?;
    Ok((text, intl.used, counts))
}

// The bundler emits its helpers before the first mapped line. Only name a
// helper when its declaration encloses the refusal in that unmapped prefix.
fn generated_helper(prefix: &str, byte: usize) -> Option<String> {
    if byte >= prefix.len() {
        return None;
    }
    let arena = Allocator::default();
    let parsed = Parser::new(&arena, prefix, SourceType::mjs()).parse();
    if !parsed.diagnostics.is_empty() {
        return None;
    }
    for stmt in &parsed.program.body {
        let Statement::VariableDeclaration(vars) = stmt else {
            continue;
        };
        for decl in &vars.declarations {
            if (decl.span.start as usize..decl.span.end as usize).contains(&byte)
                && decl.init.as_ref().is_some_and(Expression::is_function)
            {
                let name = &decl.id.get_binding_identifier()?.name;
                return name
                    .starts_with("__")
                    .then(|| format!("generated helper `{name}`"));
            }
        }
    }
    None
}

struct Intl {
    used: bool,
    native_error: Option<BuildError>,
}

fn admit(
    bundle_mjs: &str,
    sourcemap_json: &str,
    immediate_inputs: &[&str],
    grants: GrantedCapabilities,
    mounts: &crate::snapshot::SourceMounts,
) -> Result<(String, Intl, AdmitCounts), BuildError> {
    let lines: Vec<&str> = bundle_mjs.split_inclusive('\n').collect();
    let map = serde_json::from_str(sourcemap_json).map_err(|_| malformed_map())?;
    let (origins, locs) = decode_line_origins(&map, &lines, immediate_inputs)?;
    let mut counts = AdmitCounts {
        sourcemap_lines: lines.len(),
        ..Default::default()
    };
    let mut out = String::with_capacity(bundle_mjs.len());
    let bundle = Bundle::new(bundle_mjs);
    let (mut i, mut byte_off) = (0, 0);
    let raw_fail = |origin, f: &Finding, base: usize| {
        let before = &bundle_mjs.as_bytes()[..base + f.byte_start];
        let l = before.split(|&b| b == b'\n').count();
        let loc = locs
            .get(l - 1)
            .and_then(Option::as_ref)
            .and_then(|row| row.location(&bundle_mjs[base..], f));
        let (where_str, loc) = match loc {
            Some((path, line, col)) => {
                let file = std::path::PathBuf::from(path);
                let file = mounts.resolve(&file).map_or(file, |(path, _)| path);
                let at = format!("{}:{line}:{col} (bundle line {l})", file.display());
                (at, Some(crate::Location { file, line, col }))
            }
            None => (format!("bundle line {l}"), None),
        };
        let helper = if base == 0 && loc.is_none() {
            let prefix = locs.iter().take_while(|row| row.is_none()).count();
            let end = lines[..prefix].iter().map(|s| s.len()).sum::<usize>();
            generated_helper(&bundle_mjs[..end], f.byte_start)
        } else {
            None
        };
        let tag = helper.as_deref().unwrap_or(match origin {
            ModuleOrigin::NodeModules => "node_modules",
            ModuleOrigin::AppAuthored => "app",
        });
        let hint = if f.symbol == "[<dynamic>]" && helper.is_none() {
            "; use `switch`/`if` or `Map.get(...)` instead of dynamic object key indexing (`obj[key]`), or `.at(i)` for array lookup"
        } else {
            ""
        };
        let msg = format!(
            "JS admission refused `{}` in {tag} at {where_str}: {}{hint}",
            f.symbol, f.reason
        );
        let mut err = BuildError::new("contract-ts-admission", msg);
        err.location = loc;
        err
    };
    while i < lines.len() {
        let (origin, start_byte) = (origins[i], byte_off);
        while i < lines.len() && origins[i] == origin {
            byte_off += lines[i].len();
            i += 1;
        }
        counts.admit_segments += 1;
        counts.admit_bytes += byte_off - start_byte;
        let (admitted, _) = bundle
            .admit_segment(start_byte..byte_off, origin, grants)
            .map_err(|rep| raw_fail(origin, &rep.findings[0], start_byte))?;
        out.push_str(&admitted);
    }
    counts.prelude_bytes = out.len();
    check_forbidden_globals(&out)
        .map_err(|f| BuildError::new("contract-ts-admission", format!("bundle refused: {f}")))?;
    counts.intl_bytes = bundle_mjs.len();
    let (used, required) = bundle.intl();
    let native_error = required.map(|f| raw_fail(origins[f.line - 1], f, 0));
    Ok((out, Intl { used, native_error }, counts))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportClause {
    pub range: Range<usize>,
    /// (Exported name, local binding), in clause order.
    pub bindings: Vec<(String, String)>,
}

/// Admitted module bytes and their structurally verified export clause.
///
/// ```compile_fail
/// use exact_js_ts_build::BundleSource;
/// let _ = BundleSource::verify(String::new(), None);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleSource {
    text: String,
    pub(super) native_error: Option<BuildError>,
    export: Option<ExportClause>,
}

impl BundleSource {
    /// Verify the byte range accompanying a formatted bundle before lowering it.
    fn verify(text: String, range: Option<Range<usize>>) -> Result<Self, BuildError> {
        let export = read_export(&text)?;
        if export.as_ref().map(|clause| &clause.range) != range.as_ref() {
            return Err(export_range_error());
        }
        if let Some(clause) = &export {
            let slice = &text[clause.range.clone()];
            let parsed = read_export(slice)?;
            if !parsed.is_some_and(|parsed| {
                parsed.range == (0..slice.len()) && parsed.bindings == clause.bindings
            }) {
                return Err(export_range_error());
            }
        }
        Ok(Self {
            text,
            export,
            native_error: None,
        })
    }

    pub fn export(&self) -> Option<&ExportClause> {
        self.export.as_ref()
    }
}

impl std::ops::Deref for BundleSource {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

fn export_range_error() -> BuildError {
    crate::bundle_error("export range must name the parsed export clause; rebuild app.ts")
}

fn describe_export(export: &ExportNamedDeclaration<'_>) -> ExportClause {
    ExportClause {
        range: export.span.start as usize..export.span.end as usize,
        bindings: export
            .specifiers
            .iter()
            .map(|spec| (spec.exported.name().into(), spec.local.name().into()))
            .collect(),
    }
}

fn read_export(bundle: &str) -> Result<Option<ExportClause>, BuildError> {
    let arena = Allocator::default();
    let parsed = Parser::new(&arena, bundle, SourceType::mjs()).parse();
    if let Some(error) = parsed.diagnostics.first() {
        return Err(crate::bundle_error(format!(
            "invalid admitted module: {}",
            error.message
        )));
    }
    let mut exports = parsed.program.body.iter().filter_map(|stmt| match stmt {
        Statement::ExportNamedDeclaration(export) => Some(export.as_ref()),
        _ => None,
    });
    let export = exports.next();
    if exports.next().is_some() {
        return Err(export_range_error());
    }
    Ok(export.map(describe_export))
}

fn format_exports(mut bundle: String) -> Result<BundleSource, BuildError> {
    let range = read_export(&bundle)?.map(|export| {
        let clause = bundle[export.range.clone()]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let start = export.range.start;
        bundle.replace_range(export.range, &clause);
        start..start + clause.len()
    });
    BundleSource::verify(bundle, range)
}

pub(crate) fn admit_and_format(
    raw: &str,
    map: &str,
    inputs: &[&str],
    grants: GrantedCapabilities,
    mounts: &crate::snapshot::SourceMounts,
) -> Result<(BundleSource, bool, AdmitCounts), BuildError> {
    let (bundle, intl, counts) = admit(raw, map, inputs, grants, mounts)?;
    let mut source = format_exports(bundle)?;
    source.native_error = intl.native_error;
    Ok((source, intl.used, counts))
}

#[cfg(test)]
#[path = "admit_tests.rs"]
mod tests;
