use super::*;
use crate::build::swift_hooks::SwiftHooks;

fn links(hooks: SwiftHooks) -> String {
    let mut out = String::new();
    hooks.emit(&mut out);
    out
}

#[test]
fn seeded_image_api_hooks_refuse_missing_and_duplicate_declarations() {
    let source = include_str!("../../../include/Session.h");
    image_api_from(source, true).unwrap();
    let anchor = "void *exact_snapshot_create(void);";
    assert_eq!(source.matches(anchor).count(), 1);
    for seed in [
        source.replace(anchor, ""),
        source.replace(anchor, &anchor.repeat(2)),
    ] {
        assert!(image_api_from(&seed, true)
            .unwrap_err()
            .to_string()
            .contains("restore exactly one"));
    }
}

#[test]
fn image_snapshot_exports_follow_scene_admission() {
    for admission in [false, true] {
        let (header, swift) = image_api(admission).unwrap();
        for suffix in ["visit_titles", "title", "apply_measured"] {
            let name = format!("exact_images_snapshot_{suffix}");
            assert_eq!(header.contains(&name), admission);
            assert_eq!(swift.contains(&name), admission);
        }
        assert!(header.contains("exact_images_snapshot_visit_reorders"));
    }
}

#[test]
fn image_results_link_only_the_selected_callbacks() {
    for (binding, load, error) in [
        ("", false, false),
        ("load=done", true, false),
        ("error=failed", false, true),
        ("load=done error=failed", true, true),
    ] {
        let source = format!(
            r#"component App:
  state status = ""
  action done:
    status = "loaded"
  action failed(message: string):
    status = message
  view:
    column:
      image "symbol:star" {binding}
      text status
"#
        );
        let plan = contract::compile(&source).unwrap();
        let hooks = ImageEvents::select(&plan, true, false);
        let mut out = String::new();
        hooks.emit(&mut out);
        assert_eq!(out.contains("func notifyImageLoadedHook("), load);
        assert_eq!(out.contains("func notifyImageFailedHook("), error);
        assert_eq!(out.contains("ImageLoadHost"), load || error);
        assert!(!ImageEvents::select(&plan, false, true).any());
        assert!(ImageEvents::select(&plan, true, true).error);
        if error {
            assert!(
                CapturedInputs::for_plan(&plan, false, false, false, false)
                    .unwrap()
                    .shown
            );
        }
    }
}

