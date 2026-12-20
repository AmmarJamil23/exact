//! A platform package uses only the public baker and hosted world interfaces.
use exact_game_bake::{bake_platform, BakeSpec, CapturedModule, RendererKind};
use exact_game_greybox::{host, hosted_with_bundle_for, Args};
use exact_game_host::{Format, ViewFacts, World};
use exact_gpu_device::{Capabilities, ShaderKey};
use exact_gpu_manifest::{sha256, vertex_layouts_digest};
use std::collections::BTreeSet;

const CAPS: Capabilities = Capabilities(0);
const FORMAT: Format = Format::Rgba8Unorm;

// The test device takes a target byte and one instruction per layout.
fn compile(modules: &[CapturedModule]) -> Result<Vec<u8>, String> {
    let mut code = vec![7];
    for module in modules {
        for layout in &module.layouts {
            code.extend(module.key.0);
            code.extend(vertex_layouts_digest(layout));
        }
    }
    Ok(code)
}

fn validate(code: &[u8]) -> Result<BTreeSet<(ShaderKey, [u8; 32])>, String> {
    let instructions = code.strip_prefix(&[7]).ok_or("wrong device")?;
    let (rows, tail) = instructions.as_chunks::<64>();
    if !tail.is_empty() {
        return Err("partial instruction".into());
    }
    Ok(rows
        .iter()
        .map(|row| {
            let (key, layout) = row.split_at(32);
            (
                ShaderKey(key.try_into().unwrap()),
                layout.try_into().unwrap(),
            )
        })
        .collect())
}

#[test]
fn seeded_greybox_platform_shader_failures_precede_drawing() {
    let spec = BakeSpec {
        name: "greybox",
        renderer: RendererKind::ForPost,
        producers: host::producers,
        make_world: |caps, eager| {
            assert_eq!(caps, CAPS);
            hosted_with_bundle_for(Args::default(), None, caps, eager)
        },
        view: ViewFacts {
            points: [272.; 2],
            scale: 1.,
            safe: [0.; 4],
        },
        frames: 1,
        period_ns: 16_666_667,
        probes: &[],
        compute_shaders: None,
        render_shaders: None,
    };
    let (mut bundle, digest) = bake_platform(&spec, CAPS, FORMAT, compile, validate).unwrap();
    assert_eq!(sha256(&bundle), digest);
    let bgra = BakeSpec {
        producers: |renderer| {
            assert_eq!(renderer.target_format(), Format::Bgra8Unorm);
            host::producers(renderer);
        },
        ..spec
    };
    bake_platform(&bgra, CAPS, Format::Bgra8Unorm, compile, validate).unwrap();
    let load = |bytes: &[u8], device| {
        hosted_with_bundle_for(Args::default(), Some(bytes), CAPS, false)
            .unwrap()
            .with_bundle_sha256(digest)
            .shaders(FORMAT, 1, &mut |code| {
                if code.first() != Some(&device) {
                    return Err("wrong device".into());
                }
                validate(code).map(drop)
            })
    };
    load(&bundle, 7).unwrap();
    assert_eq!(load(&bundle, 8).unwrap_err().0, "wrong device");
    *bundle.last_mut().unwrap() ^= 1;
    assert!(load(&bundle, 7).unwrap_err().0.contains("SHA-256"));
    let incomplete = |modules: &[CapturedModule]| compile(&modules[1..]);
    assert!(bake_platform(&spec, CAPS, FORMAT, incomplete, validate)
        .unwrap_err()
        .contains("layout"));
    let wrong = |modules: &[CapturedModule]| {
        let mut code = compile(modules)?;
        code[0] = 8;
        Ok(code)
    };
    assert_eq!(
        bake_platform(&spec, CAPS, FORMAT, wrong, validate).unwrap_err(),
        "wrong device"
    );
}
