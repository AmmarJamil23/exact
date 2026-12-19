//! Parity and edge-case tests for `paint_order` flat-group projection and
//! `FragmentArena::borrow` zero-clone traversal.

use exact_layout::*;
use exact_layout_columns::columns_factory;
use std::num::NonZeroU16;

fn px(v: f32) -> LengthValue {
    LengthValue::Px(v)
}

fn drive(job: &mut LayoutSession, root: NodeKey, space: ConstraintSpace, solver: Solver) {
    job.start(root, space, solver).unwrap();
    loop {
        match job.step(&mut Budget::new(50_000)) {
            Poll::Done(_) => break,
            Poll::Yielded => {}
            other => panic!("unexpected layout outcome: {other:?}"),
        }
    }
}

#[test]
fn paint_order_preserves_flex_order_stacking_contexts_and_overflow_clip() {
    let mut tree = SimpleTree::default();
    let root = tree.insert(
        None,
        BoxStyle {
            display: Display::Flex,
            size: [px(300.0), px(200.0)],
            overflow: [Overflow::Hidden, Overflow::Hidden],
            ..Default::default()
        },
    );
    let late = tree.insert(
        Some(root),
        BoxStyle {
            display: Display::Block,
            size: [px(120.0), px(60.0)],
            order: 5,
            ..Default::default()
        },
    );
    let early = tree.insert(
        Some(root),
        BoxStyle {
            display: Display::Block,
            size: [px(120.0), px(60.0)],
            order: -2,
            ..Default::default()
        },
    );
    let neg_z = tree.insert(
        Some(root),
        BoxStyle {
            display: Display::Block,
            size: [px(120.0), px(60.0)],
            position: Position::Relative,
            ..Default::default()
        },
    );
    let pos_z = tree.insert(
        Some(root),
        BoxStyle {
            display: Display::Block,
            size: [px(120.0), px(60.0)],
            position: Position::Relative,
            ..Default::default()
        },
    );
    // Absolute child ignores CSS `order` per Flexbox §4.1 and stays at order 0.
    let abs_item = tree.insert(
        Some(root),
        BoxStyle {
            display: Display::Block,
            size: [px(80.0), px(40.0)],
            position: Position::Absolute,
            order: -10,
            ..Default::default()
        },
    );
    let mut registry = SolverRegistry::new(exact_layout_block::block_factory);
    registry.flex = exact_layout_block::block_factory;
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry);
    let space = ConstraintSpace::root(
        [
            Available::Definite(LayoutUnit::from_raw(300 * 64)),
            Available::Definite(LayoutUnit::from_raw(200 * 64)),
        ],
        EnvRevision(0),
    );
    drive(&mut job, root, space, Solver::Block);

    let ordered = job
        .paint_order(|node| {
            if node == neg_z {
                PaintStyle {
                    z_index: Some(-1),
                    isolates: false,
                }
            } else if node == pos_z {
                PaintStyle {
                    z_index: Some(4),
                    isolates: false,
                }
            } else {
                PaintStyle::default()
            }
        })
        .unwrap();

    // Non-isolating static root paints in phase 0, after negative z-index children.
    let nodes: Vec<NodeKey> = ordered.iter().map(|f| f.node).collect();
    assert_eq!(nodes, vec![neg_z, root, early, late, abs_item, pos_z]);
    for pf in &ordered {
        assert!(pf.visible_bounds.width <= LayoutUnit::from_raw(300 * 64));
        assert!(pf.visible_bounds.height <= LayoutUnit::from_raw(200 * 64));
    }

    // Isolating root establishes a stacking context and paints its background before neg_z.
    let isolated = job
        .paint_order(|node| {
            if node == root {
                PaintStyle {
                    z_index: None,
                    isolates: true,
                }
            } else if node == neg_z {
                PaintStyle {
                    z_index: Some(-1),
                    isolates: false,
                }
            } else if node == pos_z {
                PaintStyle {
                    z_index: Some(4),
                    isolates: false,
                }
            } else {
                PaintStyle::default()
            }
        })
        .unwrap();
    let iso_nodes: Vec<NodeKey> = isolated.iter().map(|f| f.node).collect();
    assert_eq!(iso_nodes, vec![root, neg_z, early, late, abs_item, pos_z]);

    // FragmentArena::borrow matches FragmentArena::get on every accepted fragment.
    let root_id = job.accepted_root().unwrap();
    let borrowed = job.arena().borrow(root_id);
    let cloned = job.arena().get(root_id);
    assert_eq!(*borrowed, *cloned);
}

#[test]
fn paint_order_sorts_multi_fragment_column_boxes_by_index() {
    let mut tree = SimpleTree::default();
    let mut root_style = BoxStyle {
        display: Display::Block,
        size: [px(300.0), px(60.0)],
        ..Default::default()
    };
    root_style.column_style_mut().count = NonZeroU16::new(3);
    root_style.column_style_mut().fill = ColumnFill::Auto;
    let root = tree.insert(None, root_style);
    let tall = tree.insert(
        Some(root),
        BoxStyle {
            display: Display::Block,
            size: [LengthValue::Auto, px(150.0)],
            ..Default::default()
        },
    );

    let mut registry = SolverRegistry::new(exact_layout_block::block_factory);
    registry.columns = columns_factory;
    let mut job = LayoutReleases::default().into_job(1, 1, tree, registry);
    let space = ConstraintSpace::root(
        [
            Available::Definite(LayoutUnit::from_raw(300 * 64)),
            Available::Definite(LayoutUnit::from_raw(60 * 64)),
        ],
        EnvRevision(0),
    );
    drive(&mut job, root, space, Solver::Columns);

    let ordered = job.paint_order(|_| PaintStyle::default()).unwrap();
    let tall_frags: Vec<u32> = ordered
        .iter()
        .filter(|f| f.node == tall)
        .map(|f| f.index)
        .collect();
    assert!(
        tall_frags.len() >= 2,
        "expected multi-fragment split across columns, got {tall_frags:?}"
    );
    let mut sorted = tall_frags.clone();
    sorted.sort_unstable();
    assert_eq!(tall_frags, sorted);
}
