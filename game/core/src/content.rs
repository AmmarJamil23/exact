//! Content initialisers and a session's append-only source (LLP 1183.004 K19, K33).
use crate::data::{refusal::Fragment, Hasher, OrderedMap, Reader, Writer};
use crate::registry::{Registration, Resource, Schema};
use crate::resources::{AnyResource, Resources};
use crate::{Refused, Sim, Tick};
use std::{any::Any, cell::RefCell, collections::VecDeque, rc::Rc};

/// Bytes addressed by their digest, shared across a session's histories by cloning.
/// Adding content never changes the digests a caller chooses for a new history.
#[derive(Clone)]
pub struct Content(
    Rc<RefCell<OrderedMap<u64, Rc<[u8]>>>>,
    #[cfg(debug_assertions)] Rc<std::cell::Cell<u64>>,
    #[cfg(debug_assertions)] bool,
);
impl Default for Content {
    fn default() -> Self {
        Self(
            Rc::new(RefCell::new(OrderedMap::new())),
            #[cfg(debug_assertions)]
            Rc::default(),
            #[cfg(debug_assertions)]
            false,
        )
    }
}
fn hash(bytes: &[u8]) -> u64 {
    let mut h = Hasher::new();
    h.bytes(bytes);
    h.finish()
}
impl Content {
    /// Disables resolved-value sharing for the load's counted acceptance check.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn seed_duplicate_resolutions(&mut self) {
        self.2 = true;
    }
    /// Counts world resource constructions for this source's start/load checks.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn world_constructions(&self) -> u64 {
        self.1.get()
    }
    /// Adds bytes once and returns their hash. A resolver refuses malformed or noncanonical bytes.
    pub fn add(&self, bytes: impl Into<Rc<[u8]>>) -> u64 {
        let bytes = bytes.into();
        let digest = hash(&bytes);
        self.insert(digest, bytes);
        digest
    }
    /// Each digest and its bytes, in digest order.
    pub fn each(&self, mut f: impl FnMut(u64, &[u8])) {
        self.0
            .borrow()
            .iter()
            .for_each(|(digest, bytes)| f(*digest, bytes));
    }
    fn insert(&self, digest: u64, bytes: Rc<[u8]>) {
        let mut source = self.0.borrow_mut();
        if let Some(held) = source.get(&digest) {
            if held != &bytes {
                raise(collision(digest));
            }
        } else {
            source.insert(digest, bytes);
        }
    }
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn add_seeded(&self, digest: u64, bytes: Vec<u8>) {
        self.insert(digest, bytes.into());
    }
}

