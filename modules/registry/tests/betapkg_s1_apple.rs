//! Swift 6 conformance of the Beta Slice 1 Apple adapters to the slice protocols
//! `generate_swift6` emits from each package's schema (LLP 1172.008 E3).
//!
//! Each adapter is typechecked in one module with its generated stub, against an
//! `ExactModules` module emitted from `modules/apple-runtime`. The generated Kotlin
//! interfaces are written beside them for reading; `betapkg_s1_android` compiles them.
#![forbid(unsafe_code)]

use exact_module_schema::codegen::{generate_kotlin, generate_swift6};
use exact_module_schema::{
    ContentionPolicy, ExecutionAffinity, ModuleSchema, OperationDecl, TypeRef,
};
use std::path::{Path, PathBuf};
use std::process::Command;

const SIM_TARGET: &str = "arm64-apple-ios17.0-simulator";

struct AppleAdapter {
    dir: &'static str,
    slice: &'static str,
    swift: &'static [&'static str],
    schema: fn() -> ModuleSchema,
}

const ADAPTERS: &[AppleAdapter] = &[
    AppleAdapter {
        dir: "device",
        slice: "core",
        swift: &["swift/DeviceInfo.swift", "swift/ExactDevice.swift"],
        schema: exact_pkg_device::schema,
    },
    AppleAdapter {
        dir: "clipboard",
        slice: "core",
        swift: &["swift/ExactClipboard.swift"],
        schema: exact_pkg_clipboard::schema,
    },
    AppleAdapter {
        dir: "keyboard",
        slice: "core",
        swift: &["swift/ExactKeyboard.swift"],
        schema: exact_pkg_keyboard::schema,
    },
    AppleAdapter {
        dir: "local-server",
        slice: "loopback",
        swift: &["swift/ExactLocalServer.swift"],
        schema: exact_pkg_local_server::schema,
    },
];

fn modules_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("modules/")
        .to_path_buf()
}

fn scratch() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("betapkg-s1-generated");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn swiftc(args: &[&str]) -> Result<(), String> {
    let out = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "swiftc"])
        .args(args)
        .output()
        .map_err(|e| format!("xcrun: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

/// Emits the `ExactModules` runtime module the generated stubs import.
fn emit_runtime_module(out: &Path) {
    let source = modules_root().join("apple-runtime/ExactModules.swift");
    let module_path = out.join("ExactModules.swiftmodule");
    swiftc(&[
        "-emit-module",
        "-parse-as-library",
        "-module-name",
        "ExactModules",
        "-swift-version",
        "6",
        "-enable-library-evolution",
        "-target",
        SIM_TARGET,
        "-emit-module-path",
        module_path.to_str().unwrap(),
        source.to_str().unwrap(),
    ])
    .unwrap_or_else(|e| panic!("emitting ExactModules failed:\n{e}"));
}

/// Writes the generated stub for `schema` and typechecks it with the adapter in one module.
fn typecheck(adapter: &AppleAdapter, schema: &ModuleSchema, out: &Path) -> Result<(), String> {
    let generated = generate_swift6(schema, adapter.slice, "ExactModules")?;
    let pkg_out = out.join(adapter.dir);
    std::fs::create_dir_all(&pkg_out).unwrap();
    let stub = pkg_out.join(Path::new(&generated.relative_path).file_name().unwrap());
    std::fs::write(&stub, generated.content).unwrap();
    let pkg_dir = modules_root().join("packages").join(adapter.dir);
    let include = pkg_dir.join("swift/include");
    let mut args = vec![
        "-typecheck".to_string(),
        "-parse-as-library".into(),
        "-swift-version".into(),
        "6".into(),
        "-warnings-as-errors".into(),
        "-target".into(),
        SIM_TARGET.into(),
        "-I".into(),
        out.to_str().unwrap().into(),
    ];
    if include.is_dir() {
        args.extend(["-I".into(), include.to_str().unwrap().into()]);
    }
    args.push(stub.display().to_string());
    args.extend(
        adapter
            .swift
            .iter()
            .map(|name| pkg_dir.join(name).display().to_string()),
    );
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    swiftc(&refs)
}

fn write_kotlin_interfaces(out: &Path) {
    for adapter in ADAPTERS {
        let generated = generate_kotlin(&(adapter.schema)(), adapter.slice).unwrap();
        let pkg_out = out.join(adapter.dir);
        std::fs::create_dir_all(&pkg_out).unwrap();
        let path = pkg_out.join(Path::new(&generated.relative_path).file_name().unwrap());
        std::fs::write(path, generated.content).unwrap();
    }
}

/// The schema with one more operation in the adapter's slice, which no adapter implements.
fn with_unimplemented_operation(adapter: &AppleAdapter) -> ModuleSchema {
    let mut schema = (adapter.schema)();
    schema.operations.push(OperationDecl {
        name: "seededUnimplemented".into(),
        slice: adapter.slice.into(),
        affinity: ExecutionAffinity::Pool,
        sync_from_owner: false,
        args: vec![],
        result: TypeRef::Bool,
        errors: vec![],
        resources: vec![],
        coordinators: vec![],
        contention: ContentionPolicy::Queue,
        retain_lease_across_callbacks: false,
        callbacks: vec![],
        durable: None,
        grants: vec![],
        requires_user_activation: false,
        requires_foreground: false,
        doc: "An operation no adapter implements.".into(),
    });
    schema
}

#[test]
#[ignore = "needs xcrun and the iOS simulator SDK"]
fn swift_adapters_conform_to_generated_slice_protocols() {
    let out = scratch();
    write_kotlin_interfaces(&out);
    emit_runtime_module(&out);
    let mut failures = Vec::new();
    for adapter in ADAPTERS {
        match typecheck(adapter, &(adapter.schema)(), &out) {
            Ok(()) => println!("{}: conforms", adapter.dir),
            Err(e) => failures.push(format!("{}:\n{e}", adapter.dir)),
        }
    }
    println!("generated stubs: {}", out.display());
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// Seed: a schema operation the adapter lacks must fail the same typecheck.
#[test]
#[ignore = "needs xcrun and the iOS simulator SDK"]
fn seeded_unimplemented_operation_fails_swift_conformance() {
    let out = scratch().join("seeded");
    std::fs::create_dir_all(&out).unwrap();
    emit_runtime_module(&out);
    let mut accepted = Vec::new();
    for adapter in ADAPTERS {
        match typecheck(adapter, &with_unimplemented_operation(adapter), &out) {
            Ok(()) => accepted.push(adapter.dir),
            Err(e) => assert!(
                e.contains("does not conform") && e.contains("seededUnimplemented"),
                "{} failed for another reason:\n{e}",
                adapter.dir
            ),
        }
    }
    assert!(
        accepted.is_empty(),
        "accepted a missing operation: {accepted:?}"
    );
}
