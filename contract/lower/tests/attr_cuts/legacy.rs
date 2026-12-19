use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "1b7a5be806412ed30cb07be0a44036867fe049709e9f4407c776267e65b3fda6",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "abd35ec0eed1a701b1688c6587a30ec429466cc7c1776cbfd7cbd8586db3bb11",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "911db474fbe0b97293c84c64f15dc469def6816925da5c50b7a71728887d2426",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "1f1bfd8db2d31436ea1c9de0c5175289c536b085e972d35d6b678cde4f92b4b0",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "d385581761cababc5c2737d1d15a6372e65e81d0cbaa5bb3f6487832d6a65367",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "015966652b76f33f3b39e331dc6f1bd205f5b951dd604538c3561df4032cf091",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "b63c3ec67e807ff8c2456a44d8f9f1906eea04c164801beeafd09cc28076dcdd",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "75f538b3f1d879062c5d8224f48c191b8af2d9388b5231e6415c038091d47fa5",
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
            "0af863c5c926123c94f98dfaf500a89ec1d4397dee0bf36c5f2aeb618a0a8ae7",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "2b317be4630e92c815f4245910185c6c9b606658b2c15f736123e8d31effb30c",
        ),
        (
            "feOrder",
            "ae5e21a498a49de433d1bb9313aa6c5e912186c306016891f7fc9bf8b1ce2af7",
        ),
        (
            "textX",
            "67d23f79693eb15f84a020f3b915ac0a9f02fcc7784db3e003ebdd57bfa90d60",
        ),
        (
            "textY",
            "55b2457682cdc4a93c621c14f413ee69a752d059d64affaa3204e6ba524c00d5",
        ),
        (
            "textDx",
            "f8a29e05b1c454bc0901fa13e13207da463d3be1ab0ab7382e73472d748d81b0",
        ),
        (
            "textDy",
            "2760cd9b9191a2b83528b0363ad01f2783b4c1366b2c7254ae343169c90ae4e4",
        ),
    ];
    let lights = [
        (
            "lightX",
            "d533550ac460593c7b56e2ebb712d47613ed8e9dd925f8f7388c276ea966d3ea",
        ),
        (
            "lightY",
            "ee2f93b604b25bc040a808d946ec7d35ceba0411f6a1dac71a92cc3c78e62e65",
        ),
        (
            "lightZ",
            "e2258df6afc01a06e4fa99a007f9fefbb6802ce1e1781c9db0cb8e167a18e5f9",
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
