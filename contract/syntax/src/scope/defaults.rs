use super::{Kind, Rewriter, R};
use crate::ast::VNextSyntax;

impl Rewriter<'_> {
    /// A field default keys on its shape's program-unique name and reads names in the shape's scope.
    pub(super) fn rescope_field_defaults(&mut self, vn: &mut VNextSyntax) -> R {
        for ((mut shape, field), mut expr) in std::mem::take(&mut vn.field_defaults) {
            if let Some(to) = self.scope.get(Kind::Call, &shape) {
                shape = to.to_owned();
            }
            self.expr(&mut expr)?;
            vn.field_defaults.insert((shape, field), expr);
        }
        Ok(())
    }
}
