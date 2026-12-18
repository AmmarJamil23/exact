//! Accessible scroll positions start at the top left. A Contract scroll
//! handler still sees offsets relative to the CSS scroll origin.
use accesskit::{Action, ActionData, ActionRequest, Point, TreeId};
use exact_painted::presenter::{
    access::{act, flag, NodeRange},
    accesskit::WindowTree,
    PainterChoice, Presenter,
};

fn boot(source: &str) -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with(
        &contract::compile(source).unwrap().encode(),
        (),
        (320., 240.),
        1.,
        Default::default(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    p
}

#[test]
fn a_reader_can_scroll_back_to_older_messages_in_a_reversed_feed() {
    let mut p = boot(
        r#"component App
  state y = 0
  action moved(x: number, top: number)
    y = round(top)
  view
    column
      text `Offset ${y}`
      box aria-label="Messages" display="flex" flex-direction="column-reverse" overflow-y="auto" width=240 height=120 scroll=moved
        text "Newest" height=120 flex-shrink=0
        text "Oldest" height=120 flex-shrink=0
"#,
    );
    let directions = flag::FORWARD | flag::BACKWARD;
    let check = |p: &mut Presenter<()>, at, available| {
        p.reader_access(1., false).unwrap();
        let feed = p
            .access_told()
            .iter()
            .find(|n| n.name == "Messages")
            .unwrap();
        assert_eq!(feed.flags & directions, available);
        assert_eq!(
            feed.range,
            NodeRange::Scroll {
                offset: (0., at),
                max: (0., 120.)
            }
        );
        let label = format!("Offset {}", at - 120.);
        assert!(p.access_told().iter().any(|n| n.name == label), "{label}");
        feed.id
    };
    let id = check(&mut p, 120., flag::BACKWARD);
    for (action, at, available) in [
        (act::BACKWARD, 48., directions),
        (act::BACKWARD, 0., flag::FORWARD),
        (act::FORWARD, 72., directions),
    ] {
        assert!(p.access_act(id, action, 0., p.host().now()));
        assert!(p.pump(p.host().now()).is_none());
        p.frame();
        assert_eq!(check(&mut p, at, available), id);
    }
}

#[test]
fn window_scroll_actions_reach_the_left_end_of_a_right_to_left_row() {
    let mut p = boot(
        r#"component App
  view
    row aria-label="Albums" direction="rtl" overflow="auto" width=200 height=60
      text "First" width=200 height=180 flex-shrink=0
      text "Last" width=200 height=180 flex-shrink=0
"#,
    );
    let mut tree = WindowTree::default();
    let check = |tree: &mut WindowTree, p: &mut Presenter<()>, (x, y)| {
        let (update, _) = tree.update(p, "Music", (320., 240.), 1., false, |_| false);
        let (id, row) = update
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Albums"))
            .unwrap();
        assert_eq!(row.scroll_x_max(), Some(200.));
        assert_eq!(row.scroll_y_max(), Some(120.));
        assert_eq!(row.scroll_x(), Some(x));
        assert_eq!(row.scroll_y(), Some(y));
        assert_eq!(row.supports_action(Action::ScrollLeft), x > 0.);
        assert_eq!(row.supports_action(Action::ScrollRight), x < 200.);
        *id
    };
    let id = check(&mut tree, &mut p, (200., 0.));
    for (action, data, at) in [
        (
            Action::SetScrollOffset,
            Some(ActionData::SetScrollOffset(Point::new(150., 45.))),
            (150., 45.),
        ),
        (Action::ScrollLeft, None, (0., 45.)),
        (Action::ScrollRight, None, (200., 45.)),
    ] {
        tree.action(
            &mut p,
            ActionRequest {
                action,
                target_node: id,
                target_tree: TreeId::ROOT,
                data,
            },
            40.,
        );
        p.frame();
        assert_eq!(check(&mut tree, &mut p, at), id);
    }
}
