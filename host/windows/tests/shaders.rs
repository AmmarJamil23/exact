//! The native tally ships its shader programs and no compiler (LLP 1197 D4).
#![cfg(all(windows, feature = "quads", exact_baked_quads))]

#[test]
fn seeded_native_tally_embeds_both_shaders_without_runtime_compilation() {
    let exe = std::fs::read(env!("CARGO_BIN_EXE_exact-windows")).unwrap();
    let contains = |needle: &[u8]| exe.windows(needle.len()).any(|part| part == needle);
    assert!(!contains(b"D3DCompile\0"), "runtime compiler import");
    let output = std::path::Path::new(env!("OUT_DIR"));
    let vertex = std::fs::read(output.join("vertex.dxbc")).unwrap();
    let pixel = std::fs::read(output.join("pixel.dxbc")).unwrap();
    assert_ne!(vertex, pixel);
    for code in [vertex, pixel] {
        assert!(code.starts_with(b"DXBC"));
        assert!(contains(&code));
    }
}
