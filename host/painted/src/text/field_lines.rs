//! An editable width shares longer hard lines and packs short ones together. The
//! paragraph's visual lines keep global ranges; a painter reads one slice.
use super::{LayoutGlyph, LayoutLine, Lines};
use crate::text::shaping::HardLine;
use std::collections::HashSet;
use std::mem::{size_of, take};
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, OnceLock};

/// Positioned glyphs in visual order. A field width shares its hard lines.
#[derive(Clone, Debug, Default)]
pub struct Glyphs {
    flat: Vec<LayoutGlyph>,
    field: Option<Box<FieldLines>>,
}

impl From<Vec<LayoutGlyph>> for Glyphs {
    fn from(flat: Vec<LayoutGlyph>) -> Self {
        Self { flat, field: None }
    }
}

impl Glyphs {
    pub fn len(&self) -> usize {
        self.field.as_ref().map_or(self.flat.len(), |f| f.len)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(super) fn line(&self, line: &LayoutLine) -> &[LayoutGlyph] {
        #[cfg(test)]
        super::GLYPH_READS.set(super::GLYPH_READS.get() + 1);
        let (a, b) = (line.glyphs.0 as usize, line.glyphs.1 as usize);
        self.slice(line.hard as usize, a, b)
    }

    pub(in crate::text) fn same_line(
        &self,
        line: &LayoutLine,
        old: &Self,
        other: &LayoutLine,
    ) -> bool {
        if line.glyph_count() != other.glyph_count() {
            return false;
        }
        if line.glyph_count() == 0 {
            return true;
        }
        if let (Some(a), Some(b)) = (&self.field, &old.field) {
            let (x, block) = a.block(line.hard as usize, line.glyphs.0 as usize);
            let (y, prior) = b.block(other.hard as usize, other.glyphs.0 as usize);
            if Arc::ptr_eq(block, prior) {
                return line.glyphs.0 as usize - x == other.glyphs.0 as usize - y;
            }
        }
        self.line(line) == old.line(other)
    }

    fn slice(&self, hard: usize, a: usize, b: usize) -> &[LayoutGlyph] {
        if a == b {
            return &[];
        }
        if let Some(field) = &self.field {
            let (start, block) = field.block(hard, a);
            &block.glyphs[a - start..b - start]
        } else {
            &self.flat[a..b]
        }
    }

    pub(super) fn bytes(&self) -> usize {
        self.flat.capacity() * size_of::<LayoutGlyph>()
            + self.field.as_ref().map_or(0, |f| {
                f.bytes
                    + f.by_hard.capacity() * size_of::<u32>()
                    + f.blocks.capacity() * size_of::<(usize, Arc<Block>)>()
                    + size_of::<FieldLines>()
                    + f.flat
                        .get()
                        .map_or(0, |g| g.capacity() * size_of::<LayoutGlyph>())
            })
    }

    pub(in crate::text) fn previously_counted_bytes<S: std::hash::BuildHasher>(
        &self,
        seen: &mut HashSet<*const Block, S>,
    ) -> usize {
        self.field.as_ref().map_or(0, |f| {
            f.blocks
                .iter()
                .filter(|(_, b)| Arc::strong_count(b) > 1 && !seen.insert(Arc::as_ptr(b)))
                .map(|(_, b)| b.bytes())
                .sum()
        })
    }
}

// Callers asking for the whole contiguous vector get it once. Paint, hit
// testing and field layout read the slices directly.
impl Deref for Glyphs {
    type Target = Vec<LayoutGlyph>;
    fn deref(&self) -> &Self::Target {
        match &self.field {
            Some(field) => field.flat.get_or_init(|| field.contiguous()),
            None => &self.flat,
        }
    }
}

impl DerefMut for Glyphs {
    fn deref_mut(&mut self) -> &mut Self::Target {
        if let Some(mut field) = self.field.take() {
            self.flat = field.flat.take().unwrap_or_else(|| field.contiguous());
        }
        &mut self.flat
    }
}

impl<'a> IntoIterator for &'a Glyphs {
    type Item = &'a LayoutGlyph;
    type IntoIter = std::slice::Iter<'a, LayoutGlyph>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a> IntoIterator for &'a mut Glyphs {
    type Item = &'a mut LayoutGlyph;
    type IntoIter = std::slice::IterMut<'a, LayoutGlyph>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

#[derive(Debug)]
pub(in crate::text) struct Block {
    glyphs: Vec<LayoutGlyph>,
    faces: Vec<u16>,
}

impl Block {
    fn new(glyphs: Vec<LayoutGlyph>) -> Self {
        let mut faces = Vec::new();
        let mut last = None;
        for glyph in &glyphs {
            if last != Some(glyph.face) && !faces.contains(&glyph.face) {
                faces.push(glyph.face);
            }
            last = Some(glyph.face);
        }
        Self { glyphs, faces }
    }

    fn bytes(&self) -> usize {
        size_of::<Self>()
            + self.glyphs.capacity() * size_of::<LayoutGlyph>()
            + self.faces.capacity() * size_of::<u16>()
    }
}

#[derive(Clone, Debug, Default)]
pub(in crate::text) struct FieldLines {
    blocks: Vec<(usize, Arc<Block>)>,
    // Short lines can share a block and empty lines have no glyphs to look up.
    by_hard: Vec<u32>,
    short: Vec<LayoutGlyph>,
    len: usize,
    bytes: usize,
    flat: OnceLock<Vec<LayoutGlyph>>,
}

// Copying a handful of glyphs costs less space than a separate shared block.
const SHORT_LINE: usize = 8;

impl FieldLines {
    fn block(&self, hard: usize, at: usize) -> &(usize, Arc<Block>) {
        let entry = &self.blocks[self.by_hard[hard] as usize];
        debug_assert!(entry.0 <= at && at - entry.0 < entry.1.glyphs.len());
        entry
    }

    fn start_line(&mut self, count: usize) {
        if count > SHORT_LINE {
            self.flush_short();
        }
        self.by_hard.push(self.blocks.len() as u32);
    }

    fn flush_short(&mut self) {
        if !self.short.is_empty() {
            let start = self.len - self.short.len();
            self.short.shrink_to_fit();
            let block = Arc::new(Block::new(take(&mut self.short)));
            self.bytes += block.bytes();
            self.blocks.push((start, block));
        }
    }

    fn contiguous(&self) -> Vec<LayoutGlyph> {
        let mut all = Vec::with_capacity(self.len);
        for (_, block) in &self.blocks {
            all.extend_from_slice(&block.glyphs);
        }
        all
    }

    fn push(&mut self, block: Arc<Block>) {
        let start = self.len;
        self.len += block.glyphs.len();
        self.bytes += block.bytes();
        self.blocks.push((start, block));
    }

    pub(in crate::text) fn extracted(&mut self, out: &mut Lines, first_visual: usize) {
        for line in &mut out.lines[first_visual..] {
            line.glyphs.0 += self.len as u32;
            line.glyphs.1 += self.len as u32;
        }
        self.start_line(out.glyphs.flat.len());
        if out.glyphs.flat.len() <= SHORT_LINE {
            self.len += out.glyphs.flat.len();
            self.short.append(&mut out.glyphs.flat);
        } else {
            self.push(Arc::new(Block::new(take(&mut out.glyphs.flat))));
        }
    }

    pub(in crate::text) fn reuse(
        &mut self,
        out: &mut Lines,
        old: &Lines,
        from: usize,
        (to, hard): (usize, &HardLine),
        cursor: &mut usize,
        faces: &mut Vec<Option<u16>>,
    ) {
        if old
            .lines
            .get(*cursor)
            .is_none_or(|l| l.hard as usize != from)
        {
            *cursor = old.lines.partition_point(|l| (l.hard as usize) < from);
        }
        let first = *cursor;
        while old
            .lines
            .get(*cursor)
            .is_some_and(|l| l.hard as usize == from)
        {
            *cursor += 1;
        }
        let lines = &old.lines[first..*cursor];
        let start = lines[0].glyphs.0;
        for line in lines {
            let (a, b) = line.glyphs;
            out.lines.push(LayoutLine {
                hard: to as u32,
                run_base: hard.run_base,
                glyphs: (self.len as u32 + (a - start), self.len as u32 + (b - start)),
                ..*line
            });
        }
        if let Some(metrics) = old.field_metrics.get(first..*cursor) {
            out.field_metrics
                .resize(out.lines.len() - metrics.len(), None);
            out.field_metrics.extend_from_slice(metrics);
        }
        let (a, b) = (start as usize, lines.last().unwrap().glyphs.1 as usize);
        faces.resize(old.faces.len(), None);
        let mut face = |id: u16| {
            let i = id as usize;
            *faces[i].get_or_insert_with(|| out.face(old.faces[i].clone()))
        };
        self.start_line(b - a);
        if b - a <= SHORT_LINE {
            self.short
                .extend(old.glyphs.slice(from, a, b).iter().map(|g| LayoutGlyph {
                    face: face(g.face),
                    ..*g
                }));
            self.len += b - a;
            return;
        }
        let block = match &old.glyphs.field {
            Some(field) => field.block(from, a).1.clone(),
            None => Arc::new(Block::new(old.glyphs.flat[a..b].to_vec())),
        };
        let mut remap = false;
        for &id in &block.faces {
            remap |= face(id) != id;
        }
        if remap {
            let mut glyphs = block.glyphs.clone();
            for g in &mut glyphs {
                g.face = faces[g.face as usize].unwrap();
            }
            self.push(Arc::new(Block::new(glyphs)));
        } else {
            self.push(block);
        }
    }

    pub(in crate::text) fn finish(mut self) -> Glyphs {
        if self.blocks.is_empty() {
            self.short.shrink_to_fit();
            return self.short.into();
        }
        self.flush_short();
        Glyphs {
            flat: Vec::new(),
            field: Some(Box::new(self)),
        }
    }
}
