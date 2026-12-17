//! Project committed border boxes into explicitly requested resource fields.
use super::*;
use exact_core::scene_delta::{ReaderProjection, StringProperty};
use exact_plan::{ResourcesRow, TypeKind, TypesId};

mod chain;
pub use chain::NativeBand;

pub(crate) type Project = fn(&Plan, &ResourcesRow, &Reading) -> Option<Value>;

#[derive(Default, Clone, PartialEq)]
pub(crate) struct Reading {
    chain: Option<alloc::rc::Rc<[NativeBand]>>,
    frame: Option<[f64; 4]>,
    safe: Option<[i32; 4]>,
    regions: Option<[[i32; 4]; 5]>,
    generation: u64,
}

fn record(
    plan: &Plan,
    ty: TypesId,
    mut field: impl FnMut(&str, TypesId) -> Option<Value>,
) -> Option<Value> {
    let row = plan.type_(ty);
    if row.kind != TypeKind::Record {
        return None;
    }
    let mut fields = Vec::new();
    for id in row.fields.iter() {
        let f = plan.field(id);
        let value = field(plan.str(f.name), f.ty)?;
        if !value.conforms(plan, f.ty) {
            return None;
        }
        fields.push(value);
    }
    Some(Value::record(fields))
}

fn optional(
    plan: &Plan,
    ty: TypesId,
    available: bool,
    read: impl FnOnce(TypesId) -> Option<Value>,
) -> Option<Value> {
    let row = plan.type_(ty);
    if row.kind != TypeKind::Option {
        return None;
    }
    let value = read(row.elem?)?;
    Some(if available {
        Value::some(value)
    } else {
        Value::NONE
    })
}

pub(crate) fn project(plan: &Plan, row: &ResourcesRow, reading: &Reading) -> Option<Value> {
    let ty = row.ty;
    if plan.str(row.source) == "exactNativeChain" {
        return chain::project(plan, ty, reading);
    }
    let available = reading.frame.is_some();
    let [x, y, width, height] = reading.frame.unwrap_or_default();
    record(plan, ty, |name, ty| match name {
        "available" => Some(Value::Bool(available)),
        "generation" => Some(Value::Number(reading.generation as f64)),
        "frame" | "size" => optional(plan, ty, available, |inner| {
            record(plan, inner, |axis, _| {
                Some(Value::Number(match axis {
                    "x" if name == "frame" => x,
                    "y" if name == "frame" => y,
                    "width" => width,
                    "height" => height,
                    _ => return None,
                }))
            })
        }),
        "observations" => optional(plan, ty, available, |inner| {
            record(plan, inner, |family, edges| {
                let band = match family {
                    "safeArea" => reading.safe,
                    "safeAreaCorners" => reading.regions.map(|r| r[0]),
                    "layoutMargins" => reading.regions.map(|r| r[1]),
                    "layoutMarginsCorners" => reading.regions.map(|r| r[2]),
                    "readableContent" => reading.regions.map(|r| r[3]),
                    "readableContentCorners" => reading.regions.map(|r| r[4]),
                    _ => return None,
                };
                optional(plan, edges, band.is_some(), |insets| {
                    let [top, right, bottom, left] = band.unwrap_or_default();
                    record(plan, insets, |edge, _| {
                        Some(Value::Number(
                            f64::from(match edge {
                                "top" => top,
                                "right" => right,
                                "bottom" => bottom,
                                "left" => left,
                                _ => return None,
                            }) / 64.,
                        ))
                    })
                })
            })
        }),
        _ => None,
    })
}

pub(crate) fn valid(plan: &Plan, row: &ResourcesRow, project: Option<Project>) -> bool {
    row.each.is_empty()
        && !row.keep
        && row.initial.len == 0
        && row.placeholder_value.len == 0
        && exact_core_data::host_facts::literal_target(plan, row).is_some_and(|s| !s.is_empty())
        && project
            .and_then(|f| f(plan, row, &Reading::default()))
            .is_some()
}

struct Entry {
    target: Option<SlotId>,
    reading: Reading,
    answer: Value,
}

pub(super) struct Samples {
    project: Project,
    safe: bool,
    chain: bool,
    document: Option<alloc::rc::Rc<[NativeBand]>>,
    entries: BTreeMap<usize, Entry>,
    generation: u64,
}

impl Samples {
    pub(super) fn new(plan: &Plan, project: Option<Project>) -> Result<Option<Box<Self>>, String> {
        let Some(project) = project else {
            return Ok(None);
        };
        let mut entries = BTreeMap::new();
        let mut safe = false;
        let mut chain = false;
        for (index, row) in plan.resources.iter().enumerate() {
            if matches!(plan.str(row.source), "exactGeometry" | "exactNativeChain") {
                chain |= plan.str(row.source) == "exactNativeChain";
                safe |= plan
                    .type_(row.ty)
                    .fields
                    .iter()
                    .any(|i| plan.str(plan.field(i).name) == "observations");
                let answer =
                    project(plan, row, &Reading::default()).ok_or("invalid geometry shape")?;
                entries.insert(
                    index,
                    Entry {
                        target: None,
                        reading: Reading::default(),
                        answer,
                    },
                );
            }
        }
        Ok((!entries.is_empty()).then(|| {
            Box::new(Self {
                project,
                entries,
                safe,
                chain,
                document: None,
                generation: 0,
            })
        }))
    }

    pub(super) fn answer(&self, index: usize) -> Option<Value> {
        self.entries.get(&index).map(|entry| entry.answer.clone())
    }
}

