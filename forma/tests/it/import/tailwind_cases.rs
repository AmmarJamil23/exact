use super::{accepted, parse, token_value, EMPTY};

#[test]
fn tailwind_uses_specificity_for_theme_colors_and_backing_variables() {
    let css = "
      @theme { --color-ink: red; --color-base: var(--fg); }
      :root { --color-ink: green; --fg: blue; }
      html, :root { --color-ink: blue; }
      html { --color-ink: green; --fg: red; }
      :ROOT.dark { --fg: green; }
      .dark { --fg: yellow; }
    ";
    let import = exact_forma::import::tailwind::import(css, "tw", &parse(EMPTY).unwrap()).unwrap();
    let text = accepted(EMPTY, &import);
    assert_eq!(token_value(&text, "tw.ink"), "blue");
    assert_eq!(token_value(&text, "tw.base"), "light-dark(blue, green)");
    assert_eq!(
        import.counted.mapped + import.counted.reported,
        import.counted.source
    );
}
