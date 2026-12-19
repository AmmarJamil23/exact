//! Edge-case and boundary regression tests for localized formatting in `exact-core-eval`.
use exact_core_eval::format::formatting;
use exact_plan::builder::PlanBuilder;
use exact_plan::{Plan, Stdlib, TypeKind, Value};

fn locale_plan(tags: &[&str]) -> Plan {
    let mut b = PlanBuilder::new(0, 1);
    let string = b.primitive(TypeKind::String);
    let init = b.constant(&Value::str(tags[0]));
    let locale = b.slot("#locale", string, init);
    let init = b.constant(&Value::str(tags[0]));
    let format = b.slot("#format", string, init);
    for tag in tags {
        b.locale(tag, false, &contract_lower::formats::record(tag), &[]);
    }
    b.set_locale(locale);
    b.set_format(format);
    b.finish().expect("locale plan")
}

#[test]
fn locale_formatting_handles_heap_spill_rounding_carries_and_extreme_magnitudes() {
    let plan = locale_plan(&["de", "fr", "ja", "ar-EG", "de-AT"]);

    // 100 decimal digits exceeds `try_rounded_stack`'s cap and exercises the fallback
    // to `super::rounded`, including multi-byte Arabic-Indic digits (> 200 UTF-8 bytes).
    for tag in ["de", "ar-EG"] {
        let got = formatting(
            Stdlib::FormatNumber,
            &[
                Value::Number(123_456.789),
                Value::str("decimal"),
                Value::Number(100.0),
                Value::str(tag),
            ],
            &plan,
        )
        .expect("decimal 100 digits");
        let text = got.as_str().expect("string value");
        assert!(text.len() > 100, "{tag}: len={}", text.len());
        if tag == "ar-EG" {
            assert!(text.len() > 200, "ar-EG UTF-8 len={}", text.len());
        }
    }

    // Rounding carries, negative zero, ties (>= 16 digits), extreme exponents, and non-finite inputs.
    let de_cases: &[(f64, &str, Option<&str>, &str)] = &[
        (999.9995, "decimal", None, "1.000"),
        (-999.9995, "decimal", None, "-1.000"),
        (-0.0, "decimal", None, "-0"),
        (0.0, "decimal", None, "0"),
        (9.995, "currency", Some("EUR"), "10,00\u{a0}€"),
        (1.005, "currency", Some("EUR"), "1,01\u{a0}€"),
        (0.995, "percent", None, "100\u{a0}%"),
        (f64::NAN, "decimal", None, ""),
        (f64::INFINITY, "currency", Some("EUR"), ""),
        (f64::NEG_INFINITY, "compact", None, ""),
    ];
    for &(n, style, extra, want) in de_cases {
        let mut args = vec![Value::Number(n), Value::str(style)];
        if let Some(code) = extra {
            args.push(Value::str(code));
        } else {
            args.push(Value::str(""));
        }
        args.push(Value::str("de"));
        assert_eq!(
            formatting(Stdlib::FormatNumber, &args, &plan),
            Some(Value::str(want)),
            "de {style} {n}"
        );
    }

    // Extreme magnitudes outside stack fast path fall back cleanly and never panic.
    for n in [1e-12, 1e-300, 1e21, 1e25, 1469358899709795.25, 0.1 + 0.2] {
        for style in ["decimal", "compact"] {
            let out = formatting(
                Stdlib::FormatNumber,
                &[
                    Value::Number(n),
                    Value::str(style),
                    Value::str(""),
                    Value::str("de"),
                ],
                &plan,
            )
            .expect("extreme number format");
            assert!(!out.as_str().unwrap().is_empty(), "{style} {n}");
        }
    }
}

#[test]
fn locale_formatting_refuses_unknown_styles_currencies_and_handles_empty_record() {
    let mut b = PlanBuilder::new(0, 1);
    let string = b.primitive(TypeKind::String);
    let init = b.constant(&Value::str("empty"));
    let locale = b.slot("#locale", string, init);
    let init = b.constant(&Value::str("empty"));
    let format = b.slot("#format", string, init);
    b.locale("empty", false, "\u{1e}", &[]);
    b.locale("de", false, &contract_lower::formats::record("de"), &[]);
    b.set_locale(locale);
    b.set_format(format);
    let plan = b.finish().expect("plan");

    // Refusals for unknown styles and currencies.
    assert_eq!(
        formatting(
            Stdlib::FormatNumber,
            &[
                Value::Number(1.0),
                Value::str("currency"),
                Value::str("ZZZ"),
                Value::str("de"),
            ],
            &plan,
        ),
        None
    );
    assert_eq!(
        formatting(
            Stdlib::FormatDate,
            &[
                Value::Number(0.0),
                Value::Number(0.0),
                Value::str("bogus"),
                Value::str("de"),
            ],
            &plan,
        ),
        None
    );
    assert_eq!(
        formatting(
            Stdlib::FormatTime,
            &[
                Value::Number(0.0),
                Value::Number(0.0),
                Value::str("bogus"),
                Value::str("de"),
            ],
            &plan,
        ),
        None
    );
    assert_eq!(
        formatting(
            Stdlib::FormatDay,
            &[
                Value::Number(0.0),
                Value::Number(0.0),
                Value::Number(0.0),
                Value::str("bogus"),
                Value::str("de"),
            ],
            &plan,
        ),
        None
    );

    // Empty/truncated record never panics on any formatter.
    assert_eq!(
        formatting(
            Stdlib::FormatDate,
            &[
                Value::Number(0.0),
                Value::Number(0.0),
                Value::str("medium"),
                Value::str("empty"),
            ],
            &plan,
        ),
        Some(Value::str(""))
    );
    assert_eq!(
        formatting(
            Stdlib::FormatDate,
            &[
                Value::Number(0.0),
                Value::Number(0.0),
                Value::str("iso"),
                Value::str("empty"),
            ],
            &plan,
        ),
        Some(Value::str("1970-01-01"))
    );
    assert_eq!(
        formatting(
            Stdlib::FormatNumber,
            &[
                Value::Number(1234.0),
                Value::str("compact"),
                Value::str(""),
                Value::str("empty"),
            ],
            &plan,
        ),
        Some(Value::str("1234"))
    );
}
