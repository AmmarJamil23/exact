//! Projection and diagnostics of a declared HTTP source.
use crate::json::Number;
use crate::parse::{Error as ParseError, Items, Members, Parser, Visit};
use crate::Shape;
use exact_plan::{FetchesRow, Plan, TypeKind, TypesId, Value};
use serde_json::Value as Json;
use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;

pub enum Error {
    Shape(String),
    Data(String, String),
    Unavailable(String),
}

const READ_SERDE_FLOAT: fn(&str) -> Option<f64> = |text| serde_json::from_str(text).ok();

enum Reason {
    Root,
    Field,
}

impl Visit for Reason {
    type Out = String;

    // HTTP failures use the same numeric range as the declared reply reader.
    const READ_FLOAT: fn(&str) -> Option<f64> = READ_SERDE_FLOAT;

    fn null(self) -> String {
        String::new()
    }
    fn bool(self, _: bool) -> String {
        String::new()
    }
    fn number(self, _: Number) -> String {
        String::new()
    }
    fn string(self, value: &str) -> String {
        match self {
            Self::Field => value.to_owned(),
            Self::Root => String::new(),
        }
    }
    fn array(self, items: &mut Items<'_, '_>) -> Result<String, ParseError> {
        items.skip_remaining(Self::READ_FLOAT)?;
        Ok(String::new())
    }
    fn object(self, members: &mut Members<'_, '_>) -> Result<String, ParseError> {
        if !matches!(self, Self::Root) {
            members.skip_remaining(Self::READ_FLOAT)?;
            return Ok(String::new());
        }
        let mut reason = String::new();
        while let Some(key) = members.key()? {
            if key == "reason" {
                reason = members.value(Self::Field)?;
            } else {
                members.skip_value(Self::READ_FLOAT)?;
            }
        }
        Ok(reason)
    }
}

/// A failed HTTP status keeps its diagnostic even when the body is malformed.
pub fn http_reason(body: &[u8]) -> String {
    let mut parser = Parser::new(body);
    let Ok(reason) = parser.value(Reason::Root) else {
        return String::new();
    };
    if parser.end().is_ok() {
        reason
    } else {
        String::new()
    }
}

enum Found {
    Value(Result<Value, String>),
    MissingType,
}

struct PlanTypeCheck<'a> {
    plan: &'a Plan,
    small: [(TypesId, usize, bool); 16],
    small_len: usize,
    spill: HashMap<TypesId, (usize, bool)>,
    visiting: [TypesId; crate::MAX_DEPTH + 1],
    visiting_len: usize,
}

impl<'a> PlanTypeCheck<'a> {
    fn check(plan: &'a Plan, ty: TypesId) -> Result<bool, String> {
        let mut checker = Self {
            plan,
            small: [(TypesId(0), 0, false); 16],
            small_len: 0,
            spill: HashMap::new(),
            visiting: [TypesId(0); crate::MAX_DEPTH + 1],
            visiting_len: 0,
        };
        Ok(checker.visit(ty, 0)?.1)
    }

    fn get(&self, ty: TypesId) -> Option<(usize, bool)> {
        if self.spill.is_empty() {
            self.small[..self.small_len]
                .iter()
                .find(|&&(id, _, _)| id == ty)
                .map(|&(_, d, u)| (d, u))
        } else {
            self.spill.get(&ty).copied()
        }
    }

    fn insert(&mut self, ty: TypesId, val: (usize, bool)) {
        if self.spill.is_empty() && self.small_len < self.small.len() {
            self.small[self.small_len] = (ty, val.0, val.1);
            self.small_len += 1;
        } else {
            if self.small_len > 0 {
                self.spill.reserve(self.small_len + 1);
                for &(id, d, u) in &self.small[..self.small_len] {
                    self.spill.insert(id, (d, u));
                }
                self.small_len = 0;
            }
            self.spill.insert(ty, val);
        }
    }

