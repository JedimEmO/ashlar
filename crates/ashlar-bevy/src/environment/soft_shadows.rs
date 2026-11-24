//! Soft shadows: a penumbra that widens with the distance from what casts it.
//!
//! A shadow cast by the sun is sharp at the foot of a post and soft a few
//! metres along, because the sun is a disc half a degree across and not a
//! point. Bevy has this behind its `experimental_pbr_pcss` feature, and two
//! things keep us off it. The feature binds two more samplers in every view,
//! the last two of the sixteen a browser's fragment stage may use. And its
//! sun is wrong across cascades: its blur is the gap between blocker and
//! receiver in each cascade's own 0..1 depth, and each cascade's depth range
//! is its own slice of the frustum, so one caster casts a penumbra four or
//! five times wider in the near cascade than in the far one.
//!
//! So [`AshlarSoftShadowPlugin`] patches Bevy's two shadow shaders once they
//! have loaded, as the haze patches the fog shader, and asks for no feature:
//!
//! - The blocker search reads the shadow map with `textureLoad`, which needs
//!   no sampler ([`SHADOW_BLOCKER_PATCH`]). That alone makes Bevy's own
//!   soft shadows on spot lights work.
//! - The sun gets a function of its own ([`SUN_PCSS_FUNCTION_PATCH`]) that
//!   measures the gap in metres, through the cascade's depth range, so the
//!   penumbra is [`AshlarSoftShadow::size`] metres a metre whatever cascade a
//!   pixel falls in. Bevy's call in `sample_directional_cascade` is replaced
//!   by it ([`SUN_PCSS_CALL_PATCH`], [`SUN_PCSS_IMPORT_PATCH`]).
//!
//! Both read eight taps turned by a pattern that changes every frame, which is
//! noise without a temporal filter to average it; the component's own docs
//! say when to put it on. Should Bevy's text ever differ, no shader is
//! touched, one error is logged, and no size is written: the shadows stay
//! what the camera's filter makes them, never Bevy's sharper fallback.

use bevy::{
    pbr::{ExtractedDirectionalLight, ExtractedPointLight},
    prelude::*,
    render::{
        Render, RenderApp, RenderSystems,
        extract_component::{ExtractComponent, ExtractComponentPlugin},
        extract_resource::{ExtractResource, ExtractResourcePlugin},
    },
    shader::{Shader, Source},
};

/// The sun's penumbra in metres for each metre between what casts a shadow
/// and what takes it: its angular diameter, 0.53°.
pub const SUN_PENUMBRA: f32 = 0.0093;

/// How far from a receiver, along the sun, the blocker search looks for a
/// caster, metres. The search's radius is the light's penumbra at this
/// distance.
pub const SUN_SEARCH_METRES: f32 = 8.0;

/// On a `DirectionalLight` or a `SpotLight` that casts a shadow: a penumbra
/// that widens with the distance from the caster, resolved by a temporal
/// filter. On a camera without one it is noisy; the slice puts it on only
/// while its camera's lens is temporal.
#[derive(Component, ExtractComponent, Clone, Copy, Debug, PartialEq)]
#[extract_app(RenderApp)]
pub struct AshlarSoftShadow {
    /// A directional light's penumbra per metre from its caster
    /// ([`SUN_PENUMBRA`] is the sun); a spot's radius in metres, the mouth
    /// of its shade. Zero or less is a hard shadow.
    pub size: f32,
}

impl AshlarSoftShadow {
    /// The real sun.
    pub const SUN: Self = Self { size: SUN_PENUMBRA };

    /// The sun widened `times` (a look's softness, a storm's cloud).
    #[must_use]
    pub const fn sun(times: f32) -> Self {
        Self {
            size: SUN_PENUMBRA * times,
        }
    }

    /// A spot whose light leaves a shade's mouth `radius` metres across.
    #[must_use]
    pub const fn lamp(radius: f32) -> Self {
        Self { size: radius }
    }
}

