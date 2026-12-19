use super::PlanBuilder;
use crate::generated::*;
use crate::value::Value;

impl PlanBuilder {
    /// A record type with named fields in order and optional literal defaults.
    pub fn record_with_defaults(
        &mut self,
        name: &str,
        fields: &[(&str, TypesId, Option<&Value>)],
    ) -> TypesId {
        self.record_fields(name, fields.iter().copied())
    }

    pub(super) fn record_fields<'a>(
        &mut self,
        name: &str,
        fields: impl ExactSizeIterator<Item = (&'a str, TypesId, Option<&'a Value>)>,
    ) -> TypesId {
        let len = fields.len() as u32;
        let start = self.plan.fields.len() as u32;
        for (fname, ty, default) in fields {
            let name = self.str(fname);
            if let Some(v) = default {
                let field = FieldsId(self.plan.fields.len() as u32);
                let value = self.data(v);
                self.plan
                    .field_defaults
                    .push(FieldDefaultsRow { field, value });
            }
            self.plan.fields.push(FieldsRow { name, ty });
        }
        let name = self.str(name);
        self.push_type(TypesRow {
            kind: TypeKind::Record,
            elem: None,
            fields: FieldsRange { start, len },
            name,
        })
    }
}
