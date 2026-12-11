//! The browser floor, held without a browser.
//!
//! A browser's WebGPU device lets one shader stage sample so many textures and
//! write so many storage textures, and the count is not per bind group: wgpu
//! sums every layout of a pipeline. What a surface costs is Bevy's view
//! bindings, plus the six `StandardMaterial` always declares, plus whatever the
//! extension adds. A surface over the limit does not draw badly, it does not
//! draw: the pipeline layout is refused, and Bevy quits.
//!
//! The limits are [`BROWSER_LIMITS`], WebGPU's guaranteed limits with 24
//! sampled and 8 storage textures per stage, and [`HANDHELD_LIMITS`], the
//! guaranteed limits unchanged, for the phone frame. Four tests hold them,
//! and they split what can be known without a device from what cannot.
//!
//! [`every_surface_variant_fits_the_browser_floor`] runs on tables. Its half of
//! the sum that is ours it measures: the textures and samplers
//! `anti_tiling.wesl` declares in the material group once a variant's shader
//! defs have chosen its branches. Bevy's half it cannot measure, because
//! `AsBindGroup::bind_group_layout_entries` and the view layouts both want a
//! `RenderDevice`, so that half is the tables below, [`STANDARD_MATERIAL`],
//! [`view_textures`] and [`view_samplers`].
//!
//! [`the_real_layouts_fit_a_browser_device`] keeps those tables honest. It
//! opens Bevy's renderer on wgpu's noop device, asked for the browser floor and
//! the features a browser can report, takes the real bind group layouts of each
//! material and of each camera in [`cameras`], checks the tables against them,
//! and asks wgpu for the pipeline layout itself, which is the call a browser
//! refuses. The noop device validates every layout, shader module and pipeline
//! against the limits it was asked for and executes nothing, so no test here
//! needs a GPU.
//!
//! A pipeline within the floor can still be one a browser cannot compile. wgpu's
//! WebGPU backend validates each composed module and writes it as WGSL for the
//! browser, and a module its writer refuses is a panic in the page.
//! [`every_ashlar_pipeline_validates_and_writes_wgsl`] draws every surface on
//! every camera of both devices, then writes each of ashlar's stages the way
//! that backend does. With `ASHLAR_WGSL_DUMP=<dir>` it leaves each stage there,
//! for the browser's own compiler to read; a relative `<dir>` is taken from
//! the workspace root. `just webgpu` runs the file with no feature, with
//! the strand wind shaders, and with those, scatter and water.
//!
//! The air is held there too. The slice's camera carries `AshlarHaze`, so
//! Bevy's volumetric fog pipeline is made on the browser floor, and its stages
//! are written beside ashlar's own: it is Bevy's shader, but it reaches the
//! browser with the slice and nobody had compiled it in one. The sun and a
//! shadowed spot carry `VolumetricLight`. An emitter of each particle blend,
//! lit and unlit, stands in front of the cameras of both tiers, so the
//! particle compute pipeline and every draw variant are validated on each
//! device, the handheld tier with its own particle budget and no haze. Each
//! tier's [`Frame`] then asks that the haze and the particle pipelines did
//! compile, and that the handheld tier made no haze pipeline at all.
//!
//! The lens is held there as well. The slice's camera is what a temporal
//! lens makes it: Bevy's TAA with its motion-vector prepass, the temporal
//! shadow filter and Gaussian depth of field, and no FXAA; a second slice
//! camera is the handheld
//! slice's, with FXAA and no temporal filter. The sun and the shadowed spot
//! carry `AshlarSoftShadow`, so the shadow shaders are the patched ones, and
//! the test asks that they are. Bevy's TAA and depth of field stages are
//! written as WGSL beside ashlar's, and every particle draw is
//! made both ways, drawn after the resolve and in the transparent phase.
//!
//! [`the_page_check_demands_the_floor`] holds the page check to the same
//! numbers and features, so the page refuses exactly the adapters these tests
//! would, and [`the_frame_needs_every_floor_feature`] holds that each feature
//! it demands is one the frame cannot draw without.
#![allow(
    clippy::unwrap_used,
    reason = "fixtures built in the test, where a failure is the test failing"
)]

use ashlar_bevy::{
    anti_tiling::{
        AntiTilingMaterial, AntiTilingUniform, SurfaceQuality, TerrainSplatExtension,
        TerrainSplatMaterial, WGSL,
    },
    browser::{
        BROWSER_LIMITS, FLOOR_FEATURES, HANDHELD_FEATURES, HANDHELD_LIMITS, browser_features,
    },
    environment::{AshlarAtmosphere, AshlarSkyMaterial, AshlarSoftShadow},
    haze::AshlarHaze,
    impostor::{ImpostorExtension, ImpostorMaterial},
    particles::{
        AshlarEffect, AshlarEmitter, AshlarParticleBudget, ParticleBlend, ParticleLight,
        render::{DRAW_LABEL, SIMULATE_LABEL},
    },
};
use bevy::{
    anti_alias::{fxaa::Fxaa, taa::TemporalAntiAliasing},
    app::{TaskPoolOptions, TaskPoolPlugin},
    asset::RenderAssetUsages,
    camera::{Hdr, RenderTarget},
    core_pipeline::{
        prepass::{DepthPrepass, MotionVectorPrepass, NormalPrepass},
        tonemapping::Tonemapping,
    },
    light::EnvironmentMapLight,
    light::ShadowFilteringMethod,
    mesh::{Indices, MeshVertexAttribute, PrimitiveTopology, VertexAttributeValues, VertexFormat},
    pbr::{MeshPipelineViewLayoutKey, MeshPipelineViewLayouts, ScreenSpaceAmbientOcclusion},
    post_process::{
        bloom::Bloom,
        dof::{DepthOfField, DepthOfFieldMode},
    },
    prelude::*,
    render::{
        RenderApp, RenderPlugin,
        camera::MipBias,
        error_handler::{RenderErrorHandler, RenderErrorPolicy},
        pipelined_rendering::PipelinedRenderingPlugin,
        render_resource::{
            AsBindGroup, BindGroupLayoutEntry, BindingType, PipelineCache, PipelineDescriptor,
            PipelineLayoutDescriptor, ShaderStages, TextureFormat,
        },
        renderer::RenderDevice,
        settings::{WgpuFeatures, WgpuLimits},
    },
    shader::{ShaderCache, ShaderCacheError, ShaderCacheSource, ShaderDefVal, ValidateShader},
    window::ExitCondition,
    winit::WinitPlugin,
};

/// The textures `StandardMaterial` declares in the material group.
///
/// Six with none of Bevy's optional `pbr_*_textures` features, which is how
/// this workspace and the web demo build it: base colour, emissive, metallic
/// and roughness, occlusion, normal and depth. An extended material carries
/// all six whether it binds them or not.
const STANDARD_MATERIAL: u32 = 6;

/// The samplers `StandardMaterial` declares in the material group: one beside
/// each of its six textures.
const STANDARD_MATERIAL_SAMPLERS: u32 = 6;

/// The textures Bevy 0.20's mesh view layouts declare for a camera.
///
/// Two always: the point and directional shadow maps. The view transmission
/// texture is a camera's choice since 0.20, as the rest are, one flag at a time. A
/// table and not a call because the layouts want a device;
/// [`the_real_layouts_fit_a_browser_device`] holds it against them.
fn view_textures(key: MeshPipelineViewLayoutKey) -> u32 {
    let each = [
        (MeshPipelineViewLayoutKey::ENVIRONMENT_MAP, 2),
        (MeshPipelineViewLayoutKey::TONEMAP_IN_SHADER, 1),
        (MeshPipelineViewLayoutKey::SCREEN_SPACE_AMBIENT_OCCLUSION, 1),
        (MeshPipelineViewLayoutKey::DEPTH_PREPASS, 1),
        (MeshPipelineViewLayoutKey::NORMAL_PREPASS, 1),
        (MeshPipelineViewLayoutKey::MOTION_VECTOR_PREPASS, 1),
        (MeshPipelineViewLayoutKey::DEFERRED_PREPASS, 1),
        (MeshPipelineViewLayoutKey::VIEW_TRANSMISSION_TEXTURE, 1),
    ];
    2 + each
        .into_iter()
        .filter(|(flag, _)| key.contains(*flag))
        .map(|(_, textures)| textures)
        .sum::<u32>()
}

/// The samplers Bevy 0.20's mesh view layouts declare for a camera.
///
/// Two always: the comparison samplers of the two shadow maps. One more for
/// the transmission texture, one for an environment map and one for the
/// lookup table of tonemapping in the mesh shader. Held against Bevy's layouts
/// as [`view_textures`] is.
fn view_samplers(key: MeshPipelineViewLayoutKey) -> u32 {
    let each = [
        (MeshPipelineViewLayoutKey::ENVIRONMENT_MAP, 1),
        (MeshPipelineViewLayoutKey::TONEMAP_IN_SHADER, 1),
        (MeshPipelineViewLayoutKey::VIEW_TRANSMISSION_TEXTURE, 1),
    ];
    2 + each
        .into_iter()
        .filter(|(flag, _)| key.contains(*flag))
        .map(|(_, samplers)| samplers)
        .sum::<u32>()
}

/// One camera a browser build draws a surface on, and the floor it must fit.
struct BrowserCamera {
    /// What a failure calls it.
    name: &'static str,
    /// The view layout it binds.
    key: MeshPipelineViewLayoutKey,
    /// Samplers a Bevy feature this workspace leaves off would add to the view.
    extra_samplers: u32,
    /// The most storage textures the frame's compute passes write per stage.
    storage: u32,
    /// The limits a device must offer to draw it.
    floor: WgpuLimits,
}

/// The cameras of the browser builds, with the floor each must fit.
///
/// The web demo's full tier binds an environment map, screen-space occlusion
/// and the depth and normal prepasses it requires. That is 18 textures beside
/// a surface, and Bevy's occlusion writes 5 storage textures and its
/// environment-map filter 6, which is why the floor is above WebGPU's 16 and
/// 4. The slice's camera adds distance fog and, under its temporal lens, the
/// motion-vector prepass: 19 of 24. The handheld tier drops the occlusion and
/// fits the guaranteed limits exactly. The last row is not built and holds
/// headroom: Bevy's own soft shadows would bind two view samplers more, which
/// reaches the sampler limit of 16. Ashlar's soft shadows read the shadow map
/// with `textureLoad` and bind none.
fn cameras() -> [BrowserCamera; 6] {
    let lit = MeshPipelineViewLayoutKey::ENVIRONMENT_MAP;
    let full = lit
        | MeshPipelineViewLayoutKey::SCREEN_SPACE_AMBIENT_OCCLUSION
        | MeshPipelineViewLayoutKey::DEPTH_PREPASS
        | MeshPipelineViewLayoutKey::NORMAL_PREPASS;
    [
        BrowserCamera {
            name: "the slice",
            // With the copy of the frame its panes and its water read, which
            // the game's camera carries (`ScreenSpaceTransmission`).
            key: full
                | MeshPipelineViewLayoutKey::MOTION_VECTOR_PREPASS
                | MeshPipelineViewLayoutKey::DISTANCE_FOG
                | MeshPipelineViewLayoutKey::VIEW_TRANSMISSION_TEXTURE,
            extra_samplers: 0,
            storage: 6,
            floor: BROWSER_LIMITS,
        },
        BrowserCamera {
            name: "the web demo, full tier",
            key: full,
            extra_samplers: 0,
            storage: 5,
            floor: BROWSER_LIMITS,
        },
        BrowserCamera {
            name: "the web demo, handheld tier",
            key: lit | MeshPipelineViewLayoutKey::DEPTH_PREPASS,
            extra_samplers: 0,
            storage: 0,
            floor: HANDHELD_LIMITS,
        },
        BrowserCamera {
            name: "a game's camera, tonemapped in the shader",
            key: lit | MeshPipelineViewLayoutKey::TONEMAP_IN_SHADER,
            extra_samplers: 0,
            storage: 0,
            floor: BROWSER_LIMITS,
        },
        BrowserCamera {
            name: "the slice without a temporal filter, handheld",
            key: full
                | MeshPipelineViewLayoutKey::DISTANCE_FOG
                | MeshPipelineViewLayoutKey::VIEW_TRANSMISSION_TEXTURE,
            extra_samplers: 0,
            storage: 6,
            floor: BROWSER_LIMITS,
        },
        BrowserCamera {
            name: "headroom: Bevy's experimental PCSS samplers, which ashlar does not use",
            key: full | MeshPipelineViewLayoutKey::MOTION_VECTOR_PREPASS,
            extra_samplers: 2,
            storage: 6,
            floor: BROWSER_LIMITS,
        },
    ]
}

