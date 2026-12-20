#[path = "attr_cuts/legacy.rs"]
mod legacy;
#[path = "attr_cuts/press.rs"]
mod press;

use contract_lower::{LowerError, Profile, Sites};
use exact_kernel_style::StyleId;
use exact_plan::Plan;
use sha2::{Digest, Sha256};

fn lower(view: &str, mapped: bool) -> Result<Plan, Vec<LowerError>> {
    compile(&format!("component App\n  view\n    {view}\n"), mapped)
}

fn compile(source: &str, mapped: bool) -> Result<Plan, Vec<LowerError>> {
    compile_with_sites(source, mapped).map(|(plan, _)| plan)
}

fn compile_with_sites(
    source: &str,
    mapped: bool,
) -> Result<(Plan, Option<Sites>), Vec<LowerError>> {
    let file = contract_syntax::parse(source).unwrap();
    let checked =
        contract_types::check_all(&file, mapped, contract_lower::tags::style, None).unwrap();
    let analysis = contract_analyze::check(&checked).unwrap();
    contract_lower::lower_all(&checked, &analysis, None, mapped, Profile::Web, None)
}

#[test]
fn omitted_style_prop_costs_no_plan_bytes() {
    let plan = |props: &str, styles: &str| {
        let source = format!(
            "component App:\n  view:\n    Label()\ncomponent Label({props}):\n  view:\n    text \"Ready\" {styles}\n"
        );
        compile(&source, false).unwrap().encode()
    };
    let fixed = plan("", r#"color="-exact-label" color-scheme="dark""#);
    let optional = plan(
        "ink: string? = none",
        r#"color=(ink ?? "-exact-label") color-scheme=(match ink { case some(_) => none, case none => "dark" })"#,
    );
    assert!(fixed == optional, "an omitted ink changed the plan");
}

const SVG: &str = "svg width=32 height=32\n      ";
const FILTER: &str = "svg width=32 height=32\n      defs\n        filter id=\"effect\"\n          ";
const SVG_WORDS: &[(&str, &str, &str, &str)] = &[
    ("feOffset", "feDx", "dx", "2"),
    ("feOffset", "feDy", "dy", "2"),
    ("feMorphology", "feRadius", "radius", "\"2\""),
    ("feDisplacementMap", "feScale", "scale", "2"),
    ("feConvolveMatrix", "feOrder", "order", "\"2\""),
    (
        "feDiffuseLighting\n            fePointLight",
        "lightX",
        "x",
        "2",
    ),
    (
        "feDiffuseLighting\n            fePointLight",
        "lightY",
        "y",
        "2",
    ),
    (
        "feDiffuseLighting\n            fePointLight",
        "lightZ",
        "z",
        "2",
    ),
    ("text \"words\"", "textX", "x", "\"2\""),
    ("text \"words\"", "textY", "y", "\"2\""),
    ("text \"words\"", "textDx", "dx", "\"2\""),
    ("text \"words\"", "textDy", "dy", "\"2\""),
];

fn svg(tag: &str, word: &str, value: &str) -> String {
    let container = if tag.starts_with("text") { SVG } else { FILTER };
    format!("{container}{tag} {word}={value}")
}

fn digest(view: &str, mapped: bool) -> String {
    sha(&lower(view, mapped).unwrap())
}

fn sha(plan: &Plan) -> String {
    format!("{:x}", Sha256::digest(plan.encode()))
}

fn refused(view: &str, hint: &str, mapped: bool) {
    let Err(errors) = lower(view, mapped) else {
        panic!("{view} compiled; expected a refusal naming {hint}");
    };
    assert!(
        errors.iter().any(|e| e.message.contains(hint)),
        "{view}\nexpected {hint:?}, got {errors:?}"
    );
}

// Plans emitted by the legacy spellings in their matching SVG contexts.
const SVG_DIGESTS: &[&str] = &[
    "dbfe6038e2e11362558c5f510dce7717502448f2fb4a591208668a2e6ec96d21",
    "a22167c6b45173508af1776f806db73280b6a74acd946d7bb3e2fe6d93209f98",
    "5422d9b12693e8eb7daa1d5379aa6a55e6ed56fb646261caf4ae3c811e18f0a5",
    "10744802aa0aff3eee297e499cf37578eaef4401733e7d4cf74da92fed1d35a7",
    "60e9c1b1f7edcabd7a1d6ff825dee374b5f464452b0fbce42b0a34c592e148e4",
    "5f7282bc8f60e4e852cf8f59d2c715a1947540bac2128ea2ae2193363220c5cc",
    "d0b4952f678958c03556e5ac6116031d9e566320742b7abc4dc0ec8a465d3ff0",
    "29915f4be58a84cb0eafd171c33fe11e54a7a9bda9e41ddf7d405a7aed1e2358",
    "aba0c06873d72da666e1c59e9a2521eb71b957f8fde4033698e788cfa65429d2",
    "fd8cb6eece48c39528019fe399109647a3e39e9036f8f95e040a706d4195b62a",
    "c09cd15133423b7252e400d8f0753c3186e5ed329dd6f4a7a3c9882b48e2b7f4",
    "a0e16e8fb5b5694a3b1d401a777f427e780142e76d84610d5c1211dcd5ff0340",
];

#[test]
fn svg_legacy_spellings_are_refused_on_their_svg_owners() {
    for mapped in [false, true] {
        assert_eq!(SVG_WORDS.len(), SVG_DIGESTS.len());
        for (&(tag, old, new, value), prior) in SVG_WORDS.iter().zip(SVG_DIGESTS) {
            refused(&svg(tag, old, value), &format!("`{new}`"), mapped);
            assert_eq!(digest(&svg(tag, new, value), mapped), *prior, "{old}");
        }
    }
}

#[test]
fn computed_svg_props_keep_their_plan_beside_motion() {
    let source = r#"keyframes Move
  from x=4
  to x=8

component App
  state offset = 2
  view
    svg width=32 height=32
      defs
        filter id="effect"
          feOffset dx=offset dy="2" result="shifted"
      rect x=10 y=10 width=12 height=12 filter="url(#effect)" animation="Move 1s" transition="opacity 1s"
"#;
    for mapped in [false, true] {
        let (plan, sites) = compile_with_sites(source, mapped).unwrap();
        assert_eq!(
            sha(&plan),
            "6066f4a8bcd1e0b2f04fdee521e769ce3d7f1ce0d1ac48b204225c840c704228",
        );
        if mapped {
            let sites = sites.unwrap();
            for (id, name, column) in [
                (StyleId::Animation, "animation", 63),
                (StyleId::Transition, "transition", 83),
            ] {
                let written = sites
                    .nodes
                    .iter()
                    .flat_map(|node| &node.rows)
                    .find_map(|(row, origin)| (*row == id).then(|| origin.written()).flatten())
                    .unwrap();
                assert_eq!(
                    (&*written.name, written.span.line, written.span.col),
                    (name, 12, column)
                );
            }
        }
    }
}

#[test]
fn prose_blocks_accept_paragraph_attributes() {
    for mapped in [false, true] {
        for view in [
            "p \"Words\" markup=\"markdown\" text-box=\"trim-both cap alphabetic\"",
            "blockquote\n      p \"Quoted words\" text-box-trim=\"trim-start\"",
            "ul\n      li\n        p \"Words\"",
            "ol\n      li\n        p \"Words\"",
        ] {
            lower(view, mapped).unwrap_or_else(|errors| panic!("{view}: {errors:?}"));
        }
        refused(
            "p\n      text \"Words\" text-box-trim=\"trim-start\"",
            "on an inline `text` run",
            mapped,
        );
    }
}

#[test]
fn rel_on_text_requires_an_inline_link() {
    let plan = lower(
        r#"text
      text "Partner" href="https://example.com" rel="noopener noreferrer""#,
        false,
    )
    .unwrap();
    assert!(plan.bindings.iter().any(|row| {
        row.kind == exact_plan::BindingKind::Prop
            && row.id == exact_kernel_style::PropId::Rel as u16
            && row.written
    }));

    for view in [
        "text\n      text \"Plain\" rel=\"noopener\"",
        r#"text "Standalone" href="https://example.com" rel="noopener""#,
    ] {
        let errors = lower(view, false).unwrap_err();
        assert_eq!(errors[0].id, "lower-attr-tag", "{view}: {errors:?}");
    }
}

#[test]
fn paragraphs_cannot_be_inline_runs() {
    for mapped in [false, true] {
        for block in ["text", "p"] {
            refused(
                &format!("{block}\n      p \"One\"\n      p \"Two\""),
                "holds `text`, `strong`, `em` or `time` runs",
                mapped,
            );
        }
    }
}

#[test]
fn strong_and_em_compile_as_inline_runs_and_name_controls() {
    for mapped in [false, true] {
        for view in [
            "p\n      text \"Read \"\n      strong \"carefully\"\n      text \" and \"\n      em \"now\"",
            "p\n      strong\n        em \"very\"",
            "strong \"Standalone emphasis\"",
            "em \"Standalone stress\"",
            "button\n      strong \"Confirm\"",
            "link href=\"/help\"\n      em \"Details\"",
        ] {
            lower(view, mapped).unwrap_or_else(|errors| panic!("{view}: {errors:?}"));
        }
        refused(
            "p\n      strong \"Words\" color-scheme=\"dark\"",
            "color-scheme",
            mapped,
        );
        refused(
            "strong \"Words\" text-box-trim=\"trim-start\"",
            "text-box-trim",
            mapped,
        );
        // A run nested in a run is the paragraph's run too.
        for nested in [
            "p\n      strong\n        text \"Words\" text-box-trim=\"trim-start\"",
            "p\n      em\n        text \"Words\" text-box-trim=\"trim-start\"",
            "p\n      strong \"Words\" text-box-trim=\"trim-start\"",
        ] {
            refused(nested, "on an inline `text` run", mapped);
        }
        refused(
            "em\n      image \"/icon.png\"",
            "holds `text`, `strong`, `em` or `time` runs",
            mapped,
        );
    }
}

#[test]
fn authatt2_retired_spellings_are_refused_with_replacements() {
    for mapped in [false, true] {
        // DOM `keydown` replaces Exact-only `key=` handler.
        let key_old = "component App\n  action hear(k: string)\n  view\n    input key=hear aria-label=\"Key\"\n";
        let key_new = "component App\n  action hear(k: string)\n  view\n    input keydown=hear aria-label=\"Key\"\n";
        let Err(errors) = compile(key_old, mapped) else {
            panic!("`key=` handler compiled");
        };
        assert!(
            errors.iter().any(|e| e.message.contains("`keydown`")),
            "{errors:?}"
        );
        let plan = compile(key_new, mapped).unwrap();
        assert_eq!(plan.handlers.len(), 1);
        assert_eq!(plan.handlers[0].event, exact_plan::EventKind::Key);

        // `:active { scale=... }` replaces `-exact-press-scale`.
        refused("button \"OK\" -exact-press-scale=0.97", ":active", mapped);
        refused("button \"OK\" press-scale=0.97", ":active", mapped);
        let press_plan = lower("button \"OK\"\n      :active\n        scale=0.97", mapped).unwrap();
        assert!(press_plan.nodes.iter().any(|n| n.bindings.iter().any(|id| {
            let b = press_plan.binding(id);
            b.kind == exact_plan::BindingKind::Style && b.id == StyleId::PressScale as u16
        })));
        refused(
            "button \"OK\"\n      :active\n        scale=0",
            "positive scale",
            mapped,
        );

        // Inverted-boolean AVKit media aliases name HTML's standard attributes with inversion warning.
        refused(
            "video \"/clip.mp4\" allowsPictureInPicturePlayback=false",
            "disablepictureinpicture",
            mapped,
        );
        refused(
            "video \"/clip.mp4\" allowsPictureInPicturePlayback=false",
            "inverted boolean",
            mapped,
        );
        refused(
            "video \"/clip.mp4\" entersFullScreenWhenPlaybackBegins=false",
            "playsinline",
            mapped,
        );
        refused(
            "video \"/clip.mp4\" entersFullScreenWhenPlaybackBegins=false",
            "inverted boolean",
            mapped,
        );
        assert!(contract_lower::tags::renamed("allowsPictureInPicturePlayback").is_none());
        assert!(contract_lower::tags::renamed("entersFullScreenWhenPlaybackBegins").is_none());

        // Standalone `list listStyle="..."` replaces `list appearance="auto"`.
        refused(
            "list appearance=\"auto\"\n      section\n        text \"Row\"",
            "listStyle",
            mapped,
        );
        refused(
            "list appearance=\"none\" listStyle=\"inset-grouped\"\n      section\n        text \"Row\"",
            "appearance=\"none\"",
            mapped,
        );
        refused(
            "column listStyle=\"plain\"\n      text \"Row\"",
            "listStyle",
            mapped,
        );
        for style in ["inset-grouped", "grouped", "plain"] {
            let plan = lower(
                &format!("list listStyle=\"{style}\"\n      section\n        text \"Row\""),
                mapped,
            )
            .unwrap();
            let row = plan
                .nodes
                .iter()
                .flat_map(|node| node.bindings.iter())
                .map(|id| plan.binding(id))
                .find(|row| {
                    row.kind == exact_plan::BindingKind::Prop
                        && row.id == exact_kernel_style::PropId::ListStyle as u16
                })
                .unwrap();
            assert!(row.written, "{style}");
        }
    }
    // `alertPart` and retired spellings are absent from authorable vocab.
    let listed: Vec<&str> = contract_lower::vocab::attrs()
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    for retired in [
        "key",
        "-exact-press-scale",
        "allowsPictureInPicturePlayback",
        "entersFullScreenWhenPlaybackBegins",
        "alertPart",
    ] {
        assert!(
            !listed.contains(&retired),
            "`{retired}` still in vocab::attrs()"
        );
    }
    assert!(listed.contains(&"keydown"));
    let tags: Vec<&str> = contract_lower::vocab::tags()
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert!(tags.contains(&"strong") && tags.contains(&"em"));
}

/// The plan `list appearance="none"` lowered to before `listStyle` held the
/// projection choice (the base control's build of the same view).
const OWN_ROWS_DIGEST: &str = "0a583480ee43c45e472d80d6117f5829c82e174f244a11f0a51543d6da733317";

#[test]
fn a_lists_projection_is_its_list_style() {
    let rows = |plan: &Plan| {
        plan.nodes
            .iter()
            .flat_map(|node| node.bindings.iter())
            .map(|id| plan.binding(id))
            .any(|row| {
                row.kind == exact_plan::BindingKind::Prop
                    && row.id == exact_kernel_style::PropId::ListRows as u16
            })
    };
    let own = "list listStyle=\"none\" testId=\"feed\"\n      text \"Row\"\n      text \"Row\"";
    for mapped in [false, true] {
        // Rows of the author's own drawing: no cells, and the plan the old
        // spelling made, byte for byte.
        let plan = lower(own, mapped).unwrap();
        assert!(!rows(&plan));
        assert_eq!(sha(&plan), OWN_ROWS_DIGEST);
        // A list that says nothing is a list of cells, `appearance` or not
        // being no part of the choice.
        assert!(rows(
            &lower("list testId=\"feed\"\n      text \"Row\"", mapped).unwrap()
        ));
        for written in ["appearance=\"none\"", "appearance=\"auto\""] {
            refused(
                &format!("list {written}\n      text \"Row\""),
                "listStyle=\"none\"",
                mapped,
            );
        }
        refused(
            "column listStyle=\"none\"\n      text \"Row\"",
            "listStyle",
            mapped,
        );
        // A shared style chooses it too, and the list-owner check holds
        // after the class is expanded.
        for style in ["inset-grouped", "none"] {
            let source = format!("style Look\n  listStyle=\"{style}\"\n\ncomponent App\n  view\n    list class=Look\n      section\n        text \"Row\"\n");
            compile(&source, mapped).unwrap_or_else(|e| panic!("{style}: {e:?}"));
        }
        let Err(errors) = compile(
            "style Look\n  listStyle=\"inset-grouped\"\n\ncomponent App\n  view\n    column class=Look\n      text \"Row\"\n",
            mapped,
        ) else {
            panic!("a column took a list style");
        };
        assert!(
            errors.iter().any(|e| e.id == "lower-grouped-list"),
            "{errors:?}"
        );
    }
}

const GROUPED: &str = include_str!("../../tests/fixtures/section-reorder.contract");

fn refused_section(source: &str) {
    let errors = compile(source, false).unwrap_err();
    let e = &errors[0];
    assert_eq!(e.id, "lower-reorder-collection", "{source}\n{errors:?}");
    assert!(e.message.contains("remove `reorderdrop`"), "{e}");
    let line = source.lines().nth(e.span.line as usize - 1).unwrap();
    assert!(line.contains("reorderdrop"), "{e}");
}

#[test]
fn grouped_reorder_requires_both_readings_to_agree() {
    let mut file = contract_syntax::parse_source(GROUPED, 17).unwrap();
    let (list, view) = file.names.section_views.first().unwrap().clone();
    assert_eq!(list.source_id, 17);
    for field in 0..5 {
        let mut other = view.clone();
        match field {
            0 => other.id.push('s'),
            1 => other.height += 1.,
            2 => other.row_height += 1.,
            3 => other.style = "grouped".into(),
            _ => other.elements.swap(0, 1),
        }
        file.names.section_views[0].1 = other;
        let checked = contract_types::check(&file, contract_lower::tags::style).unwrap();
        let analysis = contract_analyze::check(&checked).unwrap();
        let errors =
            contract_lower::lower_all(&checked, &analysis, None, false, Profile::Web, None)
                .err()
                .unwrap();
        let e = &errors[0];
        assert_eq!(e.id, "lower-reorder-collection");
        assert_eq!(e.span.source_id, 17);
        let line = GROUPED.lines().nth(e.span.line as usize - 1).unwrap();
        assert!(line[e.span.col as usize - 1..].starts_with("reorderdrop"));
    }
}

#[test]
fn grouped_reorder_requires_literal_elements() {
    let plain = GROUPED.replace(r#" aria-disabled=(item == "A")"#, "");
    for start in ["list id=", "section:", "row height=", "box reorderFor"] {
        let (head, rest) = plain.split_once(start).unwrap();
        let pad = head.rsplit_once('\n').unwrap().1;
        let end = rest
            .match_indices('\n')
            .find(|(i, _)| !rest[i + 1..].starts_with(&format!("{pad}  ")));
        let (body, tail) = rest.split_at(end.unwrap().0);
        let body = format!("{start}{body}").replace(&format!("\n{pad}"), "\n    ");
        let decl = format!("  fragment handle():\n    {body}\n  view:");
        refused_section(
            &format!("{head}handle aria-disabled=true{tail}").replace("  view:", &decl),
        );
    }
    for source in [
        GROUPED.replace("box reorderFor", "box style=[] reorderFor"),
        GROUPED.replace("text item", "text item\n              empty"),
    ] {
        refused_section(&source);
    }
}

#[test]
fn grouped_reorder_label_requires_a_string() {
    let source = GROUPED.replace("box reorderFor", "box aria-label=i reorderFor");
    let e = compile(&source, false).unwrap_err().remove(0);
    assert_eq!(e.id, "lower-attr-type");
    assert!(e.message.contains("string"));
}

#[test]
fn grouped_reorder_uses_one_plain_loop_with_one_reachable_grip() {
    let source = GROUPED.replace("  view:", "  state hidden = false\n  action hide():\n    hidden = true\n  action remove(id: string):\n    rows = rows.filter(k => k != id)\n  action hold():\n    rows = [\"a\"]\n  view:");
    compile(&source, false).unwrap();
    let section = "section:\n          header:";
    let grip = "box reorderFor";
    for (old, new) in [
        ("height=60:", "height=60 delete=remove(item):"),
        ("section:", "section reorderFor=\"items\":"),
        (grip, "box display=(hidden ? \"none\" : \"flex\") reorderFor"),
        (grip, "box aria-labelledby=`move-${item}` reorderFor"),
        ("height=60:", "height=60 display=(item == \"a\" ? \"none\" : \"flex\"):"),
        (section, "section id=\"items\":\n          header:"),
        (section, "section id=(\"it\" + \"ems\"):\n          header:"),
        (grip, "box gesture=\"long-press(duration=0.35)\" longpress=hold reorderFor"),
        (section, "section role=\"button\" aria-label=\"Open\":\n          header:"),
        ("column:", "link href=\"/\":"),
        ("column:", "column role=\"button\":"),
        ("text \"Bottom\"", "text \"Bottom\"\n      box reorderFor=\"items\" width=44 height=44"),
        ("text \"Bottom\"", "text \"Bottom\"\n      list id=\"other\" height=120 listStyle=\"inset-grouped\":\n        section:\n          for v in rows key=v:\n            row:\n              box reorderFor=\"other\" width=44 height=44\n              text v"),
        ("aria-disabled=(item == \"A\")\n              text item", "aria-disabled=(item == \"A\"):\n                text `Move ${item}`\n              text \"\""),
        ("row:\n            text \"Bottom\"", "section:\n            row:\n              text \"Bottom\""),
        ("height=60:", "height=60 role=\"button\":"),
        ("height=60:", "height=60 press=hold:"),
        ("height=60:", "height=60 class=Hidden:"),
        (grip, "link href=\"/\" reorderFor"),
        (grip, "box press=hold reorderFor"),
        (r#"aria-disabled=(item == "A")"#, ":\n                img \"symbol:reorder\" width=18 height=18"),
        ("key=item", "key=i"),
        ("height=60:", "height=0:"),
        ("width=44", "width=0"),
        ("id=\"items\" ", ""),
        ("reorderFor=\"items\"", "reorderFor=\"other\""),
        ("reorderFor=\"items\"", ""),
        ("height=460", "reorderGroup=\"board\" height=460"),
        ("text item", "box reorderFor=\"items\""),
        ("row height=60:", "if true:\n              row height=60:"),
    ] {
        let mut invalid = source.replacen(old, new, 1);
        assert_ne!(source, invalid);
        if new.starts_with("box display") {
            invalid = invalid.replace("column:", "column:\n      button \"Hide\" press=hide");
        }
        if new.contains("labelledby") {
            invalid = invalid.replace("text item", "text \"Name\"\n              text `Move ${item}` id=`move-${item}`");
        }
        if new.contains("class=") {
            invalid = format!("style Hidden:\n  display=\"none\"\n{invalid}");
        }
        if new.starts_with("if ") {
            invalid = invalid.replace("              box", "                box").replace("              text item", "                text item");
        }
        refused_section(&invalid);
    }
}

#[test]
fn grouped_reorder_excludes_components_and_repeated_lists() {
    let (list, _) = GROUPED.split_once("            row height").unwrap();
    let component = GROUPED.replace("component App:", "component Choices:");
    let (_, keyed) = GROUPED.split_once("text \"Top\"\n").unwrap();
    for source in [
        GROUPED.replace("in rows key=item", "in [1,2] key=item").replace(r#"item == "A""#, "item == 1"),
        format!("{list}            Choice(item)\ncomponent Choice(item: string):\n  view:\n    row:\n      box reorderFor=\"items\" width=44 height=44\n      text item\n"),
        format!("component App:\n  view:\n    column:\n      for i in [1, 2] key=i:\n        Choices()\n{component}"),
        format!("{GROUPED}{keyed}"),
    ] {
        refused_section(&source);
        compile(&source.replace(" reorderdrop=drop", ""), false).unwrap();
    }
}

/// The press fixtures moved from `-exact-press-scale` to `:active` `scale`,
/// each with the plan the base control's build of its old spelling encoded:
/// the `:active` part written where the old row stood among the node's rows
/// lowers at that place.
const PRESS_FIXTURES: &[(&str, &str, &str)] = &[
    (
        "press",
        include_str!("fixtures/press.contract"),
        "c4df4ba4fcf393870bbbb14d21e49ab2f7fdb4db923302043a78c7638f1f9462",
    ),
    (
        "press-paint",
        include_str!("fixtures/press-paint.contract"),
        "99290bdd7701d4b6116df9b03fa1776b1229252ae6ab427cbe5df24fd081300b",
    ),
    (
        "rowsmore",
        include_str!("fixtures/rowsmore.contract"),
        "7c4abc7c8b6ebea68d087e55786b0d4534c255e3a2bffe266ea103a86c660eb5",
    ),
    (
        "motion-feel",
        include_str!("../../corpus/motion-feel.contract"),
        "3445c39ea6ae0063fe054640ca4686dfe8bfcf49f696ad2b2e4bdf7d9e6cb1df",
    ),
];

/// `source` with each `:active` part holding only a `scale` folded back to
/// the retired row on the line above, the rows below it joined there: the
/// spelling the fixture had before it was migrated. Also how many it folded.
fn retired(source: &str) -> (String, usize) {
    let lines: Vec<&str> = source.lines().collect();
    let (mut out, mut folded, mut i) = (Vec::<String>::new(), 0, 0);
    while i < lines.len() {
        let depth = |l: &str| l.len() - l.trim_start().len();
        let part = matches!(lines[i].trim(), ":active" | ":active:")
            && lines
                .get(i + 1)
                .is_some_and(|l| l.trim().starts_with("scale="))
            && lines
                .get(i + 2)
                .is_some_and(|l| depth(l) == depth(lines[i]));
        if part {
            let value = lines[i + 1].trim().trim_start_matches("scale=");
            let owner = out.last_mut().expect("the owner's line");
            let base = owner.strip_suffix(':').unwrap_or(owner).to_string();
            *owner = format!(
                "{base} -exact-press-scale={value} {}",
                lines[i + 2].trim_start()
            );
            folded += 1;
            i += 3;
        } else {
            out.push(lines[i].to_string());
            i += 1;
        }
    }
    (out.join("\n") + "\n", folded)
}

#[test]
fn migrated_press_fixtures_keep_their_plans() {
    for mapped in [false, true] {
        for ((name, source, digest), parts) in PRESS_FIXTURES.iter().zip([1, 1, 2, 2]) {
            let plan = compile(source, mapped).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert_eq!(sha(&plan), *digest, "{name}");
            // `contract migrate` writes the fixture from its retired
            // spelling and yields the exact same plan.
            let (before, folded) = retired(source);
            assert_eq!(folded, parts, "{name}: the retired rows");
            assert!(before.contains("-exact-press-scale="), "{name}");
            let after = contract_syntax::migrate::migrate(&before)
                .unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert_eq!(sha(&compile(&after, mapped).unwrap()), *digest, "{name}");
        }
        // Seed: the part after the node's other rows, where the migrator
        // once put it, lowers after them: another plan, which the digest
        // check refuses.
        let (_, press, digest) = PRESS_FIXTURES[0];
        let (before, _) = retired(press);
        let line = "      button press=press -exact-press-scale=0.8 testId=\"shrinks\" width=200 height=80 background-color=\"#2563eb\" border-width=0 border-radius=12\n";
        assert_eq!(before.matches(line).count(), 1, "the seed's anchor");
        let trailing = before.replace(
            line,
            "      button press=press testId=\"shrinks\" width=200 height=80 background-color=\"#2563eb\" border-width=0 border-radius=12:\n        :active:\n          scale=0.8\n",
        );
        assert_ne!(sha(&compile(&trailing, mapped).unwrap()), digest);
    }
}

#[test]
fn time_names_a_link_from_datetime() {
    for mapped in [false, true] {
        lower(
            "link href=\"/schedule\"\n      time datetime=0 format=\"date-full\"",
            mapped,
        )
        .unwrap();
    }
}

#[test]
fn detail_search_requires_a_header_search_and_a_named_result_root() {
    let source = r#"column:
      header:
        input type="search" aria-label="Find" aria-controls="results" searchResultsPlacement="detail"
      column id="results":
        text "Results""#;
    for mapped in [false, true] {
        lower(source, mapped).unwrap();
        for bad in [
            source.replace("header:", "column:"),
            source.replace("\"search\"", "\"text\""),
            source.replace("\"detail\"", "\"sidebar\""),
            source.replace("aria-controls=\"results\"", ""),
            source.replace("aria-controls=\"results\"", "aria-controls=\" \""),
        ] {
            let errs = lower(&bad, mapped).err().expect("invalid placement");
            assert!(
                errs.iter()
                    .any(|e| e.message.contains("searchResultsPlacement")),
                "{errs:?}"
            );
        }
    }
}

#[test]
fn spring_loading_belongs_to_a_link_with_a_destination() {
    for mapped in [false, true] {
        let source = r#"component App
  state loading = true
  view:
    link href="/collections" springload=loading:
      text "Collections"
"#;
        compile(source, mapped).unwrap();
        for bad in [
            source.replace("link href=\"/collections\"", "view"),
            source.replace("href=\"/collections\" ", ""),
            source.replace("springload=loading", "springload=1"),
        ] {
            let errors = compile(&bad, mapped).err().expect("invalid spring loading");
            assert!(
                errors.iter().any(|e| e.message.contains("springload")),
                "{errors:?}"
            );
        }
    }
}