    fn visit(&mut self, ty: TypesId, depth: usize) -> Result<(usize, bool), String> {
        if depth > crate::MAX_DEPTH {
            return Err("a shape nests deeper than 64".into());
        }
        if let Some((sub_depth, unique)) = self.get(ty) {
            if depth + sub_depth > crate::MAX_DEPTH {
                return Err("a shape nests deeper than 64".into());
            }
            return Ok((sub_depth, unique));
        }
        if self.visiting[..self.visiting_len].contains(&ty) {
            return Err("a shape nests deeper than 64".into());
        }
        let row = self
            .plan
            .types
            .get(ty.0 as usize)
            .ok_or_else(|| format!("no type row {}", ty.0))?;
        self.visiting[self.visiting_len] = ty;
        self.visiting_len += 1;
        let built = match row.kind {
            TypeKind::Number | TypeKind::Bool | TypeKind::String | TypeKind::Unit => Ok((0, true)),
            TypeKind::Option | TypeKind::List => row
                .elem
                .ok_or_else(|| "an option or list without an element type".to_string())
                .and_then(|e| {
                    let (d, u) = self.visit(e, depth + 1)?;
                    Ok((d + 1, u))
                }),
            TypeKind::Record => {
                let start = row.fields.start as usize;
                let end = start + row.fields.len as usize;
                self.plan
                    .fields
                    .get(start..end)
                    .ok_or_else(|| "a record's fields run past the table".to_string())
                    .and_then(|rows| {
                        let mut max_child = 0usize;
                        let mut unique = true;
                        for (i, f) in rows.iter().enumerate() {
                            let (d, u) = self.visit(f.ty, depth + 1)?;
                            max_child = max_child.max(d + 1);
                            let name =
                                self.plan.strings.get(f.name.0 as usize).ok_or_else(|| {
                                    "a record's field name runs past the string table".to_string()
                                })?;
                            if unique
                                && rows[..i]
                                    .iter()
                                    .any(|other| self.plan.str(other.name) == name)
                            {
                                unique = false;
                            }
                            unique &= u;
                        }
                        Ok((max_child, unique))
                    })
            }
        };
        self.visiting_len -= 1;
        let res = built?;
        self.insert(ty, res);
        Ok(res)
    }
}

fn describe_plan_type(plan: &Plan, ty: TypesId) -> String {
    match plan.type_(ty).kind {
        TypeKind::Number => "a number".into(),
        TypeKind::Bool => "a bool".into(),
        TypeKind::String => "a string".into(),
        TypeKind::Unit => "null".into(),
        TypeKind::Option => format!(
            "null or {}",
            describe_plan_type(plan, plan.type_(ty).elem.unwrap())
        ),
        TypeKind::List => "an array".into(),
        TypeKind::Record => "an object".into(),
    }
}

#[derive(Clone, Copy)]
struct PlanProject<'a> {
    plan: &'a Plan,
    ty: TypesId,
}

impl<'a> PlanProject<'a> {
    fn unwrap_options(self) -> (TypesId, usize) {
        let mut ty = self.ty;
        let mut options = 0usize;
        while self.plan.type_(ty).kind == TypeKind::Option {
            ty = self.plan.type_(ty).elem.unwrap();
            options += 1;
        }
        (ty, options)
    }

    fn wrap_options(mut value: Value, options: usize) -> Value {
        for _ in 0..options {
            value = Value::Option(Some(Rc::new(value)));
        }
        value
    }

    fn mismatch(plan: &Plan, ty: TypesId, actual: &str) -> Result<Value, String> {
        Err(format!(
            "expected {}, got {actual}",
            describe_plan_type(plan, ty)
        ))
    }
}

