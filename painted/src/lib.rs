//! A hostless projection of the scene (LLP 1172.023.000).
#![forbid(unsafe_code)]
use exact_scene::{
    flag, Authored, BorderPattern, ClipRect, Font, Heading, Kind, Label, Paint, PaintOrder, Role,
    Snapshot, Text, TextColour,
};
use std::fmt::Write;

pub type Frame = (f32, f32, f32, f32);

/// The scene's accessibility shape; unnamed structural nodes remain in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Accessible {
    pub node: u32,
    pub role: Role,
    pub level: Option<u32>,
    pub name: String,
    pub platform_name: bool,
    pub frame: Frame,
    pub takes_input: bool,
    pub reachable: bool,
    pub children: Vec<Accessible>,
}

/// Scroll clipping at the snapshot's offset zero; other spatial effects remain unspecified.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Clip {
    Unspecified,
    Unclipped,
    Rectangle(Frame),
}

/// A control whose appearance the painter supplies, with the scene's control state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoleDrawing {
    pub role: Role,
    pub flags: u32,
}

/// One node in paint order, including structural nodes with no drawing facts.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    pub node: u32,
    pub rectangle: Frame,
    pub paint: Option<Paint>,
    pub patterns: u32,
    pub text: Option<String>,
    /// None leaves the font metric or colour to the platform, as the scene specifies.
    pub font: Option<Font>,
    /// Resolved heading style and semantic level; authored text style has already won.
    pub heading: Option<Heading>,
    pub colour: Option<TextColour>,
    pub drawn_by_role: Option<RoleDrawing>,
    pub clip: Clip,
}

/// The two projections name the one revision they read.
#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    pub revision: u64,
    pub accessibility: Vec<Accessible>,
    pub display: Vec<Drawing>,
    /// Covered nodes omitted from `display`; only a transition may show them.
    pub covered: Vec<u32>,
    /// (node, control) pairs omitted from `display` because that control draws their face.
    pub owned: Vec<(u32, u32)>,
}

#[derive(Clone, Copy)]
enum ClipState {
    None,
    One(Frame),
    Deep,
}

#[derive(Clone, Copy)]
struct Walk {
    ox: f32,
    oy: f32,
    exact: bool,
    covered: bool,
    owner: Option<u32>,
    clip: ClipState,
    in_text: bool,
}

impl Walk {
    const ROOT: Self = Self {
        ox: 0.0,
        oy: 0.0,
        exact: true,
        covered: false,
        owner: None,
        clip: ClipState::None,
        in_text: false,
    };
}

const AUTHORED: u16 = 1 << 0;
const LABEL: u16 = 1 << 1;
const HEADING: u16 = 1 << 2;
const TEXT: u16 = 1 << 3;
const PAINT: u16 = 1 << 4;
const BORDER: u16 = 1 << 5;
const FONT: u16 = 1 << 6;
const COLOUR: u16 = 1 << 7;
const CLIP: u16 = 1 << 8;
const PAINT_ORDER: u16 = 1 << 9;
const INERT: u16 = 1 << 10;

struct Ctx<'a> {
    s: &'a Snapshot,
    has: u16,
    cover_roots: Vec<u32>,
}

impl<'a> Ctx<'a> {
    fn new(s: &'a Snapshot) -> Self {
        let on = [
            !s.rows::<Authored>().is_empty(),
            !s.rows::<Label>().is_empty(),
            !s.rows::<Heading>().is_empty(),
            !s.rows::<Text>().is_empty(),
            !s.rows::<Paint>().is_empty(),
            !s.rows::<BorderPattern>().is_empty(),
            !s.rows::<Font>().is_empty(),
            !s.rows::<TextColour>().is_empty(),
            !s.rows::<ClipRect>().is_empty(),
            !s.rows::<PaintOrder>().is_empty(),
            s.has_authored_inert(),
        ];
        let has = on
            .into_iter()
            .enumerate()
            .fold(0u16, |m, (i, b)| m | ((b as u16) << i));
        Self {
            s,
            has,
            cover_roots: s.cover_roots().collect(),
        }
    }

    #[inline]
    fn has(&self, flag: u16) -> bool {
        self.has & flag != 0
    }

