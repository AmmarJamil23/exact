use crate::{
    pool::Strings, FieldsId, FieldsRow, Plan, PlanError, SourceParamsRow, SourcesRow, TypesRow,
    Value,
};
use alloc::{vec, vec::Vec};

/// A plan's strings, checked type graph and source signatures in wire order.
#[derive(Debug, Clone, PartialEq)]
pub struct TypeSchema {
    /// Interned strings indexed by string id.
    pub strings: Strings,
    /// Types indexed by type id.
    pub types: Vec<TypesRow>,
    /// Record fields indexed by field id.
    pub fields: Vec<FieldsRow>,
    /// Source signatures indexed by source id.
    pub sources: Vec<SourcesRow>,
    /// Parameter types in each source's `params` range.
    pub source_params: Vec<SourceParamsRow>,
}

impl Plan {
    /// Encoded literal for an omitted field. An explicit null is a supplied value.
    pub fn default_for_field(&self, id: FieldsId) -> Option<&[u8]> {
        let index = self
            .field_defaults
            .binary_search_by_key(&id.0, |r| r.field.0)
            .ok()?;
        Some(self.bytes(self.field_defaults[index].value))
    }

    pub(crate) fn validate_field_defaults(&self) -> Result<(), PlanError> {
        let mut previous = None;
        for (i, row) in self.field_defaults.iter().enumerate() {
            if previous.is_some_and(|id| id >= row.field.0)
                || !Value::from_bytes(self.bytes(row.value)).is_ok_and(|v| {
                    let scalar = match &v {
                        Value::Option(Some(inner)) => inner.as_ref(),
                        other => other,
                    };
                    matches!(
                        scalar,
                        Value::Number(_) | Value::Bool(_) | Value::InlineStr(_) | Value::HeapStr(_)
                    ) && v.conforms(self, self.field(row.field).ty)
                })
            {
                return Err(PlanError::BadReference {
                    table: "field_defaults",
                    row: i as u32,
                    field: "value",
                });
            }
            previous = Some(row.field.0);
        }
        Ok(())
    }

    /// No type reaches itself through an element or a field.
    pub(crate) fn validate_acyclic_types(&self) -> Result<(), PlanError> {
        // When every edge points backwards, wire order already proves acyclicity.
        if self.types.iter().enumerate().all(|(i, row)| {
            row.elem.is_none_or(|ty| (ty.0 as usize) < i)
                && row
                    .fields
                    .iter()
                    .all(|id| (self.fields[id.0 as usize].ty.0 as usize) < i)
        }) {
            return Ok(());
        }
        // 0 unvisited, 1 on the path, 2 done; an explicit stack of (type, next edge).
        let mut state = vec![0u8; self.types.len()];
        let mut stack = Vec::with_capacity(self.types.len());
        for start in 0..self.types.len() {
            if state[start] != 0 {
                continue;
            }
            stack.push((start, 0usize));
            state[start] = 1;
            while let Some((ty, edge)) = stack.last_mut() {
                let row = &self.types[*ty];
                let edges = row.elem.map_or(0, |_| 1) + row.fields.len as usize;
                if *edge == edges {
                    state[*ty] = 2;
                    stack.pop();
                    continue;
                }
                let next = match (row.elem, *edge) {
                    (Some(elem), 0) => elem.0 as usize,
                    (elem, e) => {
                        let field = row.fields.start as usize + e - usize::from(elem.is_some());
                        self.fields[field].ty.0 as usize
                    }
                };
                *edge += 1;
                match state[next] {
                    0 => {
                        state[next] = 1;
                        stack.push((next, 0));
                    }
                    1 => return Err(PlanError::TypeCycle { ty: next as u32 }),
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{builder::PlanBuilder, Plan, PlanError, SourcesId, TypeKind};

    #[test]
    fn schema_and_full_decode_report_the_same_bad_source_references() {
        let mut b = PlanBuilder::new(1, 1);
        let ty = b.primitive(TypeKind::String);
        b.source("one", &[ty], ty);
        b.source("two", &[ty, ty], ty);
        b.source("none", &[], ty);
        let plan = b.finish().unwrap();
        let check = |table, row, field, damage: fn(&mut Plan)| {
            let mut bad = plan.clone();
            damage(&mut bad);
            let bytes = bad.encode();
            let expected = PlanError::BadReference { table, row, field };
            assert_eq!(Plan::decode(&bytes).unwrap_err(), expected);
            assert_eq!(Plan::decode_schema(&bytes).unwrap_err(), expected);
        };
        check("sources", 1, "name", |p| {
            p.sources[1].name.0 = p.strings.len() as u32
        });
        check("sources", 1, "ty", |p| p.sources[1].ty.0 = 1);
        check("sources", 1, "params", |p| {
            p.sources[1].params.len = u32::MAX
        });
        check("sources", 2, "params", |p| p.sources[2].params.start = 4);
        check("source_params", 2, "ty", |p| {
            p.source_params[2].ty.0 = u32::MAX
        });
        check("header", 0, "snapshot_refresh", |p| {
            p.snapshot_refresh = Some(SourcesId(3))
        });
    }
}
