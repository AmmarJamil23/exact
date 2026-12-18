use super::*;
use exact_game::{SceneSamples, World};
use exact_gpu::{fixture, wgpu};

fn render_target(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("hook perf test"),
        size: wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

fn green_sky_texture() -> exact_game::asset::TextureData {
    exact_game::asset::TextureData {
        width: 8,
        height: 4,
        mips: [32, 8, 2, 1]
            .map(|texels| [0, 200, 0, 255].repeat(texels))
            .to_vec(),
        ..Default::default()
    }
}

fn base_triangle_mesh() -> exact_game::asset::MeshData {
    exact_game::asset::MeshData {
        positions: vec![-0.5, -0.5, 0., 0.5, -0.5, 0., 0.5, 0.5, 0.],
        normals: [0., 0., 1.].repeat(3),
        uvs: vec![0.; 6],
        indices: vec![0, 1, 2],
        bounds: [-0.5, -0.5, 0., 0.5, 0.5, 0.],
        ..Default::default()
    }
}

#[test]
fn renderer_skips_ibl_and_updates_by_consumer_kind() {
    let Some(gpu) = crate::test_device::device_or_skip(fixture::device()) else {
        return;
    };
    #[derive(Default)]
    struct ToggleHook {
        reads_sh: bool,
        fail_compute: bool,
    }
    impl crate::Hooks for ToggleHook {
        fn reads_irradiance(&self) -> bool {
            self.reads_sh
        }
        fn compute(
            &mut self,
            _: &mut wgpu::CommandEncoder,
            _: &crate::FrameView<'_>,
        ) -> Result<(), crate::RenderError> {
            if self.fail_compute {
                return Err(RenderError::Scene("injected compute failure".into()));
            }
            Ok(())
        }
    }

    let format = wgpu::TextureFormat::Rgba8Unorm;
    let texture = render_target(&gpu.device, format);
    let view = texture.create_view(&Default::default());
    let camera = Vec3::new(0., 0., 1.6);
    let mut frame = crate::FrameInput {
        view: glam::camera::rh::view::look_at_mat4(camera, Vec3::ZERO, Vec3::Y),
        proj: glam::camera::rh::proj::directx::perspective(0.8, 1., 0.1, 10.),
        camera_position: camera,
        sun: Some(crate::Sun {
            direction: Vec3::Z,
            shadows: None,
            ..Default::default()
        }),
        ..Default::default()
    };
    frame.environment.fog = None;
    frame.environment.bloom = None;

    let mut r = crate::Renderer::new(&gpu.device, &gpu.queue, format);
    // Empty scene: no engine meshes, no hooks -> skips both prefilter and CPU SH9.
    r.draw(&view, (64, 64), &frame);
    assert_eq!(
        (r.environment.updates, r.environment.sh_projections),
        (0, 0)
    );

    let mut hook = ToggleHook {
        reads_sh: false,
        fail_compute: false,
    };
    let run_hook = |r: &mut crate::Renderer, hook: &mut ToggleHook| -> Result<(), RenderError> {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        r.encode_hooked(
            &mut encoder,
            &view,
            (64, 64),
            &frame,
            hook,
            None,
            Default::default(),
            &Default::default(),
            None,
        )?;
        gpu.queue.submit([encoder.finish()]);
        r.submitted();
        Ok(())
    };
    // Hook opting out of frame.irradiance with no engine meshes skips both.
    run_hook(&mut r, &mut hook).unwrap();
    assert_eq!(
        (r.environment.updates, r.environment.sh_projections),
        (0, 0)
    );
    // Default hook (reads_irradiance = true) projects SH9 while skipping 36 cube passes.
    hook.reads_sh = true;
    run_hook(&mut r, &mut hook).unwrap();
    assert_eq!(
        (r.environment.updates, r.environment.sh_projections),
        (0, 1)
    );

    // Add a metallic sphere: a hook error after `environment.encode` rolls back prefilter state.
    let (v, i) = crate::shapes::sphere(32);
    let sphere = r.add_mesh(&v, &i);
    r.write_transforms_both(0, &[0., 0., 0., 0., 0., 0., 1., 1., 1., 1.])
        .unwrap();
    r.write_materials(0, &[0.9, 0.9, 0.9, 1., 1., 0.2, 0., 0., 0., 1., 1., 1.])
        .unwrap();
    r.set_batches(&[crate::Batch::new(sphere, 0..1)], &[0])
        .unwrap();
    hook.fail_compute = true;
    assert!(run_hook(&mut r, &mut hook).is_err());
    assert_eq!(
        (r.environment.updates, r.environment.sh_projections),
        (0, 1),
        "failed encode_hooked rolls back uncommitted prefilter"
    );

    // Next successful frame prefilters immediately and reflects the sky.
    hook.fail_compute = false;
    run_hook(&mut r, &mut hook).unwrap();
    assert_eq!(
        (r.environment.updates, r.environment.sh_projections),
        (1, 1)
    );
    let lit = fixture::read(&gpu, &texture).unwrap();
    let [top, centre, bottom] = [20, 32, 44].map(|y| lit.at(32, y));
    assert!(centre[0] > 60 && centre[1] > 60, "lit metal: {centre:?}");
    assert!(
        top[2] > top[0] && top[2] > bottom[2] + 30,
        "zenith above ground: {top:?} {bottom:?}"
    );

    let mut base_world = World::new(60, 0);
    let base_mesh = base_world
        .generated("base.model", base_triangle_mesh())
        .unwrap();
    let template = base_world.model("base.model").unwrap().clone();

    // Unlit non-custom model skips both specular prefilter and SH9 projection.
    let mut unlit = RendererWithAssets::<true>::new(&gpu.device, &gpu.queue, format);
    let mut unlit_world = World::new(60, 0);
    let mut unlit_model = template.clone();
    unlit_model.materials[0].unlit = true;
    let unlit_handle = unlit_world
        .generated_model("unlit.model", unlit_model)
        .unwrap();
    unlit_world.spawn((exact_game::Transform::default(), unlit_handle));
    unlit
        .prepare_model("unlit.model", unlit_world.model("unlit.model").unwrap())
        .unwrap();
    let mut unlit_feed = crate::Feed::default();
    unlit_feed.feed(&unlit_world, &mut unlit).unwrap();
    unlit.draw(&view, (64, 64), &frame);
    assert_eq!(
        (unlit.environment.updates, unlit.environment.sh_projections),
        (0, 0)
    );

    // Matte-model-only renderer skips 36 specular cube passes while still projecting SH9.
    let mut matte =
        RendererWithAssets::<true>::new(&gpu.device, &gpu.queue, format).with_matte_models(true);
    base_world.spawn((exact_game::Transform::default(), base_mesh));
    matte.prepare_model("base.model", &template).unwrap();
    let mut matte_feed = crate::Feed::default();
    matte_feed.feed(&base_world, &mut matte).unwrap();
    matte.draw(&view, (64, 64), &frame);
    assert_eq!(
        (matte.environment.updates, matte.environment.sh_projections),
        (0, 1)
    );

    // Blended-model-only physical renderer triggers both SH9 and prefilter.
    let mut blended = RendererWithAssets::<true>::new(&gpu.device, &gpu.queue, format);
    let mut glass_world = World::new(60, 0);
    let mut glass_model = template;
    glass_model.materials[0].base_color = [1., 1., 1., 0.5];
    glass_model.materials[0].alpha_mode = exact_game::asset::AlphaMode::Blend;
    let glass = glass_world
        .generated_model("glass.model", glass_model)
        .unwrap();
    glass_world.spawn((exact_game::Transform::default(), glass));
    blended
        .prepare_model("glass.model", glass_world.model("glass.model").unwrap())
        .unwrap();
    let mut glass_feed = crate::Feed::default();
    glass_feed.feed(&glass_world, &mut blended).unwrap();
    blended.draw(&view, (64, 64), &frame);
    assert_eq!(
        (
            blended.environment.updates,
            blended.environment.sh_projections
        ),
        (1, 1)
    );
}

#[test]
fn hook_skip_sky_preserves_inverse_view_proj_across_backgrounds_and_maps() {
    let Some(gpu) = crate::test_device::device_or_skip(fixture::device()) else {
        return;
    };
    const HOOK_SHADER: &str = r#"
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    return vec4(p, 1.0, 1.0);
}
@fragment fn ray_sky(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let ndc = vec2(pos.x / frame.logical_size.x * 2.0 - 1.0, 1.0 - pos.y / frame.logical_size.y * 2.0);
    let a = frame.inverse_view_proj * vec4(ndc, 0.0, 1.0);
    let b = frame.inverse_view_proj * vec4(ndc, 0.5, 1.0);
    let d = normalize(b.xyz / b.w - a.xyz / a.w);
    return select(vec4(2.0, 0.0, 0.0, 1.0), vec4(0.0, 2.0, 0.0, 1.0), d.y > 0.0);
}
@fragment fn sh_sky() -> @location(0) vec4<f32> {
    return vec4(frame.irradiance[0].xyz, 1.0);
}
"#;
    #[derive(Default)]
    struct SkyHook {
        skip: bool,
        mode: u8, // 0 = no draw, 1 = ray_sky, 2 = sh_sky
        reads_sh: bool,
        ray_pipe: Option<wgpu::RenderPipeline>,
        sh_pipe: Option<wgpu::RenderPipeline>,
        frame_bind: Option<wgpu::BindGroup>,
    }
    impl crate::Hooks for SkyHook {
        fn skip_sky(&self) -> bool {
            self.skip
        }
        fn reads_irradiance(&self) -> bool {
            self.reads_sh
        }
        fn prepare(
            &mut self,
            gpu: &crate::HookGpu<'_>,
            view: &crate::FrameView<'_>,
            _: &crate::RenderWorld<'_>,
        ) -> Result<(), crate::RenderError> {
            if self.ray_pipe.is_none() {
                let module = gpu
                    .device
                    .create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some("sky hook test"),
                        source: wgpu::ShaderSource::Wgsl(
                            format!("{}\n{HOOK_SHADER}", crate::hooks::FRAME_WGSL).into(),
                        ),
                    });
                let layout = gpu
                    .device
                    .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("sky hook test"),
                        bind_group_layouts: &[Some(gpu.frame_layout)],
                        immediate_size: 0,
                    });
                let make = |entry| {
                    gpu.device
                        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                            label: Some(entry),
                            layout: Some(&layout),
                            vertex: wgpu::VertexState {
                                module: &module,
                                entry_point: Some("vs"),
                                buffers: &[],
                                compilation_options: Default::default(),
                            },
                            fragment: Some(wgpu::FragmentState {
                                module: &module,
                                entry_point: Some(entry),
                                targets: &[Some(view.color_format.into())],
                                compilation_options: Default::default(),
                            }),
                            primitive: Default::default(),
                            depth_stencil: Some(wgpu::DepthStencilState {
                                format: view.depth_format,
                                depth_write_enabled: Some(false),
                                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                                stencil: Default::default(),
                                bias: Default::default(),
                            }),
                            multisample: wgpu::MultisampleState {
                                count: view.sample_count,
                                ..Default::default()
                            },
                            multiview_mask: None,
                            cache: None,
                        })
                };
                self.ray_pipe = Some(make("ray_sky"));
                self.sh_pipe = Some(make("sh_sky"));
            }
            self.frame_bind = Some(gpu.frame_binding.clone());
            Ok(())
        }
        fn background(
            &mut self,
            pass: &mut wgpu::RenderPass<'_>,
            _: &crate::FrameView<'_>,
        ) -> Result<(), crate::RenderError> {
            let pipe = match self.mode {
                1 => self.ray_pipe.as_ref(),
                2 => self.sh_pipe.as_ref(),
                _ => None,
            };
            if let (Some(pipe), Some(bind)) = (pipe, &self.frame_bind) {
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, bind, &[]);
                pass.draw(0..3, 0..1);
            }
            Ok(())
        }
    }

    let format = wgpu::TextureFormat::Rgba8Unorm;
    let world = World::new(60, 0);
    let camera = Vec3::new(0., 0., 2.);
    let mut frame = crate::FrameInput {
        view: glam::camera::rh::view::look_at_mat4(camera, Vec3::ZERO, Vec3::Y),
        proj: glam::camera::rh::proj::directx::perspective(0.8, 1., 0.1, 20.),
        camera_position: camera,
        ..Default::default()
    };
    frame.environment.fog = None;
    frame.environment.bloom = None;
    frame.environment.zenith = [0.05, 0.15, 0.9];
    frame.environment.horizon = [0.6, 0.6, 0.6];
    frame.environment.ground = [0.05, 0.05, 0.05];

    let visible_map = crate::EnvironmentMapInput {
        texture: "sky.tex",
        intensity: 1.,
        rgbm: 0.,
        visible: true,
        rotation: 0.,
    };

    for samples in [SceneSamples::One, SceneSamples::Four] {
        let mut r =
            RendererWithAssets::<true>::with_samples(&gpu.device, &gpu.queue, format, samples);
        r.add_texture("sky.tex", &green_sky_texture()).unwrap();
        let texture = render_target(&gpu.device, format);
        let view = texture.create_view(&Default::default());
        let mut hook = SkyHook {
            reads_sh: false,
            ..Default::default()
        };
        let run = |r: &mut RendererWithAssets<true>,
                   hook: &mut SkyHook,
                   f: &crate::FrameInput<'_>|
         -> (crate::Stats, fixture::Pixels) {
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            let stats = r
                .encode_hooked(
                    &mut encoder,
                    &view,
                    (64, 64),
                    f,
                    hook,
                    Some(&world),
                    Default::default(),
                    &Default::default(),
                    None,
                )
                .unwrap();
            gpu.queue.submit([encoder.finish()]);
            r.submitted();
            (stats, fixture::read(&gpu, &texture).unwrap())
        };

        // Procedural stock sky draws by default: top (blue zenith) differs from bottom (dark ground).
        hook.skip = false;
        hook.mode = 0;
        let (with_sky, img_stock) = run(&mut r, &mut hook, &frame);
        assert_ne!(img_stock.at(32, 4), img_stock.at(32, 60));

        // Opting into skip_sky omits the stock sky draw and leaves the horizon clear.
        hook.skip = true;
        let (without_sky, img_clear) = run(&mut r, &mut hook, &frame);
        assert_eq!(without_sky.draws + 1, with_sky.draws);
        assert_eq!(img_clear.at(32, 4), img_clear.at(32, 60));
        assert_eq!(img_clear.at(32, 4)[3], 255);
        assert!(img_clear.at(32, 4)[0] > 100, "{:?}", img_clear.at(32, 4));

        // Visible authored sky map (sky_ready = true) is also skipped when skip_sky = true.
        let mut mapped = crate::FrameInput {
            environment: frame.environment,
            environment_map: Some(visible_map),
            ..frame
        };
        mapped.environment.background = Some([0.2, 0.2, 0.2].into());
        hook.skip = false;
        let (map_sky_draws, img_map_sky) = run(&mut r, &mut hook, &mapped);
        assert!(r.sky_ready);
        assert!(
            img_map_sky.at(32, 32)[1] > img_map_sky.at(32, 32)[0] + 40,
            "visible sky map draws green: {:?}",
            img_map_sky.at(32, 32)
        );
        hook.skip = true;
        let (map_skipped_draws, img_map_clear) = run(&mut r, &mut hook, &mapped);
        assert_eq!(map_skipped_draws.draws + 1, map_sky_draws.draws);
        assert_eq!(img_map_clear.at(32, 32)[0], img_map_clear.at(32, 32)[1]);

        // Hook custom sky gets valid inverse_view_proj for gradient, flat background, and sky_ready map.
        hook.mode = 1;
        for (flat, use_map) in [(false, false), (true, false), (true, true)] {
            let mut f = crate::FrameInput {
                environment: frame.environment,
                environment_map: use_map.then_some(visible_map),
                ..frame
            };
            f.environment.background = flat.then_some([0.; 3].into());
            let (_, img_custom) = run(&mut r, &mut hook, &f);
            let top = img_custom.at(32, 4);
            let bottom = img_custom.at(32, 60);
            assert!(top[1] > 150 && top[0] < 20, "top ray green: {top:?}");
            assert!(
                bottom[0] > 150 && bottom[1] < 20,
                "bottom ray red: {bottom:?}"
            );
        }

        // frame.irradiance is zeroed when reads_irradiance = false and populated when true.
        hook.mode = 2;
        hook.reads_sh = false;
        let (_, img_zero) = run(&mut r, &mut hook, &frame);
        assert_eq!(img_zero.at(32, 32), [0, 0, 0, 255]);
        assert_eq!(
            (r.environment.updates, r.environment.sh_projections),
            (0, 0)
        );
        hook.reads_sh = true;
        let (_, img_sh) = run(&mut r, &mut hook, &frame);
        let px = img_sh.at(32, 32);
        assert!(px[2] > 40, "irradiance[0] populated: {px:?}");
        assert_eq!(
            (r.environment.updates, r.environment.sh_projections),
            (0, 1)
        );
    }
}

