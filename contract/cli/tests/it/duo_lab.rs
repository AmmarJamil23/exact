//! Duo Lab's safe-area screens (LLP 1123 §"Duo Lab"), laid out headlessly: each screen as the
//! one route of a stack, a content owner given what a host reports (its block, its band, the
//! first root's `interactive-widget`, the keyboard, margins), with each box where the screen
//! says it is. The screens' own readouts compare the same boxes with what UIKit reports on a
//! device; these tests check the kernel's half without one. A route's `header` lies in flow here,
//! as on a host that draws it in the page, where iOS lifts it into the navigation bar, so only
//! what lies below it is checked at the top edge.

use crate::source::{boxed, NoData, Source};
use exact_kernel::style::env::{Rect, SegmentGrid};
use exact_kernel::{
    BlockAxis, HostBlock, Kernel, Keyboard, KeyboardPolicy, Offer, OwnerUpdate, PropId,
};
use exact_runner::Runner;
use std::path::Path;

/// The iPhone 18 Pro in portrait: its size, its band, and a docked keyboard's
/// top, measured on iOS 27.0 (LLP 1123 §"Evidence: measured on expo/exact").
const SIZE: (f32, f32) = (402.0, 874.0);
const BAND: [f32; 4] = [62.0, 0.0, 34.0, 0.0];
const KEYBOARD_TOP: f32 = 546.0;
/// A band with a side strip on the trailing edge, as the closed iPhone Duo's 84 points
const STRIP: [f32; 4] = [62.0, 84.0, 34.0, 0.0];

fn boot(plan: exact_plan::Plan) -> Runner<Source> {
    let plan = contract::bake(plan, boxed(NoData)).unwrap();
    Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

/// A fixture of its own, `apps/duo-lab/fixtures/<name>.contract`.
fn fixture(name: &str) -> Runner<Source> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../apps/duo-lab/fixtures/{name}.contract"));
    boot(contract::compile_path(&path).unwrap())
}

/// The screen `component` of `apps/duo-lab/safe-areas/<file>.contract`, as the one route of a
/// stack whose first root says `widget`, as Duo Lab's does.
fn screen(file: &str, component: &str, widget: &str) -> Runner<Source> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/duo-lab");
    let props = match component {
        "KeyboardResizeScreen" => ", autoEdit=false",
        _ => "",
    };
    let src = format!(
        "use {component} from \"./safe-areas/{file}.contract\"\nroutes nav\n  home \"/\"\ncomponent Lab\n  view\n    main testId=\"root\" interactive-widget=\"{widget}\" navigationKey=`${{top(nav).id}}` width=\"100%\" height=\"100%\"\n      for e in stack(nav) key=e.id\n        {component}(routeKey=`${{e.id}}`{props})\n"
    );
    boot(contract::compile_path_source(&dir.join("lab.contract"), &src).unwrap())
}

fn id_of(k: &Kernel, test_id: &str) -> exact_kernel::ViewId {
    k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
}

/// What a host reports of `route`: its block at `size` and its band.
fn report(k: &mut Kernel, route: exact_kernel::ViewId, size: (f32, f32), band: [f32; 4]) {
    let block = HostBlock {
        tactic: Default::default(),
        width: BlockAxis::Is(size.0),
        height: BlockAxis::Is(size.1),
    };
    k.set_host_block(route, Some(block)).unwrap();
    k.set_owner_band(route, Some(band), &[]).unwrap();
}

/// `test_id`'s frame in its owner's space, as x, y, right and bottom, to a hundredth of a point
fn edges(k: &Kernel, test_id: &str) -> [f32; 4] {
    let f = k.node(id_of(k, test_id)).unwrap().frame;
    [f.x, f.y, f.x + f.width, f.y + f.height].map(|v| (v * 100.0).round() / 100.0)
}

/// What `test_id` observes of its safe area, top right bottom left, to a hundredth of a point
fn observed(k: &Kernel, test_id: &str) -> [f32; 4] {
    let all = k.observations_now(id_of(k, test_id)).unwrap();
    let reading = all
        .iter()
        .find(|(f, _)| *f == exact_kernel::style::calc::Family::SafeArea)
        .unwrap()
        .1;
    reading.map(|edge| (edge.expect("the band is available") * 100.0).round() / 100.0)
}

