//! In-process link transfers (LLP 1263.003 and LLP 1231.000 D21).
pub use super::transfer::LiftStyle;
use super::{transfer, CoreEngine};
use exact_core::SlotId;
pub use exact_core_plan::native_tables::LiftBackground;
use exact_engine_api::Engine;
use exact_plan::EventKind;
use exact_scene::Target;
use exact_schema::PropId;

// The desktop session number is window-local. Its first value can
// repeat in another window or after reloading the project.
#[derive(Default, Clone)]
pub(super) struct Owner(std::sync::Arc<()>);

impl PartialEq for Owner {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for Owner {}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Site(u32, u32, SlotId);

#[derive(Clone, PartialEq, Eq)]
struct Mount {
    session: Owner,
    site: Site,
}

/// Public fields of a frozen link. Lists use the scene's URI component
/// encoding, one newline per entry. The private item stays in the engine.
#[derive(Debug, PartialEq, Eq)]
pub enum PublicOffer<'a> {
    Card {
        text: &'a str,
        html: &'a str,
        pictures: Option<&'a str>,
    },
    Files {
        paths: &'a str,
        names: &'a str,
    },
}

#[derive(Clone, PartialEq, Eq)]
pub struct DragSource {
    mount: Mount,
    offer: std::sync::Arc<transfer::Offer>,
}

impl DragSource {
    pub fn text(&self) -> &str {
        &self.offer.payload[..self.offer.plain_end as usize]
    }

    pub fn public(&self) -> PublicOffer<'_> {
        let o = &self.offer;
        let assets = &o.payload[o.data_end as usize..o.assets_end as usize];
        if o.files {
            PublicOffer::Files {
                paths: assets,
                names: &o.payload[o.assets_end as usize..],
            }
        } else {
            PublicOffer::Card {
                text: self.text(),
                html: &o.payload[o.plain_end as usize..o.html_end as usize],
                pictures: o.pictures.then_some(assets),
            }
        }
    }

    fn item(&self) -> (&str, &str) {
        let o = &self.offer;
        (
            &o.payload[o.html_end as usize..o.type_end as usize],
            &o.payload[o.type_end as usize..o.data_end as usize],
        )
    }
}

/// Eligibility in the displayed frame is advisory until release.
#[derive(Clone, PartialEq, Eq)]
pub struct DropReceiver {
    mount: Mount,
    policy: Option<(String, String)>,
    observes: bool,
    enabled: bool,
}
impl DropReceiver {
    pub fn declared(&self) -> bool {
        self.policy.is_some()
    }

    pub fn observes(&self) -> bool {
        self.observes
    }

    pub fn accepts(&self, source: &DragSource) -> bool {
        let (kind, data) = source.item();
        self.enabled
            && !kind.is_empty()
            && self.mount.session == source.mount.session
            && self.policy.as_ref().is_some_and(|(accepted, rejected)| {
                transfer::accepts(accepted, rejected, kind, data)
            })
    }
}

/// The exact internal link shown during a hover.
#[derive(Clone, PartialEq, Eq)]
pub struct SpringLink {
    mount: Mount,
    path: String,
}

impl SpringLink {
    pub fn path(&self) -> &str {
        &self.path
    }
}

/// A drag can deliver at most once. Ending it consumes the worker's handle.
pub struct LocalDrag {
    source: DragSource,
    released: bool,
    destination: Option<u64>,
    previews: Vec<(Site, [f64; 4])>,
    scratch: Vec<(Site, [f64; 4])>,
}

impl CoreEngine {
    fn matches_site(&self, session: &Owner, s: Site) -> bool {
        if self.drag_owner.as_ref() != Some(session) {
            return false;
        }
        let scene = self.view.scene.snapshot();
        scene.item(s.0).is_some_and(|item| {
            item.node.generation == s.1
                && self.live_native_slot(Target::new(scene.header.revision, s.0, s.1), true)
                    == Some(s.2)
        })
    }

    fn live_accepts(&self, receiver: &DropReceiver, source: &DragSource) -> bool {
        use exact_core::scene_delta::columns::Value;
        let ((kind, data), m) = (source.item(), &receiver.mount);
        if kind.is_empty()
            || !self.still_shown(&m.session, m.site)
            || !self.matches_site(&m.session, m.site)
        {
            return false;
        }
        let reader = self.session.as_ref().unwrap().reader();
        let Some(cols) = reader.get(m.site.2).and_then(|r| r.properties.carried()) else {
            return false;
        };
        let Some(Value::Str(acc)) = cols.get(PropId::DropAccept as u16) else {
            return false;
        };
        acc.with_str(|a| match cols.get(PropId::DropReject as u16) {
            Some(Value::Str(rej)) => rej.with_str(|r| transfer::accepts(a, r, kind, data)),
            None => transfer::accepts(a, "", kind, data),
            _ => false,
        })
    }

    fn drag_mount(&self, node: u32) -> Option<Mount> {
        let scene = self.view.scene.snapshot();
        let generation = scene.item(node)?.node.generation;
        let slot =
            self.live_native_slot(Target::new(scene.header.revision, node, generation), true)?;
        Some(Mount {
            session: self.drag_owner.clone()?,
            site: Site(node, generation, slot),
        })
    }