impl Visit for PlanProject<'_> {
    type Out = Result<Value, String>;
    const READ_FLOAT: fn(&str) -> Option<f64> = READ_SERDE_FLOAT;

    fn null(self) -> Result<Value, String> {
        match self.plan.type_(self.ty).kind {
            TypeKind::Unit => Ok(Value::Unit),
            TypeKind::Option => Ok(Value::Option(None)),
            _ => Self::mismatch(self.plan, self.ty, "null"),
        }
    }

    fn bool(self, value: bool) -> Result<Value, String> {
        let (inner, opts) = self.unwrap_options();
        if self.plan.type_(inner).kind == TypeKind::Bool {
            Ok(Self::wrap_options(Value::Bool(value), opts))
        } else {
            Self::mismatch(self.plan, inner, "a bool")
        }
    }

    fn number(self, value: Number) -> Result<Value, String> {
        let (inner, opts) = self.unwrap_options();
        if self.plan.type_(inner).kind == TypeKind::Number {
            let n = match value {
                Number::PosInt(n) => n as f64,
                Number::NegInt(n) => n as f64,
                Number::Float(n) => n,
            };
            if !n.is_finite() {
                return Err("a non-finite number".into());
            }
            Ok(Self::wrap_options(Value::Number(n), opts))
        } else {
            Self::mismatch(self.plan, inner, "a number")
        }
    }

    fn string(self, value: &str) -> Result<Value, String> {
        let (inner, opts) = self.unwrap_options();
        if self.plan.type_(inner).kind == TypeKind::String {
            Ok(Self::wrap_options(Value::str(value), opts))
        } else {
            Self::mismatch(self.plan, inner, "a string")
        }
    }

    fn array(self, items: &mut Items<'_, '_>) -> Result<Result<Value, String>, ParseError> {
        let (inner, opts) = self.unwrap_options();
        let row = self.plan.type_(inner);
        if row.kind != TypeKind::List {
            items.skip_remaining(Self::READ_FLOAT)?;
            return Ok(Self::mismatch(self.plan, inner, "an array"));
        }
        let elem = row.elem.unwrap();
        let base = items.value_scratch_len();
        let mut error = None;
        while let Some(res) = items.next(PlanProject {
            plan: self.plan,
            ty: elem,
        })? {
            if error.is_none() {
                match res {
                    Ok(v) => items.push_value(v),
                    Err(e) => {
                        items.truncate_values(base);
                        error = Some(e);
                        items.skip_remaining(Self::READ_FLOAT)?;
                        break;
                    }
                }
            }
        }
        if let Some(e) = error {
            return Ok(Err(e));
        }
        let values = items.finish_value_items(base);
        Ok(Ok(Self::wrap_options(Value::List(values), opts)))
    }

    fn object(self, members: &mut Members<'_, '_>) -> Result<Result<Value, String>, ParseError> {
        let (inner, opts) = self.unwrap_options();
        let row = self.plan.type_(inner);
        if row.kind != TypeKind::Record {
            members.skip_remaining(Self::READ_FLOAT)?;
            return Ok(Self::mismatch(self.plan, inner, "an object"));
        }
        let range = row.fields;
        let fields = &self.plan.fields[range.start as usize..][..range.len as usize];
        let mut stack_slots: [Option<Result<Value, String>>; 16] = [const { None }; 16];
        let mut heap_slots = Vec::new();
        let slots: &mut [Option<Result<Value, String>>] = if fields.len() <= stack_slots.len() {
            &mut stack_slots[..fields.len()]
        } else {
            heap_slots.resize_with(fields.len(), || None);
            &mut heap_slots
        };
        let mut cursor = 0usize;
        while let Some(key) = members.key()? {
            let found = if fields
                .get(cursor)
                .is_some_and(|f| self.plan.str(f.name) == key)
            {
                Some(cursor)
            } else {
                fields.iter().position(|f| self.plan.str(f.name) == key)
            };
            match found {
                Some(i) => {
                    cursor = i + 1;
                    slots[i] = Some(members.value(PlanProject {
                        plan: self.plan,
                        ty: fields[i].ty,
                    })?);
                }
                None => members.skip_value(Self::READ_FLOAT)?,
            }
        }
        let base = members.value_scratch_len();
        for (slot, field) in slots.iter_mut().zip(fields) {
            let v = match slot.take() {
                Some(Ok(v)) => v,
                Some(Err(e)) => {
                    members.truncate_values(base);
                    return Ok(Err(format!("field `{}`: {e}", self.plan.str(field.name))));
                }
                None if self.plan.type_(field.ty).kind == TypeKind::Option => Value::Option(None),
                None => {
                    members.truncate_values(base);
                    return Ok(Err(format!(
                        "field `{}` is missing",
                        self.plan.str(field.name)
                    )));
                }
            };
            members.push_value(v);
        }
        let values = members.finish_value_items(base);
        Ok(Ok(Self::wrap_options(Value::Record(values), opts)))
    }
}

struct PointerStep<'a> {
    plan: &'a Plan,
    ty: Option<TypesId>,
    tokens: &'a [Cow<'a, str>],
}

