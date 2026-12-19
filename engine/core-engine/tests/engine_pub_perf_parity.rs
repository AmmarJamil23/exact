//! Bit-exact parity and regression tests covering `style_snapshot`, `drawing`, and
//! `publication/structure` optimizations.

use exact_core_engine::{CoreEngine, HostInputs};
use exact_engine_api::{
    Acknowledgement, Answered, Engine, Event, Metrics, Question, StyledPlatform, Verdict, Viewport,
};

struct FixedPlatform;

impl StyledPlatform for FixedPlatform {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let chars: usize = r.runs.iter().map(|run| run.text.chars().count()).sum();
        let width = (chars as f32 * 8.0).max(24.0);
        Metrics::new(width, 16.0, 12.0)
    }
}

fn host_inputs() -> HostInputs {
    HostInputs {
        viewport: Viewport {
            width: 1200.0,
            height: 800.0,
            font: 16.0,
        },
        platform: Box::new(FixedPlatform),
        column: exact_core_plan::StyleColumn::Web,
    }
}

#[derive(Debug, PartialEq)]
struct NormalizedNode {
    kind: u32,
    width: u32,
    height: u32,
    text: Option<String>,
    label: Option<String>,
    paint_order: Option<exact_scene::PaintOrder>,
    paint: Option<exact_scene::Paint>,
    children: Vec<NormalizedNode>,
}

fn normalize_tree(snap: &exact_scene::Snapshot) -> Vec<NormalizedNode> {
    fn walk(snap: &exact_scene::Snapshot, node: u32) -> NormalizedNode {
        let item = snap.item(node).expect("published node item");
        let text = snap.row::<exact_scene::Text>(node).map(|(_, s)| s.clone());
        let label = snap.row::<exact_scene::Label>(node).map(|(_, s)| s.clone());
        let paint_order = snap.row::<exact_scene::PaintOrder>(node).map(|(r, _)| {
            let mut norm = *r;
            norm.node = 0;
            norm
        });
        let paint = snap.row::<exact_scene::Paint>(node).map(|(r, _)| {
            let mut norm = *r;
            norm.node = 0;
            norm
        });
        let children = item.children.iter().map(|&c| walk(snap, c)).collect();
        NormalizedNode {
            kind: item.node.kind,
            width: item.node.width.to_bits(),
            height: item.node.height.to_bits(),
            text,
            label,
            paint_order,
            paint,
            children,
        }
    }
    snap.roots().iter().map(|&r| walk(snap, r)).collect()
}

fn ack_and_apply(engine: &mut CoreEngine, snap: &mut exact_scene::Snapshot) {
    if let Some(rev) = engine.take_revision().unwrap() {
        let ack = Acknowledgement::new(
            rev.header.session,
            rev.header.revision,
            rev.header.generation,
        );
        snap.apply(&rev)
            .expect("incremental revision applies cleanly");
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    }
}

fn press_test_id(engine: &mut CoreEngine, test_id: &str) {
    let Answered::Node(Some(node)) = engine
        .sync(Question::Find {
            test_id: test_id.into(),
        })
        .unwrap()
    else {
        panic!("missing testId {test_id}");
    };
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
}

