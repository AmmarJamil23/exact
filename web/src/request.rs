//! One anonymous request route rendered through CoreEngine (LLP 1153.004).
use crate::{census::Census, output, plan::Plan, projection, snapshot};
use exact_core_engine::Capability;
use exact_engine_api::{Reply, Work};
use std::path::Path;

#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// Send 302 with this destination in `Location`. The guard ran before any fetch.
    Redirect(String),
    /// A settled document, or an empty 404 without an authored `notfound` view.
    Document { status: u16, html: String },
}

/// Compile the app and render one request. For a server, use [`render_compiled`].
pub fn render(
    app: &Path,
    url: &str,
    limit: usize,
    fetch: impl FnMut(&Work<Capability>) -> Reply,
) -> Result<Answer, String> {
    let (plan, map) =
        contract::compile_path_mapped(&app.join("app.contract")).map_err(|e| e.to_string())?;
    render_compiled(&plan, &map, app, url, limit, fetch)
}

/// Render an item path and query in a fresh engine using the plan and source
/// map from one call to [`contract::compile_path_mapped`]. The route allows
/// two distinct GETs. The caller may set a smaller `limit`.
pub fn render_compiled(
    plan: &exact_plan::Plan,
    map: &contract::SourceMap,
    app: &Path,
    url: &str,
    limit: usize,
    mut fetch: impl FnMut(&Work<Capability>) -> Reply,
) -> Result<Answer, String> {
    // An authored notfound route admits the unmatched URL for projection.
    let canonical = match exact_core_route::web_entry_url(plan, url) {
        Ok(canonical) => canonical,
        Err(e) if e.reason == exact_location::Reason::UnknownRoute => {
            return Ok(Answer::Document {
                status: 404,
                html: String::new(),
            })
        }
        Err(e) => return Err(e.to_string()),
    };
    let (mut engine, destination) = snapshot::open_engine(plan, &canonical)?;
    if destination != canonical {
        return Ok(Answer::Redirect(destination));
    }
    snapshot::settle_gets(&mut engine, limit.min(2), |work| Ok(fetch(work)))?;
    let settled = engine.style_snapshot()?;
    let source = Plan::new(settled.plan());
    let (documents, _, _) = crate::routes::documents(&source, false).map_err(|d| d.message)?;
    // Starting a browser session here would discard the answers and fetch them again.
    let mut census = Census::default();
    census.native = true;
    let page = projection::project_plan(
        source,
        &settled,
        map,
        app,
        &documents,
        &mut census,
        (false, false),
    )
    .map_err(|d| d.message)?;
    if let Some(d) = census.refusals.values().next() {
        return Err(d.message.clone());
    }
    let status = if settled.route_matches(&canonical) {
        page.head.status.unwrap_or(200)
    } else {
        404
    };
    let title = map.admitted_manifest().map_or("", |(m, _)| m.name.as_str());
    let css = census.layout_defaults.css();
    let html = output::open_document(title, "en", &page, ("", &css, ""), "", false);
    Ok(Answer::Document {
        status,
        html: html + output::DOCUMENT_END,
    })
}

#[cfg(test)]
#[path = "request_tests.rs"]
mod regressions_tests;