/// The directional blocker search in `bevy_pbr::shadow_sampling`, whose
/// sampler-less branch found nothing, now reads the texel under the tap with
/// `textureLoad`. Anchored on the lines before it that only the directional
/// function has, because the cube map's search ends the same way.
pub const SHADOW_BLOCKER_PATCH: [&str; 2] = [
    "#endif  // NO_ARRAY_TEXTURES_SUPPORT
    return select(vec2(0.0), vec2(sampled_depth, 1.0), sampled_depth >= depth);

#else   // PCSS_SAMPLERS_AVAILABLE
    return vec2(0.0);
#endif  // PCSS_SAMPLERS_AVAILABLE",
    "#endif  // NO_ARRAY_TEXTURES_SUPPORT
    return select(vec2(0.0), vec2(sampled_depth, 1.0), sampled_depth >= depth);

#else   // PCSS_SAMPLERS_AVAILABLE
    // ashlar: the texel under the tap, read without a sampler.
    let ashlar_size = vec2<i32>(textureDimensions(view_bindings::directional_shadow_textures));
    let ashlar_texel = clamp(
        vec2<i32>(light_local * vec2<f32>(ashlar_size)),
        vec2<i32>(0),
        ashlar_size - vec2<i32>(1),
    );
#ifdef NO_ARRAY_TEXTURES_SUPPORT
    let ashlar_depth = textureLoad(view_bindings::directional_shadow_textures, ashlar_texel, 0);
#else
    let ashlar_depth = textureLoad(
        view_bindings::directional_shadow_textures, ashlar_texel, array_index, 0);
#endif
    return select(vec2(0.0), vec2(ashlar_depth, 1.0), ashlar_depth >= depth);
#endif  // PCSS_SAMPLERS_AVAILABLE",
];

/// `ashlar_sun_pcss` added to what `bevy_pbr::shadows` imports from
/// `shadow_sampling`.
pub const SUN_PCSS_IMPORT_PATCH: [&str; 2] = [
    "        sample_shadow_map, sample_shadow_map_pcss,
    }",
    "        sample_shadow_map, sample_shadow_map_pcss, ashlar_sun_pcss,
    }",
];

/// The sun's soft shadow in `sample_directional_cascade`: Bevy's call, and
/// ashlar's in its place, which is given the cascade's depth range in metres,
/// the length of one over the depth row of its projection.
pub const SUN_PCSS_CALL_PATCH: [&str; 2] = [
    "    if ((*light).soft_shadow_size > 0.0) {
        return sample_shadow_map_pcss(
            light_local.xy,
            light_local.z,
            array_index,
            frag_coord_xy,
            texel_size,
            (*light).soft_shadow_size,
        );
    }",
    "    if ((*light).soft_shadow_size > 0.0) {
        return ashlar_sun_pcss(
            light_local.xy,
            light_local.z,
            array_index,
            frag_coord_xy,
            texel_size,
            (*light).soft_shadow_size,
            1.0 / length(vec3<f32>(
                (*cascade).clip_from_world[0].z,
                (*cascade).clip_from_world[1].z,
                (*cascade).clip_from_world[2].z,
            )),
        );
    }",
];

