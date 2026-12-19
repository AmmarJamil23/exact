use super::*;
use exact_game_render_core::Blend;

/// Adds a filtered halo around pixels whose brightest channel exceeds the threshold.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Bloom {
    /// Brightest input channel that contributes no halo.
    #[hint(0.0..=8.0, step = 0.01, group = "bloom")]
    pub threshold: f32,
    /// Gain applied to the halo before it is added to the input.
    #[hint(0.0..=4.0, step = 0.01, group = "bloom")]
    pub intensity: f32,
    /// Spread in percent of the view height.
    #[hint(0.0..=8.0, step = 0.1, group = "bloom")]
    pub radius: f32,
}

impl Default for Bloom {
    fn default() -> Self {
        Self {
            threshold: 0.9,
            intensity: 0.22,
            radius: 1.8,
        }
    }
}

components! { looks: [Bloom], }
pub use self::list as bloom_list;

const CHAIN: [&[&str]; 3] = [&["post.scene"], &["post.a"], &["post.b"]];
const LEVELS: [&[&str]; 6] = [
    &["bloom.1"],
    &["bloom.2"],
    &["bloom.3"],
    &["bloom.4"],
    &["bloom.5"],
    &["bloom.6"],
];

const fn pyramid() -> [EffectStep; 12] {
    let mut steps = [const {
        EffectStep {
            fragment: "bloom_extract",
            reads: CHAIN,
            target: Some(("bloom.1", 1)),
            level: 1,
            filtered: false,
            blend: Blend::Opaque,
        }
    }; 12];
    let mut i = 1;
    while i < LEVELS.len() {
        let level = i as u8 + 1;
        steps[i] = EffectStep {
            fragment: "bloom_reduce",
            reads: [LEVELS[i - 1]; 3],
            target: Some((LEVELS[i][0], level)),
            level,
            filtered: true,
            blend: Blend::Opaque,
        };
        steps[11 - i] = EffectStep {
            fragment: "bloom_expand",
            reads: [LEVELS[i]; 3],
            target: Some((LEVELS[i - 1][0], level - 1)),
            level,
            filtered: true,
            blend: Blend::Alpha,
        };
        i += 1;
    }
    steps[11] = EffectStep {
        fragment: "bloom_compose",
        reads: [
            &["post.scene", "bloom.1"],
            &["post.a", "bloom.1"],
            &["post.b", "bloom.1"],
        ],
        target: None,
        level: 1,
        filtered: true,
        blend: Blend::Opaque,
    };
    steps
}

impl Effect for Bloom {
    const NAME: &'static str = "bloom";
    const STEPS: Option<&'static EffectSteps> = Some(&EffectSteps {
        vertex: "bloom_vertex",
        single: "bloom_single",
        steps: &pyramid(),
    });
    const WGSL: &'static str = crate::text::shader!("bloom.wgsl");
    const FIELDS: &'static [SnippetField] = &[
        SnippetField {
            name: "threshold",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "intensity",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "radius",
            blend: ParameterKind::Blend,
        },
    ];
    fn parameters(&self, out: &mut Parameters) {
        out.f32(self.threshold);
        out.f32(self.intensity);
        out.f32(self.radius);
    }
}