#[test]
fn each_column_ends_where_the_screen_says() {
    let mut r = screen("keyboard-resize", "KeyboardResizeScreen", "resizes-content");
    let k = r.kernel_mut();
    let (root, route) = (id_of(k, "root"), id_of(k, "screen-sa-keyboard-resize"));
    // What a host reports: the first root's policy, the route's block and band
    let widget = k.node(root).unwrap().props.str(PropId::InteractiveWidget);
    assert_eq!(widget, Some("resizes-content"));
    k.set_keyboard_policy(Some(KeyboardPolicy::ResizesContent));
    report(k, route, SIZE, BAND);
    let bottoms = |k: &mut Kernel| {
        k.compute_layout(root, Offer::definite(SIZE.0, SIZE.1))
            .unwrap();
        [
            "screen-sa-keyboard-resize",
            "sa-resize-neither",
            "sa-resize-container",
            "sa-resize-keyboard",
            "sa-resize-both",
        ]
        .map(|t| edges(k, t)[3])
    };
    // The keyboard down: the content root and the page end above the home indicator; ignoring
    // the safe area, or both regions, reaches the screen's bottom
    let safe = SIZE.1 - BAND[2];
    assert_eq!(bottoms(k), [safe, safe, SIZE.1, safe, SIZE.1]);
    // The keyboard up: the content root ends at its top, where ignoring the safe area still
    // ends; ignoring the keyboard reaches the safe area's bottom under it, and ignoring both
    // the screen's bottom
    let keyboard = Keyboard {
        frame: [0.0, KEYBOARD_TOP, SIZE.0, SIZE.1 - KEYBOARD_TOP],
        docked: true,
    };
    k.set_owner_keyboard(route, Some(keyboard)).unwrap();
    let up = [KEYBOARD_TOP, KEYBOARD_TOP, KEYBOARD_TOP, safe, SIZE.1];
    assert_eq!(bottoms(k), up);
    // Dismissed again, it lays out as before
    k.set_owner_keyboard(route, None).unwrap();
    assert_eq!(bottoms(k), [safe, safe, SIZE.1, safe, SIZE.1]);
}

#[test]
fn the_composer_rests_on_the_keyboard_by_its_guide() {
    let mut r = fixture("keyboard-guide");
    let k = r.kernel_mut();
    let (root, route) = (id_of(k, "root"), id_of(k, "route"));
    let widget = k.node(root).unwrap().props.str(PropId::InteractiveWidget);
    assert_eq!(widget, Some("overlays-content"));
    k.set_keyboard_policy(Some(KeyboardPolicy::OverlaysContent));
    report(k, route, SIZE, BAND);
    // The composer's bottom, and its field's, to a hundredth of a point, as
    // the field's frame sums f32 offsets
    let bottoms = |k: &mut Kernel| {
        k.compute_layout(root, Offer::definite(SIZE.0, SIZE.1))
            .unwrap();
        ["composer", "field"].map(|t| edges(k, t)[3])
    };
    // The keyboard down: the composer and its field end above the home
    // indicator
    let safe = SIZE.1 - BAND[2];
    assert_eq!(bottoms(k), [safe, safe]);
    // The keyboard up: it lays nothing out, and the composer pads by its
    // reading, so the field rests on it
    let keyboard = Keyboard {
        frame: [0.0, KEYBOARD_TOP, SIZE.0, SIZE.1 - KEYBOARD_TOP],
        docked: true,
    };
    assert!(k.set_owner_keyboard(route, Some(keyboard)).unwrap());
    assert_eq!(bottoms(k), [safe, KEYBOARD_TOP]);
    // Dismissed again, it lays out as before
    assert!(k.set_owner_keyboard(route, None).unwrap());
    assert_eq!(bottoms(k), [safe, safe]);
}

#[test]
fn under_resizes_visual_the_list_keeps_its_size_and_takes_the_overlap() {
    let mut r = fixture("keyboard-visual");
    let k = r.kernel_mut();
    let (root, route) = (id_of(k, "root"), id_of(k, "route"));
    let widget = k.node(root).unwrap().props.str(PropId::InteractiveWidget);
    assert_eq!(widget, Some("resizes-visual"));
    k.set_keyboard_policy(Some(KeyboardPolicy::ResizesVisual));
    report(k, route, SIZE, BAND);
    k.compute_layout(root, Offer::definite(SIZE.0, SIZE.1))
        .unwrap();
    let list = k.find_by_test_id("list")[0];
    let down = (edges(k, "list"), k.scroll_terms(list).unwrap());
    assert_eq!(down.0[3], SIZE.1 - BAND[2]);
    assert_eq!(down.1.keyboard, [0.0; 4]);
    // The keys up: the list keeps its frame, reaches the screen's bottom under the home
    // indicator, and takes the keys' overlap with that reached box as its bottom term
    let keyboard = Keyboard {
        frame: [0.0, KEYBOARD_TOP, SIZE.0, SIZE.1 - KEYBOARD_TOP],
        docked: true,
    };
    k.set_owner_keyboard(route, Some(keyboard)).unwrap();
    k.compute_layout(root, Offer::definite(SIZE.0, SIZE.1))
        .unwrap();
    let terms = k.scroll_terms(list).unwrap();
    assert_eq!(edges(k, "list"), down.0);
    assert_eq!(terms.reach[2], BAND[2]);
    assert_eq!(terms.keyboard, [0.0, 0.0, SIZE.1 - KEYBOARD_TOP, 0.0]);
}