impl Visit for PointerStep<'_> {
    type Out = Option<Found>;
    const READ_FLOAT: fn(&str) -> Option<f64> = READ_SERDE_FLOAT;

    fn null(self) -> Option<Found> {
        if !self.tokens.is_empty() {
            return None;
        }
        Some(match self.ty {
            Some(ty) => Found::Value(
                PlanProject {
                    plan: self.plan,
                    ty,
                }
                .null(),
            ),
            None => Found::MissingType,
        })
    }

    fn bool(self, value: bool) -> Option<Found> {
        if !self.tokens.is_empty() {
            return None;
        }
        Some(match self.ty {
            Some(ty) => Found::Value(
                PlanProject {
                    plan: self.plan,
                    ty,
                }
                .bool(value),
            ),
            None => Found::MissingType,
        })
    }

    fn number(self, value: Number) -> Option<Found> {
        if !self.tokens.is_empty() {
            return None;
        }
        Some(match self.ty {
            Some(ty) => Found::Value(
                PlanProject {
                    plan: self.plan,
                    ty,
                }
                .number(value),
            ),
            None => Found::MissingType,
        })
    }

    fn string(self, value: &str) -> Option<Found> {
        if !self.tokens.is_empty() {
            return None;
        }
        Some(match self.ty {
            Some(ty) => Found::Value(
                PlanProject {
                    plan: self.plan,
                    ty,
                }
                .string(value),
            ),
            None => Found::MissingType,
        })
    }

    fn array(self, items: &mut Items<'_, '_>) -> Result<Option<Found>, ParseError> {
        let Some((head, tail)) = self.tokens.split_first() else {
            return Ok(Some(match self.ty {
                Some(ty) => Found::Value(
                    PlanProject {
                        plan: self.plan,
                        ty,
                    }
                    .array(items)?,
                ),
                None => {
                    items.skip_remaining(Self::READ_FLOAT)?;
                    Found::MissingType
                }
            }));
        };
        let Some(want) = array_index(head) else {
            items.skip_remaining(Self::READ_FLOAT)?;
            return Ok(None);
        };
        let mut idx = 0usize;
        let mut found = None;
        loop {
            if idx == want {
                let Some(res) = items.next(PointerStep {
                    plan: self.plan,
                    ty: self.ty,
                    tokens: tail,
                })?
                else {
                    break;
                };
                found = res;
                items.skip_remaining(Self::READ_FLOAT)?;
                break;
            }
            if !items.skip_next(Self::READ_FLOAT)? {
                break;
            }
            idx += 1;
        }
        Ok(found)
    }

    fn object(self, members: &mut Members<'_, '_>) -> Result<Option<Found>, ParseError> {
        let Some((head, tail)) = self.tokens.split_first() else {
            return Ok(Some(match self.ty {
                Some(ty) => Found::Value(
                    PlanProject {
                        plan: self.plan,
                        ty,
                    }
                    .object(members)?,
                ),
                None => {
                    members.skip_remaining(Self::READ_FLOAT)?;
                    Found::MissingType
                }
            }));
        };
        let target = head.as_ref();
        let mut found = None;
        while let Some(key) = members.key()? {
            if key == target {
                found = members.value(PointerStep {
                    plan: self.plan,
                    ty: self.ty,
                    tokens: tail,
                })?;
            } else {
                members.skip_value(Self::READ_FLOAT)?;
            }
        }
        Ok(found)
    }
}

struct OptString;
impl Visit for OptString {
    type Out = Option<String>;
    const READ_FLOAT: fn(&str) -> Option<f64> = READ_SERDE_FLOAT;
    fn null(self) -> Option<String> {
        None
    }
    fn bool(self, _: bool) -> Option<String> {
        None
    }
    fn number(self, _: Number) -> Option<String> {
        None
    }
    fn string(self, value: &str) -> Option<String> {
        Some(value.to_owned())
    }
    fn array(self, items: &mut Items<'_, '_>) -> Result<Option<String>, ParseError> {
        items.skip_remaining(Self::READ_FLOAT)?;
        Ok(None)
    }
    fn object(self, members: &mut Members<'_, '_>) -> Result<Option<String>, ParseError> {
        members.skip_remaining(Self::READ_FLOAT)?;
        Ok(None)
    }
}

struct GqlExtensions;
impl Visit for GqlExtensions {
    type Out = Option<String>;
    const READ_FLOAT: fn(&str) -> Option<f64> = READ_SERDE_FLOAT;
    fn null(self) -> Option<String> {
        None
    }
    fn bool(self, _: bool) -> Option<String> {
        None
    }
    fn number(self, _: Number) -> Option<String> {
        None
    }
    fn string(self, _: &str) -> Option<String> {
        None
    }
    fn array(self, items: &mut Items<'_, '_>) -> Result<Option<String>, ParseError> {
        items.skip_remaining(Self::READ_FLOAT)?;
        Ok(None)
    }
    fn object(self, members: &mut Members<'_, '_>) -> Result<Option<String>, ParseError> {
        let mut code = None;
        while let Some(key) = members.key()? {
            if key == "code" {
                code = members.value(OptString)?;
            } else {
                members.skip_value(Self::READ_FLOAT)?;
            }
        }
        Ok(code)
    }
}