/// One way the surface shader is compiled, and the material that draws it.
struct Variant {
    /// What a failure calls it.
    name: &'static str,
    /// The shader defs that pick its bindings.
    defs: &'static [&'static str],
    /// The material group's real layout, for the test that has a device.
    layout: fn(&RenderDevice) -> Vec<BindGroupLayoutEntry>,
}

/// Every variant a surface is drawn as.
fn variants() -> [Variant; 2] {
    [
        Variant {
            name: "a wall, floor or prop",
            defs: &[],
            layout: |device| AntiTilingMaterial::bind_group_layout_entries(device, false),
        },
        Variant {
            name: "splatted terrain",
            defs: &["ASHLAR_TERRAIN_SPLAT"],
            layout: |device| TerrainSplatMaterial::bind_group_layout_entries(device, false),
        },
    ]
}

/// The bindings `wesl` declares in the material group with `defs` set whose
/// type starts with `kind`.
///
/// A reading of the `@if` each binding carries and nothing more: a condition
/// is names joined by `&&`, each bare or negated, which is all the file uses
/// around its bindings. A condition this does not know is a panic, because
/// skipping one would count a binding that is not compiled, or miss one that is.
fn declared(wesl: &str, defs: &[&str], kind: &str) -> Vec<u32> {
    const GROUP: &str = "@group(constants::MATERIAL_BIND_GROUP)";
    let mut bindings = Vec::new();
    for line in wesl.lines() {
        let line = line.trim();
        let Some((before, after)) = line.split_once(GROUP) else {
            continue;
        };
        if !after.contains(&format!(": {kind}")) {
            continue;
        }
        let compiled = match before.trim() {
            "" => true,
            guard => {
                let condition = guard
                    .strip_prefix("@if(")
                    .and_then(|rest| rest.strip_suffix(')'))
                    .unwrap_or_else(|| panic!("a guard this test cannot evaluate: {line}"));
                assert!(
                    !condition.contains("||") && !condition.contains('('),
                    "a condition this test cannot evaluate: {line}"
                );
                condition
                    .split("&&")
                    .all(|term| match term.trim().strip_prefix('!') {
                        Some(name) => !defs.contains(&name.trim()),
                        None => defs.contains(&term.trim()),
                    })
            }
        };
        if compiled {
            let binding = after
                .split_once("@binding(")
                .and_then(|(_, rest)| rest.split_once(')'))
                .and_then(|(number, _)| number.parse().ok())
                .unwrap_or_else(|| panic!("a binding without a number: {line}"));
            bindings.push(binding);
        }
    }
    bindings
}

/// The texture bindings `wgsl` declares in the material group with `defs` set.
fn declared_textures(wgsl: &str, defs: &[&str]) -> Vec<u32> {
    declared(wgsl, defs, "texture_")
}

/// The sampler bindings `wgsl` declares in the material group with `defs` set.
fn declared_samplers(wgsl: &str, defs: &[&str]) -> Vec<u32> {
    declared(wgsl, defs, "sampler")
}

/// How many textures the fragment stage can see in `entries`.
fn fragment_textures(entries: &[BindGroupLayoutEntry]) -> u32 {
    fragment_count(entries, |ty| matches!(ty, BindingType::Texture { .. }))
}

/// How many samplers the fragment stage can see in `entries`.
fn fragment_samplers(entries: &[BindGroupLayoutEntry]) -> u32 {
    fragment_count(entries, |ty| matches!(ty, BindingType::Sampler(_)))
}

/// The fragment-visible bindings in `entries` whose type `kind` accepts.
fn fragment_count(entries: &[BindGroupLayoutEntry], kind: fn(&BindingType) -> bool) -> u32 {
    entries
        .iter()
        .filter(|entry| kind(&entry.ty) && entry.visibility.contains(ShaderStages::FRAGMENT))
        .map(|entry| entry.count.map_or(1, std::num::NonZero::get))
        .sum()
}

#[test]
fn every_surface_variant_fits_the_browser_floor() {
    let mut over = Vec::new();
    for variant in variants() {
        for pass in [&[][..], &["PREPASS_PIPELINE"][..]] {
            let defs: Vec<&str> = variant.defs.iter().chain(pass).copied().collect();
            let ours = u32::try_from(declared_textures(WGSL, &defs).len()).unwrap();
            let our_samplers = u32::try_from(declared_samplers(WGSL, &defs).len()).unwrap();
            for camera in cameras() {
                let floor = &camera.floor;
                let textures = view_textures(camera.key) + STANDARD_MATERIAL + ours;
                let samplers = view_samplers(camera.key)
                    + camera.extra_samplers
                    + STANDARD_MATERIAL_SAMPLERS
                    + our_samplers;
                let texture_limit = floor.max_sampled_textures_per_shader_stage;
                let sampler_limit = floor.max_samplers_per_shader_stage;
                println!(
                    "{:<24} {:<20} {:<42} textures {textures:>2} of {texture_limit} \
                     ({} spare), samplers {samplers:>2} of {sampler_limit} ({} spare)",
                    variant.name,
                    if pass.is_empty() {
                        "main pass"
                    } else {
                        "prepass"
                    },
                    camera.name,
                    i64::from(texture_limit) - i64::from(textures),
                    i64::from(sampler_limit) - i64::from(samplers),
                );
                if textures > texture_limit {
                    over.push(format!(
                        "{} ({defs:?}) on {}: {textures} textures of {texture_limit}",
                        variant.name, camera.name
                    ));
                }
                if samplers > sampler_limit {
                    over.push(format!(
                        "{} ({defs:?}) on {}: {samplers} samplers of {sampler_limit}",
                        variant.name, camera.name
                    ));
                }
            }
        }
    }
    for camera in cameras() {
        let limit = camera.floor.max_storage_textures_per_shader_stage;
        if camera.storage > limit {
            over.push(format!(
                "{}: its frame writes {} storage textures of {limit}",
                camera.name, camera.storage
            ));
        }
    }
    assert!(
        over.is_empty(),
        "over the floor a browser's fragment stage is held to:\n{}",
        over.join("\n")
    );
}

/// The shader defs Bevy sets on a surface whose material has a clearcoat,
/// anisotropy or either transmission, and on a camera with an environment
/// map, which is what the sheen reads.
const LOBE_DEFS: [&str; 6] = [
    "STANDARD_MATERIAL_CLEARCOAT",
    "STANDARD_MATERIAL_ANISOTROPY",
    "STANDARD_MATERIAL_SPECULAR_TRANSMISSION",
    "STANDARD_MATERIAL_DIFFUSE_TRANSMISSION",
    "STANDARD_MATERIAL_DIFFUSE_OR_SPECULAR_TRANSMISSION",
    "ENVIRONMENT_MAP",
];

/// A lobe costs a surface no texture.
///
/// Clearcoat and anisotropy are numbers on `StandardMaterial`, with their
/// maps behind Bevy features this workspace leaves off. A stained pane reads
/// the frame behind it from the view transmission texture, and the sheen
/// reads the environment map, both of which [`view_textures`] already
/// counts. So the shader declares the same four textures with every lobe's
/// def set as with none, and the sums above stand for a lobed surface too.
/// The layout is the material type's and no field of a material changes it,
/// which [`the_real_layouts_fit_a_browser_device`] holds against a device.
#[test]
fn a_lobe_declares_no_texture_of_its_own() {
    for variant in variants() {
        let plain = declared_textures(WGSL, variant.defs);
        let lobed: Vec<&str> = variant.defs.iter().copied().chain(LOBE_DEFS).collect();
        assert_eq!(
            declared_textures(WGSL, &lobed),
            plain,
            "{}: a lobe's shader def changes the textures the shader declares",
            variant.name
        );
        assert_eq!(plain.len(), 4, "{}", variant.name);
    }
}

/// What wgpu said while the test made its layouts.
#[derive(Resource, Default)]
struct Refused(Vec<String>);

