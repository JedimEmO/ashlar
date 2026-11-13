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
//! It needs a GPU, so it is `#[ignore]`d and runs with the draw tests. It opens
//! Bevy's renderer the way `WGPU_SETTINGS_PRIO=webgl2` does, on wgpu's own
//! `downlevel_webgl2_defaults`, takes the real bind group layouts of each
//! material and of each camera in [`cameras`], checks the tables against them,
//! and then asks wgpu for the pipeline layout itself, which is the call a
//! browser refuses.
#![allow(
    clippy::unwrap_used,
    reason = "fixtures built in the test, where a failure is the test failing"
)]

use ashlar_bevy::anti_tiling::{AntiTilingMaterial, AntiTilingPlugin, TerrainSplatMaterial, WGSL};
use bevy::{
    app::{TaskPoolOptions, TaskPoolPlugin},
    pbr::{MeshPipelineViewLayoutKey, MeshPipelineViewLayouts},
    prelude::*,
    render::{
        RenderApp, RenderPlugin,
        error_handler::{RenderErrorHandler, RenderErrorPolicy},
        pipelined_rendering::PipelinedRenderingPlugin,
        render_resource::{
            AsBindGroup, BindGroupLayoutEntry, BindingType, PipelineLayoutDescriptor, ShaderStages,
        },
        renderer::RenderDevice,
        settings::{WgpuLimits, WgpuSettings, WgpuSettingsPriority},
    },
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
                    render_creation: WgpuSettings {
                        priority: WgpuSettingsPriority::WebGL2,
                        limits: WgpuLimits::downlevel_webgl2_defaults(),
                        ..default()
                    }
                    .into(),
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
        .add_plugins(AntiTilingPlugin);
    app.finish();
    app.cleanup();
    // The render world builds its view layouts in its startup schedule, which
    // the first frame runs.
    app.update();
    app
}

#[test]
#[ignore = "needs a GPU: `just draw`"]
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