/// `ashlar_sun_pcss` itself, put into `shadow_sampling` before its cube-map
/// functions, after everything it calls.
///
/// Eight blocker taps over a radius of the penumbra at
/// [`SUN_SEARCH_METRES`]; none found is the plain lookup at the pixel.
/// Otherwise the gap from the mean blocker to the receiver, in metres, times
/// `per_metre` is the penumbra, at least a texel, and eight spiral taps
/// across it are averaged. Both sets are turned by the same pattern, which
/// moves with the frame.
pub const SUN_PCSS_FUNCTION_PATCH: [&str; 2] = [
    "// NOTE: Due to the non-uniform control flow in `shadows::fetch_point_shadow`,",
    "// ashlar: the sun's penumbra in metres. `per_metre` is its width a metre
// from the caster and `depth_metres` this cascade's depth range, so the
// penumbra is the same in every cascade.
fn ashlar_sun_pcss(
    light_local: vec2<f32>,
    depth: f32,
    array_index: i32,
    frag_coord_xy: vec2<f32>,
    texel_size: f32,
    per_metre: f32,
    depth_metres: f32,
) -> f32 {
    let map_size = vec2<f32>(textureDimensions(view_bindings::directional_shadow_textures));
    let uv_per_metre = 1.0 / (texel_size * map_size);
    let rotation = random_rotation_matrix(frag_coord_xy, true);
    let search = per_metre * 8.0 * uv_per_metre;
    var blockers = vec2(0.0);
    blockers += search_for_blockers_in_shadow_map_hardware(
        light_local + (rotation * D3D_SAMPLE_POINT_POSITIONS[0]) * search, depth, array_index);
    blockers += search_for_blockers_in_shadow_map_hardware(
        light_local + (rotation * D3D_SAMPLE_POINT_POSITIONS[1]) * search, depth, array_index);
    blockers += search_for_blockers_in_shadow_map_hardware(
        light_local + (rotation * D3D_SAMPLE_POINT_POSITIONS[2]) * search, depth, array_index);
    blockers += search_for_blockers_in_shadow_map_hardware(
        light_local + (rotation * D3D_SAMPLE_POINT_POSITIONS[3]) * search, depth, array_index);
    blockers += search_for_blockers_in_shadow_map_hardware(
        light_local + (rotation * D3D_SAMPLE_POINT_POSITIONS[4]) * search, depth, array_index);
    blockers += search_for_blockers_in_shadow_map_hardware(
        light_local + (rotation * D3D_SAMPLE_POINT_POSITIONS[5]) * search, depth, array_index);
    blockers += search_for_blockers_in_shadow_map_hardware(
        light_local + (rotation * D3D_SAMPLE_POINT_POSITIONS[6]) * search, depth, array_index);
    blockers += search_for_blockers_in_shadow_map_hardware(
        light_local + (rotation * D3D_SAMPLE_POINT_POSITIONS[7]) * search, depth, array_index);
    if (blockers.y == 0.0) {
        return sample_shadow_map_hardware(light_local, depth, array_index);
    }
    let gap = (blockers.x / blockers.y - depth) * depth_metres;
    let penumbra = max(gap * per_metre, texel_size);
    let scale = 0.5 * penumbra * uv_per_metre;
    var sum = 0.0;
    sum += sample_shadow_map_hardware(
        light_local + (rotation * utils::SPIRAL_OFFSET_0_) * scale, depth, array_index);
    sum += sample_shadow_map_hardware(
        light_local + (rotation * utils::SPIRAL_OFFSET_1_) * scale, depth, array_index);
    sum += sample_shadow_map_hardware(
        light_local + (rotation * utils::SPIRAL_OFFSET_2_) * scale, depth, array_index);
    sum += sample_shadow_map_hardware(
        light_local + (rotation * utils::SPIRAL_OFFSET_3_) * scale, depth, array_index);
    sum += sample_shadow_map_hardware(
        light_local + (rotation * utils::SPIRAL_OFFSET_4_) * scale, depth, array_index);
    sum += sample_shadow_map_hardware(
        light_local + (rotation * utils::SPIRAL_OFFSET_5_) * scale, depth, array_index);
    sum += sample_shadow_map_hardware(
        light_local + (rotation * utils::SPIRAL_OFFSET_6_) * scale, depth, array_index);
    sum += sample_shadow_map_hardware(
        light_local + (rotation * utils::SPIRAL_OFFSET_7_) * scale, depth, array_index);
    return sum / 8.0;
}

// NOTE: Due to the non-uniform control flow in `shadows::fetch_point_shadow`,",
];

