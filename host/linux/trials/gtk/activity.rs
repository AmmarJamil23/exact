//! Session-owned activity windows for the GTK trial (LLP 1231.000 D30).
use crate::Answer;
use contract::snapshot::{self, Declaration};
use exact_core_engine::CoreEngine;
use exact_core_plan::{host_facts, vocab::NodeType};
use exact_engine_api::Verdict;
use exact_plan::{bytecode::Instruction, Opcode, Plan, SlotsId, StrId, TypeKind, TypesId, Value};
use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender};
use serde_json::json;
use std::time::Instant;
use std::{collections::BTreeMap, path::Path};

fn fact(kind: &str, id: &str, state: &str) -> serde_json::Value {
    json!({
        "id": id,
        "kind": kind,
        "state": state,
        "activityState": "active",
        "token": null
    })
}

fn facts(items: Vec<serde_json::Value>) -> String {
    json!({"activities": items, "frequentPushesEnabled": false}).to_string()
}

struct Local {
    name: String,
    plan: Plan,
    placement: Placement,
}

struct Placement {
    kind: String,
    title: String,
    plan: Plan,
    slot: SlotsId,
    state: TypesId,
    shape: String,
    index: usize,
    signatures: BTreeMap<String, String>,
}

fn load(root: &Path) -> Result<Local, String> {
    let manifest = contract::Manifest::read(root)?;
    let declarations = manifest.live_activities()?;
    let [item] = declarations.as_slice() else {
        return Err("the GTK trial requires one local activity kind".into());
    };
    if item.push || item.frequent {
        return Err("local activities cannot receive push updates".into());
    }
    let plan = contract::compile_path(&root.join("app.contract")).map_err(|e| format!("{e:?}"))?;
    let mut entries = snapshot::compile_entries(root, &manifest).map_err(|e| format!("{e:?}"))?;
    let entry = entries.remove(&item.kind).ok_or("missing activity plan")?;
    let Declaration::Activity(declared) = entry.declaration else {
        return Err("expected an activity entry".into());
    };
    let mut placement = Placement::new(declared, entry.plan)?;
    placement.admit(&plan)?;
    Ok(Local {
        name: manifest.name,
        plan,
        placement,
    })
}

fn fields(plan: &Plan, ty: TypesId) -> Result<Vec<(&str, TypeKind)>, String> {
    let row = plan.type_(ty);
    if row.kind != TypeKind::Record {
        return Err("expected a record".into());
    }
    row.fields
        .iter()
        .map(|id| {
            let f = plan.field(id);
            let field = plan.type_(f.ty);
            if !field.fields.is_empty()
                || !matches!(
                    field.kind,
                    TypeKind::String | TypeKind::Number | TypeKind::Bool
                )
            {
                return Err("activity records require scalar fields".into());
            }
            Ok((plan.str(f.name), field.kind))
        })
        .collect()
}

impl Placement {
    fn new(item: contract::Activity, plan: Plan) -> Result<Self, String> {
        let (id, row) = plan
            .slots
            .iter()
            .enumerate()
            .find(|(_, s)| s.owner.is_none() && plan.str(s.name) == snapshot::STATE_SLOT)
            .ok_or("missing activity state")?;
        let state = row.ty;
        let index = plan
            .activity_slots
            .iter()
            .position(|s| plan.str(s.name) == "lockScreen")
            .ok_or("missing desktop placement")?;
        let root = plan.activity_slots[index].root;
        for (index, node) in plan.nodes.iter().enumerate() {
            let mut ancestor = Some(exact_plan::NodesId(index as u32));
            while let Some(id) = ancestor {
                if id == root {
                    if !matches!(
                        NodeType::from_wire(node.node_type),
                        Some(NodeType::Text | NodeType::View)
                    ) || node.handlers.len != 0
                    {
                        return Err(
                            "the desktop placement supports passive text and time only".into()
                        );
                    }
                    break;
                }
                ancestor = plan.node(id).parent;
            }
        }
        let shape = snapshot::shape_digest(&plan);
        Ok(Self {
            title: item.title.unwrap_or_else(|| item.kind.clone()),
            kind: item.kind,
            plan,
            slot: SlotsId(id as u32),
            state,
            shape,
            index,
            signatures: BTreeMap::new(),
        })
    }

