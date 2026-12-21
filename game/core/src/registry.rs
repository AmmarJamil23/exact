//! Lists and a game's registration (LLP 1183 D3): which components a game has, and
//! where each one's column is.

use crate::content::{ContentOps, Initialiser, SuppliedOps};
use crate::data::{Data, DecodeError, Reader, Shape, Writer};
use crate::engine::EngineKey;
use crate::outbox::CueKind;
use crate::resources::AnyResource;
use crate::world::World;
use exact_game_store::{Bundle, Class, Component, Fetch, Kind, ListId, Stored, Term};
use std::any::Any;
use std::fmt;
use std::marker::PhantomData;
use std::rc::Rc;

/// A saved component or a resource: in every save and every hash.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not saved state",
    note = "list it under `saved:` or `resources:` in its crate's `components!`"
)]
pub trait Saved: Component + Data + Clone {}

/// A cache a tick may read. It is in a checkpoint by reference, in no save and no
/// hash, and is rebuilt from what it reads ([`Rebuild`]).
pub trait Derived: Stored + Rebuild {}

/// Presentation the simulation cannot see (LLP 1183.000 F1). A look is written only
/// through `Present`, in `present`; its cause is saved.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a look",
    note = "`present` writes looks: list the type under `looks:` in its crate's `components!`",
    note = "saved state is changed in `tick`, through the world"
)]
pub trait Look: Component + Clone + PartialEq {
    /// When this value stops changing: the latest [`crate::Track::deadline`] of its
    /// tracks, which `components!` generates for a `tracks:` declaration. `None`
    /// for a plain `looks:` declaration, and when an end lies beyond the tick range.
    fn until(&self) -> Option<crate::Tick> {
        None
    }
}

