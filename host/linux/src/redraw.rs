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

    /// The caller commits and acknowledges the new frame only after this succeeds.
    pub(crate) fn transfer(
        &mut self,
        slot: usize,
        frame: &mut Frame,
        previous: Option<&mut Frame>,
        send: impl FnOnce(&Frame, Range<u32>) -> Result<(), String>,
    ) -> Result<Range<u32>, String> {
        let changed = self.changed(frame.height);
        for pending in &mut self.pending {
            include(pending, changed.clone());
        }
        let rows = self.pending[slot].clone();
        if self.next.is_empty() {
            // CPU fallback already supplied a complete frame.
            send(frame, rows.clone())?;
        } else if self.shown.is_empty() {
            repaint(frame, &self.next, &rows);
            send(frame, rows.clone())?;
        } else {
            let displayed = previous.expect("a command list has a displayed frame");
            repaint(displayed, &self.next, &rows);
            if let Err(error) = send(displayed, rows.clone()) {
                // The previous commands can restore the original pixels without a backup.
                repaint(displayed, &self.shown, &rows);
                return Err(error);
            }
            std::mem::swap(frame, displayed);
        }
        self.pending[slot] = 0..0;
        std::mem::swap(&mut self.next, &mut self.shown);
        self.next.clear();
        Ok(rows)
    }
}

fn repaint(frame: &mut Frame, mut commands: &[Quad], rows: &Range<u32>) {
    if rows.is_empty() {
        return;
    }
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
    let band = crate::Rect {
        y: rows.start as i32,
        h: rows.len() as i32,
        ..frame.bounds()
    };
    if frame.pixels.is_empty() {
        *frame = Frame::new(frame.width, frame.height, ground);
    } else {
        frame.fill(
            band,
            crate::frame::SQUARE,
            crate::frame::Clip::to(band),
            ground,
        );
    }
    for q in commands {
        let clip = q.clip.intersect(band);
        if !clip.is_empty() {
            Quad { clip, ..*q }.rasterize(frame);
        }
    }
}
