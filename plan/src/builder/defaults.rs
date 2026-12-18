use super::PlanBuilder;
use crate::generated::*;
use crate::value::Value;
use crate::Bytes;

impl PlanBuilder {
    /// A record type with named fields in order and optional literal defaults.
    pub fn record_with_defaults(
        &mut self,
        name: &str,
        fields: &[(&str, TypesId, Option<&Value>)],
    ) -> TypesId {
        let start = self.plan.fields.len() as u32;
        for (fname, ty, default) in fields {
            let name = self.str(fname);
            let default = default.map_or(Bytes::default(), |v| self.data(v));
            self.plan.fields.push(FieldsRow {
                name,
                ty: *ty,
                default,
            });
        }
        let name = self.str(name);
        self.push_type(TypesRow {
            kind: TypeKind::Record,
            elem: None,
            fields: FieldsRange {
                start,
                len: fields.len() as u32,
            },
            name,
        })
    }
}
