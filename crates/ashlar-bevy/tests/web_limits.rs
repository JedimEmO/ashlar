//! The texture budget of a web build, held without a browser.
//!
//! WebGL2 lets one shader stage sample sixteen textures, and sixteen is also
//! all WebGPU promises. The count is not per bind group: wgpu sums every
//! layout of a pipeline, so what a surface costs is Bevy's view bindings, plus
//! the six `StandardMaterial` always declares, plus whatever the extension
//! adds. A surface over the limit does not draw badly, it does not draw: the
//! pipeline layout is refused.
//!
//! Two tests hold the sum, and they split what can be known without a device
//! from what cannot.
//!
//! [`every_surface_variant_fits_the_web_texture_budget`] runs everywhere. Its
//! half of the sum that is ours it measures: the textures `anti_tiling.wgsl`
//! declares in the material group once a variant's shader defs have chosen
//! its branches. Bevy's half it cannot measure, because
//! `AsBindGroup::bind_group_layout_entries` and the view layouts both want a
//! `RenderDevice`, so that half is the two tables below, [`STANDARD_MATERIAL`]
//! and [`view_textures`].
//!
//! [`the_real_layouts_fit_a_webgl2_device`] is what keeps those tables honest.
//! It opens Bevy's renderer the way `WGPU_SETTINGS_PRIO=webgl2` does, on
//! wgpu's own `downlevel_webgl2_defaults`, takes the real bind group layouts of
//! each material and of each camera in [`cameras`], checks the tables against
//! them, and then asks wgpu for the pipeline layout itself, which is the call a
//! browser refuses. The device is wgpu's noop backend, which validates every
//! layout, shader module and pipeline as a real device would and executes
//! nothing, so the test needs no GPU; `ASHLAR_WEB_LIMITS_ADAPTER=1` opens this
//! machine's adapter instead, which is what `just draw` does.
//!
//! A shader within the budget can still be one a browser cannot compile.
//! WebGL2 runs GLSL ES 3.00, which naga writes from WGSL and which has no
//! level count for a texture and no `textureLoad` of a depth texture, among
//! other things. [`every_ashlar_pipeline_compiles_to_webgl2_glsl`] writes each
//! of ashlar's shaders through that backend, composed as the web build
//! composes it, on the same device. `just webgl2` runs the file with and
//! without the strand wind shaders.
#![allow(
    clippy::unwrap_used,
    reason = "fixtures built in the test, where a failure is the test failing"
)]

