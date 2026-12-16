//! Software redraw for two shared buffers (LLP 1231 D6).
use crate::{
    paint::{Quad, GROUND},
    Frame,
};
use std::ops::Range;

#[cfg(test)]
mod tests;

/// The pool owns the history. A resize or scale change starts with no known pixels.
#[derive(Default)]
pub(crate) struct Rows {
    pub(crate) next: Vec<Quad>,
    shown: Vec<Quad>,
    pending: [Range<u32>; 2],
}

fn include(span: &mut Range<u32>, other: Range<u32>) {
    if Range::is_empty(span) {
        *span = other;
    } else if !other.is_empty() {
        span.start = span.start.min(other.start);
        span.end = span.end.max(other.end);
    }
}

impl Rows {
    /// Cover both the old and new ink. An unchanged suffix can overlay the
    /// changed ink, so it participates in replay even though it adds no rows.
    fn changed(&self, height: u32) -> Range<u32> {
        if self.shown.is_empty() || self.next.is_empty() {
            return 0..height;
        }
        let prefix = self
            .shown
            .iter()
            .zip(&self.next)
            .take_while(|(a, b)| a == b)
            .count();
        let (old, new) = (&self.shown[prefix..], &self.next[prefix..]);
        let suffix = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let mut rows = 0..0;
        for q in old[..old.len() - suffix]
            .iter()
            .chain(&new[..new.len() - suffix])
        {
            let r = q.clip;
            include(&mut rows, r.y as u32..(r.y + r.h) as u32);
        }
        rows
    }

    /// Render consecutive full-width rows so the pool takes one contiguous write.
    /// A command that required CPU fallback already supplied the complete image.
    pub(crate) fn paint(&mut self, slot: usize, frame: &mut Frame) -> u32 {
        let changed = self.changed(frame.height);
        for pending in &mut self.pending {
            include(pending, changed.clone());
        }
        let rows = std::mem::take(&mut self.pending[slot]);
        std::mem::swap(&mut self.next, &mut self.shown);
        self.next.clear();
        if self.shown.is_empty() || rows.is_empty() {
            frame.height = rows.end - rows.start;
            return rows.start;
        }
        let mut commands = &self.shown[..];
        let mut ground = GROUND;
        let first = commands[0];
        if first.clip == frame.bounds()
            && first.glyph.is_none()
            && first.radius == 0
            && first.rgba & 255 == 255
        {
            ground = first.rgba;
            commands = &commands[1..];
        }
        *frame = Frame::new(frame.width, rows.end - rows.start, ground);
        for mut q in commands.iter().copied() {
            q.clip.y -= rows.start as i32;
            if q.clip.y < frame.height as i32 && q.clip.y + q.clip.h > 0 {
                q.rect.y -= rows.start as i32;
                q.rasterize(frame);
            }
        }
        rows.start
    }
}
