#[test]
fn line_height_and_letter_spacing_literals_parse_css_units() {
    use literal::{value, Literal};
    use StyleValue as V;
    let lh = |l| value(StylePropId::LINE_HEIGHT, l);
    let factor = |n: f32| Some(V::Factor(n.to_bits()));
    assert_eq!(lh(Literal::Str("normal")), Some(V::Auto));
    assert_eq!(lh(Literal::Number(1.5)), factor(1.5));
    assert_eq!(lh(Literal::Str("1.25")), factor(1.25));
    assert_eq!(lh(Literal::Str("2em")), factor(2.));
    assert_eq!(lh(Literal::Str("20px")), Some(V::Length(20 * 64)));
    assert_eq!(lh(Literal::Str("40.0000001px")), Some(V::Length(40 * 64)));
    for bad in [
        Literal::Number(-1.),
        Literal::Number(f64::MAX),
        Literal::Str("1.1px"),
        Literal::Str("33554432px"),
        Literal::Str("-2em"),
        Literal::Str("tall"),
    ] {
        assert_eq!(lh(bad), None);
    }

    let ls = |l| value(StylePropId::LETTER_SPACING, l);
    assert_eq!(ls(Literal::Str("normal")), factor(0.));
    assert_eq!(ls(Literal::Number(-0.5)), factor(-0.5));
    assert_eq!(ls(Literal::Str("2px")), factor(2.));
    assert_eq!(ls(Literal::Str("0.1em")), Some(V::Em(0.1f32.to_bits())));
    assert_eq!(ls(Literal::Str("0.2rem")), Some(V::Rem(0.2f32.to_bits())));
    assert_eq!(ls(Literal::Number(f64::MAX)), None);
    assert_eq!(ls(Literal::Str("wide")), None);
}
