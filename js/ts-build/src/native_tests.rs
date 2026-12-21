use super::*;

#[test]
fn staged_content_and_compiler_inputs_control_reuse_across_roots() {
    let dir = tempfile::tempdir().unwrap();
    let paths = [dir.path().join("one"), dir.path().join("two")];
    for app in &paths {
        fs::create_dir(app).unwrap();
        fs::write(
            app.join("app.ts"),
            "import {name} from './data'; export function title(){return name}",
        )
        .unwrap();
        fs::write(app.join("data.ts"), "export const name='one'").unwrap();
    }
    let tools = Tools {
        bundler: dir.path().join("bundler"),
        checker: dir.path().join("checker"),
    };
    fs::write(&tools.bundler, "b").unwrap();
    fs::write(&tools.checker, "c").unwrap();
    let mut req = BuildRequest {
        app_dir: &paths[0],
        entry_file: "app.ts",
        contract_dts: "a",
        expected_sources: &[],
        dep_root: None,
        grants: Default::default(),
        mode: BuildMode::Development {
            skip_typecheck: false,
        },
    };
    let inputs = |r: &BuildRequest, env: &PublicEnv, actor| {
        key(&tools, r, &snapshot::copy(r).unwrap(), env, actor).unwrap()
    };
    let empty = PublicEnv::default();
    let fingerprint = |r: &BuildRequest| inputs(r, &empty, false);
    let original = fingerprint(&req);
    assert_ne!(inputs(&req, &empty, true), original);
    let setting = |value: &str| {
        PublicEnv::for_app(
            std::collections::BTreeMap::from([("URL".into(), Some(value.into()))]),
            [],
        )
    };
    assert_ne!(
        inputs(&req, &setting("one"), false),
        inputs(&req, &setting("two"), false)
    );
    let reads = PublicEnv::for_app(Default::default(), ["URL".into()]);
    assert_ne!(inputs(&req, &reads, false), original);
    req.app_dir = &paths[1];
    assert_eq!(fingerprint(&req), original);
    let change = |p: &Path, s: &str| {
        fs::write(p, s).unwrap();
        fs::File::options()
            .write(true)
            .open(p)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH)
            .unwrap();
    };
    let data = paths[1].join("data.ts");
    change(&data, "export const name='two'");
    assert_ne!(fingerprint(&req), original);
    change(&data, "export const name='one'");
    assert_eq!(fingerprint(&req), original);
    req.contract_dts = "b";
    assert_ne!(fingerprint(&req), original);
    req.contract_dts = "a";
    req.mode = BuildMode::Development {
        skip_typecheck: true,
    };
    assert_ne!(fingerprint(&req), original);
    req.mode = BuildMode::Development {
        skip_typecheck: false,
    };
    change(&tools.checker, "d");
    assert_ne!(fingerprint(&req), original);
    change(&tools.checker, "c");
    change(&dir.path().join("lib.dom.d.ts"), "declarations");
    assert_ne!(fingerprint(&req), original);
}
