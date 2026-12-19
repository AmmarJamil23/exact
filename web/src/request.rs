//! One anonymous request route rendered through CoreEngine (LLP 1153.004).
use crate::{census::Census, output, plan::Plan, projection, snapshot};
use exact_core_engine::Capability;
use exact_engine_api::{Reply, Work};
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// Send 302 with this destination in `Location`. The guard ran before any fetch.
    Redirect(String),
    /// A settled document, or an empty 404 without an authored `notfound` view.
    Document { status: u16, html: String },
}

/// Compile the app and render one request. For multiple requests, reuse a [Renderer].
pub fn render(
    app: &Path,
    url: &str,
    limit: usize,
    fetch: impl FnMut(&Work<Capability>) -> Reply,
) -> Result<Answer, String> {
    Renderer::compile(app)?.render(url, limit, fetch)
}

/// The plan, source ranges and publication routes for one compilation.
pub struct Renderer {
    app: PathBuf,
    plan: exact_plan::Plan,
    map: contract::SourceMap,
    documents: Vec<(String, String)>,
}

impl Renderer {
    pub fn compile(app: &Path) -> Result<Self, String> {
        let (plan, map) =
            crate::compile_publication(&app.join("app.contract"), &mut Census::default())
                .map_err(|errors| contract::format_compile_errors(&errors))?;
        let (documents, _, _) =
            crate::routes::documents(&Plan::new(&plan), false).map_err(|d| d.message)?;
        Ok(Self {
            app: app.to_owned(),
            plan,
            map,
            documents,
        })
    }

    /// Render the item detail route from its path and query in a fresh engine.
    /// The route allows two distinct GETs. The caller may set a smaller `limit`.
    pub fn render(
        &self,
        url: &str,
        limit: usize,
        mut fetch: impl FnMut(&Work<Capability>) -> Reply,
    ) -> Result<Answer, String> {
        // An authored notfound route admits the unmatched URL for projection.
        let canonical = match exact_core_route::web_entry_url(&self.plan, url) {
            Ok(canonical) => canonical,
            Err(e) if e.reason == exact_location::Reason::UnknownRoute => {
                return Ok(Answer::Document {
                    status: 404,
                    html: String::new(),
                })
            }
            Err(e) => return Err(e.to_string()),
        };
        let (mut engine, destination) = snapshot::open_engine(&self.plan, &canonical)?;
        if destination != canonical {
            return Ok(Answer::Redirect(destination));
        }
        snapshot::settle_gets(&mut engine, limit.min(2), |work| Ok(fetch(work)))?;
        let settled = engine.style_snapshot()?;
        // Starting a browser session here would discard the answers and fetch them again.
        let mut census = Census::default();
        census.native = true;
        let page = projection::project_plan(
            Plan::new(settled.plan()),
            &settled,
            &self.map,
            &self.app,
            &self.documents,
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
        let title = self
            .map
            .admitted_manifest()
            .map_or("", |(m, _)| m.name.as_str());
        let css = census.layout_defaults.css();
        let html = output::open_document(title, "en", &page, ("", &css, ""), "", false);
        Ok(Answer::Document {
            status,
            html: html + output::DOCUMENT_END,
        })
    }
}

#[cfg(test)]
#[path = "request_tests.rs"]
mod regressions_tests;