/// wgpu's noop device, asked for `limits` and `features`, as Bevy's renderer
/// takes it.
///
/// The noop adapter offers every feature and large limits, and wgpu-core
/// holds a device to what it was asked for, so this device validates every
/// layout, shader module and pipeline as a browser's device at `limits`
/// would, and executes nothing.
fn browser_device(
    limits: WgpuLimits,
    features: WgpuFeatures,
) -> bevy::render::settings::RenderCreation {
    use bevy::render::{
        renderer::{RenderAdapter, RenderAdapterInfo, RenderInstance, RenderQueue},
        settings::RenderResources,
    };

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::NOOP,
        backend_options: wgpu::BackendOptions {
            noop: wgpu::NoopBackendOptions {
                enable: true,
                // wgpu 30 checks indirect draws against the adapter\'s storage
                // alignment, and the noop adapter\'s own answer of 1 fails it.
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
    bevy::render::settings::RenderCreation::Manual(Box::new(RenderResources(
        RenderDevice::from(device),
        RenderQueue::new(queue),
        RenderAdapterInfo::new(info),
        RenderAdapter::new(adapter),
        RenderInstance::new(instance),
    )))
}

/// Bevy's renderer on [`browser_device`] at `limits` and `features`, with no
/// window, and `ashlar` as the plugin that brings ashlar's shaders.
///
/// The plugin set is `tests/draw.rs`'s studio. Bevy decides its view bindings
/// from the device at run time, so it lays the view out as it does in a
/// browser. `quality` is inserted before the plugins finish, which is when the
/// surface shader is registered.
fn browser_app<M>(
    limits: WgpuLimits,
    features: WgpuFeatures,
    quality: SurfaceQuality,
    ashlar: impl bevy::app::Plugins<M>,
) -> App {
    let mut app = App::new();
    // The phone frame's particle pool, as the web demo inserts it beside the
    // phone's surface quality.
    if quality == SurfaceQuality::HANDHELD {
        app.insert_resource(AshlarParticleBudget::HANDHELD);
    }
    app.init_resource::<Refused>()
        .insert_resource(quality)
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
                    render_creation: browser_device(limits, features),
                    synchronous_pipeline_compilation: true,
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .set(TaskPoolPlugin {
                    task_pool_options: TaskPoolOptions::with_num_threads(3),
                })
                .disable::<WinitPlugin>()
                .disable::<bevy::gilrs::GilrsPlugin>()
                .disable::<PipelinedRenderingPlugin>()
                .disable::<bevy::log::LogPlugin>(),
        )
        .add_plugins(ashlar);
    app.finish();
    app.cleanup();
    // The render world builds its view layouts in its startup schedule, which
    // the first frame runs.
    app.update();
    app
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "two devices, each held to its tables and asked for its layouts"
)]
fn the_real_layouts_fit_a_browser_device() {
    for (device_name, limits) in [
        ("the browser floor", BROWSER_LIMITS),
        ("WebGPU's guaranteed limits", HANDHELD_LIMITS),
    ] {
        let mut app = browser_app(
            limits.clone(),
            browser_features(),
            SurfaceQuality::default(),
            ashlar_bevy::anti_tiling::AntiTilingPlugin,
        );
        let (device, views) = {
            let world = app.sub_app(RenderApp).world();
            (
                world.resource::<RenderDevice>().clone(),
                world.resource::<MeshPipelineViewLayouts>().clone(),
            )
        };
        assert_eq!(
            device.limits().max_sampled_textures_per_shader_stage,
            limits.max_sampled_textures_per_shader_stage,
            "the device was not held to {device_name}"
        );
        assert_eq!(
            device.limits().max_storage_textures_per_shader_stage,
            limits.max_storage_textures_per_shader_stage,
            "the device was not held to {device_name}"
        );
        assert_eq!(
            device.features(),
            browser_features(),
            "the device has features a browser cannot report"
        );

        let standard = StandardMaterial::bind_group_layout_entries(&device, true);
        assert_eq!(
            fragment_textures(&standard),
            STANDARD_MATERIAL,
            "`StandardMaterial` declares a different number of textures than this file's table"
        );
        assert_eq!(
            fragment_samplers(&standard),
            STANDARD_MATERIAL_SAMPLERS,
            "`StandardMaterial` declares a different number of samplers than this file's table"
        );

        let mut over = Vec::new();
        for variant in variants() {
            let material = (variant.layout)(&device);
            let ours = fragment_textures(&material) - STANDARD_MATERIAL;
            let declared = u32::try_from(declared_textures(WGSL, variant.defs).len()).unwrap();
            assert_eq!(
                ours, declared,
                "{}: the extension's layout and the shader's texture declarations disagree",
                variant.name
            );
            let our_samplers = fragment_samplers(&material) - STANDARD_MATERIAL_SAMPLERS;
            let declared = u32::try_from(declared_samplers(WGSL, variant.defs).len()).unwrap();
            assert_eq!(
                our_samplers, declared,
                "{}: the extension's layout and the shader's sampler declarations disagree",
                variant.name
            );
            // Every camera on the browser floor's device, and on the
            // guaranteed limits only the cameras held to them.
            for camera in cameras()
                .into_iter()
                .filter(|camera| limits == BROWSER_LIMITS || camera.floor == limits)
            {
                let view = views.get_view_layout(camera.key);
                let view_textures_seen = fragment_textures(&view.main_layout.entries)
                    + fragment_textures(&view.binding_array_layout.entries);
                let view_samplers_seen = fragment_samplers(&view.main_layout.entries)
                    + fragment_samplers(&view.binding_array_layout.entries);
                assert_eq!(
                    view_textures_seen,
                    view_textures(camera.key),
                    "{}: Bevy's view layout has other textures than this file's table",
                    camera.name
                );
                assert_eq!(
                    view_samplers_seen,
                    view_samplers(camera.key),
                    "{}: Bevy's view layout has other samplers than this file's table",
                    camera.name
                );
                let textures = view_textures_seen + fragment_textures(&material);
                let samplers =
                    view_samplers_seen + camera.extra_samplers + fragment_samplers(&material);
                println!(
                    "{device_name:<28} {:<24} {:<42} textures {textures} samplers {samplers}",
                    variant.name, camera.name,
                );
                if textures > limits.max_sampled_textures_per_shader_stage
                    || samplers > limits.max_samplers_per_shader_stage
                {
                    over.push(format!(
                        "{} on {}: {textures} textures, {samplers} samplers",
                        variant.name, camera.name
                    ));
                }

                // The call a browser refuses. Group two is the mesh's, which
                // holds no texture a plain mesh samples, so it is left empty.
                let groups = [
                    device.create_bind_group_layout("view", &view.main_layout.entries),
                    device.create_bind_group_layout(
                        "view arrays",
                        &view.binding_array_layout.entries,
                    ),
                    device.create_bind_group_layout("mesh", &[]),
                    device.create_bind_group_layout("material", &material),
                ];
                let _layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
                    label: Some("webgpu_limits"),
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
        }
        let refused = &app.world().resource::<Refused>().0;
        assert!(
            refused.is_empty() && over.is_empty(),
            "on {device_name}, over the floor:\n{}\nwgpu refused:\n{}",
            over.join("\n"),
            refused.join("\n")
        );
    }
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

/// One composed module as wgpu's WebGPU backend hands it to a browser:
/// validated with every capability, then written as WGSL with no writer flag
/// (`wgpu-29.0.4/src/backend/webgpu.rs:1879-1889`). That backend unwraps the
/// writer's answer, so a module this refuses is a panic in the page.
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

/// A triangle with the vertex streams `attributes` names, each filled with
/// zeros of its own format, plus positions.
fn triangle(attributes: &[MeshVertexAttribute]) -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
    )
    .with_inserted_indices(Indices::U16(vec![0, 1, 2]));
    for attribute in attributes {
        let values = match attribute.format {
            VertexFormat::Float32x2 => VertexAttributeValues::Float32x2(vec![[0.0; 2]; 3]),
            VertexFormat::Float32x3 => VertexAttributeValues::Float32x3(vec![[0.0, 1.0, 0.0]; 3]),
            VertexFormat::Float32x4 => {
                VertexAttributeValues::Float32x4(vec![[1.0, 0.0, 0.0, 1.0]; 3])
            }
            VertexFormat::Snorm16x4 => VertexAttributeValues::Snorm16x4(vec![[0; 4]; 3]),
            VertexFormat::Unorm8x4 => VertexAttributeValues::Unorm8x4(vec![[0; 4]; 3]),
            VertexFormat::Uint32 => VertexAttributeValues::Uint32(vec![0; 3]),
            other => panic!("no zeros for {other:?}"),
        };
        mesh.insert_attribute(*attribute, values);
    }
    mesh
}

/// A 32-texel target for one more camera.
fn target(world: &mut World) -> RenderTarget {
    let image = world
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            32,
            32,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    RenderTarget::Image(image.into())
}

/// One more camera at `order`, looking at the surfaces.
fn camera<'w>(world: &'w mut World, name: &'static str, order: isize) -> EntityWorldMut<'w> {
    let target = target(world);
    world.spawn((
        Name::new(name),
        Camera3d::default(),
        Camera { order, ..default() },
        target,
        Transform::from_xyz(0.0, 0.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y),
    ))
}

