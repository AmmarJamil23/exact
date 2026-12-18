//! A package's views hear whether they are displayed, and who made them so
//! (LLP 1133.008 D8 item 2). For each node of a tag the plan's `views` table
//! names, the runner keeps its displayed state, by `wakelock`'s rule
//! (`crate::wakelock::displayed`), and the values of the props its
//! declaration marks as binding a device, each with the origin of the commit
//! that changed it (`provenance.rs`, D12). Each change goes to the extension whose
//! implementation makes the view, when the host composes it (bound as in
//! production or under the agent), through the native slot:
//!
//! - `{"extension", "view", "tag", "displayed": bool, "origin"}` for a view
//!   declared `"displayed": true`;
//! - `{"extension", "view", "tag", "bound": prop, "value", "origin"}` for
//!   each binding prop whose value changed; the value reaches the view as its
//!   props do too, and an implementation pairs the two by it.
//!
//! `view` is the node's id, which the host also gives the view's factory, so
//! an implementation keys its views' state by it. A view that leaves the tree
//! while shown is reported hidden. The runner keeps each origin it reported:
//! what a device acquisition that follows is admitted with
//! ([`Runner::view_origin`]), never an origin the implementation passes back.
//! An extension the host binds after a view is shown (its module loads after
//! first pixel) is told each of its views' state then, with the kept origins.

use super::super::provenance::Cause;
use super::super::{DataSource, Runner};
use crate::request::Reply;
use exact_kernel::{PropId, ViewId};
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;

/// What the runner last saw of each package view.
#[derive(Default)]
pub(in crate::runner) struct Views {
    observer: Option<crate::Announce>,
    track_props: BTreeMap<String, Vec<String>>,
    /// Each package view node, by id.
    seen: BTreeMap<ViewId, Viewed>,
    /// The cause of the last commit applied: what a change found after it
    /// (the host's covers set as it lays the commit out) is reported with;
    /// none before one.
    pub(in crate::runner) last: Option<Cause>,
}

struct Viewed {
    tag: String,
    extension: String,
    shown: bool,
    /// The cause of the commit that last changed `shown`.
    shown_by: Cause,
    /// Each binding prop's value as JSON text, and the cause of the commit
    /// that set it.
    bound: BTreeMap<String, (String, Cause)>,
}

impl<D: DataSource> Runner<D> {
    /// The modules' part of [`Self::collection_output_quiet`]: no package
    /// view, fed canvas or held call.
    pub(super) fn modules_quiet_linked(&self) -> bool {
        self.plan.views.is_empty()
            && !self.fed_any()
            && self.extensions.held.is_empty()
            && self.extensions.released.is_empty()
    }

    /// After a commit is applied: its origin is the one a change it made is
    /// reported with.
    pub(super) fn views_committed_linked(&mut self) {
        if self.plan.views.is_empty() && !self.fed_any() {
            return;
        }
        self.extensions.views.last = Some(self.cause());
        self.report_views();
    }

