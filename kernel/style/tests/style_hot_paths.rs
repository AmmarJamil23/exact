//! Parity, allocation, and wall-time benchmarks for kernel style parsing and `StyleTree`.
use exact_kernel_style::generated::{NodeType, PropId, StyleId, StyleMask, StyleProps};
use exact_kernel_style::props::PropValue;
use exact_kernel_style::style::StyleValue;
use exact_kernel_style::style_tree::{StyleOp, StyleTree};

#[path = "../../../layout/api/tests/support/allocations.rs"]
mod allocations;
use allocations::measure;

fn build_deep_tree(count: u32, with_relative: bool) -> StyleTree {
    let mut tree = StyleTree::new();
    let mut ops = Vec::with_capacity(count as usize * 3);
    for id in 1..=count {
        ops.push(StyleOp::CreateView {
            id,
            node_type: if id % 4 == 0 {
                NodeType::Text
            } else {
                NodeType::View
            },
        });
        let mut patch = StyleProps::default();
        if id == 1 {
            patch
                .set_dynamic(StyleId::FontSize, &StyleValue::Text("18px".into()))
                .unwrap();
            patch
                .set_dynamic(StyleId::TextColor, &StyleValue::Text("#223344".into()))
                .unwrap();
        } else if with_relative && id % 3 == 0 {
            patch
                .set_dynamic(StyleId::FontSize, &StyleValue::Text("1.25rem".into()))
                .unwrap();
            patch
                .set_dynamic(StyleId::PaddingLeft, &StyleValue::Text("0.5em".into()))
                .unwrap();
            patch
                .set_dynamic(StyleId::MarginTop, &StyleValue::Text("1rem".into()))
                .unwrap();
        } else {
            patch
                .set_dynamic(StyleId::PaddingLeft, &StyleValue::Text("12px".into()))
                .unwrap();
            patch
                .set_dynamic(StyleId::Width, &StyleValue::Text("100%".into()))
                .unwrap();
        }
        ops.push(StyleOp::SetStyle {
            id,
            patch: Box::new(patch),
        });
        if id == count / 2 {
            ops.push(StyleOp::SetProp {
                id,
                prop: PropId::TestId,
                value: PropValue::from("target-row"),
            });
        }
    }
    for id in 1..=count {
        let start = id * 2;
        if start <= count {
            let children: Vec<u32> = (start..=(start + 1).min(count)).collect();
            ops.push(StyleOp::SetChildren { id, children });
        }
    }
    ops.push(StyleOp::AttachRoot { id: 1 });
    tree.apply(&ops).unwrap();
    tree
}

#[test]
fn dimension_and_relative_parsing_preserves_exact_semantics() {
    let mut s = StyleProps::default();
    for (id, raw) in [
        (StyleId::Width, "16px"),
        (StyleId::Height, "100%"),
        (StyleId::MinWidth, "12pt"),
        (StyleId::MaxWidth, "2in"),
        (StyleId::PaddingLeft, "1.5rem"),
        (StyleId::PaddingRight, "0.75em"),
        (StyleId::MarginTop, "2.5cm"),
        (StyleId::MarginBottom, "10mm"),
        (StyleId::Top, "3pc"),
        (StyleId::Left, "50vw"),
        (StyleId::Width, "calc(50% - 12px)"),
        (StyleId::Height, "min(100px, 50%)"),
        (StyleId::Width, "fit-content"),
        (StyleId::Width, "10cqw"),
        (StyleId::PaddingTop, "0"),
    ] {
        s.set_dynamic(id, &StyleValue::Text(raw.into()))
            .unwrap_or_else(|e| panic!("failed {id:?}={raw:?}: {e:?}"));
    }
    // Syntax rejections must still fail cleanly.
    for bad in [
        "16px; color: red",
        "16px !important",
        "16px)",
        "calc(10px +)",
        "10px + 5px",
        "rem",
        "-em",
        "10xx",
    ] {
        assert!(
            s.set_dynamic(StyleId::Width, &StyleValue::Text(bad.into()))
                .is_err(),
            "expected refusal for {bad:?}"
        );
    }
    let mut tree = build_deep_tree(63, true);
    tree.set_root_font_size(20.0).unwrap();
    let n3 = tree.node(3).unwrap();
    assert_eq!(n3.computed_row(StyleId::FontSize, |p| p.font_size), 25.0);
    assert_eq!(
        n3.computed_row(StyleId::PaddingLeft, |p| p.padding_left.clone()),
        exact_kernel_style::style::Dimension::Points(12.5)
    );
    assert_eq!(tree.find_first_by_test_id("target-row"), Some(31));
}

