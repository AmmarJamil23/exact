//! The size and limit rules, on limits written here, and every draw of every test checked
//! whole beside the checks the preflight keeps.
use super::*;
use crate::trace::Seed;

/// Whether a seed keeps what was checked across this binding.
pub(super) fn keeps(cx: &ffi::Context, what: Rebound) -> bool {
    let stale = match what {
        Rebound::Pipeline => Seed::StalePipeline,
        Rebound::Group => Seed::StaleGroup,
        Rebound::Vertices => Seed::StaleVertices,
    };
    cx.trace.borrow().seed == stale
}

/// Every check of a draw, from what is bound, with nothing kept from an earlier draw.
fn whole_check(
    p: &Preflight<'_>,
    c: &Command,
    view: &ValidationView<'_, '_>,
) -> Result<(), String> {
    use Command::*;
    let (_, pipeline) = view.drawing();
    if p.pass.samples != Some(pipeline.samples) {
        return Err("Vulkan pass sample count mismatch; fix: match samples to the pipeline".into());
    }
    let index = p.pass.pipeline.ok_or("validated pipeline")?;
    for (&(group, slot), &minimum) in p.pipeline_minimums(index).into_iter().flatten() {
        let size = view.group(group)?.iter().find_map(|b| match b.resource {
            BindingResource::Buffer(_, _, size) if b.binding == slot => Some(size),
            _ => None,
        });
        if size.is_none_or(|size| size < minimum) {
            return Err(
                "Vulkan shader buffer binding too small; fix: bind the reflected minimum bytes"
                    .into(),
            );
        }
    }
    p.sampling(pipeline, view)?;
    let bound = |slot: usize| p.pass.vertices.get(slot as u32);
    for (slot, vertex) in pipeline.vertices.iter().enumerate() {
        for a in &vertex.attributes {
            if bound(slot).is_some_and(|b| b.offset % vertex_alignment(a.format) != 0) {
                return Err("Vulkan vertex buffer offset unaligned for its attribute; fix: align the offset to the component size".into());
            }
        }
    }
    let strict = p.cx.profile.vertex_binding != Path::Legacy && p.cx.profile.robustness2;
    let check_vertex_slices = |indirect: bool| {
        pipeline.vertices.iter().enumerate().try_for_each(|(slot, vertex)| {
            if (indirect || vertex.step == VertexStep::Vertex)
                && !vertex.attributes.is_empty()
                && !strict
                && !bound(slot).unwrap().whole
            {
                return Err("Vulkan GPU-selected vertices need the whole buffer bound without a sized binding and robustBufferAccess2; fix: bind the whole buffer or use direct spans".into());
            }
            Ok(())
        })
    };
    let (span, instances, indexed) = match c {
        Draw(s, i) => (s, i, false),
        DrawIndexed(s, _, i) => (s, i, true),
        DrawIndexedIndirect(..) if !(p.cx.profile.maintenance5 && p.cx.profile.robustness2) => {
            return Err("Vulkan indexed indirect requires sized robust index fetch (maintenance5 and robustness2); fix: use DrawIndexed".into());
        }
        DrawIndexedIndirect(..) => {
            p.index_values()?;
            return check_vertex_slices(true);
        }
        DrawIndirect(..) => return check_vertex_slices(true),
        _ => unreachable!("draw commands only"),
    };
    if instances.start != 0 && !p.caps.contains(Capabilities::BASE_INSTANCE) {
        return Err("ungranted BaseInstance; fix: use first instance zero".into());
    }
    if indexed {
        p.index_values()?;
        let (format, size) = p.pass.index.ok_or("validated index buffer")?;
        let width = match format {
            IndexFormat::Uint16 => 2,
            IndexFormat::Uint32 => 4,
        };
        if u64::from(span.end) * width > size {
            return Err(
                "Vulkan index count exceeds the bound slice; fix: use a smaller span".into(),
            );
        }
    }
    if span.start < span.end && instances.start < instances.end {
        if indexed {
            check_vertex_slices(false)?;
        }
        for (slot, vertex) in pipeline.vertices.iter().enumerate() {
            let end = match vertex.step {
                VertexStep::Instance => instances.end,
                VertexStep::Vertex if indexed => continue,
                VertexStep::Vertex => span.end,
            };
            let size = bound(slot).map_or(0, |bound| bound.size);
            for attr in &vertex.attributes {
                let used = u64::from(end - 1)
                    .checked_mul(vertex.stride)
                    .and_then(|n| n.checked_add(attr.offset + vertex_width(attr.format)));
                if used.is_none_or(|used| used > size) {
                    return Err(
                        "Vulkan draw exceeds a bound vertex slice; fix: use a smaller span".into(),
                    );
                }
            }
        }
    }
    Ok(())
}