/// The cameras of the browser floor: the slice's under its temporal lens and
/// the handheld slice's without, the web demo's full tier, and the view
/// layouts a game can pick. Those are Bevy's default camera, which is
/// multisampled, tonemapping in the mesh shader, distance fog, and the two
/// tonemappers that read a lookup table, one with the film pass. The sun
/// casts three cascades and the room lights cast shadows, as in the slice.
#[expect(clippy::too_many_lines, reason = "one table of cameras and lights")]
fn browser_cameras(world: &mut World) {
    let atmosphere = AshlarAtmosphere::default();
    let generated = {
        let mut images = world.resource_mut::<Assets<Image>>();
        ashlar_bevy::environment::sky_environment_light_from(&mut images, &atmosphere, None, None)
    };
    let night_sky = {
        let mut images = world.resource_mut::<Assets<Image>>();
        images.add(ashlar_bevy::environment::sky_environment_cubemap(true))
    };
    let solid = {
        let mut images = world.resource_mut::<Assets<Image>>();
        EnvironmentMapLight::solid_color(&mut images, Color::WHITE)
    };

    // The slice: HDR, occlusion and the prepasses it requires, the generated
    // environment light, fog, bloom and the film pass, and what a temporal
    // `AshlarLens` with depth of field inserts, written with
    // Bevy's own components. `the_lens_inserts_exactly_what_the_limits_test_holds`
    // in `tests/lens.rs` holds the lens to this list (`LENS_INSERTS`), reading
    // this block as text up to its first `));`.
    camera(world, "the slice's camera", 0)
        .insert((
            Hdr,
            Msaa::Off,
            TemporalAntiAliasing::default(),
            MipBias(0.0),
            ShadowFilteringMethod::Temporal,
            ScreenSpaceAmbientOcclusion::default(),
            DepthPrepass,
            NormalPrepass,
            MotionVectorPrepass,
            DepthOfField {
                mode: DepthOfFieldMode::Gaussian,
                ..default()
            },
        ))
        .insert((
            // The copy of the frame a pane and the water read; the slice's
            // camera has carried it since Bevy 0.20 made a camera ask.
            bevy::pbr::ScreenSpaceTransmission::default(),
            generated.clone(),
            ashlar_bevy::environment::atmosphere_distance_fog(&atmosphere, None),
            Bloom::NATURAL,
            ashlar_bevy::film::AshlarFilm::new(0.02, 1.5, 0.2, 0.55),
            AshlarHaze::new(0.02, 0.9, 0.5, 1.0),
        ));
    // What `examples/web/src/camera.rs` and `lighting.rs` give the full tier
    // by night.
    camera(world, "the web demo's full tier", 1).insert((
        Tonemapping::AcesFitted,
        Hdr,
        DepthPrepass,
        Msaa::Off,
        Fxaa::default(),
        ScreenSpaceAmbientOcclusion::default(),
        bevy::light::GeneratedEnvironmentMapLight {
            environment_map: night_sky,
            intensity: ashlar_bevy::prelude::NIGHT_ENVIRONMENT_INTENSITY,
            ..default()
        },
        Bloom::NATURAL,
    ));
    // The handheld slice: the slice's camera with no temporal filter, FXAA
    // in its place.
    camera(world, "the handheld slice's camera", 2).insert((
        Hdr,
        Msaa::Off,
        Fxaa::default(),
        ScreenSpaceAmbientOcclusion::default(),
        DepthPrepass,
        NormalPrepass,
        generated,
        ashlar_bevy::environment::atmosphere_distance_fog(&atmosphere, None),
        Bloom::NATURAL,
        ashlar_bevy::film::AshlarFilm::new(0.02, 1.5, 0.2, 0.55),
    ));
    // Bevy's default camera is multisampled.
    camera(world, "a game's default camera", 3).insert((Hdr, solid.clone()));
    camera(world, "a camera that tonemaps in the shader", 4).insert((
        Msaa::Off,
        Tonemapping::AcesFitted,
        solid.clone(),
    ));
    camera(world, "a camera with distance fog", 5).insert((
        Hdr,
        Msaa::Off,
        solid.clone(),
        bevy::pbr::DistanceFog::default(),
    ));
    // The two tonemappers that read a 3D lookup table, each tonemapping in
    // the mesh shader as a camera without `Hdr` does, so the surface shader
    // is written with the table's texture and the code that reads it. One of
    // them carries the film pass, which on such a camera reads the
    // tonemapped frame.
    camera(world, "a camera that tonemaps with TonyMcMapface", 6).insert((
        Msaa::Off,
        Tonemapping::TonyMcMapface,
        solid.clone(),
        ashlar_bevy::film::AshlarFilm::new(0.02, 1.5, 0.2, 0.55),
    ));
    camera(world, "a camera that tonemaps with AgX", 7).insert((
        Msaa::Off,
        Tonemapping::AgX,
        solid,
    ));
    // The sun and a shadowed lamp scatter in the slice's haze, and both cast
    // soft shadows.
    world.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        AshlarSoftShadow::SUN,
        bevy::light::CascadeShadowConfigBuilder {
            num_cascades: 3,
            maximum_distance: 150.0,
            first_cascade_far_bound: 16.0,
            ..default()
        }
        .build(),
        bevy::light::VolumetricLight,
        Transform::from_xyz(1.0, 2.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    world.spawn((
        PointLight {
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(0.0, 1.0, 1.0),
    ));
    world.spawn((
        SpotLight {
            shadow_maps_enabled: true,
            ..default()
        },
        AshlarSoftShadow::lamp(0.06),
        bevy::light::VolumetricLight,
        Transform::from_xyz(1.0, 1.0, 1.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    emitters(world);
}

/// One particle emitter of each blend, lit and unlit, in front of the
/// cameras, so every draw variant is specialised on every camera that draws
/// particles.
fn emitters(world: &mut World) {
    for (seed, blend, light) in [
        (1, ParticleBlend::Add, ParticleLight::UNLIT),
        (2, ParticleBlend::Alpha, ParticleLight::UNLIT),
        (
            3,
            ParticleBlend::Add,
            ParticleLight {
                sun: 1.0,
                lamps: 1.0,
                ambient: LinearRgba::NONE,
            },
        ),
        (
            4,
            ParticleBlend::Alpha,
            ParticleLight {
                sun: 1.0,
                lamps: 1.0,
                ambient: LinearRgba::gray(0.1),
            },
        ),
    ] {
        world.spawn((
            AshlarEmitter::new(
                AshlarEffect {
                    blend,
                    light,
                    soft: 0.3,
                    ..AshlarEffect::DEFAULT
                },
                seed,
            ),
            Transform::from_xyz(0.0, 0.0, 0.5),
        ));
    }
}

/// The web demo's handheld tier by night, as `examples/web/src/camera.rs` and
/// `lighting.rs` spawn it: HDR, no multisampling, the depth prepass water
/// reads, the night sky filtered on the CPU, bloom and no shadow map. Then the
/// same with distance fog. With `SurfaceQuality::HANDHELD` this is the frame
/// that must fit WebGPU's guaranteed limits.
fn handheld_cameras(world: &mut World) {
    let prefiltered = {
        let mut images = world.resource_mut::<Assets<Image>>();
        ashlar_bevy::browser::prefiltered_environment_light(
            &mut images,
            &ashlar_bevy::environment::sky_environment_cubemap(true),
            ashlar_bevy::prelude::NIGHT_ENVIRONMENT_INTENSITY,
        )
    };
    camera(world, "the web demo's handheld tier", 0).insert((
        Tonemapping::AcesFitted,
        Hdr,
        DepthPrepass,
        Msaa::Off,
        prefiltered.clone(),
        Bloom::NATURAL,
    ));
    camera(world, "the handheld tier with distance fog", 1).insert((
        Tonemapping::AcesFitted,
        Hdr,
        DepthPrepass,
        Msaa::Off,
        prefiltered,
        Bloom::NATURAL,
        bevy::pbr::DistanceFog::default(),
    ));
    world.spawn((
        DirectionalLight {
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_xyz(1.0, 2.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    world.spawn((
        PointLight {
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_xyz(0.0, 1.0, 1.0),
    ));
    // Particles, and no haze: the phone has no sun shadow map for it.
    emitters(world);
}

/// Every surface a browser build can draw, on every vertex layout it can be
/// drawn on: each standard lobe and alpha mode on a wall, a terrain with and
/// without splat weights, a glazed pane, an impostor and the sky, and with
/// `strands` the wind cards and the GPU-instanced strands.
#[expect(clippy::too_many_lines, reason = "one table of surfaces and meshes")]
fn browser_surfaces(world: &mut World) {
    let compact = [
        Mesh::ATTRIBUTE_UV_0,
        ashlar_bevy::ATTRIBUTE_ASHLAR_FRAME,
        ashlar_bevy::ATTRIBUTE_ASHLAR_SURFACE,
    ];
    let splat = [
        Mesh::ATTRIBUTE_UV_0,
        ashlar_bevy::ATTRIBUTE_ASHLAR_FRAME,
        ashlar_bevy::ATTRIBUTE_ASHLAR_SURFACE,
        ashlar_bevy::ATTRIBUTE_ASHLAR_SPLAT,
    ];
    let standard = [
        Mesh::ATTRIBUTE_NORMAL,
        Mesh::ATTRIBUTE_UV_0,
        Mesh::ATTRIBUTE_TANGENT,
    ];
    let coloured = [
        Mesh::ATTRIBUTE_NORMAL,
        Mesh::ATTRIBUTE_UV_0,
        Mesh::ATTRIBUTE_UV_1,
        Mesh::ATTRIBUTE_TANGENT,
        Mesh::ATTRIBUTE_COLOR,
    ];
    // A cooked mesh unpacked for a game's own material
    // (`CookedVertex::Standard`), with the colour a game's shader reads and
    // terrain's splat weights, which ashlar's own material draws too. Without
    // the colour it draws as `standard` does, a stride apart.
    let unpacked = [
        Mesh::ATTRIBUTE_NORMAL,
        Mesh::ATTRIBUTE_UV_0,
        Mesh::ATTRIBUTE_TANGENT,
        Mesh::ATTRIBUTE_COLOR,
        ashlar_bevy::ATTRIBUTE_ASHLAR_SURFACE,
        ashlar_bevy::ATTRIBUTE_ASHLAR_SPLAT,
    ];
    let meshes: Vec<Handle<Mesh>> = {
        let mut assets = world.resource_mut::<Assets<Mesh>>();
        [
            &compact[..],
            &splat[..],
            &standard[..],
            &coloured[..],
            &unpacked[..],
        ]
        .into_iter()
        .map(|attributes| assets.add(triangle(attributes)))
        .collect()
    };
    let bases = [
        StandardMaterial::default(),
        StandardMaterial {
            alpha_mode: AlphaMode::Mask(0.5),
            ..default()
        },
        StandardMaterial {
            alpha_mode: AlphaMode::Blend,
            ..default()
        },
        StandardMaterial {
            double_sided: true,
            cull_mode: None,
            ..default()
        },
        StandardMaterial {
            clearcoat: 0.5,
            ..default()
        },
        StandardMaterial {
            anisotropy_strength: 0.5,
            ..default()
        },
        StandardMaterial {
            specular_transmission: 0.5,
            thickness: 0.004,
            ..default()
        },
        StandardMaterial {
            diffuse_transmission: 0.5,
            ..default()
        },
    ];
    let settings = ashlar::AntiTiling::default();
    for base in &bases {
        let wall = world
            .resource_mut::<Assets<AntiTilingMaterial>>()
            .add(ashlar_bevy::anti_tiling::anti_tile(base.clone(), &settings));
        let terrain =
            world
                .resource_mut::<Assets<TerrainSplatMaterial>>()
                .add(TerrainSplatMaterial {
                    base: base.clone(),
                    extension: TerrainSplatExtension {
                        uniform: AntiTilingUniform::default(),
                        base_color: None,
                        normal: None,
                        orm: None,
                        height: None,
                    },
                });
        for mesh in &meshes {
            world.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(wall.clone())));
            world.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(terrain.clone())));
        }
    }
    // A glazed pane: premultiplied, its runtime branch and its fog
    // correction in the pipelines every wall shares, on every camera.
    let glazed = ashlar::MaterialDefinition {
        glazing: Some(ashlar::GlazingProfile::default()),
        metallic: 0.0,
        ..ashlar::MaterialDefinition::default()
    };
    let pane = world.resource_mut::<Assets<AntiTilingMaterial>>().add(
        ashlar_bevy::anti_tiling::ashlar_surface_for(StandardMaterial::default(), &glazed),
    );
    for mesh in [&meshes[0], &meshes[2]] {
        world.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(pane.clone())));
    }
    let atlas = world.resource_mut::<Assets<Image>>().add(Image::default());
    let impostor = world
        .resource_mut::<Assets<ImpostorMaterial>>()
        .add(ImpostorMaterial {
            base: StandardMaterial {
                alpha_mode: AlphaMode::Mask(0.5),
                ..default()
            },
            extension: ImpostorExtension {
                uniform: default(),
                albedo: atlas.clone(),
                normal_depth: atlas,
            },
        });
    world.spawn((Mesh3d(meshes[2].clone()), MeshMaterial3d(impostor)));
    let sky =
        world
            .resource_mut::<Assets<AshlarSkyMaterial>>()
            .add(AshlarSkyMaterial::from_atmosphere(
                &AshlarAtmosphere::default(),
            ));
    world.spawn((Mesh3d(meshes[2].clone()), MeshMaterial3d(sky)));
    // The station's sky, which every camera of both tiers sees as it sees
    // the atmosphere's.
    let space = ashlar_bevy::space::AshlarSpace {
        planet: Some(ashlar_bevy::space::AshlarPlanet::default()),
        ..default()
    };
    let space = world
        .resource_mut::<Assets<ashlar_bevy::space::AshlarSpaceSkyMaterial>>()
        .add(ashlar_bevy::space::AshlarSpaceSkyMaterial::from_space(
            &space,
        ));
    world.spawn((Mesh3d(meshes[2].clone()), MeshMaterial3d(space)));
    #[cfg(feature = "strands")]
    strand_surfaces(world);
    #[cfg(feature = "scatter")]
    scatter_surfaces(world, &meshes[0]);
    #[cfg(feature = "water")]
    water_surfaces(world, &meshes[0]);
}

/// A water surface in the cooked layout, in `WaterMaterial` with its detail
/// and a field bound and scene reflections on, so every camera draws the
/// water shader with what that camera gives it. The same mesh once more in
/// `WaterMotionMaterial`, as `WaterPlugin` hangs it under a water piece, so
/// the prepass of every camera draws the motion shader.
#[cfg(feature = "water")]
fn water_surfaces(world: &mut World, compact: &Handle<Mesh>) {
    use ashlar_bevy::water::{
        WaterMaterial, WaterMotionMaterial, WaterMotionUniform, WaterUniform,
    };

    let texel = |world: &mut World| {
        world.resource_mut::<Assets<Image>>().add(Image::new_fill(
            bevy::render::render_resource::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            bevy::render::render_resource::TextureDimension::D2,
            &[128, 128, 0, 255],
            bevy::render::render_resource::TextureFormat::Rgba8Unorm,
            bevy::asset::RenderAssetUsages::RENDER_WORLD,
        ))
    };
    let (detail, field) = (texel(world), texel(world));
    let mut uniform = WaterUniform::of(&ashlar_bevy::ashlar::WaterProfile::default(), 0.06);
    uniform.optics.w = 12.0;
    uniform.field.w = 1.0;
    let material = world
        .resource_mut::<Assets<WaterMaterial>>()
        .add(WaterMaterial {
            uniform,
            detail,
            field: field.clone(),
        });
    world.spawn((Mesh3d(compact.clone()), MeshMaterial3d(material)));
    let motion = world
        .resource_mut::<Assets<WaterMotionMaterial>>()
        .add(WaterMotionMaterial {
            uniform: WaterMotionUniform {
                field: Vec4::new(0.0, 0.0, 1.0, 1.0),
                field_size: Vec4::ONE,
            },
            field,
        });
    world.spawn((Mesh3d(compact.clone()), MeshMaterial3d(motion)));
}

/// The water material's own layout on every camera: what it adds to the
/// view's textures and samplers, against the floor.
#[cfg(feature = "water")]
#[test]
fn the_water_layout_fits_a_browser_device() {
    use ashlar_bevy::water::WaterMaterial;
    use bevy::render::render_resource::AsBindGroup;

    for (device_name, limits) in [
        ("the browser floor", BROWSER_LIMITS),
        ("WebGPU's guaranteed limits", HANDHELD_LIMITS),
    ] {
        let mut app = browser_app(
            limits.clone(),
            browser_features(),
            SurfaceQuality::default(),
            (
                ashlar_bevy::anti_tiling::AntiTilingPlugin,
                ashlar_bevy::water::WaterPlugin,
            ),
        );
        let (device, views) = {
            let world = app.sub_app(RenderApp).world();
            (
                world.resource::<RenderDevice>().clone(),
                world.resource::<MeshPipelineViewLayouts>().clone(),
            )
        };
        let material = WaterMaterial::bind_group_layout_entries(&device, true);
        assert_eq!(
            (fragment_textures(&material), fragment_samplers(&material)),
            (2, 2),
            "water binds its detail and its field and nothing else"
        );
        let declared =
            u32::try_from(declared_textures(ashlar_bevy::water::WESL, &[]).len()).unwrap();
        assert_eq!(
            declared, 2,
            "the shader declares other textures than the layout holds"
        );
        let mut over = Vec::new();
        for camera in cameras()
            .into_iter()
            .filter(|camera| limits == BROWSER_LIMITS || camera.floor == limits)
        {
            // Water reads the camera's copy of the frame, so each camera is
            // counted with it.
            let view = views
                .get_view_layout(camera.key | MeshPipelineViewLayoutKey::VIEW_TRANSMISSION_TEXTURE);
            let textures = fragment_textures(&view.main_layout.entries)
                + fragment_textures(&view.binding_array_layout.entries)
                + fragment_textures(&material);
            let samplers = fragment_samplers(&view.main_layout.entries)
                + fragment_samplers(&view.binding_array_layout.entries)
                + camera.extra_samplers
                + fragment_samplers(&material);
            println!(
                "{device_name:<28} {:<24} {:<42} textures {textures} samplers {samplers}",
                "water", camera.name,
            );
            if textures > limits.max_sampled_textures_per_shader_stage
                || samplers > limits.max_samplers_per_shader_stage
            {
                over.push(format!(
                    "water on {}: {textures} textures, {samplers} samplers",
                    camera.name
                ));
            }
            let groups = [
                device.create_bind_group_layout("view", &view.main_layout.entries),
                device.create_bind_group_layout("view arrays", &view.binding_array_layout.entries),
                device.create_bind_group_layout("mesh", &[]),
                device.create_bind_group_layout("material", &material),
            ];
            let _layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
                label: Some("webgpu_limits water"),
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
            refused.is_empty() && over.is_empty(),
            "on {device_name}, over the floor:\n{}\nwgpu refused:\n{}",
            over.join("\n"),
            refused.join("\n")
        );
    }
}

/// Scatter tiles of two plants whose mesh level is a solid piece, a cut-out
/// piece and a leaf that passes light, so every camera and every light draws
/// the scatter vertex stage in each of its passes.
///
/// One tile has that level alone. Four more end it at 1 m, 8 m, 64 m and
/// 512 m and draw an impostor from there, with a handover as wide as it can
/// be, so wherever a camera stands some tile lies across its boundary and
/// draws both sides of it with the dither, one is all mesh and one is all
/// impostor.
#[cfg(feature = "scatter")]
fn scatter_surfaces(world: &mut World, compact: &Handle<Mesh>) {
    use ashlar::scatter::{ScatterId, ScatterInstance};
    use ashlar_bevy::scatter::{
        Handover, ScatterHidden, ScatterImpostor, ScatterLadder, ScatterLayerSettings,
        ScatterLevel, ScatterPiece, ScatterSettings, ScatterTile,
    };

    world.resource_mut::<ScatterSettings>().handover = Handover {
        band: 1.0,
        dissolve: 1.0,
    };
    let layout = ashlar::impostor::ImpostorLayout {
        frames: 4,
        frame_px: 4,
        radius: 1.0,
        centre: [0.0, 0.5, 0.0],
        hemispherical: true,
    };
    let quad = world
        .resource_mut::<Assets<Mesh>>()
        .add(ashlar_bevy::impostor::impostor_quad(&layout));
    let atlas = world.resource_mut::<Assets<Image>>().add(Image::default());
    let far = world.resource_mut::<Assets<ImpostorMaterial>>().add(
        ashlar_bevy::impostor::impostor_material(&layout, atlas.clone(), atlas),
    );

    let settings = ashlar::AntiTiling::default();
    let pieces = [
        StandardMaterial::default(),
        StandardMaterial {
            alpha_mode: AlphaMode::Mask(0.5),
            double_sided: true,
            cull_mode: None,
            ..default()
        },
        StandardMaterial {
            alpha_mode: AlphaMode::Mask(0.5),
            diffuse_transmission: 0.5,
            ..default()
        },
    ]
    .into_iter()
    .map(|base| {
        let transmits = base.diffuse_transmission > 0.0;
        let material = world
            .resource_mut::<Assets<AntiTilingMaterial>>()
            .add(ashlar_bevy::anti_tiling::anti_tile(base, &settings));
        ScatterPiece {
            mesh: compact.clone(),
            material,
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            casts_shadows: true,
            transmits,
        }
    })
    .collect::<Vec<ScatterPiece>>();
    let points = || {
        [0_i16, 1]
            .into_iter()
            .map(|cell| {
                (
                    ScatterId::new("test", [i64::from(cell), 0]),
                    ScatterInstance {
                        position: [f32::from(cell), 0.0, 0.0],
                        scale: 1.0,
                        ..default()
                    },
                )
            })
            .collect()
    };
    for until in [None, Some(1.0), Some(8.0), Some(64.0), Some(512.0)] {
        let tile = ScatterTile::from_points(
            "test",
            "test",
            points(),
            ScatterLadder {
                levels: vec![ScatterLevel {
                    until,
                    pieces: pieces.clone(),
                }],
                impostor: until.map(|_| ScatterImpostor {
                    until: None,
                    quad: quad.clone(),
                    material: far.clone(),
                }),
                bounds: [Vec3::ZERO, Vec3::ONE],
            },
            ScatterLayerSettings {
                follow_slope: 1.0,
                ..ScatterLayerSettings::PLANTS
            },
            &ScatterHidden::default(),
        );
        let aabb = tile.aabb();
        world.spawn((tile, aabb, bevy::camera::visibility::NoFrustumCulling));
    }
}

/// One stage of one pipeline: the shader, its entry point and the defs it is
/// composed with, the pipeline's and then the shader's own.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Composed {
    path: String,
    stage: &'static str,
    entry: Option<String>,
    defs: Vec<String>,
}

/// What [`write_ashlar_stages`] found across the apps it was given.
#[derive(Default)]
struct Written {
    /// Stages composed and written.
    stages: usize,
    /// `"<path> <stage>"` and `"<path> <stage> <marker>"` for each stage seen.
    seen: std::collections::BTreeSet<String>,
    /// What failed, and why.
    refused: Vec<String>,
}

/// The defs whose presence says which camera or pass a stage was drawn for.
const MARKERS: [&str; 23] = [
    "WATER_COMPACT_VERTEX",
    "VIEW_TRANSMISSION_TEXTURE",
    "ASHLAR_RESOLVED",
    "PARTICLE_LIT",
    "PARTICLE_ALPHA",
    "ASHLAR_TERRAIN_SPLAT",
    "ASHLAR_SPLAT_WEIGHTS",
    "ASHLAR_COMPACT_VERTEX",
    "ASHLAR_SURFACE_COLOR",
    "ASHLAR_NO_LATTICE",
    "PREPASS_PIPELINE",
    "MULTISAMPLED",
    "TONEMAP_IN_SHADER",
    "DEPTH_PREPASS",
    "NORMAL_PREPASS",
    "MOTION_VECTOR_PREPASS",
    "SCREEN_SPACE_AMBIENT_OCCLUSION",
    "DISTANCE_FOG",
    "BLEND_PREMULTIPLIED_ALPHA",
    "TONEMAP_METHOD_TONY_MC_MAPFACE",
    "TONEMAP_METHOD_AGX",
    "ENVIRONMENT_MAP",
    "VISIBILITY_RANGE_DITHER",
];

/// Every stage of `app`'s pipelines that runs one of ashlar's shaders,
/// composed again from the app's own shaders with the pipeline's own defs and
/// written as [`browser_wgsl`] writes it, into `written`.
///
/// The composer is the one Bevy's pipeline cache makes, on the device's
/// features and the adapter's downlevel flags, and each shader carries the one
/// global def the cache adds, the storage buffers a stage may bind. Nothing is
/// rewritten: a browser's device at the same limits composes the same module.
/// With `dump` set, each stage is also written to `<dump>/<n>-<stage>.wgsl`,
/// its key on the first line, for `tools/web-probe/shaders.mjs`.
#[expect(
    clippy::too_many_lines,
    reason = "one pass over a pipeline cache: collect, compose, write, mark"
)]
fn write_ashlar_stages(app: &App, dump: Option<&std::path::Path>, written: &mut Written) {
    use bevy::render::render_resource::CachedPipelineState;

    let shaders: Vec<(AssetId<Shader>, Shader)> = app
        .world()
        .resource::<Assets<Shader>>()
        .iter()
        .map(|(id, shader)| (id, shader.clone()))
        .collect();
    // Bevy's haze shader is the one ashlar's still dither was written for,
    // and what is composed below is that shader with the dither in.
    let mut shadow_shaders = 0;
    for (_, shader) in &shaders {
        if shader.path.ends_with("volumetric_fog/volumetric_fog.wesl") {
            let bevy::shader::Source::Wesl(text) = &shader.source else {
                panic!("Bevy's haze shader is not WGSL");
            };
            assert!(
                text.contains(ashlar_bevy::haze::FOG_SHADER_PATCH[1])
                    && text.contains(ashlar_bevy::haze::FOG_SHADER_ERODE[1])
                    && text.contains(ashlar_bevy::haze::FOG_SHADER_LOCAL[1]),
                "Bevy's haze shader did not take ashlar's dither: its jitter line changed"
            );
        }
        // And Bevy's two shadow shaders are the ones ashlar's soft shadows
        // were written for, patched.
        let text = || match &shader.source {
            bevy::shader::Source::Wesl(text) => text.to_string(),
            _ => panic!("Bevy's shadow shaders are not WGSL"),
        };
        if shader.path.contains("bevy_pbr") && shader.path.ends_with("render/shadow_sampling.wesl")
        {
            let text = text();
            for [_, patched] in [
                ashlar_bevy::environment::SHADOW_BLOCKER_PATCH,
                ashlar_bevy::environment::SUN_PCSS_FUNCTION_PATCH,
            ] {
                assert!(
                    text.contains(patched),
                    "Bevy's shadow sampling did not take ashlar's soft shadows"
                );
            }
            shadow_shaders += 1;
        }
        if shader.path.contains("bevy_pbr") && shader.path.ends_with("render/shadows.wesl") {
            let text = text();
            for [_, patched] in [
                ashlar_bevy::environment::SUN_PCSS_IMPORT_PATCH,
                ashlar_bevy::environment::SUN_PCSS_CALL_PATCH,
            ] {
                assert!(
                    text.contains(patched),
                    "Bevy's shadows did not take ashlar's soft shadows"
                );
            }
            shadow_shaders += 1;
        }
    }
    assert_eq!(
        shadow_shaders, 2,
        "Bevy's two shadow shaders were not found by their paths"
    );
    let shader_of = |id: AssetId<Shader>| {
        shaders
            .iter()
            .find(|(each, _)| *each == id)
            .map(|(_, shader)| shader)
    };
    let path_of = |id: AssetId<Shader>| {
        shader_of(id)
            .map(|shader| shader.path.clone())
            .unwrap_or_default()
    };

    let render = app.sub_app(RenderApp).world();
    let device = render.resource::<RenderDevice>();
    let mut stages = std::collections::BTreeMap::new();
    let cache = render.resource::<PipelineCache>();
    // Ours, and Bevy's haze, temporal resolve and depth of field shaders, which the browser receives with the slice's camera and which
    // nobody had compiled in one before.
    let ours = |path: &str| {
        path.starts_with("ashlar/")
            || [
                "volumetric_fog/volumetric_fog.wesl",
                "taa/taa.wesl",
                "dof/dof.wesl",
            ]
            .iter()
            .any(|bevys| path.ends_with(bevys))
    };
    for pipeline in cache.pipelines() {
        let descriptor = match &pipeline.descriptor {
            PipelineDescriptor::RenderPipelineDescriptor(descriptor) => descriptor,
            // Mesh shaders are not WebGPU, and ashlar queues none.
            PipelineDescriptor::MeshPipelineDescriptor(_) => continue,
            PipelineDescriptor::ComputePipelineDescriptor(descriptor) => {
                let path = path_of(descriptor.shader.id());
                if !ours(&path) {
                    continue;
                }
                if let CachedPipelineState::Err(error) = &pipeline.state {
                    written
                        .refused
                        .push(format!("{path}: the pipeline failed: {error}"));
                }
                let own = shader_of(descriptor.shader.id())
                    .map(|shader| shader.shader_defs.clone())
                    .unwrap_or_default();
                let key = Composed {
                    path,
                    stage: "compute",
                    entry: descriptor.entry_point.as_ref().map(ToString::to_string),
                    defs: descriptor
                        .shader_defs
                        .iter()
                        .chain(&own)
                        .map(|def| format!("{def:?}"))
                        .collect(),
                };
                stages
                    .entry(key)
                    .or_insert((descriptor.shader.id(), descriptor.shader_defs.clone()));
                continue;
            }
        };
        let vertex = path_of(descriptor.vertex.shader.id());
        let fragment = descriptor
            .fragment
            .as_ref()
            .map(|fragment| path_of(fragment.shader.id()));
        if !ours(&vertex) && !fragment.as_deref().is_some_and(ours) {
            continue;
        }
        if let CachedPipelineState::Err(error) = &pipeline.state {
            written.refused.push(format!(
                "{vertex} and {fragment:?}: the pipeline failed: {error}"
            ));
        }
        let mut add = |id: AssetId<Shader>,
                       stage: &'static str,
                       entry: &Option<std::borrow::Cow<'static, str>>,
                       defs: &[ShaderDefVal]| {
            let own = shader_of(id)
                .map(|shader| shader.shader_defs.clone())
                .unwrap_or_default();
            let key = Composed {
                path: path_of(id),
                stage,
                entry: entry.as_ref().map(ToString::to_string),
                defs: defs
                    .iter()
                    .chain(&own)
                    .map(|def| format!("{def:?}"))
                    .collect(),
            };
            stages.entry(key).or_insert((id, defs.to_vec()));
        };
        add(
            descriptor.vertex.shader.id(),
            "vertex",
            &descriptor.vertex.entry_point,
            &descriptor.vertex.shader_defs,
        );
        if let Some(fragment) = &descriptor.fragment {
            add(
                fragment.shader.id(),
                "fragment",
                &fragment.entry_point,
                &fragment.shader_defs,
            );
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

    for (index, (key, (id, defs))) in stages.iter().enumerate() {
        let module = match composer.get(index, *id, defs) {
            Ok(module) => module,
            Err(error) => {
                written
                    .refused
                    .push(format!("{} {}: composing: {error}", key.path, key.stage));
                continue;
            }
        };
        for marker in MARKERS {
            if key
                .defs
                .iter()
                .any(|def| def.contains(&format!("\"{marker}\"")))
            {
                written
                    .seen
                    .insert(format!("{} {} {marker}", key.path, key.stage));
            }
        }
        written.seen.insert(format!("{} {}", key.path, key.stage));
        match browser_wgsl(&module) {
            Ok(text) => {
                if let Some(dump) = dump {
                    let file = dump.join(format!("{}-{}.wgsl", written.stages, key.stage));
                    let header = format!(
                        "// {} {} {} {}\n",
                        key.path,
                        key.stage,
                        key.entry.as_deref().unwrap_or("-"),
                        key.defs.join(" ")
                    );
                    std::fs::write(&file, header + &text)
                        .unwrap_or_else(|error| panic!("writing {}: {error}", file.display()));
                }
            }
            Err(error) => written.refused.push(format!(
                "{} {} with {}:\n    {error}",
                key.path,
                key.stage,
                key.defs.join(" ")
            )),
        }
        written.stages += 1;
    }
}

/// [`browser_app`] with ashlar's plugin, with `strands` the strand wind's and
/// with `scatter` the scatter plugin.
fn floor_app(limits: WgpuLimits, features: WgpuFeatures, quality: SurfaceQuality) -> App {
    #[cfg(not(feature = "strands"))]
    let ashlar = ashlar_bevy::baked::AshlarPlugin::default();
    #[cfg(feature = "strands")]
    let ashlar = WithStrandWind;
    #[cfg(feature = "scatter")]
    let ashlar = (ashlar, ashlar_bevy::scatter::ScatterPlugin);
    #[cfg(feature = "water")]
    let ashlar = (ashlar, ashlar_bevy::water::WaterPlugin);
    browser_app(limits, features, quality, ashlar)
}

/// What a tier's frame must still draw once the device has had its say.
///
/// Bevy turns two of its compute passes off on a device too small for them,
/// with a log line and no error: screen-space occlusion below 5 storage
/// textures, and the environment-map filter below 6. A camera that asked for
/// them then draws without, and wgpu refuses nothing, so a test that only
/// listens for refusals would pass. This asks each camera's own view instead.
struct Frame {
    /// The cameras whose view must carry an environment map.
    lit: &'static [&'static str],
    /// The cameras whose occlusion pipeline must have compiled.
    occluded: &'static [&'static str],
    /// Whether Bevy's environment-map filter runs on this device. On the
    /// browser floor it must; on WebGPU's guaranteed limits it cannot, which
    /// is why the handheld tier's light is filtered on the CPU.
    filtered: bool,
    /// The cameras that must draw Bevy's haze: each carries the pass in its
    /// view, and a render pipeline labelled `"volumetric lighting pipeline"`
    /// compiled. Empty means no such pipeline may exist on this device.
    hazed: &'static [&'static str],
    /// Whether the particle simulation's compute pipeline, and a particle
    /// draw pipeline, compiled.
    particles: bool,
    /// Whether the lens's pipelines compiled: TAA, both passes of depth of
    /// field, and particle draws after the resolve.
    /// False means none of them may exist on this device.
    lens: bool,
}

