//! Stage 2 compares command arguments in the positions the host reads.

use contract_validate::{validate_plan, BodyVerdict};

#[test]
fn named_and_omitted_arguments_match_the_compiled_commands() {
    let src = r#"routes nav:
  home "/"

component Chapters:
  action toEnd:
    scrollIntoView("end")
  action toStart:
    scrollIntoView("start", behavior="smooth", block="center")
  action toRow:
    scrollIntoView("feed", 3, offset=5)
  action publish:
    share(text="Body", title="Title")
  action popOut:
    openWindow("/")
  action refreshTab:
    reload("tab")
  action captureTab:
    captureScreenshot("tab", "app:/tmp/page.png")
  view:
    column:
      button "Go to the end" press=toEnd
      button "Back to the start" press=toStart
      text "Chapter 1" id="start"
      iframe "https://example.com/" id="tab"
      list id="feed" virtualized=true estimated-item-height=36 height=180:
        for i in range(10) key=i:
          text `Item ${i}`
      text "The end" id="end"
"#;
    let plan = contract::compile(src).unwrap();
    let file = contract_syntax::parse(src).unwrap();
    let expanded = contract_syntax::expand(&file).unwrap();
    let report = validate_plan(&file, &expanded, &plan);
    assert_eq!(report.verdicts.len(), 7, "{report:?}");
    report.require_all_validated().unwrap();

    let shifted = contract::compile(&src.replace("block=", "inline=")).unwrap();
    let report = validate_plan(&file, &expanded, &shifted);
    assert!(
        report
            .verdicts
            .iter()
            .any(|v| matches!(v, BodyVerdict::Mismatch { body, .. } if body == "action toStart")),
        "{report:?}"
    );
}