/// The pairs applied to `bevy_pbr`'s `render/shadow_sampling.wgsl`.
const SAMPLING_PATCHES: [[&str; 2]; 2] = [SHADOW_BLOCKER_PATCH, SUN_PCSS_FUNCTION_PATCH];

/// The pairs applied to `bevy_pbr`'s `render/shadows.wgsl`.
const SHADOWS_PATCHES: [[&str; 2]; 2] = [SUN_PCSS_IMPORT_PATCH, SUN_PCSS_CALL_PATCH];

/// Whether Bevy's shadow shaders have taken the patches.
#[derive(Resource, ExtractResource, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[extract_app(RenderApp)]
enum SoftShadowShader {
    /// Not loaded yet.
    #[default]
    Waiting,
    /// Both patched: sizes are written.
    Patched,
    /// A text was not the one the patches were written for; nothing written.
    Unknown,
}

/// Extracts [`AshlarSoftShadow`], applies the shadow-shader patches once
/// Bevy's shaders have loaded, and before `bevy::pbr::prepare_lights` writes
/// the size into the extracted light: `soft_shadow_size` on a directional
/// light, `soft_shadows_enabled` and `radius` on a spot. Writes nothing while
/// the patches have not taken, so an unknown Bevy shader means the Temporal
/// filter alone, logged once, never Bevy's sharper 0.5 fallback. A point light
/// carrying the component is warned about once and ignored. Added by
/// `AtmospherePlugin`; harmless twice.
#[derive(Clone, Copy, Debug, Default)]
pub struct AshlarSoftShadowPlugin;

/// Marks an app the plugin was already added to.
#[derive(Resource, Default)]
struct SoftShadowAdded;

impl Plugin for AshlarSoftShadowPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<SoftShadowAdded>() {
            return;
        }
        app.init_resource::<SoftShadowAdded>()
            .init_resource::<SoftShadowShader>()
            .add_plugins((
                ExtractComponentPlugin::<AshlarSoftShadow>::default(),
                ExtractResourcePlugin::<SoftShadowShader>::default(),
            ))
            .add_systems(PostUpdate, patch_shadow_shaders);
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.init_resource::<SoftShadowShader>().add_systems(
                Render,
                write_soft_shadow_sizes
                    .in_set(RenderSystems::CreateViews)
                    .before(bevy::pbr::prepare_lights),
            );
        }
    }

    fn is_unique(&self) -> bool {
        false
    }
}

/// `text` with each pair of `patches` applied, or `None` unless every `find`
/// occurs in it exactly once.
fn patched(text: &str, patches: &[[&str; 2]]) -> Option<String> {
    if !patches
        .iter()
        .all(|[find, _]| text.matches(find).count() == 1)
    {
        return None;
    }
    Some(
        patches
            .iter()
            .fold(text.to_owned(), |text, [find, replace]| {
                text.replace(find, replace)
            }),
    )
}

/// Both shaders patched, `(shadow_sampling, shadows)`, or `None` unless every
/// pair finds its line exactly once.
fn patch_both(sampling: &str, shadows: &str) -> Option<(String, String)> {
    Some((
        patched(sampling, &SAMPLING_PATCHES)?,
        patched(shadows, &SHADOWS_PATCHES)?,
    ))
}

/// Whether `path` is `bevy_pbr`'s shader `name`, `render/<name>`.
fn is_bevys(path: &str, name: &str) -> bool {
    path.contains("bevy_pbr") && path.ends_with(&format!("render/{name}"))
}

