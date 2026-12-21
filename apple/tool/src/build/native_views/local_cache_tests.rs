use super::*;

#[test]
fn seeded_mac_provider_emits_the_module_with_the_object_when_supported() {
    let flag = "-no-emit-module-separately-wmo";
    let flags = |sdk, help| development_flags(sdk, Path::new("cache"), help);
    assert_eq!(
        flags("macosx", "-no-emit-module-separately-wmo-other"),
        ["-Onone"]
    );
    assert_eq!(flags("iphonesimulator", flag), ["-Osize"]);
    assert_eq!(flags("macosx", flag), ["-Onone", flag]);
}

#[cfg(unix)]
#[test]
fn private_imports_keep_the_simulator_graph_in_the_product() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("modules/apple");
    let out = temp.path().join("product");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir(&out).unwrap();
    fs::write(out.join("Scene.h"), "#pragma once").unwrap();
    let provider = root.join("Provider.swift");
    fs::write(&provider, "struct Example {}").unwrap();
    let packages = Packages {
        legacy: vec![provider.clone()],
        legacy_root: Some(root.clone()),
        ..Default::default()
    };
    let jobs = || packages.simulator_jobs(&out, "dev.exact.fixture").unwrap();
    assert!(jobs().is_some());
    for private in ["SDK", "Frameworks"] {
        let path = root.join(private);
        fs::create_dir(&path).unwrap();
        assert!(jobs().is_none());
        fs::remove_dir(path).unwrap();
    }
    for capture in ["#filePath", "#file", "#sourceLocation()"] {
        fs::write(&provider, capture).unwrap();
        assert!(jobs().is_none());
    }
}