    #[inline]
    fn row<T: exact_scene::Side + Copy>(&self, flag: u16, node: u32) -> Option<T> {
        self.has(flag)
            .then(|| self.s.row::<T>(node).map(|(r, _)| *r))
            .flatten()
    }

    #[inline]
    fn frame(&self, node: u32, n: &exact_scene::Node, st: Walk) -> Option<(Frame, bool)> {
        let int = |v: f32| v.fract() == 0.0 && v.abs() < 16_777_216.0;
        if st.exact
            && ((st.ox == 0.0 && st.oy == 0.0)
                || (n.x == 0.0 && n.y == 0.0)
                || (int(st.ox) && int(st.oy) && int(n.x) && int(n.y)))
        {
            let (fx, fy) = (st.ox + n.x, st.oy + n.y);
            Some(((fx, fy, n.width, n.height), int(fx) && int(fy)))
        } else {
            Some((self.s.window_frame(node)?, false))
        }
    }

    #[inline]
    fn next_clip(&self, node: u32, f: Frame, st: ClipState) -> ClipState {
        match self.row::<ClipRect>(CLIP, node) {
            Some(r) => match st {
                ClipState::None => ClipState::One((f.0 + r.x, f.1 + r.y, r.width, r.height)),
                ClipState::One(_) | ClipState::Deep => ClipState::Deep,
            },
            None => st,
        }
    }

    #[inline]
    fn content_name(&self, node: u32, role: Role, kids: bool, own: Option<&str>) -> Option<String> {
        if self.has(LABEL) {
            if let Some((_, label)) = self.s.row::<Label>(node) {
                return Some(label.clone());
            }
        }
        if !role.from_content() {
            return Some(String::new());
        }
        if !kids && !self.has(AUTHORED) {
            return Some(own.map_or_else(String::new, str::to_owned));
        }
        self.s.content_name(node)
    }

    fn drawing(
        &self,
        node: u32,
        rectangle: Frame,
        kind: Kind,
        flags: u32,
        text: Option<String>,
        heading: Option<Heading>,
        clip: ClipState,
    ) -> Drawing {
        let clip = match clip {
            ClipState::None => Clip::Unclipped,
            ClipState::One(r) => Clip::Rectangle(r),
            ClipState::Deep => self
                .s
                .scroll_clip(node)
                .map_or(Clip::Unclipped, Clip::Rectangle),
        };
        Drawing {
            node,
            rectangle,
            paint: self.row::<Paint>(PAINT, node),
            patterns: self
                .row::<BorderPattern>(BORDER, node)
                .map_or(0, |r| r.styles),
            text,
            font: self
                .row::<Font>(FONT, node)
                .or_else(|| heading.map(|h| Font::new(node, h.size))),
            heading,
            colour: self.row::<TextColour>(COLOUR, node),
            drawn_by_role: kind.drawn_by_role().then_some(RoleDrawing {
                role: kind.role(),
                flags,
            }),
            clip,
        }
    }
}

#[derive(Default)]
struct Face {
    text: String,
    has_any: bool,
    ambiguous: bool,
}

#[derive(Default)]
struct Accum {
    display: Vec<Drawing>,
    covered: Vec<u32>,
    owned: Vec<(u32, u32)>,
    empty_text: Option<u32>,
}