#[test]
fn relative_lengths_follow_the_new_parent_before_the_old_list_is_cleared() {
    let mut tree = build_deep_tree(7, true);
    let mut patch = StyleProps::default();
    patch
        .set_dynamic(StyleId::PaddingTop, &StyleValue::Text("1em".into()))
        .unwrap();
    tree.apply(&[
        StyleOp::SetStyle {
            id: 7,
            patch: Box::new(patch),
        },
        StyleOp::SetChildren {
            id: 2,
            children: vec![4, 5, 7],
        },
    ])
    .unwrap();
    let child = tree.node(7).unwrap();
    assert_eq!(child.parent, Some(2));
    assert_eq!(
        child.style.padding_top,
        exact_kernel_style::style::Dimension::Points(18.0)
    );
}

#[test]
#[ignore = "release measurement"]
fn bench_kernel_style_hot_paths() {
    let inputs = [
        (StyleId::Width, "16px"),
        (StyleId::Height, "100%"),
        (StyleId::PaddingLeft, "12px"),
        (StyleId::PaddingRight, "1.5rem"),
        (StyleId::MarginTop, "0.5em"),
        (StyleId::MarginBottom, "12pt"),
        (StyleId::MinWidth, "24px"),
        (StyleId::MaxWidth, "80%"),
        (StyleId::Left, "0"),
        (StyleId::Top, "50vh"),
    ];
    let iters = 5000usize;
    let (_, allocs, bytes, ns) = measure(|| {
        let mut s = StyleProps::default();
        for _ in 0..iters {
            for &(id, txt) in &inputs {
                s.set_dynamic(id, &StyleValue::Text(txt.into())).unwrap();
            }
        }
        s.mask.words[0]
    });
    let calls = iters * inputs.len();
    println!(
        "BENCH style_set_dynamic_50k: total_us={:.1} ns/call={:.1} allocs={allocs} bytes={bytes}",
        ns as f64 / 1000.0,
        ns as f64 / calls as f64,
    );

    let mut rel_tree = build_deep_tree(1023, true);
    let (_, r_allocs, r_bytes, r_ns) = measure(|| {
        for i in 0..50 {
            rel_tree.set_root_font_size(16.0 + (i % 5) as f32).unwrap();
        }
    });
    println!(
        "BENCH style_tree_resolve_rel_1023x50: total_us={:.1} us/pass={:.1} allocs/pass={:.1} bytes/pass={:.1}",
        r_ns as f64 / 1000.0,
        r_ns as f64 / 50.0 / 1000.0,
        r_allocs as f64 / 50.0,
        r_bytes as f64 / 50.0,
    );

    let mut plain_tree = build_deep_tree(1023, false);
    let noop_ops = [StyleOp::SetProp {
        id: 500,
        prop: PropId::Disabled,
        value: PropValue::Bool(false),
    }];
    let (_, p_allocs, p_bytes, p_ns) = measure(|| {
        for _ in 0..200 {
            plain_tree.apply(&noop_ops).unwrap();
        }
    });
    println!(
        "BENCH style_tree_apply_no_rel_1023x200: total_us={:.1} us/pass={:.1} allocs/pass={:.1} bytes/pass={:.1}",
        p_ns as f64 / 1000.0,
        p_ns as f64 / 200.0 / 1000.0,
        p_allocs as f64 / 200.0,
        p_bytes as f64 / 200.0,
    );

    let query_rows = StyleMask::of(StyleId::FontSize)
        .union(StyleMask::of(StyleId::TextColor))
        .union(StyleMask::of(StyleId::ColorScheme))
        .union(StyleMask::of(StyleId::LineHeight));
    let (_, q_allocs, q_bytes, q_ns) = measure(|| {
        let mut acc = 0usize;
        for _ in 0..20 {
            for id in 512..=1023 {
                let n = rel_tree.node(id).unwrap();
                let _ = n.computed(StyleId::ColorScheme);
                let _ = n.computed(StyleId::FontSize);
                let _ = n.computed(StyleId::TextColor);
                let _ = n.computed(StyleId::LineHeight);
                let st = n.computed_style(query_rows);
                acc += usize::from(st.mask.has(StyleId::TextColor));
            }
        }
        acc
    });
    println!(
        "BENCH style_tree_computed_512x20: total_us={:.1} allocs={q_allocs} bytes={q_bytes}",
        q_ns as f64 / 1000.0,
    );
    assert!(
        allocs <= 3 * iters,
        "{allocs} allocations for plain lengths"
    );
    assert!(
        r_allocs <= 4 * 50,
        "{r_allocs} allocations for relative rows"
    );
    assert!(
        p_allocs <= 1,
        "{p_allocs} allocations without relative rows"
    );
}