/// A component a game writes: a saved one, or a derived one the game keeps.
///
/// A derived component may instead be engine-owned: a capability lists it under
/// `engine:` in its `components!` and registers that list with itself
/// ([`Registration::capability`]). A game reads it through `World` and `Read`, and
/// only that capability's key writes it, through [`crate::engine`]. The core's
/// `WorldPose` and `WorldMatrix` are engine-owned: a child's world pose is composed
/// from its parent's, so a game that wrote one would move a subtree the step does
/// not recompute. None of `insert`, `remove`, `get_mut`, `require_mut`, a `&mut`
/// term or a bundle compiles for one. Taking a parent's pose off before moving its
/// child, and writing over it:
///
/// ```compile_fail,E0277
/// use exact_game_core::*;
/// fn tick(w: &mut World, parent: Entity, child: Entity) {
///     w.remove::<WorldPose>(parent);
///     w.require_mut::<Transform>(child).0.translation.x += 1.0;
/// }
/// ```
///
/// ```
/// use exact_game_core::*;
/// fn tick(w: &mut World, parent: Entity, child: Entity) {
///     w.remove::<Transform>(parent);
///     w.require_mut::<Transform>(child).0.translation.x += 1.0;
/// }
/// ```
///
/// ```compile_fail,E0277
/// use exact_game_core::*;
/// fn tick(w: &mut World, parent: Entity) {
///     w.get_mut::<WorldPose>(parent).unwrap().0 = math::Pose::IDENTITY;
/// }
/// ```
///
/// ```
/// use exact_game_core::*;
/// fn tick(w: &mut World, parent: Entity) {
///     w.get_mut::<Transform>(parent).unwrap().0 = math::Pose::IDENTITY;
/// }
/// ```
///
/// ```compile_fail,E0277
/// use exact_game_core::*;
/// fn tick(w: &mut World, e: Entity) {
///     w.insert(e, WorldPose(math::Pose::IDENTITY));
/// }
/// ```
///
/// ```
/// use exact_game_core::*;
/// fn tick(w: &mut World, e: Entity) {
///     w.insert(e, Transform(math::Pose::IDENTITY));
/// }
/// ```
///
/// ```compile_fail,E0277
/// use exact_game_core::*;
/// fn tick(w: &mut World, e: Entity) {
///     w.require_mut::<WorldMatrix>(e).0[3][3] = 2.0;
/// }
/// ```
///
/// ```
/// use exact_game_core::*;
/// fn tick(w: &mut World, e: Entity) {
///     let _ = w.require::<WorldMatrix>(e).0[3][3];
/// }
/// ```
///
/// ```compile_fail,E0277
/// use exact_game_core::*;
/// fn tick(w: &mut World) {
///     w.query::<&mut WorldPose>().for_each(|mut p| p.0.translation.x = 0.0);
/// }
/// ```
///
/// ```
/// use exact_game_core::*;
/// fn tick(w: &mut World) {
///     w.query::<&mut Transform>().for_each(|mut t| t.0.translation.x = 0.0);
/// }
/// ```
///
/// ```compile_fail,E0277
/// use exact_game_core::*;
/// fn tick(w: &mut World) {
///     w.spawn((Transform(math::Pose::IDENTITY), WorldPose(math::Pose::IDENTITY)));
/// }
/// ```
///
/// ```
/// use exact_game_core::*;
/// fn tick(w: &mut World) {
///     w.spawn((Transform(math::Pose::IDENTITY),));
/// }
/// ```
///
/// A capability's own are refused alike, and the crate that declares one cannot
/// make it writable: `Writable` has a supertrait no other crate can name, which
/// the core implements for what `components!` declares under `saved:` or
/// `derived:`, and that declaration is made once.
///
/// ```compile_fail,E0277
/// use exact_game_core::*;
/// #[derive(Clone, Copy)]
/// struct Contact;
/// components! { engine: [Contact] }
/// impl Rebuild for Contact {
///     const READS: &'static [u64] = &[Transform::ID];
///     fn rebuild(_: &mut World, _: Cleared<'_>) {}
/// }
/// fn tick(w: &mut World, e: Entity) {
///     w.insert(e, Contact);
/// }
/// ```
///
/// ```compile_fail,E0277
/// use exact_game_core::*;
/// #[derive(Clone, Copy)]
/// struct Contact;
/// components! { engine: [Contact] }
/// impl Rebuild for Contact {
///     const READS: &'static [u64] = &[Transform::ID];
///     fn rebuild(_: &mut World, _: Cleared<'_>) {}
/// }
/// fn tick(w: &mut World, e: Entity) {
///     let _ = w.remove::<Contact>(e);
/// }
/// ```
///
/// ```compile_fail,E0277
/// use exact_game_core::*;
/// #[derive(Clone, Copy)]
/// struct Contact;
/// components! { engine: [Contact] }
/// impl Rebuild for Contact {
///     const READS: &'static [u64] = &[Transform::ID];
///     fn rebuild(_: &mut World, _: Cleared<'_>) {}
/// }
/// fn tick(w: &mut World, e: Entity) {
///     let _ = w.get_mut::<Contact>(e);
/// }
/// ```
///
/// ```compile_fail,E0277
/// use exact_game_core::*;
/// #[derive(Clone, Copy)]
/// struct Contact;
/// components! { engine: [Contact] }
/// impl Rebuild for Contact {
///     const READS: &'static [u64] = &[Transform::ID];
///     fn rebuild(_: &mut World, _: Cleared<'_>) {}
/// }
/// impl Writable for Contact {}
/// ```
///
/// ```
/// use exact_game_core::*;
/// #[derive(Clone, Copy)]
/// struct Contact;
/// components! { derived: [Contact] }
/// impl Rebuild for Contact {
///     const READS: &'static [u64] = &[Transform::ID];
///     fn rebuild(_: &mut World, _: Cleared<'_>) {}
/// }
/// fn tick(w: &mut World, e: Entity) {
///     w.insert(e, Contact);
///     let _ = w.get_mut::<Contact>(e);
///     let _ = w.remove::<Contact>(e);
/// }
/// fn kept<C: Writable>() {}
/// kept::<Contact>();
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` is derived by the engine, and only the step that owns it writes it",
    note = "read it with `get`, `require` or a `&{Self}` term, and write what it is derived from"
)]
pub trait Writable: Stored + seal::Sealed {}

mod seal {
    /// Implemented by the core alone ([`super::Writable`]).
    pub trait Sealed {}
}

/// Who writes a component: [`ByGame`] or [`ByEngine`], as `components!` declares
/// it. One declaration a type: a second conflicts with the first.
#[doc(hidden)]
pub trait WrittenBy: Stored {
    type Writer;
}

/// Who writes a column, as its list declares it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// The game: `saved:` and `derived:`.
    Game,
    /// The engine, through a capability's key: `engine_saved:` and `engine:`.
    Engine,
}

/// A component a game writes: saved, or derived and kept by the game.
#[doc(hidden)]
pub enum ByGame {}

/// A component the engine writes, through its capability's key alone.
#[doc(hidden)]
pub enum ByEngine {}

impl<C: WrittenBy<Writer = ByGame>> seal::Sealed for C {}
impl<C: WrittenBy<Writer = ByGame>> Writable for C {}

/// What a game spawns: one [`Writable`] component, or a tuple of them.
pub trait GameBundle: Bundle {}

impl GameBundle for () {}
impl<C: Writable> GameBundle for C {}

/// A query a game runs: terms `&C`, `Option<&C>`, and `&mut C` of a [`Writable`]
/// `C`, or a tuple of them.
pub trait GameQuery: Fetch {}

impl<C: Stored> GameQuery for &C {}
impl<C: Stored> GameQuery for Option<&C> {}
impl<C: Writable> GameQuery for &mut C {}

macro_rules! tuples {
    ($($T:ident),+) => {
        impl<$($T: Writable),+> GameBundle for ($($T,)+) {}
    };
    (query $($T:ident),+) => {
        impl<$($T: Term + GameQuery),+> GameQuery for ($($T,)+) {}
    };
}

tuples!(A);
tuples!(A, B);
tuples!(A, B, C);
tuples!(A, B, C, D);
tuples!(A, B, C, D, E);
tuples!(A, B, C, D, E, F);
tuples!(A, B, C, D, E, F, G);
tuples!(A, B, C, D, E, F, G, H);
tuples!(query A);
tuples!(query A, B);
tuples!(query A, B, C);
tuples!(query A, B, C, D);
tuples!(query A, B, C, D, E);
tuples!(query A, B, C, D, E, F);

/// One value a world holds, saved and hashed with it.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a resource",
    note = "list it under `resources:` in its crate's `components!`"
)]
pub trait Resource: Saved {}

/// A content-resource behaviour broken on purpose for its acceptance check.
#[cfg(debug_assertions)]
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentFault {
    BytesInSave,
    SkipDigest,
    Rehash,
    RebuildOnOpen,
    CurrentArgsOnLoad,
    SkipRestore,
    DecodeOnAdmit,
    ResolveOnRestore,
    AdmitComputed,
    TrustResolver,
    BuildBeforeResolve,
    UnlimitedSource,
}

/// What a derived component is computed from, and how.
///
/// A cache names the saved components it reads; one that names none is refused when
/// the game is registered (LLP 1183.003 T10).
#[diagnostic::on_unimplemented(
    message = "the derived component `{Self}` does not say what it is rebuilt from",
    note = "implement `Rebuild` for it: the ids of the saved components it reads, and \
            the function that computes every row of it from them"
)]
pub trait Rebuild {
    /// The ids of the saved components and resources this cache is computed from.
    const READS: &'static [u64];
    /// Computes every row from saved state. The column is empty when this is
    /// called, which only the simulation does ([`Cleared`]).
    fn rebuild(w: &mut World, cleared: Cleared<'_>);
}

/// The simulation's word that a derived column is empty: only it makes one, so
/// only it calls a rebuild (at a load, and [`crate::Sim::rebuild_derived`]). A tick
/// that called one would write an engine-owned column:
///
/// ```compile_fail,E0061
/// use exact_game_core::*;
/// fn tick(w: &mut World) {
///     <WorldPose as Rebuild>::rebuild(w);
/// }
/// ```
///
/// ```compile_fail,E0057
/// use exact_game_core::*;
/// fn tick(w: &mut World) {
///     let pose = list().columns.iter().find(|c| c.id == WorldPose::ID).unwrap();
///     (pose.rebuild.unwrap())(w);
/// }
/// ```
///
/// ```
/// use exact_game_core::*;
/// fn between_ticks(sim: &mut Sim) {
///     sim.rebuild_derived();
/// }
/// ```
pub struct Cleared<'a>(PhantomData<&'a ()>);

