//! Synchronous host-owned fact resources (`exactTime`, `exactDelivery`, `exactActivities`,
//! and `exactSurface(name)`). Linked via `SourceLinks::with_host_facts()` so products that
//! declare none pay zero bytes.
use super::{zero, Plan, TypeKind, TypesId, Value};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::borrow::Cow;
use alloc::collections::BTreeMap;
use exact_plan::{page::Page, Opcode, ResourcesRow, StrId};

const MAX_JSON_DEPTH: usize = 32;

/// Maximum surface record payload accepted on the host boundary (16 MiB, matching `MAX_HOST_WORK_BYTES`).
pub const MAX_SURFACE_BYTES: usize = 16 * 1024 * 1024;

/// Whether `plan` declares at least one `exactSurface(name)` resource reading `name`.
pub fn plan_reads_surface(plan: &Plan, name: &str) -> bool {
    plan.resources.iter().any(|row| {
        row.each.len == 0
            && plan.str(row.source) == "exactSurface"
            && surface_name(plan, row) == Some(name)
    })
}

/// Validate a surface JSON payload against every `exactSurface(name)` resource in `plan`.
/// Refuses oversize payloads, malformed JSON, duplicate JSON object keys, and schema mismatches.
pub fn validate_surface_record(plan: &Plan, name: &str, text: &str) -> bool {
    if text.len() > MAX_SURFACE_BYTES {
        return false;
    }
    let mut matched = false;
    for row in &plan.resources {
        if row.each.len == 0
            && plan.str(row.source) == "exactSurface"
            && surface_name(plan, row) == Some(name)
        {
            matched = true;
            if plan.type_(row.ty).kind != TypeKind::Record
                || JsonReader::run(plan, Some(row.ty), text, 0, false, None, false).is_none()
            {
                return false;
            }
        }
    }
    matched || JsonReader::run(plan, None, text, 0, false, None, false).is_some()
}

/// Host-supplied delivery metadata observed by `exactDelivery()`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryFacts {
    pub stream: String,
    pub seq: u64,
    pub embedded_seq: u64,
    pub staged: bool,
    pub sunset: String,
    pub interpreted: Vec<String>,
    pub compatibility_id: String,
    pub version: String,
    pub build_number: String,
}

impl Default for DeliveryFacts {
    fn default() -> Self {
        Self {
            stream: "embedded".into(),
            seq: 0,
            embedded_seq: 0,
            staged: false,
            sunset: String::new(),
            interpreted: Vec::new(),
            compatibility_id: String::new(),
            version: String::new(),
            build_number: String::new(),
        }
    }
}

/// Host-supplied wall time, locale/place, delivery, activities, and surface records.
#[derive(Clone, Debug, PartialEq)]
pub struct HostFacts {
    pub epoch_at_zero: f64,
    pub utc_offset: f64,
    pub locale: String,
    pub format_locale: String,
    pub resolved_locale: String,
    pub time_zone: String,
    pub seed: f64,
    pub delivery: DeliveryFacts,
    pub activities_linked: bool,
    /// Only a subscribed host supplies this field. A baked page has focus.
    pub window_page: Option<Page>,
    /// Fixed before opening the route, including the root's initial tasks.
    #[cfg(any(exact_host_appkit, not(exact_core_product)))]
    pub window_name: Option<String>,
    pub activities_json: Option<String>,
    pub surfaces: BTreeMap<String, String>,
}

impl Default for HostFacts {
    fn default() -> Self {
        Self {
            epoch_at_zero: 0.0,
            utc_offset: 0.0,
            locale: "en-US".into(),
            format_locale: String::new(),
            resolved_locale: "en-US".into(),
            time_zone: "UTC".into(),
            seed: 0.0,
            delivery: DeliveryFacts::default(),
            activities_linked: false,
            window_page: None,
            #[cfg(any(exact_host_appkit, not(exact_core_product)))]
            window_name: None,
            activities_json: None,
            surfaces: BTreeMap::new(),
        }
    }
}

pub type Project = fn(&Plan, &ResourcesRow, &HostFacts) -> Option<Value>;

pub(super) struct Samples {
    pub rows: Vec<usize>,
    pub facts: HostFacts,
    pub project: Project,
}

/// Whether `source` is a host-owned resource projected by [`project`].
pub fn is_host_resource(source: &str) -> bool {
    matches!(
        source,
        "exactTime" | "exactDelivery" | "exactActivities" | "exactSurface" | "exactPage"
    )
}

/// The sole string-literal argument of `exactSurface("name")`.
pub use literal_target as surface_name;

