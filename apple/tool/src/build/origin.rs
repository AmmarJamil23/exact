//! Apple build admission for a compiled collection envelope.

use super::{Failure, Result};
use crate::selection::OriginCollection;
use contract::{CompileError, CompiledCollection, PortCompiled, SourceMap};
use exact_diag::{Applicability, Diagnostic, Fix, Range};
use exact_plan::{
    collection::{ORIGIN, SERVED},
    Plan,
};
use std::path::Path;

pub(super) enum Target<'a> {
    Standalone(&'a Path, bool),
    Resident,
    Core,
}

pub(super) struct Origin {
    pub(super) envelope: Vec<u8>,
    range: Option<Range>,
    /// The collection entries the product's archive compiles.
    pub(super) collection: OriginCollection,
    /// The sign-in record of an account product (`account_origin.rs`).
    pub(super) account: Option<String>,
}

pub(super) fn compile(
    source: &Path,
    target: Target<'_>,
    compiler_error: impl Fn(Vec<CompileError>) -> Failure,
) -> Result<(Plan, SourceMap)> {
    compile_in(None, source, target, compiler_error)
}

pub(super) fn compile_in(
    session: Option<&mut contract::CompileSession>,
    source: &Path,
    target: Target<'_>,
    compiler_error: impl Fn(Vec<CompileError>) -> Failure,
) -> Result<(Plan, SourceMap)> {
    compile_for_build_in(session, source, target, false, compiler_error)
        .map(|(compiled, _)| compiled)
}

pub(super) fn compile_for_build(
    source: &Path,
    target: Target<'_>,
    qualify: bool,
    compiler_error: impl Fn(Vec<CompileError>) -> Failure,
) -> Result<((Plan, SourceMap), Option<Origin>)> {
    compile_for_build_in(None, source, target, qualify, compiler_error)
}

pub(super) fn compile_for_build_in(
    session: Option<&mut contract::CompileSession>,
    source: &Path,
    target: Target<'_>,
    qualify: bool,
    compiler_error: impl Fn(Vec<CompileError>) -> Failure,
) -> Result<((Plan, SourceMap), Option<Origin>)> {
    let compiled = match session {
        Some(session) => session.compile_path_ported_for_target(source, "ios"),
        None => contract::compile_path_ported_for_target(source, "ios"),
    }
    .map_err(&compiler_error)?;
    let (plan, map) = match &compiled {
        PortCompiled::Ordinary(plan, map) => (plan, map),
        PortCompiled::Collection(app) => (app.plan.plan(), &app.map),
    };
    contract::check_plan_target(plan, "ios", Some(map), source).map_err(compiler_error)?;
    match compiled {
        PortCompiled::Ordinary(plan, map) => {
            let plan = fixed_answers(map.compiled_app_root(), plan)
                .map_err(|why| Failure::finding(why, &["exact", "check", "ios"]))?;
            Ok(((plan, map), None))
        }
        PortCompiled::Collection(compiled) => select_collection(source, target, compiled, qualify)
            .map(|(mapped, origin)| (mapped, Some(origin))),
    }
}

/// Resolve fixed app queries before both iOS admission and product selection.
pub fn fixed_answers(app: &Path, plan: Plan) -> std::result::Result<Plan, String> {
    use exact_static_web::rust_snapshot;
    let Some(package) = rust_snapshot::fixed_package(app).map_err(|e| e.detail)? else {
        return Ok(plan);
    };
    rust_snapshot::apply(app, &package, &plan).map_err(|error| {
        format!(
            "Rust snapshot failed. {}. Prepare rust/answers.json with exact-web-bake snapshot APP.",
            error.detail
        )
    })
}

/// Apply the ordinary standalone iOS build's collection selection to the editor's compiled source.
pub fn admit_ios_collection(
    source: &Path,
    compiled: CompiledCollection,
) -> Result<(Plan, SourceMap)> {
    let app = source.parent().unwrap_or(Path::new("."));
    select_collection(source, Target::Standalone(app, false), compiled, false)
        .map(|(mapped, _)| mapped)
}