fn walk_node(
    ctx: &Ctx<'_>,
    node: u32,
    st: Walk,
    mut sink: Option<&mut Face>,
    mut out: Option<&mut Accum>,
) -> Result<Accessible, String> {
    let missing =
        || format!("node {node} lacks its role, name or frame; publish the missing scene fact");
    let item = ctx.s.item(node).ok_or_else(missing)?;
    let kind = Kind::of(item.node.kind);
    let role = ctx
        .row::<Authored>(AUTHORED, node)
        .and_then(|a| Role::of(a.role))
        .or_else(|| kind.map(Kind::role))
        .ok_or_else(missing)?;
    let covered = st.covered || (!ctx.cover_roots.is_empty() && ctx.cover_roots.contains(&node));
    let inert = covered || (ctx.has(INERT) && ctx.s.inert(node));
    let (frame, next_exact) = ctx.frame(node, &item.node, st).ok_or_else(missing)?;
    let heading = ctx.row::<Heading>(HEADING, node);
    let is_text = item.node.kind == Kind::Text as u32;
    let own =
        if ctx.has(TEXT) && (out.is_some() || (item.children.is_empty() && role.from_content())) {
            ctx.s.row::<Text>(node).map(|(_, t)| t.as_str())
        } else {
            None
        };

    let by_role = kind.is_some_and(Kind::drawn_by_role);
    let mut local_face: Option<Face> = None;
    let mut display_idx: Option<usize> = None;

    if let (Some(f), Some(t)) = (sink.as_deref_mut(), own) {
        if t.is_empty() || (st.in_text && is_text) {
            f.ambiguous = true;
        }
        if f.has_any {
            f.text.push(' ');
        }
        f.text.push_str(t);
        f.has_any = true;
    }
    if let Some(acc) = out.as_deref_mut() {
        if covered {
            acc.covered.push(node);
        } else if let Some(control) = st.owner {
            acc.owned.push((node, control));
        } else if let Some(k) = kind {
            let text = if by_role {
                let mut f = Face::default();
                if let Some(t) = own {
                    f.ambiguous |= t.is_empty();
                    f.text.push_str(t);
                    f.has_any = true;
                }
                local_face = Some(f);
                display_idx = Some(acc.display.len());
                None
            } else {
                let t = own.map(str::to_owned);
                if t.as_ref().is_some_and(|s| !s.is_empty()) && (frame.2 <= 0. || frame.3 <= 0.) {
                    acc.empty_text.get_or_insert(node);
                }
                t
            };
            acc.display
                .push(ctx.drawing(node, frame, k, item.node.flags, text, heading, st.clip));
        }
    }

    let child_st = Walk {
        ox: frame.0,
        oy: frame.1,
        exact: next_exact,
        covered,
        owner: st.owner.or_else(|| by_role.then_some(node)),
        clip: ctx.next_clip(node, frame, st.clip),
        in_text: is_text,
    };
    let children = if item.children.is_empty() {
        Vec::new()
    } else {
        let mut kids = Vec::with_capacity(item.children.len());
        for &c in &item.children {
            let sub_sink = local_face.as_mut().or(sink.as_deref_mut());
            kids.push(walk_node(ctx, c, child_st, sub_sink, out.as_deref_mut())?);
        }
        kids
    };

    let name = if let Some(f) = local_face {
        let name = if !ctx.has(LABEL | AUTHORED) && role.from_content() && !f.ambiguous {
            f.text.clone()
        } else {
            ctx.content_name(node, role, !item.children.is_empty(), own)
                .ok_or_else(missing)?
        };
        if let (Some(idx), Some(acc)) = (display_idx, out) {
            if !f.text.is_empty() {
                acc.display[idx].text = Some(f.text);
            }
        }
        name
    } else {
        ctx.content_name(node, role, !item.children.is_empty(), own)
            .ok_or_else(missing)?
    };
    #[cfg(exact_native)]
    let takes_input = ctx.s.takes_input(node);
    #[cfg(not(exact_native))]
    let takes_input = !inert
        && item.node.flags & (flag::PRESSABLE | flag::EDITABLE) != 0
        && item.node.flags & flag::DISABLED == 0;
    Ok(Accessible {
        node,
        role,
        level: heading.map(|h| h.level),
        platform_name: role == Role::Button && name.is_empty(),
        name,
        frame,
        takes_input,
        reachable: !inert,
        children,
    })
}

fn walk_roots(ctx: &Ctx<'_>, mut acc: Option<&mut Accum>) -> Result<Vec<Accessible>, String> {
    let mut out = Vec::with_capacity(ctx.s.roots().len());
    for &n in ctx.s.roots() {
        if ctx.s.item(n).is_some() && ctx.s.parent(n).is_none() {
            out.push(walk_node(ctx, n, Walk::ROOT, None, acc.as_deref_mut())?);
        }
    }
    Ok(out)
}

/// Accessibility remains readable when drawing needs a fact not yet published.
pub fn read_accessibility(s: &Snapshot) -> Result<Vec<Accessible>, String> {
    if s.header.revision == 0 {
        return Err("no scene revision applied; apply a whole snapshot before reading it".into());
    }
    walk_roots(&Ctx::new(s), None)
}

