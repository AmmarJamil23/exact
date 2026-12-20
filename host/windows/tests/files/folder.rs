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
    let (face, shown) = display.input_face().expect("filter this page");
    assert_eq!(face.label, "Filter this page");
    let field = face.field;
    let mut draft = exact_windows_editor::Document::new(face.field, shown, "").unwrap();
    let targets = display.targets();
    let mut filter = |display: &mut Display<DirectoryCalls>, text: &str| {
        let edit = draft.replace(0..draft.units(), text).unwrap().unwrap();
        display.deliver(targets.edit(edit), show).unwrap();
        assert_eq!(display.host.unanswered(), 0);
    };
    filter(&mut display, "tIcKeT 12");
    let ctrl = exact_windows::Held {
        control: true,
        ..Default::default()
    };
    display
        .dispatch(Input::Stroke("f", ctrl, false), show)
        .unwrap();
    assert_eq!(display.host.focus(), Some(field.node));
    display.dispatch(Input::FieldFocus(true), show).unwrap();
    assert_eq!(display.host.focus(), Some(field.node));
    display
        .dispatch(Input::Resize((280, 96), 192), show)
        .unwrap();
    assert!(
        display.input_face().is_some(),
        "a narrow frame lost its field"
    );
    display
        .dispatch(Input::Resize((1280, 960), 192), show)
        .unwrap();
    let (scaled, _) = display.input_face().unwrap();
    assert_eq!(scaled.field, field);
    assert_eq!(scaled.area, face.area);
    assert_eq!(display.host.field_text(field.node), "tIcKeT 12");
    display.dispatch(Input::FieldTab(false), show).unwrap();
    assert_eq!(display.host.focus(), display.host.find("home"));
    display
        .dispatch(Input::Resize((640, 480), 96), show)
        .unwrap();
    assert_eq!(
        display.host.text("entry-120").as_deref(),
        Some("Ticket 120")
    );
    assert_eq!(
        display.host.text("count").as_deref(),
        Some("8 matches on this page")
    );
    assert!(display.host.find("open-0").is_none());
    let key = |app: &mut Display<DirectoryCalls>, name| {
        app.dispatch(Input::Stroke(name, Default::default(), false), show)
            .unwrap()
    };
    key(&mut display, "End");
    assert!(display
        .host
        .text("detail")
        .unwrap()
        .starts_with("Ticket 127"));
    filter(&mut display, "Ticket 120");
    assert!(display.host.text("detail").is_none());
    key(&mut display, "Home");
    assert!(display
        .host
        .text("detail")
        .unwrap()
        .starts_with("Ticket 120"));
    filter(&mut display, "Tea");
    assert!(display.host.find("empty-filter").is_some());
    filter(&mut display, "");
    assert!(display
        .host
        .text("detail")
        .unwrap()
        .starts_with("Ticket 120"));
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
    let key = |display: &mut Display<DirectoryCalls>, name, held, repeat| {
        display
            .dispatch(Input::Stroke(name, held, repeat), show)
            .unwrap();
        settle(display);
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
    assert_eq!(
        key(&mut display, "PageDown", ctrl, false).as_deref(),
        Some("Ticket 127")
    );
    assert_eq!(
        key(&mut display, "PageDown", ctrl, true).as_deref(),
        Some("Ticket 127")
    );
    assert_eq!(
        key(&mut display, "PageUp", ctrl, false).as_deref(),
        Some("Morning")
    );
    fs::write(temp.path().join("Breakfast"), "tea").unwrap();
    assert_eq!(
        key(&mut display, "F5", plain, false).as_deref(),
        Some("Breakfast")
    );
    for _ in 0..5 {
        key(&mut display, "Tab", plain, false);
    }
    assert_eq!(
        key(&mut display, "Enter", plain, false).as_deref(),
        Some("Tea")
    );
    assert_eq!(
        key(&mut display, "ArrowUp", alt, false).as_deref(),
        Some("Breakfast")
    );

    let visible = |app: &Display<DirectoryCalls>, index| {
        let node = app.host.find(&format!("open-{index}")).unwrap();
        assert!(
            app.host.presented().unwrap().controls.iter().any(|c| {
                c.node == node && c.rect.y >= c.clip.y && c.rect.y + c.rect.h <= c.clip.y + c.clip.h
            }),
            "hidden row {index}"
        );
    };
    key(&mut display, "End", plain, false);
    assert_eq!(
        display.host.text("detail").as_deref(),
        Some("Ticket 125    /    3 bytes")
    );
    visible(&display, 127);
    key(&mut display, "ArrowUp", plain, false);
    visible(&display, 126);
    assert_eq!(
        display.host.text("detail").as_deref(),
        Some("Ticket 124    /    3 bytes")
    );
    key(&mut display, "Home", plain, false);
    visible(&display, 0);
    key(&mut display, "ArrowDown", plain, false);
    key(&mut display, "Enter", plain, false);
    assert_eq!(display.host.text("entry-0").as_deref(), Some("Tea"));
    assert_eq!(display.host.text("detail"), None);

    let (copied, receive) = mpsc::channel();
    display
        .host
        .on_copy(move |text| copied.send(text.to_owned()).unwrap());
    key(&mut display, "c", ctrl, false);
    assert!(receive.try_recv().is_err());
    fs::write(temp.path().join("Morning/星.md"), "tea").unwrap();
    key(&mut display, "F5", plain, false);
    key(&mut display, "End", plain, false);
    key(&mut display, "c", ctrl, false);
    assert_eq!(receive.try_recv().unwrap(), "星.md");
    key(&mut display, "F5", plain, false);
    assert_eq!(display.host.text("detail"), None);
    key(&mut display, "c", ctrl, false);
    assert!(receive.try_recv().is_err());
    assert_eq!(
        key(&mut display, "Home", ctrl, false).as_deref(),
        Some("Breakfast")
    );
    key(&mut display, "ArrowDown", plain, false);
    assert_eq!(
        display.host.text("detail").as_deref(),
        Some("Breakfast    /    3 bytes")
    );
    assert!(display.host.find("selection").is_some());
    assert_eq!(display.host.focus(), display.host.find("selection"));
    key(&mut display, "Enter", plain, false);
    assert_eq!(display.host.text("detail"), None);
    let folder = display.host.find("open-1").unwrap();
    let row = display
        .host
        .presented()
        .unwrap()
        .controls
        .iter()
        .find(|c| c.node == folder)
        .unwrap()
        .rect;
    display
        .dispatch(Input::Context(Some((row.x + 8, row.y + 8))), show)
        .unwrap();
    assert_eq!(
        display.host.text("detail").as_deref(),
        Some("Morning    /    Enter to open")
    );
    key(&mut display, "c", ctrl, false);
    assert_eq!(receive.try_recv().unwrap(), "Morning");
    let menu = display.host.shortcut().unwrap();
    assert_eq!(
        menu.actions,
        [
            ("Open folder".into(), true),
            ("Copy name".into(), true),
            ("Refresh".into(), true),
        ]
    );
    display.host.invoke_shortcut(&menu, 1).unwrap();
    assert_eq!(receive.try_recv().unwrap(), "Morning");
    key(&mut display, "F5", plain, false);
    display.host.invoke_shortcut(&menu, 0).unwrap();
    assert_eq!(display.host.text("entry-0").as_deref(), Some("Breakfast"));
    key(&mut display, "Home", plain, false);
    display.dispatch(Input::Context(None), show).unwrap();
    let file = display.host.shortcut().unwrap();
    assert!(!file.actions[0].1);
    key(&mut display, "ArrowDown", plain, false);
    display.dispatch(Input::Context(None), show).unwrap();
    let folder = display.host.shortcut().unwrap();
    display.host.invoke_shortcut(&folder, 0).unwrap();
    display.dispatch(Input::Tick, show).unwrap();
    settle(&mut display);
    assert_eq!(display.host.text("entry-0").as_deref(), Some("Tea"));
}