struct GqlFirstError;
impl Visit for GqlFirstError {
    type Out = (String, String);
    const READ_FLOAT: fn(&str) -> Option<f64> = READ_SERDE_FLOAT;
    fn null(self) -> (String, String) {
        ("the GraphQL operation failed".into(), String::new())
    }
    fn bool(self, _: bool) -> (String, String) {
        ("the GraphQL operation failed".into(), String::new())
    }
    fn number(self, _: Number) -> (String, String) {
        ("the GraphQL operation failed".into(), String::new())
    }
    fn string(self, _: &str) -> (String, String) {
        ("the GraphQL operation failed".into(), String::new())
    }
    fn array(self, items: &mut Items<'_, '_>) -> Result<(String, String), ParseError> {
        items.skip_remaining(Self::READ_FLOAT)?;
        Ok(("the GraphQL operation failed".into(), String::new()))
    }
    fn object(self, members: &mut Members<'_, '_>) -> Result<(String, String), ParseError> {
        let mut message = None;
        let mut code = None;
        while let Some(key) = members.key()? {
            if key == "message" {
                message = members.value(OptString)?;
            } else if key == "extensions" {
                code = members.value(GqlExtensions)?;
            } else {
                members.skip_value(Self::READ_FLOAT)?;
            }
        }
        Ok((
            message.unwrap_or_else(|| "the GraphQL operation failed".into()),
            code.unwrap_or_default(),
        ))
    }
}

struct GqlErrors;
impl Visit for GqlErrors {
    type Out = Option<(String, String)>;
    const READ_FLOAT: fn(&str) -> Option<f64> = READ_SERDE_FLOAT;
    fn null(self) -> Option<(String, String)> {
        None
    }
    fn bool(self, _: bool) -> Option<(String, String)> {
        None
    }
    fn number(self, _: Number) -> Option<(String, String)> {
        None
    }
    fn string(self, _: &str) -> Option<(String, String)> {
        None
    }
    fn array(self, items: &mut Items<'_, '_>) -> Result<Option<(String, String)>, ParseError> {
        let first = items.next(GqlFirstError)?;
        if first.is_some() {
            items.skip_remaining(Self::READ_FLOAT)?;
        }
        Ok(first)
    }
    fn object(self, members: &mut Members<'_, '_>) -> Result<Option<(String, String)>, ParseError> {
        members.skip_remaining(Self::READ_FLOAT)?;
        Ok(None)
    }
}

struct GqlRoot<'a> {
    plan: &'a Plan,
    ty: Option<TypesId>,
    tokens: Option<&'a [Cow<'a, str>]>,
}

impl Visit for GqlRoot<'_> {
    type Out = (Option<(String, String)>, Option<Found>);
    const READ_FLOAT: fn(&str) -> Option<f64> = READ_SERDE_FLOAT;
    fn null(self) -> Self::Out {
        (None, None)
    }
    fn bool(self, _: bool) -> Self::Out {
        (None, None)
    }
    fn number(self, _: Number) -> Self::Out {
        (None, None)
    }
    fn string(self, _: &str) -> Self::Out {
        (None, None)
    }
    fn array(self, items: &mut Items<'_, '_>) -> Result<Self::Out, ParseError> {
        items.skip_remaining(Self::READ_FLOAT)?;
        Ok((None, None))
    }
    fn object(self, members: &mut Members<'_, '_>) -> Result<Self::Out, ParseError> {
        let target = self
            .tokens
            .and_then(|t| t.split_first())
            .map(|(head, tail)| (head.as_ref(), tail));
        let mut gql_err = None;
        let mut found = None;
        while let Some(key) = members.key()? {
            if key == "errors" {
                gql_err = members.value(GqlErrors)?;
            } else if let Some((head, tail)) = target {
                if key == head {
                    found = members.value(PointerStep {
                        plan: self.plan,
                        ty: self.ty,
                        tokens: tail,
                    })?;
                } else {
                    members.skip_value(Self::READ_FLOAT)?;
                }
            } else {
                members.skip_value(Self::READ_FLOAT)?;
            }
        }
        Ok((gql_err, found))
    }
}

fn project_dom(plan: &Plan, row: &FetchesRow, ty: TypesId, body: &[u8]) -> Result<Value, Error> {
    let source = plan.str(plan.sources[row.source.0 as usize].name);
    let json: Json = serde_json::from_slice(body).map_err(|e| {
        Error::Data(
            format!("{source}: the reply is not JSON: {e}"),
            String::new(),
        )
    })?;
    if plan.str(row.body) == "graphql" {
        if let Some((message, code)) = graphql_error(&json) {
            return Err(Error::Data(format!("{source}: {message}"), code));
        }
    }
    let pointer = plan.str(row.pointer);
    let shaped = |why: String| Error::Shape(format!("{source}: {why}"));
    let at = self::pointer(&json, pointer)
        .ok_or_else(|| shaped(format!("the reply has nothing at `{pointer}`")))?;
    let shape = Shape::from_plan(plan, ty).map_err(Error::Unavailable)?;
    let value = crate::project_json(at, &shape).map_err(&shaped)?;
    if !value.conforms(plan, ty) {
        return Err(shaped(exact_plan::mismatch(plan, &value, ty)));
    }
    Ok(value)
}