// Reuse mounted slots only while their generation and element id still match.
// Resolve all missing targets in one pass, including two shapes reading the same box.
fn targets<'a>(
    plan: &'a Plan,
    reader: &ReaderProjection,
    samples: &Samples,
) -> BTreeMap<&'a str, Option<SlotId>> {
    let mut ids = BTreeMap::new();
    let mut missing = 0;
    for (&index, entry) in &samples.entries {
        let name =
            exact_core_data::host_facts::literal_target(plan, &plan.resources[index]).unwrap();
        ids.entry(name).or_insert_with(|| {
            let slot = entry.target.filter(|id| {
                reader
                    .get(*id)
                    .and_then(|row| row.properties.string(StringProperty::Id))
                    .is_some_and(|text| text.with_str(|value| value == name))
            });
            missing += usize::from(slot.is_none());
            slot
        });
    }
    for index in 0..reader.len() {
        if missing == 0 {
            break;
        }
        let Some(row) = reader.node_at(index) else {
            continue;
        };
        if let Some(id) = row.properties.string(StringProperty::Id) {
            id.with_str(|name| {
                if let Some(slot @ None) = ids.get_mut(name) {
                    *slot = Some(row.id);
                    missing -= 1;
                }
            });
        }
    }
    ids
}

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    pub fn reads_geometry(&self) -> bool {
        DATA && self.state.as_ref().is_some_and(|s| s.geometry.is_some())
    }

    pub fn reads_native_chain(&self) -> bool {
        DATA && self
            .state
            .as_ref()
            .and_then(|s| s.geometry.as_ref())
            .is_some_and(|g| g.chain)
    }

    pub fn reads_safe_geometry(&self) -> bool {
        DATA && self
            .state
            .as_ref()
            .and_then(|s| s.geometry.as_ref())
            .is_some_and(|g| g.safe)
    }

    fn read_box(&self, slot: SlotId, document: Option<OwnerBlock>) -> Option<Reading> {
        let frame = self.owner_frame(slot, document)?;
        let [x, y, width, height] = frame.rect;
        let clip = |owner: OwnerBlock, band| {
            if frame.consumed {
                [0; 4]
            } else {
                owner.overlap_with(band, x, y, width, height)
            }
        };
        Some(Reading {
            chain: None,
            frame: Some(frame.rect.map(|v| v as f64 / 64.)),
            safe: frame.owner.map(|owner| clip(owner, owner.band)),
            regions: frame
                .owner
                .and_then(|owner| owner.regions.map(|bands| bands.map(|b| clip(owner, b)))),
            generation: 0,
        })
    }

    /// Settle geometry after the producing commit, before freezing the next scene.
    /// Changes to the generation alone never demand a new answer.
    pub fn prepare_geometry(
        &mut self,
        host: &mut exact_core::HostPublication,
        environment: impl FnOnce() -> (exact_core::layout_seam::LayoutEnv, Option<[NativeBand; 6]>),
    ) -> Result<(), String> {
        if !DATA || !host.dirty() || host.in_flight() || !self.reads_geometry() {
            return Ok(());
        }
        let (env, bands) = environment();
        let samples = self.state.as_mut().unwrap().geometry.as_mut().unwrap();
        let next = bands.as_ref().map(|b| b.as_slice());
        if samples.chain && samples.document.as_deref() != next {
            samples.document = next.map(Into::into);
        }
        let mut document =
            OwnerBlock::from_points(env.viewport[0], env.viewport[1], env.safe_area, true);
        if let Some(owner) = &mut document {
            owner.regions = env.regions.units();
        }
        for turn in 0..=8 {
            let state = self.state.as_ref().unwrap();
            let samples = state.geometry.as_ref().unwrap();
            let reader = self.reader();
            let ids = targets(&self.plan, &reader, samples);
            let generation = reader.epoch().max(samples.generation + 1);
            let mut updates = BTreeMap::new();
            for (&index, entry) in &samples.entries {
                let row = &self.plan.resources[index];
                let name = exact_core_data::host_facts::literal_target(&self.plan, row).unwrap();
                let target = ids[name];
                let mut reading = if self.plan.str(row.source) == "exactNativeChain" {
                    Reading {
                        chain: target
                            .and_then(|id| self.native_chain(id, samples.document.as_ref())),
                        ..Reading::default()
                    }
                } else {
                    target
                        .and_then(|id| self.read_box(id, document))
                        .unwrap_or_default()
                };
                reading.generation = entry.reading.generation;
                let project = |reading: &Reading| {
                    (samples.project)(&self.plan, row, reading).expect("admitted geometry")
                };
                if entry.target == target
                    && (reading == entry.reading || project(&reading) == entry.answer)
                {
                    continue;
                }
                reading.generation = generation;
                updates.insert(
                    index,
                    Entry {
                        target,
                        answer: project(&reading),
                        reading,
                    },
                );
            }
            if updates.is_empty() {
                break;
            }
            if turn == 8 {
                #[cfg(debug_assertions)]
                self.journal.push("geometry-feedback".into());
                break;
            }
            let demands = updates.keys().map(|&i| (i, Demand::Refresh)).collect();
            let install = |state: &mut State, updates: &mut BTreeMap<usize, Entry>| {
                let entries = &mut state.geometry.as_mut().unwrap().entries;
                for (i, entry) in updates {
                    core::mem::swap(entries.get_mut(i).unwrap(), entry);
                }
            };
            install(self.state.as_mut().unwrap(), &mut updates);
            if let Err(error) = self.settle(
                &Default::default(),
                |_, _| {
                    Ok(ActionIntents {
                        demands,
                        ..Default::default()
                    })
                },
                |_, _| Ok(()),
            ) {
                install(self.state.as_mut().unwrap(), &mut updates);
                return Err(format!("geometry commit refused: {error:?}"));
            }
            self.state
                .as_mut()
                .unwrap()
                .geometry
                .as_mut()
                .unwrap()
                .generation = generation;
        }
        Ok(())
    }
}