#[test]
fn environment_map_rebind_with_local_shadow_caster_does_not_panic() {
    let Some(gpu) = crate::test_device::device_or_skip(fixture::device()) else {
        return;
    };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let texture = render_target(&gpu.device, format);
    let view = texture.create_view(&Default::default());
    let mut r = RendererWithAssets::<true>::new(&gpu.device, &gpu.queue, format);
    r.add_texture("sky.tex", &green_sky_texture()).unwrap();

    let (v, i) = crate::shapes::sphere(16);
    let sphere = r.add_mesh(&v, &i);
    r.write_transforms_both(0, &[0., 0., 0., 0., 0., 0., 1., 1., 1., 1.])
        .unwrap();
    r.write_materials(0, &[0.8, 0.8, 0.8, 1., 0.1, 0.5, 0., 0., 0., 1., 1., 1.])
        .unwrap();
    let mut batch = crate::Batch::new(sphere, 0..1);
    batch.casts_shadows = true;
    r.set_batches(&[batch], &[0]).unwrap();

    let lights = [crate::LightInput {
        position: Vec3::new(0., 4., 2.),
        color: Vec3::ONE,
        intensity: 2.,
        range: 12.,
        direction: (Vec3::ZERO - Vec3::new(0., 4., 2.)).normalize(),
        cone: Some([0.99, 0.9]),
        shadows: true,
        ..Default::default()
    }];
    let camera = Vec3::new(0., 1.5, 4.);
    let mut frame = crate::FrameInput {
        view: glam::camera::rh::view::look_at_mat4(camera, Vec3::ZERO, Vec3::Y),
        proj: glam::camera::rh::proj::directx::perspective(0.8, 1., 0.1, 20.),
        camera_position: camera,
        lights: &lights,
        ..Default::default()
    };

    // Frame 1: no authored map; verifies GPU-culled local shadows are active.
    r.draw(&view, (64, 64), &frame);
    assert!(
        !r.cull.direct && r.local_culls.iter().any(|l| !l.cull.groups.is_empty()),
        "must exercise GPU-culled local shadow path"
    );

    // Frame 2: attach authored map (triggers environment.prepare rebind alongside local shadows).
    frame.environment_map = Some(crate::EnvironmentMapInput {
        texture: "sky.tex",
        intensity: 1.,
        rgbm: 0.,
        visible: true,
        rotation: 0.,
    });
    r.draw(&view, (64, 64), &frame);
    assert_eq!(r.environment.updates, 2);

    // Frame 3: remove authored map (triggers rebind back to placeholder alongside local shadows).
    frame.environment_map = None;
    r.draw(&view, (64, 64), &frame);
    assert_eq!(r.environment.updates, 3);
}