pub fn project(plan: &Plan, row: &FetchesRow, ty: TypesId, body: &[u8]) -> Result<Value, Error> {
    let source = plan.str(plan.sources[row.source.0 as usize].name);
    let is_graphql = plan.str(row.body) == "graphql";
    let pointer = plan.str(row.pointer);
    let mut stack_tokens = [const { Cow::Borrowed("") }; 16];
    let mut heap_tokens = Vec::new();
    let tokens: Option<&[Cow<'_, str>]> = if pointer.is_empty() {
        Some(&[])
    } else if let Some(rest) = pointer.strip_prefix('/') {
        let count = rest.as_bytes().iter().filter(|&&b| b == b'/').count() + 1;
        if count <= stack_tokens.len() {
            for (slot, raw) in stack_tokens[..count].iter_mut().zip(rest.split('/')) {
                *slot = pointer_token(raw);
            }
            Some(&stack_tokens[..count])
        } else {
            heap_tokens.reserve(count);
            for raw in rest.split('/') {
                heap_tokens.push(pointer_token(raw));
            }
            Some(&heap_tokens)
        }
    } else {
        None
    };
    if is_graphql
        && tokens.is_some_and(|t| t.is_empty() || t.first().is_some_and(|s| s == "errors"))
    {
        return project_dom(plan, row, ty, body);
    }
    let (stream_ty, ty_err) = match PlanTypeCheck::check(plan, ty) {
        Ok(true) => (Some(ty), None),
        Ok(false) => return project_dom(plan, row, ty, body),
        Err(err) => (None, Some(err)),
    };
    let mut parser = Parser::new(body);
    let parsed = if is_graphql {
        parser.value(GqlRoot {
            plan,
            ty: stream_ty,
            tokens,
        })
    } else if let Some(tokens) = tokens {
        parser
            .value(PointerStep {
                plan,
                ty: stream_ty,
                tokens,
            })
            .map(|found| (None, found))
    } else {
        parser.skip_value(READ_SERDE_FLOAT).map(|()| (None, None))
    };
    let (gql_err, found) = match parsed.and_then(|res| parser.end().map(|()| res)) {
        Ok(res) => res,
        Err(e) => {
            let msg = serde_json::from_slice::<Json>(body)
                .err()
                .map_or_else(|| e.to_string(), |se| se.to_string());
            return Err(Error::Data(
                format!("{source}: the reply is not JSON: {msg}"),
                String::new(),
            ));
        }
    };
    if let Some((message, code)) = gql_err {
        return Err(Error::Data(format!("{source}: {message}"), code));
    }
    let shaped = |why: String| Error::Shape(format!("{source}: {why}"));
    let value = match found {
        None => return Err(shaped(format!("the reply has nothing at `{pointer}`"))),
        Some(Found::MissingType) => return Err(Error::Unavailable(ty_err.unwrap())),
        Some(Found::Value(res)) => res.map_err(&shaped)?,
    };
    if !value.conforms(plan, ty) {
        return Err(shaped(exact_plan::mismatch(plan, &value, ty)));
    }
    Ok(value)
}

/// The value at RFC 6901 JSON Pointer `pointer` in `json`.
pub fn pointer<'a>(json: &'a Json, pointer: &str) -> Option<&'a Json> {
    if pointer.is_empty() {
        return Some(json);
    }
    let mut at = json;
    for token in pointer.strip_prefix('/')?.split('/') {
        let token = pointer_token(token);
        let key = token.as_ref();
        at = match at {
            Json::Object(map) => map.get(key)?,
            Json::Array(items) => items.get(array_index(key)?)?,
            _ => return None,
        };
    }
    Some(at)
}

/// Decode one JSON Pointer token. A decoded tilde never starts another escape.
pub fn pointer_token(token: &str) -> std::borrow::Cow<'_, str> {
    let Some(first) = token.find('~') else {
        return token.into();
    };
    let mut out = String::with_capacity(token.len());
    out.push_str(&token[..first]);
    let mut chars = token[first..].chars().peekable();
    while let Some(c) = chars.next() {
        out.push(match c {
            '~' if chars.next_if_eq(&'1').is_some() => '/',
            '~' if chars.next_if_eq(&'0').is_some() => '~',
            c => c,
        });
    }
    out.into()
}

