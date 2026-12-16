use super::*;
use exact_scene::text::TextRun;

#[test]
fn seeded_letter_spacing_fits_at_the_reported_width() {
    let font = Font {
        row: 36.,
        round: true,
        description: "Sans 10".into(),
    }
    .measurer();
    for spacing in [0.0, 0.8, 1., 2.5] {
        let style = ResolvedStyle {
            font_size: 12.,
            font_weight: 700,
            letter_spacing: spacing,
            ..ResolvedStyle::initial()
        };
        let runs = [TextRun::new("Matches", style)];
        let measure = |width| {
            font.measure(&Measurement {
                runs: &runs,
                paragraph: Paragraph::initial(style),
                width,
                height: AxisOffer::MaxContent,
                exclusions: &[],
                atoms: Default::default(),
            })
        };
        let natural = measure(AxisOffer::MaxContent);
        let roomy = measure(AxisOffer::Definite(300.));
        assert_eq!(roomy.width, natural.width);
        let offered = measure(AxisOffer::Definite(natural.width));
        assert_eq!(
            offered.height, natural.height,
            "spacing {spacing}, width {}",
            natural.width
        );
        assert!(measure(AxisOffer::Definite(natural.width / 2.)).height > natural.height);
    }
}

#[test]
fn seeded_caption_intrinsics_survive_reentry_but_not_a_change_of_inputs() {
    let mut font = Font {
        row: 36.,
        round: true,
        description: "Sans 10".into(),
    }
    .measurer();
    font.captions = Some(Box::default());
    let style = ResolvedStyle {
        font_size: 15.,
        ..ResolvedStyle::initial()
    };
    let paragraph = Paragraph::initial(style);
    let read = |text: &str, face, paragraph, width| {
        font.measure(&Measurement {
            runs: &[TextRun::new(text, face)],
            paragraph,
            width,
            height: AxisOffer::MaxContent,
            exclusions: &[],
            atoms: Default::default(),
        })
    };
    let natural = |text| read(text, style, paragraph, AxisOffer::MaxContent);
    let label = "A short caption";
    let first = natural(label);
    let narrow = read(label, style, paragraph, AxisOffer::MinContent);
    assert!(first.width > narrow.width);
    assert!(natural("i").width < first.width);
    let before = font.layouts.get();
    assert_eq!(natural(label).width, first.width);
    assert_eq!(
        read(label, style, paragraph, AxisOffer::MinContent).width,
        narrow.width
    );
    assert_eq!(
        font.layouts.get(),
        before,
        "a returning caption was reshaped"
    );

    let big = ResolvedStyle {
        font_size: 30.,
        ..style
    };
    assert!(read(label, big, paragraph, AxisOffer::MaxContent).width > first.width);
    let nowrap = Paragraph {
        white_space: WhiteSpace::Nowrap,
        ..paragraph
    };
    assert_eq!(
        read(label, style, nowrap, AxisOffer::MinContent).width,
        first.width
    );
    assert_eq!(
        read(label, style, paragraph, AxisOffer::MinContent).width,
        narrow.width
    );
    assert!(read(label, style, paragraph, AxisOffer::Definite(20.)).height > first.height);

    natural(label);
    font.context.changed();
    let before = font.layouts.get();
    natural(label);
    assert_eq!(font.layouts.get(), before + 1, "using a stale font context");

    font.context.font_map().unwrap().changed();
    let before = font.layouts.get();
    natural(label);
    assert_eq!(font.layouts.get(), before + 1, "using a stale font map");

    let long = "x".repeat(129);
    let before = font.layouts.get();
    for _ in 0..2 {
        read(&long, style, paragraph, AxisOffer::MaxContent);
    }
    assert_eq!(font.layouts.get(), before + 2, "retained a long paragraph");
    for i in 0..300 {
        read(&i.to_string(), style, paragraph, AxisOffer::MaxContent);
    }
    let before = font.layouts.get();
    natural(label);
    assert_eq!(
        font.layouts.get(),
        before + 1,
        "retained an evicted caption"
    );

    let runs = [TextRun::new(label, style), TextRun::new(" and more", big)];
    let mut request = Measurement {
        runs: &runs,
        paragraph,
        width: AxisOffer::MaxContent,
        height: AxisOffer::MaxContent,
        exclusions: &[],
        atoms: Default::default(),
    };
    assert!(font.measure(&request).width > first.width);
    request.runs = &runs[..1];
    let before = font.layouts.get();
    assert!(font.measure_field(&request).height >= 36.);
    font.measure_field(&request);
    assert_eq!(font.layouts.get(), before + 2, "cached an editor value");
}

#[test]
fn seeded_ordinary_text_does_not_retain_caption_values() {
    let font = Font {
        row: 36.,
        round: true,
        description: "Sans 10".into(),
    };
    for (container, expected) in [
        ("scroll", 2),
        ("list virtualized=false", 2),
        ("list virtualized=true estimated-item-height=24", 1),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  view:\n    {container} height=96 width=120:\n      for i in [1, 2] key=i:\n        text(`Count ${{i}}`)\n"
        )).unwrap();
        let worker = font.prepare(&plan).unwrap();
        let style = ResolvedStyle::initial();
        let runs = [TextRun::new("Count 1", style)];
        for _ in 0..2 {
            worker.measure(&Measurement {
                runs: &runs,
                paragraph: Paragraph::initial(style),
                width: AxisOffer::MaxContent,
                height: AxisOffer::MaxContent,
                exclusions: &[],
                atoms: Default::default(),
            });
        }
        assert_eq!(worker.layouts.get(), expected, "{container}");
    }
}