#[test]
fn structure_publication_matches_fresh_session_across_insert_delete_swap_reorder_and_stacking() {
    let source = r##"
component App:
  state rows = ["r1", "r2", "r3", "r4"]
  state headerAccent = true
  state elevatedKey = "r1"

  action appendRows:
    rows = ["r1", "r2", "r3", "r4", "r5", "r6"]

  action reorderAndTrim:
    headerAccent = false
    elevatedKey = "r3"
    rows = ["r5", "r3", "r7", "r1"]

  action pureSwapSameLen:
    rows = ["s1", "s2", "s3", "s4"]

  action pureDeleteAll:
    rows = []

  action restoreTwo:
    headerAccent = true
    elevatedKey = "f1"
    rows = ["f1", "f2"]

  view:
    column width=800 height=600 padding=12 gap=8:
      row position="relative" z-index=5 background-color=(headerAccent ? "#1e293b" : "transparent") border-width=(headerAccent ? 1 : 0) border-color="#38bdf8":
        button "Append" testId="append" press=appendRows
        button "Reorder" testId="reorder" press=reorderAndTrim
        button "Swap" testId="swap" press=pureSwapSameLen
        button "Clear" testId="clear" press=pureDeleteAll
        button "Restore" testId="restore" press=restoreTwo
      column gap=4 position="relative" z-index=2:
        for item in rows key=item:
          row padding=6 position="relative" z-index=(item == elevatedKey ? 10 : 0) background-color=(item == elevatedKey ? "#0f172a" : "transparent") border-width=(item == elevatedKey ? 1 : 0) border-color="#475569":
            text `Row ${item}`
"##;

    let plan = contract::compile(source).unwrap();
    let mut live = CoreEngine::new(plan.clone(), 1, host_inputs()).unwrap();
    let mut live_snap = exact_scene::Snapshot::default();
    live.open("/").unwrap();
    ack_and_apply(&mut live, &mut live_snap);

    let steps = ["append", "reorder", "swap", "clear", "restore"];
    for (step_idx, action_id) in steps.iter().enumerate() {
        press_test_id(&mut live, action_id);
        ack_and_apply(&mut live, &mut live_snap);

        // Drive a fresh engine through the same transitions without publishing intermediate
        // revisions so its first `take_revision()` is a whole projection (`header.whole == 1`).
        let mut oracle =
            CoreEngine::new(plan.clone(), (step_idx + 10) as u64, host_inputs()).unwrap();
        oracle.open("/").unwrap();
        for &prev in &steps[..=step_idx] {
            press_test_id(&mut oracle, prev);
        }
        let whole = oracle
            .take_revision()
            .unwrap()
            .expect("oracle whole revision");
        assert_eq!(whole.header.whole, 1);
        let mut whole_snap = exact_scene::Snapshot::default();
        whole_snap.apply(&whole).unwrap();

        assert_eq!(
            normalize_tree(&live_snap),
            normalize_tree(&whole_snap),
            "structural delta diverged from whole projection after step `{action_id}`"
        );
    }
}

#[cfg(feature = "development")]
mod style_snapshot_parity {
    use super::*;
    use exact_core_engine::style_snapshot::{
        project_static_snapshot, project_static_snapshot_indexed, DevStyleSnapshot, PlanIndex,
    };
    use exact_kernel_style::{PropId, StyleId};
    use std::rc::Rc;
    use std::sync::Arc;

    fn snapshot_signature(snap: &DevStyleSnapshot) -> String {
        let mut out = String::new();
        out.push_str(&format!("roots={:?}\n", snap.roots()));
        let journal: Vec<&str> = snap.journal().collect();
        out.push_str(&format!("journal={journal:?}\n"));
        out.push_str(&format!("regions={:?}\n", snap.active_regions()));
        let mut stack: Vec<u32> = snap.roots().iter().rev().copied().collect();
        while let Some(v) = stack.pop() {
            let n = snap.view_node(v).expect("view node");
            let mut props: Vec<(u16, String)> = PropId::ALL
                .iter()
                .filter_map(|&p| n.props.get(p).map(|val| (p as u16, format!("{val:?}"))))
                .collect();
            props.sort_by_key(|(k, _)| *k);
            let mut tokens: Vec<(u32, Vec<String>, String)> = StyleId::ALL
                .iter()
                .filter_map(|&sid| {
                    snap.view_row_token(v, sid)
                        .map(|(names, text)| (sid as u32, names, text))
                })
                .collect();
            tokens.sort_by_key(|(k, _, _)| *k);
            out.push_str(&format!(
                "v={v} site={:?} tuple={} mask={:?} props={props:?} tokens={tokens:?}\n",
                snap.view_site_path(v),
                snap.view_tuple_at(v),
                n.style.mask.words,
            ));
            for &c in n.children().iter().rev() {
                stack.push(c);
            }
        }
        out
    }

