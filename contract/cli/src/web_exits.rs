//! Web publication validates the original tree before lowering it without exits
//! (LLP 1172.012 E4). Keep the merged input before style inheritance and media
//! queries can synthesize bindings and viewport fields.

use super::SourceMap;
use crate::CompileError;
use contract_lower::{tags::AttrTarget, CaptureSites, Profile};
use contract_syntax::{
    scope::{Kind, Scope},
    File, Span,
};
use exact_kernel_style::StyleId;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

pub(crate) struct WebExits {
    file: File,
    names: Vec<HashMap<(Kind, String), String>>,
}

fn is_exit(name: &str) -> bool {
    matches!(
        contract_lower::style_names::lookup(name),
        Some(AttrTarget::Styles([StyleId::ExitAnimation]))
    )
}

impl WebExits {
    pub(crate) fn capture(file: &mut File, scopes: &[Scope]) -> Option<Arc<Self>> {
        let mut found = false;
        file.retain_view_styles(|name| {
            found = found || is_exit(name);
            true
        });
        found.then(|| {
            Arc::new(Self {
                file: file.clone(),
                names: scopes.iter().map(|s| s.names.clone()).collect(),
            })
        })
    }
}

impl SourceMap {
    /// Only a web publication with authored exits needs a second lowering.
    pub fn has_web_exits(&self) -> bool {
        self.sources.web_exits.is_some()
    }

    /// Original node ordinals for admission and source diagnostics.
    pub fn web_exit_nodes(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.sites.nodes.len())
            .filter(|&id| self.style_origin(id, StyleId::ExitAnimation).is_some())
    }

    /// Lower the same scoped inputs after the publisher has checked every exit.
    pub fn without_web_exits(
        &self,
        development: bool,
    ) -> Result<(exact_plan::Plan, Self), Vec<CompileError>> {
        let mut sources = (*self.sources).clone();
        let input = sources.web_exits.take().expect("checked exit declarations");
        let mut file = input.file.clone();
        file.retain_view_styles(|name| !is_exit(name));
        contract_syntax::normalize_merged(&mut file)
            .map_err(|e| vec![sources.resolve(e.into())])?;
        let scopes: Vec<_> = input
            .names
            .iter()
            .map(|names| Scope {
                names: names.clone(),
                ..Scope::default()
            })
            .collect();
        crate::modules::desugar(&mut file, &scopes).map_err(|errors| {
            errors
                .into_iter()
                .map(|e| sources.resolve(e))
                .collect::<Vec<_>>()
        })?;
        let path = &self.sources.paths()[0];
        let (plan, map) = crate::compile_loaded(
            path,
            self.compiled_app_root(),
            file,
            sources,
            CaptureSites::Publication {
                omissions: development,
            },
            true,
            Profile::Web,
            None,
        )?;
        crate::check_plan_target(&plan, "web", map.as_ref(), path)?;
        let mut map = map.expect("publication requests a source map");
        if development {
            // Removing an argument read can change component sharing and node
            // ordinals. Only the authored location survives both lowerings.
            let origins: BTreeMap<Span, _> = self
                .sites
                .nodes
                .iter()
                .enumerate()
                .filter_map(|(id, site)| {
                    Some((site.span, self.style_origin(id, StyleId::ExitAnimation)?))
                })
                .collect();
            for site in &mut Arc::make_mut(&mut map.sites).nodes {
                if let Some(origin) = origins.get(&site.span) {
                    site.rows.push((StyleId::ExitAnimation, (*origin).clone()));
                }
            }
        }
        Ok((plan, map))
    }
}