impl Cleared<'_> {
    pub(crate) fn new() -> Self {
        Cleared(PhantomData)
    }
}

/// A saved or derived component of a list.
pub struct ColumnEntry {
    pub id: u64,
    pub name: &'static str,
    /// The Rust type's name, which a scene writes (LLP 1183.004 K14). This and
    /// `about` are a tool's, and not in a delivery build.
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    pub short: &'static str,
    /// Who writes the column: a staged row is refused one the engine writes,
    /// in every build.
    pub writer: By,
    /// A saved component's defaults, units and capacities; none for a derived one.
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    pub about: Option<fn() -> crate::data::About>,
    pub class: Class,
    /// The column's kind, for pages of this many rows.
    pub kind: fn(usize) -> Kind,
    pub reads: &'static [u64],
    pub rebuild: Option<fn(&mut World, Cleared<'_>)>,
}

/// A look of a list.
pub struct LookEntry {
    pub id: u64,
    pub name: &'static str,
}

/// A resource of a list.
pub struct ResourceEntry {
    pub id: u64,
    pub name: &'static str,
    /// The Rust type's short name, for tools and excluded from delivery.
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    pub short: &'static str,
    /// Declared defaults, units and capacities, without constructing the resource.
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    pub about: fn() -> crate::data::About,
    pub shape: fn() -> Shape,
    pub decode: fn(&mut Reader) -> Result<Rc<dyn AnyResource>, DecodeError>,
}

impl ResourceEntry {
    pub const fn of<R: Resource>(
        name: &'static str,
        #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))] short: &'static str,
    ) -> Self {
        fn decode<R: Resource>(r: &mut Reader) -> Result<Rc<dyn AnyResource>, DecodeError> {
            Ok(Rc::new(R::decode(r)?))
        }
        ResourceEntry {
            id: R::ID,
            name,
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            short,
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            about: R::about,
            shape: R::shape,
            decode: decode::<R>,
        }
    }
}

/// One crate's components, as `components!` declares them.
pub struct List {
    pub id: ListId,
    pub name: &'static str,
    /// The module that declares it, as Rust writes it: `exact_game_collide`; a
    /// tool's, and not in a delivery build.
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    pub path: &'static str,
    pub columns: &'static [ColumnEntry],
    pub looks: &'static [LookEntry],
    pub resources: &'static [ResourceEntry],
    pub cues: &'static [CueKind],
    /// What keeps the look store's deadlines, for a list that declares `tracks:`
    /// ([`crate::Keep::DEADLINES`]): registering it keeps a session drawing until
    /// each track ends. A game that registers no such list links no keeper.
    pub deadlines: Option<&'static crate::Keep>,
}

/// What a checkpoint of a capability's state costs (LLP 1183.003 T4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cost {
    /// The state is in the world's pages: a checkpoint shares it.
    Pages,
    /// The state is held elsewhere: a checkpoint copies this many bytes.
    Bytes(u64),
}