/// An RFC 6901 array-index token (§4): `0`, or ASCII decimal digits without a leading zero;
/// no sign. Every JSON Pointer reader of a declared source reads an index with it.
pub fn array_index(token: &str) -> Option<usize> {
    let bytes = token.as_bytes();
    match bytes {
        [] => None,
        [b'0'] => Some(0),
        [b'1'..=b'9', rest @ ..] => {
            let mut n = usize::from(bytes[0] - b'0');
            for &b in rest {
                let d = b.wrapping_sub(b'0');
                if d >= 10 {
                    return None;
                }
                n = n.checked_mul(10)?.checked_add(usize::from(d))?;
            }
            Some(n)
        }
        _ => None,
    }
}

/// A GraphQL reply's first error (GraphQL §7.1.2), as `(message, code)`:
/// its `message`, and its `extensions.code` when that is a string.
pub fn graphql_error(json: &Json) -> Option<(String, String)> {
    let first = json.get("errors")?.as_array()?.first()?;
    let message = (first.get("message").and_then(Json::as_str))
        .unwrap_or("the GraphQL operation failed")
        .to_string();
    let code = (first.pointer("/extensions/code").and_then(Json::as_str))
        .unwrap_or("")
        .to_string();
    Some((message, code))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A signed, empty, padded or non-ASCII token is no array index, and stays a legal
    /// member name.
    #[test]
    fn an_array_index_is_unsigned_ascii_digits_without_a_leading_zero() {
        let list: Json = serde_json::from_str(r#"["zero","one"]"#).unwrap();
        let object: Json = serde_json::from_str(r#"{"+1":"one","01":"two"}"#).unwrap();
        assert_eq!(pointer(&list, "/1"), Some(&Json::from("one")));
        assert_eq!(pointer(&list, "/0"), Some(&Json::from("zero")));
        for token in ["+1", "-1", "01", "１", "", " 1"] {
            assert_eq!(pointer(&list, &format!("/{token}")), None, "{token:?}");
            assert_eq!(array_index(token), None, "{token:?}");
        }
        assert_eq!(pointer(&object, "/+1"), Some(&Json::from("one")));
        assert_eq!(pointer(&object, "/01"), Some(&Json::from("two")));
    }

    #[test]
    fn http_reason_streaming_matches_dom_across_edge_cases() {
        let cases: &[(&[u8], &str)] = &[
            (br#"{"reason":"rate limited"}"#, "rate limited"),
            (
                br#"  { "code": 429, "reason": "line\n\"quoted\" \u00e9" }  "#,
                "line\n\"quoted\" \u{00e9}",
            ),
            (
                br#"{"nested":{"reason":"ignore"},"other":[1,{"reason":"no"}]}"#,
                "",
            ),
            (br#"{"reason":"first","reason":"second"}"#, "second"),
            (br#"{"reason":"first","reason":42}"#, ""),
            (br#"{"reason":"ok","v":1.7976931348623157e308}"#, "ok"),
            (br#"{"reason":"overflow","v":1.7976931348623158e308}"#, ""),
            (br#"{"reason":null}"#, ""),
            (br#"[{"reason":"in array"}]"#, ""),
            (br#"{"reason":"trailing"} extra"#, ""),
            (br#"{"reason":"unclosed""#, ""),
            (b"", ""),
        ];
        for &(body, expected) in cases {
            assert_eq!(
                http_reason(body),
                expected,
                "body={:?}",
                String::from_utf8_lossy(body)
            );
        }
    }

    #[test]
    fn pointer_unescaping_and_fast_path_match_rfc6901() {
        let mut inner = serde_json::Map::new();
        inner.insert("~1".into(), Json::from("tilde-one"));
        inner.insert("/0".into(), Json::from("slash-zero"));
        inner.insert(["~", "/"].concat(), Json::from("tilde-slash"));
        let doc = serde_json::json!({ "a": { "b": [Json::Object(inner)] } });
        assert_eq!(pointer(&doc, ""), Some(&doc));
        assert_eq!(pointer(&doc, "a/b"), None);
        assert_eq!(pointer(&doc, "/a/b/0/~01"), Some(&Json::from("tilde-one")));
        assert_eq!(pointer(&doc, "/a/b/0/~10"), Some(&Json::from("slash-zero")));
        assert_eq!(
            pointer(&doc, "/a/b/0/~~1"),
            Some(&Json::from("tilde-slash"))
        );
        assert_eq!(
            pointer(&doc, "/a/b/0/~0~1"),
            Some(&Json::from("tilde-slash"))
        );
    }

    fn err_tag(res: Result<Value, Error>) -> Result<Value, (u8, String, String)> {
        res.map_err(|e| match e {
            Error::Shape(s) => (0, s, String::new()),
            Error::Data(m, c) => (1, m, c),
            Error::Unavailable(s) => (2, s, String::new()),
        })
    }

    #[test]
    fn streaming_project_matches_dom_across_rest_graphql_and_errors() {
        use exact_plan::builder::PlanBuilder;
        let mut b = PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        let text = b.primitive(TypeKind::String);
        let flag = b.primitive(TypeKind::Bool);
        let opt_text = b.option(text);
        let mode = b.string_enum(&["open".into(), "closed".into()]);
        let item = b.record(
            "Item",
            &[
                ("id", num),
                ("title", text),
                ("done", flag),
                ("note", opt_text),
                ("mode", mode),
            ],
        );
        let items = b.list(item);
        let src = b.source("api", &[], items);
        b.fetch(src, "GET", "/", "json", &[], &[], "/data/0/~01", "", "");
        b.fetch(
            src,
            "POST",
            "/gql",
            "graphql",
            &[],
            &[],
            "/data/items",
            "",
            "",
        );
        b.fetch(src, "GET", "/", "json", &[], &[], "no-slash", "", "");
        let plan = b.plan();

        let rest_cases: &[&[u8]] = &[
            br#"{"extra":{"x":[1,2]},"data":[{"~1":[{"id":1,"title":"hi","done":false,"mode":"open"},{"id":2,"title":"b","done":true,"note":"ok","mode":"closed","ignored":99}]}]}"#,
            br#"{"data":[{"~1":[{"id":1,"title":"old","title":"new","done":true,"note":null,"mode":"open"}]}]}"#,
            br#"{"data":[{"~1":[{"id":1,"title":"bad","done":true,"mode":"invalid"}]}]}"#,
            br#"{"data":[{"~1":[{"id":1,"done":true,"mode":"open"}]}]}"#,
            br#"{"data":[{"~1":"not-an-array"}]}"#,
            br#"{"data":[]}"#,
            br#"{"data":[{"~1":[]}]}"#,
            br#"not json"#,
            br#"{"data":[{"~1":[]}]}{"trailing":1}"#,
        ];
        for body in rest_cases {
            let s = err_tag(project(plan, &plan.fetches[0], items, body));
            let d = err_tag(project_dom(plan, &plan.fetches[0], items, body));
            assert_eq!(s, d, "rest body={}", String::from_utf8_lossy(body));
        }

        let gql_cases: &[&[u8]] = &[
            br#"{"data":{"items":[{"id":7,"title":"g","done":false,"note":"n","mode":"open"}]}}"#,
            br#"{"data":{"items":[]},"errors":[{"message":"boom","extensions":{"code":"E_BOOM"}}]}"#,
            br#"{"errors":[{"message":"first"},{"message":"second"}],"data":null}"#,
            br#"{"errors":[{"extensions":{"code":"ONLY_CODE"}}]}"#,
            br#"{"errors":["non-object"]}"#,
            br#"{"errors":[],"data":{"items":[]}}"#,
            br#"{"data":{"items":[{"id":1,"title":"a","done":true,"mode":"open"}]},"errors":null}"#,
            br#"{"errors":[{"message":"bad"}],"data":{"items":[]},"errors":[]}"#,
            br#"{"data":{"items":[]},"bad":"#,
        ];
        for body in gql_cases {
            let s = err_tag(project(plan, &plan.fetches[1], items, body));
            let d = err_tag(project_dom(plan, &plan.fetches[1], items, body));
            assert_eq!(s, d, "gql body={}", String::from_utf8_lossy(body));
        }

        let body = br#"{"data":1}"#;
        assert_eq!(
            err_tag(project(plan, &plan.fetches[2], items, body)),
            err_tag(project_dom(plan, &plan.fetches[2], items, body))
        );
        let missing_ty = TypesId(9999);
        assert_eq!(
            err_tag(project(
                plan,
                &plan.fetches[0],
                missing_ty,
                br#"{"data":[{"~1":[]}]}"#
            )),
            err_tag(project_dom(
                plan,
                &plan.fetches[0],
                missing_ty,
                br#"{"data":[{"~1":[]}]}"#
            ))
        );
    }
}
