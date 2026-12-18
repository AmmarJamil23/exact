use super::*;

/// The last `content` op the scroller `port` is sent, with a host gutter
/// `gutter` wide at its end when one is given, and the size of its
/// scrollport; `port_content` reads its `[x, y, w, h]`.
fn port_op(source: &str, gutter: Option<f32>) -> (serde_json::Value, (f64, f64)) {
    let plan = contract::compile(source).unwrap().encode();
    let (mut host, boot) = Host::boot(
        &plan,
        (),
        Box::new(exact_kernel::MonospaceMeasurer::default()),
        300.,
        400.,
    )
    .unwrap();
    let k = host.runner.kernel();
    let key = k.find_by_test_id("port")[0];
    let id = k.node_by_key(key).unwrap().id;
    let mut batches = vec![boot];
    if let Some(g) = gutter {
        batches.push(host.set_covers(&[(id, Some(exact_kernel::HostCover::Gutter([g, 0.0])))]));
    }
    let op = batches
        .iter()
        .rev()
        .find_map(|batch| {
            let ops: serde_json::Value = serde_json::from_str(batch).unwrap();
            ops["ops"]
                .as_array()
                .unwrap()
                .iter()
                .rev()
                .find(|op| op["op"] == "content" && op["id"] == id)
                .cloned()
        })
        .expect("the scroller's content op");
    let port = host.runner.kernel().laid_out_scrollport(key).unwrap();
    (op, (f64::from(port.width), f64::from(port.height)))
}

fn port_content(source: &str, gutter: Option<f32>) -> ([f64; 4], (f64, f64)) {
    let (op, port) = port_op(source, gutter);
    (
        ["x", "y", "w", "h"].map(|f| op[f].as_f64().unwrap_or(0.0)),
        port,
    )
}

#[test]
fn column_reverse_emits_negative_content_origin_and_total_height() {
    let plan = contract::compile(
            r#"component App
  view
    box testId="feed" display="flex" flex-direction="column-reverse" overflow-y="auto" width=240 height=120
      box height=60 flex-shrink=0
      box height=60 flex-shrink=0
      box height=60 flex-shrink=0
      box height=60 flex-shrink=0
"#,
        )
        .unwrap()
        .encode();
    let (host, batch) = Host::boot(
        &plan,
        (),
        Box::new(exact_kernel::MonospaceMeasurer::default()),
        300.,
        400.,
    )
    .unwrap();
    let k = host.runner.kernel();
    let feed = k.node_by_key(k.find_by_test_id("feed")[0]).unwrap();
    assert_eq!(content_extent(&feed, k), (0.0, -120.0, 240.0, 240.0));
    let ops: serde_json::Value = serde_json::from_str(&batch).unwrap();
    let content = ops["ops"]
        .as_array()
        .unwrap()
        .iter()
        .find(|op| op["op"] == "content" && op["id"] == feed.id)
        .expect("content op for column-reverse feed");
    assert_eq!(content["y"].as_f64(), Some(-120.0));
    assert_eq!(content["h"].as_f64(), Some(240.0));
    assert!(content.get("x").is_none());
}

/// A sheared root publishes the overflow it holds before its origin, which
/// its own transform, the presenter's to apply, brings into the document:
/// mapped whole, `[0, -300, 310, 100]` reaches x = 610, as in Chromium.
#[test]
fn a_transformed_root_publishes_its_overflow_before_its_origin() {
    let plan = contract::compile(
        r#"component App
  view
    box position="relative" width=100 height=100 transform-origin="0 0" transform="skewX(-45deg)"
      box position="absolute" left=300 top=0 width=10 height=10
      box position="absolute" left=0 top=-300 width=10 height=10
"#,
    )
    .unwrap()
    .encode();
    let (host, batch) = Host::boot(
        &plan,
        (),
        Box::new(exact_kernel::MonospaceMeasurer::default()),
        300.,
        400.,
    )
    .unwrap();
    let k = host.runner.kernel();
    let root = k.node(k.roots()[0]).unwrap();
    assert_eq!(
        crate::host::layout::document_extent(&root, k),
        [0.0, -300.0, 310.0, 100.0]
    );
    let ops: serde_json::Value = serde_json::from_str(&batch).unwrap();
    let content = ops["ops"]
        .as_array()
        .unwrap()
        .iter()
        .find(|op| op["op"] == "content" && op["id"] == root.id)
        .expect("the root's content op");
    assert_eq!(
        ["x", "y", "w", "h"].map(|f| content[f].as_f64().unwrap_or(0.0)),
        [0.0, -300.0, 310.0, 400.0]
    );
}

/// When only the root carries a `transform` list, `document_extent` uses
/// the kernel's local overflow calculation so an absolute child translated
/// back inside the root adds no blank scroll space.
#[test]
fn a_sheared_root_uses_local_overflow_for_translated_children() {
    let plan = contract::compile(
        r#"component App
  view
    box position="relative" width=100 height=100 transform-origin="0 0" transform="skewX(45deg)"
      box position="absolute" left=500 top=0 width=10 height=10 translate="-500px 0"
"#,
    )
    .unwrap()
    .encode();
    let (host, _) = Host::boot(
        &plan,
        (),
        Box::new(exact_kernel::MonospaceMeasurer::default()),
        300.,
        300.,
    )
    .unwrap();
    let k = host.runner.kernel();
    let root = k.node(k.roots()[0]).unwrap();
    assert_eq!(
        crate::host::layout::document_extent(&root, k),
        [0.0, 0.0, 100.0, 100.0]
    );
}

/// A root that clips only one axis publishes its visible-axis overflow and
/// clamps the clipped axis to its border box (matching Chromium).
#[test]
fn a_one_axis_clip_root_emits_its_visible_axis_extent() {
    for (source, want) in [
        (
            r#"component App
  view
    box width=100 height=100 overflow-x="clip" overflow-y="visible" transform-origin="0 0" transform="translateX(500px) skewX(45deg)"
      box width=50 height=500
"#,
            [0.0, 0.0, 100.0, 500.0],
        ),
        (
            r#"component App
  view
    box width=100 height=100 overflow-x="visible" overflow-y="clip" transform-origin="0 0" transform="skewX(45deg)"
      box width=250 height=200
"#,
            [0.0, 0.0, 250.0, 100.0],
        ),
        (
            r#"component App
  view
    box width=100 height=100 overflow-x="clip" overflow-y="visible"
      box width=50 height=500
"#,
            [0.0, 0.0, 100.0, 500.0],
        ),
    ] {
        let plan = contract::compile(source).unwrap().encode();
        let (host, batch) = Host::boot(
            &plan,
            (),
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            300.,
        )
        .unwrap();
        let k = host.runner.kernel();
        let root = k.node(k.roots()[0]).unwrap();
        assert_eq!(crate::host::layout::document_extent(&root, k), want);
        let ops: serde_json::Value = serde_json::from_str(&batch).unwrap();
        let content = ops["ops"]
            .as_array()
            .unwrap()
            .iter()
            .find(|op| op["op"] == "content" && op["id"] == root.id)
            .expect("one-axis clip root emits a content op");
        assert_eq!(
            ["x", "y", "w", "h"].map(|f| content[f].as_f64().unwrap_or(0.0) as f32),
            want
        );
    }
}

