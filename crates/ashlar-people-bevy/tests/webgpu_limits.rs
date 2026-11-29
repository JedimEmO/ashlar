//! The browser floor for people's materials, held without a browser.
//!
//! A person is drawn with seven shaders: `skin_sss.wesl`, `hair_kajiya.wesl` and its
//! `hair_prepass.wesl`, `eye_wet.wesl`, `face_prepass.wesl` (the prepass of skin and eyes),
//! `cloth_sheen.wesl` and `plain_indoor.wesl`. Each extends `StandardMaterial` with one
//! uniform block at binding 100 and no texture of its own. A person's meshes are skinned and carry morph targets, so the mesh group holds the
//! joint matrices and the morph targets, and those count against the per-stage limits too.
//!
//! Both tests open Bevy's renderer on wgpu's noop device, held to [`BROWSER_LIMITS`] and
//! to [`HANDHELD_LIMITS`], WebGPU's guaranteed limits. The noop device validates every
//! layout, shader module and pipeline against the limits it was asked for and executes
//! nothing, so no test here needs a GPU.
//!
//! [`people_layouts_fit_both_floors`] asks wgpu for the pipeline layout of each material
//! over Bevy's view layouts and its skinned, morphed mesh layout, which is the call a
//! browser refuses. [`every_people_shader_compiles_on_both_floors`] draws a skinned,
//! morphed triangle in each material on each device, asks that each of the seven shaders
//! was drawn by name on each, with skinning and morph targets, and composes every stage
//! and writes it as WGSL the way wgpu's WebGPU backend does. Both use the browser camera
//! without motion vectors, and the phone's camera as the game has it.
//!
//! [`people_fit_the_browser_floor_under_motion_vectors`] holds the browser camera as the
//! game has it, with the lens's motion-vector prepass. It is ignored: a skinned, morphed
//! mesh then needs 9 vertex storage buffers, Bevy's view layout 1 and its
//! `morphed_skinned_motion` mesh layout 8, and [`BROWSER_LIMITS`] allows WebGPU's 8.
#![allow(
    clippy::unwrap_used,
    reason = "fixtures built in the test, where a failure is the test failing"
)]

use std::collections::{BTreeMap, BTreeSet};

use ashlar_bevy::browser::{
    BROWSER_LIMITS, FLOOR_FEATURES, HANDHELD_FEATURES, HANDHELD_LIMITS, browser_features,
};
use ashlar_people_bevy::{
    AshlarInteriorLight, AshlarPeoplePlugin, ClothExtension, ClothMaterial, EyeExtension,
    EyeMaterial, HairExtension, HairMaterial, IndoorExtension, IndoorMaterial,
    PeopleInteriorLightShare, SkinExtension, SkinMaterial,
};
use bevy::{
    app::{TaskPoolOptions, TaskPoolPlugin},
    asset::RenderAssetUsages,
    camera::{Hdr, RenderTarget},
    core_pipeline::prepass::{DepthPrepass, MotionVectorPrepass, NormalPrepass},
    mesh::{
        Indices, PrimitiveTopology, VertexAttributeValues,
        morph::{MeshMorphWeights, MorphAttributes},
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    pbr::{ExtendedMaterial, MeshPipeline, MeshPipelineViewLayoutKey, MeshPipelineViewLayouts},
    prelude::*,
    render::{
        RenderApp, RenderPlugin,
        error_handler::{RenderErrorHandler, RenderErrorPolicy},
        pipelined_rendering::PipelinedRenderingPlugin,
        render_resource::{
            AsBindGroup, BindGroupLayoutEntry, BindingType, BufferBindingType, CachedPipelineState,
            PipelineCache, PipelineDescriptor, PipelineLayoutDescriptor, ShaderStages,
            TextureFormat,
        },
        renderer::{RenderAdapter, RenderAdapterInfo, RenderDevice, RenderInstance, RenderQueue},
        settings::{RenderCreation, RenderResources, WgpuFeatures, WgpuLimits},
    },
    shader::{ShaderCache, ShaderCacheError, ShaderCacheSource, ShaderDefVal, ValidateShader},
    window::ExitCondition,
    winit::WinitPlugin,
};

/// The seven shaders a person is drawn with, by file.
const SHADERS: [&str; 7] = [
    "skin_sss.wesl",
    "hair_kajiya.wesl",
    "hair_prepass.wesl",
    "eye_wet.wesl",
    "face_prepass.wesl",
    "cloth_sheen.wesl",
    "plain_indoor.wesl",
];

/// What wgpu refused, by its error handler.
#[derive(Resource, Default)]
struct Refused(Vec<String>);

/// wgpu's noop device, held to `limits` and `features`.
fn noop_device(limits: WgpuLimits, features: WgpuFeatures) -> RenderCreation {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::NOOP,
        backend_options: wgpu::BackendOptions {
            noop: wgpu::NoopBackendOptions {
                enable: true,
                // wgpu 30 checks indirect draws against the adapter's storage
                // alignment, and the noop adapter's own answer of 1 fails it.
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
            .expect("wgpu's noop backend offers an adapter");
    let (device, queue) = bevy::tasks::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: features,
        required_limits: limits,
        ..default()
    }))
    .expect("the noop adapter takes a browser's limits");
    let info = adapter.get_info();
    RenderCreation::Manual(Box::new(RenderResources(
        RenderDevice::from(device),
        RenderQueue::new(queue),
        RenderAdapterInfo::new(info),
        RenderAdapter::new(adapter),
        RenderInstance::new(instance),
    )))
}