/// A draw's answer is the whole check's, at every draw the tests make. A seed that keeps a
/// stale check is left to the test that seeds it, and the frame reading's device makes the
/// one check of a draw that a product makes (`laps.rs`).
pub(super) fn compare_with_the_whole_check(
    p: &Preflight<'_>,
    c: &Command,
    view: &ValidationView<'_, '_>,
    answer: &Result<(), String>,
) {
    if p.cx.laps.product.get() {
        return;
    }
    let seed = p.cx.trace.borrow().seed;
    if !matches!(
        seed,
        Seed::StalePipeline | Seed::StaleGroup | Seed::StaleVertices
    ) {
        assert_eq!(answer, &whole_check(p, c, view), "{c:?}");
    }
}

/// A frame's answer is its answer with every draw and every bind checked whole, at every
/// frame the tests check: the same refusal at the same command, or the same changes and the
/// same count of entries visited. The frame reading's device makes the one check a product
/// makes, and a frame whose phases are timed is not checked twice inside one of them.
pub(crate) fn held_to_the_whole_check<M: Mode>(
    d: &GraphicsQueue<M>,
    frame: &Frame,
    answer: &Result<ResourceChanges, Refusal>,
) {
    if d.cx.laps.product.get() || d.cx.laps.timing() {
        return;
    }
    let mut checks = Preflight::new(d, frame);
    let whole = validate_native_whole(frame, &d.table, |c, view| checks.command(c, view));
    assert_eq!(answer, &whole, "the whole check differs");
}

fn limits() -> vk::PhysicalDeviceLimits {
    vk::PhysicalDeviceLimits {
        max_bound_descriptor_sets: 4,
        max_per_stage_descriptor_uniform_buffers: 12,
        max_per_stage_descriptor_storage_buffers: 8,
        max_per_stage_descriptor_sampled_images: 16,
        max_per_stage_descriptor_samplers: 16,
        max_per_stage_resources: 128,
        max_descriptor_set_uniform_buffers: 72,
        max_descriptor_set_storage_buffers: 24,
        max_descriptor_set_sampled_images: 96,
        max_descriptor_set_samplers: 80,
        min_uniform_buffer_offset_alignment: 16,
        min_storage_buffer_offset_alignment: 16,
        max_uniform_buffer_range: 65536,
        max_storage_buffer_range: 1 << 27,
        ..Default::default()
    }
}

fn uniforms(n: u32, visibility: Stages) -> Vec<BindingLayout> {
    (0..n)
        .map(|binding| BindingLayout {
            binding,
            kind: BindingKind::Uniform,
            visibility,
        })
        .collect()
}

#[test]
fn sets_supported_alone_can_exceed_a_stage_limit_together() {
    let a = uniforms(7, Stages::Fragment);
    let b = uniforms(7, Stages::VertexFragment);
    assert!(layout_totals(&[&a], &limits()).is_ok());
    assert!(layout_totals(&[&b], &limits()).is_ok());
    let err = layout_totals(&[&a, &b], &limits()).unwrap_err();
    assert!(err.contains("descriptor limit"), "{err}");
    let vertex = uniforms(7, Stages::Vertex);
    assert!(layout_totals(&[&a, &vertex], &limits()).is_ok());
    let five = vec![a.as_slice(); 5];
    assert!(
        layout_totals(&five, &limits())
            .unwrap_err()
            .contains("set limit")
    );
}

#[test]
fn binding_offsets_follow_the_interface_alignment_on_a_lenient_device() {
    let limits = limits();
    for kind in [BindingKind::Uniform, BindingKind::StorageRead] {
        assert!(binding(kind, 16, 16, &limits).is_err(), "{kind:?} at 16");
        assert!(binding(kind, 256, 16, &limits).is_ok());
    }
    let strict = vk::PhysicalDeviceLimits {
        min_uniform_buffer_offset_alignment: 512,
        ..limits
    };
    assert!(binding(BindingKind::Uniform, 256, 16, &strict).is_err());
    assert!(binding(BindingKind::Uniform, 0, 65537, &limits).is_err());
}

#[test]
fn a_footprint_that_does_not_fit_the_host_or_a_buffer_is_refused() {
    let size = |width, height| Size { width, height };
    assert_eq!(footprint(size(3, 2), Format::Rgba8Unorm, 1 << 20), Ok(24));
    assert!(footprint(size(1024, 1024), Format::Rgba8Unorm, (4 << 20) - 1).is_err());
    let max = size(u32::MAX, u32::MAX);
    assert!(
        footprint(max, Format::Rgba16Float, u64::MAX).is_err(),
        "the product wraps u64"
    );
    let host = u64::try_from(usize::MAX).unwrap_or(u64::MAX);
    if host < u64::MAX / 2 {
        assert!(footprint(size(1 << 16, 1 << 16), Format::Rgba8Unorm, u64::MAX).is_err());
    }
}

#[test]
fn only_ordinary_linear_samplers_require_format_filtering() {
    let shadow = (true, true);
    let color = (false, true);
    let required = |samplers: &[(bool, bool)]| samplers.iter().copied().any(needs_linear_feature);

    assert!(!required(&[shadow]));
    assert!(!required(&[shadow, (false, false), (true, false)]));
    assert!(required(&[color, shadow]));
    assert!(required(&[shadow, color]));
}
