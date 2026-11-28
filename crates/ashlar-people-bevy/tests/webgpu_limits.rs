//! Browser-floor WebGPU limits and WGSL compilation gate for all 5 people material
//! extensions (`SkinMaterial`, `HairMaterial` + `hair_prepass`, `EyeMaterial`,
//! `ClothMaterial`, `IndoorMaterial`), run headlessly on wgpu's noop device + naga.
//!
//! Guarantees zero GPU requirement and verifies that every people shader:
//! 1. Fits inside both `BROWSER_LIMITS` (desktop browser floor) and `HANDHELD_LIMITS`
//!    (WebGPU guaranteed minimum) for bind group textures, samplers, and uniform buffers.
//! 2. Uses strictly ONE extra uniform buffer per extension (packed UBO at binding 100)
//!    and ZERO extra textures/samplers beyond `StandardMaterial`.
//! 3. Composes cleanly with Bevy's PBR + prepass pipeline (including `VISIBILITY_RANGE_DITHER`),
//!    validates under `naga`, and emits valid browser WGSL without panics or errors.
#![allow(
    clippy::unwrap_used,
    reason = "test fixtures where failure is a test failure"
)]

use ashlar_bevy::browser::{BROWSER_LIMITS, HANDHELD_LIMITS, browser_features};
use ashlar_people_bevy::{
    AshlarInteriorLight, AshlarPeoplePlugin, ClothExtension, ClothMaterial, EyeExtension,
    EyeMaterial, HairExtension, HairMaterial, IndoorExtension, IndoorMaterial, SkinExtension,
    SkinMaterial,
};
use bevy::{
    app::{TaskPoolOptions, TaskPoolPlugin},
    asset::RenderAssetUsages,
    camera::{Hdr, RenderTarget},
    core_pipeline::prepass::{DepthPrepass, MotionVectorPrepass, NormalPrepass},
    mesh::{Indices, PrimitiveTopology},
    pbr::{ExtendedMaterial, MeshPipelineViewLayoutKey, MeshPipelineViewLayouts},
    prelude::*,
    render::{
        RenderApp, RenderPlugin,
        error_handler::{RenderErrorHandler, RenderErrorPolicy},
        pipelined_rendering::PipelinedRenderingPlugin,
        render_resource::{
            AsBindGroup, BindGroupLayoutEntry, BindingType, BufferBindingType, PipelineCache,
            PipelineDescriptor, PipelineLayoutDescriptor, ShaderStages, TextureFormat,
        },
        renderer::{RenderAdapter, RenderAdapterInfo, RenderDevice, RenderInstance, RenderQueue},
        settings::{RenderCreation, RenderResources, WgpuFeatures, WgpuLimits},
    },
    shader::{ShaderCache, ShaderCacheError, ShaderCacheSource, ValidateShader},
    window::ExitCondition,
    winit::WinitPlugin,
};

#[derive(Resource, Default)]
struct Refused(Vec<String>);

fn noop_device(limits: WgpuLimits, features: WgpuFeatures) -> RenderCreation {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::NOOP,
        backend_options: wgpu::BackendOptions {
            noop: wgpu::NoopBackendOptions {
                enable: true,
                limits: Some(wgpu::Limits {
                    min_storage_buffer_offset_alignment: 256,
                    min_uniform_buffer_offset_alignment: 256,
                    ..wgpu::Limits::unlimited()
                }),
                ..Default::default()
            },
            ..default()
        },
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter =
        bevy::tasks::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("wgpu noop adapter");
    let (device, queue) = bevy::tasks::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: features,
        required_limits: limits,
        ..default()
    }))
    .expect("noop device accepts browser limits");
    let info = adapter.get_info();
    RenderCreation::Manual(Box::new(RenderResources(
        RenderDevice::from(device),
        RenderQueue::new(queue),
        RenderAdapterInfo::new(info),
        RenderAdapter::new(adapter),
        RenderInstance::new(instance),
    )))
}