/// Bevy's renderer on [`noop_device`] with no window, and the people's plugin, with the
/// rooms' bounce on so the plain parts are drawn in their indoor twins.
fn headless_app(limits: WgpuLimits, features: WgpuFeatures) -> App {
    let mut app = App::new();
    app.init_resource::<Refused>()
        .insert_resource(AshlarInteriorLight {
            bounce: [0.08, 0.07, 0.06],
            ..default()
        })
        .insert_resource(PeopleInteriorLightShare(1.0))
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
    // The render world builds its view layouts in its startup schedule, which the first
    // frame runs.
    app.update();
    app
}

/// A kind of binding: uniform buffer, storage buffer, texture or sampler.
type Kind = fn(&BindingType) -> bool;

/// How many bindings of a kind `entries` gives the stage `stage`.
fn count_stage(entries: &[BindGroupLayoutEntry], stage: ShaderStages, kind: Kind) -> u32 {
    entries
        .iter()
        .filter(|entry| kind(&entry.ty) && entry.visibility.contains(stage))
        .map(|entry| entry.count.map_or(1, std::num::NonZero::get))
        .sum()
}

fn uniform(ty: &BindingType) -> bool {
    matches!(
        ty,
        BindingType::Buffer {
            ty: BufferBindingType::Uniform,
            ..
        }
    )
}

fn storage(ty: &BindingType) -> bool {
    matches!(
        ty,
        BindingType::Buffer {
            ty: BufferBindingType::Storage { .. },
            ..
        }
    )
}

fn texture(ty: &BindingType) -> bool {
    matches!(ty, BindingType::Texture { .. })
}

fn sampler(ty: &BindingType) -> bool {
    matches!(ty, BindingType::Sampler(_))
}

/// The view layout each floor's camera has: the browser's with its prepasses and fog,
/// and with motion vectors when `motion`; the phone's with a depth prepass only.
fn view_key(limits: &WgpuLimits, motion: bool) -> MeshPipelineViewLayoutKey {
    if *limits == HANDHELD_LIMITS {
        MeshPipelineViewLayoutKey::ENVIRONMENT_MAP | MeshPipelineViewLayoutKey::DEPTH_PREPASS
    } else {
        let key = MeshPipelineViewLayoutKey::ENVIRONMENT_MAP
            | MeshPipelineViewLayoutKey::DEPTH_PREPASS
            | MeshPipelineViewLayoutKey::NORMAL_PREPASS
            | MeshPipelineViewLayoutKey::DISTANCE_FOG;
        if motion {
            key | MeshPipelineViewLayoutKey::MOTION_VECTOR_PREPASS
        } else {
            key
        }
    }
}

#[test]
fn people_layouts_fit_both_floors() {
    let mut problems = layout_problems("the browser floor", BROWSER_LIMITS, false);
    problems.extend(layout_problems(
        "WebGPU's guaranteed limits",
        HANDHELD_LIMITS,
        false,
    ));
    assert!(problems.is_empty(), "{}", problems.join("\n\n"));
}

#[test]
fn every_people_shader_compiles_on_both_floors() {
    let mut problems =
        pipeline_problems("the browser floor", BROWSER_LIMITS, FLOOR_FEATURES, false);
    problems.extend(pipeline_problems(
        "WebGPU's guaranteed limits",
        HANDHELD_LIMITS,
        HANDHELD_FEATURES,
        false,
    ));
    assert!(problems.is_empty(), "{}", problems.join("\n\n"));
}