/// Give Bevy's two shadow shaders the patches once both have loaded.
fn patch_shadow_shaders(
    mut state: ResMut<SoftShadowShader>,
    shaders: Option<ResMut<Assets<Shader>>>,
) {
    if *state != SoftShadowShader::Waiting {
        return;
    }
    let Some(mut shaders) = shaders else {
        return;
    };
    let find = |name: &str| {
        shaders
            .iter()
            .find(|(_, shader)| is_bevys(&shader.path, name))
            .map(|(id, _)| id)
    };
    let (Some(sampling_id), Some(shadows_id)) =
        (find("shadow_sampling.wgsl"), find("shadows.wgsl"))
    else {
        return;
    };
    let text = |id| match shaders.get(id).map(|shader| &shader.source) {
        Some(Source::Wgsl(text)) => Some(text.to_string()),
        _ => None,
    };
    let both = text(sampling_id)
        .zip(text(shadows_id))
        .and_then(|(sampling, shadows)| patch_both(&sampling, &shadows));
    let Some((sampling, shadows)) = both else {
        tracing::error!(
            "Bevy's shadow shaders are not the ones ashlar's soft shadows were written for: \
             AshlarSoftShadow does nothing and the shadows are the camera's filter alone"
        );
        *state = SoftShadowShader::Unknown;
        return;
    };
    for (id, text) in [(sampling_id, sampling), (shadows_id, shadows)] {
        if let Some(mut shader) = shaders.get_mut(id) {
            shader.source = Source::Wgsl(text.into());
        }
    }
    *state = SoftShadowShader::Patched;
}

/// Whether this is the first warning `warned` has seen, and it is then set.
fn first_warning(warned: &mut bool) -> bool {
    !std::mem::replace(warned, true)
}

