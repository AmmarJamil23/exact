//! UAX #9. Scalar indices address the resolution arrays; checkpoints use UTF-8 bytes.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use core::ops::Range;
use exact_layout::{Direction, UnicodeBidi};
use exact_text_tables::{bidi_bracket, bidi_class, BidiBracketType, BidiClass as C};
use C::*;
mod sequence;
fn isolate(c: C) -> bool {
    matches!(c, LRI | RLI | FSI)
}
fn removed(c: C) -> bool {
    matches!(c, LRE | RLE | LRO | RLO | PDF | BN)
}
fn direction(level: u8) -> C {
    if level & 1 == 0 {
        L
    } else {
        R
    }
}
pub fn controls(mode: UnicodeBidi, dir: Direction) -> (&'static str, &'static str) {
    let rtl = dir == Direction::Rtl;
    match mode {
        UnicodeBidi::Normal => ("", ""),
        UnicodeBidi::Plaintext => ("\u{2068}", "\u{2069}"),
        UnicodeBidi::Embed => (if rtl { "\u{202b}" } else { "\u{202a}" }, "\u{202c}"),
        UnicodeBidi::Isolate => (if rtl { "\u{2067}" } else { "\u{2066}" }, "\u{2069}"),
        UnicodeBidi::BidiOverride => (if rtl { "\u{202e}" } else { "\u{202d}" }, "\u{202c}"),
        UnicodeBidi::IsolateOverride => (
            if rtl {
                "\u{2068}\u{202e}"
            } else {
                "\u{2068}\u{202d}"
            },
            "\u{202c}\u{2069}",
        ),
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    pub byte: usize,
    pub base: u8,
    pub strong: C,
    pub level: u8,
    pub resolved: C,
}
impl Checkpoint {
    fn new(byte: usize, base: u8, strong: C, level: u8, resolved: C) -> Self {
        Self {
            byte,
            base,
            strong,
            level,
            resolved,
        }
    }
    /// Checkpoints exist only with empty nested stacks and no pending lookahead.
    pub fn compatible(&self, other: &Self) -> bool {
        (self.base, self.strong, self.level, self.resolved)
            == (other.base, other.strong, other.level, other.resolved)
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paragraph {
    pub base: u8,
    pub original: Vec<C>,
    pub classes: Vec<C>,
    pub levels: Vec<Option<u8>>,
    pub checkpoints: Vec<Checkpoint>,
}
#[derive(Debug, Default, PartialEq, Eq)]
pub struct VisualLine {
    pub levels: Vec<Option<u8>>,
    pub order: Vec<usize>,
}
impl Paragraph {
    pub(crate) fn empty(base: u8) -> Self {
        Self {
            base,
            ..Self::default()
        }
    }

    /// Returns the resolved embedding level for cell `i`, supporting compacted
    /// uniform-LTR paragraphs where `levels` is omitted.
    #[inline]
    pub fn level(&self, i: usize) -> Option<u8> {
        if self.levels.is_empty() {
            Some(self.base)
        } else {
            self.levels.get(i).copied().flatten()
        }
    }

    /// Compacts retained bidi arrays after itemization: drops `classes` (unused
    /// after resolution) and `checkpoints` (unless editable), and omits `levels`
    /// and `original` when every cell has uniform LTR level 0 with no mixed base.
    pub(crate) fn compact(&mut self, keep_checkpoints: bool, uniform_ltr_base: bool) {
        self.classes = Vec::new();
        if !keep_checkpoints {
            self.checkpoints = Vec::new();
        }
        if uniform_ltr_base && self.base == 0 && self.levels.iter().all(|&l| l == Some(0)) {
            self.levels = Vec::new();
            self.original = Vec::new();
        }
    }

    pub fn line(&self, range: Range<usize>) -> VisualLine {
        self.line_with_base(range, self.base)
    }
    pub fn line_with_base(&self, range: Range<usize>, base: u8) -> VisualLine {
        let mut job = VisualOrder::new(range, base, None);
        while !job.step(self) {}
        job.result
    }
}

#[derive(Default)]
enum VisualPhase {
    #[default]
    Reset,
    Gather,
    FindRun,
    ExtendRun {
        start: usize,
    },
    ReverseRun {
        left: usize,
        right: usize,
        next: usize,
    },
}

#[derive(Default)]
pub(crate) struct VisualOrder {
    range: Range<usize>,
    base: u8,
    hyphen: Option<(usize, u8)>,
    reset: bool,
    keep_spaces: bool,
    level: u8,
    lowest_odd: u8,
    phase: VisualPhase,
    cursor: usize,
    /// Give each character X9 removed a paint position (the painter's
    /// order); the algorithm's own visual line leaves them out.
    paint_positions: bool,
    /// A removed character is painted at the level of the cell after it.
    beside_next: bool,
    /// Cells from here to the line's end are white space and out-of-flow
    /// places, which do not end the line's trailing white space.
    places: usize,
    /// The search for the level a removed character takes from the
    /// character before it: the lowest cell it has read, and whether that
    /// cell has a level. The removed characters before this one share it.
    seek: Option<(usize, bool)>,
    /// Cells that search has read.
    #[cfg(test)]
    level_reads: usize,
    /// The seed for its step bound: the search run to its end in one step.
    #[cfg(test)]
    whole_seek: bool,
    pub(crate) result: VisualLine,
}

impl VisualOrder {
    pub(crate) fn new(range: Range<usize>, base: u8, hyphen: Option<(usize, u8)>) -> Self {
        Self::with_buffers(range, base, hyphen, Vec::new(), Vec::new())
    }

    pub(crate) fn with_buffers(
        range: Range<usize>,
        base: u8,
        hyphen: Option<(usize, u8)>,
        mut levels: Vec<Option<u8>>,
        mut order: Vec<usize>,
    ) -> Self {
        let len = range.len();
        levels.clear();
        levels.reserve_exact(len);
        order.clear();
        order.reserve_exact(len);
        Self {
            range,
            base,
            hyphen,
            reset: true,
            lowest_odd: 126,
            cursor: len,
            beside_next: true,
            places: usize::MAX,
            result: VisualLine { levels, order },
            ..Self::default()
        }
    }

    /// The painter's order: a removed character keeps a paint position.
    pub(crate) fn with_paint_positions(mut self, beside_next: bool) -> Self {
        self.paint_positions = true;
        self.beside_next = beside_next;
        self
    }

    /// The line ends in white space and out-of-flow places from this cell on.
    pub(crate) fn with_trailing_places(mut self, from: usize) -> Self {
        self.places = from;
        self
    }

    /// A break inside a preserved text item keeps its spaces in visual order.
    pub(crate) fn with_kept_spaces(mut self, keep: bool) -> Self {
        self.keep_spaces = keep;
        self
    }

    /// Advances by one level visit or one exchange in visual order.
    pub(crate) fn step(&mut self, paragraph: &Paragraph) -> bool {
        use VisualPhase::*;
        let levels = &mut self.result.levels;
        let order = &mut self.result.order;
        match self.phase {
            Reset if paragraph.levels.is_empty() && self.base == 0 => {
                // Compacted uniform-LTR paragraph: every cell has level 0.
                while self.cursor > 0 {
                    let i = self.range.start + self.cursor - 1;
                    let mut level = Some(0);
                    if let Some((_, resolved)) = self.hyphen.filter(|&(cell, _)| cell == i) {
                        level = Some(resolved);
                    }
                    self.cursor -= 1;
                    levels.push(level);
                }
                self.phase = Gather;
            }
            Reset if self.cursor > 0 => {
                let i = self.range.start + self.cursor - 1;
                let mut level = paragraph.levels[i];
                if let Some((_, resolved)) = self.hyphen.filter(|&(cell, _)| cell == i) {
                    level = Some(resolved);
                }
                if level.is_none() && self.paint_positions {
                    // A character X9 removed (a word joiner holding an empty
                    // box's place, an untaken soft hyphen, an explicit
                    // embedding control) keeps a paint position beside the
                    // cell after it on the line, at that cell's level. The
                    // last on its line is at the paragraph's level when the
                    // line's trailing white space is its neighbour, and at
                    // the level of the character before it otherwise (UAX
                    // #9 §5.2).
                    level = if i + 1 < self.range.end && self.beside_next {
                        levels.last().copied().flatten().or(Some(self.base))
                    } else if self.reset {
                        Some(self.base)
                    } else {
                        // A search back from the cell, one cell a step.
                        let (mut at, mut found) =
                            self.seek.filter(|&(at, _)| at < i).unwrap_or((i, false));
                        while !found && at > self.range.start {
                            at -= 1;
                            found = paragraph.levels[at].is_some();
                            self.seek = Some((at, found));
                            #[cfg(test)]
                            {
                                self.level_reads += 1;
                                if self.whole_seek {
                                    continue;
                                }
                            }
                            if !found && at > self.range.start {
                                return false;
                            }
                        }
                        match found {
                            true => paragraph.levels[at],
                            false => Some(self.base),
                        }
                    };
                } else if level.is_some() {
                    let c = paragraph.original[i];
                    if matches!(c, B | S) {
                        self.reset = true;
                        level = Some(self.base);
                    } else if matches!(c, WS | FSI | RLI | LRI | PDI) {
                        if self.reset && !(c == WS && self.keep_spaces) {
                            level = Some(self.base);
                        }
                    } else if i < self.places {
                        self.reset = false;
                    }
                }
                self.cursor -= 1;
                levels.push(level);
            }
            Reset => self.phase = Gather,
            Gather if self.cursor < self.range.len() => {
                let i = self.cursor;
                let j = levels.len() - 1 - i;
                if i < j {
                    levels.swap(i, j);
                }
                if let Some(level) = levels[i] {
                    order.push(self.range.start + i);
                    self.level = self.level.max(level);
                    if level % 2 == 1 {
                        self.lowest_odd = self.lowest_odd.min(level);
                    }
                }
                self.cursor += 1;
            }
            Gather => {
                if self.level < self.lowest_odd {
                    return true;
                }
                self.phase = FindRun;
                self.cursor = 0;
            }
            FindRun => {
                if self.cursor == order.len() {
                    if self.level == self.lowest_odd {
                        return true;
                    }
                    self.level -= 1;
                    self.cursor = 0;
                } else if levels[order[self.cursor] - self.range.start] >= Some(self.level) {
                    self.phase = ExtendRun { start: self.cursor };
                    self.cursor += 1;
                } else {
                    self.cursor += 1;
                }
            }
            ExtendRun { start } => {
                if self.cursor < order.len()
                    && levels[order[self.cursor] - self.range.start] >= Some(self.level)
                {
                    self.cursor += 1;
                } else {
                    self.phase = ReverseRun {
                        left: start,
                        right: self.cursor - 1,
                        next: self.cursor,
                    };
                }
            }
            ReverseRun { left, right, next } => {
                if left < right {
                    order.swap(left, right);
                    self.phase = ReverseRun {
                        left: left + 1,
                        right: right - 1,
                        next,
                    };
                } else {
                    self.cursor = next;
                    self.phase = FindRun;
                }
            }
        }
        false
    }
}

#[derive(Clone, Copy)]
struct Status {
    level: u8,
    override_dir: Option<C>,
    isolate: bool,
}
/// Resolve one P1 paragraph, including its optional terminal separator. None selects P2/P3.
pub fn resolve(text: &str, base: Option<u8>) -> Paragraph {
    crate::work::finish(resolve_steps(
        text,
        base,
        None,
        true,
        false,
        &mut Default::default(),
    ))
}
pub fn resume(text: &str, checkpoint: &Checkpoint) -> Paragraph {
    crate::work::finish(resolve_steps(
        text,
        None,
        Some(checkpoint),
        true,
        false,
        &mut Default::default(),
    ))
}
const ASCII_BIDI: [C; 128] = [
    BN, BN, BN, BN, BN, BN, BN, BN, BN, S, B, S, WS, B, BN, BN, // 0x00..=0x0F
    BN, BN, BN, BN, BN, BN, BN, BN, BN, BN, BN, BN, B, B, B, S, // 0x10..=0x1F
    WS, ON, ON, ET, ET, ET, ON, ON, ON, ON, ON, ES, CS, ES, CS, CS, // 0x20..=0x2F
    EN, EN, EN, EN, EN, EN, EN, EN, EN, EN, CS, ON, ON, ON, ON, ON, // 0x30..=0x3F
    ON, L, L, L, L, L, L, L, L, L, L, L, L, L, L, L, // 0x40..=0x4F
    L, L, L, L, L, L, L, L, L, L, L, ON, ON, ON, ON, ON, // 0x50..=0x5F
    ON, L, L, L, L, L, L, L, L, L, L, L, L, L, L, L, // 0x60..=0x6F
    L, L, L, L, L, L, L, L, L, L, L, ON, ON, ON, ON, BN, // 0x70..=0x7F
];

#[inline]
pub(crate) fn is_non_bn_ascii(b: u8) -> bool {
    b < 128 && ASCII_BIDI[b as usize] != BN
}

#[inline]
pub(crate) fn ascii_bidi_bracket(b: u8) -> Option<(u8, BidiBracketType)> {
    match b {
        b'(' => Some((b')', BidiBracketType::Open)),
        b')' => Some((b'(', BidiBracketType::Close)),
        b'[' => Some((b']', BidiBracketType::Open)),
        b']' => Some((b'[', BidiBracketType::Close)),
        b'{' => Some((b'}', BidiBracketType::Open)),
        b'}' => Some((b'{', BidiBracketType::Close)),
        _ => None,
    }
}

pub(crate) async fn resolve_steps(
    text: &str,
    requested: Option<u8>,
    seed: Option<&Checkpoint>,
    want_checkpoints: bool,
    compact_pure_ltr: bool,
    work: &mut crate::work::Work,
) -> Paragraph {
    let requested = seed.map(|c| c.base).or(requested);
    let restart = seed.map(|c| c.strong);
    let mut pure_ltr = requested != Some(1) && !matches!(restart, Some(R | AL));
    let emit_checkpoints = want_checkpoints && requested.is_some();
    let ascii = crate::work::is_ascii(text, work).await;
    if compact_pure_ltr && !emit_checkpoints && pure_ltr {
        let mut all_ltr = true;
        if ascii {
            for chunk in text.as_bytes().chunks(256) {
                charge_chunk!(work, chunk.len());
                if !chunk
                    .iter()
                    .all(|&b| matches!(ASCII_BIDI[b as usize], L | EN | ES | ET | CS | WS | ON | S))
                {
                    all_ltr = false;
                    break;
                }
            }
        } else {
            for ch in text.chars() {
                charge!(work);
                let c = if ch.is_ascii() {
                    ASCII_BIDI[ch as usize]
                } else {
                    bidi_class(ch)
                };
                if !matches!(c, L | EN | ES | ET | CS | WS | ON | S | NSM) {
                    all_ltr = false;
                    break;
                }
            }
        }
        if all_ltr {
            return Paragraph::empty(0);
        }
    }
    let mut original = Vec::with_capacity(text.len());
    let mut chars;
    let mut has_explicit = false;
    let mut first_strong = None;
    if ascii {
        let bytes = text.as_bytes();
        for chunk in bytes.chunks(256) {
            charge_chunk!(work, chunk.len());
            for &b in chunk {
                let c = ASCII_BIDI[b as usize];
                if pure_ltr && !matches!(c, L | EN | ES | ET | CS | WS | ON | S) {
                    pure_ltr = false;
                }
                if matches!(c, BN | B) {
                    has_explicit = true;
                } else if first_strong.is_none() && c == L {
                    first_strong = Some(L);
                }
                original.push(c);
            }
        }
        if pure_ltr {
            return resolve_pure_ltr_ascii_steps(bytes, original, emit_checkpoints, work).await;
        }
        chars = Vec::with_capacity(bytes.len());
        for chunk in bytes.chunks(256) {
            charge_chunk!(work, chunk.len());
            chars.extend(chunk.iter().map(|&b| b as char));
        }
    } else {
        chars = Vec::with_capacity(text.len());
        for ch in text.chars() {
            charge!(work);
            let c = if ch.is_ascii() {
                ASCII_BIDI[ch as usize]
            } else {
                bidi_class(ch)
            };
            if pure_ltr && !matches!(c, L | EN | ES | ET | CS | WS | ON | S) {
                pure_ltr = false;
            }
            if matches!(
                c,
                RLE | RLO | RLI | LRE | LRO | LRI | FSI | PDF | PDI | BN | B
            ) {
                has_explicit = true;
            } else if !has_explicit && first_strong.is_none() && matches!(c, L | R | AL) {
                first_strong = Some(c);
            }
            chars.push(ch);
            original.push(c);
        }
    }
    let n = chars.len();
    if !has_explicit {
        let base = if pure_ltr {
            0
        } else {
            requested.unwrap_or(u8::from(matches!(first_strong, Some(R | AL))))
        };
        assert!(base <= 1);
        let (classes, levels) = if pure_ltr {
            (
                crate::work::filled(work, L, n).await,
                crate::work::filled(work, Some(0), n).await,
            )
        } else {
            let mut types = crate::work::copied(work, &original).await;
            let dir = direction(base);
            sequence::resolve_in_place(
                &mut types,
                None,
                &original,
                &chars,
                base,
                (dir, restart.unwrap_or(dir)),
                work,
            )
            .await;
            let levels = crate::work::collect(
                work,
                types.iter().map(|&c| {
                    Some(
                        base + match (base & 1, c) {
                            (0, R) | (1, L | EN | AN) => 1,
                            (0, EN | AN) => 2,
                            _ => 0,
                        },
                    )
                }),
            )
            .await;
            (types, levels)
        };
        let checkpoints = if emit_checkpoints {
            collect_flat_checkpoints(&chars, &original, &classes, &levels, base, work).await
        } else {
            Vec::new()
        };
        return Paragraph {
            base,
            levels,
            classes,
            original,
            checkpoints,
        };
    }
    // A table as long as the paragraph takes its room once and is filled or copied a
    // bounded part a charge (`work::filled`, `work::copied`), so no poll grows with it.
    let mut types = crate::work::copied(work, &original).await;
    let mut mate = crate::work::filled(work, None, n).await;
    let mut inner: Vec<usize> = vec![];
    let mut fsi = crate::work::filled(work, None, n).await;
    let mut first = None;
    for (i, &c) in original.iter().enumerate() {
        charge!(work);
        if isolate(c) {
            inner.push(i)
        } else if c == PDI {
            if let Some(j) = inner.pop() {
                mate[j] = Some(i)
            }
        } else if matches!(c, L | R | AL) {
            let slot = inner.last().map_or(&mut first, |&j| &mut fsi[j]);
            slot.get_or_insert(c);
        }
    }
    let base = requested.unwrap_or(u8::from(matches!(first, Some(R | AL))));
    assert!(base <= 1);
    let mut levels = crate::work::filled(work, base, n).await;
    let mut stack = vec![Status {
        level: base,
        override_dir: None,
        isolate: false,
    }];
    let (mut overflow_iso, mut overflow_embed, mut valid_iso) = (0, 0, 0);
    let mut checkpoints = Vec::with_capacity(if emit_checkpoints { n } else { 0 });
    let mut brackets = ['\0'; 63];
    let mut blen = 0usize;
    let mut bracket_overflow = false;
    let mut byte = 0;
    for (i, &c) in original.iter().enumerate() {
        charge!(work);
        let top = *stack.last().unwrap();
        levels[i] = top.level;
        match c {
            RLE | RLO | RLI | LRE | LRO | LRI | FSI => {
                let iso = isolate(c);
                if iso {
                    types[i] = top.override_dir.unwrap_or(c)
                }
                let rtl =
                    matches!(c, RLE | RLO | RLI) || (c == FSI && matches!(fsi[i], Some(R | AL)));
                let next = if rtl {
                    (top.level + 1) | 1
                } else {
                    (top.level + 2) & !1
                };
                if next <= 125 && overflow_iso == 0 && overflow_embed == 0 {
                    stack.push(Status {
                        level: next,
                        isolate: iso,
                        override_dir: match c {
                            RLO => Some(R),
                            LRO => Some(L),
                            _ => None,
                        },
                    });
                    if iso {
                        valid_iso += 1
                    }
                } else if iso {
                    overflow_iso += 1
                } else if overflow_iso == 0 {
                    overflow_embed += 1
                }
            }
            PDI => {
                if overflow_iso > 0 {
                    overflow_iso -= 1
                } else if valid_iso > 0 {
                    overflow_embed = 0;
                    while !stack.pop().unwrap().isolate {}
                    valid_iso -= 1
                }
                let top = *stack.last().unwrap();
                levels[i] = top.level;
                types[i] = top.override_dir.unwrap_or(c);
            }
            PDF => {
                if overflow_iso == 0 {
                    if overflow_embed > 0 {
                        overflow_embed -= 1
                    } else if stack.len() > 1 && !top.isolate {
                        stack.pop();
                    }
                }
            }
            B => levels[i] = base,
            BN => (),
            _ => types[i] = top.override_dir.unwrap_or(c),
        }
        if emit_checkpoints {
            byte += chars[i].len_utf8();
            if !bracket_overflow && stack.len() == 1 && overflow_iso == 0 && overflow_embed == 0 {
                step_char_bracket(&mut brackets, &mut blen, &mut bracket_overflow, chars[i]);
                if !bracket_overflow && blen == 0 && matches!(c, L | R | AL) {
                    checkpoints.push((i, byte));
                }
            }
        }
    }
    let mut active = Vec::with_capacity(n);
    for (i, &c) in original.iter().enumerate() {
        charge!(work);
        if !removed(c) {
            active.push(i);
        }
    }
    let mut runs: Vec<Range<usize>> = Vec::with_capacity(active.len());
    let mut run_at = crate::work::filled(work, 0, n).await;
    for (j, &i) in active.iter().enumerate() {
        charge!(work);
        if j == 0 || levels[i] != levels[active[j - 1]] {
            runs.push(j..j + 1)
        } else {
            runs.last_mut().unwrap().end = j + 1
        }
        run_at[i] = runs.len() - 1;
    }
    let mut visited = crate::work::filled(work, false, runs.len()).await;
    let mut implicit = crate::work::copied(work, &levels).await;
    // The runs of one sequence are disjoint from every other's, so one list holds each
    // in turn.
    let mut seq = Vec::with_capacity(active.len());
    for k in 0..runs.len() {
        charge!(work);
        if visited[k] {
            continue;
        }
        seq.clear();
        let mut run = k;
        let start = runs[k].start;
        let initial = active[start];
        let sos = direction(levels[initial].max(if start > 0 {
            levels[active[start - 1]]
        } else {
            base
        }));
        let end = loop {
            charge!(work);
            visited[run] = true;
            let r = runs[run].clone();
            crate::work::extend(work, &mut seq, &active[r.clone()]).await;
            let last = active[r.end - 1];
            if let Some(next) = mate[last] {
                let j = run_at[next];
                if !visited[j] {
                    run = j;
                    continue;
                }
            }
            break r.end;
        };
        let last = *seq.last().unwrap();
        let eos = direction(
            levels[last].max(if end < active.len() && !isolate(original[last]) {
                levels[active[end]]
            } else {
                base
            }),
        );
        let strong = if start == 0 && levels[initial] == base {
            restart.unwrap_or(sos)
        } else {
            sos
        };
        let mut classes = crate::work::collect(work, seq.iter().map(|&i| types[i])).await;
        sequence::resolve_in_place(
            &mut classes,
            Some(&seq),
            &original,
            &chars,
            levels[initial],
            (eos, strong),
            work,
        )
        .await;
        for (&i, c) in seq.iter().zip(classes) {
            charge!(work);
            types[i] = c;
            implicit[i] += match (levels[i] & 1, c) {
                (0, R) | (1, L | EN | AN) => 1,
                (0, EN | AN) => 2,
                _ => 0,
            }
        }
    }
    let checkpoints = crate::work::collect(
        work,
        checkpoints
            .into_iter()
            .map(|(i, byte)| Checkpoint::new(byte, base, original[i], implicit[i], types[i])),
    )
    .await;
    let levels = crate::work::collect(
        work,
        implicit
            .into_iter()
            .zip(&original)
            .map(|(v, &c)| (!removed(c)).then_some(v)),
    )
    .await;
    Paragraph {
        base,
        levels,
        classes: types,
        original,
        checkpoints,
    }
}
fn canonical(c: char) -> char {
    match c {
        '\u{2329}' => '〈',
        '\u{232a}' => '〉',
        _ => c,
    }
}

fn step_bracket<T: Copy + PartialEq>(
    stack: &mut [T; 63],
    len: &mut usize,
    overflow: &mut bool,
    paired: T,
    close: T,
    kind: BidiBracketType,
) {
    match kind {
        BidiBracketType::Open if *len == 63 => *overflow = true,
        BidiBracketType::Open => {
            stack[*len] = paired;
            *len += 1;
        }
        BidiBracketType::Close => {
            if let Some(j) = stack[..*len].iter().rposition(|&v| v == close) {
                *len = j;
            }
        }
    }
}

fn step_char_bracket(stack: &mut [char; 63], len: &mut usize, overflow: &mut bool, ch: char) {
    if let Some((paired, kind)) = bidi_bracket(ch) {
        step_bracket(stack, len, overflow, canonical(paired), canonical(ch), kind);
    }
}

/// Fast path for pure-ASCII LTR paragraphs without allocating `Vec<char>`.
async fn resolve_pure_ltr_ascii_steps(
    bytes: &[u8],
    original: Vec<C>,
    want_checkpoints: bool,
    work: &mut crate::work::Work,
) -> Paragraph {
    let n = bytes.len();
    let mut checkpoints = Vec::with_capacity(if want_checkpoints { n } else { 0 });
    if want_checkpoints {
        let (mut brackets, mut blen, mut overflow, mut offset) = ([0u8; 63], 0usize, false, 0usize);
        for chunk in bytes.chunks(256) {
            charge_chunk!(work, chunk.len());
            for (k, &b) in chunk.iter().enumerate() {
                let c = original[offset + k];
                if !overflow {
                    if c == ON {
                        if let Some((paired, kind)) = ascii_bidi_bracket(b) {
                            step_bracket(&mut brackets, &mut blen, &mut overflow, paired, b, kind);
                        }
                    }
                    if !overflow && blen == 0 && c == L {
                        checkpoints.push(Checkpoint::new(offset + k + 1, 0, L, 0, L));
                    }
                }
            }
            offset += chunk.len();
        }
    }
    let levels = crate::work::filled(work, Some(0), n).await;
    let classes = crate::work::filled(work, L, n).await;
    Paragraph {
        base: 0,
        levels,
        classes,
        original,
        checkpoints,
    }
}

async fn collect_flat_checkpoints(
    chars: &[char],
    original: &[C],
    types: &[C],
    levels: &[Option<u8>],
    base: u8,
    work: &mut crate::work::Work,
) -> Vec<Checkpoint> {
    let mut checkpoints = Vec::with_capacity(chars.len());
    let (mut brackets, mut blen, mut overflow, mut byte) = (['\0'; 63], 0usize, false, 0usize);
    for (i, &c) in original.iter().enumerate() {
        charge!(work);
        byte += chars[i].len_utf8();
        if !overflow {
            if c == ON {
                step_char_bracket(&mut brackets, &mut blen, &mut overflow, chars[i]);
            }
            if !overflow && blen == 0 && matches!(c, L | R | AL) {
                let lv = levels[i].unwrap_or(base);
                checkpoints.push(Checkpoint::new(byte, base, c, lv, types[i]));
            }
        }
    }
    checkpoints
}

#[cfg(test)]
#[path = "bidi_tests.rs"]
mod tests;
