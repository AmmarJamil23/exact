//! A session retains its system choice so an empty preference can restore it.
//! The committed root slots are the only authority for the current table.
use super::*;
use exact_core_data::host_facts::HostFacts;
use exact_plan::strings::format_tag;

pub(super) struct Device {
    system: String,
    regional: String,
    pub(super) overridden: bool,
}

impl Device {
    pub(super) fn launch(plan: &Plan, facts: &mut Option<HostFacts>) -> Option<Box<Self>> {
        plan.locale?;
        let language = facts.as_ref().map_or("", |f| f.locale.as_str());
        let system = plan.resolve_locale(language)?.to_owned();
        let facts = facts.get_or_insert_with(HostFacts::default);
        facts.resolved_locale.clone_from(&system);
        Some(Box::new(Self {
            system,
            regional: regional(facts).to_owned(),
            overridden: false,
        }))
    }

    pub(super) fn values(
        &self,
        plan: &Plan,
        table: &str,
    ) -> impl Iterator<Item = (SlotsId, Value)> {
        let locale = plan.locale.map(|id| (id, Value::str(table)));
        let format = plan
            .format
            .map(|id| (id, Value::str(&format_tag(table, &self.regional))));
        locale.into_iter().chain(format)
    }

    pub(super) fn initial(&self, plan: &Plan) -> BTreeMap<usize, Value> {
        self.values(plan, &self.system)
            .map(|(id, v)| (id.0 as usize, v))
            .collect()
    }

    pub(super) fn command(
        &self,
        plan: &Plan,
        args: &[Value],
        pc: usize,
        writes: &mut Vec<(SlotsId, Value)>,
    ) -> Result<bool, Trap> {
        let [arg] = args else {
            return Err(Trap::Malformed { pc });
        };
        let preference = arg.as_str().ok_or(Trap::TypeMismatch {
            pc,
            op: Opcode::Command,
        })?;
        let table = if preference.is_empty() {
            self.system.as_str()
        } else {
            plan.resolve_locale(preference)
                .ok_or(Trap::Malformed { pc })?
        };
        writes.extend(self.values(plan, table));
        Ok(!preference.is_empty())
    }
}

fn regional(facts: &HostFacts) -> &str {
    if facts.format_locale.is_empty() {
        &facts.locale
    } else {
        &facts.format_locale
    }
}

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    pub(super) fn place(&self, facts: &mut HostFacts) -> Option<Device> {
        let old = self.state.as_ref()?.locale.as_ref()?;
        let system = self.plan.resolve_locale(&facts.locale)?;
        let table = if old.overridden {
            self.slot(self.plan.locale?)?.as_str()?
        } else {
            system
        };
        table.clone_into(&mut facts.resolved_locale);
        let regional = regional(facts);
        (old.system != system || old.regional != regional).then(|| Device {
            system: system.to_owned(),
            regional: regional.to_owned(),
            overridden: old.overridden,
        })
    }
}

/// Refresh only the exactTime readers of the resolved table. The caller restores
/// the previous projection if any later part of this turn refuses.
pub(super) fn project(
    plan: &Plan,
    state: &mut State,
    writes: &[(SlotsId, Value)],
    demands: &mut BTreeMap<usize, Demand>,
) -> Option<String> {
    let slot = plan.locale?;
    let tag = writes
        .iter()
        .rev()
        .find(|(id, _)| *id == slot)?
        .1
        .as_str()?;
    let data = state.data.as_mut()?;
    if data.host_facts()?.resolved_locale == tag {
        return None;
    }
    for &i in data.host_fact_rows() {
        let row = &plan.resources[i];
        if plan.str(row.source) == "exactTime"
            && plan.field_index(row.ty, "resolvedLocale").is_some()
        {
            demands.insert(i, Demand::Refresh);
        }
    }
    data.replace_resolved_locale(tag.to_owned())
}

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    /// The resolved table and its baked script direction.
    pub fn locale(&self) -> Option<(&str, crate::Direction)> {
        let name = self.slot(self.plan.locale?)?.as_str()?;
        let row = self
            .plan
            .locales
            .iter()
            .find(|row| self.plan.str(row.name) == name)?;
        Some((
            name,
            if row.rtl {
                crate::Direction::Rtl
            } else {
                crate::Direction::Ltr
            },
        ))
    }
}
