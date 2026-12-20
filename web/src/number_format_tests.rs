use super::{add_format_locales, check_source, fixture, refused, DECIMAL_COUNTER};
use crate::expr::Helper::{Decimal, Styled};
use crate::expr_tests::{build, days::BUILD_ROUTE};

#[test]
fn live_number_styles_select_only_the_required_formatter() {
    for route in ["", BUILD_ROUTE] {
        for (style, helper, expected) in [
            (r#""decimal""#, Decimal, "1,234.5"),
            (r#""compact""#, Styled, "1.2K"),
            (r#""percent""#, Styled, "123,450%"),
            (r#""currency", "USD""#, Styled, "$1,234.50"),
            (r#""decimal", 0"#, Styled, "1,235"),
        ] {
            let source = format!("{route}{}", DECIMAL_COUNTER.replace(r#""decimal""#, style));
            let (_temp, mut request) = fixture(&source);
            let entry = request.app.join("app.contract");
            let findings = check_source(&entry, &source);
            assert!(findings.is_empty(), "{findings:?}");
            let html = build(&source).unwrap();
            assert_eq!(html.matches(helper.source()).count(), 1, "{source}");
            assert_eq!(html.matches("Intl.NumberFormat").count(), 1, "{source}");
            if matches!(helper, Decimal) {
                assert!(html.contains(">999<"));
            }

            let fixed = source.replace("  state count", "  state fixed = 1234.5\n  state count");
            for number in ["1234.5", "fixed"] {
                let fixed =
                    fixed.replace("formatNumber(count,", &format!("formatNumber({number},"));
                let html = build(&fixed).unwrap();
                assert!(html.contains(&format!(">{expected}<")), "{fixed}");
                assert!(!html.contains("Intl.NumberFormat"), "{fixed}");
            }

            request.development = false;
            add_format_locales(&request);
            let findings = check_source(&entry, &source);
            let fix = "default en-US locale";
            assert!(
                findings.iter().any(|d| d.message.contains(fix)),
                "{findings:?}"
            );
            refused(&request, fix);
        }
    }
}

#[test]
fn number_helpers_print_the_runners_en_us_formats() {
    let helpers = [Decimal.source(), Styled.source()].concat();
    let oracle = crate::expr_tests::repository().join("engine/core-eval/tests/format_locales.json");
    let probe = format!(
        r#"let created = 0;
const Intl = {{
    NumberFormat(...args) {{
        created++;
        return globalThis.Intl.NumberFormat(...args);
    }}
}};
{helpers}
const {{rows}} = await Bun.file({oracle:?}).json();
const cases = rows.filter(([locale, f]) => locale === "en" && f === "formatNumber");
if (cases.length !== 240) throw Error("cases " + cases.length);
cases.push(["en", "formatNumber", [999.9999999999999, "compact", ""], "999"]);
const formats = new Set();
for (const [, , [n, style, code], expected] of cases) {{
    formats.add(JSON.stringify([style, code]));
    const value = n === "-0" ? -0 : n;
    const shown = style === "decimal" && code === "" ? $decimal(value) : $styled(value, style, code);
    if (shown !== expected) throw Error(`formatNumber(${{n}}, ${{style}}, ${{code}}): ${{shown}}, the runner ${{expected}}`);
}}
if ($styled(NaN, "percent", "") !== "") throw Error("NaN");
if (created !== formats.size) throw Error(created + " formatters for " + formats.size + " formats");"#
    );
    assert!(std::process::Command::new("bun")
        .args(["-e", &probe])
        .status()
        .unwrap()
        .success());
}
