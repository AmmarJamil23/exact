//! Accessible names in authored tests.
use super::{CoreEngine, DataPath, EventKind};
use exact_scene::{state, Authored, Role, Snapshot};

fn aria_hidden(scene: &Snapshot, node: u32) -> bool {
    std::iter::successors(Some(node), |&n| scene.parent(n))
        .filter_map(|n| scene.row::<Authored>(n))
        .any(|(role, _)| role.state & state::HIDDEN != 0)
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Read the scene's name even when a control is disabled or has no press action.
    pub fn control_name(&self, node: u32) -> Result<Option<String>, String> {
        let (session, producer) = self.read_scene()?;
        let scene = producer.snapshot();
        let control = scene.role(node).is_some_and(Role::control);
        if !control || scene.inert(node) || aria_hidden(scene, node) {
            return Ok(None);
        }
        let reader = session.reader();
        let shown = crate::wake::Shown::new(session.open_modals().unwrap_or(&[]));
        let id = reader.resolve(node);
        let mount = id.and_then(|id| self.shown_mount(&reader, &shown, id));
        Ok(mount.and_then(|_| scene.name(node)))
    }

    /// Reading order already excludes inert and covered controls. Keep disabled
    /// matches so ordinary press dispatch can refuse them.
    pub fn named_controls(&self, name: &str) -> Result<Vec<u32>, String> {
        let (session, producer) = self.read_scene()?;
        let scene = producer.snapshot();
        let reader = session.reader();
        let shown = crate::wake::Shown::new(session.open_modals().unwrap_or(&[]));
        let named = scene.reading_order().into_iter().filter_map(|node| {
            if name.is_empty() || scene.name(node)? != name || aria_hidden(scene, node) {
                return None;
            }
            let id = reader.resolve(node)?;
            let pressable = scene.item(node)?.node.flags & exact_scene::flag::PRESSABLE != 0
                || session.handler(id, EventKind::Press).is_some()
                || reader.get(id)?.properties.has_href();
            (pressable && self.shown_mount(&reader, &shown, id).is_some()).then_some(node)
        });
        Ok(named.collect())
    }
}