/// State a world needs captured that may live outside its pages: a solver's bodies
/// and contacts. Every method is required; none has a default.
pub trait Capability: 'static {
    /// The name a refusal and a save use.
    fn name(&self) -> &'static str;
    /// The state as it is now, for a checkpoint or a fork.
    fn checkpoint(&self) -> Box<dyn Any>;
    /// Makes the state what a checkpoint of this capability holds.
    fn restore(&mut self, checkpoint: &dyn Any);
    /// Appends whatever the capability's future depends on.
    fn save(&self, w: &mut Writer);
    /// Reads what `save` wrote.
    fn load(&mut self, r: &mut Reader) -> Result<(), DecodeError>;
    /// What `checkpoint` costs now.
    fn checkpoint_cost(&self) -> Cost;
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

/// A game's lists in order, its tick rate and its capabilities.
/// Records with one data name and one layout are one wire record, including
/// distinct Rust types. Development registration refuses conflicting layouts;
/// give one type its own `#[data(name = "…")]`. Saving capabilities follows name order; running them
/// follows registration order.
#[derive(Clone)]
pub struct Registration {
    pub(crate) lists: Vec<&'static List>,
    pub(crate) hz: u32,
    pub(crate) page_rows: usize,
    pub(crate) pause: Option<&'static str>,
    pub(crate) content: Vec<u64>,
    pub(crate) paged: Vec<crate::paged::PagedOps>,
    pub(crate) content_ops: Option<ContentOps>,
    pub(crate) load_hook: Option<crate::save::LoadHook>,
    pub(crate) initialisers: Vec<Initialiser>,
    pub(crate) supplied_ops: Option<SuppliedOps>,
    #[cfg(all(test, debug_assertions))]
    pub(crate) load_work: Rc<crate::save::LoadWork>,
    #[cfg(debug_assertions)]
    pub(crate) content_fault: Option<ContentFault>,
    #[cfg(debug_assertions)]
    pub(crate) worlds: std::cell::RefCell<Option<std::rc::Rc<std::cell::Cell<u64>>>>,
    /// Each capability's maker, and the list it registered.
    pub(crate) capabilities: Vec<(Option<ListId>, Make, Option<Boundary>)>,
    /// What runs the boundary hooks: set only with the first hook, so a game
    /// that registers none links none of it.
    pub(crate) boundary: Option<fn(&mut crate::World)>,
    #[cfg(debug_assertions)]
    pub(crate) deadline_fault: Option<crate::DeadlineFault>,
    /// Seeded: every paged map is one record whatever its key and value.
    #[cfg(debug_assertions)]
    pub(crate) one_map_identity: bool,
}

