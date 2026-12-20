use crate::{plan::Plan, wall_time};

#[test]
fn seeded_language_preferences_match_the_core_at_launch_and_on_change() {
    let cases: &[(&[&str], &str)] = &[
        (&["de-DE", "ja-JP"], "ja"),
        (&["de-DE", "zh-Hans-CN"], "zh-Hans"),
        (&["de-DE"], "en"),
        (&["ja-JP"], "ja"),
        (&["zh-Hans-CN"], "zh-Hans"),
        (&["zh-TW"], "en"),
        (&["zh-Hant-TW"], "en"),
        (&["zh-Hant-TW", "zh-Hans-CN"], "zh-Hans"),
        (&[], "en"),
        (&["ja--JP", "zh-Hans"], "zh-Hans"),
        (&["ZH-hANS-cn", "ja"], "zh-Hans"),
        (&["ja-x-private"], "ja"),
        (&["ja-123456789", "zh-Hans"], "zh-Hans"),
        (&["ja-u", "zh-Hans"], "zh-Hans"),
        (&["ja-x", "zh-Hans"], "zh-Hans"),
        (&["ja-a-x-test", "zh-Hans"], "zh-Hans"),
        (&["ja-u-ca-gregory"], "ja"),
        (&["ja-x-a-b"], "ja"),
        (&["eng", "ja"], "ja"),
        (&["de-DE,ja-JP"], "en"),
        (&["sr-Latn-RS"], "sr"),
        (&["ja-JP", "zh-Hans"], "ja"),
    ];
    let (_dir, request) = crate::regressions_tests::fixture(
        "component App:\n  resource wall = exactTime()\n  view:\n    text wall.resolvedLocale\n",
    );
    let entry = request.app.join("app.contract");
    let strings = request.app.join("strings");
    std::fs::create_dir(&strings).unwrap();
    for tag in ["en", "ja", "zh-Hans", "ja-x-a", "sr"] {
        std::fs::write(strings.join(format!("{tag}.json")), "{}").unwrap();
    }
    let mut plan = contract::compile_path(&entry).unwrap();
    check(&plan, cases);
    plan.locales.swap(0, 1);
    check(
        &plan,
        &[(&["en-JP"], "en"), (&["EN-jp"], "en"), (&["en_JP"], "ja")],
    );
}

fn check(plan: &exact_plan::Plan, cases: &[(&[&str], &str)]) {
    for &(tags, expected) in cases {
        let actual = plan.resolve_locale(tags.iter().copied());
        assert_eq!(actual, Some(expected), "core {tags:?}");
    }
    let web = Plan::new(plan);
    let probe = format!(
        r#"const navigator = {{}};
let resolved;
function platformChanged() {{ resolved = wallFacts()[0]; }}
{}
{}
for (const [languages, expected] of {}) {{
    navigator.languages = languages;
    navigator.language = languages[0] ?? "";
    if (resolved) dispatchEvent(new Event("languagechange"));
    else platformChanged();
    if (resolved !== expected) throw Error([languages, expected, resolved]);
}}"#,
        wall_time::sample(&web),
        wall_time::events(&web).unwrap(),
        serde_json::to_string(cases).unwrap(),
    );
    let status = std::process::Command::new("bun")
        .args(["-e", &probe])
        .status()
        .unwrap();
    assert!(status.success());
}