#[test]
fn the_list_lies_between_its_bars() {
    let mut r = screen("bars", "BarsScreen", "resizes-content");
    let k = r.kernel_mut();
    let (root, route) = (id_of(k, "root"), id_of(k, "screen-sa-bars"));
    report(k, route, SIZE, STRIP);
    k.compute_layout(root, Offer::definite(SIZE.0, SIZE.1))
        .unwrap();
    let [filters, toolbar, second, side, list] = [
        "sa-bars-filters",
        "sa-bars-toolbar",
        "sa-bars-second",
        "sa-bars-side",
        "sa-bars-list",
    ]
    .map(|t| edges(k, t));
    // The filters lie at the top band's inner side and the toolbar ends at the bottom band's,
    // both across the safe width beside the strip; the second bottom bar stands on the
    // toolbar, centred, and the leading bar between them, the list beside it, its 8-point
    // margin keeping the list off the second bar
    let (right, safe) = (SIZE.0 - STRIP[1], SIZE.1 - STRIP[2]);
    assert_eq!(filters[..3], [0.0, STRIP[0], right]);
    assert_eq!([toolbar[0], toolbar[2], toolbar[3]], [0.0, right, safe]);
    assert_eq!(second[3], toolbar[1]);
    assert!(((second[0] + second[2]) / 2.0 - right / 2.0).abs() < 0.01);
    assert_eq!(
        [side[0], side[1], side[3]],
        [0.0, filters[3], second[1] - 8.0]
    );
    assert_eq!(list[0], side[2]);
    assert!(list[1] >= filters[3]);
    assert_eq!(list[3], second[1] - 8.0);
    assert!(filters[3] > filters[1] && toolbar[3] > toolbar[1] && side[2] > 0.0);
}

#[test]
fn a_bar_names_one_edge_then_its_options() {
    let lowers = |value: &str| {
        let source = format!(
            "component A\n  view\n    column\n      column -exact-safe-area-bar=\"{value}\"\n"
        );
        contract::compile(&source)
            .map(|_| ())
            .map_err(|e| e.message)
    };
    for good in [
        "none",
        "top",
        "end edge-effect",
        "bottom region",
        "left edge-effect region",
    ] {
        assert_eq!(lowers(good), Ok(()), "{good}");
    }
    for bad in [
        "top bottom",
        "edge-effect",
        "region top",
        "bottom region edge-effect",
    ] {
        let refused = lowers(bad).unwrap_err();
        assert!(refused.contains("one edge"), "{bad}: {refused}");
    }
}

#[test]
fn a_box_pads_by_its_margins_as_uikit_gives_them() {
    let mut r = screen("margins", "MarginsScreen", "resizes-content");
    let k = r.kernel_mut();
    let (root, route) = (id_of(k, "root"), id_of(k, "screen-sa-margins"));
    report(k, route, SIZE, BAND);
    // What UIKit reports on the iPhone 18 Pro (iOS 27.0): the controller view's margins 16 at
    // the sides past the band, a plain view's 8
    let reported = exact_kernel::OwnerMargins {
        root: [BAND[0], 16.0, BAND[2], 16.0],
        plain: [8.0; 4],
        minimum: Some([0.0, 16.0, 0.0, 16.0]),
        readable_width: Some(672.0),
        corners: None,
    };
    k.set_owner_margins(route, Some(reported)).unwrap();
    k.compute_layout(root, Offer::definite(SIZE.0, SIZE.1))
        .unwrap();
    let padding = |k: &Kernel, t: &str| k.resolved_padding(k.find_by_test_id(t)[0]).unwrap();
    // At their sides, left and right: the plain box pads its own 8, the preserving one 16, and the
    // readable column, its directional margins split into leading 30 and trailing 5, its leading
    // 30 and the mean of the two on its trailing side
    let sides = |k: &Kernel, t: &str| {
        let (left, _, right, _) = padding(k, t);
        (left, right)
    };
    assert_eq!(sides(k, "sa-margins-plain"), (8.0, 8.0));
    assert_eq!(sides(k, "sa-margins-preserving"), (16.0, 16.0));
    assert_eq!(sides(k, "sa-margins-readable"), (30.0, 17.5));
}