#[cfg(debug_assertions)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[doc(hidden)]
pub struct ContentWork {
    pub setups: u64,
    pub makers: u64,
    pub resolutions: u64,
    pub decoded: u64,
    pub hashed: u64,
    pub encoded: u64,
}
#[derive(Default)]
pub(crate) struct Work(#[cfg(debug_assertions)] pub std::cell::Cell<ContentWork>);
impl Work {
    #[cfg(debug_assertions)]
    pub fn count(&self, count: impl FnOnce(&mut ContentWork)) {
        let mut work = self.0.get();
        count(&mut work);
        self.0.set(work);
    }
}
pub(crate) type Initialised = Box<dyn FnOnce(&mut Sim)>;
#[derive(Clone)]
pub(crate) struct Resolved {
    pub slot: usize,
    pub digest: u64,
    pub value: Rc<dyn AnyResource>,
}
type Make =
    dyn Fn(&dyn Any, &Schema, &Work, Option<&Content>, Option<u64>) -> Result<Resolved, Fragment>;
#[derive(Clone)]
pub(crate) struct Initialiser {
    pub id: u64,
    pub supplied: bool,
    pub make: Rc<Make>,
}
type Initialise<T> = fn(&Schema, &dyn Any, Option<&Content>, &[T]) -> Result<Initialised, Fragment>;
type Load = fn(
    &Schema,
    &dyn Any,
    Option<&Content>,
    &[crate::save::Entry],
    &crate::input::Pending,
) -> Result<Initialised, Fragment>;
type Prepare = fn(
    Option<&Content>,
    &Schema,
    &Work,
    &crate::input::Pending,
    &[Resolved],
) -> Result<Rc<dyn Any>, Fragment>;
#[derive(Clone, Copy)]
pub(crate) struct ContentOps {
    pub init: Initialise<(u64, u64)>,
    pub digest: fn(&Resources, usize) -> u64,
    pub load: Load,
    pub edit: fn(&mut Sim, u64, u64, Tick) -> Result<(), Refused>,
    pub refuse_insert: fn(&'static str) -> !,
}
type CheckSource =
    fn(&Schema, Option<&Content>, &[(u64, u64)], &crate::input::Pending) -> Result<(), Fragment>;
#[derive(Clone, Copy)]
pub(crate) struct SuppliedOps {
    pub check: CheckSource,
    pub prepare: Prepare,
    pub source: fn(&dyn Any) -> &Content,
    pub queue: fn(&mut Sim, Tick, Resolved) -> Result<(), Refused>,
    pub admit: fn(&mut Option<Rc<dyn Any>>, &mut crate::World),
}
#[derive(Clone)]
struct Session {
    source: Content,
    queued: VecDeque<(Tick, Resolved)>,
}
fn session(value: &dyn Any) -> &Session {
    value.downcast_ref().expect("supplied session")
}
fn session_mut(value: &mut Option<Rc<dyn Any>>) -> &mut Session {
    let value = value.as_mut().expect("supplied session");
    if Rc::get_mut(value).is_none() {
        *value = Rc::new(session(&**value).clone());
    }
    Rc::get_mut(value).unwrap().downcast_mut().unwrap()
}
impl Session {
    fn queue(&mut self, at: Tick, value: Resolved) {
        let position = self.queued.partition_point(|(tick, _)| *tick <= at);
        self.queued.insert(position, (at, value));
    }
}
fn supplied_ops() -> SuppliedOps {
    SuppliedOps {
        check: check_source,
        prepare: |source, schema, work, pending, initial| {
            let mut session = Session {
                source: source.expect("initialisers checked the source").clone(),
                queued: VecDeque::new(),
            };
            let mut values = OrderedMap::new();
            for value in initial.iter().filter(|value| {
                schema
                    .registration
                    .initialisers
                    .iter()
                    .any(|init| init.supplied && init.id == schema.resources[value.slot].id)
            }) {
                values.insert(
                    (schema.resources[value.slot].id, value.digest),
                    value.clone(),
                );
            }
            for (tick, id, digest) in pending.content() {
                let key = (id, digest);
                let reuse = true;
                #[cfg(debug_assertions)]
                let reuse = reuse && !session.source.2;
                if !reuse || !values.contains_key(&key) {
                    values.insert(
                        key,
                        resolve_edit(schema, work, Some(&session.source), id, digest)?,
                    );
                }
                session
                    .queued
                    .push_back((tick, values.get(&key).unwrap().clone()));
            }
            Ok(Rc::new(session))
        },
        source: |value| &session(value).source,
        queue: |sim, at, resolved| {
            let enforce = true;
            #[cfg(debug_assertions)]
            let enforce = enforce
                && !sim
                    .world
                    .resources
                    .fault(crate::ContentFault::UnlimitedSource);
            if enforce {
                let schema = &sim.world.schema;
                let active = schema
                    .registration
                    .initialisers
                    .iter()
                    .filter(|i| i.supplied)
                    .map(|i| {
                        let slot = schema.resources.iter().position(|r| r.id == i.id).unwrap();
                        sim.world.resources.content_digest(slot)
                    });
                check_bytes(
                    sim.content_source(),
                    active
                        .chain(sim.input.pending.content().map(|(_, _, d)| d))
                        .chain([resolved.digest]),
                )
                .map_err(Refused::Content)?;
            }
            session_mut(&mut sim.content).queue(at, resolved);
            Ok(())
        },
        admit: |value, world| {
            if session(&**value.as_ref().unwrap())
                .queued
                .front()
                .is_none_or(|(at, _)| at.0 > world.tick)
            {
                return;
            }
            let session = session_mut(value);
            while session
                .queued
                .front()
                .is_some_and(|(at, _)| at.0 <= world.tick)
            {
                let (_, value) = session.queued.pop_front().unwrap();
                #[cfg(debug_assertions)]
                if world.resources.fault(crate::ContentFault::DecodeOnAdmit) {
                    resolve_edit(
                        &world.schema,
                        &world.resources.content_work,
                        Some(&session.source),
                        world.schema.resources[value.slot].id,
                        value.digest,
                    )
                    .unwrap();
                }
                world.resources.set_content(&value, world.store.mark());
            }
        },
    }
}

impl Registration {
    /// Computes immutable content from the sealed arguments before setup, or on load.
    /// Refuses an `A` other than the game's `Args` when the simulation is made.
    pub fn computed<R: Resource, A: 'static>(self, make: fn(&A) -> R) -> Self {
        self.initialiser::<R>(
            false,
            Rc::new(move |args, schema, work, _, _| {
                let args = args.downcast_ref::<A>().ok_or_else(|| {
                    wrong_args(R::ID, schema.name(R::ID).expect("registered content"))
                })?;
                #[cfg(debug_assertions)]
                work.count(|w| w.makers += 1);
                Ok(resolved::<R>(make(args), schema, work))
            }),
        )
    }
    /// Resolves decoded content against this build's registered lists and shapes.
    /// Refuses missing, malformed or noncanonical source bytes before calling `resolve`.
    pub fn supplied<R: Resource>(
        mut self,
        resolve: fn(R, &Registration) -> Result<R, Fragment>,
    ) -> Self {
        self.supplied_ops = Some(supplied_ops());
        self.initialiser::<R>(
            true,
            Rc::new(move |_, schema, work, source, digest| {
                let name = schema.name(R::ID).expect("registered content");
                let source = source.ok_or_else(|| source_required(R::ID, name))?;
                let digest = digest.ok_or_else(|| start_required(R::ID, name))?;
                let bytes = source
                    .0
                    .borrow()
                    .get(&digest)
                    .cloned()
                    .ok_or_else(|| missing(R::ID, name, digest))?;
                let mut r = Reader::new(&bytes);
                let value = R::decode(&mut r).map_err(|_| decode(R::ID, name, digest))?;
                r.finish().map_err(|_| decode(R::ID, name, digest))?;
                #[cfg(debug_assertions)]
                work.count(|w| {
                    w.decoded += bytes.len() as u64;
                    w.resolutions += 1;
                });
                let actual = value_digest(&value, work);
                if actual != digest {
                    return Err(canonical(R::ID, name, digest, actual));
                }
                let slot = schema
                    .resources
                    .iter()
                    .position(|r| r.id == R::ID)
                    .expect("registered content");
                let value = resolve(value, &schema.registration)?;
                let mut encoded = Writer::new();
                value.encode(&mut encoded);
                #[cfg(debug_assertions)]
                work.count(|w| w.encoded += encoded.as_bytes().len() as u64);
                #[cfg(debug_assertions)]
                let trust =
                    schema.registration.content_fault == Some(crate::ContentFault::TrustResolver);
                #[cfg(not(debug_assertions))]
                let trust = false;
                if !trust && encoded.as_bytes() != &*bytes {
                    return Err(canonical(R::ID, name, digest, hash(encoded.as_bytes())));
                }
                Ok(Resolved {
                    slot,
                    digest,
                    value: Rc::new(value),
                })
            }),
        )
    }
    fn initialiser<R: Resource>(mut self, supplied: bool, make: Rc<Make>) -> Self {
        self.content.push(R::ID);
        self.initialisers.push(Initialiser {
            id: R::ID,
            supplied,
            make,
        });
        self.content_ops = Some(ContentOps {
            init: |schema, args, source, starts| {
                initialise(schema, args, source, starts, &Default::default())
            },
            digest: Resources::content_digest,
            load: |schema, args, source, entries, pending| {
                let starts: Vec<_> = entries
                    .iter()
                    .filter_map(|e| e.digest.map(|d| (e.id, d)))
                    .collect();
                initialise(schema, args, source, &starts, pending)
            },
            edit: Sim::queue_content,
            refuse_insert: |name| raise(insertion(name)),
        });
        self
    }
    /// Breaks a content behaviour for the acceptance checks.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn content_seeded(mut self, fault: crate::ContentFault) -> Self {
        self.content_fault = Some(fault);
        if fault == crate::ContentFault::AdmitComputed {
            self.supplied_ops = Some(supplied_ops());
        }
        self
    }
}
fn value_digest<R: Resource>(value: &R, work: &Work) -> u64 {
    let mut bytes = Writer::new();
    value.encode(&mut bytes);
    #[cfg(debug_assertions)]
    work.count(|w| w.hashed += bytes.as_bytes().len() as u64);
    let _ = work;
    hash(bytes.as_bytes())
}
fn resolved<R: Resource>(value: R, schema: &Schema, work: &Work) -> Resolved {
    let digest = value_digest(&value, work);
    let slot = schema
        .resources
        .iter()
        .position(|r| r.id == R::ID)
        .expect("registered content");
    Resolved {
        slot,
        digest,
        value: Rc::new(value),
    }
}
fn check_source(
    schema: &Schema,
    source: Option<&Content>,
    starts: &[(u64, u64)],
    pending: &crate::input::Pending,
) -> Result<(), Fragment> {
    let active = starts
        .iter()
        .filter(|(id, _)| {
            schema
                .registration
                .initialisers
                .iter()
                .any(|i| i.id == *id && i.supplied)
        })
        .map(|(_, d)| *d);
    check_bytes(source, active.chain(pending.content().map(|(_, _, d)| d)))
}

