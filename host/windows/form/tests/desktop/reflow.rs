//! Compare keys sent during wrapping with the same keys on painted rows.
#[path = "../../../tests/desktop/isolated.rs"]
mod isolated;
use super::*;
use exact_windows_editor::tsf::Motion;
use std::time::Instant;

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_edit_keys_wait_for_wrapped_movement() -> Result<()> {
    run(include_str!("../../letter.contract"), Trial::Reflow)
}

#[test]
#[ignore = "run alone in a signed-in Windows session with TSF"]
fn seeded_read_only_permits_only_selection_and_copy() -> Result<()> {
    let source = include_str!("../../letter.contract").replace("input=edit", "readonly=true");
    run(&source, Trial::ReadOnly)
}

fn run(source: &str, trial: Trial<'_>) -> Result<()> {
    let _desktop = isolated::enter()?;
    let plan = contract::compile(source).unwrap();
    let plan = FormPlan::decode(&plan.encode()).unwrap();
    unsafe {
        exact_windows::with_window(Some(root), |hwnd| {
            check_form(HWND(hwnd), plan, trial).map_err(|e| e.to_string())
        })
        .unwrap();
        UnregisterClassW(w!("ExactField"), Some(GetModuleHandleW(None)?.into()))?;
    }
    Ok(())
}

unsafe fn press_key(
    window: &Window,
    note: &Control,
    key: VIRTUAL_KEY,
    ctrl: bool,
    shift: bool,
    count: isize,
) -> Result<()> {
    let hwnd = note.hwnd;
    let mut saved = [0; 256];
    GetKeyboardState(&mut saved)?;
    let mut keys = [0; 256];
    if ctrl {
        keys[VK_CONTROL.0 as usize] = 0x80;
    }
    if shift {
        keys[VK_SHIFT.0 as usize] = 0x80;
    }
    SetKeyboardState(&keys)?;
    let result = note.key(
        window,
        &MSG {
            hwnd,
            message: WM_KEYDOWN,
            wParam: WPARAM(key.0 as usize),
            lParam: LPARAM(count),
            ..Default::default()
        },
    );
    SetKeyboardState(&saved)?;
    assert!(result?);
    Ok(())
}

pub(super) unsafe fn check_read_only(window: &Window, events: &Receiver<Event>) -> Result<()> {
    let fields = &window.children().fields;
    let note = &fields[1];
    window.activate(0);
    window.tab(Some(fields[0].hwnd), false)?;
    assert_eq!(GetFocus(), note.hwnd);
    let press = |key| press_key(window, note, key, false, false, 1);
    let selected = |expected| -> Result<()> {
        let mut copied = None;
        note.transfer_with(window, WM_COPY, |store| {
            copied = Some(store.selected_text()?);
            Ok(None)
        })?;
        assert_eq!(copied.as_deref(), Some(expected));
        Ok(())
    };
    press_key(window, note, VK_A, true, false, 1)?;
    selected("A walk by the river?")?;
    note.menu_with(window, LPARAM(-1), |menu, _| {
        let enabled = |id| GetMenuState(menu, id, MF_BYCOMMAND) & (MF_GRAYED | MF_DISABLED).0 == 0;
        assert!(enabled(WM_COPY));
        assert!(!enabled(WM_CUT) && !enabled(WM_CLEAR) && !enabled(WM_PASTE));
        WM_CUT
    })?;
    for command in [WM_CUT, WM_PASTE, WM_CLEAR] {
        note.transfer_with(window, command, |_| panic!("unexpected clipboard access"))?;
    }
    note.handle(window, WM_CHAR, WPARAM(65), LPARAM(1))?;
    note.handle(window, WM_UNICHAR, WPARAM(0x1f98a), LPARAM(1))?;
    for key in [VK_DELETE, VK_BACK, VK_RETURN] {
        press(key)?;
    }
    assert_eq!(note.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 0);
    selected("A walk by the river?")?;
    press(VK_LEFT)?;
    selected("")?;
    assert!(events
        .try_iter()
        .all(|event| matches!(event, Event::Paint(_))));
    press(VK_TAB)?;
    assert_eq!(GetFocus(), fields[0].hwnd);
    fields[0].handle(window, WM_CHAR, WPARAM(66), LPARAM(1))?;
    assert!(events
        .try_iter()
        .any(|event| matches!(event, Event::Edit(e) if e.inserted == "B")));
    Ok(())
}