    pub fn spring_link(&self, node: u32) -> Option<SpringLink> {
        let mount = self.drag_mount(node)?;
        let session = self.session.as_ref()?;
        let slot = mount.site.2;
        let reader = session.reader();
        let props = &reader.get(slot)?.properties;
        if props.flag(PropId::Springload as u16) != Some(true)
            || session.handler(slot, EventKind::Press).is_some()
            || session.core().computed_style(slot)?.interactive() == Some(false)
            || props.carried().is_some_and(|fields| {
                fields.get(PropId::Popovertarget as u16).is_some()
                    || fields.get(PropId::Popover as u16).is_some()
            })
        {
            return None;
        }
        let path = props
            .owned(exact_core::scene_delta::StringProperty::Href)
            .ok()??;
        (path.starts_with('/') && !path.starts_with("//")).then_some(SpringLink { mount, path })
    }

    fn drag_visit(&self) -> Option<(u64, String)> {
        let (routes, value) = self.session.as_ref()?.route()?;
        let router = routes.router(value)?;
        Some((exact_route::top(&router)?.id, router.tab))
    }

    fn active_drag(&self, drag: &LocalDrag) -> bool {
        let source = &drag.source.mount;
        !drag.released
            && match drag.destination {
                Some(visit) => {
                    self.drag_owner.as_ref() == Some(&source.session)
                        && self.session.as_ref().and_then(|s| {
                            let (routes, value) = s.route()?;
                            routes.top_visit(value)
                        }) == Some(visit)
                }
                None => self.matches_site(&source.session, source.site),
            }
    }

    /// Only this opening can carry the original drag into another visit.
    /// A public drag may navigate without gaining a local item.
    pub fn open_spring(
        &mut self,
        link: &SpringLink,
        mut local: Option<&mut LocalDrag>,
        claim: impl FnOnce() -> bool,
    ) -> Result<Option<u64>, String> {
        let Some((previous, tab)) = self.drag_visit() else {
            return Ok(None);
        };
        let Ok(expected) = exact_core_route::canonical_url(&self.plan, Some(&link.path)) else {
            return Ok(None);
        };
        let valid = |this: &Self| this.spring_link(link.mount.site.0).as_ref() == Some(link);
        if !valid(self) {
            return Ok(None);
        }
        if let Some(drag) = local.as_deref_mut() {
            if !self.active_drag(drag) {
                return Ok(None);
            }
            self.preview_drag(drag, &[])?;
            if !self.active_drag(drag)
                || !valid(self)
                || self.drag_visit().is_none_or(|(id, _)| id != previous)
            {
                return Ok(None);
            }
        }
        if !claim() || self.open(&link.path).is_err() {
            return Ok(None);
        }
        let Some((visit, _)) = self
            .drag_visit()
            .filter(|(v, c)| *v != previous && *c == tab && self.url == expected)
        else {
            return Ok(None);
        };
        if let Some(drag) = local {
            if self.drag_owner.as_ref() != Some(&drag.source.mount.session) {
                return Ok(None);
            }
            drag.destination = Some(visit);
        }
        Ok(Some(visit))
    }

    /// Read the current appearance without rebuilding the offered data.
    /// An appearance change alone does not publish a scene revision.
    pub fn lift_style(&self, node: u32) -> Option<LiftStyle> {
        let mount = self.drag_mount(node)?;
        let reader = self.session.as_ref()?.reader();
        transfer::lift(&reader.get(mount.site.2)?.properties)
    }

    pub fn drag_source(&self, node: u32) -> Option<DragSource> {
        let mount = self.drag_mount(node)?;
        let reader = self.session.as_ref()?.reader();
        let offer = transfer::offer(&reader.get(mount.site.2)?.properties).ok()??;
        if (offer.files && (offer.pictures || offer.data_end != 0))
            || offer.payload[..offer.html_end as usize].contains('\0')
        {
            return None;
        }
        let source = DragSource {
            mount,
            offer: offer.into(),
        };
        let (kind, _) = source.item();
        (kind.is_empty() || (kind.starts_with("x-exact/") && kind.len() > 8)).then_some(source)
    }

    pub fn drop_receiver(&self, node: u32) -> Option<DropReceiver> {
        let generation = self.view.scene.snapshot().item(node)?.node.generation;
        let session = self.session.as_ref()?;
        let slot = session.shown_target(&self.view.numbers, node, generation)?;
        let observes = [
            EventKind::Dragenter,
            EventKind::Dragover,
            EventKind::Dragleave,
        ]
        .into_iter()
        .any(|event| session.handler(slot, event).is_some());
        let policy = transfer::drop_policy(&session.reader().get(slot)?.properties);
        if !observes && policy.is_none() {
            return None;
        }
        // A disabled receiver still shields the destination behind it.
        Some(DropReceiver {
            mount: Mount {
                session: self.drag_owner.clone()?,
                site: Site(node, generation, slot),
            },
            policy,
            observes,
            enabled: self.drag_mount(node).is_some(),
        })
    }

