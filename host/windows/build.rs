//! Native builds compile the hardware tally's HLSL once (LLP 1197 D4).
#[cfg(all(windows, feature = "quads"))]
#[path = "src/win32/compiler.rs"]
mod compiler;

mod manifest;

fn main() {
    manifest::main();
    #[cfg(feature = "sheet")]
    script(
        "../../apps/sheet",
        "sheet",
        &["tableText".to_owned()],
        &["calculate".to_owned()],
    );
    #[cfg(feature = "files")]
    {
        let source = include_str!("../../apps/files/app.contract");
        println!("cargo:rerun-if-changed=../../apps/files/app.contract");
        let plan = contract::compile(source).expect("compile Files");
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        std::fs::write(out.join("files.plan"), plan.encode()).expect("write Files plan");
    }
    println!("cargo:rustc-check-cfg=cfg(exact_baked_quads)");
    println!("cargo:rerun-if-changed=src/win32/quads.hlsl");
    #[cfg(all(windows, feature = "quads"))]
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        let (vertex, pixel) = compiler::programs().expect("compile the Win32 tally shaders");
        std::fs::write(out.join("vertex.dxbc"), vertex).expect("write the vertex shader");
        std::fs::write(out.join("pixel.dxbc"), pixel).expect("write the pixel shader");
        println!("cargo:rustc-cfg=exact_baked_quads");
    }
}

#[cfg(feature = "sheet")]
fn script(dir: &str, name: &str, native: &[String], exports: &[String]) {
    use exact_js_ts_build::{app_bytecode, BuildMode};
    use std::{fs, path::Path};
    println!("cargo:rerun-if-changed={dir}");
    println!("cargo:rerun-if-env-changed=EXACT_TS_TOOLS_DIR");
    let input = Path::new(dir);
    let text = fs::read_to_string(input.join("app.contract")).expect("read Contract");
    let plan = contract::compile(&text).expect("compile Contract");
    let types = contract::typescript_exporting(&plan, None, native).expect("generate declarations");
    let code = app_bytecode(input, &types, exports, BuildMode::Release).expect("build app.ts");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    fs::write(out.join(format!("{name}.plan")), plan.encode()).expect("write plan");
    fs::write(out.join(format!("{name}.ibc")), code).expect("write bytecode");
}
