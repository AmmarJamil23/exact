//! JSON and inline data build the same value. Both reserve child slots
//! before allocating, just as the VM's bounded value decoder does.

use super::*;
use exact_plan::bytecode::{MAX_STRING, MAX_VALUE_DEPTH, MAX_VALUE_NODES};

impl<'a> DataEval<'a> {
    pub(super) fn new(
        shapes: &'a Shapes,
        field_refinements: &'a FieldRefinements<'a>,
        display: &'a str,
        span: Span,
    ) -> Self {
        Self {
            shapes,
            field_refinements,
            display,
            span,
            remaining: (MAX_VALUE_NODES - 1, MAX_STRING),
            depth: 0,
        }
    }

    fn size_limit(&self, ptr: &str, span: Span) -> TypeError {
        at(self.display, ptr, span).error("data-too-large", format_args!("exceeds the expanded value limit ({MAX_VALUE_NODES} nodes or {MAX_STRING} bytes of text)"))
    }

    fn depth_limit(&self, ptr: &str, span: Span) -> TypeError {
        at(self.display, ptr, span).error(
            "data-too-deep",
            format_args!("exceeds the expanded depth limit ({MAX_VALUE_DEPTH})"),
        )
    }

    pub(super) fn slots(
        &mut self,
        n: usize,
        ptr: &str,
        span: Span,
    ) -> Result<Vec<Value>, TypeError> {
        self.remaining.0 = self
            .remaining
            .0
            .checked_sub(n as u64)
            .ok_or_else(|| self.size_limit(ptr, span))?;
        Ok(Vec::with_capacity(n))
    }

    pub(super) fn at(
        &mut self,
        ptr: &str,
        span: Span,
        make: impl FnOnce(&mut Self) -> Result<Value, TypeError>,
    ) -> Result<Value, TypeError> {
        if self.depth > MAX_VALUE_DEPTH {
            return Err(self.depth_limit(ptr, span));
        }
        self.depth += 1;
        let result = make(self);
        self.depth -= 1;
        result
    }

    pub(super) fn string(&mut self, text: &str, ptr: &str, span: Span) -> Result<Value, TypeError> {
        self.remaining.1 = self
            .remaining
            .1
            .checked_sub(text.len())
            .ok_or_else(|| self.size_limit(ptr, span))?;
        Ok(Value::str(text))
    }

    pub(super) fn decode(
        &mut self,
        bytes: &[u8],
        ptr: &str,
        span: Span,
    ) -> Result<Value, TypeError> {
        match Value::from_bytes_in_slot(bytes, self.depth, &mut self.remaining) {
            Ok(Some(value)) => Ok(value),
            Ok(None) => Err(self.size_limit(ptr, span)),
            Err(exact_plan::PlanError::ValueTooDeep) => Err(self.depth_limit(ptr, span)),
            Err(e) => Err(at(self.display, ptr, span)
                .error("data-invalid-value", format_args!("invalid bytes ({e:?})"))),
        }
    }

    /// Call after the shape and the authored keys have been checked.
    pub(super) fn record<T>(
        &mut self,
        shape: &str,
        by_key: BTreeMap<&str, &T>,
        ptr: &str,
        span: Span,
        read: impl Fn(&mut Self, &T, &Ty, &str) -> Result<Value, TypeError>,
    ) -> Result<Value, TypeError> {
        let fields = &self.shapes.map[shape];
        let mut out = self.slots(fields.len(), ptr, span)?;
        for (name, ty) in fields {
            let path = append_ptr(ptr, name);
            let value = match by_key.get(name.as_str()) {
                Some(input) => read(self, input, ty, &path)?,
                None if matches!(ty, Ty::Option(_)) => {
                    self.at(&path, span, |_| Ok(Value::Option(None)))?
                }
                None => {
                    return Err(at(self.display, &path, span).error(
                        "data-missing-field",
                        format_args!("missing required field `{name}` (`{ty}`) on `shape {shape}`"),
                    ));
                }
            };
            if let Some(r) = self.field_refinements.get(&(shape, name.as_str())) {
                check_refinement_value(&value, &r.kind, &path, self.display, span)?;
            }
            out.push(value);
        }
        Ok(Value::record(out))
    }

    pub(super) fn enum_record(
        &mut self,
        name: &str,
        tag: &str,
        active: Option<&BTreeMap<&str, &JsonVal>>,
        ptr: &str,
    ) -> Result<Value, TypeError> {
        let variants = &self.shapes.tagged_enums[name];
        let n = variants
            .iter()
            .fold(1usize, |n, (_, fs)| n.saturating_add(fs.len()));
        let mut slots = self.slots(n, ptr, self.span)?;
        slots.push(self.at(ptr, self.span, |this| this.string(tag, ptr, this.span))?);
        for (v, fs) in variants {
            let Some(keys) = active.filter(|_| tag == v) else {
                for (_, ty) in fs {
                    slots.push(self.zero(ty, ptr)?);
                }
                continue;
            };
            for (f, ty) in fs {
                let path = append_ptr(ptr, f);
                slots.push(match keys.get(f.as_str()) {
                    Some(input) => self.validate(input, ty, &path)?,
                    None if matches!(ty, Ty::Option(_)) => self.zero(ty, &path)?,
                    None => {
                        return Err(at(self.display, &path, self.span).error(
                            "data-missing-field",
                            format_args!("missing required field `{f}` (`{ty}`) on `{name}.{tag}`"),
                        ));
                    }
                });
            }
        }
        Ok(Value::record(slots))
    }

    /// Inactive enum variants keep their zero payload.
    fn zero(&mut self, ty: &Ty, ptr: &str) -> Result<Value, TypeError> {
        self.at(ptr, self.span, |this| {
            Ok(match ty {
                Ty::Number | Ty::Id(_, IdCarrier::Number) => Value::Number(0.0),
                Ty::Bool => Value::Bool(false),
                Ty::String | Ty::Id(_, IdCarrier::String) => this.string("", ptr, this.span)?,
                Ty::Enum(vals) => {
                    this.string(vals.first().map_or("", String::as_str), ptr, this.span)?
                }
                Ty::Unit | Ty::Action(_) | Ty::Unknown => Value::Unit,
                Ty::Option(_) => Value::Option(None),
                Ty::List(_) | Ty::BoundedList(_, _) => Value::list(Vec::new()),
                Ty::TaggedEnum(name) => {
                    let tag = this.shapes.tagged_enums[name]
                        .first()
                        .map_or("", |v| v.0.as_str());
                    this.enum_record(name, tag, None, ptr)?
                }
                Ty::Record(name) => {
                    let fields = &this.shapes.map[name];
                    let mut values = this.slots(fields.len(), ptr, this.span)?;
                    for (_, ty) in fields {
                        values.push(this.zero(ty, ptr)?);
                    }
                    Value::record(values)
                }
            })
        })
    }
}