#[test]
fn a_box_in_container_units_is_a_share_of_its_content_root() {
    let mut r = screen("geometry", "GeometryScreen", "resizes-content");
    let k = r.kernel_mut();
    let (root, route) = (id_of(k, "root"), id_of(k, "screen-sa-geometry"));
    let size_at = |k: &mut Kernel, width: f32| {
        report(k, route, (width, SIZE.1), BAND);
        // The screen keeps its size, so a share of the viewport stays as it was
        k.compute_layout(root, Offer::definite(SIZE.0, SIZE.1))
            .unwrap();
        let [x, y, right, bottom] = edges(k, "sa-geometry-units");
        ((right - x), ((bottom - y) * 100.0).round() / 100.0)
    };
    // The content root is the screen less the two bands: half of its width, a tenth of its height
    let tall = SIZE.1 - BAND[0] - BAND[2];
    assert_eq!(size_at(k, SIZE.0), (SIZE.0 / 2.0, tall / 10.0));
    // A block of another width resizes it, as a viewport unit would not
    assert_eq!(size_at(k, 300.0).0, 150.0);
}

#[test]
fn a_box_takes_the_edges_it_ignores_and_pads_by_their_depth() {
    let mut r = screen("ignore", "IgnoreScreen", "resizes-content");
    let k = r.kernel_mut();
    let (root, route) = (id_of(k, "root"), id_of(k, "screen-sa-ignore"));
    report(k, route, SIZE, STRIP);
    k.compute_layout(root, Offer::definite(SIZE.0, SIZE.1))
        .unwrap();
    // The probe takes every edge: the allocation, observing the band
    assert_eq!(edges(k, "sa-ignore-probe"), [0.0, 0.0, SIZE.0, SIZE.1]);
    assert_eq!(observed(k, "sa-ignore-probe"), STRIP);
    // The row reaches both sides; the bottom box the allocation's bottom; the aligned box keeps
    // its 44 points and moves there
    let sides = edges(k, "sa-ignore-sides");
    assert_eq!([sides[0], sides[2]], [0.0, SIZE.0]);
    assert_eq!(observed(k, "sa-ignore-sides")[1], STRIP[1]);
    assert_eq!(edges(k, "sa-ignore-bottom")[3], SIZE.1);
    assert_eq!(observed(k, "sa-ignore-bottom")[2], STRIP[2]);
    let aligned = edges(k, "sa-ignore-aligned");
    assert_eq!([aligned[3], aligned[3] - aligned[1]], [SIZE.1, 44.0]);
}

#[test]
fn safe_area_padding_lays_children_in_and_they_observe_it() {
    let mut r = screen("padding", "PaddingScreen", "resizes-content");
    let k = r.kernel_mut();
    let (root, route) = (id_of(k, "root"), id_of(k, "screen-sa-padding"));
    report(k, route, SIZE, STRIP);
    k.compute_layout(root, Offer::definite(SIZE.0, SIZE.1))
        .unwrap();
    // The row's text keeps 16 points from the side with no band and the strip's 84 from the other
    let text = edges(k, "sa-padding-row-text");
    assert_eq!([text[0], SIZE.0 - text[2]], [16.0, STRIP[1]]);
    // The padded box observes nothing of its own padding; its child is laid out 20 in, clear of
    // it, and observes 0; the child that ignores reaches the box's padding edge and observes the 20
    // on its sides and bottom
    let (padded, inner) = (edges(k, "sa-padding-padded"), edges(k, "sa-padding-inner"));
    assert_eq!(observed(k, "sa-padding-padded"), [0.0; 4]);
    assert_eq!([inner[0] - padded[0], inner[1] - padded[1]], [20.0, 20.0]);
    assert_eq!(observed(k, "sa-padding-inner"), [0.0; 4]);
    let taker = edges(k, "sa-padding-taker");
    assert_eq!(
        [taker[0], taker[2], taker[3]],
        [padded[0], padded[2], padded[3]]
    );
    let seen = observed(k, "sa-padding-taker");
    assert_eq!([seen[1], seen[2], seen[3]], [20.0; 3]);
}