fn face_text(s: &Snapshot, node: u32, out: &mut String) {
    if let Some((_, t)) = s.row::<Text>(node) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(t);
    }
    for &c in &s.item(node).unwrap().children {
        face_text(s, c, out);
    }
}

fn read_paint_ordered(ctx: &Ctx<'_>, out: &mut Accum) -> Result<(), String> {
    let mut owners = std::collections::HashMap::<u32, u32>::new();
    for node in ctx.s.paint_order() {
        let item = ctx.s.item(node).ok_or("missing node; publish the node")?;
        let kind = Kind::of(item.node.kind).ok_or("missing kind; publish its scene kind")?;
        if ctx.s.navigation_covered(node) {
            out.covered.push(node);
            continue;
        }
        let owner = ctx.s.parent(node).and_then(|p| owners.get(&p).copied());
        if let Some(c) = owner.or_else(|| kind.drawn_by_role().then_some(node)) {
            owners.insert(node, c);
        }
        if let Some(control) = owner {
            out.owned.push((node, control));
            continue;
        }
        let frame = ctx
            .s
            .window_frame(node)
            .ok_or("missing frame; publish the node")?;
        let by_role = kind.drawn_by_role();
        let text = if by_role {
            let mut b = String::new();
            face_text(ctx.s, node, &mut b);
            (!b.is_empty()).then_some(b)
        } else {
            ctx.has(TEXT)
                .then(|| ctx.s.row::<Text>(node).map(|(_, t)| t.clone()))
                .flatten()
        };
        if !by_role
            && text.as_ref().is_some_and(|t| !t.is_empty())
            && (frame.2 <= 0. || frame.3 <= 0.)
        {
            return Err(format!(
                "text node {node} has an empty frame; publish text placement before drawing it"
            ));
        }
        let clip = ctx
            .s
            .scroll_clip(node)
            .map_or(ClipState::None, ClipState::One);
        let heading = ctx.row::<Heading>(HEADING, node);
        out.display
            .push(ctx.drawing(node, frame, kind, item.node.flags, text, heading, clip));
    }
    Ok(())
}

fn count_display(ctx: &Ctx<'_>, node: u32) -> usize {
    let Some(item) = (!ctx.cover_roots.contains(&node))
        .then(|| ctx.s.item(node))
        .flatten()
    else {
        return 0;
    };
    let kind = Kind::of(item.node.kind);
    let kids = if kind.is_some_and(Kind::drawn_by_role) {
        0
    } else {
        item.children.iter().map(|&c| count_display(ctx, c)).sum()
    };
    usize::from(kind.is_some()) + kids
}

/// Read the applied records at scroll offset zero; live offsets await observations.
pub fn read(s: &Snapshot) -> Result<Read, String> {
    s.require_literal_colours("painted")?;
    if s.header.revision == 0 {
        return Err("no scene revision applied; apply a whole snapshot before reading it".into());
    }
    let ctx = Ctx::new(s);
    let mut acc = Accum::default();
    acc.display.reserve_exact(
        s.roots()
            .iter()
            .filter(|&&n| s.parent(n).is_none())
            .map(|&n| count_display(&ctx, n))
            .sum(),
    );
    let accessibility = if !ctx.has(PAINT_ORDER) {
        let out = walk_roots(&ctx, Some(&mut acc))?;
        if let Some(node) = acc.empty_text {
            return Err(format!(
                "text node {node} has an empty frame; publish text placement before drawing it"
            ));
        }
        out
    } else {
        let out = walk_roots(&ctx, None)?;
        read_paint_ordered(&ctx, &mut acc)?;
        out
    };
    Ok(Read {
        revision: s.header.revision,
        accessibility,
        display: acc.display,
        covered: acc.covered,
        owned: acc.owned,
    })
}

#[inline]
fn push_u32(out: &mut String, mut n: u32) {
    let mut buf = [0u8; 10];
    let mut i = 10;
    while {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        n != 0
    } {}
    out.push_str(std::str::from_utf8(&buf[i..]).expect("ascii"));
}