pub(super) unsafe fn check(
    window: &Window,
    form: &mut Form,
    events: &Receiver<Event>,
) -> Result<()> {
    // A pending paint anywhere on this thread would keep the wait for
    // the editor's next layout awake.
    UpdateWindow(window.hwnd).ok()?;
    for field in &window.children().fields {
        UpdateWindow(field.hwnd).ok()?;
    }
    window.activate(1);
    let note = &window.children().fields[1];
    let hwnd = note.hwnd;
    assert_eq!(GetFocus(), hwnd);
    let press = |key, ctrl, count| press_key(window, note, key, ctrl, false, count);
    let edits = || {
        events.try_iter().filter_map(|event| match event {
            Event::Edit(edit) => Some(edit),
            Event::Paint(_) => None,
            _ => panic!("unexpected form action"),
        })
    };
    let drain = |form: &mut Form, first: Option<Edit>| {
        let mut changes = Vec::new();
        for edit in first.into_iter().chain(edits()) {
            changes.push((edit.replaced.clone(), edit.inserted.clone()));
            form.edit(edit).unwrap();
        }
        changes
    };
    let paste = |form: &mut Form, text: &str| -> Result<()> {
        note.transfer_with(window, WM_PASTE, |store| {
            store.navigate(Motion::SelectAll, false)?;
            Ok(None)
        })?;
        note.transfer_with(window, WM_PASTE, |_| Ok(Some(text.to_owned())))?;
        assert_eq!(drain(form, None).len(), 1);
        Ok(())
    };
    let long = "Latin עברית كتب ".repeat(4096);
    let expected = long.encode_utf16().count();
    let mut late = Vec::new();
    for tail in [" ", "🦊", "👩‍🚒", "e\u{301}", "🇬🇧"] {
        let text = format!("{long}{tail}");
        let start = Instant::now();
        paste(form, &text)?;
        press(VK_LEFT, false, 1)?;
        note.handle(window, WM_CHAR, WPARAM(b'X' as usize), LPARAM(1))?;
        let first = edits().next();
        if first.is_none() {
            late.push(tail);
        }
        let placed = settle(hwnd)?;
        GdiFlush().ok()?;
        println!(
            "{expected} units before {tail}, through flush {:?}",
            start.elapsed()
        );
        assert_eq!(drain(form, first), [(expected..expected, "X".into())]);
        assert_eq!(note.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
        settle(hwnd)?;
        assert_eq!(drain(form, None), [(expected..expected + 1, String::new())]);
        press(VK_END, true, 1)?;
        press(VK_LEFT, false, 1)?;
        note.handle(window, WM_CHAR, WPARAM(b'X' as usize), LPARAM(1))?;
        assert_eq!(settle(hwnd)?, placed);
        assert_eq!(drain(form, None), [(expected..expected, "X".into())]);
    }
    assert!(late.is_empty(), "Left waited for layout before {late:?}");

    let mut early = Vec::new();
    let mut times = Vec::new();
    for (index, (key, ctrl)) in [
        (VK_BACK, false),
        (VK_DELETE, false),
        (VK_RETURN, false),
        (VK_BACK, true),
        (VK_DELETE, true),
    ]
    .into_iter()
    .enumerate()
    {
        let text = format!(
            "{index} {}{}",
            "Latin עברית كتب ".repeat(4096),
            "alpha beta ".repeat(30)
        );
        paste(form, &text)?;
        let mut reference = None;
        for queued in [true, false] {
            if !queued {
                press(VK_END, true, 1)?;
                settle(hwnd)?;
            }
            press(VK_UP, false, 1)?;
            press(VK_HOME, false, 1)?;
            let before = (!queued).then(|| caret(hwnd).unwrap());
            let start = Instant::now();
            press(key, ctrl, 2)?;
            let dispatch = start.elapsed();
            // Keep engine work outside both timings, even on a failing build.
            let first = edits().next();
            if queued && first.is_some() {
                early.push((key, ctrl));
            }
            if !queued {
                settle(hwnd)?;
            }
            for unit in "🦊".encode_utf16() {
                note.handle(window, WM_CHAR, WPARAM(unit as usize), LPARAM(1))?;
            }
            let after = settle(hwnd)?;
            GdiFlush().ok()?;
            times.push((key, ctrl, queued, dispatch, start.elapsed()));
            let changes = drain(form, first);
            assert_eq!(changes.len(), 2);
            let (at, inserted) = &changes[0];
            if key == VK_RETURN {
                assert!(at.is_empty());
                assert_eq!(inserted, "\n\n");
            } else {
                assert!(inserted.is_empty());
                assert!(if ctrl { at.len() > 2 } else { at.len() == 2 });
            }
            assert_eq!(changes[1].1, "🦊");
            let point = at.start + inserted.len();
            assert_eq!(changes[1].0, point..point);

            for _ in 0..2 {
                assert_eq!(note.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
                settle(hwnd)?;
                assert_eq!(drain(form, None).len(), 1);
            }
            let restored = caret(hwnd)?;
            note.transfer_with(window, WM_PASTE, |store| {
                assert!(store.value()? == text);
                Ok(None)
            })?;
            if let Some(before) = before {
                assert_eq!(before, restored);
            }
            let result = (changes, after, restored);
            if queued {
                reference = Some(result);
            } else {
                assert_eq!(reference, Some(result));
            }
        }
    }
    for (key, ctrl, queued, dispatch, total) in times {
        println!(
            "{key:?} ctrl={ctrl} queued={queued} dispatch {dispatch:?}, through flush {total:?}"
        );
    }
    assert!(early.is_empty(), "shaped during key dispatch {early:?}");

    let text = format!("{long}{}", "alpha beta ".repeat(30));
    paste(form, &text)?;
    let mut reference = None;
    for queued in [true, false] {
        if !queued {
            press(VK_END, true, 1)?;
            settle(hwnd)?;
        }
        press(VK_UP, false, 1)?;
        press(VK_HOME, false, 1)?;
        press(VK_BACK, true, 2)?;
        let start = Instant::now();
        press(VK_Z, true, 1)?;
        press(VK_Y, true, 1)?;
        press(VK_Z, true, 1)?;
        press_key(window, note, VK_Z, true, true, 1)?;
        let dispatch = start.elapsed();
        if queued {
            assert!(edits().next().is_none(), "history forced pending rows");
        }
        let placed = settle(hwnd)?;
        GdiFlush().ok()?;
        println!(
            "history queued={queued} dispatch {dispatch:?}, through flush {:?}",
            start.elapsed()
        );
        let changes = drain(form, None);
        let [delete, undo, redo, again, shifted] = changes.as_slice() else {
            panic!("history lost a change");
        };
        assert!(delete.0.len() > 2 && delete.1.is_empty());
        assert_eq!(undo.0, delete.0.start..delete.0.start);
        let units = text.encode_utf16().collect::<Vec<_>>();
        assert_eq!(
            undo.1,
            String::from_utf16(&units[delete.0.clone()]).unwrap()
        );
        assert_eq!(delete, redo);
        assert_eq!(undo, again);
        assert_eq!(redo, shifted);
        assert_eq!(note.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
        let restored = settle(hwnd)?;
        assert_eq!(drain(form, None), std::slice::from_ref(undo));
        let result = (changes, placed, restored);
        if queued {
            reference = Some(result);
        } else {
            assert_eq!(reference, Some(result));
        }
    }

    // A synchronous Undo must see the result of the queued Redo.
    paste(form, &"A".repeat(16384))?;
    press(VK_HOME, false, 1)?;
    press(VK_BACK, false, 1)?;
    press(VK_Z, true, 2)?;
    press(VK_Y, true, 2)?;
    assert!(edits().next().is_none());
    assert_eq!(note.handle(window, WM_UNDO, WPARAM(0), LPARAM(0))?.0, 1);
    let changes = drain(form, None);
    assert_eq!(changes.len(), 4);
    assert_eq!(changes[0], changes[2]);
    assert_eq!(changes[1], changes[3]);
    assert_eq!(changes[3].1, "A");
    settle(hwnd)?;

    // Tab must finish the old field's queue before handing off focus.
    paste(form, &"W".repeat(16384))?;
    press(VK_UP, false, 1)?;
    press(VK_HOME, false, 1)?;
    press(VK_DELETE, false, 3)?;
    press(VK_RETURN, false, 1)?;
    assert!(drain(form, None).is_empty());
    press(VK_TAB, false, 1)?;
    assert_eq!(GetFocus(), window.children().fields[0].hwnd);
    let changes = drain(form, None);
    let [(deleted, empty), (inserted, newline)] = &changes[..] else {
        panic!("lost edits during focus transfer");
    };
    assert!(deleted.len() == 3 && empty.is_empty());
    assert_eq!(*inserted, deleted.start..deleted.start);
    assert_eq!(newline, "\n");

    // A refused line break must still reveal the pending Home.
    window.activate(1);
    press(VK_HOME, true, 1)?;
    let left = settle(hwnd)?.left;
    paste(form, &"M".repeat(16384))?;
    note.set_limit(Some(16384));
    press(VK_HOME, false, 1)?;
    press(VK_RETURN, false, 2)?;
    assert_eq!(settle(hwnd)?.left, left);
    assert!(drain(form, None).is_empty());

    // Replace the TSF sink only while the queued keys run. Move the
    // caret during Home or after X, before the following input.
    note.set_limit(None);
    let manager: ITfThreadMgr = CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER)?;
    manager.Activate()?;
    let document = manager.GetFocus()?;
    let context = document.GetTop()?;
    let store = note.store();
    let text = store.to_interface::<ITextStoreACP>();
    for (sample, reply, mask, key, expected) in [
        ("B", Reply::Move, TS_AS_SEL_CHANGE, None, ""),
        ("C", Reply::Move, TS_AS_TEXT_CHANGE, None, "X"),
        ("D", Reply::Read, TS_AS_SEL_CHANGE, None, "XZ"),
        ("E", Reply::Repeat, TS_AS_SEL_CHANGE, None, "XZ"),
        ("F", Reply::Move, TS_AS_TEXT_CHANGE, Some(VK_DELETE), "X"),
        ("G", Reply::Move, TS_AS_TEXT_CHANGE, Some(VK_Z), "X"),
        ("H", Reply::Start, TS_AS_SEL_CHANGE, None, ""),
    ] {
        paste(form, &sample.repeat(16384))?;
        press(VK_HOME, false, 1)?;
        note.handle(window, WM_CHAR, WPARAM(b'X' as usize), LPARAM(1))?;
        if let Some(key) = key {
            press(key, key == VK_Z, 1)?;
        } else {
            note.handle(window, WM_CHAR, WPARAM(b'Z' as usize), LPARAM(1))?;
        }
        assert!(edits().next().is_none());
        document.Pop(TF_POPF_ALL)?;
        let service = windows_core::ComObject::new(Listener {
            text: text.clone(),
            reply,
            fired: Cell::new(false),
        });
        let sink = service.to_interface::<ITextStoreACPSink>();
        text.AdviseSink(&ITextStoreACPSink::IID, &sink, mask)?;
        let placed = settle(hwnd);
        text.UnadviseSink(&sink)?;
        document.Push(&context)?;
        placed?;
        assert!(service.fired.get());
        let delivered = drain(form, None);
        assert_eq!(delivered.len(), expected.len(), "splices for {sample}");
        let typed: String = delivered.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(typed, expected, "queued text for {sample}");
        if matches!(reply, Reply::Move) {
            assert_eq!(store.selection(), 1..1);
            note.handle(window, WM_CHAR, WPARAM(b'Y' as usize), LPARAM(1))?;
            assert_eq!(drain(form, None), [(1..1, "Y".to_owned())]);
        }
    }
    manager.Deactivate()
}

#[derive(Clone, Copy)]
enum Reply {
    Read,
    Repeat,
    Move,
    Start,
}

#[implement(ITextStoreACPSink, Agile = false)]
struct Listener {
    text: ITextStoreACP,
    reply: Reply,
    fired: Cell<bool>,
}

impl ITextStoreACPSink_Impl for Listener_Impl {
    fn OnLockGranted(&self, _: TEXT_STORE_LOCK_FLAGS) -> Result<()> {
        unsafe {
            let mut selection = [TS_SELECTION_ACP::default()];
            let mut count = 0;
            self.text
                .GetSelection(TS_DEFAULT_SELECTION, &mut selection, &mut count)?;
            if count != 1 {
                return Err(E_UNEXPECTED.into());
            }
            match self.reply {
                Reply::Read => return Ok(()),
                Reply::Repeat => (),
                Reply::Start => selection[0].style.ase = TS_AE_START,
                Reply::Move => {
                    selection[0].acpStart = 1;
                    selection[0].acpEnd = 1;
                }
            }
            self.text.SetSelection(&selection)
        }
    }

    fn OnSelectionChange(&self) -> Result<()> {
        if self.fired.replace(true) {
            return Ok(());
        }
        let access = match self.reply {
            Reply::Read => TS_LF_READ,
            _ => TS_LF_READWRITE,
        };
        unsafe { self.text.RequestLock(TS_LF_SYNC | access.0)?.ok() }
    }

    fn OnTextChange(&self, _: TEXT_STORE_TEXT_CHANGE_FLAGS, _: *const TS_TEXTCHANGE) -> Result<()> {
        self.OnSelectionChange()
    }
    fn OnLayoutChange(&self, _: TsLayoutCode, _: u32) -> Result<()> {
        Ok(())
    }
    fn OnStatusChange(&self, _: u32) -> Result<()> {
        Ok(())
    }
    fn OnAttrsChange(&self, _: i32, _: i32, _: u32, _: *const windows_core::GUID) -> Result<()> {
        Ok(())
    }
    fn OnStartEditTransaction(&self) -> Result<()> {
        Ok(())
    }
    fn OnEndEditTransaction(&self) -> Result<()> {
        Ok(())
    }
}
