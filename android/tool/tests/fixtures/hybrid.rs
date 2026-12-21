pub(crate) fn build_zip(entries: &[(&str, &[u8], u16)], signed: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut records = Vec::new();
    for &(name, data, method) in entries {
        let offset = out.len() as u32;
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&[0u8; 8]);
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        let mut central = Vec::new();
        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&[0u8; 8]);
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
        records.push(central);
    }
    if signed {
        let block_size = 32u64;
        out.extend_from_slice(&block_size.to_le_bytes());
        out.extend_from_slice(&[0u8; 8]);
        out.extend_from_slice(&block_size.to_le_bytes());
        out.extend_from_slice(b"APK Sig Block 42");
    }
    let cd_offset = out.len() as u32;
    let cd_start = out.len();
    for rec in &records {
        out.extend_from_slice(rec);
    }
    let cd_size = (out.len() - cd_start) as u32;
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&(records.len() as u16).to_le_bytes());
    out.extend_from_slice(&(records.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

pub(crate) fn compile_android_plan_bytes(source: &str) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("app.contract");
    std::fs::write(&entry, source).unwrap();
    std::fs::write(
        dir.path().join("app.json"),
        r#"{"app":{"id":"com.exact.test","name":"Test"}}"#,
    )
    .unwrap();
    match contract::compile_path_ported_for_target(&entry, "android").unwrap() {
        contract::PortCompiled::Ordinary(plan, _) => plan.encode(),
        contract::PortCompiled::Collection(_) => panic!("expected ordinary plan"),
    }
}

pub(crate) fn minimal_plan_bytes() -> &'static [u8] {
    static PLAN: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    PLAN.get_or_init(|| {
        compile_android_plan_bytes("component App:\n  view:\n    main:\n      text(\"Hello\")\n")
    })
    .as_slice()
}