/// The sole string-literal argument of a host reader.
pub fn literal_target<'a>(plan: &'a Plan, row: &ResourcesRow) -> Option<&'a str> {
    if row.args.len != 1 {
        return None;
    }
    let code = plan.code_at(plan.arg(row.args.iter().next()?).expr);
    if code.len() != 6 || code[0] != Opcode::Str as u8 || code[5] != Opcode::Return as u8 {
        return None;
    }
    Some(plan.str(StrId(u32::from_le_bytes(code[1..5].try_into().ok()?))))
}

/// Project one host-owned resource row against `facts`.
pub fn project(plan: &Plan, row: &ResourcesRow, facts: &HostFacts) -> Option<Value> {
    if row.each.len != 0 {
        return None;
    }
    match plan.str(row.source) {
        "exactTime" => {
            if row.args.len != 0 {
                return None;
            }
            project_time(plan, row.ty, facts)
        }
        "exactDelivery" => {
            if row.args.len != 0 {
                return None;
            }
            project_delivery(plan, row.ty, &facts.delivery)
        }
        "exactActivities" => {
            if row.args.len != 0 {
                return None;
            }
            project_activities(plan, row.ty, facts)
        }
        "exactSurface" => {
            let name = surface_name(plan, row)?;
            project_surface(plan, row.ty, facts.surfaces.get(name).map(String::as_str))
        }
        _ => None,
    }
}

