//! compose the browser's type erasure and import rewrites with the final minification pass.

use crate::{admit::push_delta, bundle_error, BuildError, SourceMap};

#[derive(Default)]
struct Writer {
    mappings: String,
    // generated column, source index (always zero), original line and original column.
    position: [i64; 4],
    previous: [i64; 4],
}

impl Writer {
    fn segment(&mut self, mapped: bool) {
        if !self.mappings.is_empty() && !self.mappings.ends_with(';') {
            self.mappings.push(',');
        }
        for i in 0..if mapped { 4 } else { 1 } {
            push_delta(&mut self.mappings, self.position[i] - self.previous[i]);
            self.previous[i] = self.position[i];
        }
    }

    fn advance(&mut self, text: &str, original: bool, generated: bool) {
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            if matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}') {
                if ch == '\r' {
                    chars.next_if_eq(&'\n');
                }
                if original {
                    self.position[2] += 1;
                    self.position[3] = 0;
                }
                if generated {
                    self.mappings.push(';');
                    self.position[0] = 0;
                    self.previous[0] = 0;
                }
            } else {
                if original && generated {
                    self.segment(true);
                }
                let width = ch.len_utf16() as i64;
                if original {
                    self.position[3] += width;
                }
                if generated {
                    self.position[0] += width;
                }
            }
        }
    }
}

impl SourceMap {
    /// map the copied text between ordered, disjoint edits. synthesized imports and
    /// exports have no authored position. source contents never enter the map.
    pub fn edited(
        name: &str,
        source: &str,
        edits: &[(usize, usize, String)],
    ) -> Result<Self, BuildError> {
        let mut writer = Writer::default();
        let mut at = 0;
        for (start, end, replacement) in edits {
            let invalid = || bundle_error("invalid module edit");
            writer.advance(source.get(at..*start).ok_or_else(invalid)?, true, true);
            writer.advance(source.get(*start..*end).ok_or_else(invalid)?, true, false);
            if !replacement.is_empty() {
                writer.segment(false);
                writer.advance(replacement, false, true);
            }
            at = *end;
        }
        writer.advance(&source[at..], true, true);
        Ok(Self {
            version: 3,
            sources: vec![name.into()],
            names: vec![],
            mappings: writer.mappings,
        })
    }
}