fn headless_app(limits: WgpuLimits, features: WgpuFeatures) -> App {
    let mut app = App::new();
    app.init_resource::<Refused>()
        .insert_resource(AshlarInteriorLight {
            bounce: [0.08, 0.07, 0.06],
            ..default()
        })
        .insert_resource(RenderErrorHandler(|error, main_world, _| {
            main_world
                .resource_mut::<Refused>()
                .0
                .push(error.description.clone());
            RenderErrorPolicy::Ignore
        }))
        .add_plugins(
            DefaultPlugins
                .set(RenderPlugin {
                    render_creation: noop_device(limits, features),
                    synchronous_pipeline_compilation: true,
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .set(TaskPoolPlugin {
                    task_pool_options: TaskPoolOptions::with_num_threads(2),
                })
                .disable::<WinitPlugin>()
                .disable::<bevy::gilrs::GilrsPlugin>()
                .disable::<PipelinedRenderingPlugin>()
                .disable::<bevy::log::LogPlugin>(),
        )
        .add_plugins(AshlarPeoplePlugin);
    app.finish();
    app.cleanup();
    app.update();
    app
}

fn count_stage(entries: &[BindGroupLayoutEntry], pred: fn(&BindingType) -> bool) -> u32 {
    entries
        .iter()
        .filter(|e| pred(&e.ty) && e.visibility.contains(ShaderStages::FRAGMENT))
        .map(|e| e.count.map_or(1, std::num::NonZero::get))
        .sum()
}

fn triangle_mesh() -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0_f32, 0.0, 1.0]; 3]);
    mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, vec![[1.0_f32, 0.0, 0.0, 1.0]; 3]);
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_UV_0,
        vec![[0.0_f32, 0.0], [1.0, 0.0], [0.0, 1.0]],
    );
    mesh.insert_indices(Indices::U16(vec![0, 1, 2]));
    mesh
}

#[allow(clippy::unnecessary_wraps, reason = "ShaderCache::new signature")]
fn parse_composed(
    _: &RenderDevice,
    source: ShaderCacheSource<'_>,
    _: &ValidateShader,
) -> Result<naga::Module, ShaderCacheError> {
    match source {
        ShaderCacheSource::Wgsl(text) => Ok(naga::front::wgsl::parse_str(&text)
            .unwrap_or_else(|err| panic!("people shader composed invalid WGSL: {err}"))),
        ShaderCacheSource::SpirV(_) => panic!("unexpected SPIR-V"),
    }
}

