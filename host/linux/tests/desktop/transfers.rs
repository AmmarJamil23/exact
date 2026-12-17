use super::*;

const CARDS: &str = include_str!("../../trials/gtk/transfer.contract");

#[test]
fn seeded_transfer_checks_the_whole_plan_on_build_and_load() {
    let root = tempfile::tempdir().unwrap();
    let cards = contract::compile(CARDS).unwrap();
    let plain = contract::compile("component App:\n  view:\n    text \"No cards\"\n").unwrap();
    for dev in [false, true] {
        let app = describe(root.path(), &cards, dev).unwrap();
        let presenter = app.provider(&cards);
        assert_eq!(presenter.runner(), "exact-linux-transfer");
        for other in [Provider::Plain, Provider::Commands] {
            assert_ne!(presenter.protocol(), other.protocol());
        }
        let bytes = encode(&app, &cards).unwrap();
        let (loaded, plan) = exact_linux_api::decode_desktop::<false, false>(&bytes).unwrap();
        assert_eq!(loaded.provider(&plan), presenter);
        assert_eq!(loaded.provider(&plain), Provider::Plain);
    }
    let dormant = contract::compile(r#"component App:
  state visible = false
  view:
    column:
      text "Notes"
      if visible:
        link href="/notes" draggable=true dataTransfer=DataTransfer(text="Tea", type="x-exact/card", data="42"):
          text "Tea"
"#).unwrap();
    let app = describe(root.path(), &dormant, false).unwrap();
    assert_eq!(app.provider(&dormant).runner(), "exact-linux-transfer");
}

#[test]
fn seeded_transfer_refuses_unsupported_offers_even_with_a_fresh_package_digest() {
    let root = tempfile::tempdir().unwrap();
    let cards = contract::compile(CARDS).unwrap();
    let app = describe(root.path(), &cards, false).unwrap();
    for (before, after) in [
        (r#"text="Peak","#, r#"text="Peak", html="<b>Peak</b>","#),
        (r#"type="x-exact/card""#, r#"type="text/plain""#),
        (r#"type="x-exact/card""#, "type=item"),
        ("draggable=true", "draggable=true springload=true"),
    ] {
        let bad = contract::compile(&CARDS.replace(before, after)).unwrap();
        assert!(describe(root.path(), &bad, false).is_err(), "{after}");
        let wire = encode(&app, &bad).unwrap();
        assert!(decode(&wire).is_err(), "{after}");
    }
}

#[test]
fn seeded_transfer_public_text_keeps_commands_and_rejects_a_swapped_header() {
    use sha2::{Digest, Sha256};
    let root = tempfile::tempdir().unwrap();
    let plan = contract::compile(
        r#"component App:
  state title = "Tea"
  action edit(next: string):
    title = next
  view:
    column:
      input value=title input=edit aria-label="Title"
      link href="/" draggable=true dataTransfer=DataTransfer(text=title):
        text title
"#,
    )
    .unwrap();
    let app = describe(root.path(), &plan, false).unwrap();
    assert_eq!(app.provider(&plan).base(), Provider::Commands);
    let mut bytes = encode(&app, &plan).unwrap();
    let tag = b"transfer-v1";
    let at = bytes.windows(tag.len()).position(|s| s == tag).unwrap();
    bytes[at..at + tag.len()].copy_from_slice(b"commands-v6");
    let digest = Sha256::digest(&bytes[32..]);
    bytes[..32].copy_from_slice(&digest);
    assert_eq!(
        decode(&bytes).err().unwrap(),
        "incompatible Linux application"
    );
}
