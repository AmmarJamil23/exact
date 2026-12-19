//! Parity and edge-case tests for zero-allocation CSS colour parsing, named
//! lookup, interpolation-method parsing, single-buffer `Wide::css`, and `mix`.

use exact_color::{
    mix, parse, parse_profiled, HueMethod, Interpolation, MixSpace, Parsed, Rgba8, Space, Wide,
};

#[test]
fn case_insensitive_hex_named_and_function_parsing_matches_canonical_forms() {
    let pairs = [
        ("#AbC", "#abc"),
        ("#aBcD", "#abcd"),
        (" #1E293b ", "#1e293b"),
        ("\t#0F172aCC\n", "#0f172acc"),
        ("CURRENTCOLOR", "currentcolor"),
        ("Transparent", "transparent"),
        ("RebeccaPurple", "rebeccapurple"),
        ("DarkSlateGray", "darkslategray"),
        ("WHITE", "white"),
        ("RGB(255, 128, 64)", "rgb(255, 128, 64)"),
        ("RGBA(15 23 42 / 50%)", "rgba(15 23 42 / 50%)"),
        ("HSL(120DEG 100% 50% / NONE)", "hsl(120deg 100% 50% / none)"),
        ("HSLA(0.5TURN 50% 50% / 0.4)", "hsla(0.5turn 50% 50% / 0.4)"),
        ("HWB(200GRAD 10% 20% / 80%)", "hwb(200grad 10% 20% / 80%)"),
        ("LAB(55% 20 -30 / NONE)", "lab(55% 20 -30 / none)"),
        (
            "LCH(55 40 3.141592653589793RAD)",
            "lch(55 40 3.141592653589793rad)",
        ),
        ("OKLAB(NONE -0.08 0.04)", "oklab(none -0.08 0.04)"),
        (
            "OKLCH(0.68 0.14 235DEG / 80%)",
            "oklch(0.68 0.14 235deg / 80%)",
        ),
        (
            "COLOR(Display-P3 0.9 0.4 0.2 / 0.95)",
            "color(display-p3 0.9 0.4 0.2 / 0.95)",
        ),
        (
            "Color(Display-P3-Linear 0.5 NONE 0.25)",
            "color(display-p3-linear 0.5 none 0.25)",
        ),
        ("COLOR(XYZ-D65 0.4 0.5 0.6)", "color(xyz-d65 0.4 0.5 0.6)"),
        ("COLOR(XYZ 0.4 0.5 0.6)", "color(xyz 0.4 0.5 0.6)"),
    ];
    for (upper, lower) in pairs {
        assert_eq!(parse(upper), parse(lower), "mismatch for {upper:?}");
        assert!(
            parse(upper).is_some(),
            "expected valid colour for {upper:?}"
        );
    }

    for invalid in [
        "",
        "#",
        "#12",
        "#12345",
        "#1234567",
        "#123456789",
        "#gggggg",
        "rgb(NONE, 0, 0)",
        "rgb(255, 50%, 0)",
        "rgb(1 2 3",
        "rgb (1 2 3)",
        "hwb(120, 10%, 20%)",
        "color(unknown-space 1 0 0)",
        "averylongcolourkeywordexceeding20chars",
        "c\u{00e9}leste",
    ] {
        assert_eq!(parse(invalid), None, "expected None for {invalid:?}");
    }
}

#[test]
fn interpolation_parse_wide_css_and_polar_mix_preserve_exact_semantics() {
    let cases = [
        (
            &["IN", "OKLCH", "LONGER", "HUE"][..],
            MixSpace::Oklch,
            HueMethod::Longer,
            4,
        ),
        (
            &["in", "HSL", "Shorter", "hue"][..],
            MixSpace::Hsl,
            HueMethod::Shorter,
            4,
        ),
        (
            &["In", "HWB", "Increasing", "HUE"][..],
            MixSpace::Hwb,
            HueMethod::Increasing,
            4,
        ),
        (
            &["in", "lch", "DECREASING", "hue"][..],
            MixSpace::Lch,
            HueMethod::Decreasing,
            4,
        ),
        (
            &["IN", "Display-P3"][..],
            MixSpace::DisplayP3,
            HueMethod::Shorter,
            2,
        ),
        (
            &["in", "XYZ-D50"][..],
            MixSpace::XyzD50,
            HueMethod::Shorter,
            2,
        ),
    ];
    for (words, space, hue, consumed) in cases {
        assert_eq!(
            Interpolation::parse(words),
            Some((Interpolation { space, hue }, consumed))
        );
    }
    assert_eq!(Interpolation::parse(&["in", "oklch", "bogus", "hue"]), None);
    assert_eq!(Interpolation::parse(&["out", "srgb"]), None);

    let wide_forms = [
        "oklch(0.7 0.1 200 / 0.5)",
        "oklch(none 0.1 200 / none)",
        "color(display-p3 0.9 0.4 0.2)",
        "color(display-p3 0.9 none 0.2 / 0.75)",
        "hsl(120 50% 50%)",
        "hsl(120 none 50% / 0.25)",
        "hwb(60 10% 20% / none)",
    ];
    for src in wide_forms {
        let w = match parse(src).unwrap() {
            Parsed::Wide(w) | Parsed::Legacy(_, w) => w,
            Parsed::Current => unreachable!(),
        };
        assert_eq!(w.css(), src, "css() mismatch for {src:?}");
    }

    // Powerless hue on converted gray in HSL and HWB must take the chromatic endpoint's hue.
    let gray = Wide::new(Space::Srgb, [0.5, 0.5, 0.5], 1.0);
    let red = Wide::new(Space::Srgb, [1.0, 0.0, 0.0], 1.0);
    for space in [MixSpace::Hsl, MixSpace::Hwb] {
        let (lin, alpha) = mix(
            &gray,
            &red,
            0.5,
            Interpolation {
                space,
                hue: HueMethod::Shorter,
            },
        );
        assert_eq!(alpha, 1.0);
        // Mixed halfway between neutral gray and pure red stays purely on the red axis (g == b).
        assert!((lin[1] - lin[2]).abs() < 1e-12, "{space:?}: {lin:?}");
        assert!(lin[0] > lin[1], "{space:?}: {lin:?}");
    }

    assert_eq!(
        parse_profiled("COLOR(--DCI-P3 0.5 0.25 0.75 / 50%)"),
        Some(("--dci-p3".to_string(), vec![0.5, 0.25, 0.75], 0.5))
    );
    assert_eq!(
        parse("#00ff80"),
        Some(Parsed::Legacy(
            Rgba8 {
                r: 0,
                g: 255,
                b: 128,
                a: 1.0,
            },
            Wide::new(Space::Srgb, [0.0, 1.0, 128.0 / 255.0], 1.0)
        ))
    );
}