impl Frame {
    /// What `app`'s frame lacks of this, one line each.
    #[expect(
        clippy::too_many_lines,
        reason = "one check per thing a tier must draw"
    )]
    fn missing(&self, app: &mut App) -> Vec<String> {
        use bevy::{
            pbr::{RenderViewLightProbes, SsaoPipelineId, generate::GeneratorPipelines},
            render::{render_resource::CachedPipelineState, sync_world::RenderEntity},
        };

        let views: Vec<(String, Entity)> = {
            let world = app.world_mut();
            world
                .query::<(&Name, &RenderEntity)>()
                .iter(world)
                .map(|(name, view)| (name.as_str().to_owned(), view.id()))
                .collect()
        };
        let view_of = |name: &str| {
            views
                .iter()
                .find(|(each, _)| each == name)
                .map_or_else(|| panic!("no camera called {name}"), |(_, view)| *view)
        };
        let render = app.sub_app(RenderApp).world();
        let cache = render.resource::<PipelineCache>();
        let mut missing = Vec::new();
        for name in self.lit {
            if !render
                .entity(view_of(name))
                .contains::<RenderViewLightProbes<EnvironmentMapLight>>()
            {
                missing.push(format!("{name}: no environment map in its view"));
            }
        }
        for name in self.occluded {
            match render.entity(view_of(name)).get::<SsaoPipelineId>() {
                Some(id) => {
                    if !matches!(
                        cache.get_compute_pipeline_state(id.0),
                        CachedPipelineState::Ok(_)
                    ) {
                        missing.push(format!("{name}: its occlusion pipeline did not compile"));
                    }
                }
                None => missing.push(format!("{name}: no occlusion pipeline")),
            }
        }
        match (render.get_resource::<GeneratorPipelines>(), self.filtered) {
            (Some(pipelines), true) => {
                for (pass, id) in [
                    ("first downsample", pipelines.downsample_first),
                    ("second downsample", pipelines.downsample_second),
                    ("copy", pipelines.copy),
                    ("radiance", pipelines.radiance),
                    ("irradiance", pipelines.irradiance),
                ] {
                    if !matches!(
                        cache.get_compute_pipeline_state(id),
                        CachedPipelineState::Ok(_)
                    ) {
                        missing.push(format!(
                            "the environment-map filter's {pass} did not compile"
                        ));
                    }
                }
            }
            (None, true) => missing.push("Bevy turned its environment-map filter off".to_owned()),
            (Some(_), false) => missing.push(
                "Bevy's environment-map filter runs here now, so the handheld tier no longer \
                 needs its light filtered on the CPU"
                    .to_owned(),
            ),
            (None, false) => {}
        }
        let compiled = |label: &str| {
            cache.pipelines().any(|pipeline| {
                let named = match &pipeline.descriptor {
                    PipelineDescriptor::RenderPipelineDescriptor(render) => render.label.as_deref(),
                    PipelineDescriptor::ComputePipelineDescriptor(compute) => {
                        compute.label.as_deref()
                    }
                    PipelineDescriptor::MeshPipelineDescriptor(mesh) => mesh.label.as_deref(),
                };
                named == Some(label) && matches!(pipeline.state, CachedPipelineState::Ok(_))
            })
        };
        let hazy = cache.pipelines().any(|pipeline| {
            matches!(
                &pipeline.descriptor,
                PipelineDescriptor::RenderPipelineDescriptor(render)
                    if render.label.as_deref() == Some("volumetric lighting pipeline")
            )
        });
        for name in self.hazed {
            if !render
                .entity(view_of(name))
                .contains::<bevy::light::VolumetricFog>()
            {
                missing.push(format!("{name}: no haze in its view"));
            }
        }
        if !self.hazed.is_empty() && !compiled("volumetric lighting pipeline") {
            missing.push("Bevy's haze pipeline did not compile".to_owned());
        }
        if self.hazed.is_empty() && hazy {
            missing.push("a haze pipeline was made on a tier that has no haze".to_owned());
        }
        if self.particles {
            if !compiled(SIMULATE_LABEL) {
                missing.push("the particle simulation's pipeline did not compile".to_owned());
            }
            if !compiled(DRAW_LABEL) {
                missing.push("no particle draw pipeline compiled".to_owned());
            }
        }
        // How many pipelines labelled `label` compiled, and how many exist.
        let count = |label: &str| {
            cache.pipelines().fold((0, 0), |(ok, all), pipeline| {
                let named = match &pipeline.descriptor {
                    PipelineDescriptor::RenderPipelineDescriptor(render) => render.label.as_deref(),
                    PipelineDescriptor::ComputePipelineDescriptor(compute) => {
                        compute.label.as_deref()
                    }
                    PipelineDescriptor::MeshPipelineDescriptor(mesh) => mesh.label.as_deref(),
                };
                if named == Some(label) {
                    let done = matches!(pipeline.state, CachedPipelineState::Ok(_));
                    (ok + usize::from(done), all + 1)
                } else {
                    (ok, all)
                }
            })
        };
        let resolved = |wanted: bool| {
            cache.pipelines().any(|pipeline| {
                matches!(
                    &pipeline.descriptor,
                    PipelineDescriptor::RenderPipelineDescriptor(render)
                        if render.label.as_deref() == Some(DRAW_LABEL)
                            && render.vertex.shader_defs.iter().any(
                                |def| matches!(def, ShaderDefVal::Bool(name, _) if name == "ASHLAR_RESOLVED")
                            ) == wanted
                ) && matches!(pipeline.state, CachedPipelineState::Ok(_))
            })
        };
        let lens = [
            ("TAA's resolve", "taa_pipeline", 1),
            ("depth of field's two passes", "depth of field pipeline", 2),
        ];
        for (what, label, passes) in lens {
            let (ok, all) = count(label);
            if self.lens && ok < passes {
                missing.push(format!(
                    "{what}: {ok} of {passes} pipelines compiled ({all} made)"
                ));
            }
            if !self.lens && all > 0 {
                missing.push(format!("{what} was made on a tier with no lens"));
            }
        }
        if self.lens && !resolved(true) {
            missing.push("no particle draw after the resolve compiled".to_owned());
        }
        if self.particles && !resolved(false) {
            missing.push("no particle draw in the transparent phase compiled".to_owned());
        }
        if !self.lens && resolved(true) {
            missing.push("a particle draw after the resolve on a tier with no lens".to_owned());
        }
        missing
    }
}

