//! The optional style reader owns selection decoding and its generic instantiations.
use exact_style_api::StyleRange;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

type TokenSides = Vec<Vec<(usize, Vec<StyleRange>)>>;
type TokenEntry = Result<(Vec<StyleRange>, TokenSides), String>;

fn take_map<K: std::str::FromStr + Ord, V>(
    obj: &mut Map<String, Value>,
    key: &str,
    f: impl Fn(Value) -> V,
) -> BTreeMap<K, V> {
    match obj.remove(key) {
        Some(Value::Object(m)) => m
            .into_iter()
            .filter_map(|(k, v)| Some((k.parse().ok()?, f(v))))
            .collect(),
        _ => BTreeMap::new(),
    }
}
fn parse_token(mut v: Value) -> TokenEntry {
    let err = || "invalid selected token".to_owned();
    let ranges = |o: &mut Map<String, Value>, k| {
        serde_json::from_value(o.remove(k).unwrap_or_default()).map_err(|e| e.to_string())
    };
    let o = v.as_object_mut().ok_or_else(err)?;
    let c = ranges(o, "candidates")?;
    let raw: Vec<Vec<Map<String, Value>>> =
        serde_json::from_value(o.remove("tuples").unwrap_or_default()).map_err(|_| err())?;
    let mut tuples = Vec::with_capacity(raw.len());
    for sides in raw {
        let mut row = Vec::with_capacity(sides.len());
        for mut s in sides {
            let w = s
                .remove("winner")
                .and_then(|v| v.as_u64())
                .ok_or_else(err)? as usize;
            row.push((w, ranges(&mut s, "links")?));
        }
        tuples.push(row);
    }
    Ok((c, tuples))
}

#[derive(Default)]
pub(super) struct Decoded {
    pub(super) omitted: super::omitted::Records,
    rows: BTreeMap<u64, Value>,
    tokens: BTreeMap<usize, TokenEntry>,
    program: Option<Result<exact_plan::Plan, String>>,
}

/// The optional selection decoder owns its payload beside the location-only table.
pub struct SelectionTable(
    contract::DevelopmentTable,
    #[cfg_attr(not(test), allow(dead_code))] pub(super) Value,
    pub(super) Decoded,
);
impl std::ops::Deref for SelectionTable {
    type Target = contract::DevelopmentTable;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl SelectionTable {
    /// Compiler selection programs, keyed by node and style row.
    pub fn selection(&self, key: u64) -> Option<&Value> {
        self.2.rows.get(&key)
    }
    /// Borrow pre-decoded token candidates, winner and alias links without JSON cloning.
    pub(super) fn token_selection_ref(
        &self,
        token: usize,
        tuple: usize,
        dark: bool,
    ) -> Result<Option<(&[StyleRange], usize, &[StyleRange])>, String> {
        let Some(entry) = self.2.tokens.get(&token) else {
            return Ok(None);
        };
        let (c, t) = entry.as_ref().map_err(Clone::clone)?;
        let side = t.get(tuple).and_then(|s| s.get(usize::from(dark)));
        Ok(side.map(|(w, l)| (c.as_slice(), *w, l.as_slice())))
    }
    /// Token candidates and selected alias chains for one tuple and colour scheme.
    pub fn token_selection(&self, token: usize, tuple: usize, dark: bool) -> Option<Value> {
        let (candidates, winner, links) = self.token_selection_ref(token, tuple, dark).ok()??;
        Some(serde_json::json!({"candidates": candidates, "winner": winner, "links": links}))
    }
    pub(super) fn selection_program_ref(&self) -> Result<Option<&exact_plan::Plan>, String> {
        self.2
            .program
            .as_ref()
            .map(|r| r.as_ref().map_err(Clone::clone))
            .transpose()
    }
    /// The separate development evaluator, never linked into a release app.
    pub fn selection_program(&self) -> Result<Option<exact_plan::Plan>, String> {
        self.selection_program_ref().map(|p| p.cloned())
    }
    /// State and resource paths read by a compiler selection, through derives.
    pub fn selection_reads(
        plan: &exact_plan::Plan,
        code: exact_plan::Code,
    ) -> Result<Vec<String>, String> {
        let (mut todo, mut seen, mut out) =
            (Vec::new(), std::collections::BTreeSet::new(), Vec::new());
        let mut current = Some(code);
        while let Some(code) = current {
            for i in exact_plan::bytecode::instructions(&plan.read_code_at(code).0) {
                let i = i.map_err(|e| format!("{e:?}"))?;
                let n = i.args[0] as usize;
                let name = {
                    use exact_plan::Opcode::*;
                    match i.op {
                        LoadSlot => plan.slots.get(n).map(|s| plan.str(s.name)),
                        LoadDerive if seen.insert(n) => {
                            todo.extend(plan.derives.get(n).map(|d| d.body));
                            Option::None
                        }
                        LoadResource | PendingResource | FailedResource | CurrentResource
                        | HasMoreResource | CappedResource | PendingMoreResource
                        | FailedMoreResource | FailureMoreResource | FailureResource => {
                            plan.resources.get(n).map(|r| plan.str(r.name))
                        }
                        PendingMutation | FailedMutation | FailureMutation => {
                            plan.mutations.get(n).map(|m| plan.str(m.name))
                        }
                        _ => Option::None,
                    }
                };
                out.extend(name.map(str::to_owned));
            }
            current = todo.pop();
        }
        out.sort();
        out.dedup();
        Ok(out)
    }
    /// Validate choices separately from the location-only catalogue reader.
    pub fn read(bytes: &[u8], plan: &[u8]) -> Result<SelectionTable, String> {
        use sha2::{Digest, Sha256};
        let invalid = "development sites: corrupt table; rebuild the development bundle";
        if bytes.get(..4) != Some(b"XST\x02") {
            let t = contract::SourceMap::read_development_table(bytes, plan)?;
            return Ok(SelectionTable(t, Value::Null, Decoded::default()));
        }
        let end = bytes
            .len()
            .checked_sub(32)
            .filter(|&n| n >= 40)
            .ok_or(invalid)?;
        if bytes[end..] != Sha256::digest(&bytes[..end])[..] {
            return Err(invalid.into());
        }
        let length = u32::from_le_bytes(bytes[36..40].try_into().map_err(|_| invalid)?) as usize;
        let (locations, payload) = bytes[40..end].split_at_checked(length).ok_or(invalid)?;
        let mut original = Vec::with_capacity(36 + locations.len() + 32);
        original.extend_from_slice(&bytes[..36]);
        original[3] = 1;
        original.extend_from_slice(locations);
        original.extend_from_slice(&Sha256::digest(&original));
        let locations = contract::SourceMap::read_development_table(&original, plan)?;
        let mut selections = serde_json::from_slice(payload).map_err(|_| invalid)?;
        let mut decoded = Decoded {
            omitted: super::omitted::decode(&mut selections)?,
            ..Default::default()
        };
        if let Some(obj) = selections.as_object_mut() {
            decoded.rows = take_map(obj, "rows", |v| v);
            decoded.tokens = take_map(obj, "tokens", parse_token);
            decoded.program = obj.remove("program").map(|raw| {
                let b: Vec<u8> = serde_json::from_value(raw).map_err(|e| e.to_string())?;
                exact_plan::Plan::decode(&b).map_err(|e| e.to_string())
            });
        }
        Ok(SelectionTable(locations, Value::Null, decoded))
    }
}