fn check_bytes(
    source: Option<&Content>,
    digests: impl Iterator<Item = u64>,
) -> Result<(), Fragment> {
    // Active and pending supplied sources share the scene bundle ceiling. A
    // digest counts once even when several resources resolve its bytes.
    if let Some(source) = source {
        let mut seen = crate::data::OrderedSet::new();
        let mut bytes = 0usize;
        for digest in digests {
            if seen.insert(digest) {
                if let Some(value) = source.0.borrow().get(&digest) {
                    bytes = bytes.saturating_add(value.len());
                    if bytes > crate::data::CONTENT_BYTES {
                        return Err(content_limit());
                    }
                }
            }
        }
    }
    Ok(())
}

fn initialise(
    schema: &Schema,
    args: &dyn Any,
    source: Option<&Content>,
    starts: &[(u64, u64)],
    pending: &crate::input::Pending,
) -> Result<Initialised, Fragment> {
    if let Some(ops) = schema.registration.supplied_ops {
        (ops.check)(schema, source, starts, pending)?;
    }
    let work = Work::default();
    let values = schema
        .registration
        .initialisers
        .iter()
        .map(|init| {
            let digest = starts
                .iter()
                .find(|(id, _)| *id == init.id)
                .map(|(_, digest)| *digest);
            (init.make)(args, schema, &work, source, digest)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let content = match schema.registration.supplied_ops {
        Some(ops) => Some((ops.prepare)(source, schema, &work, pending, &values)?),
        None => {
            refuse_pending(schema, pending)?;
            None
        }
    };
    Ok(Box::new(move |sim| {
        for value in values {
            sim.world.resources.set_content(&value, crate::Revision(0));
        }
        sim.world.resources.content_work = work;
        sim.content = content;
    }))
}

pub(crate) fn refuse_pending(
    schema: &Schema,
    pending: &crate::input::Pending,
) -> Result<(), Fragment> {
    if let Some((_, id, _)) = pending.content().next() {
        let name = schema.name(id).unwrap_or("unknown");
        return Err(if schema.registration.content.contains(&id) {
            computed(id, name)
        } else {
            not_content(id, name)
        });
    }
    Ok(())
}

fn resolve_edit(
    schema: &Schema,
    work: &Work,
    source: Option<&Content>,
    id: u64,
    digest: u64,
) -> Result<Resolved, Fragment> {
    let init = schema
        .registration
        .initialisers
        .iter()
        .find(|i| i.id == id)
        .ok_or_else(|| not_content(id, schema.name(id).unwrap_or("unknown")))?;
    if !init.supplied {
        return Err(computed(id, schema.name(id).unwrap_or("unknown")));
    }
    (init.make)(&(), schema, work, source, Some(digest))
}
#[cfg(debug_assertions)]
pub(crate) fn observe_construction(schema: &Rc<Schema>, source: Option<&Content>) {
    *schema.registration.worlds.borrow_mut() = source.map(|s| s.1.clone());
    if schema.registration.content_fault == Some(crate::ContentFault::BuildBeforeResolve) {
        let store = exact_game_store::Store::new(schema.registration.page_rows, schema.kinds());
        drop(crate::World::new(schema.clone(), store, 0));
    }
}

impl Sim {
    /// The source of bytes by digest this world's supplied content resolves
    /// from, shared with it: none for a game that supplies none.
    pub fn content(&self) -> Option<Content> {
        self.content_source().cloned()
    }
    pub(crate) fn content_source(&self) -> Option<&Content> {
        self.content
            .as_ref()
            .map(|value| (self.world.schema.registration.supplied_ops.unwrap().source)(&**value))
    }
    #[cfg(debug_assertions)]
    pub(crate) fn content_digests(&self) -> Vec<(u64, u64)> {
        self.world
            .schema
            .content
            .iter()
            .map(|&slot| {
                (
                    self.world.schema.resources[slot].id,
                    self.world.resources.content_digest(slot),
                )
            })
            .collect()
    }
    pub(crate) fn resolve_content(&self, id: u64, digest: u64) -> Result<Resolved, Refused> {
        let schema = &self.world.schema;
        #[cfg(debug_assertions)]
        if self
            .world
            .resources
            .fault(crate::ContentFault::AdmitComputed)
        {
            let slot = schema.resources.iter().position(|r| r.id == id).unwrap();
            let bytes = self
                .content_source()
                .unwrap()
                .0
                .borrow()
                .get(&digest)
                .cloned()
                .unwrap();
            let value = (schema.resources[slot].decode)(&mut Reader::new(&bytes)).unwrap();
            return Ok(Resolved {
                slot,
                digest,
                value,
            });
        }
        if let Some(value) = self.content.as_ref().and_then(|s| {
            session(&**s)
                .queued
                .iter()
                .rev()
                .find(|(_, v)| v.digest == digest && schema.resources[v.slot].id == id)
        }) {
            return Ok(value.1.clone());
        }
        resolve_edit(
            schema,
            &self.world.resources.content_work,
            self.content_source(),
            id,
            digest,
        )
        .map_err(Refused::Content)
    }
    fn queue_content(&mut self, id: u64, digest: u64, at: Tick) -> Result<(), Refused> {
        let value = self.resolve_content(id, digest)?;
        (self.world.schema.registration.supplied_ops.unwrap().queue)(self, at, value)
    }
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn content_work(&self) -> ContentWork {
        self.world.resources.content_work.0.get()
    }
}
macro_rules! refusals {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $(pub(crate) fn $name($($arg: $ty),*) -> Fragment {
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            { Fragment::new(format!($message), $code, vec![$($arg.into()),*]) }
            #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
            { Fragment::delivery($code, vec![$($arg.into()),*]) }
        })*
    };
}
pub(crate) fn raise(error: Fragment) -> ! {
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    panic!("{error}");
    #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
    crate::data::refusal::raise_refusal(error.data)
}
refusals! {
    insertion(resource: &'static str) = "E0498": "the content resource `{resource}` is initialised by `computed` or `supplied`; remove its `insert_resource`";
    collision(digest: u64) = "E0499": "content digest {digest:#018x} already names other bytes; supply distinct canonical content";
    source_required(resource_id: u64, resource: &'static str) = "E0490": "content resource `{resource}` needs a source; use `Sim::new_with` or `Sim::load_with`";
    start_required(resource_id: u64, resource: &'static str) = "E0491": "content resource `{resource}` has no starting digest; supply its id and digest to `Sim::new_with`";
    missing(resource_id: u64, resource: &'static str, digest: u64) = "E0492": "content resource `{resource}` is missing digest {digest:#018x}; supply the content that wrote this";
    decode(resource_id: u64, resource: &'static str, digest: u64) = "E0493": "content resource `{resource}` at {digest:#018x} does not decode; supply the canonical bytes its registered type encodes";
    canonical(resource_id: u64, resource: &'static str, expected: u64, actual: u64) = "E0494": "content resource `{resource}` has canonical digest {actual:#018x}, not {expected:#018x}; supply canonical content bytes and preserve them in the resolver";
    computed(resource_id: u64, resource: &'static str) = "E0495": "content resource `{resource}` is computed from the arguments; change the arguments, or register it `supplied`";
    not_content(resource_id: u64, resource: &'static str) = "E0496": "resource `{resource}` is not content; write it in a tick";
    wrong_args(resource_id: u64, resource: &'static str) = "E0497": "content resource `{resource}` has a maker for another argument type; use the game's `Args` in `computed`";
    layout_conflict(name: &'static str, first: String, second: String) = "E0146": "two types named `{name}` have different layouts, at `{first}` and `{second}`; give one a `#[data(name = \"…\")]` of its own";
}

pub(crate) fn display(error: &Fragment, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    {
        std::fmt::Display::fmt(error, f)
    }
    #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
    {
        f.write_str(error.data.code)
    }
}

// A delivery panic carries a diagnostic code; returned errors retain their typed receipt.
macro_rules! delivery_debug {
    ($($ty:ty => $variant:ident),*) => {
        $(
            #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
            impl std::fmt::Debug for $ty {
                fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    let code = match self {
                        Self::$variant(error) => error.data.code,
                        _ => "E0003",
                    };
                    f.write_str(code)
                }
            }
        )*
    };
}
delivery_debug!(crate::SimError => InitialContent, crate::Refused => Content, crate::LoadError => Content);

fn content_limit() -> Fragment {
    let what =
        "at most 256 MiB of distinct active and pending content bytes; split content or reduce pending edits";
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    {
        Fragment::new(
            format!("offset 0 does not hold {what}"),
            "E0121",
            vec![0usize.into(), what.into()],
        )
    }
    #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
    {
        Fragment::delivery("E0121", vec![0usize.into(), what.into()])
    }
}