/// A browser cannot run a pipeline its device refuses, nor a module wgpu's
/// WebGPU backend cannot write, and Bevy quits on its first frame when one of
/// its mesh pipelines is invalid. This draws every browser surface on every
/// camera of the browser floor, and the handheld cameras with
/// `SurfaceQuality::HANDHELD` on WebGPU's guaranteed limits, for six frames.
/// wgpu-core holds each device to the limits it was asked for, and to
/// [`FLOOR_FEATURES`] or [`HANDHELD_FEATURES`] and no other feature, so a
/// pipeline over its floor is refused here. Each tier's [`Frame`] then holds
/// that Bevy's compute passes did not quietly turn themselves off, and each
/// stage that runs an ashlar shader is composed and written as WGSL.
///
/// It needs a device because the shader defs are the pipeline specialisers',
/// and the noop device is enough for them.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "two tiers, each a device, its cameras and what its frame must draw"
)]
fn every_ashlar_pipeline_validates_and_writes_wgsl() {
    // A relative directory is the workspace's, as `just browser-check` names
    // it, and not this crate's, where cargo runs the test.
    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dump = std::env::var_os("ASHLAR_WGSL_DUMP").map(|dir| workspace.join(dir));
    if let Some(dump) = &dump {
        std::fs::create_dir_all(dump).unwrap();
    }
    let mut written = Written::default();
    let tiers: [(
        &str,
        WgpuLimits,
        WgpuFeatures,
        SurfaceQuality,
        fn(&mut World),
        Frame,
    ); 2] = [
        (
            "the browser floor",
            BROWSER_LIMITS,
            FLOOR_FEATURES,
            SurfaceQuality::FULL,
            browser_cameras,
            Frame {
                lit: &[
                    "the slice's camera",
                    "the web demo's full tier",
                    "the handheld slice's camera",
                ],
                occluded: &[
                    "the slice's camera",
                    "the web demo's full tier",
                    "the handheld slice's camera",
                ],
                filtered: true,
                hazed: &["the slice's camera"],
                particles: true,
                lens: true,
            },
        ),
        (
            "WebGPU's guaranteed limits",
            HANDHELD_LIMITS,
            HANDHELD_FEATURES,
            SurfaceQuality::HANDHELD,
            handheld_cameras,
            Frame {
                lit: &[
                    "the web demo's handheld tier",
                    "the handheld tier with distance fog",
                ],
                occluded: &[],
                filtered: false,
                hazed: &[],
                particles: true,
                lens: false,
            },
        ),
    ];
    for (device_name, limits, features, quality, cameras, frame) in tiers {
        let mut app = floor_app(limits, features, quality);
        cameras(app.world_mut());
        browser_surfaces(app.world_mut());
        for _ in 0..6 {
            app.update();
        }
        let refused = &app.world().resource::<Refused>().0;
        assert!(
            refused.is_empty(),
            "wgpu refused on {device_name}:\n{}",
            refused.join("\n")
        );
        let unlit = frame.missing(&mut app);
        assert!(
            unlit.is_empty(),
            "on {device_name}, the frame draws less than it should:\n{}",
            unlit.join("\n")
        );
        let failed = pipeline_errors(&app);
        assert!(
            failed.is_empty(),
            "on {device_name}, pipelines failed to build:\n{}",
            failed.join("\n")
        );
        assert!(
            draws_shader(&app, "ashlar/space.wesl"),
            "on {device_name}, no pipeline drew the space dome; pipelines in error:\n{}",
            pipeline_errors(&app).join("\n")
        );
        write_ashlar_stages(&app, dump.as_deref(), &mut written);
    }

    println!("{} stages composed and written as WGSL", written.stages);
    for line in &written.seen {
        println!("  {line}");
    }
    #[cfg(feature = "scatter")]
    for wanted in [
        "ashlar/scatter.wesl vertex",
        "ashlar/scatter.wesl vertex PREPASS_PIPELINE",
        "ashlar/scatter.wesl vertex MOTION_VECTOR_PREPASS",
        "ashlar/scatter.wesl vertex NORMAL_PREPASS",
        "ashlar/scatter.wesl vertex MULTISAMPLED",
        "ashlar/scatter.wesl vertex VISIBILITY_RANGE_DITHER",
        "ashlar/scatter_impostor.wesl vertex",
        "ashlar/scatter_impostor.wesl vertex PREPASS_PIPELINE",
        "ashlar/scatter_impostor.wesl vertex MOTION_VECTOR_PREPASS",
        "ashlar/scatter_impostor.wesl vertex MULTISAMPLED",
        "ashlar/scatter_impostor.wesl vertex VISIBILITY_RANGE_DITHER",
    ] {
        assert!(
            written.seen.contains(wanted),
            "no pipeline drew {wanted}, so the test checked less than it says"
        );
    }
    #[cfg(feature = "water")]
    for wanted in [
        "ashlar/water.wesl vertex WATER_COMPACT_VERTEX",
        "ashlar/water.wesl fragment",
        "ashlar/water.wesl fragment DEPTH_PREPASS",
        "ashlar/water.wesl fragment DISTANCE_FOG",
        "ashlar/water.wesl fragment VIEW_TRANSMISSION_TEXTURE",
        "ashlar/water_motion.wesl vertex WATER_COMPACT_VERTEX",
        "ashlar/water_motion.wesl vertex PREPASS_PIPELINE",
        "ashlar/water_motion.wesl fragment MOTION_VECTOR_PREPASS",
    ] {
        assert!(
            written.seen.contains(wanted),
            "no pipeline drew {wanted}, so the test checked less than it says"
        );
    }
    #[cfg(feature = "strands")]
    for wanted in [
        "ashlar/strand-wind/vertex.wesl vertex",
        "ashlar/strand-wind/prepass.wesl vertex PREPASS_PIPELINE",
        "ashlar/strand-wind/instanced-vertex.wesl vertex",
    ] {
        assert!(
            written.seen.contains(wanted),
            "no pipeline drew {wanted}, so the test checked less than it says"
        );
    }
    for wanted in [
        "ashlar/anti_tiling.wesl fragment DISTANCE_FOG",
        "ashlar/anti_tiling.wesl fragment ASHLAR_TERRAIN_SPLAT",
        "ashlar/anti_tiling.wesl fragment ASHLAR_SPLAT_WEIGHTS",
        "ashlar/anti_tiling.wesl vertex ASHLAR_COMPACT_VERTEX",
        "ashlar/anti_tiling.wesl fragment ASHLAR_SURFACE_COLOR",
        "ashlar/anti_tiling.wesl fragment PREPASS_PIPELINE",
        "ashlar/anti_tiling.wesl fragment MULTISAMPLED",
        "ashlar/anti_tiling.wesl fragment TONEMAP_IN_SHADER",
        "ashlar/anti_tiling.wesl fragment DEPTH_PREPASS",
        "ashlar/anti_tiling.wesl fragment NORMAL_PREPASS",
        "ashlar/anti_tiling.wesl fragment MOTION_VECTOR_PREPASS",
        "ashlar/anti_tiling.wesl fragment SCREEN_SPACE_AMBIENT_OCCLUSION",
        "ashlar/anti_tiling.wesl fragment ASHLAR_NO_LATTICE",
        "ashlar/anti_tiling.wesl fragment BLEND_PREMULTIPLIED_ALPHA",
        "ashlar/anti_tiling.wesl fragment TONEMAP_METHOD_TONY_MC_MAPFACE",
        "ashlar/anti_tiling.wesl fragment TONEMAP_METHOD_AGX",
        "ashlar/impostor.wesl fragment",
        "ashlar/sky.wesl fragment",
        "ashlar/film.wesl fragment",
        "ashlar/particles/simulate.wgsl compute",
        "ashlar/particles/draw.wesl vertex",
        "ashlar/particles/draw.wesl fragment DEPTH_PREPASS",
        "ashlar/particles/draw.wesl fragment PARTICLE_LIT",
        "ashlar/particles/draw.wesl fragment PARTICLE_ALPHA",
        "ashlar/particles/draw.wesl fragment MULTISAMPLED",
        "ashlar/particles/draw.wesl vertex ASHLAR_RESOLVED",
        "ashlar/anti_tiling.wesl vertex MOTION_VECTOR_PREPASS",
        "ashlar/sky.wesl vertex PREPASS_PIPELINE",
        "ashlar/sky.wesl fragment MOTION_VECTOR_PREPASS",
        "ashlar/space.wesl fragment",
        "ashlar/space.wesl vertex PREPASS_PIPELINE",
        "ashlar/space.wesl fragment MOTION_VECTOR_PREPASS",
    ] {
        assert!(
            written.seen.contains(wanted),
            "no pipeline drew {wanted}, so the test checked less than it says"
        );
    }
    assert!(
        written
            .seen
            .iter()
            .any(|seen| seen.ends_with("volumetric_fog/volumetric_fog.wesl fragment")),
        "no pipeline drew Bevy's haze, so the test checked less than it says"
    );
    for bevys in ["taa/taa.wesl fragment", "dof/dof.wesl fragment"] {
        assert!(
            written.seen.iter().any(|seen| seen.ends_with(bevys)),
            "no pipeline drew Bevy's {bevys}, so the test checked less than it says"
        );
    }
    assert!(
        written.refused.is_empty(),
        "{} of {} stages do not validate or write as WGSL:\n{}",
        written.refused.len(),
        written.stages,
        written.refused.join("\n")
    );
}