    fn admit(&mut self, p: &Plan) -> Result<(), String> {
        // A projection with an empty list would never visit the authored row type.
        let sample = host_facts::HostFacts {
            activities_linked: true,
            activities_json: Some(facts(vec![fact(&self.kind, "1", "{}")])),
            ..Default::default()
        };
        for r in &p.resources {
            if !matches!(
                p.str(r.source),
                "exactActivities" | "exactTime" | "exactViewport"
            ) || host_facts::project(p, r, &sample).is_none()
            {
                return Err(format!("unsupported activity resource {}", p.str(r.source)));
            }
        }
        if !p.modules.is_empty()
            || !p.fetches.is_empty()
            || !p.surfaces.is_empty()
            || exact_core_plan::any_command(p, |_, _| true)
        {
            return Err("a local activity trial does not provide other services".into());
        }
        let mut result = Ok(());
        p.each_code(&mut |code| {
            if result.is_ok() {
                result = self.check_sends(p, p.code(code));
            }
        });
        result?;
        if !self.signatures.contains_key("startActivity") {
            return Err("no local activity start".into());
        }
        Ok(())
    }

    fn check_sends(&mut self, p: &Plan, code: &[u8]) -> Result<(), String> {
        let mut recent = [None; 3];
        for ins in exact_plan::bytecode::instructions(code) {
            let op = ins.map_err(|_| "invalid activity instruction")?;
            if op.op == Opcode::Send {
                let [target, source, count] = op.args;
                let name = p.str(StrId(source as u32));
                let m = p
                    .mutations
                    .get(target as usize)
                    .ok_or("unknown activity result")?;
                if fields(p, m.ty)? != [("id", TypeKind::String)]
                    || m.then.is_some()
                    || m.mode == exact_plan::MutationMode::Queue
                {
                    return Err("expected an immediate activity id result".into());
                }
                let literal = |op: Option<Instruction>| {
                    op.filter(|i| i.op == Opcode::Str)
                        .map(|i| p.str(StrId(i.args[0] as u32)))
                };
                let descriptor = literal(recent[2]).ok_or("missing activity state descriptor")?;
                let types = descriptor
                    .split(',')
                    .map(|text| {
                        let i = text.parse::<u32>().map_err(|_| "invalid activity type")?;
                        p.types
                            .get(i as usize)
                            .map(|_| TypesId(i))
                            .ok_or("missing activity type")
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let string = |ty: TypesId| p.type_(ty).kind == TypeKind::String;
                if types.len() + 1 != count as usize
                    || types.len() < 2
                    || !string(types[0])
                    || fields(p, types[1])? != fields(&self.plan, self.state)?
                {
                    return Err("activity state does not match the declared placement".into());
                }
                match (name, types.len()) {
                    ("startActivity", 2)
                        if literal(recent[0]) == Some(self.kind.as_str())
                            && recent[1].is_some_and(|op| {
                                matches!(
                                    op.op,
                                    Opcode::LoadDerive | Opcode::LoadSlot | Opcode::LoadLocal
                                )
                            }) => {}
                    ("updateActivity", 2) => {}
                    ("endActivity", 3)
                        if string(types[2]) && literal(recent[1]) == Some("immediate") => {}
                    _ => return Err(format!("unsupported local activity send {name}")),
                }
                if self
                    .signatures
                    .insert(name.to_owned(), descriptor.to_owned())
                    .is_some_and(|old| old != descriptor)
                {
                    return Err("inconsistent activity signatures".into());
                }
            }
            recent.rotate_left(1);
            recent[2] = Some(op);
        }
        Ok(())
    }
}

struct Row {
    text: String,
    rect: crate::Rect,
}

struct Render {
    host: crate::Host,
    root: u32,
    origin: Instant,
}

impl Placement {
    fn render(
        &self,
        state: &Value,
        clock: Option<Box<super::wall::Clock>>,
    ) -> Result<Render, String> {
        if !state.conforms(&self.plan, self.state) {
            return Err("wrong activity state".into());
        }
        let origin = clock.as_ref().map_or_else(Instant::now, |c| c.origin);
        let mut host: crate::Host = crate::Host::start_measured(
            self.plan.clone(),
            (1, "/", |engine| {
                if let Some(c) = &clock {
                    c.boot(engine);
                }
            }),
            (),
            (),
            (380, 128),
            exact_linux_api::desktop_links(),
            Box::new(crate::font::Measurer),
        )?;
        if host.engine.apply_origin_writes(
            1,
            vec![(self.slot, state.clone())],
            Vec::new(),
            Vec::new,
        ) != exact_engine_api::Verdict::Accepted
        {
            return Err("activity state refused".into());
        }
        host.settle()?;
        host.frame()?;
        let scene = host.snapshot();
        let [wrapper] = scene.roots() else {
            return Err("expected one entry root".into());
        };
        let roots = &scene
            .item(*wrapper)
            .ok_or("missing activity wrapper")?
            .children;
        if roots.len() != self.plan.activity_slots.len() {
            return Err("missing activity placement".into());
        }
        let root = roots[self.index];
        host.lend_clock(Box::new(move || origin.elapsed().as_secs_f64() * 1000.))?;
        host.wall = clock;
        Ok(Render { host, root, origin })
    }
}

impl Render {
    fn deadline(&mut self, session: Instant) -> Option<f64> {
        let offset = self.origin.duration_since(session).as_secs_f64() * 1000.;
        super::backend::Backend::deadline(&mut self.host).map(|due| offset + due)
    }

    fn refresh(&mut self) -> Result<bool, String> {
        super::backend::Backend::wake(&mut self.host, self.origin.elapsed().as_secs_f64() * 1000.)?;
        if !self.host.stale() {
            return Ok(false);
        }
        self.host.frame()?;
        Ok(true)
    }

    fn rows(&self) -> Result<Vec<Row>, String> {
        let mut rows = Vec::new();
        let scene = self.host.snapshot();
        let mut invalid = false;
        self.host.stage_with(|id, kind, rect| {
            let mut node = id;
            while let Some(parent) = scene.parent(node) {
                if parent == self.root {
                    match kind {
                        exact_scene::Kind::Box => {}
                        exact_scene::Kind::Text => {
                            if let Some((_, text)) = scene.row::<exact_scene::Text>(id) {
                                rows.push(Row {
                                    text: text.clone(),
                                    rect,
                                });
                            } else {
                                invalid = true;
                            }
                        }
                        _ => invalid = true,
                    }
                    break;
                }
                node = parent;
            }
            false
        });
        if invalid || rows.is_empty() {
            return Err("expected a text activity placement".into());
        }
        Ok(rows)
    }
}

pub(super) enum Event {
    Drawn(String, u64),
    Closed(String),
}
enum Output {
    Show(String, u64, Vec<Row>),
    Close(String),
}
type Inbox = UnboundedReceiver<Output>;

struct Active {
    state: String,
    render: Render,
}

struct Pending {
    revision: u64,
    limit: f64,
    next: Option<Active>,
    answer: Answer,
}

pub(crate) struct Service {
    pub(super) origin: Instant,
    entry: Placement,
    output: UnboundedSender<Output>,
    active: BTreeMap<String, Active>,
    pending: BTreeMap<String, Pending>,
    revision: u64,
}

impl Service {
    fn new(entry: Placement, output: UnboundedSender<Output>) -> Self {
        Self {
            origin: Instant::now(),
            entry,
            output,
            active: BTreeMap::new(),
            pending: BTreeMap::new(),
            revision: 0,
        }
    }

    fn request(&mut self, name: &str, args: &[Value]) -> Result<(String, Option<Active>), String> {
        let (descriptor, values) = args.split_last().ok_or("missing activity arguments")?;
        let signature = self
            .entry
            .signatures
            .get(name)
            .ok_or("undeclared activity send")?;
        if descriptor.as_str() != Some(signature.as_str()) {
            return Err("unrecognized activity descriptor".into());
        }
        let [target, state, ..] = values else {
            return Err("missing activity state".into());
        };
        let target = target.as_str().ok_or("missing activity id")?;
        let id = match (name, values.len()) {
            ("startActivity", 2) if target == self.entry.kind => {
                if self.active.len()
                    + self
                        .pending
                        .keys()
                        .filter(|k| !self.active.contains_key(*k))
                        .count()
                    >= 64
                {
                    return Err("activity capacity reached".into());
                }
                let mut bytes = [0u8; 16];
                getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
                format!("{:032x}", u128::from_be_bytes(bytes))
            }
            ("updateActivity", 2) if self.active.contains_key(target) => target.to_owned(),
            ("endActivity", 3)
                if self.active.contains_key(target) && values[2].as_str() == Some("immediate") =>
            {
                target.to_owned()
            }
            _ => return Err("invalid or retired activity".into()),
        };
        let state_json = self.entry.encode(state)?;
        if name == "endActivity" {
            return Ok((id, None));
        }
        if self.pending.contains_key(&id) {
            return Err("activity is busy".into());
        }
        let clock = super::wall::Clock::new(&self.entry.plan)?;
        let render = self.entry.render(state, clock)?;
        Ok((
            id,
            Some(Active {
                state: state_json,
                render,
            }),
        ))
    }

    fn send(&mut self, cmd: Output) -> Result<(), String> {
        self.output
            .unbounded_send(cmd)
            .map_err(|_| "activity window service closed".into())
    }

    fn publish(&self, engine: &mut CoreEngine) -> Result<(), String> {
        let items = self
            .active
            .iter()
            .map(|(id, active)| fact(&self.entry.kind, id, &active.state))
            .collect::<Vec<_>>();
        let json = facts(items);
        if engine.set_activities(true, Some(&json)) != Verdict::Accepted {
            return Err("activity facts refused".into());
        }
        Ok(())
    }

    pub(super) fn event(&mut self, event: Event, engine: &mut CoreEngine) -> Result<(), String> {
        let (id, answer) = match event {
            Event::Drawn(id, revision) => {
                if self
                    .pending
                    .get(&id)
                    .is_none_or(|p| p.revision != revision || p.next.is_none())
                {
                    return Ok(());
                }
                let now = self.origin.elapsed().as_secs_f64() * 1000.;
                if now >= self.pending[&id].limit {
                    return self.advance(now);
                }
                let pending = self.pending.remove(&id).unwrap();
                self.active.insert(id.clone(), pending.next.unwrap());
                (id, Some(pending.answer))
            }
            Event::Closed(id) => {
                let pending = self.pending.remove(&id);
                if self.active.remove(&id).is_none() && pending.is_none() {
                    return Ok(());
                }
                if pending.as_ref().is_none_or(|p| p.next.is_some()) {
                    self.send(Output::Close(id.clone()))?;
                }
                let answer = pending.and_then(|p| {
                    if p.next.is_none() {
                        Some(p.answer)
                    } else {
                        p.answer.give(Err("activity dismissed".into()));
                        None
                    }
                });
                (id, answer)
            }
        };
        self.publish(engine)?;
        if let Some(answer) = answer {
            answer.give(Ok(Value::record(vec![Value::str(&id)])));
        }
        Ok(())
    }

    pub(super) fn deadline(&mut self) -> Option<f64> {
        let clocks = self
            .active
            .iter_mut()
            .filter(|(id, _)| !self.pending.contains_key(*id))
            .filter_map(|(_, a)| a.render.deadline(self.origin));
        self.pending
            .values()
            .map(|p| p.limit)
            .chain(clocks)
            .reduce(f64::min)
    }

    pub(super) fn advance(&mut self, now: f64) -> Result<(), String> {
        let expired = self
            .pending
            .iter()
            .filter(|(_, p)| now >= p.limit)
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for id in expired {
            let p = self.pending.remove(&id).unwrap();
            match self.active.get(&id) {
                Some(old) => self.send(Output::Show(id, 0, old.render.rows()?))?,
                None => self.send(Output::Close(id))?,
            }
            p.answer.give(Err("activity window timed out".into()));
        }
        for (id, active) in &mut self.active {
            if !self.pending.contains_key(id)
                && active
                    .render
                    .deadline(self.origin)
                    .is_some_and(|due| due <= now)
                && active.render.refresh()?
            {
                let rows = active.render.rows()?;
                self.output
                    .unbounded_send(Output::Show(id.clone(), 0, rows))
                    .map_err(|_| "closed activity display")?;
            }
        }
        Ok(())
    }
}

impl Placement {
    fn encode(&self, value: &Value) -> Result<String, String> {
        if !value.conforms(&self.plan, self.state) {
            return Err("wrong activity shape".into());
        }
        let Value::Record(items) = value else {
            return Err("missing activity record".into());
        };
        let mut object = serde_json::Map::new();
        for ((key, _), item) in fields(&self.plan, self.state)?
            .into_iter()
            .zip(items.iter())
        {
            let scalar = match item {
                Value::Number(n) => json!(n),
                Value::Bool(b) => json!(b),
                _ => json!(item.as_str().ok_or("invalid activity field")?),
            };
            object.insert(key.to_owned(), scalar);
        }
        let state = serde_json::Value::Object(object);
        snapshot::payload_bytes(&self.kind, &"0".repeat(64), &self.shape, &state)?;
        Ok(state.to_string())
    }
}

impl Service {
    pub(crate) fn call(&mut self, name: &str, args: &[Value], answer: Answer) {
        let (id, next) = match self.request(name, args) {
            Ok(result) => result,
            Err(reason) => return answer.give(Err(reason)),
        };
        self.revision += 1;
        let revision = self.revision;
        let output = match &next {
            Some(a) => match a.render.rows() {
                Ok(rows) => Output::Show(id.clone(), revision, rows),
                Err(reason) => return answer.give(Err(reason)),
            },
            None => Output::Close(id.clone()),
        };
        if let Err(reason) = self.send(output) {
            return answer.give(Err(reason));
        }
        let limit = self.origin.elapsed().as_secs_f64() * 1000. + 3000.;
        if let Some(old) = self.pending.insert(
            id,
            Pending {
                revision,
                next,
                answer,
                limit,
            },
        ) {
            old.answer.give(Err("activity ended".into()));
        }
    }
}

#[path = "activity_window.rs"]
mod display;
pub(super) use display::Display;

pub fn run(root: &Path) -> Result<(), String> {
    let Local {
        name,
        plan,
        placement,
    } = load(root)?;
    let (output, inbox) = futures_channel::mpsc::unbounded();
    let options = super::Options {
        activities: Some(Display::new(placement.title.clone(), inbox)),
        ..Default::default()
    };
    super::window(name, options, move |font, channels| {
        super::worker::work_session::<false, _>(
            plan,
            false,
            ((), ()),
            Default::default(),
            Default::default(),
            font,
            channels,
            Some(Box::new(Service::new(placement, output))),
        )
    })
}

#[cfg(test)]
#[path = "../../tests/desktop/activity.rs"]
mod tests;