use ashlar_bevy::{
    anti_tiling::{
        AntiTilingMaterial, AntiTilingPlugin, AntiTilingUniform, TerrainSplatExtension,
        TerrainSplatMaterial, WGSL,
    },
    environment::{AshlarAtmosphere, AshlarSkyMaterial},
    impostor::{ImpostorExtension, ImpostorMaterial},
};
use bevy::{
    app::{TaskPoolOptions, TaskPoolPlugin},
    asset::RenderAssetUsages,
    camera::{Hdr, RenderTarget},
    core_pipeline::{prepass::DepthPrepass, tonemapping::Tonemapping},
    light::EnvironmentMapLight,
    mesh::{Indices, MeshVertexAttribute, PrimitiveTopology, VertexAttributeValues, VertexFormat},
    pbr::{MeshPipelineViewLayoutKey, MeshPipelineViewLayouts},
    prelude::*,
    render::{
        RenderApp, RenderPlugin,
        error_handler::{RenderErrorHandler, RenderErrorPolicy},
        pipelined_rendering::PipelinedRenderingPlugin,
        render_resource::{
            AsBindGroup, BindGroupLayoutEntry, BindingType, DownlevelFlags, PipelineCache,
            PipelineDescriptor, PipelineLayoutDescriptor, ShaderStages, TextureFormat,
            WgpuFeatures,
        },
        renderer::RenderDevice,
        settings::{WgpuLimits, WgpuSettings, WgpuSettingsPriority},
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

/// The textures Bevy 0.19's mesh view layouts declare for a camera.
///
/// Three always: the point and directional shadow maps and the view
/// transmission texture. The rest follow the camera, one flag at a time. A
/// table and not a call because the layouts want a device;
/// [`the_real_layouts_fit_a_webgl2_device`] holds it against them.
fn view_textures(key: MeshPipelineViewLayoutKey) -> u32 {
    let each = [
        (MeshPipelineViewLayoutKey::ENVIRONMENT_MAP, 2),
        (MeshPipelineViewLayoutKey::TONEMAP_IN_SHADER, 1),
        (MeshPipelineViewLayoutKey::SCREEN_SPACE_AMBIENT_OCCLUSION, 1),
        (MeshPipelineViewLayoutKey::DEPTH_PREPASS, 1),
        (MeshPipelineViewLayoutKey::NORMAL_PREPASS, 1),
        (MeshPipelineViewLayoutKey::MOTION_VECTOR_PREPASS, 1),
        (MeshPipelineViewLayoutKey::DEFERRED_PREPASS, 1),
    ];
    3 + each
        .into_iter()
        .filter(|(flag, _)| key.contains(*flag))
        .map(|(_, textures)| textures)
        .sum::<u32>()
}

/// The cameras a web build has to draw a surface on.
///
/// The first is the least a camera binds. The second is the web demo's: an
/// environment map, and HDR, so the tonemapping table belongs to a later pass
/// and not to the mesh shader. The third is that camera without HDR, which
/// reads the table in the mesh shader. The fourth is the demo's with a depth
/// prepass, which is what water reads its depth from. Each of the last two is
/// the whole budget, to the texture: one more thing on the camera (screen-space
/// occlusion, a second prepass) is one texture more than a device at these
/// limits will take, and a game that wants it there asks for a higher limit.
fn cameras() -> [(&'static str, MeshPipelineViewLayoutKey); 4] {
    let lit = MeshPipelineViewLayoutKey::ENVIRONMENT_MAP;
    [
        ("no environment map", MeshPipelineViewLayoutKey::empty()),
        ("an environment map, HDR", lit),
        (
            "an environment map, tonemapped in the shader",
            lit | MeshPipelineViewLayoutKey::TONEMAP_IN_SHADER,
        ),
        (
            "an environment map, HDR, a depth prepass",
            lit | MeshPipelineViewLayoutKey::DEPTH_PREPASS,
        ),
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

/// The texture bindings `wgsl` declares in the material group with `defs` set.
///
/// A reading of the module's own `#ifdef` lines and nothing more: the only
/// directives the file uses around its bindings. A directive this does not
/// know is a panic, because skipping one would count a branch that is not
/// compiled, or miss one that is.
fn declared_textures(wgsl: &str, defs: &[&str]) -> Vec<u32> {
    let mut branches = vec![true];
    let mut bindings = Vec::new();
    for line in wgsl.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix("#ifdef ") {
            branches.push(defs.contains(&name.trim()));
        } else if let Some(name) = line.strip_prefix("#ifndef ") {
            branches.push(!defs.contains(&name.trim()));
        } else if line == "#else" {
            let top = branches.last_mut().expect("an #else inside an #ifdef");
            *top = !*top;
        } else if line == "#endif" {
            branches.pop().expect("an #endif after an #ifdef");
        } else if line.starts_with("#if") || line.starts_with("#else ") {
            panic!("a directive this test cannot evaluate: {line}");
        } else if branches.iter().all(|on| *on)
            && line.starts_with("@group(#{MATERIAL_BIND_GROUP})")
            && line.contains(": texture_")
        {
            let binding = line
                .split_once("@binding(")
                .and_then(|(_, rest)| rest.split_once(')'))
                .and_then(|(number, _)| number.parse().ok())
                .unwrap_or_else(|| panic!("a texture without a binding number: {line}"));
            bindings.push(binding);
        }
    }
    assert_eq!(branches, [true], "the shader's #ifdef lines do not balance");
    bindings
}

/// How many textures the fragment stage can see in `entries`.
fn fragment_textures(entries: &[BindGroupLayoutEntry]) -> u32 {
    entries
        .iter()
        .filter(|entry| {
            matches!(entry.ty, BindingType::Texture { .. })
                && entry.visibility.contains(ShaderStages::FRAGMENT)
        })
        .map(|entry| entry.count.map_or(1, std::num::NonZero::get))
        .sum()
}

#[test]
fn every_surface_variant_fits_the_web_texture_budget() {
    let limit = WgpuLimits::downlevel_webgl2_defaults().max_sampled_textures_per_shader_stage;
    let mut over = Vec::new();
    for variant in variants() {
        for pass in [&[][..], &["PREPASS_PIPELINE"][..]] {
            let defs: Vec<&str> = variant.defs.iter().chain(pass).copied().collect();
            let ours = u32::try_from(declared_textures(WGSL, &defs).len()).unwrap();
            for (camera, key) in cameras() {
                let total = view_textures(key) + STANDARD_MATERIAL + ours;
                println!(
                    "{:<24} {:<46} view {} + standard {STANDARD_MATERIAL} + ashlar {ours} = {total}",
                    variant.name,
                    camera,
                    view_textures(key),
                );
                if total > limit {
                    over.push(format!(
                        "{} ({defs:?}) on a camera with {camera}: {total} textures",
                        variant.name
                    ));
                }
            }
        }
    }
    assert!(
        over.is_empty(),
        "over the {limit} textures a web fragment stage may sample:\n{}",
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
/// which [`the_real_layouts_fit_a_webgl2_device`] holds against a device.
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

/// Bevy's renderer on a device held to WebGL2's limits, with no window.
///
/// The plugin set is `tests/draw.rs`'s studio, and the settings are what
/// `WGPU_SETTINGS_PRIO=webgl2` asks for: no optional feature, and wgpu's
/// `downlevel_webgl2_defaults` for limits. Bevy decides its view bindings
/// from those at run time, so it lays the view out as it does in a browser.
fn webgl2_app() -> App {
    webgl2_app_with(AntiTilingPlugin)
}

/// The renderer at WebGL2's limits: on a real adapter when
/// `ASHLAR_WEB_LIMITS_ADAPTER` is set, else on wgpu's noop backend, which
/// validates every layout, shader module and pipeline as a device would and
/// executes nothing, so the tests need no GPU.
fn webgl2_render_creation() -> bevy::render::settings::RenderCreation {
    use bevy::render::{
        renderer::{RenderAdapter, RenderAdapterInfo, RenderInstance, RenderQueue, WgpuWrapper},
        settings::RenderResources,
    };
    use std::sync::Arc;

    if std::env::var_os("ASHLAR_WEB_LIMITS_ADAPTER").is_some() {
        return WgpuSettings {
            priority: WgpuSettingsPriority::WebGL2,
            limits: WgpuLimits::downlevel_webgl2_defaults(),
            ..default()
        }
        .into();
    }
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::NOOP,
        backend_options: wgpu::BackendOptions {
            noop: wgpu::NoopBackendOptions { enable: true },
            ..default()
        },
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter =
        bevy::tasks::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("wgpu's noop backend offers an adapter");
    let (device, queue) = bevy::tasks::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        // What Bevy asks for under `WgpuSettingsPriority::WebGL2`: no
        // optional features, and WebGL2's limits.
        required_features: wgpu::Features::empty(),
        required_limits: WgpuLimits::downlevel_webgl2_defaults(),
        ..default()
    }))
    .expect("the noop adapter takes WebGL2's limits");
    let info = adapter.get_info();
    bevy::render::settings::RenderCreation::Manual(RenderResources(
        RenderDevice::from(device),
        RenderQueue(Arc::new(WgpuWrapper::new(queue))),
        RenderAdapterInfo(WgpuWrapper::new(info)),
        RenderAdapter(Arc::new(WgpuWrapper::new(adapter))),
        RenderInstance(Arc::new(WgpuWrapper::new(instance))),
    ))
}

/// [`webgl2_app`] with `ashlar` as the plugin that brings ashlar's shaders.
fn webgl2_app_with(ashlar: impl Plugin) -> App {
    let mut app = App::new();
    app.init_resource::<Refused>()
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
                    render_creation: webgl2_render_creation(),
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
fn the_real_layouts_fit_a_webgl2_device() {
    let mut app = webgl2_app();
    let (device, views) = {
        let world = app.sub_app(RenderApp).world();
        (
            world.resource::<RenderDevice>().clone(),
            world.resource::<MeshPipelineViewLayouts>().clone(),
        )
    };
    let limit = device.limits().max_sampled_textures_per_shader_stage;
    assert_eq!(
        limit,
        WgpuLimits::downlevel_webgl2_defaults().max_sampled_textures_per_shader_stage,
        "the device was not held to WebGL2's limits"
    );

    let standard = fragment_textures(&StandardMaterial::bind_group_layout_entries(&device, true));
    assert_eq!(
        standard, STANDARD_MATERIAL,
        "`StandardMaterial` declares a different number of textures than this file's table"
    );

    let mut over = Vec::new();
    for variant in variants() {
        let material = (variant.layout)(&device);
        let ours = fragment_textures(&material) - standard;
        let declared = u32::try_from(declared_textures(WGSL, variant.defs).len()).unwrap();
        assert_eq!(
            ours, declared,
            "{}: the extension's layout and the shader's declarations disagree",
            variant.name
        );
        for (camera, key) in cameras() {
            let view = views.get_view_layout(key);
            let view_count = fragment_textures(&view.main_layout.entries)
                + fragment_textures(&view.binding_array_layout.entries);
            assert_eq!(
                view_count,
                view_textures(key),
                "a camera with {camera}: Bevy's view layout and this file's table disagree"
            );
            let total = view_count + fragment_textures(&material);
            println!(
                "{:<24} {:<46} view {view_count} + material {} = {total}",
                variant.name,
                camera,
                fragment_textures(&material),
            );
            if total > limit {
                over.push(format!(
                    "{} on a camera with {camera}: {total} textures",
                    variant.name
                ));
            }

            // The call a browser refuses. Group two is the mesh's, which
            // holds no texture a plain mesh samples, so it is left empty.
            let groups = [
                device.create_bind_group_layout("view", &view.main_layout.entries),
                device.create_bind_group_layout("view arrays", &view.binding_array_layout.entries),
                device.create_bind_group_layout("mesh", &[]),
                device.create_bind_group_layout("material", &material),
            ];
            let _layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
                label: Some("web_limits"),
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
        "over the {limit} textures a WebGL2 fragment stage may sample:\n{}\nwgpu refused:\n{}",
        over.join("\n"),
        refused.join("\n")
    );
}

/// The shading language a browser's WebGL2 compiles, as wgpu's GL backend
/// asks naga for it: GLSL ES 3.00, flagged as WebGL.
const WEBGL2_GLSL: naga::back::glsl::Version = naga::back::glsl::Version::Embedded {
    version: 300,
    is_webgl: true,
};

/// What a WebGL2 device lets a shader module use.
///
/// The capabilities `wgpu_naga_bridge` derives from what wgpu's GL backend
/// reports for an ES 3.0 context: immediates, which it always grants, and
/// half floats carried in 32 bits. No cube arrays and no sample shading,
/// which need ES 3.2.
fn webgl2_capabilities() -> naga::valid::Capabilities {
    naga::valid::Capabilities::IMMEDIATES | naga::valid::Capabilities::SHADER_FLOAT16_IN_FLOAT32
}

/// The shader defs Bevy sets only in a `wasm32` build with `webgl2`, which a
/// native run of the same app does not: the pipeline cache's own three, the
/// storage buffers a WebGL2 device does not have, and the one `WEBGL2` the
/// mesh and prepass pipelines push. The light counts are set on
/// `mesh_view_types.wgsl` rather than on a pipeline, and in that build they
/// are one directional light with one cascade.
fn web_global_defs() -> Vec<ShaderDefVal> {
    vec![
        "NO_ARRAY_TEXTURES_SUPPORT".into(),
        "NO_CUBE_ARRAY_TEXTURES_SUPPORT".into(),
        "SIXTEEN_BYTE_ALIGNMENT".into(),
        ShaderDefVal::UInt("AVAILABLE_STORAGE_BUFFER_BINDINGS".into(), 0),
    ]
}

/// A shader as the `wasm32` build registers it.
fn as_on_the_web(mut shader: Shader) -> Shader {
    for def in &mut shader.shader_defs {
        if let ShaderDefVal::UInt(name, value) = def
            && (name == "MAX_DIRECTIONAL_LIGHTS" || name == "MAX_CASCADES_PER_LIGHT")
        {
            *value = 1;
        }
    }
    shader.shader_defs.extend(web_global_defs());
    shader
}

/// The composed module, kept as naga's IR rather than handed to a device.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    clippy::unnecessary_wraps,
    reason = "the signature `ShaderCache::new` takes"
)]
fn keep_module(
    _: &(),
    source: ShaderCacheSource<'_>,
    _: &ValidateShader,
) -> Result<naga::Module, ShaderCacheError> {
    match source {
        ShaderCacheSource::Naga(module) => Ok(module),
        _ => panic!("a WGSL shader composed to something other than a naga module"),
    }
}

/// One composed stage through naga's GLSL ES 3.00 writer, with the options
/// wgpu's GL backend passes for a WebGL2 context.
///
/// The binding map numbers every resource in its class, as the backend's
/// pipeline layout does. The bounds checks are all off, which is what the
/// backend picks below desktop GL 4.3, and `TEXTURE_SHADOW_LOD` is off because
/// a browser without `EXT_texture_shadow_lod` does not grant it.
fn webgl2_glsl(module: &naga::Module, stage: naga::ShaderStage, entry: &str) -> Result<(), String> {
    use naga::back::glsl;
    let info =
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), webgl2_capabilities())
            .validate(module)
            .map_err(|error| format!("validation: {}", error.emit_to_string("")))?;
    let (module, info) = naga::back::pipeline_constants::process_overrides(
        module,
        &info,
        Some((stage, entry)),
        &naga::back::PipelineConstants::default(),
    )
    .map_err(|error| format!("overrides: {error}"))?;
    let mut binding_map = glsl::BindingMap::default();
    let mut slots = [0_u8; 5];
    for (_, global) in module.global_variables.iter() {
        let Some(binding) = global.binding else {
            continue;
        };
        let class = match module.types[global.ty].inner {
            naga::TypeInner::Sampler { .. } => 0,
            naga::TypeInner::Image {
                class: naga::ImageClass::Storage { .. },
                ..
            } => 2,
            naga::TypeInner::Image { .. } => 1,
            _ if global.space == naga::AddressSpace::Uniform => 3,
            _ => 4,
        };
        binding_map.insert(binding, slots[class]);
        slots[class] += 1;
    }
    let options = glsl::Options {
        version: WEBGL2_GLSL,
        writer_flags: glsl::WriterFlags::ADJUST_COORDINATE_SPACE
            | glsl::WriterFlags::FORCE_POINT_SIZE,
        binding_map,
        zero_initialize_workgroup_memory: true,
    };
    let pipeline_options = glsl::PipelineOptions {
        shader_stage: stage,
        entry_point: entry.to_owned(),
        multiview: None,
    };
    let unchecked = naga::proc::BoundsCheckPolicy::Unchecked;
    let policies = naga::proc::BoundsCheckPolicies {
        index: unchecked,
        buffer: unchecked,
        image_load: unchecked,
        binding_array: unchecked,
    };
    let mut glsl_text = String::new();
    glsl::Writer::new(
        &mut glsl_text,
        &module,
        &info,
        &options,
        &pipeline_options,
        policies,
    )
    .and_then(|mut writer| writer.write().map(|_| ()))
    .map_err(|error| format!("GLSL ES 3.00: {error}"))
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
            other => panic!("no zeros for {other:?}"),
        };
        mesh.insert_attribute(*attribute, values);
    }
    mesh
}