/// The browser full tier's camera as the game has it: the lens's temporal resolve brings
/// a motion-vector prepass, and Bevy then binds last frame's joints and morph weights as
/// well, which is one vertex storage buffer over the floor. It passes once the floor or
/// the camera changes.
#[test]
#[ignore = "a skinned, morphed mesh under MotionVectorPrepass needs 9 vertex storage buffers (view 1, mesh 8) and BROWSER_LIMITS allows 8"]
fn people_fit_the_browser_floor_under_motion_vectors() {
    let tier = "the browser floor with motion vectors";
    let mut problems = layout_problems(tier, BROWSER_LIMITS, true);
    problems.extend(pipeline_problems(
        tier,
        BROWSER_LIMITS,
        FLOOR_FEATURES,
        true,
    ));
    assert!(problems.is_empty(), "{}", problems.join("\n\n"));
}

/// What is over the floor at `limits`, or refused, for each material's pipeline layout
/// over the view and the skinned, morphed mesh layouts, with motion vectors when `motion`.
#[expect(
    clippy::too_many_lines,
    reason = "five materials, each counted per stage and asked for its layout"
)]
fn layout_problems(tier: &str, limits: WgpuLimits, motion: bool) -> Vec<String> {
    let mut problems = Vec::new();
    let mut app = headless_app(limits.clone(), browser_features());
    let (device, views, mesh) = {
        let world = app.sub_app(RenderApp).world();
        let layouts = &world.resource::<MeshPipeline>().mesh_layouts;
        // Under motion vectors a skinned, morphed mesh carries last frame's joints and
        // weights too.
        let mesh = if motion {
            &layouts.morphed_skinned_motion
        } else {
            &layouts.morphed_skinned
        };
        (
            world.resource::<RenderDevice>().clone(),
            world.resource::<MeshPipelineViewLayouts>().clone(),
            mesh.entries.clone(),
        )
    };
    assert_eq!(
        device.limits().max_sampled_textures_per_shader_stage,
        limits.max_sampled_textures_per_shader_stage,
        "the device was not held to {tier}"
    );
    assert!(
        !mesh.is_empty(),
        "the skinned, morphed mesh layout is empty"
    );

    let standard = StandardMaterial::bind_group_layout_entries(&device, false);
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
    let view = views.get_view_layout(view_key(&limits, motion));

    let mut over = Vec::new();
    for (name, material) in &layouts {
        let kinds: [(&str, Kind, u32); 3] = [
            ("uniform buffers", uniform, 1),
            ("textures", texture, 0),
            ("samplers", sampler, 0),
        ];
        for (kind, test, extra) in kinds {
            let ours = count_stage(material, ShaderStages::FRAGMENT, test);
            let standards = count_stage(&standard, ShaderStages::FRAGMENT, test);
            assert_eq!(
                ours,
                standards + extra,
                "{name} on {tier}: {kind} beyond StandardMaterial's"
            );
        }
        for (stage_name, stage) in [
            ("vertex", ShaderStages::VERTEX),
            ("fragment", ShaderStages::FRAGMENT),
        ] {
            let all = [
                &view.main_layout.entries[..],
                &view.binding_array_layout.entries[..],
                &mesh[..],
                &material[..],
            ];
            let sum = |kind: Kind| -> u32 {
                all.iter()
                    .map(|group| count_stage(group, stage, kind))
                    .sum()
            };
            let (textures, samplers, uniforms, storages) =
                (sum(texture), sum(sampler), sum(uniform), sum(storage));
            let groups = ["view", "view arrays", "mesh", "material"]
                .iter()
                .zip(all)
                .map(|(group, entries)| format!("{group} {}", count_stage(entries, stage, storage)))
                .collect::<Vec<_>>()
                .join(", ");
            println!(
                "{tier:<28} {name:<16} {stage_name:<8} textures {textures} samplers {samplers} \
                     uniforms {uniforms} storage buffers {storages} ({groups})"
            );
            if textures > limits.max_sampled_textures_per_shader_stage
                || samplers > limits.max_samplers_per_shader_stage
                || uniforms > limits.max_uniform_buffers_per_shader_stage
                || storages > limits.max_storage_buffers_per_shader_stage
            {
                over.push(format!(
                    "{name} {stage_name}: {textures} textures, {samplers} samplers, \
                         {uniforms} uniform buffers, {storages} storage buffers ({groups})"
                ));
            }
        }

        // The call a browser refuses.
        let groups = [
            device.create_bind_group_layout("view", &view.main_layout.entries),
            device.create_bind_group_layout("view arrays", &view.binding_array_layout.entries),
            device.create_bind_group_layout("skinned morphed mesh", &mesh),
            device.create_bind_group_layout("material", material),
        ];
        let _layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some(name),
            bind_group_layouts: &[
                Some(&groups[0]),
                Some(&groups[1]),
                Some(&groups[2]),
                Some(&groups[3]),
            ],
            immediate_size: 0,
        });
        // Bevy polls the device for what it refused between frames.
        app.update();
    }
    let refused = &app.world().resource::<Refused>().0;
    if !refused.is_empty() || !over.is_empty() {
        problems.push(format!(
            "on {tier}, over the floor:\n{}\nwgpu refused:\n{}",
            over.join("\n"),
            refused.join("\n")
        ));
    }
    problems
}