/// Whether a render pipeline of `app` whose fragment stage runs the shader at
/// `path` compiled.
fn draws_shader(app: &App, path: &str) -> bool {
    use bevy::render::render_resource::CachedPipelineState;

    let shaders = app.world().resource::<Assets<Shader>>();
    let render = app.sub_app(RenderApp).world();
    render
        .resource::<PipelineCache>()
        .pipelines()
        .any(|pipeline| {
            let PipelineDescriptor::RenderPipelineDescriptor(descriptor) = &pipeline.descriptor
            else {
                return false;
            };
            descriptor.fragment.as_ref().is_some_and(|fragment| {
                shaders
                    .get(fragment.shader.id())
                    .is_some_and(|shader| shader.path == path)
            }) && matches!(pipeline.state, CachedPipelineState::Ok(_))
        })
}

/// Every cached pipeline that failed, by label, with what the cache said of it.
fn pipeline_errors(app: &App) -> Vec<String> {
    use bevy::render::render_resource::CachedPipelineState;

    let render = app.sub_app(RenderApp).world();
    render
        .resource::<PipelineCache>()
        .pipelines()
        .filter_map(|pipeline| match &pipeline.state {
            CachedPipelineState::Err(error) => {
                let label = match &pipeline.descriptor {
                    PipelineDescriptor::RenderPipelineDescriptor(render) => render.label.clone(),
                    PipelineDescriptor::ComputePipelineDescriptor(compute) => compute.label.clone(),
                    PipelineDescriptor::MeshPipelineDescriptor(mesh) => mesh.label.clone(),
                };
                Some(format!(
                    "{}: {error}",
                    label.as_deref().unwrap_or("unlabelled")
                ))
            }
            _ => None,
        })
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Ashlar's plugin and the strand wind's, which a game with strands adds
/// beside it.
#[cfg(feature = "strands")]
struct WithStrandWind;

#[cfg(feature = "strands")]
impl Plugin for WithStrandWind {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ashlar_bevy::baked::AshlarPlugin::default(),
            ashlar_bevy::wind::StrandWindPlugin,
        ));
    }
}

