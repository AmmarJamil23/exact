use super::{accepted, parse, shadcn, token_value, vocab, Import, EMPTY};
use exact_forma::import::tailwind;

fn proposal(before: &str, css: &str) -> Import {
    shadcn::import(css, "shadcn", &parse(before).unwrap(), &vocab()).unwrap()
}

#[test]
fn specificity_beats_order_for_each_side_and_for_lengths() {
    let imported = proposal(
        EMPTY,
        "
        :root { --base: #123456; --radius: 4px; --gap: var(--radius); }
        html { --base: #ffffff; --radius: 9px; }
        :root.dark { --base: #001122; }
        .dark { --base: #ffffff; }
        :root { --base: #112233; }
    ",
    );
    let text = accepted(EMPTY, &imported);
    assert_eq!(
        token_value(&text, "shadcn.base"),
        "light-dark(#112233, #001122)"
    );
    assert!(text.contains("shadcn.radius: length = 4px"), "{text}");
    assert!(
        text.contains("shadcn.gap: length = shadcn.radius"),
        "{text}"
    );
    assert_eq!(imported.counted.source, 8);
    assert_eq!(imported.counted.reported, 4);
    assert!(imported.unmapped.iter().any(|m| m.why.contains("specific")));
}

#[test]
fn a_fixed_role_can_adopt_an_imported_pair() {
    let before =
        "forma t\n\ntheme\n  AccentColor = #222222  scheme=fixed  // keep\n  ink = #222222\n";
    let imported = proposal(
        before,
        ":root { --primary: #013355; } .dark { --primary: #224466; }",
    );
    let text = accepted(before, &imported);
    assert!(
        text.contains("AccentColor = shadcn.primary  // keep\n  ink ="),
        "{text}"
    );
}

#[test]
fn a_dark_root_override_keeps_a_low_contrast_alias_out_of_the_accent() {
    let imported = proposal(
        EMPTY,
        ":root { --brand: #002255; --primary: var(--brand); }
        HTML:Root.dark { --brand: #ffffff; }
        .dark { --brand: #002255; }
        html:root.DARK { --brand: #002255; }",
    );
    let offer = imported
        .offers
        .iter()
        .find(|o| o.role == "AccentColor")
        .unwrap();
    assert!(offer.ops.is_empty());
    let why = offer.note.as_deref().unwrap();
    assert!(
        why.contains("dark") && why.contains("forma-contrast"),
        "{why}"
    );
    let text = accepted(EMPTY, &imported);
    assert!(text.contains("shadcn.primary ="));
    assert!(!text.contains("AccentColor ="));
}

#[test]
fn function_case_preserves_custom_property_names() {
    let imported = proposal(EMPTY, ":root { --Tint: #012345; --copy: VAR(--Tint); --gap: CaLc(3px + 4px); --pad: CALC(VAR(--gap) + 1px); }");
    assert_eq!(imported.counted.mapped, 4, "{:?}", imported.unmapped);
    let text = accepted(EMPTY, &imported);
    assert!(text.contains("shadcn.copy = shadcn."), "{text}");
}

#[test]
fn layer_matches_the_whole_keyword_in_any_ascii_case() {
    let css = "
        @LaYeR base { :root { --ink: white; } .dark { --ink: black; } }
        @layered { .dark { --ink: red; } }
    ";
    let design = parse(EMPTY).unwrap();
    let theme = format!("@theme {{ --color-ink: var(--ink); }} {css}");
    for plan in [
        shadcn::import(css, "ui", &design, &vocab()),
        tailwind::import(&theme, "ui", &design),
    ] {
        let import = plan.unwrap();
        let text = accepted(EMPTY, &import);
        assert_eq!(token_value(&text, "ui.ink"), "light-dark(white, black)");
        assert!(import.unmapped.iter().any(|u| u.block.contains("@layered")));
    }
}

#[test]
fn shadcn_priority_precedes_specificity_for_colors_and_lengths() {
    let css = "html { --primary: #123456 !important; --radius: 4px ! IMPORTANT }
               .dark { --primary: #eeeeee!important }
               :root { --primary: #ffffff; --radius: 12px }
               :root.dark { --primary: #000000 }";
    let import = proposal(EMPTY, css);
    let text = accepted(EMPTY, &import);
    assert_eq!(
        token_value(&text, "shadcn.primary"),
        "light-dark(#123456, #eeeeee)"
    );
    assert!(text.contains("shadcn.radius: length = 4px\n"), "{text}");
    assert_eq!((import.counted.mapped, import.counted.reported), (3, 3));
}
