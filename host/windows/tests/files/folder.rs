use super::*;
use std::fs;

#[test]
fn seeded_folder_page_exposes_only_current_entry_ids() {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("Trips")).unwrap();
    fs::write(temp.path().join("Trips/お茶.md"), "Tea").unwrap();
    let mut folder = Folder::open(temp.path()).unwrap();
    let page = folder.read("", 0).unwrap();
    assert_eq!(page.entries.len(), 1);
    let trips = &page.entries[0];
    assert!(trips.folder);
    assert_eq!(trips.name, "Trips");
    assert_ne!(trips.id, trips.name);
    assert!(folder.read("../", 0).is_err());
    assert!(folder.read("Trips", 0).is_err());
    let mut other = Folder::open(temp.path()).unwrap();
    assert!(other.read(&trips.id, 0).is_err());
    let nested = folder.read(&trips.id, 0).unwrap();
    assert_eq!(nested.entries[0].name, "お茶.md");
    assert_eq!(nested.entries[0].size, 3);
    assert!(!nested.entries[0].folder);
    assert!(folder.read(&nested.entries[0].id, 0).is_err());
    let back = folder.read(&nested.up, 0).unwrap();
    assert_eq!(back.entries.len(), 1);
    assert!(folder.read(&trips.id, 0).is_err());
}

#[cfg(unix)]
#[test]
fn seeded_replaced_folder_cannot_redirect_a_grant() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let path = root.path().join("Trips");
    fs::create_dir(&path).unwrap();
    let mut folder = Folder::open(root.path()).unwrap();
    let first = folder.read("", 0).unwrap();
    fs::remove_dir(&path).unwrap();
    std::os::unix::fs::symlink(outside.path(), path).unwrap();
    assert!(folder.read(&first.entries[0].id, 0).is_err());
    let next = folder.read("", 0).unwrap();
    assert!(!next.entries[0].folder);
}

#[test]
fn seeded_large_folder_bounds_the_page_and_renders_on_answer() {
    use exact_windows::{Display, Input};
    use std::{sync::mpsc, time::Duration};

    let temp = tempfile::tempdir().unwrap();
    for i in 0..513 {
        fs::write(temp.path().join(format!("Ticket {i:03}")), "tea").unwrap();
    }
    let mut folder = Folder::open(temp.path()).unwrap();
    let first = folder.read("", 0).unwrap();
    assert_eq!(first.entries.len(), PAGE);
    let next = folder.read("", 1).unwrap();
    assert_eq!(next.entries[0].name, format!("Ticket {PAGE:03}"));
    let (send, recv) = mpsc::channel();
    let mut display = Display::with_calls(
        plan().unwrap(),
        folder.worker().unwrap(),
        (640, 480),
        96,
        move || {
            let _ = send.send(());
        },
    )
    .unwrap();
    let show = |frame, _| Ok(frame);
    display.dispatch(Input::Expose, show).unwrap();
    let settle = |display: &mut Display<DirectoryCalls>| {
        while display.host.unanswered() > 0 {
            recv.recv_timeout(Duration::from_secs(10)).unwrap();
            display.dispatch(Input::Tick, show).unwrap();
        }
    };
    settle(&mut display);
    assert_eq!(display.host.text("count").as_deref(), Some("513 items"));
    assert_eq!(display.host.text("entry-0").as_deref(), Some("Ticket 000"));
    assert!(display.host.presented().unwrap().controls.len() < PAGE);
    let mut click = |name: &str| {
        let node = display.host.find(name).unwrap();
        let button = display
            .host
            .presented()
            .unwrap()
            .controls
            .iter()
            .find(|c| c.node == node)
            .unwrap()
            .rect;
        let (x, y) = (button.x + 8, button.y + 8);
        display.dispatch(Input::Down(x, y), show).unwrap();
        display.dispatch(Input::Up(x, y), show).unwrap();
        settle(&mut display);
        (display.host.text("entry-0"), display.host.text("detail"))
    };
    assert_eq!(click("next").0.as_deref(), Some("Ticket 128"));
    assert_eq!(
        click("open-0").1.as_deref(),
        Some("Ticket 128    /    3 bytes")
    );
    assert_eq!(click("previous"), (Some("Ticket 000".to_owned()), None));
    fs::create_dir(temp.path().join("Morning")).unwrap();
    fs::write(temp.path().join("Morning/Tea"), "t").unwrap();
    assert_eq!(click("refresh").0.as_deref(), Some("Morning"));
    assert_eq!(click("open-0").0.as_deref(), Some("Tea"));
    assert_eq!(click("up").0.as_deref(), Some("Morning"));
    use exact_windows::Held;
    let mut key = |name, held, repeat| {
        display
            .dispatch(Input::Stroke(name, held, repeat), show)
            .unwrap();
        settle(&mut display);
        display.host.text("entry-0")
    };
    let ctrl = Held {
        control: true,
        ..Held::default()
    };
    let alt = Held {
        alt: true,
        ..Held::default()
    };
    let plain = Held::default();
    assert_eq!(key("PageDown", ctrl, false).as_deref(), Some("Ticket 127"));
    assert_eq!(key("PageDown", ctrl, true).as_deref(), Some("Ticket 127"));
    assert_eq!(key("PageUp", ctrl, false).as_deref(), Some("Morning"));
    fs::write(temp.path().join("Breakfast"), "tea").unwrap();
    assert_eq!(key("F5", plain, false).as_deref(), Some("Breakfast"));
    for _ in 0..4 {
        key("Tab", plain, false);
    }
    assert_eq!(key("Enter", plain, false).as_deref(), Some("Tea"));
    assert_eq!(key("ArrowUp", alt, false).as_deref(), Some("Breakfast"));
}
