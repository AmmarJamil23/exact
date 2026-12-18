//! Escape from a field leaves the focus where it is, as a browser does,
//! unless a canvas in the app takes keys: then it hands them back to it.

use super::{boot, find};

#[test]
fn escape_keeps_the_focus_in_an_app_without_a_keyed_canvas() {
    let (mut p, _) = boot(
        "component App\n  state note = \"\"\n  action typed(value: string)\n    note = value\n  view\n    column width=100 height=300\n      input testId=\"field\" value=note input=typed height=30\n      button \"Save\" testId=\"save\" height=40\n",
        &[],
    );
    for name in ["field", "save"] {
        let target = find(&p, name);
        p.focus = Some(target);
        p.hardware_key("Escape", "Escape", true, false);
        p.hardware_key("Escape", "Escape", false, false);
        assert_eq!(p.focus(), Some(target), "{name} kept the focus");
    }
}

/// An open confirmation makes the page inert: Escape cancels it even with a
/// canvas that takes keys beneath it, which hears none of them.
#[test]
fn escape_cancels_a_confirmation_over_a_keyed_canvas() {
    let (mut p, path) = boot(
        "component App\n  state sent = 0\n  action send\n    sent = sent + 1\n  action ask\n    showModal(\"ask\")\n  view\n    column width=100 height=300\n      canvas testId=\"pad\" width=100 height=100\n      button testId=\"ask\" press=ask height=30\n        text \"Ask\"\n      dialog id=\"ask\" role=\"alertdialog\" aria-label=\"Send?\"\n        text \"Send it?\"\n        button press=send commandfor=\"ask\" command=\"close\" testId=\"yes\"\n          text \"Send\"\n        button commandfor=\"ask\" command=\"close\" testId=\"no\"\n          text \"Cancel\"\n",
        &["pad"],
    );
    p.serve_requests();
    p.serve_windows(Box::new(Blank));
    p.frame();
    p.tap(find(&p, "ask")).unwrap();
    p.run_commands(|| ());
    p.frame();
    assert!(p.page_inert(), "the confirmation is open");
    p.hardware_key("Escape", "Escape", true, false);
    p.hardware_key("Escape", "Escape", false, false);
    assert!(!p.page_inert(), "Escape cancelled the confirmation");
    super::done(p, path);
}

/// Return on a confirmation with no button focused chooses its one filled
/// button, as `NSAlert` does on the Mac, also over a keyed canvas.
#[test]
fn enter_chooses_a_confirmations_filled_button_over_a_keyed_canvas() {
    let (mut p, path) = boot(
        "component App\n  state sent = 0\n  action send\n    sent = sent + 1\n  action ask\n    showModal(\"ask\")\n  view\n    column width=100 height=300\n      if sent > 0\n        text \"Sent\" testId=\"sent\"\n      canvas testId=\"pad\" width=100 height=100\n      button testId=\"ask\" press=ask height=30\n        text \"Ask\"\n      dialog id=\"ask\" role=\"alertdialog\" aria-label=\"Send?\"\n        text \"Send it?\"\n        button press=send buttonStyle=\"filled\" commandfor=\"ask\" command=\"close\" testId=\"yes\"\n          text \"Send\"\n        button commandfor=\"ask\" command=\"close\" testId=\"no\"\n          text \"Cancel\"\n",
        &["pad"],
    );
    p.serve_requests();
    p.serve_windows(Box::new(Blank));
    p.frame();
    p.tap(find(&p, "ask")).unwrap();
    p.run_commands(|| ());
    p.frame();
    p.hardware_key("Enter", "Enter", true, false);
    p.hardware_key("Enter", "Enter", false, false);
    p.run_commands(|| ());
    p.frame();
    let sent = p.host.preorder().into_iter().any(|id| {
        p.host
            .kernel()
            .node(id)
            .unwrap()
            .props
            .str(exact_kernel::PropId::TestId)
            == Some("sent")
    });
    assert!(sent, "Enter sent");
    super::done(p, path);
}

/// A desktop's windows, painting nothing.
struct Blank;
impl crate::presenter::top::SurfacePainter for Blank {
    fn record(
        &mut self,
        _: (f32, f32),
        _: f32,
        _: &mut dyn FnMut(&mut dyn crate::paint::Backend),
    ) -> Vec<u32> {
        vec![1, 1]
    }
}