fn project_time(plan: &Plan, ty: TypesId, facts: &HostFacts) -> Option<Value> {
    let record = plan.type_(ty);
    if record.kind != TypeKind::Record {
        return None;
    }
    let format_locale = if facts.format_locale.is_empty() {
        facts.locale.as_str()
    } else {
        facts.format_locale.as_str()
    };
    let fields = record
        .fields
        .iter()
        .map(|index| {
            let field = plan.field(index);
            let value = match plan.str(field.name) {
                "epochAtZero" => Value::Number(facts.epoch_at_zero),
                "utcOffset" => Value::Number(facts.utc_offset),
                "locale" => Value::str(&facts.locale),
                "formatLocale" => Value::str(format_locale),
                "resolvedLocale" => Value::str(&facts.resolved_locale),
                "timeZone" => Value::str(&facts.time_zone),
                "seed" => Value::Number(facts.seed),
                _ => return None,
            };
            value.conforms(plan, field.ty).then_some(value)
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Value::record(fields))
}

/// At link time select any window field. At delivery refresh only the rows
/// whose declared fields changed, without allocating the strings they project.
pub fn reads_window(plan: &Plan, row: &ResourcesRow, change: Option<(Page, Page)>) -> bool {
    plan.str(row.source) == exact_plan::page::SOURCE
        && plan
            .type_(row.ty)
            .fields
            .iter()
            .any(|i| match plan.str(plan.field(i).name) {
                "hasFocus" => change.is_none_or(|(a, b)| a.has_focus != b.has_focus),
                "visibilityState" => change.is_none_or(|(a, b)| a.hidden != b.hidden),
                "persisted" => change.is_none_or(|(a, b)| a.persisted != b.persisted),
                "restores" => change.is_none_or(|(a, b)| a.restores != b.restores),
                _ => false,
            })
}

pub fn project_with_page(plan: &Plan, row: &ResourcesRow, facts: &HostFacts) -> Option<Value> {
    if plan.str(row.source) != exact_plan::page::SOURCE {
        return project(plan, row, facts);
    }
    project_page(plan, row, facts)
}

/// Use the same host selection for the page fact and the share command.
pub const NATIVE_SHARE: bool = cfg!(all(
    not(exact_core_no_std),
    any(exact_host_appkit, target_os = "ios")
));

pub fn project_page(plan: &Plan, row: &ResourcesRow, facts: &HostFacts) -> Option<Value> {
    let record = plan.type_(row.ty);
    if plan.str(row.source) != exact_plan::page::SOURCE
        || row.args.len != 0
        || row.each.len != 0
        || record.kind != TypeKind::Record
    {
        return None;
    }
    let page = facts.window_page.unwrap_or_default();
    let window_name = if cfg!(exact_host_appkit) { "main" } else { "" };
    #[cfg(any(exact_host_appkit, not(exact_core_product)))]
    let window_name = facts.window_name.as_deref().unwrap_or(window_name);
    let fields = record
        .fields
        .iter()
        .map(|i| {
            let field = plan.field(i);
            let name = plan.str(field.name);
            let value = match name {
                "name" => Value::str(window_name),
                "canShare" if NATIVE_SHARE => Value::Bool(true),
                "platform" if cfg!(target_os = "ios") => Value::str("ios"),
                "platform" if cfg!(target_os = "macos") => Value::str("macos"),
                "platform" if cfg!(target_os = "android") => Value::str("android"),
                #[cfg(not(exact_core_no_std))]
                "platform" if !cfg!(target_arch = "wasm32") => Value::str(std::env::consts::OS),
                "platform" if !cfg!(target_arch = "wasm32") => return None,
                _ => page.field(name)?,
            };
            value.conforms(plan, field.ty).then_some(value)
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Value::record(fields))
}

fn project_delivery(plan: &Plan, ty: TypesId, d: &DeliveryFacts) -> Option<Value> {
    let record = plan.type_(ty);
    if record.kind != TypeKind::Record {
        return None;
    }
    let fields = record
        .fields
        .iter()
        .map(|index| {
            let field = plan.field(index);
            let value = match plan.str(field.name) {
                "stream" => Value::str(&d.stream),
                "seq" => Value::Number(d.seq as f64),
                "embeddedSeq" => Value::Number(d.embedded_seq as f64),
                "staged" => Value::Bool(d.staged),
                "sunset" => Value::str(&d.sunset),
                "interpreted" => Value::list(d.interpreted.iter().map(|s| Value::str(s)).collect()),
                "compatibilityId" => Value::str(&d.compatibility_id),
                "version" => Value::str(&d.version),
                "buildNumber" => Value::str(&d.build_number),
                _ => return None,
            };
            value.conforms(plan, field.ty).then_some(value)
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Value::record(fields))
}

fn project_activities(plan: &Plan, mut ty: TypesId, facts: &HostFacts) -> Option<Value> {
    let mut opts = 0usize;
    while plan.type_(ty).kind == TypeKind::Option {
        opts += 1;
        ty = (opts <= MAX_JSON_DEPTH).then(|| plan.type_(ty).elem)??;
    }
    let text = facts
        .activities_json
        .as_deref()
        .unwrap_or(r#"{"activities":[],"frequentPushesEnabled":false}"#);
    let mut val = (plan.type_(ty).kind == TypeKind::Record).then(|| {
        JsonReader::run(
            plan,
            Some(ty),
            text,
            opts,
            true,
            Some(facts.activities_linked),
            true,
        )
    })??;
    for _ in 0..opts {
        val = Value::some(val);
    }
    Some(val)
}

fn project_surface(plan: &Plan, ty: TypesId, text: Option<&str>) -> Option<Value> {
    if plan.type_(ty).kind != TypeKind::Record {
        return None;
    }
    match text {
        None => zero(plan, ty),
        Some(text) => JsonReader::run(plan, Some(ty), text, 0, false, None, true),
    }
}

struct JsonReader<'a> {
    plan: &'a Plan,
    bytes: &'a [u8],
    at: usize,
    strict: bool,
    build: bool,
    scratch: String,
}

impl<'a> JsonReader<'a> {
    fn run(
        plan: &'a Plan,
        ty: Option<TypesId>,
        text: &'a str,
        td: usize,
        strict: bool,
        linked: Option<bool>,
        build: bool,
    ) -> Option<Value> {
        let mut r = Self {
            plan,
            bytes: text.as_bytes(),
            at: 0,
            strict,
            build,
            scratch: String::new(),
        };
        r.ws();
        let val = (r.peek() == Some(b'{')).then(|| r.object(ty, 0, td, linked))??;
        r.ws();
        (r.at == r.bytes.len()).then_some(val)
    }
    fn ws(&mut self) {
        while self.at < self.bytes.len()
            && matches!(self.bytes[self.at], b' ' | b'\t' | b'\n' | b'\r')
        {
            self.at += 1;
        }
    }
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }
    fn lit(&mut self, s: &[u8]) -> Option<()> {
        (self.bytes.get(self.at..self.at + s.len()) == Some(s)).then(|| self.at += s.len())
    }
    fn more(&mut self, close: u8) -> Option<bool> {
        self.ws();
        match self.peek()? {
            b',' => {
                self.at += 1;
                Some(true)
            }
            b if b == close => {
                self.at += 1;
                Some(false)
            }
            _ => None,
        }
    }
    fn keep(&self, f: impl FnOnce() -> Value) -> Value {
        if self.build {
            f()
        } else {
            Value::Unit
        }
    }
    fn value(&mut self, ty: Option<TypesId>, jd: usize, td: usize) -> Option<Value> {
        if jd > MAX_JSON_DEPTH || td > MAX_JSON_DEPTH {
            return None;
        }
        self.ws();
        let row = ty.map(|t| self.plan.type_(t));
        match (row.map(|r| r.kind), self.peek()?) {
            (Some(TypeKind::Option), b'n') => self.lit(b"null").map(|()| Value::NONE),
            (Some(TypeKind::Option), _) => self
                .value(row?.elem, jd, td + 1)
                .map(|v| self.keep(|| Value::some(v))),
            (None | Some(TypeKind::Record), b'{') => self.object(ty, jd, td, None),
            (None | Some(TypeKind::List), b'[') => self.array(ty, jd, td),
            (None | Some(TypeKind::String), b'"') => {
                let s = self.str_span()?.unwrap_or(self.scratch.as_str());
                let bad = row.is_some_and(|r| {
                    !r.fields.is_empty()
                        && !r
                            .fields
                            .iter()
                            .any(|f| self.plan.str(self.plan.field(f).name) == s)
                });
                (!bad).then(|| self.keep(|| Value::str(s)))
            }
            (None | Some(TypeKind::Number), b'-' | b'0'..=b'9') => self.number().map(Value::Number),
            (None | Some(TypeKind::Bool), b't') => self.lit(b"true").map(|()| Value::Bool(true)),
            (None | Some(TypeKind::Bool), b'f') => self.lit(b"false").map(|()| Value::Bool(false)),
            (None | Some(TypeKind::Unit), b'n') => self.lit(b"null").map(|()| Value::Unit),
            _ => None,
        }
    }
    fn array(&mut self, ty: Option<TypesId>, jd: usize, td: usize) -> Option<Value> {
        let elem = match ty {
            Some(t) => Some(self.plan.type_(t).elem?),
            None => None,
        };
        self.at += 1;
        self.ws();
        let (mut items, mut count) = (Vec::new(), 0usize);
        if self.peek() == Some(b']') {
            self.at += 1;
        } else {
            loop {
                let v = self.value(elem, jd + 1, td + 1)?;
                count += 1;
                if self.build {
                    items.push(v);
                }
                if !self.more(b']')? {
                    break;
                }
            }
        }
        ty.is_none_or(|t| self.plan.list_length_violation(t, count).is_none())
            .then(|| self.keep(|| Value::list(items)))
    }
    fn object(
        &mut self,
        ty: Option<TypesId>,
        jd: usize,
        td: usize,
        linked: Option<bool>,
    ) -> Option<Value> {
        let (fs, flen) = ty.map_or((0, 0), |t| {
            let r = self.plan.type_(t).fields;
            (r.start as usize, r.len as usize)
        });
        self.at += 1;
        self.ws();
        let (mut mask, mut seen) = (0u64, 0usize);
        let mut slots: Vec<Option<Value>> = if self.build {
            vec![None; flen]
        } else {
            Vec::new()
        };
        let mut extras: Vec<Cow<'a, str>> = Vec::new();
        if self.peek() == Some(b'}') {
            self.at += 1;
        } else {
            loop {
                self.ws();
                let span = (self.peek() == Some(b'"')).then(|| self.str_span())??;
                self.ws();
                if self.peek() != Some(b':') {
                    return None;
                }
                self.at += 1;
                let key = span.unwrap_or(self.scratch.as_str());
                let matched =
                    (0..flen).position(|i| self.plan.str(self.plan.fields[fs + i].name) == key);
                if let Some(i) = matched.filter(|&i| i < 64) {
                    if mask & (1u64 << i) != 0 {
                        return None;
                    }
                    mask |= 1u64 << i;
                } else {
                    let k = span.map_or_else(|| Cow::Owned(self.scratch.clone()), Cow::Borrowed);
                    match extras.binary_search(&k) {
                        Ok(_) => return None,
                        Err(p) => extras.insert(p, k),
                    }
                }
                if let Some(i) = matched {
                    seen += 1;
                    let ov = linked.is_some() && key == "linked";
                    let v =
                        self.value((!ov).then(|| self.plan.fields[fs + i].ty), jd + 1, td + 1)?;
                    if self.build && !ov {
                        slots[i] = Some(v);
                    }
                } else {
                    self.value(None, jd + 1, 0)?;
                }
                if !self.more(b'}')? {
                    break;
                }
            }
        }
        let Some(_) = ty else {
            return Some(Value::Unit);
        };
        if let Some((val, i)) = linked.and_then(|val| {
            (0..flen)
                .position(|i| self.plan.str(self.plan.fields[fs + i].name) == "linked")
                .map(|i| (val, i))
        }) {
            if self.plan.type_(self.plan.fields[fs + i].ty).kind != TypeKind::Bool {
                return None;
            }
            let absent = (i < 64 && mask & (1u64 << i) == 0)
                || (i >= 64 && extras.binary_search(&Cow::Borrowed("linked")).is_err());
            seen += usize::from(absent);
            if self.build {
                slots[i] = Some(Value::Bool(val));
            }
        }
        if seen < flen && (self.strict || td + 1 > MAX_JSON_DEPTH) {
            return None;
        }
        if !self.build {
            return Some(Value::Unit);
        }
        let out = slots
            .into_iter()
            .enumerate()
            .map(|(i, s)| s.or_else(|| zero(self.plan, self.plan.fields[fs + i].ty)))
            .collect::<Option<Vec<_>>>()?;
        Some(Value::record(out))
    }
    fn str_span(&mut self) -> Option<Option<&'a str>> {
        self.at += 1;
        let (bytes, start) = (self.bytes, self.at);
        let mut at = start;
        while at < bytes.len() && !matches!(bytes[at], b'"' | b'\\' | 0..=0x1f) {
            at += 1;
        }
        if at < bytes.len() && bytes[at] == b'"' {
            self.at = at + 1;
            return Some(Some(core::str::from_utf8(&bytes[start..at]).ok()?));
        }
        self.scratch.clear();
        self.scratch
            .push_str(core::str::from_utf8(&bytes[start..at]).ok()?);
        self.at = at;
        while self.at < bytes.len() {
            match bytes[self.at] {
                b'"' => {
                    self.at += 1;
                    return Some(None);
                }
                b'\\' => {
                    self.at += 1;
                    let esc = *bytes.get(self.at)?;
                    self.at += 1;
                    let ch = match esc {
                        b'"' | b'\\' | b'/' => esc as char,
                        b'b' => '\u{0008}',
                        b'f' => '\u{000c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let cp = self.hex4()?;
                            if (0xD800..=0xDBFF).contains(&cp) {
                                self.lit(b"\\u")?;
                                let lo = self.hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&lo) {
                                    return None;
                                }
                                char::from_u32(
                                    0x10000
                                        + (((cp - 0xD800) as u32) << 10)
                                        + ((lo - 0xDC00) as u32),
                                )?
                            } else {
                                char::from_u32(cp as u32)?
                            }
                        }
                        _ => return None,
                    };
                    self.scratch.push(ch);
                }
                0..=0x1f => return None,
                _ => {
                    let rs = self.at;
                    while self.at < bytes.len()
                        && !matches!(bytes[self.at], b'"' | b'\\' | 0..=0x1f)
                    {
                        self.at += 1;
                    }
                    self.scratch
                        .push_str(core::str::from_utf8(&bytes[rs..self.at]).ok()?);
                }
            }
        }
        None
    }
    fn hex4(&mut self) -> Option<u16> {
        let s = core::str::from_utf8(self.bytes.get(self.at..self.at + 4)?).ok()?;
        self.at += 4;
        u16::from_str_radix(s, 16).ok()
    }
    fn digits(&mut self) -> Option<()> {
        let s = self.at;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.at += 1;
        }
        (self.at > s).then_some(())
    }
    fn number(&mut self) -> Option<f64> {
        let (bytes, start) = (self.bytes, self.at);
        let neg = self.peek() == Some(b'-');
        if neg {
            self.at += 1;
        }
        let (mut iv, mut digs) = (0u64, 1usize);
        match self.peek()? {
            b'0' => self.at += 1,
            d @ b'1'..=b'9' => {
                iv = u64::from(d - b'0');
                self.at += 1;
                while let Some(c @ b'0'..=b'9') = self.peek() {
                    if digs < 15 {
                        iv = iv * 10 + u64::from(c - b'0');
                    }
                    digs += 1;
                    self.at += 1;
                }
            }
            _ => return None,
        }
        let flt = self.peek() == Some(b'.') || matches!(self.peek(), Some(b'e' | b'E'));
        if self.peek() == Some(b'.') {
            self.at += 1;
            self.digits()?;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            self.digits()?;
        }
        if !flt && digs <= 15 {
            return Some(if neg { -(iv as f64) } else { iv as f64 });
        }
        let n = core::str::from_utf8(&bytes[start..self.at])
            .ok()?
            .parse::<f64>()
            .ok()?;
        n.is_finite().then_some(n)
    }
}
