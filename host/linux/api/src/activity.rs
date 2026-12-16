//! Local activity programs and their Linux package section (LLP 1231.000 D30).
#[cfg(feature = "activity-queries")]
use super::live;
use super::{App, Payload, Provider};
use exact_core_plan::{host_facts, vocab::NodeType};
use exact_plan::{bytecode::Instruction, Opcode, Plan, SlotsId, StrId, TypeKind, TypesId, Value};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

pub const LIFETIME: &str = "Local activity windows close when the app session ends.";

pub fn report() -> serde_json::Value {
    json!({"lifetime":"session","presentation":"window","push":false})
}

pub struct Local {
    pub name: String,
    pub plan: Plan,
    pub placement: Placement,
}

#[derive(Clone, Debug)]
pub struct Placement {
    pub kind: String,
    pub title: String,
    pub plan: Plan,
    pub slot: SlotsId,
    pub state: TypesId,
    pub index: usize,
    pub signatures: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Description {
    kind: String,
    title: String,
    push: bool,
    frequent: bool,
    bytes: usize,
}

pub fn is_send(name: &str) -> bool {
    matches!(name, "startActivity" | "updateActivity" | "endActivity")
}

#[cfg(feature = "activity-compiler")]
pub fn requested(plan: &Plan) -> bool {
    let mut found = false;
    if !plan.mutations.is_empty() {
        plan.each_code(&mut |code| {
            found |= exact_plan::bytecode::instructions(plan.code(code))
                .flatten()
                .any(|i| i.op == Opcode::Send && is_send(plan.str(StrId(i.args[1] as u32))));
        });
    }
    found
}

#[cfg(feature = "activity-compiler")]
pub fn compile(root: &std::path::Path, owner: &Plan, dev: bool) -> Result<App, String> {
    compile_for(root, owner, dev, None)
}

#[cfg(feature = "activity-compiler")]
pub fn compile_for(
    root: &std::path::Path,
    owner: &Plan,
    dev: bool,
    package: Option<&str>,
) -> Result<App, String> {
    use contract::snapshot::{self, Declaration};
    let items = contract::Manifest::read(root)?.live_activities()?;
    if items.iter().any(|item| item.push || item.frequent) {
        return Err("Linux cannot set linked for an app with push activities. Use a local kind without push.".into());
    }
    let [item] = items.as_slice() else {
        return Err("declare one local activity kind in app.json for Linux".into());
    };
    if root.join("app.ts").exists() || root.join("app.ibc").exists() {
        return Err("Linux local activities cannot run an application worker".into());
    }
    let (manifest, entries) = snapshot::compile_entries_for_build(root, &item.kind, Some("linux"))
        .map_err(|errors| {
            errors
                .into_iter()
                .map(|e| e.remedy)
                .collect::<Vec<_>>()
                .join("\n")
        })?;
    if manifest.live_activities()? != items {
        return Err("activity declarations changed during compilation. Rebuild the app.".into());
    }
    let mut entries = entries.map_err(|e| contract::format_compile_errors(&e))?;
    let entry = entries.remove(&item.kind).ok_or("missing activity plan")?;
    let Declaration::Activity(declared) = entry.declaration else {
        return Err("expected an activity entry".into());
    };
    let title = declared.title.unwrap_or_else(|| declared.kind.clone());
    let placement = Placement::new(declared.kind, title, entry.plan, owner, package.is_some())?;
    let payload = bundle(placement, package.map(live::Receipt::new));
    super::describe_inner(root, owner, dev, Some(payload))
}

pub(super) fn encode(out: &mut Vec<u8>, entry: &Placement, owner: &Plan) -> Result<(), String> {
    let bytes = entry.plan.encode();
    serde_json::to_writer(
        &mut *out,
        &Description {
            kind: entry.kind.clone(),
            title: entry.title.clone(),
            push: false,
            frequent: false,
            bytes: bytes.len(),
        },
    )
    .map_err(|e| e.to_string())?;
    out.push(b'\n');
    out.extend(bytes);
    out.extend(owner.encode());
    Ok(())
}

#[cfg(feature = "activity-queries")]
fn bundle(entry: Placement, receipt: Option<live::Receipt>) -> Payload {
    match receipt {
        Some(r) => Payload::ActivityQueries(Box::new(entry), r),
        None => Payload::Activities(Box::new(entry)),
    }
}

pub(super) fn present(app: &App) -> bool {
    match app.payload {
        Some(Payload::Activities(_)) => true,
        #[cfg(feature = "activity-queries")]
        Some(Payload::ActivityQueries(..)) => true,
        _ => false,
    }
}

pub fn decode(bytes: &[u8]) -> Result<Local, String> {
    decode_package(bytes, None).map_err(remedy)
}

#[cfg(feature = "activity-queries")]
pub fn decode_queries(bytes: &[u8], file: &std::path::Path) -> Result<Local, String> {
    decode_package(bytes, Some(file)).map_err(remedy)
}

fn remedy(reason: String) -> String {
    format!("Rebuild the Linux activity package. {reason}")
}

fn decode_package(bytes: &[u8], file: Option<&std::path::Path>) -> Result<Local, String> {
    let (mut header, body) = super::unpack(bytes)?;
    let presenter = match file {
        #[cfg(feature = "activity-queries")]
        Some(_) => Provider::ActivityQueries,
        _ => Provider::Activities,
    };
    if header.protocol != presenter.protocol() || header.schema.is_some() {
        return Err("wrong Linux activity presenter".into());
    }
    #[cfg(feature = "activity-queries")]
    let (receipt, body) = match file {
        Some(path) => {
            let (r, body) = live::Receipt::read(body, path, presenter)?;
            (Some(r), body)
        }
        None => (None, body),
    };
    let split = body
        .iter()
        .position(|b| *b == b'\n')
        .ok_or("missing activity section")?;
    let description: Description =
        serde_json::from_slice(&body[..split]).map_err(|e| e.to_string())?;
    if description.push || description.frequent {
        return Err("the Linux activity presenter cannot receive push updates".into());
    }
    let (entry, owner) = body[split + 1..]
        .split_at_checked(description.bytes)
        .ok_or("truncated activity section")?;
    let plan = Plan::decode(owner).map_err(|_| "The app plan is unreadable.")?;
    let activity = Plan::decode_snapshot(entry, &description.kind)
        .map_err(|_| "The snapshot is unreadable or belongs to another activity kind.")?;
    let placement = Placement::new(
        description.kind,
        description.title,
        activity,
        &plan,
        file.is_some(),
    )?;
    #[cfg(feature = "activity-queries")]
    let payload = bundle(placement, receipt);
    #[cfg(not(feature = "activity-queries"))]
    let payload = Payload::Activities(Box::new(placement));
    header.app.payload = Some(payload);
    let mut app = super::validate_header::<false, true>(header, &plan)?;
    let placement = match app.payload.take() {
        Some(Payload::Activities(entry)) => entry,
        #[cfg(feature = "activity-queries")]
        Some(Payload::ActivityQueries(entry, _)) => entry,
        _ => return Err("missing activity placement".into()),
    };
    Ok(Local {
        name: app.name,
        plan,
        placement: *placement,
    })
}

pub fn fact(kind: &str, id: &str, state: &str) -> serde_json::Value {
    json!({
        "id": id,
        "kind": kind,
        "state": state,
        "activityState": "active",
        "token": null
    })
}

pub fn facts(items: Vec<serde_json::Value>) -> String {
    json!({"activities": items, "frequentPushesEnabled": false}).to_string()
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
    fn new(
        kind: String,
        title: String,
        plan: Plan,
        owner: &Plan,
        queries: bool,
    ) -> Result<Self, String> {
        if !exact_plan::entry_identifier(&kind)
            || title.trim().is_empty()
            || title.contains(['\0', '\n', '\r'])
            || plan.snapshot_entry != kind
            || plan.app_id != owner.app_id
            || !owner.snapshot_entry.is_empty()
            || !plan.resources.is_empty()
            || !plan.mutations.is_empty()
            || !plan.modules.is_empty()
            || !plan.fetches.is_empty()
            || !plan.surfaces.is_empty()
            || exact_core_plan::any_command(&plan, |_, _| true)
        {
            return Err("expected a local activity belonging to this app".into());
        }
        let (id, row) = plan
            .slots
            .iter()
            .enumerate()
            .find(|(_, s)| s.owner.is_none() && plan.str(s.name) == "snapshot_state")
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
        let mut entry = Self {
            title,
            kind,
            plan,
            slot: SlotsId(id as u32),
            state,
            index,
            signatures: BTreeMap::new(),
        };
        entry.admit(owner, queries)?;
        Ok(entry)
    }

    fn admit(&mut self, p: &Plan, queries: bool) -> Result<(), String> {
        #[cfg(feature = "activity-queries")]
        if queries {
            live::services(p, p.surfaces.is_empty(), false, true)?;
        }
        // A projection with an empty list would never visit the authored row type.
        let sample = host_facts::HostFacts {
            activities_linked: true,
            activities_json: Some(facts(vec![fact(&self.kind, "1", "{}")])),
            ..Default::default()
        };
        for r in &p.resources {
            let name = p.str(r.source);
            if queries && (!exact_plan::host_owned_source(name) || name == "exactDelivery") {
                continue;
            }
            if !matches!(name, "exactActivities" | "exactTime" | "exactViewport")
                || host_facts::project(p, r, &sample).is_none()
            {
                return Err(format!("unsupported activity resource {}", p.str(r.source)));
            }
        }
        if !p.modules.is_empty()
            || !p.fetches.is_empty()
            || !p.surfaces.is_empty()
            || exact_core_plan::any_command(p, |_, _| true)
        {
            return Err("Linux local activities cannot be combined with other services".into());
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

impl Placement {
    pub fn encode(&self, value: &Value) -> Result<String, String> {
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
                Value::Number(n) if n.is_finite() => json!(n),
                Value::Bool(b) => json!(b),
                _ => json!(item.as_str().ok_or("invalid activity field")?),
            };
            object.insert(key.to_owned(), scalar);
        }
        let state = serde_json::Value::Object(object);
        // The generation and shape digests each occupy 64 unescaped hex digits.
        let digest = "0".repeat(64);
        exact_plan_analysis::activity::payload_bytes(&self.kind, &digest, &digest, &state)?;
        Ok(state.to_string())
    }
}