/// Writes each [`AshlarSoftShadow`] into its extracted light, in the render
/// world, before Bevy's `prepare_lights` lays the lights out for the GPU.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn write_soft_shadow_sizes(
    state: Res<SoftShadowShader>,
    mut suns: Query<(&AshlarSoftShadow, &mut ExtractedDirectionalLight)>,
    mut lamps: Query<(&AshlarSoftShadow, &mut ExtractedPointLight)>,
    mut warned: Local<bool>,
) {
    if *state != SoftShadowShader::Patched {
        return;
    }
    for (soft, mut sun) in &mut suns {
        if soft.size > 0.0 && sun.shadow_maps_enabled {
            sun.soft_shadow_size = Some(soft.size);
        }
    }
    for (soft, mut lamp) in &mut lamps {
        if lamp.spot_light_angles.is_none() {
            if first_warning(&mut warned) {
                tracing::warn!(
                    "AshlarSoftShadow is on a point light: only the sun and spot lights take \
                     it, so the point light keeps a hard shadow"
                );
            }
            continue;
        }
        if soft.size > 0.0 && lamp.shadow_maps_enabled {
            lamp.soft_shadows_enabled = true;
            lamp.radius = soft.size;
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    clippy::unwrap_used,
    reason = "sizes carried as exactly the numbers written, in fixtures where a failure is the \
              test failing"
)]
mod tests {
    use bevy::{
        ecs::{entity::EntityHashMap, system::RunSystemOnce},
        light::CascadeShadowConfig,
    };

    use super::*;

    /// Bevy's two texts reduced to the lines the patches find, each once.
    fn bevys() -> (String, String) {
        let sampling = format!(
            "fn a() {{}}\n{}\nfn b() {{}}\n{}\nfn c() {{}}\n",
            SHADOW_BLOCKER_PATCH[0], SUN_PCSS_FUNCTION_PATCH[0]
        );
        let shadows = format!(
            "#import x::{{\n{}\nfn d() {{\n{}\n}}\n",
            SUN_PCSS_IMPORT_PATCH[0], SUN_PCSS_CALL_PATCH[0]
        );
        (sampling, shadows)
    }

    #[test]
    fn the_constants_are_the_sun_and_the_search() {
        assert_eq!(AshlarSoftShadow::SUN.size, SUN_PENUMBRA);
        assert_eq!(AshlarSoftShadow::sun(2.0).size, 2.0 * SUN_PENUMBRA);
        assert_eq!(AshlarSoftShadow::lamp(0.06).size, 0.06);
        // 0.53° of arc is 0.0093 of a radian.
        assert!((SUN_PENUMBRA - 0.53_f32.to_radians()).abs() < 1e-4);
        assert!(
            SUN_PCSS_FUNCTION_PATCH[1]
                .contains(&format!("per_metre * {SUN_SEARCH_METRES:?} * uv_per_metre")),
            "the shader searches as far as SUN_SEARCH_METRES says"
        );
    }

    #[test]
    fn the_patches_apply_together_or_not_at_all() {
        let (sampling, shadows) = bevys();
        let (new_sampling, new_shadows) = patch_both(&sampling, &shadows).expect("they apply");
        for [_, replace] in SAMPLING_PATCHES {
            assert!(new_sampling.contains(replace));
        }
        for [_, replace] in SHADOWS_PATCHES {
            assert!(new_shadows.contains(replace));
        }
        assert!(new_sampling.contains("fn ashlar_sun_pcss("));
        assert!(
            !new_sampling.contains("#else   // PCSS_SAMPLERS_AVAILABLE\n    return vec2(0.0);")
        );
        // A line found twice is as unknown as a line not found.
        let twice = format!("{sampling}{}", SHADOW_BLOCKER_PATCH[0]);
        assert!(patch_both(&twice, &shadows).is_none());
        assert!(patch_both(&sampling, "fn d() {}").is_none());
    }

    /// An app with `sampling` and `shadows` at Bevy's paths; the state after
    /// two frames and the two texts then.
    fn run_with(sampling: &str, shadows: &str) -> (SoftShadowShader, String, String) {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_plugins(AshlarSoftShadowPlugin)
            .add_plugins(AshlarSoftShadowPlugin);
        let mut assets = Assets::<Shader>::default();
        let a = assets
            .add(Shader::from_wgsl(
                sampling.to_owned(),
                "embedded://bevy_pbr/render/shadow_sampling.wgsl",
            ))
            .id();
        let b = assets
            .add(Shader::from_wgsl(
                shadows.to_owned(),
                "embedded://bevy_pbr/render/shadows.wgsl",
            ))
            .id();
        app.insert_resource(assets);
        app.update();
        app.update();
        let assets = app.world().resource::<Assets<Shader>>();
        let text = |id| match &assets.get(id).expect("the shader").source {
            Source::Wgsl(text) => text.to_string(),
            _ => panic!("not WGSL"),
        };
        (
            *app.world().resource::<SoftShadowShader>(),
            text(a),
            text(b),
        )
    }

    #[test]
    fn an_unknown_shader_is_left_alone_and_no_size_is_written() {
        let (sampling, shadows) = bevys();
        let (state, a, b) = run_with(&sampling, &shadows);
        assert_eq!(state, SoftShadowShader::Patched);
        assert!(a.contains("fn ashlar_sun_pcss(") && b.contains("ashlar_sun_pcss("));

        // Bevy's call moved: neither shader is touched.
        let moved = shadows.replace("light_local.xy,", "light_local.xy ,");
        let (state, a, b) = run_with(&sampling, &moved);
        assert_eq!(state, SoftShadowShader::Unknown);
        assert_eq!(
            (a.as_str(), b.as_str()),
            (sampling.as_str(), moved.as_str())
        );

        // And with the shaders unknown, a light keeps Bevy's own values.
        let mut world = World::new();
        world.insert_resource(SoftShadowShader::Unknown);
        let sun = world.spawn((AshlarSoftShadow::SUN, directional())).id();
        let spot = world
            .spawn((AshlarSoftShadow::lamp(0.06), point(true)))
            .id();
        world.run_system_once(write_soft_shadow_sizes).unwrap();
        assert_eq!(
            world
                .get::<ExtractedDirectionalLight>(sun)
                .unwrap()
                .soft_shadow_size,
            None
        );
        let lamp = world.get::<ExtractedPointLight>(spot).unwrap();
        assert!(!lamp.soft_shadows_enabled);
        assert_eq!(lamp.radius, 0.05);
    }

    fn directional() -> ExtractedDirectionalLight {
        ExtractedDirectionalLight {
            color: LinearRgba::WHITE,
            illuminance: 1.0,
            transform: GlobalTransform::IDENTITY,
            shadow_maps_enabled: true,
            contact_shadows_enabled: false,
            volumetric: false,
            affects_lightmapped_mesh_diffuse: true,
            shadow_depth_bias: 0.0,
            shadow_normal_bias: 0.0,
            cascade_shadow_config: CascadeShadowConfig::default(),
            cascades: EntityHashMap::default(),
            frusta: EntityHashMap::default(),
            soft_shadow_size: None,
            occlusion_culling: false,
            sun_disk_angular_size: 0.0,
            sun_disk_intensity: 0.0,
        }
    }

    fn point(spot: bool) -> ExtractedPointLight {
        ExtractedPointLight {
            color: LinearRgba::WHITE,
            intensity: 1.0,
            range: 10.0,
            radius: 0.05,
            transform: GlobalTransform::IDENTITY,
            shadow_maps_enabled: true,
            contact_shadows_enabled: false,
            shadow_depth_bias: 0.0,
            shadow_normal_bias: 0.0,
            shadow_map_near_z: 0.1,
            spot_light_angles: spot.then_some((0.3, 0.6)),
            volumetric: false,
            soft_shadows_enabled: false,
            affects_lightmapped_mesh_diffuse: true,
        }
    }

    #[test]
    fn the_size_reaches_the_extracted_lights() {
        let mut world = World::new();
        world.insert_resource(SoftShadowShader::Patched);
        let sun = world
            .spawn((AshlarSoftShadow::sun(1.6), directional()))
            .id();
        let spot = world
            .spawn((AshlarSoftShadow::lamp(0.09), point(true)))
            .id();
        let hard = world.spawn((AshlarSoftShadow::lamp(0.0), point(true))).id();
        let plain = world.spawn(directional()).id();
        world.run_system_once(write_soft_shadow_sizes).unwrap();
        assert_eq!(
            world
                .get::<ExtractedDirectionalLight>(sun)
                .unwrap()
                .soft_shadow_size,
            Some(1.6 * SUN_PENUMBRA)
        );
        let lamp = world.get::<ExtractedPointLight>(spot).unwrap();
        assert!(lamp.soft_shadows_enabled);
        assert_eq!(lamp.radius, 0.09);
        assert!(
            !world
                .get::<ExtractedPointLight>(hard)
                .unwrap()
                .soft_shadows_enabled,
            "a size of nothing is a hard shadow"
        );
        assert_eq!(
            world
                .get::<ExtractedDirectionalLight>(plain)
                .unwrap()
                .soft_shadow_size,
            None,
            "a light without the component is left as Bevy made it"
        );
    }

    #[test]
    fn a_point_light_is_ignored_with_one_warning() {
        let mut world = World::new();
        world.insert_resource(SoftShadowShader::Patched);
        let bulb = world
            .spawn((AshlarSoftShadow::lamp(0.06), point(false)))
            .id();
        let other = world
            .spawn((AshlarSoftShadow::lamp(0.06), point(false)))
            .id();
        let mut system = bevy::ecs::system::IntoSystem::into_system(write_soft_shadow_sizes);
        system.initialize(&mut world);
        system.run((), &mut world).unwrap();
        system.run((), &mut world).unwrap();
        for light in [bulb, other] {
            let lamp = world.get::<ExtractedPointLight>(light).unwrap();
            assert!(
                !lamp.soft_shadows_enabled,
                "a point light keeps its hard shadow"
            );
            assert_eq!(lamp.radius, 0.05);
        }
        let mut warned = false;
        assert!(
            first_warning(&mut warned),
            "the first point light is warned about"
        );
        assert!(!first_warning(&mut warned), "and no other");
    }
}
