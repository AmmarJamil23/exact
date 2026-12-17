use super::*;
use std::{cell::Cell, mem::ManuallyDrop};
use windows_core::{implement, ComObject, Interface, Ref};

#[implement(ITfCompositionSink)]
struct Sink;

impl ITfCompositionSink_Impl for Sink_Impl {
    fn OnCompositionTerminated(&self, _: u32, _: Ref<ITfComposition>) -> Result<()> {
        Ok(())
    }
}

enum Action {
    Begin,
    Commit(ITfComposition),
    Replace,
    Move,
}

#[implement(ITfEditSession)]
struct Session {
    context: ITfContext,
    action: Action,
    started: Cell<Option<ITfComposition>>,
}

impl ITfEditSession_Impl for Session_Impl {
    fn DoEditSession(&self, cookie: u32) -> Result<()> {
        unsafe {
            let range = self.context.GetStart(cookie)?;
            let span = range.cast::<ITfRangeACP>()?;
            let text = [0x6771, 0x4eac];
            span.SetExtent(2, 1)?;
            let (start, length) = match &self.action {
                Action::Begin => {
                    let owner = self.context.cast::<ITfContextComposition>()?;
                    let sink: ITfCompositionSink = Sink.into();
                    self.started
                        .set(Some(owner.StartComposition(cookie, &range, &sink)?));
                    return range.SetText(cookie, 0, &text);
                }
                Action::Commit(composition) => {
                    composition.EndComposition(cookie)?;
                    (2, 2)
                }
                Action::Replace => {
                    range.SetText(cookie, 0, &text)?;
                    (2, 2)
                }
                Action::Move => (0, 0),
            };
            span.SetExtent(start, length)?;
            let selection = TF_SELECTION {
                range: ManuallyDrop::new(Some(range)),
                style: TF_SELECTIONSTYLE {
                    ase: TF_AE_START,
                    ..Default::default()
                },
            };
            let result = self
                .context
                .SetSelection(cookie, std::slice::from_ref(&selection));
            drop(ManuallyDrop::into_inner(selection.range));
            result
        }
    }
}

#[test]
#[ignore = "run alone on a signed-in Windows desktop"]
fn seeded_redo_keeps_the_selection_at_unlock() -> Result<()> {
    let _desktop = isolated::enter()?;
    let window = window()?;
    let hwnd = window.0;
    show(hwnd)?;
    let text = "🦊京 ".to_owned() + &"Latin עברית كتب ".repeat(2048);
    for compose in [true, false] {
        let (store, binding, line) = shown(hwnd, &text)?;
        let write = |action| -> Result<_> {
            let session = ComObject::new(Session {
                context: binding.context().clone(),
                action,
                started: Cell::default(),
            });
            unsafe {
                binding
                    .context()
                    .RequestEditSession(
                        binding.client(),
                        &session.to_interface::<ITfEditSession>(),
                        TF_ES_SYNC | TF_ES_READWRITE,
                    )?
                    .ok()?;
            }
            Ok(session.started.take())
        };
        if compose {
            let composition = write(Action::Begin)?.unwrap();
            assert_eq!(store.composition(), Some(2..4));
            assert!(!store.undo()?);
            draw(hwnd, &line, &store)?;
            assert_eq!(query(&binding, 2)?.2, Some(2));
            write(Action::Commit(composition))?;
        } else {
            write(Action::Replace)?;
        }
        assert!(!store.is_composing());
        let selected = || -> Result<_> {
            draw(hwnd, &line, &store)?;
            Ok((store.selected_text()?, store.painted_selection()))
        };
        assert_eq!(selected()?, ("東京".into(), Some((2..4, 2))));
        // A selection in a later write lock must leave Redo alone.
        write(Action::Move)?;
        assert_eq!(store.selection(), 0..0);
        assert!(store.undo()?);
        assert_eq!(store.value()?, text);
        assert_eq!(store.selection(), 2..2);
        assert!(!store.undo()?);
        if compose {
            let length = text.encode_utf16().count();
            store.set_limit(length);
            let rejected = write(Action::Begin)?.unwrap();
            write(Action::Commit(rejected))?;
            assert!(!store.is_composing());
            assert_eq!(store.value()?, text);
            assert_eq!(store.selection(), 2..2);
            assert_eq!(store.history_steps(), (false, true));
            store.set_limit(length + 1);
        }
        assert!(store.redo()?);
        assert_eq!(
            selected()?,
            ("東京".into(), Some((2..4, 2))),
            "compose={compose}"
        );
        store.navigate(Motion::Right, true)?;
        assert_eq!(store.selected_text()?, "京");
    }
    Ok(())
}