    /// Report each package view's change since the last report (module doc).
    /// A host calls this again after it changes what is displayed without a
    /// commit (a cover set as it lays the commit out), as it reads the wake
    /// lock's holders.
    pub(super) fn report_views_linked(&mut self) {
        // A canvas a package feeds, by the same rule (`fed.rs`).
        self.report_fed();
        let none_placed = !self.kernel.has_prop(PropId::NativeViewModuleName);
        if self.plan.views.is_empty() || (none_placed && self.extensions.views.seen.is_empty()) {
            return;
        }
        let cause = (self.extensions.views.last).unwrap_or(Cause::device());
        let origin = cause.origin();
        let kernel = &self.kernel;
        let plan = &self.plan;
        let found = kernel.preorder_where(&kernel.roots(), |_, props| {
            (props.str(PropId::NativeViewModuleName))
                .is_some_and(|tag| plan.view_named(tag).is_some())
        });
        let mut said = Vec::new();
        let mut now: BTreeMap<ViewId, Viewed> = BTreeMap::new();
        for id in found {
            let Some(node) = kernel.node(id) else {
                continue;
            };
            let tag = node
                .props
                .str(PropId::NativeViewModuleName)
                .unwrap_or_default();
            let Some(row) = plan.view_named(tag) else {
                continue;
            };
            let extension = plan.str(row.extension).to_owned();
            let binds = plan.str(row.binds);
            let props = binding_props(binds, || node.props.str(PropId::NativeViewProps));
            let shown = row.displayed && crate::wakelock::displayed(kernel, &self.scrolled, id);
            let mut was = self.extensions.views.seen.remove(&id);
            if was.as_ref().is_some_and(|v| v.tag != tag) {
                let gone = was.take().unwrap();
                if gone.shown {
                    said.push(json!({ "extension": gone.extension, "view": id.to_string(), "tag": gone.tag, "displayed": false, "origin": origin.word() }));
                }
            }
            let mut viewed = Viewed {
                tag: tag.to_owned(),
                extension,
                shown: false,
                shown_by: cause,
                bound: BTreeMap::new(),
            };
            if let Some(was) = was.as_mut() {
                viewed.shown = was.shown;
                viewed.shown_by = was.shown_by;
                viewed.bound = std::mem::take(&mut was.bound);
            }
            let first_report = said.len();
            for prop in binds.split_whitespace() {
                if props[prop].is_null() {
                    if viewed.bound.remove(prop).is_none() {
                        continue;
                    }
                } else {
                    let value = props[prop].to_string();
                    if viewed.bound.get(prop).is_some_and(|(v, _)| *v == value) {
                        continue;
                    }
                    viewed.bound.insert(prop.to_owned(), (value, cause));
                }
                said.push(json!({ "extension": viewed.extension, "view": id.to_string(), "tag": tag, "bound": prop, "value": props[prop], "origin": origin.word() }));
            }
            if row.displayed && viewed.shown != shown {
                viewed.shown = shown;
                viewed.shown_by = cause;
                // Hide before rebinding. On reveal the new bindings must already be in place.
                let at = if shown { said.len() } else { first_report };
                said.insert(at, json!({ "extension": viewed.extension, "view": id.to_string(), "tag": tag, "displayed": shown, "origin": origin.word() }));
            }
            now.insert(id, viewed);
        }
        for (id, gone) in std::mem::take(&mut self.extensions.views.seen) {
            if gone.shown {
                said.push(json!({ "extension": gone.extension, "view": id.to_string(), "tag": gone.tag, "displayed": false, "origin": origin.word() }));
            }
        }
        self.extensions.views.seen = now;
        if self.extensions.views.observer.is_some()
            && said.iter().any(|body| {
                let Some(props) = body["tag"]
                    .as_str()
                    .and_then(|tag| self.extensions.views.track_props.get(tag))
                else {
                    return false;
                };
                body["bound"]
                    .as_str()
                    .is_none_or(|prop| props.iter().any(|p| p == prop))
            })
        {
            self.publish_view_bindings();
        }
        for body in said {
            self.tell_view(body);
        }
    }

    /// The extensions `extensions` were just bound: each is told its views'
    /// state as the runner keeps it, with the kept origins.
    pub(in crate::runner) fn retell_views(&mut self, extensions: &[&str]) {
        let mut said = Vec::new();
        for (id, v) in &self.extensions.views.seen {
            if !extensions.contains(&v.extension.as_str()) {
                continue;
            }
            if v.shown {
                said.push(json!({ "extension": v.extension, "view": id.to_string(), "tag": v.tag, "displayed": true, "origin": v.shown_by.origin().word() }));
            }
            for (prop, (value, by)) in &v.bound {
                let value: Json = serde_json::from_str(value).unwrap_or_default();
                said.push(json!({ "extension": v.extension, "view": id.to_string(), "tag": v.tag, "bound": prop, "value": value, "origin": by.origin().word() }));
            }
        }
        for body in said {
            self.tell_view(body);
        }
    }