#[test]
fn an_additional_inset_adds_to_what_the_child_observes() {
    let mut r = screen("additional", "AdditionalScreen", "resizes-content");
    let k = r.kernel_mut();
    let (root, route) = (id_of(k, "root"), id_of(k, "screen-sa-additional"));
    report(k, route, SIZE, BAND);
    k.compute_layout(root, Offer::definite(SIZE.0, SIZE.1))
        .unwrap();
    // Removed: the box at the foot and its child both reach the allocation's bottom and observe
    // the band
    assert_eq!(edges(k, "sa-additional-box")[3], SIZE.1);
    assert_eq!(edges(k, "sa-additional-child")[3], SIZE.1);
    assert_eq!(observed(k, "sa-additional-box")[2], BAND[2]);
    assert_eq!(observed(k, "sa-additional-child")[2], BAND[2]);
}

#[test]
fn the_safe_area_attributes_lower_to_their_rows() {
    let source = "component A\n  view\n    column\n      column testId=\"a\" -exact-safe-area-ignore=\"keyboard bottom align top\" -exact-additional-safe-area=\"0 0 20 0\" -exact-safe-area-padding=\"auto 0\"\n      column testId=\"b\" -exact-safe-area-ignore=\"align center\"\n";
    let mut r = boot(contract::compile(source).unwrap());
    let k = r.kernel_mut();
    let style = |t: &str| k.node(id_of(k, t)).unwrap().style.clone();
    let (a, b) = (style("a"), style("b"));
    // The regions and edges to one row, `align`'s alignment to the other; with
    // `align` alone both regions on every edge
    assert_eq!(
        exact_kernel::SafeAreaIgnore::css(a.rare.safe_area_ignore),
        "keyboard bottom"
    );
    assert_eq!(format!("{:?}", a.rare.safe_area_ignore_align), "Top");
    assert_eq!(
        exact_kernel::SafeAreaIgnore::css(b.rare.safe_area_ignore),
        "container keyboard"
    );
    assert_eq!(format!("{:?}", b.rare.safe_area_ignore_align), "Center");
    // CSS's one-to-four-value expansion, `auto` the platform's padding
    let added = [
        a.rare.additional_safe_area_top.clone(),
        a.rare.additional_safe_area_bottom.clone(),
    ];
    assert_eq!(
        added,
        [
            exact_kernel::Dimension::Points(0.0),
            exact_kernel::Dimension::Points(20.0)
        ]
    );
    assert_eq!(a.rare.safe_area_padding_top, exact_kernel::Dimension::Auto);
    assert_eq!(
        a.rare.safe_area_padding_left,
        exact_kernel::Dimension::Points(0.0)
    );
}

#[test]
fn the_keyboard_readings_lower_with_or_without_a_fallback() {
    // UIKit's default guide composed from the readings (its safe-area term
    // is the box's own observation), the guide that
    // follows an undocked keyboard too, and a reading with a fallback, which
    // the kernel takes where the reading is unavailable (LLP 1123 D5, D9)
    let guide = "max(var(--exact-keyboard-inset-bottom), var(--exact-safe-area-inset-bottom))";
    let followed = "var(--exact-keyboard-undocked-inset-top)";
    let fallback = "var(--exact-keyboard-inset-bottom, 8px)";
    let source = format!("component A\n  view\n    column\n      column testId=\"a\" padding-bottom=\"{guide}\"\n      column testId=\"b\" padding-top=\"{followed}\" padding-bottom=\"{fallback}\"\n");
    let mut r = boot(contract::compile(&source).unwrap());
    let k = r.kernel_mut();
    let style = |t: &str| k.node(id_of(k, t)).unwrap().style.clone();
    let (a, b) = (style("a"), style("b"));
    let text = |d: &exact_kernel::Dimension| format!("{d:?}");
    let lowered = |v: &str| format!("Compare(Comparison({v:?}))");
    assert_eq!(text(&a.padding_bottom), lowered(guide));
    assert_eq!(text(&b.padding_top), lowered(followed));
    assert_eq!(text(&b.padding_bottom), lowered(fallback));
    // A fallback's own names are checked as an author property's are
    let unknown = "component A\n  view\n    column padding-bottom=\"var(--exact-keyboard-inset-bottom, var(--gpa))\"\n";
    let refused = contract::compile(unknown).unwrap_err();
    assert!(refused.message.contains("--gpa"), "{}", refused.message);
}

