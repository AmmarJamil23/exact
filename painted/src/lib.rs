//! A hostless projection of the scene (LLP 1172.023.000).
#![forbid(unsafe_code)]
use exact_scene::{Font, Heading, Kind, Paint, Role, Snapshot, Text, TextColour};
use std::collections::HashMap;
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

fn accessible(s: &Snapshot, node: u32) -> Result<Accessible, String> {
    let missing =
        || format!("node {node} lacks its role, name or frame; publish the missing scene fact");
    let role = s.role(node).ok_or_else(missing)?;
    let name = s.content_name(node).ok_or_else(missing)?;
    let platform_name = role == Role::Button && name.is_empty();
    let item = s.item(node).ok_or_else(missing)?;
    let children = item
        .children
        .iter()
        .map(|&c| accessible(s, c))
        .collect::<Result<_, _>>()?;
    Ok(Accessible {
        node,
        role,
        level: s.row::<Heading>(node).map(|(h, _)| h.level),
        name,
        platform_name,
        frame: s.window_frame(node).ok_or_else(missing)?,
        takes_input: s.takes_input(node),
        reachable: !s.inert(node),
        children,
    })
}

/// Accessibility remains readable when drawing needs a fact not yet published.
pub fn read_accessibility(s: &Snapshot) -> Result<Vec<Accessible>, String> {
    if s.header.revision == 0 {
        return Err("no scene revision applied; apply a whole snapshot before reading it".into());
    }
    let ids = s.all_reading_order();
    let roots = ids.iter().filter(|&&n| s.parent(n).is_none());
    roots.map(|&n| accessible(s, n)).collect()
}

fn outermost_control(
    s: &Snapshot,
    node: u32,
    memo: &mut HashMap<u32, Option<Option<u32>>>,
) -> Option<Option<u32>> {
    if let Some(&cached) = memo.get(&node) {
        return cached;
    }
    let result = (|| {
        let kind = Kind::of(s.item(node)?.node.kind)?;
        let above = match s.parent(node) {
            Some(parent) => outermost_control(s, parent, memo)?,
            None => None,
        };
        Some(above.or_else(|| kind.drawn_by_role().then_some(node)))
    })();
    memo.insert(node, result);
    result
}

fn control_owner(
    s: &Snapshot,
    node: u32,
    memo: &mut HashMap<u32, Option<Option<u32>>>,
) -> Option<u32> {
    let parent = s.parent(node)?;
    outermost_control(s, parent, memo).flatten()
}

fn face_text(s: &Snapshot, node: u32) -> String {
    let mut out = String::new();
    let mut has_any = false;
    let mut inline = [0u32; 16];
    let mut inline_len = 1usize;
    inline[0] = node;
    let mut spill = Vec::new();
    while let Some(id) = if !spill.is_empty() {
        spill.pop()
    } else if inline_len > 0 {
        inline_len -= 1;
        Some(inline[inline_len])
    } else {
        None
    } {
        if let Some((_, text)) = s.row::<Text>(id) {
            if has_any {
                out.push(' ');
            }
            out.push_str(text);
            has_any = true;
        }
        for &child in s.item(id).unwrap().children.iter().rev() {
            if spill.is_empty() && inline_len < inline.len() {
                inline[inline_len] = child;
                inline_len += 1;
            } else {
                spill.push(child);
            }
        }
    }
    out
}

/// Read the applied records at scroll offset zero; live offsets await observations.
pub fn read(s: &Snapshot) -> Result<Read, String> {
    s.require_literal_colours("painted")?;
    let accessibility = read_accessibility(s)?;
    let order = s.paint_order();
    let mut display = Vec::with_capacity(order.len());
    let mut covered = Vec::new();
    let mut owned = Vec::new();
    let mut owners = HashMap::with_capacity(order.len());
    for node in order {
        if s.navigation_covered(node) {
            covered.push(node);
            continue;
        }
        if let Some(control) = control_owner(s, node, &mut owners) {
            owned.push((node, control));
            continue;
        }
        let record = s.item(node).ok_or("missing node; publish the node")?.node;
        let kind = Kind::of(record.kind).ok_or("missing kind; publish its scene kind")?;
        let rectangle = s
            .window_frame(node)
            .ok_or("missing frame; publish the node")?;
        let text = if kind.drawn_by_role() {
            let text = face_text(s, node);
            (!text.is_empty()).then_some(text)
        } else {
            s.row::<Text>(node).map(|(_, t)| t.clone())
        };
        if !kind.drawn_by_role()
            && text.as_ref().is_some_and(|t| !t.is_empty())
            && (rectangle.2 <= 0. || rectangle.3 <= 0.)
        {
            return Err(format!(
                "text node {node} has an empty frame; publish text placement before drawing it"
            ));
        }
        display.push(Drawing {
            node,
            rectangle,
            paint: s.row::<Paint>(node).map(|(r, _)| *r),
            patterns: s
                .row::<exact_scene::BorderPattern>(node)
                .map_or(0, |(r, _)| r.styles),
            text,
            font: s
                .row::<Font>(node)
                .map(|(r, _)| *r)
                .or_else(|| s.row::<Heading>(node).map(|(h, _)| Font::new(node, h.size))),
            heading: s.row::<Heading>(node).map(|(h, _)| *h),
            colour: s.row::<TextColour>(node).map(|(r, _)| *r),
            drawn_by_role: kind.drawn_by_role().then_some(RoleDrawing {
                role: kind.role(),
                flags: record.flags,
            }),
            clip: s.scroll_clip(node).map_or(Clip::Unclipped, Clip::Rectangle),
        });
    }
    Ok(Read {
        revision: s.header.revision,
        accessibility,
        display,
        covered,
        owned,
    })
}

impl Read {
    /// Stable text of roles, names, window bounds, gates and the child relation.
    pub fn accessibility_text(&self) -> String {
        fn push_indent(out: &mut String, depth: usize) {
            const SPACES: &str = "                                ";
            let mut rem = depth * 2;
            while rem > 0 {
                let take = rem.min(SPACES.len());
                out.push_str(&SPACES[..take]);
                rem -= take;
            }
        }
        fn write(out: &mut String, nodes: &[Accessible], depth: usize) {
            for n in nodes {
                push_indent(out, depth);
                writeln!(
                    out,
                    "{} {:?} {:?} {:?} input={} reachable={}",
                    n.node, n.role, n.name, n.frame, n.takes_input, n.reachable
                )
                .unwrap();
                if let Some(level) = n.level {
                    push_indent(out, depth);
                    writeln!(out, "  level={level}").unwrap();
                }
                if n.platform_name {
                    push_indent(out, depth);
                    writeln!(out, "  name=platform").unwrap();
                }
                write(out, &n.children, depth + 1);
            }
        }
        let mut out = String::with_capacity(self.display.len().saturating_mul(96));
        write(&mut out, &self.accessibility, 0);
        out
    }

    /// Stable text, one node per line in paint order.
    pub fn display_text(&self) -> String {
        let mut out = String::with_capacity(self.display.len().saturating_mul(160));
        for d in &self.display {
            writeln!(
                out,
                "{} {:?} paint={:?} patterns={} text={:?} font={:?} colour={:?} role={:?} clip={:?}",
                d.node,
                d.rectangle,
                d.paint,
                d.patterns,
                d.text,
                d.font,
                d.colour,
                d.drawn_by_role,
                d.clip
            )
            .unwrap();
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
