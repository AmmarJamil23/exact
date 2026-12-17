use super::{compile, digest, lower, refused, sha, svg};
use exact_kernel_style::PropId;
use exact_plan::BindingKind;

#[test]
fn incompatible_replacements_keep_the_legacy_plan() {
    // These are the legacy digests for spellings whose semantics remain distinct.
    let legacy = [
        (
            "image \"/icon.png\" -exact-tint-color=\"red\"",
            "23ae55c80ae38fc9d353a0426bfac68abb97a87c9fe45965c9e4ca3c3fccfb3d",
        ),
        (
            "image \"/icon.png\" accent-color=\"red\"",
            "98b698e6ff5c29963fb72813081c30112ad22691fab2e5a12218489902a53486",
        ),
        (
            "image \"/icon.png\" accent-color=\"auto\"",
            "3807baad4b1d79a777b0a34d3a34f8730e7af0e41c83c78742a22c0f5696b95a",
        ),
        (
            "image \"symbol:add\" -exact-tint-color=\"red\"",
            "c3675f0b898782ef7733e86630815f4d1268dd32865901c4fd238cfcd33b5e2c",
        ),
        (
            "button \"OK\" -exact-tint-color=\"red\"",
            "921c899ea820699751956cb3da70c1366909231f298438c7cc2e6261c31c0828",
        ),
        (
            "svg width=32 height=32 -exact-tint-color=\"red\"",
            "6df089a87f57dc6cae46d7ebcc36650a48358bc77ee71f782fbc482149380de1",
        ),
        (
            "button \"OK\" appearance=\"none\" -exact-press-opacity=0.5",
            "b9b69614c9eb864ce938f89016075353b04251fc830d550fdbd4a20953d9a225",
        ),
        (
            "video \"/clip.mp4\" preventsDisplaySleepDuringVideoPlayback=true",
            "5fab656ddca839b9662a34d245e404e8331410647f75bf0afb68491351e468d9",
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
            "5bd9537ea42bd6924ed4a42aa5923f7b0b7526c6411d7f48a23ca6a46338ba83",
        );
    }
}

#[test]
fn svg_names_keep_their_legacy_rows_elsewhere() {
    let text = [
        (
            "feRadius",
            "4cd3613ca5d415c0aa183f63311794e5f748e702cb54304f3b097d6ff5a64ce5",
        ),
        (
            "feOrder",
            "dc211c12c74a08ef1b3201aeb840a242bed38b6d320ffb0c577d75be7d3ac71a",
        ),
        (
            "textX",
            "6b507e2b98a539fdccaf8b9290f07dd47060eb8e051b9edd07d614df83606d12",
        ),
        (
            "textY",
            "9d553f4cebb45ab0c067f1282388388b9a18984079e6db6fd0f476c70dc3c1a4",
        ),
        (
            "textDx",
            "8cdd4e4febe7b73df74fbf8c626c1d4a8511355e3ae4563a51c2795f30b5ad78",
        ),
        (
            "textDy",
            "571373b1d93f52e843e7651c73d699e1935e01c59ab9727de109329ad52f4de9",
        ),
    ];
    let lights = [
        (
            "lightX",
            "5a68c9e74f0c73c32a98e04c9595d361e36ffd93ad73aa7329c1c25c9ded1384",
        ),
        (
            "lightY",
            "a9d4dc395253e6721449f1ca93cf98236be7b2fddbf6a5bba43d5cf69c6bc41f",
        ),
        (
            "lightZ",
            "a0dc6dc342189b9273b0872a4c0d2c059c37a191f454355bc7af6aff3f1ce32c",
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