#[inline]
fn push_frame(out: &mut String, (x, y, w, h): Frame) {
    out.push('(');
    for (idx, v) in [x, y, w, h].into_iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        if v.is_sign_positive() && v.fract() == 0.0 && v < 1_000_000.0 {
            push_u32(out, v as u32);
            out.push_str(".0");
        } else {
            write!(out, "{v:?}").unwrap();
        }
    }
    out.push(')');
}

#[inline]
fn push_quoted(out: &mut String, s: &str) {
    if s.bytes()
        .all(|b| (0x20..=0x7e).contains(&b) && !matches!(b, b'"' | b'\\' | b'\''))
    {
        out.push('"');
        out.push_str(s);
        out.push('"');
    } else {
        write!(out, "{s:?}").unwrap();
    }
}

fn push_opt<T: std::fmt::Debug>(out: &mut String, label: &str, v: &Option<T>) {
    let _ = match v {
        Some(x) => write!(out, "{label}Some({x:?})"),
        None => write!(out, "{label}None"),
    };
}

impl Read {
    /// Stable text of roles, names, window bounds, gates and the child relation.
    pub fn accessibility_text(&self) -> String {
        fn write_nodes(out: &mut String, nodes: &[Accessible], depth: usize) {
            for n in nodes {
                for _ in 0..depth {
                    out.push_str("  ");
                }
                push_u32(out, n.node);
                write!(out, " {:?} ", n.role).unwrap();
                push_quoted(out, &n.name);
                out.push(' ');
                push_frame(out, n.frame);
                out.push_str(match (n.takes_input, n.reachable) {
                    (true, true) => " input=true reachable=true\n",
                    (true, false) => " input=true reachable=false\n",
                    (false, true) => " input=false reachable=true\n",
                    (false, false) => " input=false reachable=false\n",
                });
                if let Some(level) = n.level {
                    writeln!(out, "{:width$}level={level}", "", width = depth * 2 + 2).unwrap();
                }
                if n.platform_name {
                    writeln!(out, "{:width$}name=platform", "", width = depth * 2 + 2).unwrap();
                }
                write_nodes(out, &n.children, depth + 1);
            }
        }
        let total = self.display.len() + self.owned.len() + self.covered.len();
        let mut out =
            String::with_capacity(total.max(self.accessibility.len()).saturating_mul(112));
        write_nodes(&mut out, &self.accessibility, 0);
        out
    }

    /// Stable text, one node per line in paint order.
    pub fn display_text(&self) -> String {
        let cap = self.display.len().saturating_mul(160)
            + self.covered.len().saturating_mul(8)
            + self.owned.len().saturating_mul(14);
        let mut out = String::with_capacity(cap);
        for d in &self.display {
            push_u32(&mut out, d.node);
            out.push(' ');
            push_frame(&mut out, d.rectangle);
            push_opt(&mut out, " paint=", &d.paint);
            out.push_str(" patterns=");
            push_u32(&mut out, d.patterns);
            if let Some(t) = &d.text {
                out.push_str(" text=Some(");
                push_quoted(&mut out, t);
                out.push(')');
            } else {
                out.push_str(" text=None");
            }
            push_opt(&mut out, " font=", &d.font);
            push_opt(&mut out, " colour=", &d.colour);
            push_opt(&mut out, " role=", &d.drawn_by_role);
            match d.clip {
                Clip::Unclipped => out.push_str(" clip=Unclipped\n"),
                Clip::Unspecified => out.push_str(" clip=Unspecified\n"),
                Clip::Rectangle(r) => {
                    out.push_str(" clip=Rectangle(");
                    push_frame(&mut out, r);
                    out.push_str(")\n");
                }
            }
        }
        if !self.covered.is_empty() {
            writeln!(out, "covered={:?}", self.covered).unwrap();
        }
        if !self.owned.is_empty() {
            writeln!(out, "owned={:?}", self.owned).unwrap();
        }
        out
    }

    /// A rasterizer must not mistake an unspecified clip for no clip.
    pub fn require_clips(&self) -> Result<(), String> {
        if self.display.iter().any(|d| d.clip == Clip::Unspecified) {
            Err(
                "clip facts are unspecified; publish clip and spatial records before rasterizing"
                    .into(),
            )
        } else {
            Ok(())
        }
    }
}