    pub fn begin_drag(&mut self, source: &DragSource) -> Result<Option<LocalDrag>, String> {
        let node = source.mount.site.0;
        if self.drag_source(node).as_ref() != Some(source) {
            return Ok(None);
        }
        self.companion_event(node, EventKind::Dragstart, None)?;
        Ok(Some(LocalDrag {
            source: source.clone(),
            released: false,
            destination: None,
            previews: Vec::new(),
            scratch: Vec::new(),
        }))
    }

    /// The point contains viewport x and y followed by receiver x and y.
    pub fn drop_item(
        &mut self,
        drag: &mut LocalDrag,
        receiver: &DropReceiver,
        point: [f64; 4],
    ) -> Result<bool, String> {
        self.drop_item_if(drag, receiver, point, || true)
    }

    /// Claim a pending native release only after checking the mounted policy.
    pub fn drop_item_if(
        &mut self,
        drag: &mut LocalDrag,
        receiver: &DropReceiver,
        point: [f64; 4],
        claim: impl FnOnce() -> bool,
    ) -> Result<bool, String> {
        let active = self.active_drag(drag);
        drag.released = true;
        let m = &receiver.mount;
        if !active
            || !receiver.accepts(&drag.source)
            || !self.matches_site(&m.session, m.site)
            || self
                .session
                .as_ref()
                .unwrap()
                .handler(m.site.2, EventKind::Drop)
                .is_none()
        {
            return Ok(false);
        }
        let (kind, data) = drag.source.item();
        let payload = self
            .session
            .as_ref()
            .unwrap()
            .reader()
            .get(m.site.2)
            .and_then(|row| transfer::payload(&row.properties, kind, data, point, EventKind::Drop));
        let Some(payload) = payload.filter(|_| claim()) else {
            return Ok(false);
        };
        self.companion_event(m.site.0, EventKind::Drop, Some(payload))?;
        drag.previews.retain(|&(s, _)| s != m.site);
        Ok(true)
    }

    fn still_shown(&self, session: &Owner, s: Site) -> bool {
        self.drag_owner.as_ref() == Some(session)
            && self
                .session
                .as_ref()
                .and_then(|sess| sess.shown_target(&self.view.numbers, s.0, s.1))
                == Some(s.2)
    }

    fn notify_drag(
        &mut self,
        source: &DragSource,
        s: Site,
        point: [f64; 4],
        event: EventKind,
    ) -> Result<(), String> {
        let owner = &source.mount.session;
        let present = if event == EventKind::Dragleave {
            self.still_shown(owner, s)
        } else {
            self.matches_site(owner, s)
        };
        let session = match present.then(|| self.session.as_ref()).flatten() {
            Some(session) if session.handler(s.2, event).is_some() => session,
            _ => return Ok(()),
        };
        let (kind, data) = source.item();
        let value = session
            .reader()
            .get(s.2)
            .and_then(|row| transfer::payload(&row.properties, kind, data, point, event));
        if let Some(value) = value {
            self.companion_event(s.0, event, Some(value))?;
        }
        Ok(())
    }

    /// The native hit supplies listeners from the innermost view outwards.
    /// A fresh enter precedes the first over even when the point is unchanged.
    pub fn preview_drag(
        &mut self,
        drag: &mut LocalDrag,
        path: &[(DropReceiver, [f64; 4])],
    ) -> Result<(), String> {
        let source = &drag.source;
        let eligible = self.active_drag(drag)
            && path
                .iter()
                .find(|(r, _)| r.declared())
                .is_some_and(|(r, _)| r.accepts(source) && self.live_accepts(r, source));
        let mut next = core::mem::take(&mut drag.scratch);
        next.clear();
        if eligible {
            for (site, point) in path {
                let m = &site.mount;
                if site.observes
                    && m.session == source.mount.session
                    && point.iter().all(|n| n.is_finite())
                    && self.matches_site(&m.session, m.site)
                    && (!site.declared() || site.accepts(source))
                {
                    next.push((m.site, *point));
                }
            }
        }
        for &(s, point) in &drag.previews {
            if !next.iter().any(|&(n, _)| n == s) {
                self.notify_drag(source, s, point, EventKind::Dragleave)?;
            }
        }
        for &(s, point) in next.iter().rev() {
            let before = drag.previews.iter().find(|&&(b, _)| b == s);
            if before.is_none() {
                self.notify_drag(source, s, point, EventKind::Dragenter)?;
            }
            if before.is_none_or(|&(_, p)| p != point) {
                self.notify_drag(source, s, point, EventKind::Dragover)?;
            }
        }
        drag.scratch = core::mem::replace(&mut drag.previews, next);
        Ok(())
    }

    pub fn end_drag(&mut self, mut drag: LocalDrag) -> Result<(), String> {
        self.preview_drag(&mut drag, &[])?;
        let s = &drag.source.mount;
        if self.still_shown(&s.session, s.site) {
            self.companion_event(s.site.0, EventKind::Dragend, None)?;
        }
        Ok(())
    }
}
