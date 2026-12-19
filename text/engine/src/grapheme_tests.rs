use super::*;

#[test]
fn ascii_controls_across_chunks() {
    let text = "x".repeat(255) + "\r\n\r\t\n\r\n";
    let expected: Vec<_> = (0..=text.len()).filter(|&i| i != 256 && i != 261).collect();
    assert_eq!(boundaries(&text), expected);
}

#[test]
fn printable_ascii_matches_unicode_grapheme_tables() {
    for b in 0x20u8..=0x7E {
        let ch = b as char;
        assert_eq!(grapheme_break_class(ch), G::Other, "byte {b:#x}");
        assert_eq!(indic_conjunct_break(ch), I::None, "byte {b:#x}");
        assert!(!is_extended_pictographic(ch), "byte {b:#x}");
    }
}