fn validate_browser_wgsl(module: &naga::Module) -> Result<(), String> {
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(module)
    .map_err(|err| format!("naga validation: {}", err.emit_to_string("")))?;
    naga::back::wgsl::write_string(module, &info, naga::back::wgsl::WriterFlags::empty())
        .map_err(|err| format!("naga WGSL emit: {err}"))?;
    Ok(())
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "checks all five people material bind-group layouts on browser and handheld floors"
)]
fn people_material_layouts_fit_browser_and_handheld_floors_with_single_ubo() {
    for (tier, limits) in [
        ("browser floor", BROWSER_LIMITS),
        ("handheld floor", HANDHELD_LIMITS),
    ] {
        let mut app = headless_app(limits.clone(), browser_features());
        let (device, views) = {
            let world = app.sub_app(RenderApp).world();
            (
                world.resource::<RenderDevice>().clone(),
                world.resource::<MeshPipelineViewLayouts>().clone(),
            )
        };
        let std_entries = StandardMaterial::bind_group_layout_entries(&device, false);
        let std_ubos = count_stage(&std_entries, |ty| {
            matches!(
                ty,
                BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    ..
                }
            )
        });
        let std_tex = count_stage(&std_entries, |ty| matches!(ty, BindingType::Texture { .. }));
        let std_samp = count_stage(&std_entries, |ty| matches!(ty, BindingType::Sampler(_)));

        let layouts: [(&str, Vec<BindGroupLayoutEntry>); 5] = [
            (
                "SkinMaterial",
                SkinMaterial::bind_group_layout_entries(&device, false),
            ),
            (
                "HairMaterial",
                HairMaterial::bind_group_layout_entries(&device, false),
            ),
            (
                "EyeMaterial",
                EyeMaterial::bind_group_layout_entries(&device, false),
            ),
            (
                "ClothMaterial",
                ClothMaterial::bind_group_layout_entries(&device, false),
            ),
            (
                "IndoorMaterial",
                IndoorMaterial::bind_group_layout_entries(&device, false),
            ),
        ];

        let view_key = if limits == HANDHELD_LIMITS {
            MeshPipelineViewLayoutKey::ENVIRONMENT_MAP | MeshPipelineViewLayoutKey::DEPTH_PREPASS
        } else {
            MeshPipelineViewLayoutKey::ENVIRONMENT_MAP
                | MeshPipelineViewLayoutKey::DEPTH_PREPASS
                | MeshPipelineViewLayoutKey::NORMAL_PREPASS
                | MeshPipelineViewLayoutKey::MOTION_VECTOR_PREPASS
                | MeshPipelineViewLayoutKey::DISTANCE_FOG
        };
        let view = views.get_view_layout(view_key);

        for (name, entries) in &layouts {
            let ubos = count_stage(entries, |ty| {
                matches!(
                    ty,
                    BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        ..
                    }
                )
            });
            let tex = count_stage(entries, |ty| matches!(ty, BindingType::Texture { .. }));
            let samp = count_stage(entries, |ty| matches!(ty, BindingType::Sampler(_)));
            assert_eq!(
                ubos - std_ubos,
                1,
                "{name} on {tier}: expected 1 packed UBO extension binding, got {}",
                ubos - std_ubos
            );
            assert_eq!(
                tex, std_tex,
                "{name} on {tier}: must not add extra texture bindings"
            );
            assert_eq!(
                samp, std_samp,
                "{name} on {tier}: must not add extra sampler bindings"
            );

            let groups = [
                device.create_bind_group_layout("view", &view.main_layout.entries),
                device.create_bind_group_layout("view_arrays", &view.binding_array_layout.entries),
                device.create_bind_group_layout("mesh", &[]),
                device.create_bind_group_layout("material", entries),
            ];
            let _pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
                label: Some(name),
                bind_group_layouts: &[
                    Some(&groups[0]),
                    Some(&groups[1]),
                    Some(&groups[2]),
                    Some(&groups[3]),
                ],
                immediate_size: 0,
            });
            app.update();
        }
        let refused = &app.world().resource::<Refused>().0;
        assert!(
            refused.is_empty(),
            "wgpu refused people layout on {tier}:\n{}",
            refused.join("\n")
        );
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "spawns all five people material pipelines and validates every composed browser WGSL shader"
)]
fn every_people_shader_compiles_and_validates_as_browser_wgsl() {
    let mut app = headless_app(BROWSER_LIMITS, browser_features());

    let mesh_h = app
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(triangle_mesh());
    let skin_h = app
        .world_mut()
        .resource_mut::<Assets<SkinMaterial>>()
        .add(ExtendedMaterial {
            base: StandardMaterial::default(),
            extension: SkinExtension::new(Vec4::new(0.3, 0.8, 0.6, 1.0)),
        });
    let hair_h = app
        .world_mut()
        .resource_mut::<Assets<HairMaterial>>()
        .add(ExtendedMaterial {
            base: StandardMaterial {
                alpha_mode: AlphaMode::Mask(0.5),
                ..default()
            },
            extension: HairExtension::new(
                Vec4::new(0.8, 0.5, 0.5, 0.4),
                Vec4::new(0.15, 0.08, 0.04, 1.0),
            ),
        });
    let eye_h = app
        .world_mut()
        .resource_mut::<Assets<EyeMaterial>>()
        .add(ExtendedMaterial {
            base: StandardMaterial::default(),
            extension: EyeExtension::new(Vec4::new(0.009, 0.20, 0.0, 0.0)),
        });
    let cloth_h = app
        .world_mut()
        .resource_mut::<Assets<ClothMaterial>>()
        .add(ExtendedMaterial {
            base: StandardMaterial::default(),
            extension: ClothExtension::new(Vec4::new(0.4, 0.0, 0.0, 0.0)),
        });
    let indoor_h = app
        .world_mut()
        .resource_mut::<Assets<IndoorMaterial>>()
        .add(ExtendedMaterial {
            base: StandardMaterial::default(),
            extension: IndoorExtension::default(),
        });

    let target_img =
        app.world_mut()
            .resource_mut::<Assets<Image>>()
            .add(Image::new_target_texture(
                32,
                32,
                TextureFormat::Rgba8UnormSrgb,
                None,
            ));
    let world = app.world_mut();
    world.spawn((
        Camera3d::default(),
        Hdr,
        DepthPrepass,
        NormalPrepass,
        MotionVectorPrepass,
        RenderTarget::Image(target_img.into()),
        Transform::from_xyz(0.0, 0.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    world.spawn((
        DirectionalLight::default(),
        Transform::from_xyz(2.0, 4.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    let dither = bevy::camera::visibility::VisibilityRange {
        start_margin: 0.0..0.0,
        end_margin: 8.0..10.0,
        use_aabb: false,
    };
    world.spawn((
        Mesh3d(mesh_h.clone()),
        MeshMaterial3d(skin_h),
        dither.clone(),
    ));
    world.spawn((
        Mesh3d(mesh_h.clone()),
        MeshMaterial3d(hair_h),
        dither.clone(),
    ));
    world.spawn((
        Mesh3d(mesh_h.clone()),
        MeshMaterial3d(eye_h),
        dither.clone(),
    ));
    world.spawn((
        Mesh3d(mesh_h.clone()),
        MeshMaterial3d(cloth_h),
        dither.clone(),
    ));
    world.spawn((Mesh3d(mesh_h), MeshMaterial3d(indoor_h), dither));

    for _ in 0..3 {
        app.update();
    }

    let refused = &app.world().resource::<Refused>().0;
    assert!(
        refused.is_empty(),
        "wgpu refused people pipeline:\n{}",
        refused.join("\n")
    );

    // Re-compose every people shader pipeline via ShaderCache and validate strict browser WGSL!
    let render_world = app.sub_app(RenderApp).world();
    let device = render_world.resource::<RenderDevice>().clone();
    let cache = render_world.resource::<PipelineCache>();
    let mut composer = ShaderCache::new(device, parse_composed);
    let mut checked = 0usize;
    let mut errors = Vec::new();
    for pipeline in cache.pipelines() {
        let PipelineDescriptor::RenderPipelineDescriptor(desc) = &pipeline.descriptor else {
            continue;
        };
        let Some(frag) = &desc.fragment else {
            continue;
        };
        let path = frag
            .shader
            .path()
            .map(ToString::to_string)
            .unwrap_or_default();
        if !path.contains("ashlar_people_bevy") {
            continue;
        }
        let Some(shader_asset) = app.world().resource::<Assets<Shader>>().get(&frag.shader) else {
            continue;
        };
        composer.set_shader(frag.shader.id(), shader_asset.clone());
        // Seed every shader in the app so WESL imports resolve.
        for (id, sh) in app.world().resource::<Assets<Shader>>().iter() {
            composer.set_shader(id, sh.clone());
        }
        match composer.get(default(), frag.shader.id(), &frag.shader_defs) {
            Ok(module) => {
                checked += 1;
                if let Err(err) = validate_browser_wgsl(&module) {
                    errors.push(format!("{path} ({:?}): {err}", frag.shader_defs));
                }
            }
            Err(err) => {
                errors.push(format!("{path} compose failed: {err:?}"));
            }
        }
    }
    assert!(
        checked >= 5,
        "expected at least 5 people fragment pipelines (skin, hair, hair_prepass, eye, cloth, indoor), checked {checked}"
    );
    assert!(
        errors.is_empty(),
        "people browser WGSL validation errors:\n{}",
        errors.join("\n")
    );
}