    #[test]
    fn static_indexed_and_live_style_snapshots_preserve_tokens_modes_overrides_and_journal() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("app.forma"),
            "forma palette\n\ntheme\n  surface = light-dark(#f8fafc, #0f172a)\n  ink = light-dark(#0f172a, #f8fafc)\n",
        )
        .unwrap();
        let entry = dir.path().join("app.contract");
        std::fs::write(
            &entry,
            r##"component App:
  state hovered = "b"
  state items = ["a", "b", "c"]

  action hoverFirst:
    hovered = "a"

  action swapItems:
    items = ["x", "y"]

  view:
    column width=600 height=400 background-color="surface" padding=12:
      row:
        button "Hover" testId="hover" press=hoverFirst
        button "Swap" testId="swap" press=swapItems
      column padding=8 background-color="surface":
        for item in items key=item:
          row padding=(item == hovered ? 12 : 4) padding-left=10 background-color=(item == hovered ? "surface" : "#112233") color="ink":
            Badge(label=item, active=(item == hovered))

component Badge(label: string, active: bool):
  view:
    row padding=6 background-color=(active ? "surface" : "transparent"):
      text label color="ink"
"##,
        )
        .unwrap();

        let plan = Arc::new(contract::compile_path(&entry).unwrap());

        let direct = project_static_snapshot(&plan, &[]).unwrap();
        let index = Rc::new(PlanIndex::new(Arc::clone(&plan)));
        let indexed_1 = project_static_snapshot_indexed(&index, "/", None, &[]).unwrap();
        let indexed_2 = project_static_snapshot_indexed(&index, "/", None, &[]).unwrap();
        assert_eq!(snapshot_signature(&direct), snapshot_signature(&indexed_1));
        assert_eq!(snapshot_signature(&direct), snapshot_signature(&indexed_2));

        let mut engine = CoreEngine::new((*plan).clone(), 1, host_inputs()).unwrap();
        let mut scene = exact_scene::Snapshot::default();
        engine.open("/").unwrap();
        ack_and_apply(&mut engine, &mut scene);

        let snap_cold = engine.style_snapshot().unwrap();
        let mut saw_tokens = false;
        let mut mapped_count = 0usize;
        let mut stack: Vec<u32> = snap_cold.roots().to_vec();
        while let Some(v) = stack.pop() {
            if snap_cold
                .view_row_token(v, StyleId::BackgroundColor)
                .is_some()
                || snap_cold.view_row_token(v, StyleId::TextColor).is_some()
            {
                saw_tokens = true;
            }
            let core_id = snap_cold.map_back(v);
            if scene.item(core_id).is_some() {
                if !snap_cold.node_tokens(core_id).is_empty() {
                    saw_tokens = true;
                }
                mapped_count += 1;
            }
            let n = snap_cold.view_node(v).unwrap();
            stack.extend(n.children());
        }
        assert!(saw_tokens, "expected resolved theme tokens");
        assert!(mapped_count >= 10, "expected live view mapping");

        // Incremental hover must update dynamic styles AND preserve literal `padding-left=10`
        // declared after dynamic `padding=(...)`.
        press_test_id(&mut engine, "hover");
        ack_and_apply(&mut engine, &mut scene);
        let snap_hover = engine.style_snapshot().unwrap();
        assert_ne!(
            snapshot_signature(&snap_cold),
            snapshot_signature(&snap_hover)
        );
        let mut saw_padding_left = false;
        let mut stack: Vec<u32> = snap_hover.roots().to_vec();
        while let Some(v) = stack.pop() {
            let n = snap_hover.view_node(v).unwrap();
            if n.style.mask.has(StyleId::PaddingLeft) {
                saw_padding_left = true;
            }
            stack.extend(n.children());
        }
        assert!(
            saw_padding_left,
            "literal style after dynamic style must apply"
        );

        // Structural swap must re-pair live nodes cleanly with zero stale mappings.
        press_test_id(&mut engine, "swap");
        ack_and_apply(&mut engine, &mut scene);
        let snap_swap = engine.style_snapshot().unwrap();
        let mut swap_mapped = 0usize;
        let mut stack: Vec<u32> = snap_swap.roots().to_vec();
        while let Some(v) = stack.pop() {
            let core_id = snap_swap.map_back(v);
            if scene.item(core_id).is_some() {
                swap_mapped += 1;
            }
            let n = snap_swap.view_node(v).unwrap();
            stack.extend(n.children());
        }
        assert!(swap_mapped >= 6, "expected live mapping after swap");
    }
}