/// Strand cards on the wind material, opaque, cut out and lit through, and a
/// GPU-instanced strand layer, which reads its roots from a storage buffer.
#[cfg(feature = "strands")]
fn strand_surfaces(world: &mut World) {
    let blade = world.resource_mut::<Assets<Mesh>>().add(triangle(&[
        Mesh::ATTRIBUTE_NORMAL,
        Mesh::ATTRIBUTE_UV_0,
        Mesh::ATTRIBUTE_COLOR,
        ashlar_bevy::strands::ATTRIBUTE_STRAND_WIND,
    ]));
    for base in [
        StandardMaterial::default(),
        StandardMaterial {
            alpha_mode: AlphaMode::Mask(0.5),
            ..default()
        },
        StandardMaterial {
            double_sided: true,
            cull_mode: None,
            diffuse_transmission: 0.4,
            ..default()
        },
    ] {
        let wind = world
            .resource_mut::<Assets<ashlar_bevy::wind::StrandWindMaterial>>()
            .add(ashlar_bevy::wind::StrandWindMaterial {
                base,
                extension: default(),
            });
        world.spawn((Mesh3d(blade.clone()), MeshMaterial3d(wind)));
    }

    let packed = world
        .resource_mut::<Assets<Mesh>>()
        .add(triangle(&[ashlar_bevy::strands::ATTRIBUTE_STRAND_PACKED]));
    let roots = world
        .resource_mut::<Assets<bevy::render::storage::ShaderBuffer>>()
        .add(bevy::render::storage::ShaderBuffer::new(
            vec![0_u8; 64],
            RenderAssetUsages::default(),
        ));
    let instanced = world
        .resource_mut::<Assets<ashlar_bevy::wind::StrandInstancedMaterial>>()
        .add(ashlar_bevy::wind::StrandInstancedMaterial {
            base: StandardMaterial {
                double_sided: true,
                cull_mode: None,
                ..default()
            },
            extension: ashlar_bevy::wind::StrandInstancedExtension {
                params: default(),
                roots,
            },
        });
    world.spawn((Mesh3d(packed), MeshMaterial3d(instanced)));
}

/// Chrome's limit tier for a desktop GPU, as an RTX 4090 reported it through
/// Dawn's Vulkan backend on 2026-11-19: 48 sampled and 8 storage textures per
/// stage. The floor may not ask for more than a desktop browser gives.
const CHROME_DESKTOP_TIER: (u32, u32) = (48, 8);

#[test]
fn the_browser_floor_raises_only_what_it_names() {
    let defaults = WgpuLimits::defaults();
    let lowered = WgpuLimits {
        max_sampled_textures_per_shader_stage: defaults.max_sampled_textures_per_shader_stage,
        max_storage_textures_per_shader_stage: defaults.max_storage_textures_per_shader_stage,
        ..BROWSER_LIMITS
    };
    assert_eq!(
        lowered, defaults,
        "the floor raises a limit beyond the two it names"
    );
    assert!(
        BROWSER_LIMITS.max_sampled_textures_per_shader_stage
            > defaults.max_sampled_textures_per_shader_stage
            && BROWSER_LIMITS.max_sampled_textures_per_shader_stage <= CHROME_DESKTOP_TIER.0,
        "sampled textures: {}",
        BROWSER_LIMITS.max_sampled_textures_per_shader_stage
    );
    assert!(
        BROWSER_LIMITS.max_storage_textures_per_shader_stage
            > defaults.max_storage_textures_per_shader_stage
            && BROWSER_LIMITS.max_storage_textures_per_shader_stage <= CHROME_DESKTOP_TIER.1,
        "storage textures: {}",
        BROWSER_LIMITS.max_storage_textures_per_shader_stage
    );
    assert_eq!(HANDHELD_LIMITS, defaults);
    assert_eq!(
        browser_features(),
        WgpuFeatures::all_webgpu_mask()
            .difference(WgpuFeatures::IMMEDIATES | WgpuFeatures::PRIMITIVE_INDEX)
    );
}

/// The `key: number` pairs between the braces after `name:` in `source`.
fn object_after(source: &str, name: &str) -> Vec<(String, u32)> {
    let start = source
        .find(&format!("{name}:"))
        .unwrap_or_else(|| panic!("no `{name}:` in the page check's FLOOR"));
    let rest = &source[start..];
    let open = rest.find('{').unwrap();
    let close = rest.find('}').unwrap();
    rest[open + 1..close]
        .split(',')
        .map(str::trim)
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once(':').unwrap();
            (key.trim().to_owned(), value.trim().parse().unwrap())
        })
        .collect()
}

#[test]
fn the_page_check_demands_the_floor() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("web/webgpu-check.mjs");
    let source = std::fs::read_to_string(&path).unwrap();
    let floor = source
        .lines()
        .find(|line| line.starts_with("export const FLOOR"))
        .expect("the page check exports its FLOOR on one line");
    let mut full = object_after(floor, "full");
    full.sort();
    assert_eq!(
        full,
        [
            (
                "maxSampledTexturesPerShaderStage".to_owned(),
                BROWSER_LIMITS.max_sampled_textures_per_shader_stage
            ),
            (
                "maxStorageTexturesPerShaderStage".to_owned(),
                BROWSER_LIMITS.max_storage_textures_per_shader_stage
            ),
        ],
        "the page's full floor is not `BROWSER_LIMITS`'s two raised limits"
    );
    assert_eq!(
        object_after(floor, "handheld"),
        [],
        "the page's handheld floor asks for more than WebGPU guarantees"
    );

    let features = source
        .lines()
        .find(|line| line.starts_with("export const FEATURES"))
        .expect("the page check exports its FEATURES on one line");
    for (tier, wanted) in [("full", FLOOR_FEATURES), ("handheld", HANDHELD_FEATURES)] {
        assert_eq!(
            features_after(features, tier),
            wanted,
            "the page's {tier} features are not the Rust constant's"
        );
    }
}

/// The features named in the brackets after `name:` in `source`.
fn features_after(source: &str, name: &str) -> WgpuFeatures {
    let start = source
        .find(&format!("{name}:"))
        .unwrap_or_else(|| panic!("no `{name}:` in the page check's FEATURES"));
    let rest = &source[start..];
    let open = rest.find('[').unwrap();
    let close = rest.find(']').unwrap();
    rest[open + 1..close]
        .split(',')
        .map(|name| name.trim().trim_matches('"'))
        .filter(|name| !name.is_empty())
        .fold(WgpuFeatures::empty(), |demanded, name| {
            let (_, flag) = WEBGPU_FEATURE_NAMES
                .iter()
                .find(|(each, _)| *each == name)
                .unwrap_or_else(|| panic!("the page check demands {name}, which no browser names"));
            demanded | *flag
        })
}

/// The features of [`browser_features`] by the names a WebGPU adapter gives
/// them, `GPUFeatureName` in the WebGPU specification.
const WEBGPU_FEATURE_NAMES: [(&str, WgpuFeatures); 16] = [
    ("depth-clip-control", WgpuFeatures::DEPTH_CLIP_CONTROL),
    ("depth32float-stencil8", WgpuFeatures::DEPTH32FLOAT_STENCIL8),
    (
        "texture-compression-bc",
        WgpuFeatures::TEXTURE_COMPRESSION_BC,
    ),
    (
        "texture-compression-bc-sliced-3d",
        WgpuFeatures::TEXTURE_COMPRESSION_BC_SLICED_3D,
    ),
    (
        "texture-compression-etc2",
        WgpuFeatures::TEXTURE_COMPRESSION_ETC2,
    ),
    (
        "texture-compression-astc",
        WgpuFeatures::TEXTURE_COMPRESSION_ASTC,
    ),
    (
        "texture-compression-astc-sliced-3d",
        WgpuFeatures::TEXTURE_COMPRESSION_ASTC_SLICED_3D,
    ),
    ("timestamp-query", WgpuFeatures::TIMESTAMP_QUERY),
    (
        "indirect-first-instance",
        WgpuFeatures::INDIRECT_FIRST_INSTANCE,
    ),
    ("shader-f16", WgpuFeatures::SHADER_F16),
    (
        "rg11b10ufloat-renderable",
        WgpuFeatures::RG11B10UFLOAT_RENDERABLE,
    ),
    ("bgra8unorm-storage", WgpuFeatures::BGRA8UNORM_STORAGE),
    ("float32-filterable", WgpuFeatures::FLOAT32_FILTERABLE),
    ("float32-blendable", WgpuFeatures::FLOAT32_BLENDABLE),
    ("dual-source-blending", WgpuFeatures::DUAL_SOURCE_BLENDING),
    ("clip-distances", WgpuFeatures::CLIP_DISTANCES),
];

/// [`every_ashlar_pipeline_validates_and_writes_wgsl`] draws each tier's frame
/// on a device with its features and nothing more, so the page asks for
/// enough. This holds that it asks for nothing the frame could do without:
/// each feature taken away, that tier's cameras are refused.
#[test]
fn the_frame_needs_every_floor_feature() {
    assert_eq!(
        WEBGPU_FEATURE_NAMES
            .iter()
            .fold(WgpuFeatures::empty(), |all, (_, flag)| all | *flag),
        browser_features(),
        "the names do not cover the features a browser can report"
    );
    let tiers: [(
        &str,
        WgpuLimits,
        WgpuFeatures,
        SurfaceQuality,
        fn(&mut World),
    ); 2] = [
        (
            "the browser floor",
            BROWSER_LIMITS,
            FLOOR_FEATURES,
            SurfaceQuality::FULL,
            browser_cameras,
        ),
        (
            "WebGPU's guaranteed limits",
            HANDHELD_LIMITS,
            HANDHELD_FEATURES,
            SurfaceQuality::HANDHELD,
            handheld_cameras,
        ),
    ];
    for (device_name, limits, features, quality, cameras) in tiers {
        for feature in features.iter() {
            let mut app = floor_app(limits.clone(), features.difference(feature), quality);
            cameras(app.world_mut());
            for _ in 0..6 {
                app.update();
            }
            let refused = &app.world().resource::<Refused>().0;
            println!("{device_name} without {feature:?}:\n{}", refused.join("\n"));
            assert!(
                !refused.is_empty(),
                "{device_name} draws without {feature:?}, so the page need not demand it"
            );
        }
    }
}
