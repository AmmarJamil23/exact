#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_text_tables::{
    grapheme_break_class, indic_conjunct_break, is_extended_pictographic, GraphemeBreakClass as G,
    IndicConjunctBreak as I,
};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct GraphemeState {
    previous: Option<G>,
    ri_odd: bool,
    linker: bool,
    pictographic: bool,
    pictographic_zwj: bool,
}
impl GraphemeState {
    /// Consumes one scalar and reports a boundary immediately before it.
    #[inline]
    pub fn advance(&mut self, ch: char) -> bool {
        use G::*;
        if matches!(ch, ' '..='~') {
            let split = self.previous != Some(Prepend);
            self.ri_odd = false;
            self.linker = false;
            self.pictographic_zwj = false;
            self.pictographic = false;
            self.previous = Some(Other);
            return split;
        }
        let current = grapheme_break_class(ch);
        let indic = indic_conjunct_break(ch);
        let pict = is_extended_pictographic(ch);
        let split = match (self.previous, current) {
            (None, _) => true,
            (Some(CR), LF) => false,
            (Some(Control | CR | LF), _) | (_, Control | CR | LF) => true,
            (Some(L), L | V | LV | LVT) | (Some(LV | V), V | T) | (Some(LVT | T), T) => false,
            (_, Extend | ZWJ | SpacingMark) | (Some(Prepend), _) => false,
            _ if self.linker && indic == I::Consonant => false,
            _ if self.pictographic_zwj && pict => false,
            (Some(RegionalIndicator), RegionalIndicator) => !self.ri_odd,
            _ => true,
        };
        self.ri_odd = current == RegionalIndicator && !self.ri_odd;
        self.linker = indic == I::Linker || (indic == I::Extend && self.linker);
        self.pictographic_zwj = self.pictographic && current == ZWJ;
        self.pictographic = pict || (current == Extend && self.pictographic);
        self.previous = Some(current);
        split
    }
}

/// Number of preceding scalars to replay from a known grapheme boundary.
/// Supply characters in reverse order, stopping at the start of the text
/// or another known boundary. A nonempty prefix always replays at least one.
pub fn restart_distance(mut before: impl Iterator<Item = char>) -> usize {
    let Some(mut right) = before.next() else {
        return 0;
    };
    let mut distance = 1;
    for left in before {
        // Assume every possible join across the pair. A preceding linker
        // or pictograph may still apply. A regional indicator on the
        // left may be the first of a pair. The other rules need only left.
        let mut state = GraphemeState {
            linker: true,
            pictographic: true,
            ..Default::default()
        };
        state.advance(left);
        if state.advance(right) {
            break;
        }
        right = left;
        distance += 1;
    }
    distance
}

/// Compact grapheme-cluster boundaries. Pure ASCII without `\r` has a boundary
/// at every byte offset `0..=len` without allocating a `Vec<usize>`.
pub(crate) enum GraphemeBounds {
    EveryByte(usize),
    Explicit(Vec<usize>),
}

impl GraphemeBounds {
    #[inline]
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::EveryByte(len) => len + 1,
            Self::Explicit(bounds) => bounds.len(),
        }
    }

    #[inline]
    pub(crate) fn contains(&self, byte: usize) -> bool {
        match self {
            Self::EveryByte(len) => byte <= *len,
            Self::Explicit(bounds) => bounds.binary_search(&byte).is_ok(),
        }
    }
}

pub fn boundaries(text: &str) -> Vec<usize> {
    match crate::work::finish(boundary_steps_compact(
        text,
        0,
        None,
        &mut Default::default(),
    )) {
        GraphemeBounds::EveryByte(len) => (0..=len).collect(),
        GraphemeBounds::Explicit(bounds) => bounds,
    }
}

/// The boundaries of `text`, which has `scalars` characters or fewer: the list takes its
/// room once, so a boundary written moves none before it.
pub(crate) async fn boundary_steps_compact(
    text: &str,
    scalars: usize,
    known_ascii: Option<bool>,
    work: &mut crate::work::Work,
) -> GraphemeBounds {
    let ascii = match known_ascii {
        Some(a) => a,
        None => crate::work::is_ascii(text, work).await,
    };
    let bytes = text.as_bytes();
    if ascii {
        let mut cr_chunk = None;
        for (n, chunk) in bytes.chunks(256).enumerate() {
            charge_chunk!(work, chunk.len());
            if chunk.contains(&b'\r') {
                cr_chunk = Some(n);
                break;
            }
        }
        let Some(first_cr) = cr_chunk else {
            return GraphemeBounds::EveryByte(bytes.len());
        };
        let mut bounds = Vec::with_capacity(bytes.len() + 1);
        bounds.extend(0..first_cr * 256);
        for (n, chunk) in bytes.chunks(256).enumerate().skip(first_cr) {
            if n > first_cr {
                charge_chunk!(work, chunk.len());
            }
            let base = n * 256;
            for (k, &b) in chunk.iter().enumerate() {
                let i = base + k;
                if !(b == b'\n' && i > 0 && bytes[i - 1] == b'\r') {
                    bounds.push(i);
                }
            }
        }
        bounds.push(bytes.len());
        return GraphemeBounds::Explicit(bounds);
    }
    let mut state = GraphemeState::default();
    let mut bounds = Vec::with_capacity(scalars + 1);
    for (i, c) in text.char_indices() {
        charge!(work);
        if state.advance(c) {
            bounds.push(i);
        }
    }
    bounds.push(text.len());
    GraphemeBounds::Explicit(bounds)
}

#[cfg(test)]
#[path = "grapheme_tests.rs"]
mod tests;
