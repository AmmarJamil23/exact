//! One request route rendered on the server through CoreEngine (LLP 1153.004).
use crate::{census::Census, output, plan::Plan, projection, snapshot};
use exact_core_engine::Capability;
use exact_engine_api::{Engine, Reply, Verdict, Work};
use std::{collections::BTreeSet, path::Path};

/// What the server answers for one request URL.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// The guard sent the request elsewhere before any work was released.
    Redirect(String),
    /// A settled document, or a 404 without an authored `notfound` view (`html` empty).
    Document { status: u16, html: String },
}

/// Render `url` of the app in `app`, answering each released request with `fetch`.
/// At most `limit` distinct requests reach `fetch`; a repeated or further request stops the render.
pub fn render(
    app: &Path,
    url: &str,
    limit: usize,
    fetch: impl FnMut(&Work<Capability>) -> Reply,
) -> Result<Answer, String> {
    let (plan, map) =
        contract::compile_path_mapped(&app.join("app.contract")).map_err(|e| format!("{e:?}"))?;
    render_compiled(&plan, &map, app, url, limit, fetch)
}

/// [`render`] over an app compiled once, so a server compiles at startup instead of per request.
pub fn render_compiled(
    plan: &exact_plan::Plan,
    map: &contract::SourceMap,
    app: &Path,
    url: &str,
    limit: usize,
    mut fetch: impl FnMut(&Work<Capability>) -> Reply,
) -> Result<Answer, String> {
    let canonical = match plan.router {
        // Without an authored notfound view, an unknown URL is refused before the engine opens.
        Some(_) => match exact_core_route::web_entry_url(plan, url) {
            Ok(canonical) => canonical,
            Err(_) if !plan.routes.iter().any(|r| r.notfound) => {
                return Ok(Answer::Document {
                    status: 404,
                    html: String::new(),
                })
            }
            Err(e) => return Err(format!("{e:?}")),
        },
        None => url.to_owned(),
    };
    let routes = exact_core_route::Routes::new(plan)?;
    let matched = routes
        .table
        .matches_pattern(&canonical)
        .and_then(|m| (plan.routes.iter()).find(|r| plan.str(r.name) == m.name && !r.notfound));
    let mut engine = snapshot::open_engine(plan, &canonical)?;
    let destination = engine.url();
    if matched.is_some() && destination != canonical {
        return Ok(Answer::Redirect(destination));
    }
    let mut sent = BTreeSet::new();
    loop {
        let work = engine.take_work();
        if work.is_empty() {
            break;
        }
        for out in work {
            let key = (out.method.clone(), out.url.clone());
            if sent.contains(&key) || sent.len() == limit {
                return Err(format!(
                    "Request {} {} exceeds the route's work",
                    out.method, out.url
                ));
            }
            sent.insert(key);
            let verdict = engine.deliver(&out.capability, fetch(&out));
            if verdict != Verdict::Accepted {
                return Err(format!("Reply to {} refused: {verdict:?}", out.url));
            }
        }
    }
    let settled = engine.style_snapshot()?;
    let source = Plan::new(plan);
    let mut census = Census::default();
    // Projection checks each link against the documents the publication serves.
    let (documents, _, _) = crate::routes::documents(&source, false).map_err(|d| d.message)?;
    let page = projection::project_plan(
        Plan::for_projection(&source, settled.plan()),
        &settled,
        map,
        app,
        &documents,
        &mut census,
        (true, false),
    )
    .map_err(|d| d.message)?;
    if let Some(d) = census.refusals.values().next() {
        return Err(d.message.clone());
    }
    let status = page
        .head
        .status
        .unwrap_or(if matched.is_some() { 200 } else { 404 });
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
mod tests;