/// Makes a capability, given the key it keeps.
type Make = fn(EngineKey) -> Box<dyn Capability>;

/// Brings a capability's own state up to the world at a boundary
/// ([`Registration::capability_with_boundary`]). It is handed its capability, as
/// made by that registration's maker, and the world, which it reads and cannot
/// write; while it runs the world holds no capability.
pub type Boundary = fn(&mut dyn Capability, &crate::World);

impl Default for Registration {
    fn default() -> Self {
        Self::new()
    }
}

impl Registration {
    /// The core's list alone, at 60 ticks a second, in pages of 512 rows. The
    /// core's list is first in every registration, at base zero.
    pub fn new() -> Self {
        Registration {
            lists: vec![crate::pose::list()],
            hz: 60,
            page_rows: 512,
            capabilities: Vec::new(),
            boundary: None,
            pause: None,
            content: Vec::new(),
            paged: Vec::new(),
            content_ops: None,
            load_hook: None,
            initialisers: Vec::new(),
            supplied_ops: None,
            #[cfg(all(test, debug_assertions))]
            load_work: Default::default(),
            #[cfg(debug_assertions)]
            content_fault: None,
            #[cfg(debug_assertions)]
            worlds: Default::default(),
            #[cfg(debug_assertions)]
            deadline_fault: None,
            #[cfg(debug_assertions)]
            one_map_identity: false,
        }
    }

    /// Seeded: every paged map is one record whatever its key and value, as each
    /// was before its identity held them.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn seed_one_map_identity(mut self) -> Self {
        self.one_map_identity = true;
        self
    }

    /// Adds a crate's list. Its base is the number of columns before it.
    pub fn list(mut self, list: &'static List) -> Self {
        self.lists.push(list);
        self
    }

    pub(crate) fn content_ops(&self) -> ContentOps {
        self.content_ops.expect("content ops missing")
    }

    /// The tick rate a resolver uses to validate supplied content.
    pub fn tick_rate(&self) -> u32 {
        self.hz
    }

    /// Supplied content ids in registration order, excluding computed resources.
    pub fn supplied_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.initialisers
            .iter()
            .filter(|i| i.supplied)
            .map(|i| i.id)
    }

    /// Sets the tick rate, in ticks a second.
    pub fn hz(mut self, hz: u32) -> Self {
        self.hz = hz;
        self
    }

    /// Sets the rows a page holds: 64 or 512.
    pub fn page_rows(mut self, rows: usize) -> Self {
        self.page_rows = rows;
        self
    }

    /// Adds a capability, made once for each world with the key it keeps
    /// ([`EngineKey`]), and the list of the components it writes, if any. That
    /// list is registered here and not with [`Registration::list`]; its components
    /// are written through the engine's door by this capability's key and no
    /// other.
    pub fn capability(mut self, list: Option<&'static List>, make: Make) -> Self {
        self.lists.extend(list);
        self.capabilities.push((list.map(|l| l.id), make, None));
        self
    }

    /// Registers a capability as [`Registration::capability`] does, with a hook
    /// the core calls at every boundary a save, a checkpoint or a fork can
    /// observe: after setup, after each tick and each [`crate::Sim::edit`], and
    /// after a load, a restore and a fork (a checkpoint opened). A capability
    /// whose next step owes what marks show, which a load does not keep, uses it
    /// to bring into its own saved state what it has not yet consumed; the hook
    /// writes nothing in the world, so registering one changes no save and no
    /// hash of a world whose capability saves nothing.
    pub fn capability_with_boundary(
        self,
        list: Option<&'static List>,
        make: Make,
        boundary: Boundary,
    ) -> Self {
        let mut registration = self.capability(list, make);
        registration.capabilities.last_mut().unwrap().2 = Some(boundary);
        registration.boundary = Some(crate::World::boundaries);
        registration
    }

    /// Names one boolean field of `Args` as its pause (LLP 1183.000 F8).
    pub fn pause(mut self, field: &'static str) -> Self {
        self.pause = Some(field);
        self
    }

    /// The lists, the core's first.
    pub fn lists(&self) -> &[&'static List] {
        &self.lists
    }

    /// The saved column of id `id`, and its shape in this build.
    pub fn saved_column(&self, id: u64) -> Option<(&'static ColumnEntry, Shape)> {
        let mut columns = self.lists.iter().flat_map(|l| l.columns);
        let c = columns.find(|c| c.id == id && c.class == Class::Saved)?;
        Some((c, (c.kind)(64).shape()?))
    }

    /// Reads `n` values of the saved column `id`, each in this build's layout,
    /// from exactly `bytes` with this build's typed reader, and appends their
    /// canonical encoding to `to`: a load's reader, run once over many rows, in
    /// one scratch store (LLP 1183.004 K32). Gives the bytes it read; `None`
    /// when no saved column has that id.
    #[track_caller]
    pub fn read_rows(
        &self,
        id: u64,
        n: u32,
        bytes: &[u8],
        to: &mut Writer,
    ) -> Option<Result<usize, DecodeError>> {
        let (entry, _) = self.saved_column(id)?;
        if n == 0 {
            return Some(match bytes.is_empty() {
                true => Ok(0),
                false => Err(DecodeError::Invalid {
                    at: 0,
                    what: "no row",
                }),
            });
        }
        let store = exact_game_store::Store::new(64, vec![(ListId(0), vec![(entry.kind)(64)])]);
        // `n` entities alive at generation zero; then one run of `n` rows.
        let run = [1u32, 0, n].map(u32::to_le_bytes).concat();
        let mut made = Writer::new();
        made.u32(n);
        made.raw(&run);
        (0..n).for_each(|_| made.u32(0));
        made.raw(&run);
        let rows = [&run[..], bytes].concat();
        Some((|| {
            let mut loaded = store.decode_allocator(&mut Reader::new(made.as_bytes()))?;
            let mut r = Reader::new(&rows);
            store.decode_column(&mut loaded, 0, &mut r)?;
            r.finish()?;
            let read = r.position() - run.len();
            let mut column = Writer::new();
            let opened = exact_game_store::Store::open(&loaded);
            opened.columns()[0].encode(&mut column, std::panic::Location::caller());
            to.raw(&column.as_bytes()[run.len()..]);
            Ok(read)
        })())
    }
}

