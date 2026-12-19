#[cfg(target_os = "macos")]
#[test]
fn document_regions_and_clipped_scroll_width_prevent_sideways_travel() {
    use exact_apple_tool::root;
    use std::{fs, path::Path, process::Command};

    let apple = root().join("apple");
    let app_src = fs::read_to_string(apple.join("swift/App.swift")).unwrap();
    let fold_src = fs::read_to_string(apple.join("swift/FoldHost.swift")).unwrap();
    let viewport_src = fs::read_to_string(apple.join("swift/Viewport.swift")).unwrap();
    let applier_src = fs::read_to_string(apple.join("swift/Applier.swift")).unwrap();

    // P9: viewLayoutMarginsDidChange must stay guarded inside #if VIEWPORT.
    let vp_block = &app_src[app_src.find("  #if VIEWPORT\n").unwrap()..];
    let margin_method = &vp_block[vp_block
        .find("    override func viewLayoutMarginsDidChange()")
        .unwrap()..];
    let (margin_method, _) = margin_method
        .split_once("\n    override func viewWillTransition(")
        .unwrap();

    let extents = &applier_src[applier_src.find("    func preGrowScrollExtents").unwrap()..];
    let (extents, after_extents) = extents.split_once("\n  #endif\n}").unwrap();
    let refit_end = after_extents.find("\n#endif\n").unwrap();
    let refit = &after_extents[..refit_end + "\n#endif\n".len()];

    let sdk_out = Command::new("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .output()
        .unwrap();
    assert!(sdk_out.status.success());
    let sdk = String::from_utf8(sdk_out.stdout).unwrap().trim().to_owned();
    let ios_support = Path::new(&sdk).join("System/iOSSupport");
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    let target = format!("{arch}-apple-ios26.0-macabi");
    let fold_continuous = apple.join("swift/FoldContinuous.swift");

    let run_variant = |name: &str,
                       fold: &str,
                       viewport: &str,
                       ext: &str,
                       rf: &str,
                       margin_cb: &str|
     -> (bool, String) {
        let dir = tempfile::tempdir().unwrap();
        let fold_path = dir.path().join("FoldHost.swift");
        let vp_path = dir.path().join("Viewport.swift");
        let ext_path = dir.path().join("ScrollExtents.swift");
        let main_path = dir.path().join("ProbeMain.swift");
        let bin = dir.path().join(name);
        fs::write(&fold_path, fold).unwrap();
        fs::write(&vp_path, viewport).unwrap();
        fs::write(
            &ext_path,
            format!(
                "import UIKit\nclass ScreenController: UIViewController {{\n  func fitViewport(_: SessionView, cover _: Bool) {{}}\n  #if VIEWPORT\n{margin_cb}\n  #endif\n}}\nextension SessionView {{\n  #if SCROLL\n{ext}\n  #endif\n}}\n{rf}"
            ),
        )
        .unwrap();
        fs::write(&main_path, include_str!("ScrollRegionsProbe.swift")).unwrap();

        let build = Command::new("xcrun")
            .args([
                "swiftc",
                "-parse-as-library",
                "-sdk",
                &sdk,
                "-target",
                &target,
                "-DSCROLL",
                "-DVIEWPORT",
            ])
            .arg("-Fsystem")
            .arg(ios_support.join("System/Library/Frameworks"))
            .arg("-L")
            .arg(ios_support.join("usr/lib"))
            .arg(&fold_path)
            .arg(&fold_continuous)
            .arg(&vp_path)
            .arg(&ext_path)
            .arg(&main_path)
            .arg("-o")
            .arg(&bin)
            .output()
            .unwrap();
        assert!(
            build.status.success(),
            "swiftc failed for {name}:\n{}",
            String::from_utf8_lossy(&build.stderr)
        );
        let out = Command::new(&bin).output().unwrap();
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        (out.status.success(), combined)
    };

    // Paired W1 seeds: each regression must fail with the exact diagnostic.
    let seed_fold = fold_src.replacen(
        "Self.sampleRegions(of: up.first { $0.next is UIViewController } ?? view, in: view)",
        "Self.sampleRegions(of: view)",
        1,
    );
    assert_ne!(seed_fold, fold_src);

    let seed_app_margin = margin_method.replacen("view.setNeedsLayout()", "", 1);
    assert_ne!(seed_app_margin, margin_method);

    let seed_ext = extents.replacen(
        "if fitWidth && raw.width <= owner.frame.width { size.width = min(raw.width, width) }",
        "if fitWidth && (row?.width ?? 0) == 0 && raw.width <= owner.frame.width { size.width = min(raw.width, width) }",
        1,
    );
    assert_ne!(seed_ext, extents);

    let seed_vp = viewport_src.replacen(
        "next.replace(old, on: scroll)\n        let after = scroll.adjustedContentInset\n        if after != before || marginChanged {\n          refitScrollSize(self, scroll, id, shrinkOnly: false)\n        }",
        "next.replace(old, on: scroll)",
        1,
    );
    assert_ne!(seed_vp, viewport_src);

    let seed_adj = viewport_src.replacen(
        "refitScrollSize(host, self, id, shrinkOnly: true)",
        "_ = (host, id)",
        1,
    );
    assert_ne!(seed_adj, viewport_src);

    let seed_pregrow = extents.replacen(
        "if fitWidth && raw.width <= owner.frame.width { size.width = min(raw.width, width) }",
        "if fitWidth { size.width = raw.width <= owner.frame.width ? min(raw.width, width) : raw.width }",
        1,
    );
    assert_ne!(seed_pregrow, extents);

    let variants: [(&str, &str, &str, &str, &str, &str, bool, &str); 7] = [
        (
            "clean",
            &fold_src,
            &viewport_src,
            extents,
            refit,
            margin_method,
            true,
            "SCROLL_WIDTH_AND_REGIONS_OK",
        ),
        (
            "seed_fold",
            &seed_fold,
            &viewport_src,
            extents,
            refit,
            margin_method,
            false,
            "controller document margins lost",
        ),
        (
            "seed_app_margin",
            &fold_src,
            &viewport_src,
            extents,
            refit,
            &seed_app_margin,
            false,
            "viewLayoutMarginsDidChange did not schedule layout",
        ),
        (
            "seed_clipped_width",
            &fold_src,
            &viewport_src,
            &seed_ext,
            refit,
            margin_method,
            false,
            "clipped horizontal extent gained sideways travel",
        ),
        (
            "seed_late_inset",
            &fold_src,
            &seed_vp,
            extents,
            refit,
            margin_method,
            false,
            "removing horizontal inset did not restore port width",
        ),
        (
            "seed_adjusted_inset",
            &fold_src,
            &seed_adj,
            extents,
            refit,
            margin_method,
            false,
            "adjustedContentInsetDidChange left sideways travel",
        ),
        (
            "seed_pregrow_overflow",
            &fold_src,
            &viewport_src,
            &seed_pregrow,
            refit,
            margin_method,
            false,
            "refitScrollSize undid pre-grown overflowing width",
        ),
    ];

    // Spread independent swiftc builds across CPU cores (TESTING.md).
    std::thread::scope(|scope| {
        let handles: Vec<_> = variants
            .iter()
            .map(|&(name, fold, vp, ext, rf, mcb, expect_ok, needle)| {
                scope.spawn(move || (name, expect_ok, needle, run_variant(name, fold, vp, ext, rf, mcb)))
            })
            .collect();
        for handle in handles {
            let (name, expect_ok, needle, (ok, out)) = handle.join().unwrap();
            assert_eq!(ok, expect_ok, "{name} unexpected exit status:\n{out}");
            assert!(
                out.contains(needle),
                "{name} missing diagnostic {needle:?}:\n{out}"
            );
        }
    });
}