/// The cameras a web build draws through: the web demo's desktop and
/// handheld tiers, and the other view layouts a game on WebGL2 can pick,
/// tonemapping in the mesh shader, a depth prepass and distance fog, which
/// [`AtmosphereCamera`](ashlar_bevy::environment::AtmosphereCamera) adds,
/// and the two tonemappers that read a lookup table, one with the film pass.
#[expect(clippy::too_many_lines, reason = "one table of cameras")]
fn web_cameras(world: &mut World) {
    let environment = {
        let mut images = world.resource_mut::<Assets<Image>>();
        EnvironmentMapLight::solid_color(&mut images, Color::WHITE)
    };
    let tiers: [(&str, bool, Msaa, bool, bool); 5] = [
        (
            "the web demo's desktop tier",
            true,
            Msaa::Sample4,
            false,
            false,
        ),
        (
            "the web demo's handheld tier",
            true,
            Msaa::Off,
            false,
            false,
        ),
        (
            "a camera that tonemaps in the shader",
            false,
            Msaa::Off,
            false,
            false,
        ),
        (
            "a camera with a depth prepass",
            true,
            Msaa::Off,
            true,
            false,
        ),
        ("a camera with distance fog", true, Msaa::Off, false, true),
    ];
    for (order, (name, hdr, msaa, prepass, fog)) in tiers.into_iter().enumerate() {
        let target = world
            .resource_mut::<Assets<Image>>()
            .add(Image::new_target_texture(
                32,
                32,
                TextureFormat::Rgba8UnormSrgb,
                None,
            ));
        let mut camera = world.spawn((
            Name::new(name),
            Camera3d::default(),
            Camera {
                order: isize::try_from(order).unwrap(),
                ..default()
            },
            RenderTarget::Image(target.into()),
            Tonemapping::AcesFitted,
            msaa,
            environment.clone(),
            Transform::from_xyz(0.0, 0.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y),
        ));
        if hdr {
            camera.insert(Hdr);
        }
        if prepass {
            camera.insert(DepthPrepass);
        }
        if fog {
            camera.insert(bevy::pbr::DistanceFog::default());
        }
    }
    // The two tonemappers that read a 3D lookup table, each tonemapping in
    // the mesh shader as a camera without `Hdr` does, so the surface shader
    // is written with the table's texture and the code that reads it. One of
    // them carries the film pass, which on such a camera reads the
    // tonemapped frame.
    let lut_cameras = [
        (
            "a camera that tonemaps with TonyMcMapface",
            Tonemapping::TonyMcMapface,
            true,
        ),
        ("a camera that tonemaps with AgX", Tonemapping::AgX, false),
    ];
    for (index, (name, tonemapping, film)) in lut_cameras.into_iter().enumerate() {
        let target = world
            .resource_mut::<Assets<Image>>()
            .add(Image::new_target_texture(
                32,
                32,
                TextureFormat::Rgba8UnormSrgb,
                None,
            ));
        let mut camera = world.spawn((
            Name::new(name),
            Camera3d::default(),
            Camera {
                order: 10 + isize::try_from(index).unwrap(),
                ..default()
            },
            RenderTarget::Image(target.into()),
            tonemapping,
            Msaa::Off,
            environment.clone(),
            Transform::from_xyz(0.0, 0.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y),
        ));
        if film {
            camera.insert(ashlar_bevy::film::AshlarFilm::new(0.02, 1.5, 0.2, 0.55));
        }
    }
    world.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(1.0, 2.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    world.spawn((PointLight::default(), Transform::from_xyz(0.0, 1.0, 1.0)));
}

/// Every surface a web build can draw, on every vertex layout it can be drawn
/// on: each standard lobe and alpha mode on a wall, a terrain with and without
/// splat weights, an impostor and the sky.
#[expect(clippy::too_many_lines, reason = "one table of surfaces and meshes")]
fn web_surfaces(world: &mut World) {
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
    let meshes: Vec<Handle<Mesh>> = {
        let mut assets = world.resource_mut::<Assets<Mesh>>();
        [&compact[..], &splat[..], &standard[..], &coloured[..]]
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
    // correction in the pipelines every wall shares, on every web camera.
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
}

/// One stage of one pipeline: the shader, its entry point and the defs it is
/// composed with.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Composed {
    path: String,
    stage: &'static str,
    entry: Option<String>,
    defs: Vec<String>,
}

/// A browser cannot compile a shader the GLSL ES 3.00 writer refuses, and Bevy
/// quits on its first frame when one of its mesh pipelines is invalid. This
/// draws every surface on every web camera on a device held to WebGL2's
/// limits, takes each pipeline that runs one of ashlar's shaders out of
/// Bevy's cache, composes both of its stages again with the defs the `wasm32`
/// build adds, and writes each through naga's WebGL2 backend.
///
/// It needs a device because the shader defs are the pipeline specialisers',
/// and the noop device is enough for them.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scene, one pass over its pipelines and the checks on what it covered"
)]
fn every_ashlar_pipeline_compiles_to_webgl2_glsl() {
    #[cfg(not(feature = "strands"))]
    let mut app = webgl2_app_with(ashlar_bevy::baked::AshlarPlugin::default());
    #[cfg(feature = "strands")]
    let mut app = webgl2_app_with(WithStrandWind);
    web_cameras(app.world_mut());
    web_surfaces(app.world_mut());
    #[cfg(feature = "strands")]
    strand_surfaces(app.world_mut());
    for _ in 0..6 {
        app.update();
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

    let mut stages = std::collections::BTreeMap::new();
    {
        let cache = app.sub_app(RenderApp).world().resource::<PipelineCache>();
        for pipeline in cache.pipelines() {
            let PipelineDescriptor::RenderPipelineDescriptor(descriptor) = &pipeline.descriptor
            else {
                continue;
            };
            let vertex = path_of(descriptor.vertex.shader.id());
            let fragment = descriptor
                .fragment
                .as_ref()
                .map(|fragment| path_of(fragment.shader.id()));
            let ours = vertex.starts_with("ashlar/")
                || fragment
                    .as_deref()
                    .is_some_and(|path| path.starts_with("ashlar/"));
            if !ours {
                continue;
            }
            let mut add = |id: AssetId<Shader>,
                           stage: &'static str,
                           entry: &Option<std::borrow::Cow<'static, str>>,
                           defs: &[ShaderDefVal]| {
                let mut defs: Vec<ShaderDefVal> = defs.to_vec();
                defs.push("WEBGL2".into());
                let key = Composed {
                    path: path_of(id),
                    stage,
                    entry: entry.as_ref().map(ToString::to_string),
                    defs: defs.iter().map(|def| format!("{def:?}")).collect(),
                };
                stages.entry(key).or_insert((id, defs));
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
    }

    let features = WgpuFeatures::IMMEDIATES;
    let downlevel = DownlevelFlags::SHADER_F16_IN_F32
        | DownlevelFlags::COMPARISON_SAMPLERS
        | DownlevelFlags::NON_POWER_OF_TWO_MIPMAPPED_TEXTURES;
    let mut composer: ShaderCache<naga::Module, ()> =
        ShaderCache::new((), features, downlevel, keep_module);
    for (id, shader) in &shaders {
        composer.set_shader(*id, as_on_the_web(shader.clone()));
    }

    // The handheld tier's surface shader: `SurfaceQuality::HANDHELD` on the
    // handheld camera, which renders to HDR without multisampling.
    let handheld: Vec<(Composed, (AssetId<Shader>, Vec<ShaderDefVal>))> = stages
        .iter()
        .filter(|(key, _)| {
            key.path == "ashlar/anti_tiling.wgsl"
                && !key.defs.iter().any(|def| {
                    def.contains("\"MULTISAMPLED\"") || def.contains("\"TONEMAP_IN_SHADER\"")
                })
        })
        .map(|(key, (id, defs))| {
            let mut defs = defs.clone();
            defs.extend(["ASHLAR_NO_LATTICE".into(), "ASHLAR_NO_PARALLAX".into()]);
            let mut key = key.clone();
            key.defs = defs.iter().map(|def| format!("{def:?}")).collect();
            (key, (*id, defs))
        })
        .collect();
    stages.extend(handheld);

    let mut refused = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (index, (key, (id, defs))) in stages.iter().enumerate() {
        let module = match composer.get(index, *id, defs) {
            Ok(module) => module,
            Err(error) => {
                refused.push(format!("{} {}: composing: {error}", key.path, key.stage));
                continue;
            }
        };
        let stage = if key.stage == "vertex" {
            naga::ShaderStage::Vertex
        } else {
            naga::ShaderStage::Fragment
        };
        let entry = key.entry.clone().unwrap_or_else(|| {
            module
                .entry_points
                .iter()
                .find(|point| point.stage == stage)
                .map(|point| point.name.clone())
                .unwrap_or_default()
        });
        for marker in [
            "ASHLAR_TERRAIN_SPLAT",
            "ASHLAR_SPLAT_WEIGHTS",
            "ASHLAR_COMPACT_VERTEX",
            "ASHLAR_NO_LATTICE",
            "PREPASS_PIPELINE",
            "MULTISAMPLED",
            "TONEMAP_IN_SHADER",
            "DEPTH_PREPASS",
            "DISTANCE_FOG",
            "BLEND_PREMULTIPLIED_ALPHA",
            "TONEMAP_METHOD_TONY_MC_MAPFACE",
            "TONEMAP_METHOD_AGX",
        ] {
            if key
                .defs
                .iter()
                .any(|def| def.contains(&format!("\"{marker}\"")))
            {
                seen.insert(format!("{} {} {marker}", key.path, key.stage));
            }
        }
        seen.insert(format!("{} {}", key.path, key.stage));
        if let Err(error) = webgl2_glsl(&module, stage, &entry) {
            refused.push(format!(
                "{} {} `{entry}` with {}:\n    {error}",
                key.path,
                key.stage,
                key.defs.join(" ")
            ));
        }
    }
    println!(
        "{} stages composed and written as WebGL2 GLSL",
        stages.len()
    );
    for line in &seen {
        println!("  {line}");
    }
    #[cfg(feature = "strands")]
    for wanted in [
        "ashlar/strand-wind/vertex.wgsl vertex",
        "ashlar/strand-wind/prepass.wgsl vertex PREPASS_PIPELINE",
    ] {
        assert!(
            seen.contains(wanted),
            "no pipeline drew {wanted}, so the test checked less than it says"
        );
    }
    for wanted in [
        "ashlar/anti_tiling.wgsl fragment DISTANCE_FOG",
        "ashlar/anti_tiling.wgsl fragment ASHLAR_TERRAIN_SPLAT",
        "ashlar/anti_tiling.wgsl fragment ASHLAR_SPLAT_WEIGHTS",
        "ashlar/anti_tiling.wgsl vertex ASHLAR_COMPACT_VERTEX",
        "ashlar/anti_tiling.wgsl fragment PREPASS_PIPELINE",
        "ashlar/anti_tiling.wgsl fragment MULTISAMPLED",
        "ashlar/anti_tiling.wgsl fragment TONEMAP_IN_SHADER",
        "ashlar/anti_tiling.wgsl fragment DEPTH_PREPASS",
        "ashlar/anti_tiling.wgsl fragment ASHLAR_NO_LATTICE",
        "ashlar/anti_tiling.wgsl fragment BLEND_PREMULTIPLIED_ALPHA",
        "ashlar/anti_tiling.wgsl fragment TONEMAP_METHOD_TONY_MC_MAPFACE",
        "ashlar/anti_tiling.wgsl fragment TONEMAP_METHOD_AGX",
        "ashlar/impostor.wgsl fragment",
        "ashlar/sky.wgsl fragment",
        "ashlar/film.wgsl fragment",
    ] {
        assert!(
            seen.contains(wanted),
            "no pipeline drew {wanted}, so the test checked less than it says"
        );
    }
    assert!(
        refused.is_empty(),
        "{} of {} stages do not compile for WebGL2:\n{}",
        refused.len(),
        stages.len(),
        refused.join("\n")
    );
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

/// Strand cards on the wind material, opaque, cut out and lit through. The
/// GPU-instanced strands are not drawn: they read a storage buffer, which a
/// WebGL2 device does not have.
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
}

/// A square image with `levels` mip levels, every texel grey.
fn mipped(levels: u32) -> Image {
    use bevy::{
        asset::RenderAssetUsages,
        render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    };

    let side = 1_u32 << (levels - 1);
    let mut image = Image::new_fill(
        Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[128, 128, 128, 255],
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::default(),
    );
    let texels: u32 = (0..levels).map(|level| (side >> level).pow(2)).sum();
    image.data = Some(vec![128; texels as usize * 4]);
    image.texture_descriptor.mip_level_count = levels;
    image
}

/// The shader reads a map's last mip level from the uniform, because GLSL ES
/// 3.00 cannot ask the texture, so the bind group has to write the level the
/// image on the device has: four for a base colour of five levels, two for a
/// height map of three, and zero for a map that is not bound.
#[test]
fn the_uniform_carries_the_last_mip_level_of_the_bound_maps() {
    use ashlar_bevy::anti_tiling::AntiTilingUniform;
    use bevy::render::{
        render_asset::RenderAssets, render_resource::AsBindGroupShaderType, texture::GpuImage,
    };

    let read = |extension: &ashlar_bevy::anti_tiling::AntiTilingExtension,
                images: &RenderAssets<GpuImage>| {
        let uniform: AntiTilingUniform = extension.as_bind_group_shader_type(images);
        (uniform.flags.y, uniform.flags.z)
    };

    let mut app = webgl2_app();
    let (base, height) = {
        let mut images = app.world_mut().resource_mut::<Assets<Image>>();
        (images.add(mipped(5)), images.add(mipped(3)))
    };
    let mut wall = ashlar_bevy::anti_tiling::anti_tile(
        StandardMaterial::default(),
        &ashlar::AntiTiling::default(),
    )
    .extension;
    wall.base_color = Some(base);
    wall.height = Some(height);
    let mut unbound = wall.clone();
    unbound.base_color = None;
    unbound.height = None;
    for _ in 0..3 {
        app.update();
    }
    let images = app
        .sub_app(RenderApp)
        .world()
        .resource::<RenderAssets<GpuImage>>();
    assert_eq!(
        read(&wall, images),
        (4.0, 2.0),
        "the last levels of 5 and 3"
    );
    assert_eq!(read(&unbound, images), (0.0, 0.0), "no map bound");
}