fn select_collection(
    source: &Path,
    target: Target<'_>,
    compiled: CompiledCollection,
    qualify: bool,
) -> Result<((Plan, SourceMap), Origin)> {
    let app = source.parent().unwrap_or(Path::new("."));
    let account = super::account_origin::select_in(
        contract::Manifest::read(app),
        &contract::kept_secret_names(app),
        &compiled.plan,
        app.join("app.ibc").is_file(),
    )
    .map_err(|why| refusal(source, collection_declaration_range(&compiled.map), why))?;
    let (plan, mut origin) =
        Origin::select(source, target, compiled, collection_declaration_range)?;
    origin.account = account;
    if qualify || origin.account.is_some() {
        Ok((plan, origin))
    } else {
        Err(origin.account_required(source))
    }
}

impl Origin {
    /// The prefix of the view entries the product's session view, fields included, calls.
    pub(super) fn view_prefix(&self) -> &'static str {
        match self.account {
            Some(_) => "exact_account_view_",
            None => "exact_origin_view_",
        }
    }

    pub(super) fn select(
        source: &Path,
        target: Target<'_>,
        compiled: CompiledCollection,
        locate: impl FnOnce(&SourceMap) -> Option<Range>,
    ) -> Result<((Plan, SourceMap), Self)> {
        let declaration = compiled.plan.declaration();
        let name = &declaration.name;
        let range = locate(&compiled.map);
        match declaration.authority {
            SERVED => {
                return Err(refusal(
                    source,
                    range,
                    format!("Apple builds do not yet carry the served collection `{name}`."),
                ));
            }
            ORIGIN => {}
            other => {
                return Err(format!("unexpected authority {other} for collection `{name}`").into())
            }
        }
        let message = match target {
            Target::Resident => {
                format!("Apple's resident host does not yet carry the collection `{name}`.")
            }
            Target::Core => {
                format!("The Apple incremental-core product does not yet carry the collection `{name}`.")
            }
            Target::Standalone(app_dir, compile_only) => {
                let plan = compiled.plan.plan();
                if !crate::selection::app_drawers_requested(plan, app_dir, compile_only) {
                    let collection = OriginCollection::for_envelope(&compiled.envelope)
                        .map_err(|reason| refusal(source, range.clone(), reason.to_string()))?;
                    return Ok((
                        (plan.clone(), compiled.map),
                        Self {
                            envelope: compiled.envelope,
                            range,
                            collection,
                            account: None,
                        },
                    ));
                }
                format!("Apple Canvas products do not yet carry the collection `{name}`.")
            }
        };
        Err(refusal(source, range, message))
    }

    pub(super) fn account_required(self, source: &Path) -> Failure {
        let repair = "Keep the same id, fields and order. Add `partition account keep-sealed` after `order`. \
            Declare an `exactAccount()` resource in the root component and configure `oauth2-pkce` in the `auth` block of `app.json`.";
        let message = format!("iOS requires an account partition for origin collections. {repair}");
        Failure::Findings(vec![
            diagnostic(source, self.range, message).expected(repair)
        ])
    }
}

/// The range of the collection declaration in the source bytes used for this build.
pub fn collection_declaration_range(map: &SourceMap) -> Option<Range> {
    let (file, text, span) = map.collection_source()?;
    let (start, end) = contract::edits::span_byte_range(text, span)?;
    // Apple admission prints the same UTF-8 byte column as the Contract compiler.
    Some(Range {
        file: file.to_string_lossy().into_owned(),
        start,
        end,
        line: span.line as usize,
        column: span.col as usize,
    })
}

fn diagnostic(source: &Path, range: Option<Range>, message: String) -> Diagnostic {
    let message = if range.is_some() {
        message
    } else {
        format!("{}: {message}", source.display())
    };
    let mut diagnostic =
        Diagnostic::new(crate::failure::CHECK_FAILED, message).lost("No Apple app was built.");
    diagnostic.range = range;
    diagnostic
}

fn refusal(source: &Path, range: Option<Range>, message: String) -> Failure {
    let fix = Fix::command(
        "Use an Apple toolchain that carries this collection on the selected product",
        Applicability::None,
        std::env::args(),
    );
    Failure::Findings(vec![diagnostic(source, range, message).fix(fix)])
}
