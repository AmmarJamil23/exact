use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "92ed34ca6002b618eec41bb42587d31ae6c342d19ced55c79e2c3e0972da0a6d",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "bc0b286c4c816a8fe9ad288d63a3e63ce85c5e1e18994bbe3932c59c2df8dffc",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "2f6276a9edb092e9bce1b0ecaf04b6843fcfd87b408d45d3db46f6e9aa18604e",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "59845cb32386aa5155d3f17719e5ab6ea028d36d3ab6ebfd3614277ab64ddc8a",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "bf3b5efdf4460008c158d8aca447f21cf2780a193b9758a0f46fa367a967c174",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "96d31e43b6da7070e55ae60f7c4f169b15566e7b009460a907983e04b3c46254",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "429a9f68d50fdce7a749bf7cb92d08a1a75bc23ad824b1a738fed1930da34c07",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "6352f900026a5f4ed790eb314fd6613a9371d4078144bf316a04aea134421c16",
        ),
    ];
    for mapped in [false, true] {
        let outcomes: Vec<_> = legacy
            .iter()
            .filter_map(|(view, expected)| match lower(view, mapped) {
                Ok(plan) if sha(&plan) == *expected => None,
                Ok(plan) => Some(format!("{view}: {} != {expected}", sha(&plan))),
                Err(errors) => Some(format!("{view}: {errors:?}")),
            })
            .collect();
        assert!(outcomes.is_empty(), "{}", outcomes.join("\n"));
        refused(
            "button \"OK\" -exact-press-opacity-to=0.5",
            "`:active`",
            mapped,
        );
    }
}

#[test]
fn grouped_list_requires_list_style_directly() {
    for style in ["inset-grouped", "grouped", "plain"] {
        let view = format!("list listStyle=\"{style}\"");
        for mapped in [false, true] {
            let plan = lower(&view, mapped).unwrap();
            let row = plan
                .nodes
                .iter()
                .flat_map(|node| node.bindings.iter())
                .map(|id| plan.binding(id))
                .find(|row| row.kind == BindingKind::Prop && row.id == PropId::ListStyle as u16)
                .unwrap();
            assert!(row.written, "{view}");
        }
    }
}

#[test]
fn proposed_replacements_select_different_bindings() {
    for (old, new) in [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "image \"/icon.png\" accent-color=\"red\"",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "image \"symbol:add\" color=\"red\"",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "button \"OK\" accent-color=\"red\"",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "svg width=32 height=32 color=\"red\"",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "button \"OK\" appearance=\"none\"\n      :active\n        opacity=0.5",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "video \"/clip.mp4\" wakelock=\"screen\"",
        ),
    ] {
        for mapped in [false, true] {
            assert_ne!(digest(old, mapped), digest(new, mapped), "{old}\n{new}");
        }
    }
}

#[test]
fn tint_keeps_motion_and_the_shared_and_disabled_values() {
    let source = r#"keyframes Tint
  from -exact-tint-color="red"
  to -exact-tint-color="blue"

style Ink
  -exact-tint-color="red"

component App
  state muted = true
  view
    image "/icon.png" class=Ink disabled=muted transition="-exact-tint-color 1s" animation="Tint 1s"
      :disabled
        -exact-tint-color="gray"
"#;
    for mapped in [false, true] {
        assert_eq!(
            sha(&compile(source, mapped).unwrap()),
            "1a5eadfbe3ef98d9e6fb2b3756864e0864c510253f2da3f076cc87aa3750ca9a",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "1a86d4613d580de1a3b1d68c41a5f5280e2ae61a154437e434086a0e110373cf",
        ),
        (
            "feOrder",
            "27a945ae48a86a61668262c545516155705a12e6aff08a135b666b968f0872a7",
        ),
        (
            "textX",
            "e36ef89a1b3e61be5898058ce492fb9da769b9208d5696e4df24b2de54d6ae3e",
        ),
        (
            "textY",
            "d3298c705f0e8aa0f4b39c9ad92e110b1786881cc5a1e67c1f0bd027e6ea8456",
        ),
        (
            "textDx",
            "8cb6c9f79a351f41bbeba96d46b7e66f7d715acab65331b584002121d0dd2e81",
        ),
        (
            "textDy",
            "d0a51c127246a7b71686d02c7b8699ee5e7ebe2d8b24427924bcfabfffa01609",
        ),
    ];
    let lights = [
        (
            "lightX",
            "c3c9de290a48a3df6a0df0bb49b19aa48a1e000c0083e6e06b02ea95042edc8d",
        ),
        (
            "lightY",
            "c8816309edbe28610d74a04560c9f85444f5cc2f580f0cc7fd5d94ff41952d51",
        ),
        (
            "lightZ",
            "f65968f4ddabb787ccd62b21a770afce40af38dffe354ab2dfaf67271102fc6c",
        ),
    ];
    for mapped in [false, true] {
        for (old, prior) in text {
            assert_eq!(
                digest(&format!("text \"Words\" {old}=\"2\""), mapped),
                prior,
                "{old}"
            );
        }
        for (old, prior) in lights {
            assert_eq!(digest(&svg("feOffset", old, "2"), mapped), prior, "{old}");
        }
    }
}