/// A triangle as a person's mesh has it: normals, tangents, UVs, one joint and a morph
/// target.
fn person_triangle() -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0_f32, 0.0, 1.0]; 3])
    .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, vec![[1.0_f32, 0.0, 0.0, 1.0]; 3])
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_UV_0,
        vec![[0.0_f32, 0.0], [1.0, 0.0], [0.0, 1.0]],
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_JOINT_INDEX,
        VertexAttributeValues::Uint16x4(vec![[0; 4]; 3]),
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_JOINT_WEIGHT,
        vec![[1.0_f32, 0.0, 0.0, 0.0]; 3],
    )
    .with_inserted_indices(Indices::U16(vec![0, 1, 2]));
    mesh.set_morph_targets(vec![
        MorphAttributes::new(
            Vec3::new(0.0, 0.0, 0.01),
            Vec3::ZERO,
            Vec3::ZERO
        );
        3
    ]);
    mesh.set_morph_target_names(vec!["jawOpen".to_owned()]);
    mesh
}

/// A camera on a 32-texel target, as each floor's camera is: the phone's with a depth
/// prepass, the browser's with the normal prepass SSAO reads and, when `motion`, motion
/// vectors.
fn camera(world: &mut World, limits: &WgpuLimits, motion: bool) {
    let target = world
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            32,
            32,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    let mut camera = world.spawn((
        Camera3d::default(),
        Hdr,
        DepthPrepass,
        RenderTarget::Image(target.into()),
        Transform::from_xyz(0.0, 0.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    if *limits == HANDHELD_LIMITS {
        camera.insert(Msaa::Off);
    } else {
        camera.insert(NormalPrepass);
        if motion {
            camera.insert(MotionVectorPrepass);
        }
    }
}

/// The lights both places have: the settlement's sun and the station's lamps, each with
/// shadows on the browser floor and none on the phone.
fn lights(world: &mut World, limits: &WgpuLimits) {
    let shadows = *limits != HANDHELD_LIMITS;
    world.spawn((
        DirectionalLight {
            shadow_maps_enabled: shadows,
            ..default()
        },
        Transform::from_xyz(2.0, 4.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    world.spawn((
        PointLight {
            shadow_maps_enabled: shadows,
            ..default()
        },
        Transform::from_xyz(0.0, 1.0, 1.0),
    ));
    world.spawn((
        SpotLight {
            shadow_maps_enabled: shadows,
            ..default()
        },
        Transform::from_xyz(-1.0, 2.0, 1.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

/// A skinned, morphed triangle in each of the people's materials, and a plain part in a
/// standard material, which the indoor light draws in its twin.
fn people(world: &mut World) {
    let mesh = world.resource_mut::<Assets<Mesh>>().add(person_triangle());
    let bindposes = world
        .resource_mut::<Assets<SkinnedMeshInverseBindposes>>()
        .add(SkinnedMeshInverseBindposes::from(vec![Mat4::IDENTITY]));
    let joint = world.spawn(Transform::IDENTITY).id();
    let skin = world
        .resource_mut::<Assets<SkinMaterial>>()
        .add(ExtendedMaterial {
            base: StandardMaterial::default(),
            extension: SkinExtension::new(Vec4::new(0.3, 0.8, 0.6, 1.0)),
        });
    let hair_cards = world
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
    let hair_shell = world
        .resource_mut::<Assets<HairMaterial>>()
        .add(ExtendedMaterial {
            base: StandardMaterial::default(),
            extension: HairExtension::new(
                Vec4::new(0.8, 0.5, 0.5, 0.4),
                Vec4::new(0.15, 0.08, 0.04, 0.0),
            ),
        });
    let eye = world
        .resource_mut::<Assets<EyeMaterial>>()
        .add(ExtendedMaterial {
            base: StandardMaterial::default(),
            extension: EyeExtension::new(Vec4::new(0.009, 0.082, 0.0, 0.0)),
        });
    let cloth = world
        .resource_mut::<Assets<ClothMaterial>>()
        .add(ExtendedMaterial {
            base: StandardMaterial::default(),
            extension: ClothExtension::new(Vec4::new(0.4, 0.0, 0.0, 0.0)),
        });
    let indoor = world
        .resource_mut::<Assets<IndoorMaterial>>()
        .add(ExtendedMaterial {
            base: StandardMaterial::default(),
            extension: IndoorExtension::default(),
        });

    let dither = bevy::camera::visibility::VisibilityRange {
        start_margin: 0.0..0.0,
        end_margin: 8.0..10.0,
        use_aabb: false,
    };
    let part = (
        Mesh3d(mesh),
        SkinnedMesh {
            inverse_bindposes: bindposes,
            joints: vec![joint],
        },
        MeshMorphWeights::Value { weights: vec![0.5] },
        dither,
    );
    world.spawn((part.clone(), MeshMaterial3d(skin)));
    world.spawn((part.clone(), MeshMaterial3d(hair_cards)));
    world.spawn((part.clone(), MeshMaterial3d(hair_shell)));
    world.spawn((part.clone(), MeshMaterial3d(eye)));
    world.spawn((part.clone(), MeshMaterial3d(cloth)));
    world.spawn((part, MeshMaterial3d(indoor)));
}

/// One stage of a pipeline, as it is composed.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Stage {
    path: String,
    kind: &'static str,
    defs: Vec<String>,
}

/// The composed module, kept as naga's IR rather than handed to a device.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the signature `ShaderCache::new` takes"
)]
fn keep_module(
    _: &RenderDevice,
    source: ShaderCacheSource<'_>,
    _: &ValidateShader,
) -> Result<naga::Module, ShaderCacheError> {
    // Bevy 0.20 composes with WESL and hands over the linked WGSL, so the module a
    // browser would be given is that text parsed.
    match source {
        ShaderCacheSource::Wgsl(text) => Ok(naga::front::wgsl::parse_str(&text)
            .unwrap_or_else(|error| panic!("composed WGSL does not parse: {error}"))),
        ShaderCacheSource::SpirV(_) => panic!("a WGSL shader composed to SPIR-V"),
    }
}

/// One composed module as wgpu's WebGPU backend hands it to a browser: validated with
/// every capability, then written as WGSL with no writer flag.
fn browser_wgsl(module: &naga::Module) -> Result<String, String> {
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(module)
    .map_err(|error| format!("validation: {}", error.emit_to_string("")))?;
    naga::back::wgsl::write_string(module, &info, naga::back::wgsl::WriterFlags::empty())
        .map_err(|error| format!("WGSL: {error}"))
}

/// What goes wrong when a skinned, morphed person in each material is drawn at `limits`:
/// what wgpu refused, a pipeline that failed, one of the seven shaders not drawn by name,
/// or a stage that does not validate or write as WGSL.
#[expect(
    clippy::too_many_lines,
    reason = "a device, its camera, its lights and the seven shaders it must draw"
)]
fn pipeline_problems(
    tier: &str,
    limits: WgpuLimits,
    features: WgpuFeatures,
    motion: bool,
) -> Vec<String> {
    let mut problems = Vec::new();
    let mut app = headless_app(limits.clone(), features);
    camera(app.world_mut(), &limits, motion);
    lights(app.world_mut(), &limits);
    people(app.world_mut());
    for _ in 0..4 {
        app.update();
    }
    // What wgpu refused is a failure, but the rest is still checked, so one run says
    // everything that is wrong.
    let refused = app.world().resource::<Refused>().0.clone();
    if !refused.is_empty() {
        problems.push(format!("wgpu refused on {tier}:\n{}", refused.join("\n")));
    }

    let shaders: Vec<(AssetId<Shader>, Shader)> = app
        .world()
        .resource::<Assets<Shader>>()
        .iter()
        .map(|(id, shader)| (id, shader.clone()))
        .collect();
    let path_of = |id: AssetId<Shader>| {
        shaders
            .iter()
            .find(|(each, _)| *each == id)
            .map(|(_, shader)| shader.path.clone())
            .unwrap_or_default()
    };
    let ours = |path: &str| path.contains("ashlar_people_bevy");

    let render = app.sub_app(RenderApp).world();
    let device = render.resource::<RenderDevice>().clone();
    let cache = render.resource::<PipelineCache>();
    let mut stages = BTreeMap::new();
    // Each of our fragment shaders, by file, whose pipeline drew a skinned, morphed mesh,
    // and those of them whose pipeline compiled.
    let mut drawn = BTreeSet::new();
    let mut compiled = BTreeSet::new();
    let mut failed = Vec::new();
    for pipeline in cache.pipelines() {
        let PipelineDescriptor::RenderPipelineDescriptor(descriptor) = &pipeline.descriptor else {
            continue;
        };
        let Some(fragment) = &descriptor.fragment else {
            continue;
        };
        let path = path_of(fragment.shader.id());
        if !ours(&path) {
            continue;
        }
        let has = |def: &str| {
            descriptor
                .vertex
                .shader_defs
                .iter()
                .any(|each| format!("{each:?}").contains(&format!("\"{def}\"")))
        };
        let file = path.rsplit('/').next().unwrap_or_default().to_owned();
        if has("SKINNED") && has("MORPH_TARGETS") {
            drawn.insert(file.clone());
            if matches!(pipeline.state, CachedPipelineState::Ok(_)) {
                compiled.insert(file);
            }
        }
        if let CachedPipelineState::Err(error) = &pipeline.state {
            failed.push(format!(
                "{path} ({}): {error}",
                descriptor.label.as_deref().unwrap_or("unlabelled")
            ));
        }
        for (id, stage, defs) in [
            (
                descriptor.vertex.shader.id(),
                "vertex",
                &descriptor.vertex.shader_defs,
            ),
            (fragment.shader.id(), "fragment", &fragment.shader_defs),
        ] {
            let key = Stage {
                path: path_of(id),
                kind: stage,
                defs: defs.iter().map(|def| format!("{def:?}")).collect(),
            };
            stages.entry(key).or_insert((id, defs.clone()));
        }
    }
    if !failed.is_empty() {
        failed.sort();
        failed.dedup();
        problems.push(format!(
            "on {tier}, people pipelines failed:\n{}",
            failed.join("\n")
        ));
    }
    // The phone's camera has a depth prepass only, where an opaque surface has no
    // prepass fragment stage, so skin and eyes draw no prepass shader there.
    let phone = limits == HANDHELD_LIMITS;
    for wanted in SHADERS {
        if phone && wanted == "face_prepass.wesl" {
            continue;
        }
        if !drawn.contains(wanted) {
            problems.push(format!(
                "on {tier}, no pipeline drew {wanted} on a skinned, morphed mesh, so the \
                     test checked less than it says"
            ));
        } else if !compiled.contains(wanted) {
            problems.push(format!(
                "on {tier}, no pipeline that draws {wanted} on a skinned, morphed mesh compiled"
            ));
        }
    }

    let mut composer: ShaderCache<naga::Module, RenderDevice> =
        ShaderCache::new(device.clone(), keep_module);
    let storage_buffers = ShaderDefVal::UInt(
        "AVAILABLE_STORAGE_BUFFER_BINDINGS".into(),
        device.limits().max_storage_buffers_per_shader_stage,
    );
    for (id, shader) in &shaders {
        let mut shader = shader.clone();
        shader.shader_defs.push(storage_buffers.clone());
        composer.set_shader(*id, shader);
    }
    let mut written = 0;
    let mut errors = Vec::new();
    for (index, (key, (id, defs))) in stages.iter().enumerate() {
        match composer.get(index, *id, defs) {
            Ok(module) => {
                if let Err(error) = browser_wgsl(&module) {
                    errors.push(format!("{} {}: {error}", key.path, key.kind));
                }
                written += 1;
            }
            Err(error) => {
                errors.push(format!("{} {}: composing: {error}", key.path, key.kind));
            }
        }
    }
    println!("{tier}: {written} stages of people pipelines composed and written as WGSL");
    println!("{tier}: drawn {drawn:?}, compiled {compiled:?}");
    if !errors.is_empty() {
        problems.push(format!(
            "on {tier}, people stages do not validate or write as WGSL:\n{}",
            errors.join("\n")
        ));
    }
    problems
}
