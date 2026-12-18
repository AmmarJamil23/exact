use super::*;
use exact_painted::presenter::{PainterChoice, ReloadResult};
use winit::{
    dpi::PhysicalPosition,
    event::{
        DeviceId, Touch,
        TouchPhase::{self, *},
    },
};

fn button() -> (Presenter<()>, Vec<u8>) {
    let plan = contract::compile(
        r#"component App
  state heard = ""
  action down(e: PointerEvent)
    heard = `${heard}d${e.pointerId}:${e.isPrimary}@${e.clientX},${e.clientY};`
  action moved(e: PointerEvent)
    heard = `${heard}m${e.pointerId}@${e.clientX};`
  action up(e: PointerEvent)
    heard = `${heard}u${e.pointerId};`
  action cancel(e: PointerEvent)
    heard = `${heard}c${e.pointerId};`
  action menu(e: PointerEvent)
    heard = `${heard}menu:${e.pointerType};`
  action hit(e: MouseEvent)
    heard = `${heard}hit:${e.pointerType};`
  view
    column width=240 height=160
      button "Hit" width=200 height=80 pointerdown=down pointermove=moved pointerup=up pointercancel=cancel contextmenu=menu press=hit
      text heard testId="heard"
"#,
    )
    .unwrap()
    .encode();
    let (mut p, warning) = Presenter::boot_with(
        &plan,
        (),
        (240., 160.),
        2.,
        Default::default(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(warning.is_none(), "{warning:?}");
    p.frame();
    (p, plan)
}

fn heard(p: &Presenter<()>) -> &str {
    p.host().runner().slot("heard").unwrap().as_str().unwrap()
}

fn finger(id: u64, phase: TouchPhase, x: f64) -> Touch {
    Touch {
        device_id: DeviceId::dummy(),
        phase,
        location: PhysicalPosition::new(x, 60.),
        force: None,
        id,
    }
}

#[test]
fn a_tap_uses_logical_coordinates_and_one_touch_press() {
    let (mut p, _) = button();
    let mut input = Input::default();
    for (i, phase) in [Moved, Started, Started, Ended, Ended]
        .into_iter()
        .enumerate()
    {
        input
            .touch(&mut p, finger(0, phase, 80.), 2., true, 10. * i as f64)
            .unwrap();
    }
    assert_eq!(heard(&p), "d2:true@40,30;u2;hit:touch;");
}

#[test]
fn a_second_finger_keeps_its_path_and_holds_reload_past_the_first_lift() {
    let (mut p, plan) = button();
    let mut input = Input::default();
    let first = 1;
    let other = first + (1 << 32);
    for (i, event) in [
        finger(first, Started, 80.),
        finger(other, Started, 160.),
        finger(first, Ended, 80.),
        finger(other, Moved, 460.),
    ]
    .into_iter()
    .enumerate()
    {
        input
            .touch(&mut p, event, 2., true, 10. * i as f64)
            .unwrap();
    }
    assert_eq!(
        heard(&p),
        "d2:true@40,30;d3:false@80,30;u2;hit:touch;m3@230;"
    );
    assert_eq!(p.reload(&plan, ()).unwrap(), ReloadResult::Held("pointer"));
    input
        .touch(&mut p, finger(other, Cancelled, 460.), 2., true, 50.)
        .unwrap();
    assert!(heard(&p).ends_with("c3;"));
    assert_eq!(p.reload(&plan, ()).unwrap(), ReloadResult::Applied(None));
}

#[test]
fn a_cancel_lost_focus_or_uncertified_lift_cannot_click_or_hold_reload() {
    for stop in [Some(Cancelled), Some(Ended), None] {
        let (mut p, plan) = button();
        let mut input = Input::default();
        input
            .touch(&mut p, finger(9, Started, 80.), 2., true, 0.)
            .unwrap();
        match stop {
            None => input.window_focused(&mut p, false, 10.),
            Some(stop) => input.touch(&mut p, finger(9, stop, 80.), 2., stop != Ended, 10.),
        }
        .unwrap();
        input
            .touch(&mut p, finger(9, Ended, 80.), 2., true, 20.)
            .unwrap();
        assert_eq!(heard(&p), "d2:true@40,30;c2;");
        assert_eq!(p.reload(&plan, ()).unwrap(), ReloadResult::Applied(None));
    }
}

#[test]
fn holding_a_button_opens_its_context_menu_once_instead_of_pressing_it() {
    // The Linux host selects this look process-wide before boot. Only the
    // neutral look serves context menus without a separate window painter.
    const CHILD: &str = "EXACT_LINUX_TOUCH_MENU_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(result.success());
        return;
    }
    exact_painted::app::show_neutral_look();
    let (mut p, _) = button();
    let mut input = Input::default();
    input
        .touch(&mut p, finger(9, Started, 80.), 2., true, 10.)
        .unwrap();
    assert_eq!(p.contact_position(), Some((40., 30.)));
    assert_eq!(input.touches.wait(&mut p, 509., true), Some(1.));
    assert_eq!(heard(&p), "d2:true@40,30;");
    assert_eq!(input.touches.wait(&mut p, 510., true), None);
    assert_eq!(input.touches.wait(&mut p, 600., true), None);
    input
        .touch(&mut p, finger(9, Ended, 80.), 2., true, 610.)
        .unwrap();
    let events = heard(&p);
    assert_eq!(events.matches("menu:touch;").count(), 1, "{events}");
    assert!(!events.contains("hit:"), "{events}");

    // Moving away or adding a finger disarms the hold.
    for event in [finger(9, Moved, 140.), finger(7, Started, 160.)] {
        let (mut p, _) = button();
        let mut input = Input::default();
        input
            .touch(&mut p, finger(9, Started, 80.), 2., true, 10.)
            .unwrap();
        input.touch(&mut p, event, 2., true, 30.).unwrap();
        assert_eq!(input.touches.wait(&mut p, 1000., true), None);
        assert!(!heard(&p).contains("menu:"));
    }
}

#[test]
#[ignore = "run under Xvfb with xvfb-run -a cargo test -p exact-linux --lib touch_window_probe -- --ignored"]
fn touch_window_probe() {
    use winit::{
        application::ApplicationHandler,
        event_loop::{ActiveEventLoop, EventLoop},
        platform::x11::EventLoopBuilderExtX11,
        window::WindowId,
    };

    struct Probe;
    impl ApplicationHandler for Probe {
        fn resumed(&mut self, events: &ActiveEventLoop) {
            let window = events
                .create_window(
                    Window::default_attributes()
                        .with_inner_size(winit::dpi::LogicalSize::new(240., 160.)),
                )
                .unwrap();
            let (mut p, _) = button();
            let mut input = Input::default();
            for (i, phase) in [Started, Ended, Started, Cancelled].into_iter().enumerate() {
                let mut touch = finger(407, phase, 40.);
                touch.location =
                    winit::dpi::LogicalPosition::new(40., 30.).to_physical(window.scale_factor());
                input
                    .handle(
                        &mut p,
                        &window,
                        WindowEvent::Touch(touch),
                        10. + i as f64 * 20.,
                    )
                    .unwrap();
            }
            assert_eq!(heard(&p), "d2:true@40,30;u2;hit:touch;d3:true@40,30;c3;");
            events.exit();
        }

        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
    }
    EventLoop::builder()
        .with_x11()
        .with_any_thread(true)
        .build()
        .unwrap()
        .run_app(&mut Probe)
        .unwrap();
}