    /// The cause of the commit that made view `id`'s displayed state, or
    /// set its binding `prop`, as the runner reported it: what an
    /// acquisition the view makes is admitted under (LLP 1133.008 D3).
    pub(super) fn view_origin_linked(&self, id: ViewId, prop: Option<&str>) -> Option<Cause> {
        let v = self.extensions.views.seen.get(&id)?;
        match prop {
            Some(prop) => v.bound.get(prop).map(|(_, by)| *by),
            None => v.shown.then_some(v.shown_by),
        }
    }

    pub(super) fn observe_view_bindings_linked(
        &mut self,
        props: &[(&str, &str)],
        observer: Option<crate::Announce>,
    ) {
        let views = &mut self.extensions.views;
        views.track_props.clear();
        for &(tag, prop) in props {
            views
                .track_props
                .entry(tag.to_owned())
                .or_default()
                .push(prop.to_owned());
        }
        views.observer = observer;
        self.publish_view_bindings();
    }

    /// A whole commit, including revocations, for a host that owns track readers.
    pub(super) fn publish_view_bindings(&self) {
        let Some(observer) = &self.extensions.views.observer else {
            return;
        };
        let mut snapshot = json!({});
        for (id, v) in &self.extensions.views.seen {
            if !v.shown
                || !(self.extensions.bound.contains(&v.extension)
                    || self.extensions.agent.contains(&v.extension))
            {
                continue;
            }
            let Some(props) = self.extensions.views.track_props.get(&v.tag) else {
                continue;
            };
            for prop in props {
                let Some((value, cause)) = v.bound.get(prop) else {
                    continue;
                };
                if let Ok(track) = serde_json::from_str::<String>(value) {
                    let origin = self.join_causes(*cause, v.shown_by);
                    snapshot[&v.tag][id.to_string()][prop] =
                        json!({"value": track, "origin": origin.origin().word()});
                }
            }
        }
        observer(&snapshot.to_string());
    }

    /// `state.extensions`' `views` for `extension`: each view, whether it is
    /// displayed, and the origin of the commit that made it so.
    pub(in crate::runner) fn views_json(&self, extension: &str) -> Vec<Json> {
        (self.extensions.views.seen.iter())
            .filter(|(_, v)| v.extension == extension)
            .map(|(id, v)| {
                let bound: serde_json::Map<String, Json> = (v.bound.iter())
                    .map(|(p, (_, by))| (p.clone(), json!(by.origin().word())))
                    .collect();
                json!({ "view": id, "tag": v.tag, "displayed": v.shown, "origin": v.shown_by.origin().word(), "bound": bound })
            })
            .collect()
    }

    fn tell_view(&mut self, body: Json) {
        let extension = body["extension"].as_str().unwrap_or_default();
        if !(self.extensions.bound.contains(extension) || self.extensions.agent.contains(extension))
        {
            return;
        }
        self.log(format!(
            "view {} {}: {} ({} origin)",
            body["tag"].as_str().unwrap_or_default(),
            body["view"].as_str().unwrap_or_default(),
            match &body["displayed"] {
                Json::Bool(shown) => format!("displayed {shown}"),
                _ => format!("bound {}", body["bound"].as_str().unwrap_or_default()),
            },
            body["origin"].as_str().unwrap_or_default()
        ));
        if let Some(handler) = self.native_slot().extension_handler() {
            handler(body.to_string().into_bytes(), Reply::new(|_| {}));
        }
    }
}

// This runs every host turn. A map's marker list can be hundreds of kilobytes.
fn binding_props<'a>(binds: &str, read: impl FnOnce() -> Option<&'a str>) -> Json {
    if binds.split_whitespace().next().is_none() {
        return Json::Null;
    }
    read()
        .and_then(|p| serde_json::from_str(p).ok())
        .unwrap_or_default()
}

#[test]
fn a_view_without_bindings_never_reads_its_props() {
    for binds in ["", "  "] {
        assert!(binding_props(binds, || panic!("read unbound props")).is_null());
    }
    let props = binding_props("tint", || Some(r#"{"tint":"blue"}"#));
    assert_eq!(props["tint"], "blue");
}
