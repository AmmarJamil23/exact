#![cfg(feature = "markdown")]

use exact_windows_editor::{Document, Field};

const FIELD: Field = Field {
    session: 7,
    generation: 1,
    node: 3,
};

#[test]
fn seeded_fence_edit_restores_multiline_emphasis_and_utf16_positions() {
    let src = "````\r\n\r\n🦊 *one\r\ntwo*\r\n\r\n```\n\n*three*\n";
    let mut doc = Document::new(FIELD, 1, src).unwrap().with_markdown();
    let mut old = doc.markdown().unwrap();
    assert_eq!(old.context(6), 0..9);
    assert!(!old.line(3).is_empty());
    assert!(!old.line(3).iter().any(|run| run.italic));
    doc.replace(0..4, "").unwrap();
    let mut view = doc.markdown().unwrap();
    assert_eq!(view.context(3), 2..5);
    assert_eq!(view.line(2).iter().find(|s| s.italic).unwrap().range, 4..7);
    assert_eq!(view.line(3).iter().find(|s| s.italic).unwrap().range, 0..3);
    assert!(!view.line(7).iter().any(|s| s.italic));
    doc.replace(0..0, "```").unwrap();
    let mut closed = doc.markdown().unwrap();
    assert!(closed.line(7).iter().any(|s| s.italic));
    assert_eq!(closed.line(3), old.line(3));
    assert!(doc.reconcile(FIELD, 2, doc.revision(), "before\n\n*after*"));
    assert_eq!(doc.markdown().unwrap().context(2), 2..3);
    assert_eq!(old.context(6), 0..9);
}

#[test]
fn seeded_a_local_edit_does_not_restyle_distant_blocks() {
    let input = format!(
        "{}*one\n\ntwo*\n\n{}",
        "alpha\n\n".repeat(4096),
        "omega\n\n".repeat(4094)
    );
    let mut doc = Document::new(FIELD, 1, &input).unwrap().with_markdown();
    let at = 4096 * 7 + 5;
    doc.replace(at..at + 1, "").unwrap();
    let mut view = doc.markdown().unwrap();
    assert_eq!(view.context(8193), 8192..8195);
    assert!(view.line(8193).iter().any(|s| s.italic));
    doc.replace(at..at, "\n").unwrap();
    let mut view = doc.markdown().unwrap();
    assert_eq!(view.context(8194), 8194..8196);
    assert!(view.line(8194).is_empty());
}

#[test]
fn seeded_markers_and_text_keep_their_own_directwrite_styles() {
    let src = "# ✅ title\n\n**bold** ~~gone~~ [link](https://example.org) `code`";
    let doc = Document::new(FIELD, 1, src).unwrap().with_markdown();
    let mut view = doc.markdown().unwrap();
    let heading = view.line(0);
    assert!(heading.iter().any(|run| run.bold && run.range == (2..9)));
    let line = view.line(2);
    let bold = line.iter().find(|run| run.bold).unwrap();
    assert_eq!(bold.range, 2..6);
    assert_eq!(line.iter().find(|run| run.strike).unwrap().range, 11..15);
    assert!(!line[0].bold);
    assert_ne!(line[0].rgba, bold.rgba);
    let color = |at| {
        line.iter()
            .find(|run| run.range.contains(&at))
            .unwrap()
            .rgba
    };
    assert_ne!(color(19), color(46));
}

#[test]
fn seeded_splices_match_full_document_emphasis() {
    use exact_markdown as md;
    let initial = "🦊 *a\r\nb*\r\n\r\n   ~~~rust\n\n*c*\n\n~~~\n\n*d*\n\n> *e*\n";
    let mut doc = Document::new(FIELD, 1, initial).unwrap().with_markdown();
    for (i, _) in initial.char_indices() {
        let at = initial[..i].encode_utf16().count();
        for insert in ["\n", "\n```\n", "~~~~\n", "🦊 *"] {
            doc.replace(at..at, insert).unwrap();
            let mut source = initial.to_string();
            source.insert_str(i, insert);
            let parsed = md::style(&source, Some(md::Range::new(0, doc.units() as u32)));
            let mut view = doc.markdown().unwrap();
            let mut base = 0;
            for (number, raw) in source.split_inclusive('\n').enumerate() {
                let line = raw.trim_end_matches(['\r', '\n']);
                let runs = view.line(number);
                for j in 0..line.encode_utf16().count() {
                    let at = base + j as u32;
                    let italic = parsed.spans.iter().any(|s| {
                        s.style & md::ITALIC != 0 && (s.range.start..s.range.end).contains(&at)
                    });
                    assert_eq!(
                        runs.iter().any(|s| s.italic && s.range.contains(&j)),
                        italic,
                        "source {source:?} at {at}"
                    );
                }
                base += raw.encode_utf16().count() as u32;
            }
            doc.replace(at..at + insert.encode_utf16().count(), "")
                .unwrap();
        }
    }
}