/// Why a registration was refused.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(not(all(target_arch = "wasm32", not(debug_assertions))), derive(Debug))]
pub enum SimError {
    /// Registration or content initialization refused its declaration.
    InitialContent(crate::data::refusal::Fragment),
    /// Two registered items share an id, or two distinct data names map to one id.
    DuplicateId {
        name: &'static str,
        other: &'static str,
    },
    /// A list is registered twice.
    DuplicateList { name: &'static str },
    /// A derived component names nothing it reads.
    DerivedReadsNothing { name: &'static str },
    /// A derived component reads an id that is no saved component or resource here.
    DerivedReadsUnknown { name: &'static str, id: u64 },
    /// The tick rate is zero, or a page is not 64 or 512 rows.
    Shape { what: &'static str },
    /// The declared pause field is missing from `Args` or is not a `bool`.
    Pause {
        field: &'static str,
        why: &'static str,
    },
    /// Two capabilities have one name: the registration's `first` and `second`,
    /// counted from zero.
    DuplicateCapability {
        name: &'static str,
        first: usize,
        second: usize,
    },
    /// Content names no registered resource, or names one twice.
    Content { id: u64, why: &'static str },
}

impl fmt::Display for SimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InitialContent(e) => crate::content::display(e, f),
            Self::DuplicateId { name, other } => write!(
                f,
                "`{name}` and `{other}` have one id; give one a `#[data(name = \"…\")]` of its own"
            ),
            Self::DuplicateList { name } => write!(f, "the list `{name}` is registered twice"),
            Self::DerivedReadsNothing { name } => write!(
                f,
                "the derived component `{name}` names nothing it reads; list the saved \
                 components it is computed from in `Rebuild::READS`"
            ),
            Self::DerivedReadsUnknown { name, id } => write!(
                f,
                "the derived component `{name}` reads {id:#018x}, which is no saved component \
                 or resource of this game"
            ),
            Self::Shape { what } => write!(f, "the registration is refused: {what}"),
            Self::Pause { field, why } => write!(f, "pause field `{field}`: {why}"),
            Self::DuplicateCapability {
                name,
                first,
                second,
            } => write!(
                f,
                "capabilities {first} and {second} of the registration, counted from zero, are \
                 both named `{name}`; a save finds a capability's state by its name: give each \
                 a name of its own"
            ),
            Self::Content { id, why } => write!(
                f,
                "content resource {id:#018x} {why}; register its list once, then call `Registration::computed` or `supplied` once"
            ),
        }
    }
}

impl std::error::Error for SimError {}

/// A registration resolved: every column and resource at its slot, and the orders
/// a save and a hash walk them in.
pub(crate) struct Schema {
    pub registration: Registration,
    /// Columns by slot.
    pub columns: Vec<&'static ColumnEntry>,
    /// The slots of saved columns, by id.
    pub saved: Vec<usize>,
    /// Resources by slot, and each list's base among them.
    pub resources: Vec<&'static ResourceEntry>,
    pub resource_bases: Vec<(ListId, u32)>,
    /// The slots of resources, by id.
    pub resources_by_id: Vec<usize>,
    /// Capability slots in saved name order; execution keeps registration order.
    pub capabilities_by_name: Vec<usize>,
    /// Resource slots declared as content, by id.
    pub content: Vec<usize>,
    /// The list each capability registered, and the capability's name.
    pub owners: Vec<(ListId, &'static str)>,
    /// The keeper of the look store's deadlines that the first tracked list
    /// registered names, resolved once: none, or one.
    pub tracks: &'static [crate::Keep],
}

/// Who writes a list's components through the engine's door.
pub(crate) enum Owner {
    /// The core's list: the hierarchy's step.
    Core,
    /// The capability of this name.
    Capability(&'static str),
    /// No key: the list is a game's, or not registered.
    None,
}

impl Schema {
    pub fn new(registration: Registration) -> Result<Schema, SimError> {
        if let Some(hook) = &registration.load_hook {
            (hook.check)(&*hook.definition)?;
        }
        if registration.hz == 0 {
            return Err(SimError::Shape {
                what: "a tick rate is at least one tick a second",
            });
        }
        if ![64, 512].contains(&registration.page_rows) {
            return Err(SimError::Shape {
                what: "a page holds 64 or 512 rows",
            });
        }
        let (mut columns, mut resources, mut resource_bases) = (vec![], vec![], vec![]);
        let mut names: Vec<(u64, &'static str)> = Vec::new();
        // The keeper of the look store's deadlines: the first a list names.
        let mut tracks = None;
        for (i, list) in registration.lists.iter().enumerate() {
            if registration.lists[..i].iter().any(|l| l.id == list.id) {
                return Err(SimError::DuplicateList { name: list.name });
            }
            resource_bases.push((list.id, resources.len() as u32));
            for c in list.columns {
                columns.push(c);
                names.push((c.id, c.name));
            }
            for r in list.resources {
                resources.push(r);
                names.push((r.id, r.name));
            }
            for l in list.looks {
                names.push((l.id, l.name));
            }
            tracks = tracks.or(list.deadlines);
        }
        crate::data::shared_sort_by(&mut names, Ord::cmp);
        if let Some(pair) = names.windows(2).find(|pair| pair[0].0 == pair[1].0) {
            return Err(SimError::DuplicateId {
                name: pair[0].1,
                other: pair[1].1,
            });
        }
        for column in &columns {
            if column.class != Class::Derived {
                continue;
            }
            if column.reads.is_empty() {
                return Err(SimError::DerivedReadsNothing { name: column.name });
            }
            for &id in column.reads {
                let saved_col = columns
                    .iter()
                    .any(|c| c.id == id && c.class == Class::Saved);
                let saved_res = resources.iter().any(|r| r.id == id);
                if !saved_col && !saved_res {
                    return Err(SimError::DerivedReadsUnknown {
                        name: column.name,
                        id,
                    });
                }
            }
        }
        // A capability is made here once, to be asked its name.
        let mut named = Vec::new();
        let mut owners = Vec::new();
        for &(list, make, _) in &registration.capabilities {
            let name = make(EngineKey::of(list)).name();
            if let Some(first) = named.iter().position(|other| *other == name) {
                return Err(SimError::DuplicateCapability {
                    name,
                    first,
                    second: named.len(),
                });
            }
            named.push(name);
            if let Some(list) = list {
                owners.push((list, name));
            }
        }
        let mut capabilities_by_name: Vec<usize> = (0..named.len()).collect();
        crate::data::shared_sort_by(&mut capabilities_by_name, |a, b| named[*a].cmp(named[*b]));
        let mut saved = Vec::new();
        for (i, c) in columns.iter().enumerate() {
            if c.class == Class::Saved {
                saved.push(i);
            }
        }
        crate::data::shared_sort_by_key(&mut saved, |&i| columns[i].id);
        let mut resources_by_id: Vec<usize> = (0..resources.len()).collect();
        crate::data::shared_sort_by_key(&mut resources_by_id, |&i| resources[i].id);
        let mut content = registration
            .content
            .iter()
            .map(|id| {
                resources
                    .iter()
                    .position(|r| r.id == *id)
                    .ok_or(SimError::Content {
                        id: *id,
                        why: "is not registered",
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        crate::data::shared_sort_by_key(&mut content, |&i| resources[i].id);
        if let Some(pair) = content.windows(2).find(|pair| pair[0] == pair[1]) {
            return Err(SimError::Content {
                id: resources[pair[0]].id,
                why: "is declared twice",
            });
        }
        if let Some((_, _, _, check)) = registration.paged.first() {
            check(&registration)?;
        }
        let tracks = tracks.map_or(&[][..], std::slice::from_ref);
        Ok(Schema {
            tracks,
            registration,
            columns,
            saved,
            resources,
            resource_bases,
            resources_by_id,
            capabilities_by_name,
            content,
            owners,
        })
    }

    /// A name and layout denote one wire record, even for different Rust types.
    /// A layout conflict identifies both uses and suggests a distinct `#[data(name = "…")]`.
    pub(crate) fn check_layouts(&self, args: Shape) -> Result<(), SimError> {
        let mut roots = vec![("Args", args)];
        for &slot in &self.saved {
            if let Some(shape) = (self.columns[slot].kind)(self.registration.page_rows).shape() {
                roots.push((self.columns[slot].name, shape));
            }
        }
        let first_resource = roots.len();
        roots.extend(self.resources.iter().map(|r| (r.name, (r.shape)())));
        let shared = crate::paged::SHARED_IDS.as_slice();
        #[cfg(debug_assertions)]
        let shared = if self.registration.one_map_identity {
            &[]
        } else {
            shared
        };
        let shapes = roots.iter().map(|(_, shape)| shape);
        let Some((first, second)) = Shape::layout_conflict(shapes, shared) else {
            return Ok(());
        };
        let declared = |shape: &Shape| match shape {
            Shape::Record(r) => r.name,
            Shape::Enum(e) => e.name,
            _ => unreachable!(),
        };
        let (name, other) = (declared(second), declared(first));
        if name != other {
            return Err(SimError::DuplicateId { name, other });
        }
        let at = |node| {
            for (i, (root, shape)) in roots.iter().enumerate() {
                if let Some(mut path) = shape.path_to(node, root) {
                    // A registered name can itself look like a path from the arguments.
                    if i != 0 && (*root == "Args" || root.contains('.')) {
                        let kind = if i < first_resource {
                            "component"
                        } else {
                            "resource"
                        };
                        path.replace_range(..root.len(), &format!("{kind} {root:?}"));
                    }
                    return path;
                }
            }
            unreachable!("the conflicting shape came from one of these roots")
        };
        let refusal = crate::content::layout_conflict(name, at(first), at(second));
        Err(SimError::InitialContent(refusal))
    }

    /// Who writes a list's components through the engine's door.
    pub fn owner(&self, list: ListId) -> Owner {
        if list == self.registration.lists[0].id {
            return Owner::Core;
        }
        let owner = self.owners.iter().find(|(l, _)| *l == list);
        owner.map_or(Owner::None, |(_, name)| Owner::Capability(name))
    }

    /// The kinds of every list's columns, for a new store.
    pub fn kinds(&self) -> Vec<(ListId, Vec<Kind>)> {
        let rows = self.registration.page_rows;
        let kinds = |list: &&'static List| {
            (
                list.id,
                list.columns.iter().map(|c| (c.kind)(rows)).collect(),
            )
        };
        self.registration.lists.iter().map(kinds).collect()
    }

    /// Whether a cue kind is declared in a registered list.
    pub fn has_cue(&self, kind: CueKind) -> bool {
        self.registration
            .lists
            .iter()
            .any(|list| list.cues.iter().any(|c| c.id == kind.id))
    }

    /// The name of a component, a resource or a look, by id.
    pub fn name(&self, id: u64) -> Option<&'static str> {
        let lists = self.registration.lists.iter();
        let mut names = lists.flat_map(|list| {
            let columns = list.columns.iter().map(|c| (c.id, c.name));
            let resources = list.resources.iter().map(|r| (r.id, r.name));
            columns
                .chain(resources)
                .chain(list.looks.iter().map(|l| (l.id, l.name)))
        });
        names.find(|(known, _)| *known == id).map(|(_, name)| name)
    }
}

#[test]
fn seeded_distinct_names_with_one_id_report_both_names() {
    let schema = Schema::new(Registration::new()).unwrap();
    let Shape::Record(mut args) = crate::Transform::shape() else {
        panic!("expected a record")
    };
    args.name = "Other";
    args.fields.clear();
    assert_eq!(
        schema.check_layouts(Shape::Record(args)),
        Err(SimError::DuplicateId {
            name: "Transform",
            other: "Other"
        })
    );
}
