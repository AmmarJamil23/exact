use super::super::SwiftHooks;

fn links(hooks: SwiftHooks) -> String {
    let mut out = String::new();
    hooks.emit(&mut out);
    out
}

#[test]
fn row_raster_hooks_are_absent_unless_opted_in() {
    let list = || SwiftHooks {
        row_recycle: true,
        ..SwiftHooks::default()
    };
    let default_list = links(list());
    assert!(
        !default_list.contains("RowRasterHost"),
        "default list apps stay off row raster until opted in (P9)"
    );

    let raster = || SwiftHooks {
        row_raster: true,
        ..list()
    };
    let opted_in = links(SwiftHooks {
        images: true,
        ..raster()
    });
    assert_eq!(
        opted_in.matches("RowRasterHost.setScrollerActive(").count(),
        1
    );
    assert!(opted_in
        .contains("RowRasterHost.setScrollerActive(view, scrollId: scrollId, active: active)"));
    assert!(opted_in.contains("RowRasterHost.attached(to: view)?.retireScroller(id)"));
    assert!(opted_in.contains("RowRasterHost.prepareApply("));
    assert!(opted_in.contains("RowRasterHost.detach(from: view)"));
    assert!(opted_in.contains("coordinateImageDecodedBudget"));
    assert!(opted_in.contains("trimImageDecodedCache"));

    let typo = links(SwiftHooks {
        typography: true,
        ..raster()
    });
    assert!(typo.contains("row.family <= 2 || row.family == 5 || row.family == 6"));
    assert!(typo.contains("let mono = row.family == 5 || row.family == 6"));
    assert!(typo.contains("row.whitespace <= 4"));
    assert!(typo.contains("row.hyphens != SceneKernelHyphens.auto.rawValue"));
    assert!(typo.contains("whiteSpace: UInt8(row.whitespace)"));
    assert!(!typo.contains("row.family <= 4"));
    assert!(!typo.contains("monospace: row.family == 4"));
    assert!(!typo.contains("rowRasterHeadingSpec"));

    let full = links(SwiftHooks {
        heading: true,
        text_styles: true,
        typography: true,
        images: true,
        ..raster()
    });
    assert!(full.contains("func rowRasterHeadingTableMask(_: Snapshot.Type) -> UInt64"));
    assert!(full.contains("return (h.size, h.weight)"));
    assert!(full.contains("guard fit <= 3 else { return nil }"));
    assert!(full.contains("cachedRemoteLoaded(url: url, pixels: pixels, fit: fit, scale: scale)"));
    assert!(full.contains(
        "loadRemoteForRaster(url, pixels: asset.pixels, fit: asset.fit, scale: asset.scale, priority: priority"
    ));
    assert!(full.contains("rowRasterReportNaturalSize("));
    assert!(full.contains("rowRasterUpdateAssetPriority("));
    assert!(full.contains("Exact refused image:"));

    let heading_no_styles = links(SwiftHooks {
        heading: true,
        text_styles: false,
        ..raster()
    });
    assert!(heading_no_styles.contains("return (h.size, h.weight >= 600 ? 700 : 400)"));
}

#[test]
fn launch_hooks_use_transport_app_delegate_and_delivery_hooks_transfer_single_open_1240_002() {
    let release_transport = super::super::launch_hooks(false, false, true, false, false);
    assert!(release_transport.contains("typealias LaunchAppDelegate = TransportAppDelegate"));
    assert!(!release_transport.contains("class LaunchAppDelegate"));

    let release_plain = super::super::launch_hooks(false, false, false, false, false);
    assert!(release_plain.contains("typealias LaunchAppDelegate = UIResponder"));
    assert!(!release_plain.contains("TransportAppDelegate"));
    assert!(release_plain.contains("func observeLaunchForeground(_ screen: ScreenController) {}"));
    // Leave the foreground hook to `LaunchObservation.swift` when launch marks are on
    let marked = super::super::launch_hooks(true, false, true, false, true);
    assert!(!marked.contains("observeLaunchForeground"));

    let deliv = links(SwiftHooks {
        delivery: super::super::DeliveryHooks::View,
        ..SwiftHooks::default()
    });
    assert!(deliv.contains("func prepareScreenDeliveryPlan(_ screen: ScreenController) -> Data?"));
    assert!(deliv.contains("DeliveryHost.transfer(from: screen, to: view)"));
}

#[test]
fn worker_engine_disqualifies_incompatible_companion_features() {
    let dir = std::path::Path::new(".");
    // Baseline eligible release device core virtualized list app enables worker engine.
    assert!(super::worker_engine_enabled(
        true, false, false, true, true, false, false, false, false, false, false, false, false,
        dir,
    ));
    // Eligible release device core translate + clock app enables worker engine too.
    assert!(super::worker_engine_enabled(
        false, true, true, true, true, false, false, false, false, false, false, false, false, dir,
    ));
    // Each incompatible companion feature (`field`, `ibex_carrier`, `tier2`, `worlds`)
    // must fail-closed to false so `*mut WorkerSession` is never cast to `*mut Session`.
    assert!(!super::worker_engine_enabled(
        true, false, false, true, true, false, false, true, false, false, false, false, false, dir,
    ));
    assert!(!super::worker_engine_enabled(
        true, false, false, true, true, false, false, false, true, false, false, false, false, dir,
    ));
    assert!(!super::worker_engine_enabled(
        true, false, false, true, true, false, false, false, false, true, false, false, false, dir,
    ));
    assert!(!super::worker_engine_enabled(
        true, false, false, true, true, false, false, false, false, false, true, false, false, dir,
    ));
}