#[test]
fn style_tree_index_inheritance_select_and_zero_alloc_hot_paths() {
    // Mix dense IDs and sparse IDs (> 65536) in one tree.
    let sparse_id = 100_005u32;
    let mut tree = build_deep_tree(31, true);
    let mut sparse_style = StyleProps::default();
    sparse_style
        .set_dynamic(StyleId::PaddingTop, &StyleValue::Text("1em".into()))
        .unwrap();
    tree.apply(&[
        StyleOp::CreateView {
            id: sparse_id,
            node_type: NodeType::Text,
        },
        StyleOp::SetStyle {
            id: sparse_id,
            patch: Box::new(sparse_style),
        },
        StyleOp::SetProp {
            id: sparse_id,
            prop: PropId::TestId,
            value: PropValue::from("sparse-leaf"),
        },
        StyleOp::SetChildren {
            id: 3,
            children: vec![6, 7, sparse_id],
        },
    ])
    .unwrap();
    assert_eq!(tree.find_first_by_test_id("sparse-leaf"), Some(sparse_id));
    let sparse_node = tree.node(sparse_id).unwrap();
    assert_eq!(sparse_node.parent, Some(3));
    assert!(!sparse_node.is_root);
    // Node 3 has 1.25rem = 20px, so 1em on sparse_id is 20px.
    assert_eq!(
        sparse_node.style.padding_top,
        exact_kernel_style::style::Dimension::Points(20.0)
    );

    // Single-walk computed_style matches per-row computed() on every inherited row.
    let query = StyleMask::of(StyleId::FontSize)
        .union(StyleMask::of(StyleId::TextColor))
        .union(StyleMask::of(StyleId::ColorScheme))
        .union(StyleMask::of(StyleId::LineHeight))
        .union(StyleMask::of(StyleId::FontWeight))
        .union(StyleMask::of(StyleId::TextAlign));
    let computed = sparse_node.computed_style(query);
    for id in query.iter() {
        assert_eq!(computed.get(id), sparse_node.computed(id), "{id:?}");
    }

    // Non-relative incremental updates skip full relative walks (0 allocations).
    let mut bg = StyleProps::default();
    bg.set_dynamic(
        StyleId::BackgroundColor,
        &StyleValue::Text("#112233".into()),
    )
    .unwrap();
    let ops = [
        StyleOp::SetProp {
            id: 4,
            prop: PropId::Disabled,
            value: PropValue::Bool(true),
        },
        StyleOp::SetStyle {
            id: 4,
            patch: Box::new(bg),
        },
    ];
    // Seed the prop once so steady-state non-relative updates allocate nothing and skip relative walks.
    tree.apply(&ops).unwrap();
    let (_, allocs, _, _) = measure(|| {
        tree.apply(&ops).unwrap();
    });
    assert_eq!(allocs, 0, "non-relative apply must not walk or allocate");

    // Relative resolve on a moderate tree allocates nothing once document_style is initialized.
    tree.set_root_font_size(20.0).unwrap();
    assert_eq!(
        tree.node(sparse_id).unwrap().style.padding_top,
        exact_kernel_style::style::Dimension::Points(25.0)
    );
    let (_, rel_allocs, _, _) = measure(|| {
        tree.set_root_font_size(24.0).unwrap();
    });
    assert_eq!(rel_allocs, 0, "resolve_relative must use inline stack");
    assert_eq!(
        tree.node(sparse_id).unwrap().style.padding_top,
        exact_kernel_style::style::Dimension::Points(30.0)
    );

    // select_chosen parity across explicit value, collapsed-label fallback, disabled, and miss.
    let mut sel = StyleTree::new();
    sel.apply(&[
        StyleOp::CreateView {
            id: 1,
            node_type: NodeType::Control,
        },
        StyleOp::SetProp {
            id: 1,
            prop: PropId::Type,
            value: PropValue::from("select"),
        },
        StyleOp::CreateView {
            id: 2,
            node_type: NodeType::Text,
        },
        StyleOp::SetProp {
            id: 2,
            prop: PropId::SemanticTag,
            value: PropValue::from("option"),
        },
        StyleOp::SetProp {
            id: 2,
            prop: PropId::Disabled,
            value: PropValue::Bool(true),
        },
        StyleOp::SetProp {
            id: 2,
            prop: PropId::Text,
            value: PropValue::from("  First   Option "),
        },
        StyleOp::CreateView {
            id: 3,
            node_type: NodeType::Text,
        },
        StyleOp::SetProp {
            id: 3,
            prop: PropId::SemanticTag,
            value: PropValue::from("option"),
        },
        StyleOp::SetProp {
            id: 3,
            prop: PropId::Text,
            value: PropValue::from("  Second\t\nOption  "),
        },
        StyleOp::SetChildren {
            id: 1,
            children: vec![2, 3],
        },
        StyleOp::AttachRoot { id: 1 },
    ])
    .unwrap();
    assert_eq!(sel.select_chosen(1).unwrap().view, 3);
    sel.apply(&[StyleOp::SetProp {
        id: 1,
        prop: PropId::Value,
        value: PropValue::from("First Option"),
    }])
    .unwrap();
    let chosen = sel.select_chosen(1).unwrap();
    assert_eq!(chosen.view, 2);
    assert_eq!(chosen.label, "First Option");
    sel.apply(&[StyleOp::SetProp {
        id: 1,
        prop: PropId::Value,
        value: PropValue::from("missing"),
    }])
    .unwrap();
    assert_eq!(sel.select_chosen(1), None);
}

