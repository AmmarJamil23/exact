//! The text editor's context menu, shown by Windows (`crate::edit_menu`)
//! once the frame that asked for it is drawn.
use super::*;

impl<D: DataSource + Default + 'static> App<D> {
    pub(super) fn show_edit_menu(&mut self) {
        let Some(menu) = self.edit_menu.take() else {
            return;
        };
        let (Some(window), Some(p)) = (&self.window, &mut self.presenter) else {
            return;
        };
        if !p.edit_menu_valid(&menu) {
            return;
        }
        let Ok(handle) = window.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let picked = crate::edit_menu::show(handle.hwnd.get(), &menu, self.scale as f32);
        let now = Self::input_time(p, self.started, self.config.agent);
        crate::keyboard::sync(p, None);
        match picked {
            // A choice from the edit menu is the person's act
            Ok(Some(action)) => p.person(now, |p| p.edit_menu_action(&menu, action)),
            Ok(None) => {}
            Err(error) => eprintln!("exact-windows: {error}"),
        }
        self.caret.activity(Instant::now());
        window.request_redraw();
    }
}

/// The secondary button going `down` or up at (x, y), with `others` the
/// buttons still held: the menu its release opens from the node under it
/// (its `contextmenu`, its `contextPopover`, then a field's edit menu).
/// Only a release that ends a press the presenter still held opens one, as
/// on Linux: a press the presenter let go (a lost or abandoned pointer)
/// opens nothing at its release.
pub(super) fn secondary_button<D: DataSource>(
    p: &mut Presenter<D>,
    down: bool,
    (x, y): (f32, f32),
    now: f64,
    others: u32,
) -> Option<exact_painted::presenter::edit_menu::EditMenu> {
    let ended = p.pointer_aux(2, down, x, y, now);
    (ended && others == 0)
        .then(|| p.edit_menu_at((x, y)))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_painted::presenter::PainterChoice;

    #[test]
    fn only_a_release_ending_a_held_press_opens_the_menu() {
        let plan = contract::compile(
            "component App
  state menus = 0
  action menu
    menus = menus + 1
  view
    column width=300 height=200
      box contextmenu=menu width=200 height=100
      input value=\"words\" width=200 height=40
",
        )
        .unwrap()
        .encode();
        let (mut p, warning) = Presenter::boot_with(
            &plan,
            (),
            (300., 200.),
            1.,
            Default::default(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(warning.is_none(), "{warning:?}");
        p.frame();
        let menus = |p: &Presenter<()>| p.host().runner().slot("menus").cloned();
        let click = |p: &mut Presenter<()>, at, now: f64, others, lose: bool| {
            assert!(secondary_button(p, true, at, now, others).is_none());
            if lose {
                p.pointer_abandoned(now + 1.).unwrap();
            }
            secondary_button(p, false, at, now + 2., others)
        };
        assert!(click(&mut p, (20., 20.), 10., 0, false).is_none());
        assert_eq!(menus(&p), Some(exact_runner::Value::Number(1.)));
        // A press let go before its release, or one with another button
        // still down, opens nothing.
        assert!(click(&mut p, (20., 20.), 20., 0, true).is_none());
        assert!(click(&mut p, (20., 20.), 30., 1, false).is_none());
        assert_eq!(menus(&p), Some(exact_runner::Value::Number(1.)));
        // A field's own menu.
        assert!(click(&mut p, (20., 120.), 40., 0, false).is_some());
        assert!(click(&mut p, (20., 120.), 50., 0, true).is_none());
    }
}