/// Adding a shear to a sibling preserves an in-flow relatively positioned
/// box's pre-offset horizontal scroll range even when shifted above the port.
#[test]
fn a_sheared_sibling_keeps_a_relative_childs_horizontal_scroll_range() {
    let source = r#"component App
  view
    box testId="port" display="block" overflow="auto" width=100 height=100
      box width=1 height=1 transform-origin="0 0" transform="skewX(2deg)"
      box position="relative" top=-50 width=400 height=40
"#;
    assert_eq!(port_content(source, None).0, [0.0, 0.0, 400.0, 100.0]);
}

/// A scroller whose only overflow is a sheared child scrolls to the
/// child's far corner, as Chrome's scrollable overflow takes it.
#[test]
fn a_sheared_childs_far_corner_is_scrollable_overflow() {
    let source = |transform: &str| {
        format!(
                "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=120 height=100\n      box width=120 height=100 transform-origin=\"0 0\" transform=\"{transform}\"\n"
            )
    };
    for (transform, width) in [
        ("skewX(45deg)", 220.0),
        ("skewX(45deg) scale(0)", 120.0),
        ("none", 120.0),
    ] {
        let [_, _, w, h] = port_content(&source(transform), None).0;
        assert_eq!((w, h), (width, 100.0), "{transform}");
    }
}

/// A sheared box's overflow maps as one rectangle, as Chrome maps it: two
/// children at its far right and its far bottom reach the corner neither has.
#[test]
fn a_sheared_boxs_overflow_maps_as_one_rectangle() {
    let source = "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=100 height=100\n      box width=100 height=100 transform-origin=\"0 0\" transform=\"skewX(45deg)\"\n        box position=\"absolute\" left=1000 top=0 width=10 height=10\n        box position=\"absolute\" left=0 top=1000 width=10 height=10\n";
    assert_eq!(port_content(source, None).0, [0.0, 0.0, 2020.0, 1010.0]);
}

/// Overflow uses the kernel's `transform-box` reference box, per-axis clipping
/// and containing-block traversal, and skips layout-hidden subtrees.
#[test]
fn scroll_overflow_follows_content_box_single_axis_clip_fixed_cb_and_display_none() {
    let cases: &[(&str, &str, f64, f64)] = &[
            (
                "content-box origin",
                "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=100 height=100\n      box width=100 height=40 box-sizing=\"border-box\" padding-left=20 transform-box=\"content-box\" transform-origin=\"0 0\" transform=\"skewY(45deg)\"\n",
                100.0,
                120.0,
            ),
            (
                "single-axis overflow-y clip keeps horizontal shear",
                "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=100 height=100\n      box width=100 height=100 overflow-x=\"visible\" overflow-y=\"clip\"\n        box width=100 height=100 transform-origin=\"0 0\" transform=\"skewX(45deg)\"\n",
                200.0,
                100.0,
            ),
            (
                "fixed child escapes overflow hidden wrapper to transformed scroller",
                "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=100 height=100 transform=\"translate(0px)\"\n      box width=100 height=100 overflow=\"hidden\"\n        box position=\"fixed\" width=100 height=100 transform-origin=\"0 0\" transform=\"skewX(45deg)\"\n",
                200.0,
                100.0,
            ),
            (
                "display none child adds no overflow",
                "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=100 height=100\n      box display=\"none\" width=100 height=100 transform=\"translateX(300px) skewX(15deg)\"\n",
                100.0,
                100.0,
            ),
        ];
    for &(label, source, want_w, want_h) in cases {
        let [_, _, w, h] = port_content(source, None).0;
        assert_eq!((w, h), (want_w, want_h), "{label}");
    }
}

