use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "b0fed6ade0b1a6f33fc2220c3ec618bf19477a09dbbd3210c3ea1337980a10a8",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "9ab479a0e2db8af196ce62c7c4fa4b383dd34d62a26c889d222d37c8379614b8",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "02b61cc401211ef1d3134f3f900d553cd4479401c22e15a62efd5022104dec5e",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "34ab3a8c8021064b3351e2dc87a0ec6bf8e784b851735644b1431a5de369a7a8",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "074215632600a87a18af9d15f9c260d6b6f7bee8adc89fbf140a9fc652837509",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "cb224df2f3782f33b9f89c0fdd3741a10432f524ad0a52b9db396b1564867990",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "03bc2dedc08516fa0c45de1128c9402197c92febe6960c328700d1c2465e5ee1",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "3df4c5426ca0ab6ef10815d7630e4a10db2c70f29207cd2f92dbb551bc4e2ef6",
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
            "fc7c069737c7dd86de9569a86a733030a3ce9205a68b8e1deef77494425a3bdf",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "c3c54305ae4e4f68b92e4acba744112ab0e3e142ea7815848a749ed756816cd4",
        ),
        (
            "feOrder",
            "a81f734d126374131f5d30b0fb5b71a5b792e83efd9bd0ef2e2b58a61f485264",
        ),
        (
            "textX",
            "f0c471a3150edd2d9bfacff485da3fb74747fb502a56889819cd41e947bcad15",
        ),
        (
            "textY",
            "5bab334530b22a9d4d6706bea1ef59a77a9705abc47d410286a7d3354c3c510e",
        ),
        (
            "textDx",
            "c3dc559ccc05d93736e899f16d5343fe9bd9ccd9db91a76121d930ad2a1664ef",
        ),
        (
            "textDy",
            "828bb298627cb9c3517f706784ec673a61004d23e10f206c37f05884783fc2ef",
        ),
    ];
    let lights = [
        (
            "lightX",
            "83fa21f094fb6f3b573ed8c40839e53afede080cbce00a5f43be8e9ccf117143",
        ),
        (
            "lightY",
            "f2892f2fd146109eb1cb286c82ccb9b2882142ba36a1a27371a3fa07ac4d91e6",
        ),
        (
            "lightZ",
            "255ccbd42810f5e82d30238370c85212f383cababe86b738cbb242a2190c6f0e",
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