#[test]
fn an_overlay_outside_every_owner_observes_the_session_band() {
    let mut r = fixture("root-cover");
    let k = r.kernel_mut();
    let root = id_of(k, "root");
    // Under `viewport-fit="cover"` the session view's band is the iPhone 18 Pro's: the overlay along the top overlaps
    // its status band and lies clear of the home indicator
    k.set_session_band(BAND).unwrap();
    k.compute_layout(root, Offer::definite(SIZE.0, SIZE.1))
        .unwrap();
    assert_eq!(observed(k, "root-cover-overlay"), [BAND[0], 0.0, 0.0, 0.0]);
    // Turned on its side (C2), the sensor housing's inset and its twin at the sides, which the overlay spans
    k.set_session_band([0.0, 62.0, 21.0, 62.0]).unwrap();
    k.compute_layout(root, Offer::definite(SIZE.1, SIZE.0))
        .unwrap();
    assert_eq!(observed(k, "root-cover-overlay"), [0.0, 62.0, 0.0, 62.0]);
}

#[test]
fn a_route_reads_its_own_segments_where_a_fold_divides_it() {
    let mut r = screen("segments", "SegmentsScreen", "resizes-content");
    let k = r.kernel_mut();
    let (root, route) = (id_of(k, "root"), id_of(k, "segments-root"));
    // The iPhone Duo's inner screen upright, folded like a laptop: the division 40 points tall across it
    let size = (669.0, 951.0);
    report(k, route, size, [0.0; 4]);
    let ends = |k: &mut Kernel| {
        k.compute_layout(root, Offer::definite(size.0, size.1))
            .unwrap();
        ["segments-first-end-probe", "segments-second-start-probe"]
            .map(|t| k.node(id_of(k, t)).unwrap().frame.width)
    };
    // On one segment the route's segments are unavailable, and each probe takes its fallback
    assert_eq!(ends(k), [7.0, 7.0]);
    let rect = |y: f32| Rect {
        x: 0.0,
        y,
        width: size.0,
        height: 455.5,
    };
    let grid = SegmentGrid {
        cols: 1,
        rows: 2,
        rects: vec![rect(0.0), rect(495.5)],
    };
    assert!(k.set_owner_segments(route, Some(grid)).unwrap());
    // Folded, the first ends and the second starts where the division does, in the route's space
    assert_eq!(ends(k), [455.5, 495.5]);
    // Flat again, a fold with no bounds change: the fallbacks again
    assert!(k.set_owner_segments(route, None).unwrap());
    assert_eq!(ends(k), [7.0, 7.0]);
}

#[test]
fn a_held_hero_keeps_the_largest_band_as_the_title_collapses() {
    let mut r = screen("moving-edge", "MovingEdgeScreen", "resizes-content");
    let k = r.kernel_mut();
    let (root, route) = (id_of(k, "root"), id_of(k, "moving-edge-root"));
    // iOS lifts the route's header into its navigation bar (covered whole), so the scroller meets the top band
    k.set_host_cover(
        id_of(k, "moving-edge-header"),
        Some(exact_kernel::HostCover::Whole),
    )
    .unwrap();
    let block = HostBlock {
        tactic: Default::default(),
        width: BlockAxis::Is(SIZE.0),
        height: BlockAxis::Is(SIZE.1),
    };
    k.set_host_block(route, Some(block)).unwrap();
    // The band under the iPhone 18 Pro's expanded large title, then collapsed, in one configuration of the bars
    let tops = |k: &mut Kernel, top: f32| {
        let update = OwnerUpdate {
            band: Some([top, 0.0, BAND[2], 0.0]),
            configuration: Some(1),
            ..OwnerUpdate::default()
        };
        k.update_owner(route, update).unwrap();
        k.compute_layout(root, Offer::definite(SIZE.0, SIZE.1))
            .unwrap();
        ["moving-edge-live-content", "moving-edge-held-content"]
            .map(|t| k.node(id_of(k, t)).unwrap().frame.y)
    };
    // Each hero's content starts below its top padding, its own top observation: at rest the band's
    assert_eq!(tops(k, 168.0), [168.0, 168.0]);
    // Collapsed, the live one follows the band; the held one keeps the largest band the route has had
    assert_eq!(tops(k, 116.0), [116.0, 168.0]);
}