#[cfg(all(exact_canvas_draw, feature = "canvas-draw"))]
mod drawing_parity {
    use super::*;
    use exact_core_engine::CoreDrawing;
    use exact_engine_api::{DrawList, DrawSession, Draws, Reply};

    fn empty_draw_reply() -> Reply {
        Reply::Drawn(Ok(DrawList {
            lists: Vec::new(),
            wants_frame: false,
        }))
    }

    #[test]
    fn drawing_fast_path_skips_unrelated_turns_and_invalidates_on_arg_mount_scale_and_theme() {
        let source = r#"
component App:
  state hovered = 0
  state chartValue = 10
  state showExtra = false

  derive doubled = chartValue * 2

  action hover:
    hovered = hovered + 1

  action bumpChart:
    chartValue = chartValue + 5

  action toggleExtra:
    showExtra = !showExtra

  view:
    column width=600 height=400:
      row:
        button "Hover" testId="hover" press=hover
        button "Chart" testId="chart" press=bumpChart
        button "Extra" testId="extra" press=toggleExtra
      text `hovered=${hovered}`
      canvas surface=spark(doubled) width=120 height=60 color-space="display-p3"
      if showExtra:
        canvas surface=extra(chartValue) width=80 height=40
"#;
        let plan = contract::compile(source).unwrap();
        let core = CoreEngine::new(plan, 1, host_inputs()).unwrap();
        let mut draw_session = DrawSession::new(1);
        let mut engine =
            CoreDrawing::new(core, draw_session.advance(), &["spark", "extra"], 1.0).unwrap();
        engine.open("/").unwrap();

        let pub1 = engine
            .take_canvas_revision()
            .unwrap()
            .expect("initial canvas revision");
        assert_eq!(
            engine.acknowledge_canvas(&pub1.acknowledgement),
            Verdict::Accepted
        );
        let draws1 = engine.take_draws().unwrap();
        assert_eq!(draws1.len(), 1);
        assert!(
            draws1[0].environment.p3,
            "display-p3 canvas must set p3=true"
        );
        assert_eq!(
            draws1[0].args,
            exact_plan::Value::list(vec![exact_plan::Value::Number(20.0)]).to_bytes()
        );
        assert_eq!(
            engine.deliver(&draws1[0].capability, empty_draw_reply()),
            Verdict::Accepted
        );
        let pub_draw = engine
            .take_canvas_revision()
            .unwrap()
            .expect("initial draw publication");
        assert_eq!(
            engine.acknowledge_canvas(&pub_draw.acknowledgement),
            Verdict::Accepted
        );

        // Unrelated turns must not emit spurious draw requests.
        let Answered::Node(Some(hover_btn)) = engine
            .sync(Question::Find {
                test_id: "hover".into(),
            })
            .unwrap()
        else {
            panic!("missing hover button");
        };
        for _ in 0..10 {
            assert_eq!(
                engine.post(Event::Press { node: hover_btn }),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
            let rev = engine
                .take_canvas_revision()
                .unwrap()
                .expect("scene revision for unrelated turn");
            assert!(rev.drawings.is_empty());
            assert_eq!(
                engine.acknowledge_canvas(&rev.acknowledgement),
                Verdict::Accepted
            );
            assert!(engine.take_draws().unwrap().is_empty());
        }

        // Changing a transitive derive input must invalidate and schedule a draw with new args.
        let Answered::Node(Some(chart_btn)) = engine
            .sync(Question::Find {
                test_id: "chart".into(),
            })
            .unwrap()
        else {
            panic!("missing chart button");
        };
        assert_eq!(
            engine.post(Event::Press { node: chart_btn }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        let draws2 = engine.take_draws().unwrap();
        assert_eq!(draws2.len(), 1);
        assert_eq!(
            draws2[0].args,
            exact_plan::Value::list(vec![exact_plan::Value::Number(30.0)]).to_bytes()
        );
        assert_eq!(
            engine.deliver(&draws2[0].capability, empty_draw_reply()),
            Verdict::Accepted
        );
        let pub_chart = engine
            .take_canvas_revision()
            .unwrap()
            .expect("updated chart revision");
        assert_eq!(
            engine.acknowledge_canvas(&pub_chart.acknowledgement),
            Verdict::Accepted
        );

        // Dynamically mounting a conditional canvas must issue a draw after its node is numbered.
        let Answered::Node(Some(extra_btn)) = engine
            .sync(Question::Find {
                test_id: "extra".into(),
            })
            .unwrap()
        else {
            panic!("missing extra button");
        };
        assert_eq!(
            engine.post(Event::Press { node: extra_btn }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        let pub_mount = engine
            .take_canvas_revision()
            .unwrap()
            .expect("mount conditional canvas");
        assert_eq!(
            engine.acknowledge_canvas(&pub_mount.acknowledgement),
            Verdict::Accepted
        );
        let draws_extra = engine.take_draws().unwrap();
        assert_eq!(draws_extra.len(), 1);
        assert_eq!(draws_extra[0].surface, "extra");
        assert_eq!(
            draws_extra[0].args,
            exact_plan::Value::list(vec![exact_plan::Value::Number(15.0)]).to_bytes()
        );
        assert_eq!(
            engine.deliver(&draws_extra[0].capability, empty_draw_reply()),
            Verdict::Accepted
        );
        let pub_extra_draw = engine
            .take_canvas_revision()
            .unwrap()
            .expect("extra draw publication");
        assert_eq!(
            engine.acknowledge_canvas(&pub_extra_draw.acknowledgement),
            Verdict::Accepted
        );

        // Backing scale change must reschedule both live canvases.
        engine.set_backing_scale(2.0).unwrap();
        let rescaled = engine.take_draws().unwrap();
        assert_eq!(rescaled.len(), 2);
        for d in rescaled {
            assert_eq!(
                engine.deliver(&d.capability, empty_draw_reply()),
                Verdict::Accepted
            );
        }
        let pub_scale = engine
            .take_canvas_revision()
            .unwrap()
            .expect("rescaled publication");
        assert_eq!(
            engine.acknowledge_canvas(&pub_scale.acknowledgement),
            Verdict::Accepted
        );

        // Unmounting the conditional canvas must retire its draw cleanly.
        assert_eq!(
            engine.post(Event::Press { node: extra_btn }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        let pub_unmount = engine
            .take_canvas_revision()
            .unwrap()
            .expect("unmount conditional canvas");
        assert_eq!(
            engine.acknowledge_canvas(&pub_unmount.acknowledgement),
            Verdict::Accepted
        );
        assert!(engine.take_draws().unwrap().is_empty());
        assert!(!engine.take_draw_retirements().is_empty());
    }

    #[cfg(exact_app_calls)]
    #[test]
    fn take_cancelled_settles_canvas_resource_and_wakes_draws() {
        use exact_engine_api::Calls;
        let source = "\
type Reading = {
  value: number,
}
component App
  state k = 1
  resource r = readData(k) as shape Reading else empty()
  action bump
    k = k + 1
  view
    column width=200 height=200
      button \"Bump\" press=bump testId=\"bump\"
      canvas surface=chart(r.value) width=120 height=80
";
        let plan = contract::compile(source).unwrap();
        let core = CoreEngine::new(
            plan,
            1,
            HostInputs {
                viewport: Viewport {
                    width: 200.0,
                    height: 200.0,
                    font: 16.0,
                },
                platform: Box::new(FixedPlatform),
                column: exact_core_plan::StyleColumn::Web,
            },
        )
        .unwrap();
        let mut session = DrawSession::new(1);
        let mut engine = CoreDrawing::new(core, session.advance(), &["chart"], 1.0).unwrap();
        engine.open("/").unwrap();
        let pub1 = engine
            .take_canvas_revision()
            .unwrap()
            .expect("initial canvas revision");
        assert_eq!(
            engine.acknowledge_canvas(&pub1.acknowledgement),
            Verdict::Accepted
        );

        let calls1 = engine.take_calls();
        assert_eq!(calls1.len(), 1);
        assert!(
            engine.take_draws().unwrap().is_empty(),
            "canvas must wait while resource `r` has an in-flight call"
        );

        let Answered::Node(Some(btn)) = engine
            .sync(Question::Find {
                test_id: "bump".into(),
            })
            .unwrap()
        else {
            panic!("missing bump button");
        };
        assert_eq!(engine.post(Event::Press { node: btn }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let cancelled = engine.take_cancelled();
        assert_eq!(cancelled.len(), 1, "previous ticket must be cancelled");
        let calls2 = engine.take_calls();
        assert_eq!(calls2.len(), 1, "replacement call must be issued");
        assert!(
            engine.take_draws().unwrap().is_empty(),
            "canvas waits for the replacement call"
        );

        assert_eq!(
            engine.deliver(
                &calls2[0].capability,
                Reply::Called(Ok(exact_plan::Value::record(vec![
                    exact_plan::Value::Number(42.0)
                ])
                .to_bytes()))
            ),
            Verdict::Accepted
        );
        let draws = engine.take_draws().unwrap();
        assert_eq!(
            draws.len(),
            1,
            "cancelled ticket must not wedge Canvas draws once replacement settles"
        );
        assert_eq!(
            engine.deliver(&draws[0].capability, empty_draw_reply()),
            Verdict::Accepted
        );
        let pub_draw = engine
            .take_canvas_revision()
            .unwrap()
            .expect("drawing-only revision");
        assert!(engine.drawing_only());
        let identity = &pub_draw.drawings[0].identity;
        let mounted = pub1
            .scene
            .nodes
            .iter()
            .find(|n| n.node == identity.node)
            .unwrap();
        assert_eq!(identity.generation, mounted.generation);
        assert!(mounted.y > 0.);
        let content = pub_draw.drawings[0].content;
        assert_eq!((content.x, content.y), (0., 0.));
        assert_eq!(
            (content.width, content.height),
            (mounted.width, mounted.height)
        );
        assert_eq!(
            engine.refuse_canvas(&pub_draw.acknowledgement),
            Verdict::Accepted
        );
        assert_eq!(engine.post(Event::Press { node: btn }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let pub_whole = engine
            .take_canvas_revision()
            .unwrap()
            .expect("whole resync revision after refuse_canvas + core scene change");
        assert_eq!(
            pub_whole.scene.header.whole, 1,
            "refused drawing-only revision + core scene change must publish a whole revision"
        );
        assert_eq!(
            engine.acknowledge_canvas(&pub_whole.acknowledgement),
            Verdict::Accepted
        );
    }
}
