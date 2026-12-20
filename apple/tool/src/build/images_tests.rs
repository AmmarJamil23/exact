use super::*;
use crate::build::swift_hooks::SwiftHooks;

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
        let mut links = String::new();
        SwiftHooks {
            images: true,
            image_data: uses_image_data(&plan),
            ..Default::default()
        }
        .emit(&mut links);
        assert_eq!(
            links.contains("Data(base64Encoded:"),
            selected,
            "{expression}"
        );
    }
}

#[test]
fn pager_and_photo_callbacks_follow_their_own_inputs() {
    let rebalance = "@MainActor @inline(__always) func notifyScrollRebalanceImages(_ view: SessionView) { view.scheduleImagePriorityRebalance() }";
    let switches = [(false, false), (true, false), (false, true), (true, true)];
    for (images, appearance) in switches {
        for (row_recycle, image_companion) in switches {
            for snap in [false, true] {
                let mut links = String::new();
                SwiftHooks {
                    images,
                    appearance,
                    row_recycle,
                    image_companion,
                    snap,
                    ..Default::default()
                }
                .emit(&mut links);
                let nearby = images && row_recycle && image_companion;
                for (fragment, wanted) in [
                    ("startNearbyImagesHook(", nearby),
                    ("renewNearbyImagesHook(", nearby),
                    ("exact_images_ahead(", nearby),
                    ("func notifyScrollRebalanceImages(", images && appearance),
                    (rebalance, images && appearance),
                    ("struct SnapAreas {", snap),
                    ("typealias SnapScrollBase = ", snap),
                    // UIKit's full-page check belongs only in Snap.swift.
                    ("func pagesByWidth(", false),
                ] {
                    assert_eq!(
                        links.matches(fragment).count(),
                        usize::from(wanted),
                        "{fragment}"
                    );
                }
            }
        }
    }
}