/// Toggling a child's `transform` between `none` and `skewX(45deg)` re-queues
/// its ancestor scroller and emits a `content` update even when frames stay fixed.
#[test]
fn toggling_a_childs_transform_updates_its_ancestor_scrollers_content() {
    let source = r#"component App
  state skewed = false
  action toggle
    skewed = !skewed
  view
    box
      button "Toggle" testId="toggle" press=toggle
      box testId="port" overflow="auto" width=100 height=100
        box width=100 height=100 transform-origin="0 0" transform=(skewed ? "skewX(45deg)" : "none")
"#;
    let plan = contract::compile(source).unwrap().encode();
    let (mut host, _) = Host::boot(
        &plan,
        (),
        Box::new(exact_kernel::MonospaceMeasurer::default()),
        300.,
        400.,
    )
    .unwrap();
    let k = host.runner.kernel();
    let toggle = k.node_by_key(k.find_by_test_id("toggle")[0]).unwrap().id;
    let port = k.node_by_key(k.find_by_test_id("port")[0]).unwrap().id;
    let read_w = |batch: &str| {
        let ops: serde_json::Value = serde_json::from_str(batch).unwrap();
        ops["ops"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .find(|op| op["op"] == "content" && op["id"] == port)
            .and_then(|op| op["w"].as_f64())
    };
    let on = host.dispatch(toggle, exact_runner::Event::Press);
    assert_eq!(read_w(&on), Some(200.0), "shearing emits w=200: {on}");
    let off = host.dispatch(toggle, exact_runner::Event::Press);
    assert_eq!(read_w(&off), Some(100.0), "clearing emits w=100: {off}");
}

/// A sheared box a `portal` moves from one scroller to another leaves
/// the first scroller's overflow as it reaches the second's, also when
/// the move clears its transform.
#[test]
fn a_sheared_box_a_portal_moves_leaves_its_old_scrollers_overflow() {
    for (moved_transform, moved_width) in [("skewX(45deg)", 200.0), ("none", 100.0)] {
        let source = format!(
            r#"component App
  state moved = false
  action toggle
    moved = !moved
  view
    column
      button "Move" testId="toggle" press=toggle
      box testId="a" overflow="auto" width=100 height=100
        box id="a" width=100 height=100
      box testId="b" overflow="auto" width=100 height=100
        box id="b" width=100 height=100
      box
        box portal=(moved ? "b" : "a") width=100 height=100 transform-origin="0 0" transform=(moved ? "{moved_transform}" : "skewX(45deg)")
"#
        );
        let plan = contract::compile(&source).unwrap().encode();
        let (mut host, boot) = Host::boot(
            &plan,
            (),
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            400.,
        )
        .unwrap();
        let k = host.runner.kernel();
        let view = |name: &str| k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id;
        let (toggle, a, b) = (view("toggle"), view("a"), view("b"));
        let width = |batch: &str, port: ViewId| {
            let ops: serde_json::Value = serde_json::from_str(batch).unwrap();
            ops["ops"]
                .as_array()
                .unwrap()
                .iter()
                .rev()
                .find(|op| op["op"] == "content" && op["id"] == port)
                .and_then(|op| op["w"].as_f64())
        };
        // A scroller is sent its content when it changes.
        assert_eq!(width(&boot, a), Some(200.0), "{boot}");
        assert_eq!(width(&boot, b), Some(100.0), "{boot}");
        let moved = host.dispatch(toggle, exact_runner::Event::Press);
        let shown = (
            width(&moved, a).unwrap_or(200.0),
            width(&moved, b).unwrap_or(100.0),
        );
        assert_eq!(shown, (100.0, moved_width), "{moved_transform}: {moved}");
        let back = host.dispatch(toggle, exact_runner::Event::Press);
        let shown = (
            width(&back, a).unwrap_or(100.0),
            width(&back, b).unwrap_or(moved_width),
        );
        assert_eq!(shown, (200.0, 100.0), "{moved_transform}: {back}");
    }
}

/// A sheared or scaled sibling leaves what a scroller scrolls as layout
/// takes it: each in-flow child's margin box before its relative offset,
/// padded at the end of each axis, a reversed one included, collapsed end
/// margins, an empty box's overflow, text past its box, a border and a host
/// gutter, and nothing of a subtree lying wholly before the scroll origin
/// (CSS Overflow 3 §2.2).
#[test]
fn a_sheared_sibling_leaves_the_scrollable_overflow_layout_takes() {
    let row = r#"flex-direction="column" align-items="flex-start""#;
    let block = r#"display="block""#;
    let wide = "box width=300 height=20 flex-shrink=0";
    let words = "one two three four five six seven eight nine ten eleven twelve";
    let nowrap = r#"width=100 height=20 white-space="nowrap""#;
    for (scroller, child, gutter) in [
            (row, format!("{wide} margin-right=15"), None),
            (&format!(r#"{row} direction="rtl""#), format!("{wide} margin-left=15"), None),
            (
                r#"display="flex" flex-direction="column-reverse""#,
                "box width=100 height=300 flex-shrink=0 margin-top=15".into(),
                None,
            ),
            (
                row,
                format!(r#"{wide} margin-right=15 position="relative" left=-60"#),
                None,
            ),
            (
                block,
                "box position=\"absolute\" left=-200 top=0 width=10 height=10\n        box width=10 height=600".into(),
                None,
            ),
            (
                block,
                "box position=\"relative\"\n        box position=\"absolute\" left=400 top=20 width=0 height=10".into(),
                None,
            ),
            (
                r#"display="grid" grid-template-columns="100px 100px""#,
                r#"box width=200 height=20 position="relative" left="-50%""#.into(),
                None,
            ),
            (block, "box\n        box height=140 margin-bottom=80".into(), None),
            (
                block,
                "box width=300 height=0 margin-right=40\n        box width=1 height=1".into(),
                None,
            ),
            (block, "box height=20".into(), Some(15.0)),
            (
                r#"border-width=10 border-style="solid" direction="rtl""#,
                "box width=300 height=150".into(),
                None,
            ),
            (
                r#"border-left-width=7 border-left-style="solid" display="block""#,
                "box\n        box width=300 height=50 margin-right=30".into(),
                None,
            ),
            (
                block,
                r#"text "hello" display="grid" grid-template-rows="200px" align-items="end" height=100"#.into(),
                None,
            ),
            (block, format!(r#"text "{words}" {nowrap}"#), None),
            (block, format!("text {nowrap}\n        text \"{words}\""), None),
            (block, format!(r#"text "{words}" {nowrap} overflow="hidden""#), None),
            (
                block,
                format!(r#"text "{words}" {nowrap} overflow-x="visible" overflow-y="clip""#),
                None,
            ),
        ] {
            let content = |sibling: &str| {
                let source = format!(
                    "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=200 height=100 padding=10 position=\"relative\" {scroller}\n      box width=1 height=1 {sibling}\n      {child}\n"
                );
                // What scrolls: content within the scrollport scrolls nowhere.
                let ([x, y, w, h], (pw, ph)) = port_content(&source, gutter);
                [x, y, w.max(pw), h.max(ph)]
            };
            let laid_out = content("");
            for sibling in [r#"transform="skewX(1deg)""#, r#"scale="0.5""#] {
                assert_eq!(content(sibling), laid_out, "{sibling}: {child}");
            }
        }
}

/// A reversed scroller's origin is the overflow the kernel measured past its start on each axis, not one rebuilt from
/// its 32-bit size: half a point stays half a point, which the iOS host counts as fitting (`NodeView.contentFit`). A
/// transform list (a matrix) sends the scroller through the kernel's transformed bounds.
#[test]
fn a_reversed_scrollers_origin_is_the_kernels_edge() {
    let source = "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=127.6 height=127.6 direction=\"rtl\" display=\"flex\" flex-direction=\"column-reverse\"\n      box width=127.6 height=127.6 flex-shrink=0 transform=\"matrix(1, 0, 0, 1, -0.5, -0.5)\"\n";
    let ([x, y, ..], _) = port_content(source, None);
    assert_eq!((x, y), (-0.5, -0.5));
}

/// The content op carries the kernel's decision of whether the content fits each axis, which lengths rounded for
/// the batch cannot make: overflow one `f32` step past half a point does not fit, though its origin arrives as
/// −0.5, as exactly half a point's does (every other length there is exact in binary); and overflow of half a point
/// past an end border fits, though the border added to its 32-bit edge puts the lengths a hair over.
#[test]
fn the_content_op_carries_the_kernels_fit() {
    let op = |border: &str, width: &str, dx: &str| {
        port_op(&format!("component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=128 height=100 direction=\"rtl\"{border}\n      box width={width} height=20 flex-shrink=0 transform=\"matrix(1, 0, 0, 1, {dx}, 0)\"\n"), None).0
    };
    let half = op("", "128", "-0.5");
    // A quarter point past the padding's start across the border, and a quarter and one step more
    let over = op(
        " border-left-width=0.25 border-left-style=\"solid\"",
        "128.25",
        "-0.25000003",
    );
    assert_eq!(
        (half["x"].as_f64(), half["fitsX"].as_bool()),
        (Some(-0.5), Some(true))
    );
    assert_eq!(
        (over["x"].as_f64(), over["fitsX"].as_bool()),
        (Some(-0.5), Some(false))
    );
    // Forward flow in a 127.6-point border box past its 1-point end border, which the host adds to the content's
    // edge: the lengths come out a hair over half a point apart, and the op says the content fits
    let (forward, (pw, _)) = port_op("component App\n  view\n    box testId=\"port\" overflow=\"auto\" box-sizing=\"border-box\" width=127.6 height=100 border-right-width=1 border-right-style=\"solid\"\n      box width=\"100%\" height=20 flex-shrink=0 transform=\"matrix(1, 0, 0, 1, 0.5, 0)\"\n", None);
    let past = forward["w"].as_f64().unwrap() - (pw + 1.0);
    assert!(past > 0.5, "{past}");
    assert_eq!(forward["fitsX"].as_bool(), Some(true), "{forward}");
}

/// A descendant can change a scroller's fit while its rounded content width stays the same.
#[test]
fn descendants_send_their_scrollers_new_fit() {
    let content = |port: &str, view: &str| {
        let plan = contract::compile(&format!(
                "component App\n  state on = true\n  action toggle\n    on = !on\n  view\n    box\n      button \"Toggle\" testId=\"toggle\" press=toggle\n      box testId=\"port\" overflow-x=\"hidden\" overflow-y=\"auto\" width=128 height=100 {port}\n{view}"
            ))
            .unwrap()
            .encode();
        let (mut host, boot) = Host::boot(
            &plan,
            (),
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            400.,
        )
        .unwrap();
        let k = host.runner.kernel();
        let toggle = k.node_by_key(k.find_by_test_id("toggle")[0]).unwrap().id;
        let port = k.node_by_key(k.find_by_test_id("port")[0]).unwrap().id;
        let read = |batch: &str| {
            let ops: serde_json::Value = serde_json::from_str(batch).unwrap();
            ops["ops"]
                .as_array()
                .unwrap()
                .iter()
                .rev()
                .find(|op| op["op"] == "content" && op["id"] == port)
                .map(|op| (op["fitsX"].as_bool().unwrap(), op["w"].as_f64().unwrap()))
        };
        let first = host.dispatch(toggle, exact_runner::Event::Press);
        let second = host.dispatch(toggle, exact_runner::Event::Press);
        [read(&boot), read(&first), read(&second)]
    };
    let fits_x = |port, view| content(port, view).map(|op| op.map(|(fits, _)| fits));
    let expected = [Some(false), Some(true), Some(false)];
    assert_eq!(
        fits_x(
            "display=\"flex\"",
            "        box width=128 height=20 flex-shrink=0 translate=(on ? \"1px 0\" : \"0\")\n"
        ),
        expected,
        "the translate comes and goes"
    );
    assert_eq!(
            fits_x("display=\"flex\"", "        box overflow=(on ? \"visible\" : \"hidden\") width=128 height=20 flex-shrink=0\n          box width=128 height=20 flex-shrink=0 translate=\"1px 0\"\n"),
            expected,
            "a wrapper starts to clip it"
        );
    // A sibling keeps the content as wide as the scroller, so only the fit tells the two apart
    assert_eq!(
            fits_x("display=\"block\"", "        box width=100 height=60 translate=\"1px 0\"\n          box width=(on ? 128 : 127) height=20\n        box width=128 height=20\n"),
            expected,
            "a child resizes inside it"
        );
    // A child moves one `f32` step across half a point past the scroller, which the content op's width, 128.5
    // either way, cannot show: under a wrapper with a `translate` of zero, and with no transform anywhere
    let same_width = [
        Some((false, 128.5)),
        Some((true, 128.5)),
        Some((false, 128.5)),
    ];
    assert_eq!(
            content("display=\"block\"", "        box width=100 height=20 translate=\"0px 0\" overflow-y=\"clip\"\n          box width=128 height=20 position=\"relative\" left=(on ? 0.50000006 : 0.5)\n"),
            same_width,
            "a child moves on a wrapper's unclipped axis"
        );
    assert_eq!(
            content("display=\"block\" position=\"relative\"", "        box width=100 height=20\n          box width=128 height=20 position=\"absolute\" top=0 left=(on ? 0.50000006 : 0.5)\n"),
            same_width,
            "an absolutely placed child moves"
        );
    assert_eq!(
        content(
            "display=\"block\"",
            r#"        box width=100 height=20 overflow-x=(on ? "visible" : "clip")
          box width=128 height=20 position="relative" left=0.50000006 translate="0px 0"
        box width=128.5 height=20
"#,
        ),
        same_width,
        "a wrapper clips a child whose frame stays put"
    );
    assert_eq!(
        content(
            "display=\"block\" position=\"relative\"",
            r#"        box width=100 height=20
          if on
            box width=128 height=20 position="absolute" top=0 left=0.50000006
          box width=128.5 height=20
"#,
        ),
        same_width,
        "a positioned child leaves a wrapper whose other child keeps its width"
    );
}

/// A child the last layout hid adds nothing to a scroller's overflow, as
/// `scroll_max` takes nothing from it: on an axis whose content flows from
/// its end, its empty frame does not reach back across the start padding.
#[test]
fn a_hidden_child_gives_a_reversed_scroller_no_range() {
    let source = "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=400 height=100 padding-left=20 direction=\"rtl\"\n      box width=100 height=20 display=\"none\"\n      box width=100 height=20\n";
    let ([x, _, w, _], (pw, _)) = port_content(source, None);
    assert_eq!(
        (x, w),
        (0.0, pw),
        "a fitting scroller's content ends at its scrollport"
    );
}

/// A child hidden after boot leaves its scroller as a child hidden from the start does: the content op sent again
/// has no range from the start padding before the hidden child's empty frame.
#[test]
fn a_child_hidden_after_boot_gives_a_reversed_scroller_no_range() {
    let plan = contract::compile(
        r#"component App
  state shown = true
  action toggle
    shown = !shown
  view
    box
      button "Toggle" testId="toggle" press=toggle
      box testId="port" overflow="auto" width=400 height=100 padding-left=20 direction="rtl"
        box width=440 height=20 display=(shown ? "block" : "none")
        box width=100 height=20
"#,
    )
    .unwrap()
    .encode();
    let (mut host, boot) = Host::boot(
        &plan,
        (),
        Box::new(exact_kernel::MonospaceMeasurer::default()),
        300.,
        400.,
    )
    .unwrap();
    let k = host.runner.kernel();
    let toggle = k.node_by_key(k.find_by_test_id("toggle")[0]).unwrap().id;
    let port = k.node_by_key(k.find_by_test_id("port")[0]).unwrap();
    let (id, width) = (port.id, f64::from(port.frame.width));
    let extent = |batch: &str| {
        let ops: serde_json::Value = serde_json::from_str(batch).unwrap();
        ops["ops"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .find(|op| op["op"] == "content" && op["id"] == id)
            .map(|op| (op["x"].as_f64().unwrap_or(0.0), op["w"].as_f64().unwrap()))
    };
    let hidden = host.dispatch(toggle, exact_runner::Event::Press);
    assert_eq!(extent(&boot), Some((-40.0, width + 40.0)));
    assert_eq!(extent(&hidden), Some((0.0, width)), "{hidden}");
}

/// A list that carries a child past `f32`'s range leaves the scroller's
/// content finite, on a reversed axis too, so the batch stays JSON.
#[test]
fn a_list_past_f32s_range_keeps_the_scrollers_content_finite() {
    for (direction, a) in [("ltr", "1e37"), ("rtl", "-1e37"), ("rtl", "1e37")] {
        let source = format!(
                "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=200 height=100 direction=\"{direction}\"\n      box width=120 height=20 transform-origin=\"50% 50%\" transform=\"matrix({a}, 0, 0, 1, 0, 0)\"\n"
            );
        let plan = contract::compile(&source).unwrap().encode();
        let (host, batch) = Host::boot(
            &plan,
            (),
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            400.,
        )
        .unwrap();
        let k = host.runner.kernel();
        let port = k.node_by_key(k.find_by_test_id("port")[0]).unwrap();
        let (x, y, w, h) = content_extent(&port, k);
        assert!(
            [x, y, w, h].iter().all(|v| v.is_finite()),
            "{direction} {a}"
        );
        serde_json::from_str::<serde_json::Value>(&batch).expect("the batch is JSON");
    }
}

/// Moving a child with `translate` or growing a child inside a sheared
/// ancestor invalidates the ancestor scroller even when its layout frame
/// and untransformed Taffy content stay fixed.
#[test]
fn moving_or_resizing_a_descendant_inside_a_sheared_box_updates_scroller_content() {
    let read_w = |batch: &str, port: ViewId| {
        let ops: serde_json::Value = serde_json::from_str(batch).unwrap();
        ops["ops"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .find(|op| op["op"] == "content" && op["id"] == port)
            .and_then(|op| op["w"].as_f64())
    };

    // 1. Changing `translate` on a child inside a `skewX(45deg)` wrapper leaves frames unchanged.
    let move_plan = contract::compile(
        r#"component App
  state moved = false
  action toggle
    moved = !moved
  view
    box
      button "Toggle" testId="toggle" press=toggle
      box testId="port" overflow="auto" width=100 height=100
        box width=100 height=100 transform-origin="0 0" transform="skewX(45deg)"
          box width=100 height=100 translate=(moved ? "100px 0" : "0")
"#,
    )
    .unwrap()
    .encode();
    let (mut host, boot) = Host::boot(
        &move_plan,
        (),
        Box::new(exact_kernel::MonospaceMeasurer::default()),
        300.,
        400.,
    )
    .unwrap();
    let k = host.runner.kernel();
    let toggle = k.node_by_key(k.find_by_test_id("toggle")[0]).unwrap().id;
    let port = k.node_by_key(k.find_by_test_id("port")[0]).unwrap().id;
    assert_eq!(read_w(&boot, port), Some(200.0));
    let moved = host.dispatch(toggle, exact_runner::Event::Press);
    assert_eq!(
        read_w(&moved, port),
        Some(300.0),
        "translate emits w=300: {moved}"
    );
    let back = host.dispatch(toggle, exact_runner::Event::Press);
    assert_eq!(
        read_w(&back, port),
        Some(200.0),
        "clearing emits w=200: {back}"
    );

    // 2. Growing a child inside a `skewX(45deg)` box while a full-size sibling keeps Taffy content fixed.
    let grow_plan = contract::compile(
            r#"component App
  state tall = false
  action toggle
    tall = !tall
  view
    box
      button "Toggle" testId="toggle" press=toggle
      box testId="port" overflow="auto" width=120 height=100 position="relative"
        box width=120 height=100
        box position="absolute" left=0 top=0 width=50 transform-origin="0 0" transform="skewX(45deg)"
          box width=50 height=(tall ? 100 : 20)
"#,
        )
        .unwrap()
        .encode();
    let (mut host, boot) = Host::boot(
        &grow_plan,
        (),
        Box::new(exact_kernel::MonospaceMeasurer::default()),
        300.,
        400.,
    )
    .unwrap();
    let k = host.runner.kernel();
    let toggle = k.node_by_key(k.find_by_test_id("toggle")[0]).unwrap().id;
    let port = k.node_by_key(k.find_by_test_id("port")[0]).unwrap().id;
    assert_eq!(read_w(&boot, port), Some(120.0));
    let grown = host.dispatch(toggle, exact_runner::Event::Press);
    assert_eq!(
        read_w(&grown, port),
        Some(150.0),
        "growth emits w=150: {grown}"
    );
    let shrunk = host.dispatch(toggle, exact_runner::Event::Press);
    assert_eq!(
        read_w(&shrunk, port),
        Some(120.0),
        "shrink emits w=120: {shrunk}"
    );
}

/// Multi-column containers keep their column layout's own bounds while
/// including transformed descendants at their fragment positions.
#[test]
fn multicol_containers_include_transformed_descendants_at_fragment_positions() {
    // 100 px scroller, column-count=1 wrapper around a 40×40 child with
    // translateX(200px) skewX(45deg) about 0 0 -> 280 px.
    let one_col = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      box display="block" column-count=1 width=100
        box width=40 height=40 transform-origin="0 0" transform="translateX(200px) skewX(45deg)"
"#;
    assert_eq!(port_content(one_col, None).0, [0.0, 0.0, 280.0, 100.0]);

    // Two-column layout: second child lands in column 2 (x = 55) and shears 45deg -> 55 + 40 + 40 = 135.
    let two_col = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      box display="block" column-count=2 column-gap=10 width=100 height=40
        box width=40 height=40
        box width=40 height=40 transform-origin="0 0" transform="skewX(45deg)"
"#;
    assert_eq!(port_content(two_col, None).0, [0.0, 0.0, 135.0, 100.0]);

    // Overflow column past the declared two columns (x = 110..155) is preserved when a child shrinks.
    let overflow_col = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      box display="block" column-width=45 column-gap=10 width=100 height=40 column-fill="auto"
        box width=45 height=40 scale="0.5"
        box width=45 height=40
        box width=45 height=40
"#;
    assert_eq!(port_content(overflow_col, None).0, [0.0, 0.0, 155.0, 100.0]);
}

/// Scroll-timeline placement uses the same transformed overflow bounds as
/// the native scroller's content extent.
#[test]
fn scroll_timeline_uses_the_scrollers_transformed_overflow_range() {
    let source = r#"keyframes fade
  from opacity=0
  to opacity=1

component App
  view
    box testId="port" overflow="auto" width=100 height=100
      box width=100 height=100 transform-origin="0 0" transform="skewX(45deg)"
        box position="absolute" left=1000 top=0 width=10 height=10
        box position="absolute" left=0 top=1000 width=10 height=10
      box testId="target" width=1020 height=10 animation="fade 1s linear both" animation-timeline="scroll(x)"
"#;
    let plan = contract::compile(source).unwrap().encode();
    let (mut host, _) = Host::boot(
        &plan,
        (),
        Box::new(exact_kernel::MonospaceMeasurer::default()),
        300.,
        400.,
    )
    .unwrap();
    let k = host.runner.kernel();
    let port = k.node_by_key(k.find_by_test_id("port")[0]).unwrap();
    let port_id = port.id;
    let target_id = k.node_by_key(k.find_by_test_id("target")[0]).unwrap().id;
    assert_eq!(content_extent(&port, k), (0.0, 0.0, 2020.0, 1010.0));
    let read_opacity = |batch: &str| {
        let ops: serde_json::Value = serde_json::from_str(batch).unwrap();
        ops["ops"].as_array().unwrap().iter().rev().find_map(|op| {
            (op["op"] == "present" && op["id"] == target_id && op["property"] == "opacity")
                .then(|| op["x"].as_f64())
                .flatten()
        })
    };
    let mid = host.timeline_scrolled(Some(port_id), 920.0, 0.0);
    let op_mid = read_opacity(&mid).expect("opacity emitted at offset 920");
    assert!(
        (op_mid - 920.0 / 1920.0).abs() < 1e-4,
        "expected ~0.479 at 920/1920, got {op_mid}: {mid}"
    );
    let end = host.timeline_scrolled(Some(port_id), 1920.0, 0.0);
    let op_end = read_opacity(&end).expect("opacity emitted at offset 1920");
    assert!(
        (op_end - 1.0).abs() < 1e-4,
        "expected 1.0 at 1920/1920, got {op_end}: {end}"
    );
}

/// An outer `svg` applies its own `transform` once to its viewport, while an
/// inner shape's `transform` stays inside the SVG scene.
#[test]
fn svg_viewport_applies_own_transform_and_ignores_inner_shape_transform() {
    let moved_outer = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      svg width=50 height=50 transform-origin="0 0" transform="translate(120,0)"
        rect width=50 height=50 transform="translate(300,0)"
"#;
    assert_eq!(port_content(moved_outer, None).0, [0.0, 0.0, 170.0, 100.0]);

    let scaled_fit = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      svg width=50 height=50 scale="2 1" transform-origin="0 0"
        rect width=50 height=50 transform="translate(300,0)"
"#;
    assert_eq!(port_content(scaled_fit, None).0, [0.0, 0.0, 100.0, 100.0]);

    let scaled_past = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      svg width=50 height=50 scale="3 1" transform-origin="0 0"
        rect width=50 height=50 transform="translate(300,0)"
"#;
    assert_eq!(port_content(scaled_past, None).0, [0.0, 0.0, 150.0, 100.0]);
}

/// Zero-width wrappers with children to their left, transformed document
/// roots with `scroll(root x)`, multi-column containers without baked-in
/// child overflow, fragmented text inside multi-column containers, and
/// direct kernel extent for relative offsets / translated out-of-flow
/// children all agree with Chromium and scroll timelines.
#[test]
fn transformed_root_zero_width_multicol_and_relative_overflow_match_timelines() {
    // 1. Zero-width wrapper with a child to its left keeps its positive span.
    let zero_width = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      box position="relative" width=0 height=20 transform-origin="0 0" transform="translateX(200px) scaleX(-1) skewX(1deg)"
        box position="absolute" left=-100 top=0 width=40 height=20
"#;
    assert_eq!(port_content(zero_width, None).0, [0.0, 0.0, 300.0, 100.0]);

    // 2. Document root with skewX(45deg) activates `scroll(root x)`.
    let root_skew = r#"keyframes fade
  from opacity=0
  to opacity=1

component App
  view
    box width=300 height=100 transform-origin="0 0" transform="skewX(45deg)"
      box testId="target" width=40 height=20 animation="fade 1s linear both" animation-timeline="scroll(root x)"
"#;
    let plan = contract::compile(root_skew).unwrap().encode();
    let (mut host, _) = Host::boot(
        &plan,
        (),
        Box::new(exact_kernel::MonospaceMeasurer::default()),
        300.,
        400.,
    )
    .unwrap();
    let target_id = {
        let k = host.runner.kernel();
        k.node_by_key(k.find_by_test_id("target")[0]).unwrap().id
    };
    let read_opacity = |batch: &str| {
        let ops: serde_json::Value = serde_json::from_str(batch).unwrap();
        ops["ops"].as_array().unwrap().iter().rev().find_map(|op| {
            (op["op"] == "present" && op["id"] == target_id && op["property"] == "opacity")
                .then(|| op["x"].as_f64())
                .flatten()
        })
    };
    let mid = host.timeline_scrolled(None, 50.0, 0.0);
    let op_mid = read_opacity(&mid).expect("opacity emitted at root scroll offset 50");
    assert!(
        (op_mid - 0.5).abs() < 1e-4,
        "expected 0.5 at offset 50 of 100, got {op_mid}: {mid}"
    );

    // 3. Multi-column containers seed from columns, not untransformed child overflow.
    let multicol_abs = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      box position="relative" display="block" column-count=1 width=100
        box position="absolute" left=400 top=0 width=40 height=40 transform-origin="0 0" transform="translateX(-400px) skewX(15deg)"
"#;
    assert_eq!(port_content(multicol_abs, None).0, [0.0, 0.0, 100.0, 100.0]);

    for (on_scroller, transform, want_w) in [
        (false, "scale(0)", 100.0),
        (false, "scale(0.5)", 200.0),
        (false, "translateX(-500px) skewX(45deg)", 100.0),
        (true, "scale(0)", 100.0),
        (true, "scale(0.5)", 200.0),
        (true, "translateX(-500px) skewX(45deg)", 100.0),
    ] {
        let source = if on_scroller {
            format!(
                    "component App\n  view\n    box testId=\"port\" overflow=\"auto\" display=\"block\" column-count=1 width=100 height=100\n      box width=400 height=40 transform-origin=\"0 0\" transform=\"{transform}\"\n"
                )
        } else {
            format!(
                    "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=100 height=100\n      box display=\"block\" column-count=1 width=100\n        box width=400 height=40 transform-origin=\"0 0\" transform=\"{transform}\"\n"
                )
        };
        assert_eq!(
            port_content(&source, None).0,
            [0.0, 0.0, want_w, 100.0],
            "multicol on_scroller={on_scroller} {transform}"
        );
    }

    // 4. Multi-column scroll container with padding-right keeps end padding on overflow columns, not past transformed children.
    let multicol_pad_cols = r#"component App
  view
    box testId="port" overflow="auto" display="block" box-sizing="border-box" width=100 height=100 padding-right=20 column-width=45 column-gap=10 column-fill="auto"
      box width=45 height=100 scale="0.5"
      box width=45 height=100
      box width=45 height=100
"#;
    assert_eq!(
        port_content(multicol_pad_cols, None).0,
        [0.0, 0.0, 280.0, 100.0]
    );

    // 5. Fragmented text inside a multi-column box does not inflate vertical scroll.
    let words = "word ".repeat(30);
    let frag_text = format!(
            "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=200 height=100\n      box width=1 height=1 transform=\"skewX(1deg)\"\n      box display=\"block\" column-count=2 width=200 height=40\n        text \"{words}\"\n"
        );
    let [_, _, _, h] = port_content(&frag_text, None).0;
    assert_eq!(
        h, 100.0,
        "fragmented text must not leak single-column height"
    );

    // 6. Relative offset + padding-right + sheared sibling uses kernel extent directly.
    let rel_pad = r#"keyframes fade
  from opacity=0
  to opacity=1

component App
  view
    box testId="port" overflow="auto" width=100 height=100 padding-right=20
      box width=1 height=1 transform="skewX(1deg)"
      box position="relative" left=200 width=40 height=20
      box testId="target" width=10 height=10 animation="fade 1s linear both" animation-timeline="scroll(x)"
"#;
    let plan = contract::compile(rel_pad).unwrap().encode();
    let (mut host, _) = Host::boot(
        &plan,
        (),
        Box::new(exact_kernel::MonospaceMeasurer::default()),
        300.,
        400.,
    )
    .unwrap();
    let (port_id, target_id, extent) = {
        let k = host.runner.kernel();
        let port = k.node_by_key(k.find_by_test_id("port")[0]).unwrap();
        let target = k.node_by_key(k.find_by_test_id("target")[0]).unwrap().id;
        (port.id, target, content_extent(&port, k))
    };
    assert_eq!(extent, (0.0, 0.0, 240.0, 100.0));
    let read_rel_opacity = |batch: &str| {
        let ops: serde_json::Value = serde_json::from_str(batch).unwrap();
        ops["ops"].as_array().unwrap().iter().rev().find_map(|op| {
            (op["op"] == "present" && op["id"] == target_id && op["property"] == "opacity")
                .then(|| op["x"].as_f64())
                .flatten()
        })
    };
    let half = host.timeline_scrolled(Some(port_id), 60.0, 0.0);
    let op_half = read_rel_opacity(&half).expect("opacity at 60/120");
    assert!((op_half - 0.5).abs() < 1e-4, "expected 0.5, got {op_half}");
    let end = host.timeline_scrolled(Some(port_id), 120.0, 0.0);
    let op_end = read_rel_opacity(&end).expect("opacity at 120/120");
    assert!((op_end - 1.0).abs() < 1e-4, "expected 1.0, got {op_end}");

    // 7. Out-of-flow child translated wholly before scroll origin does not inflate content_extent.
    let neg_translate = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100 position="relative"
      box width=1 height=1 transform="skewX(1deg)"
      box position="absolute" left=200 top=0 width=50 height=50 translate="-500px 0"
"#;
    assert_eq!(
        port_content(neg_translate, None).0,
        [0.0, 0.0, 100.0, 100.0]
    );
}

/// A child with only `translate-z` under a `perspective` scroller uses
/// `transformed_overflow_bounds` for `content_extent` (direct child and
/// grandchild wrapper) and re-measures when `translate-z` toggles dynamically.
#[test]
fn translate_z_under_perspective_updates_content_extent() {
    let direct = r#"component App
  view
    box testId="port" overflow="scroll" width=100 height=100 perspective="200px" perspective-origin="0 0"
      box width=80 height=50 translate="0 0 100px" transform-origin="0 0"
"#;
    assert_eq!(port_content(direct, None).0, [0.0, 0.0, 160.0, 100.0]);

    let grandchild = r#"component App
  view
    box testId="port" overflow="scroll" width=100 height=100 perspective="200px" perspective-origin="0 0"
      box width=50 height=50 translate="0 0 100px" transform-origin="0 0"
        box width=80 height=50
"#;
    assert_eq!(port_content(grandchild, None).0, [0.0, 0.0, 160.0, 100.0]);

    let dynamic = r#"component App
  state lifted = false
  action toggle
    lifted = !lifted
  view
    box
      button "Toggle" testId="toggle" press=toggle
      box testId="port" overflow="scroll" width=100 height=100 perspective="200px" perspective-origin="0 0"
        box width=80 height=50 translate=(lifted ? "0 0 100px" : "0 0 0px") transform-origin="0 0"
"#;
    let plan = contract::compile(dynamic).unwrap().encode();
    let (mut host, _) = Host::boot(
        &plan,
        (),
        Box::new(exact_kernel::MonospaceMeasurer::default()),
        300.,
        400.,
    )
    .unwrap();
    let k = host.runner.kernel();
    let toggle = k.node_by_key(k.find_by_test_id("toggle")[0]).unwrap().id;
    let port = k.node_by_key(k.find_by_test_id("port")[0]).unwrap().id;
    let read_w = |batch: &str| {
        let ops: serde_json::Value = serde_json::from_str(batch).unwrap();
        ops["ops"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .find(|op| op["op"] == "content" && op["id"] == port)
            .and_then(|op| op["w"].as_f64())
    };
    let on = host.dispatch(toggle, exact_runner::Event::Press);
    assert_eq!(read_w(&on), Some(160.0), "lifting emits w=160: {on}");
    let off = host.dispatch(toggle, exact_runner::Event::Press);
    assert_eq!(read_w(&off), Some(80.0), "lowering emits w=80: {off}");
}

/// Bordered scrollers emit border-box extents (adding end border on
/// non-reversed axes and keeping reversed `frame - min`) so the native
/// scroll view's range matches CSS `scrollWidth - clientWidth` on both
/// untransformed and transformed paths.
#[test]
fn bordered_scroller_content_extent_preserves_full_scroll_range() {
    for (label, tf) in [
        ("untransformed", ""),
        ("transformed", " transform=\"translate(0px, 0px)\""),
    ] {
        let left_border = format!(
            r#"component App
  view
    box testId="port" overflow="scroll" box-sizing="border-box" width=100 height=100 border-left-width=20 border-left-style="solid"
      box width=90 height=50{tf}
"#
        );
        let lb = port_content(&left_border, None).0;
        assert_eq!(
            (lb[0], lb[1], lb[2], lb[3].max(100.0)),
            (0.0, 0.0, 110.0, 100.0),
            "{label} border-left=20, 90x50 child -> w=110 (maxScrollX=10): {lb:?}"
        );

        let top_border = format!(
            r#"component App
  view
    box testId="port" overflow="scroll" box-sizing="border-box" width=100 height=100 border-top-width=20 border-top-style="solid"
      box width=50 height=90{tf}
"#
        );
        let tb = port_content(&top_border, None).0;
        assert_eq!(
            (tb[0], tb[1], tb[2].max(100.0), tb[3]),
            (0.0, 0.0, 100.0, 110.0),
            "{label} border-top=20, 50x90 child -> h=110 (maxScrollY=10): {tb:?}"
        );

        let all_borders = format!(
            r#"component App
  view
    box testId="port" overflow="scroll" box-sizing="border-box" width=100 height=100 border-width=10 border-style="solid"
      box width=150 height=50{tf}
"#
        );
        let ab = port_content(&all_borders, None).0;
        assert_eq!(
            (ab[0], ab[1], ab[2], ab[3].max(100.0)),
            (0.0, 0.0, 170.0, 100.0),
            "{label} border=10 all sides, 150x50 child -> w=170 (maxScrollX=70): {ab:?}"
        );

        let reversed_borders = format!(
            r#"component App
  view
    box testId="port" overflow="scroll" display="flex" flex-direction="row-reverse" box-sizing="border-box" width=100 height=100 border-width=10 border-style="solid"
      box width=150 height=50 flex-shrink=0{tf}
"#
        );
        let rb = port_content(&reversed_borders, None).0;
        assert_eq!(
            (rb[0], rb[1], rb[2], rb[3].max(100.0)),
            (-70.0, 0.0, 170.0, 100.0),
            "{label} reversed border=10 all sides, 150x50 child -> min_x=-70, w=170: {rb:?}"
        );
    }
}

/// A negative end margin on a relatively shifted in-flow child records its
/// signed pre-offset margin box so a skewed sibling does not add blank
/// scroll space (Chromium: 200), and crossing the perspective eye plane
/// projects corners directly (Chromium: 100×533) for nested and document
/// scrolling alike.
#[test]
fn negative_end_margin_and_perspective_eye_crossing_match_chromium() {
    for (label, sibling) in [
        ("untransformed", ""),
        (
            "skewed-sibling",
            "      box width=1 height=1 transform=\"skewX(1deg)\"\n",
        ),
    ] {
        let src = format!(
            r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      box width=300 height=20 margin-right=-100 position="relative" left=-400
      box width=200 height=20
{sibling}"#
        );
        assert_eq!(
            port_content(&src, None).0[2],
            200.0,
            "{label}: negative end margin stays at 200"
        );
    }

    let persp_scroller = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      box width=100 height=100 perspective="100px" perspective-origin="0 0"
        box width=100 height=100 transform-origin="0 0" translate="0 0 80px" rotate="y -45deg" transform="skewX(1deg)"
"#;
    let sc = port_content(persp_scroller, None).0;
    assert!(
        (sc[2] - 100.0).abs() < 0.05 && (sc[3] - 532.89).abs() < 0.1,
        "nested perspective eye crossing: {sc:?}"
    );

    let persp_doc = r#"component App
  view
    box width=100 height=100 perspective="100px" perspective-origin="0 0"
      box width=100 height=100 transform-origin="0 0" translate="0 0 80px" rotate="y -45deg" transform="skewX(1deg)"
"#;
    let plan = contract::compile(persp_doc).unwrap().encode();
    let (host, _) = Host::boot(
        &plan,
        (),
        Box::new(exact_kernel::MonospaceMeasurer::default()),
        100.,
        100.,
    )
    .unwrap();
    let k = host.runner.kernel();
    let root = k.node(k.roots()[0]).unwrap();
    let doc = document_extent(&root, k);
    assert!(
        (doc[2] - 100.0).abs() < 0.05 && (doc[3] - 532.89).abs() < 0.1,
        "document perspective eye crossing: {doc:?}"
    );

    // Subpixel perspective (< 1 px) clamps to 1 px (CSS Transforms 2 §4.1 -> 400×200).
    let subpixel_persp = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100 perspective="0.5px" perspective-origin="0 0"
      box width=100 height=100 transform-origin="0 0" translate="0 0 0.5px" transform="skewX(45deg)"
"#;
    let sp = port_content(subpixel_persp, None).0;
    assert!(
        (sp[2] - 400.0).abs() < 0.05 && (sp[3] - 200.0).abs() < 0.05,
        "subpixel perspective 0.5px clamps to 1px: {sp:?}"
    );
}