#[test]
fn image_data_decoder_follows_the_image_source() {
    for (expression, selected) in [
        (r#""assets/card.png""#, false),
        (r#""https://cdn.example/photo""#, false),
        (r#""symbol:star""#, false),
        (r#""data:image/png,raw""#, false),
        (r#""data:image/svg+xml;base64,AA==""#, false),
        (r#""data:image/png;base64,AA==""#, true),
        (r#"" DATA:IMAGE/GIF;BASE64,AA== ""#, true),
        (r#"`https://cdn.example/${body}`"#, false),
        (r#"`data:image/webp;base64,${body}`"#, true),
        (
            r#"body == "" ? "assets/photo.jpg" : "data:image/jpeg;base64,AA==""#,
            true,
        ),
    ] {
        let source = format!(
            r#"component App:
  state body = ""
  view:
    column:
      text body
      image ({expression})
"#
        );
        let plan = contract::compile(&source).unwrap();
        let out = links(SwiftHooks {
            images: true,
            image_data: uses_image_data(&plan),
            ..Default::default()
        });
        assert_eq!(
            out.contains("Data(base64Encoded:"),
            selected,
            "{expression}"
        );
    }
}

#[test]
fn scroll_image_and_raster_hooks_are_independent() {
    let rebalance = "@MainActor @inline(__always) func notifyScrollRebalanceImages(_ view: SessionView) { view.scheduleImagePriorityRebalance() }";
    for (row_recycle, pager) in [(false, false), (true, false), (true, true)] {
        for (images, appearance) in [(false, false), (true, false), (false, true), (true, true)] {
            for image_companion in [false, true] {
                let out = links(SwiftHooks {
                    images,
                    appearance,
                    row_recycle,
                    image_companion,
                    snap: pager,
                    scroll: pager,
                    row_raster: pager,
                    ..Default::default()
                });
                let nearby = images && row_recycle && image_companion;
                for (name, selected) in [
                    ("startNearbyImagesHook(", nearby),
                    ("renewNearbyImagesHook(", nearby),
                    ("exact_images_ahead(", nearby),
                    ("func notifyScrollRebalanceImages(", images && appearance),
                    ("func rebalanceImagePriorities(", images && row_recycle),
                    ("RowRasterHost.setScrollerActive(", pager),
                ] {
                    assert_eq!(out.matches(name).count(), usize::from(selected), "{name}");
                }
                assert_eq!(out.contains(rebalance), images && appearance);
            }
        }
    }
}

#[test]
fn image_load_hooks_ignore_iframes_and_unbound_images() {
    // An iframe load handler must not pull in image callbacks.
    let plain_image = contract::compile(
        "component App\n  view\n    column\n      image \"symbol:star\" aria-label=\"Star\"\n",
    )
    .unwrap();
    assert!(!plan_uses_image_load(&plain_image));

    let iframe_load = contract::compile(
        "component App\n  state ok = false\n  action loaded\n    ok = true\n  view\n    column\n      iframe src=\"/deck\" load=loaded\n      image \"symbol:star\" aria-label=\"Star\"\n",
    )
    .unwrap();
    assert!(!plan_uses_image_load(&iframe_load));

    for app in ["hello", "caltrain"] {
        let plan = contract::compile_path(&crate::root().join(format!("apps/{app}/app.contract")))
            .unwrap();
        assert!(
            !plan_uses_image_load(&plan),
            "P9: apps/{app} must not select ImageLoad.swift"
        );
    }

    let image_with_load = contract::compile(
        "component App\n  state shown = false\n  action onLoaded\n    shown = true\n  view\n    column\n      image \"symbol:star\" load=onLoaded aria-label=\"Star\"\n      text (shown ? \"loaded\" : \"pending\")\n",
    )
    .unwrap();
    assert!(plan_uses_image_load(&image_with_load));

    for (plan, selected) in [
        (&plain_image, false),
        (&iframe_load, false),
        (&image_with_load, true),
    ] {
        let out = links(SwiftHooks {
            images: true,
            image_events: ImageEvents::select(plan, true, false),
            ..Default::default()
        });
        for hook in [
            "syncImageLoadSourceHook",
            "notifyImageLoadedHook",
            "resetImageLoadHook",
            "resumeImageLoadHost",
            "closeImageLoadHost",
        ] {
            if selected {
                assert!(out.contains(&format!("func {hook}(")), "{hook}");
            } else {
                assert!(!out.contains(hook), "{hook}");
            }
        }
        assert_eq!(out.contains("ImageLoadHost.notify("), selected);
        assert_eq!(out.contains("ImageLoadHost"), selected);
    }
}

#[test]
fn images_select_native_extension_and_symbol_colors_independently() {
    for attr in [
        "",
        " decoding=\"sync\"",
        " -exact-symbol-rendering=\"multicolor\"",
        " -exact-safe-area-extend=\"top start end\"",
    ] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    image \"symbol:star\"{attr}\n"
        ))
        .unwrap();
        let links = links(SwiftHooks {
            images: true,
            image_edges: uses_edges(&plan),
            symbol_paint: uses_symbol_paint(&plan),
            ..SwiftHooks::default()
        });
        assert_eq!(
            links.contains("nativeSymbolInk"),
            attr.contains("symbol-rendering")
        );
        assert_eq!(
            links.contains("UIBackgroundExtensionView()"),
            attr.contains("extend")
        );
    }
}