#[test]
fn calc_wide_mono_env_and_parsers_preserve_semantics_and_avoid_allocations() {
    use exact_kernel_style::mono_text::{
        AxisOffer, FromStyleRows, Monospace, Paragraph, TextRun, TextStyle,
    };
    use exact_kernel_style::style::env::{
        self, browser_css, root_font_readers, uses_env, Edge, Env,
    };
    use exact_kernel_style::style::space::RotateAxis;
    use exact_kernel_style::style::symbols::SymbolPalette;
    use exact_kernel_style::style::theme::{self, Kind};
    use exact_kernel_style::style::wide::{self, Colors, Holder, WideMark};
    use exact_kernel_style::style::{Comparison, Dimension};
    use exact_kernel_style::svg::TransformOrigin;
    use exact_kernel_style::timeline::{self, AnimationRange, AnimationTimeline};

    // Calc css serialization into a pre-sized buffer takes 0 allocations.
    let c = Comparison::from_css("clamp(10px, 50% - 8px + 2vw, 300px)").unwrap();
    let mut buf = String::with_capacity(64);
    let (_, css_allocs, _, _) = measure(|| {
        c.css(&mut buf);
    });
    assert_eq!(css_allocs, 0);
    assert_eq!(buf, "clamp(10px, 50% - 8px + 2vw, 300px)");

    // Browser CSS without region tokens takes 0 extra allocations.
    buf.clear();
    let (_, bcss_allocs, _, _) = measure(|| {
        browser_css(c.clone(), &mut buf);
    });
    assert_eq!(bcss_allocs, 0);
    assert_eq!(buf, "clamp(10px, 50% - 8px + 2vw, 300px)");

    // env::parse takes 0 allocations for safe-area insets.
    let (parsed_env, env_allocs, _, _) = measure(|| env::parse("env(safe-area-inset-bottom)"));
    assert_eq!(env_allocs, 0);
    assert_eq!(parsed_env, Ok(Some(Dimension::Env(Edge::Bottom, 0.0))));

    // Wide color parsing & schema-generated StyleProps::colors across ordinary, cold, rare buckets.
    let _holder = Holder::new();
    let w1 = wide::parse_wide("oklch(0.65 0.18 240)").unwrap();
    let w2 = wide::parse_wide("light-dark(oklch(0.7 0.15 120), #112233)").unwrap();
    let w3 = wide::parse_wide("color(display-p3 1 0.2 0.1)").unwrap();
    assert!(Holder::needed());
    let mut style = StyleProps::default();
    style.background_color = Some(w1);
    style.border_color_top = Some(w2);
    style.rare.outline_color = Some(w3);
    // Intentionally leave mask unset to prove bucket marking does not rely on mask bits.
    let mut mark = WideMark::default();
    style.colors(&mut mark);
    let mut expected = WideMark::default();
    expected.color(w1);
    expected.color(w2);
    expected.color(w3);
    assert_eq!(mark, expected);

    // Mono text measurement: 0 allocations on wrapped normal text and exact whitespace parity.
    let mono = Monospace::default();
    let para = Paragraph::from_style(&StyleProps::default());
    let run_style = TextStyle::from_style(&StyleProps::default());
    let runs = [TextRun {
        text: std::borrow::Cow::Borrowed("alpha beta gamma delta epsilon zeta"),
        style: run_style,
        inline: None,
        edges: Default::default(),
    }];
    let (m, mono_allocs, _, _) = measure(|| mono.measure(&runs, &para, AxisOffer::Definite(80.0)));
    assert_eq!(mono_allocs, 0);
    assert!(m.width > 0.0 && m.height > 0.0 && m.first_baseline.is_some());

    // Line clamp & collapsing whitespace & overflow-wrap: anywhere.
    let mut clamped_style = StyleProps::default();
    clamped_style.line_clamp = 2;
    clamped_style.overflow_wrap = exact_kernel_style::generated::OverflowWrap::Anywhere;
    let clamped_para = Paragraph::from_style(&clamped_style);
    let ws_runs = [TextRun {
        text: std::borrow::Cow::Borrowed("   one\t\ttwo\nthree   superlongwordwithoutspaces  "),
        style: run_style,
        inline: None,
        edges: Default::default(),
    }];
    let cm = mono.measure(&ws_runs, &clamped_para, AxisOffer::Definite(60.0));
    assert_eq!(cm.height, run_style.font_size * mono.line_height_em * 2.0);

    // uses_env / root_font_readers / theme / parsers parity.
    let mut plain = StyleProps::default();
    plain
        .set_dynamic(
            StyleId::BackgroundColor,
            &StyleValue::Text("#112233".into()),
        )
        .unwrap();
    assert!(!uses_env(&plain));
    assert!(root_font_readers(&plain).is_empty());
    plain
        .set_dynamic(StyleId::Width, &StyleValue::Text("min(10px, 2rem)".into()))
        .unwrap();
    assert!(uses_env(&plain));
    assert!(root_font_readers(&plain).has(StyleId::Width));

    let table = theme::kinded([
        ("brand", "#0066ff", false, Kind::Color, false),
        ("sp", "8px", false, Kind::Length, false),
    ]);
    let _scope = theme::bind(&table);
    let calc_miss = StyleValue::Text("calc(50% - 12px)".into());
    let (miss_val, miss_allocs, _, _) = measure(|| theme::measured(StyleId::Width, &calc_miss));
    assert_eq!(miss_val, None);
    assert_eq!(miss_allocs, 0);
    assert_eq!(
        theme::measured(StyleId::Width, &StyleValue::Text("calc(sp + 4px)".into())),
        Some(StyleValue::Text("calc((8px) + 4px)".into()))
    );
    assert_eq!(
        theme::typeface::family_key_of("\"Inter\", -apple-system, Serif"),
        "\"inter\",system-ui,serif"
    );

    timeline::link();
    assert_eq!(
        AnimationRange::parse("entry 10% exit 90%").unwrap().css(),
        "entry 10% exit 90%"
    );
    assert_eq!(
        AnimationTimeline::parse("scroll(root inline)")
            .unwrap()
            .css(),
        "scroll(root inline)"
    );
    assert_eq!(RotateAxis::parse("0 1 0").unwrap().css(), "y");
    assert_eq!(TransformOrigin::parse("top left").unwrap().css(), "0% 0%");
    assert_eq!(SymbolPalette::parse("#ff0000 #00ff00").unwrap().0.len(), 2);
    assert_eq!(StyleProps::default().hit_slop(&Env::default()), [0.0; 4]);
}
