//! Haze a camera sees light through: sunbeams through a window, a lamp's cone
//! in a dusty room.
//!
//! Bevy 0.19 already draws this. Its volumetric fog marches each pixel's ray
//! through a box of fog and samples a light's shadow map at every step, so a
//! beam is bright where the light reaches and dark where something stands in
//! its way. [`AshlarHaze`] on a camera is that pass kept to one box of `reach`
//! round the camera, with the numbers a game thinks in: extinction a metre,
//! the share of it that scatters, and a gain on the light.
//!
//! Light scatters in the haze only from lights that cast shadows and carry
//! Bevy's `VolumetricLight`. That is Bevy's rule, and it is what keeps a lamp
//! in a shut room from glowing through its wall: an unshadowed lamp never
//! scatters at all. [`AshlarHazePlugin`] puts `VolumetricLight` on every
//! [`AtmosphereKeyLight`] while any camera has haze on; a game marks its own
//! shadowed lamps itself.
//!
//! Four of Bevy's defaults are changed, and they are why this wraps the pass
//! rather than handing a game the components:
//!
//! - The ambient term is off. Bevy adds an unshadowed ambient glow along the
//!   whole ray, the same indoors as out, which would light a shut room with
//!   the sky.
//! - Bevy multiplies the scattered light by the haze's extinction across the
//!   whole box (`volumetric_fog.wgsl:311`), which takes 84 % of a beam in a
//!   48 m box of indoor haze. [`AshlarHaze::to_bevy`] divides it back out
//!   through the volume's `light_intensity`, so `light` 1 is the physical
//!   amount.
//! - The ray's start is dithered by a pattern that holds still. Bevy jitters
//!   it with the frame number, which a temporal filter would resolve and
//!   which, without one, flickers; with no jitter at all a beam's edge is
//!   counted in whole steps and shows as rings of bands. So the plugin edits
//!   Bevy's fog shader once it has loaded ([`FOG_SHADER_PATCH`]): a negative
//!   `VolumetricFog::jitter` offsets each pixel's ray by that share of one
//!   of its own steps, by interleaved gradient noise of the pixel alone, the
//!   same every frame. The bands become a fine fixed grain. A positive
//!   jitter is still Bevy's. On a camera with a temporal filter (Bevy's
//!   `TemporalJitter`) the plugin gives [`TEMPORAL_DITHER`] instead: the
//!   pattern moves with the frame, eight offsets in step with the filter's
//!   eight jitters, so the filter averages the grain away, and the march
//!   takes half the steps it would. Should the shader's text ever differ,
//!   the edit is not made, an error is logged, and the haze bands as before.
//! - A lamp is a body and not a point. Bevy reads a point or spot light's
//!   falloff at each step's point, so a step that happens to land a
//!   centimetre from a lamp reads its light ten thousand times over, and a
//!   lamp's haze was a ball of glare that crawled as the camera moved. The
//!   same edit takes the falloff over the whole step and no nearer than the
//!   light's `radius` ([`FOG_SHADER_LOCAL`]).
//!
//! What it does with the rest of the frame: the pass is drawn after the
//! transparent phase and before bloom and tonemapping. So haze is laid over
//! glazing and over particles, unattenuated by either, and a bright beam
//! blooms. Distance fog is applied inside the surface shaders before it; the
//! two add, which is why the box is kept small and distance fog carries the
//! far mist.
//!
//! The box need not be round the camera. [`AshlarHazeBox`] on the camera
//! puts the haze in a box of the game's choosing, a house's rooms say, and
//! then only the air in that box scatters and dims: from indoors, the sunlit
//! air outside a window is not laid over the view through it, and every step
//! of the march is spent indoors.
//!
//! One camera at a time. Bevy's pass ignores which camera a fog volume was
//! made for, so two hazed cameras each draw both boxes. A camera needs `Hdr`;
//! a camera whose haze is off or removed loses the pass and its box, so it
//! costs nothing.
//!
//! [`AshlarPlugin`](crate::baked::AshlarPlugin) adds [`AshlarHazePlugin`].

use bevy::{
    light::{FogVolume, VolumetricFog, VolumetricLight},
    prelude::*,
    render::camera::TemporalJitter,
    shader::{Shader, Source},
    transform::TransformSystems,
};

use crate::environment::AtmosphereKeyLight;

/// Haze a camera sees light through: Bevy's volumetric fog, kept to one box
/// of `reach` round the camera. Light scatters in it only from lights that
/// cast shadows and carry `VolumetricLight`, so it shows the sun's beams
/// through windows and trees and a shadowed lamp's cone, and carries no
/// light through a wall. Draws on an `Hdr` camera; see the module docs for
/// what it does with distance fog, glazing and bloom.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct AshlarHaze {
    /// Extinction per metre: the share of what is behind that a metre of haze takes away. 0 turns the pass off.
    pub density: f32,
    /// The share of `density` that scatters rather than absorbs, 0..=1.
    pub scattering: f32,
    /// Henyey-Greenstein asymmetry, -1..1: toward 1, beams brighter looking into the light.
    pub asymmetry: f32,
    /// A gain on the light scattered toward the camera; 1 is the physical amount.
    /// Bevy's whole-volume attenuation (`volumetric_fog.wgsl:311`) is divided back out.
    pub light: f32,
    /// Linear tint of the scattered light.
    pub tint: LinearRgba,
    /// Ray-march steps per pixel.
    pub steps: u32,
    /// Half the edge of the box of haze round the camera, metres.
    pub reach: f32,
}

impl AshlarHaze {
    /// No haze: the pass and its box are removed.
    pub const OFF: Self = Self::new(0.0, 0.0, 0.0, 0.0);

    /// Haze with `steps` 32, `reach` 24 m and a white tint.
    #[must_use]
    pub const fn new(density: f32, scattering: f32, asymmetry: f32, light: f32) -> Self {
        Self {
            density,
            scattering,
            asymmetry,
            light,
            tint: LinearRgba::WHITE,
            steps: 32,
            reach: 24.0,
        }
    }

    /// The same haze marched in `steps` steps.
    #[must_use]
    pub const fn with_steps(self, steps: u32) -> Self {
        Self { steps, ..self }
    }

    /// The same haze in a box reaching `reach` metres from the camera.
    #[must_use]
    pub const fn with_reach(self, reach: f32) -> Self {
        Self { reach, ..self }
    }

    /// The same haze with its scattered light tinted `tint`.
    #[must_use]
    pub const fn with_tint(self, tint: LinearRgba) -> Self {
        Self { tint, ..self }
    }

    /// Whether this haze draws nothing: no density, no steps or no reach.
    #[must_use]
    pub fn is_off(&self) -> bool {
        !(self.density > 0.0 && self.steps > 0 && self.reach > 0.0)
    }

    /// What Bevy is given for this haze: the camera's `VolumetricFog`
    /// (`ambient_intensity` 0, `jitter` 0, `step_count`) and the box's
    /// `FogVolume` (`density_factor` 1, `scattering = density × scattering`,
    /// `absorption = density × (1 - scattering)`, `light_intensity = light ×
    /// exp(density × reach × √3)`). Public so a test can hold the mapping.
    /// The plugin then sets the jitter to `-`[`DITHER`] once Bevy's shader
    /// takes it.
    #[must_use]
    pub fn to_bevy(&self) -> (VolumetricFog, FogVolume) {
        // Bevy's box is the camera's `2 × reach` cube, so its bounding
        // radius is the half-diagonal, `reach × √3`.
        self.to_bevy_in(self.reach.max(0.0) * 3.0_f32.sqrt())
    }

    /// [`to_bevy`](Self::to_bevy) for a box whose half-diagonal is
    /// `bounding_radius` metres, as an [`AshlarHazeBox`]'s is half the length
    /// of its scale: `light_intensity = light × exp(density ×
    /// bounding_radius)`.
    #[must_use]
    pub fn to_bevy_in(&self, bounding_radius: f32) -> (VolumetricFog, FogVolume) {
        let density = self.density.max(0.0);
        let share = self.scattering.clamp(0.0, 1.0);
        let undo = (density * bounding_radius.max(0.0)).min(80.0).exp();
        (
            VolumetricFog {
                ambient_color: Color::WHITE,
                ambient_intensity: 0.0,
                jitter: 0.0,
                step_count: self.steps,
            },
            FogVolume {
                fog_color: Color::WHITE,
                density_factor: 1.0,
                density_texture: None,
                density_texture_offset: Vec3::ZERO,
                absorption: density * (1.0 - share),
                scattering: density * share,
                scattering_asymmetry: self.asymmetry.clamp(-0.99, 0.99),
                light_tint: Color::LinearRgba(self.tint),
                light_intensity: self.light.max(0.0) * undo,
            },
        )
    }
}

/// On a camera with [`AshlarHaze`]: the box its haze is in, a unit cube
/// placed, turned and scaled by this transform in the world, in place of the
/// box of `reach` round the camera. The camera may stand inside it or look at
/// it from outside. Only the air in the box scatters and dims, so a box
/// fitted to a house keeps the sunlit street out of the view through its
/// windows. Without it the haze is round the camera.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct AshlarHazeBox(pub Transform);

/// The share of one march step each pixel's ray is offset by, by a pattern
/// that is the same every frame; see the module docs.
pub const DITHER: f32 = 1.0;

/// The line of Bevy 0.20.1's `volumetric_fog.wesl` the plugin replaces, and
/// what it puts there: a negative jitter is a share of the ray's own step by
/// a pattern of the pixel alone. Public so a test can hold it against the
/// shader Bevy ships.
pub const FOG_SHADER_PATCH: [&str; 2] = [
    "let jitter = interleaved_gradient_noise(position.xy, globals.frame_count) * jitter_strength;",
    "var jitter = interleaved_gradient_noise(position.xy, globals.frame_count) * jitter_strength;
    if (jitter_strength < 0.0) {
        let ashlar_moving = jitter_strength <= -2.0;
        let ashlar_share = select(-jitter_strength, -jitter_strength - 2.0, ashlar_moving);
        jitter = interleaved_gradient_noise(
            position.xy, select(0u, globals.frame_count % 8u, ashlar_moving))
            * ashlar_share * step_size_world;
    }",
];

/// The jitter the plugin gives a camera with a temporal filter: a value under
/// -2 asks the patched shader for a dither of `-(jitter + 2)` of a step that
/// moves with the frame, `frame_count % 8`, in step with TAA's 8-point jitter.
/// The haze's steps are halved on such a camera.
pub const TEMPORAL_DITHER: f32 = -(2.0 + DITHER);

/// A second line of the same shader the plugin replaces, and what it puts
/// there: with the still dither on, a step of the sun's march is lit only
/// where three taps of the shadow map, a texel and a half out at thirds of a
/// turn, are all lit. Two pieces of a roof or a wall that meet without
/// sharing an edge leave the odd texel of the shadow map open along their
/// seam, and each such texel was a hair of beam through solid wall. A lit
/// patch less than about three texels across in any direction cannot hold
/// the three taps, so it scatters nothing; a window's beam loses a texel and
/// a half at its edge, a centimetre in the near cascade.
pub const FOG_SHADER_ERODE: [&str; 2] = [
    "sample_shadow_map_hardware(light_local.xy, light_local.z, array_index);",
    "sample_shadow_map_hardware(light_local.xy, light_local.z, array_index);
                if (jitter_strength < 0.0) {
                    let ashlar_texel = 1.5 / vec2<f32>(textureDimensions(
                        package::render::mesh_view_bindings::directional_shadow_textures));
                    local_light_attenuation = min(
                        sample_shadow_map_hardware(
                            light_local.xy + ashlar_texel * vec2<f32>(0.0, 1.0),
                            light_local.z, array_index),
                        min(
                            sample_shadow_map_hardware(
                                light_local.xy + ashlar_texel * vec2<f32>(0.866, -0.5),
                                light_local.z, array_index),
                            sample_shadow_map_hardware(
                                light_local.xy + ashlar_texel * vec2<f32>(-0.866, -0.5),
                                light_local.z, array_index)));
                }",
];

/// A third line of the same shader the plugin replaces, and what it puts
/// there: with the still dither on, a point or spot light lights a step of
/// the march by the light along the whole step, and as a body of its own
/// radius, not by the light at one point of it.
///
/// Bevy reads a light's falloff at each step's point, and a lamp is a point
/// to it. A ray that passes a hand from a hearth's light has a step that
/// lands a centimetre from it, by chance, and reads ten thousand times the
/// light of a step a metre off: a ball of glare round every lamp that is not
/// shut in a cone, which flickers as the camera moves the steps. Here the
/// light is the inverse square integrated over the step, so a ray that
/// passes close is as bright as it should be however its steps fall, and no
/// nearer than the light's radius, so a lamp of 10 cm shows a glow and not a
/// spark.
pub const FOG_SHADER_LOCAL: [&str; 2] = [
    "let distance_atten = getDistanceAttenuation(distance_square, (*light).color_inverse_square_range.w);",
    "var ashlar_square = distance_square;
            if (jitter_strength < 0.0) {
                let ashlar_along = dot(light_to_frag, Rd_world);
                let ashlar_past = sqrt(max(
                    max(distance_square - ashlar_along * ashlar_along, 0.0),
                    max((*light).position_radius.w * (*light).position_radius.w, 1e-4)));
                let ashlar_half = 0.5 * step_size_world;
                let ashlar_mean = (atan((ashlar_half - ashlar_along) / ashlar_past)
                    - atan((-ashlar_half - ashlar_along) / ashlar_past))
                    / (ashlar_past * max(step_size_world, 1e-4));
                ashlar_square = 1.0 / max(ashlar_mean, 1e-8);
            }
            let distance_atten = getDistanceAttenuation(ashlar_square, (*light).color_inverse_square_range.w);",
];

/// Whether Bevy's fog shader has taken [`FOG_SHADER_PATCH`], or was found
/// not to have the line.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
enum FogShader {
    /// Not loaded yet.
    #[default]
    Waiting,
    /// Patched: a negative jitter holds still.
    Dithers,
    /// Its text was not what the patch replaces.
    Unknown,
}

/// The fog volume kept for one camera's haze: a child of nothing, moved to
/// the camera, or to its [`AshlarHazeBox`], each frame in `PostUpdate` after
/// transform propagation.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct AshlarHazeVolume {
    /// The camera whose haze this is.
    pub camera: Entity,
}

/// On a camera whose `VolumetricFog` the plugin put there. `retiring` is set
/// the frame its haze went off: the fog stays one more extract, with no box,
/// so the render world clears the pass before the component goes.
#[derive(Component, Clone, Copy, Debug, Default)]
struct HazeFog {
    retiring: bool,
}

/// Keeps each `AshlarHaze` camera's `VolumetricFog` and its one
/// `AshlarHazeVolume`, removes both while the haze is off (so the pass and
/// its per-frame bind group cost nothing), and puts `VolumetricLight` on every
/// `AtmosphereKeyLight` while any camera has haze on. Added by `AshlarPlugin`.
#[derive(Clone, Copy, Debug, Default)]
pub struct AshlarHazePlugin;

/// Marks an app the haze plugin was already added to.
#[derive(Resource, Default)]
struct HazeAdded;

impl Plugin for AshlarHazePlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<HazeAdded>() {
            return;
        }
        app.init_resource::<HazeAdded>()
            .init_resource::<FogShader>()
            .add_systems(
                PostUpdate,
                (patch_fog_shader, sync_haze, light_key_for_haze)
                    .chain()
                    .after(TransformSystems::Propagate),
            );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

/// Whether two `VolumetricFog`s draw the same.
fn same_fog(a: &VolumetricFog, b: &VolumetricFog) -> bool {
    a.ambient_color == b.ambient_color
        && a.ambient_intensity.to_bits() == b.ambient_intensity.to_bits()
        && a.jitter.to_bits() == b.jitter.to_bits()
        && a.step_count == b.step_count
}

/// Whether two `FogVolume`s draw the same.
fn same_volume(a: &FogVolume, b: &FogVolume) -> bool {
    a.fog_color == b.fog_color
        && a.density_factor.to_bits() == b.density_factor.to_bits()
        && a.density_texture == b.density_texture
        && a.absorption.to_bits() == b.absorption.to_bits()
        && a.scattering.to_bits() == b.scattering.to_bits()
        && a.scattering_asymmetry.to_bits() == b.scattering_asymmetry.to_bits()
        && a.light_tint == b.light_tint
        && a.light_intensity.to_bits() == b.light_intensity.to_bits()
}

/// The box round a camera at `at` reaching `reach`.
fn box_at(at: Vec3, reach: f32) -> Transform {
    Transform::from_translation(at).with_scale(Vec3::splat(2.0 * reach))
}

/// Where a camera's haze is: its own box, or the one round it.
fn box_of(at: &GlobalTransform, haze: &AshlarHaze, own: Option<&AshlarHazeBox>) -> Transform {
    own.map_or_else(|| box_at(at.translation(), haze.reach), |own| own.0)
}

/// What Bevy is given for `haze` in the box `placed`, dithered when the
/// shader takes it.
///
/// On a camera with a temporal filter, `temporal`, the dither moves with the
/// frame and the march takes half the steps: the filter averages eight
/// offsets of the ray's start, which is the same sampling as eight times the
/// steps of one, so half of them is still more than the still dither had.
/// A shader that did not take the patch has no moving dither to make up for
/// the steps, so it keeps them all.
fn bevy_for(
    haze: &AshlarHaze,
    placed: &Transform,
    shader: FogShader,
    temporal: bool,
) -> (VolumetricFog, FogVolume) {
    let (mut fog, volume) = haze.to_bevy_in(0.5 * placed.scale.length());
    if shader == FogShader::Dithers {
        if temporal {
            fog.jitter = TEMPORAL_DITHER;
            fog.step_count = haze.steps.div_ceil(2);
        } else {
            fog.jitter = -DITHER;
        }
    }
    (fog, volume)
}

/// Give Bevy's fog shader [`FOG_SHADER_PATCH`] once it has loaded.
fn patch_fog_shader(mut state: ResMut<FogShader>, shaders: Option<ResMut<Assets<Shader>>>) {
    if *state != FogShader::Waiting {
        return;
    }
    let Some(mut shaders) = shaders else {
        return;
    };
    let Some(id) = shaders
        .iter()
        .find(|(_, shader)| shader.path.ends_with("volumetric_fog/volumetric_fog.wesl"))
        .map(|(id, _)| id)
    else {
        return;
    };
    let Some(mut shader) = shaders.get_mut(id) else {
        return;
    };
    let patched = match &shader.source {
        Source::Wesl(text)
            if text.matches(FOG_SHADER_PATCH[0]).count() == 1
                && text.matches(FOG_SHADER_ERODE[0]).count() == 1
                && text.matches(FOG_SHADER_LOCAL[0]).count() == 1 =>
        {
            Some(
                text.replace(FOG_SHADER_PATCH[0], FOG_SHADER_PATCH[1])
                    .replace(FOG_SHADER_ERODE[0], FOG_SHADER_ERODE[1])
                    .replace(FOG_SHADER_LOCAL[0], FOG_SHADER_LOCAL[1]),
            )
        }
        _ => None,
    };
    if let Some(patched) = patched {
        shader.source = Source::Wesl(patched.into());
        *state = FogShader::Dithers;
    } else {
        tracing::error!(
            "Bevy's volumetric fog shader is not the one ashlar's haze dither was written for: \
             the haze is drawn without it and will band"
        );
        *state = FogShader::Unknown;
    }
}

type HazeCameras<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static GlobalTransform,
        Option<&'static AshlarHaze>,
        Option<&'static AshlarHazeBox>,
        Option<&'static mut HazeFog>,
        Option<&'static VolumetricFog>,
        Has<TemporalJitter>,
    ),
    (
        Or<(With<AshlarHaze>, With<HazeFog>)>,
        Without<AshlarHazeVolume>,
    ),
>;

type HazeVolumes<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static AshlarHazeVolume,
        &'static mut Transform,
        &'static mut GlobalTransform,
        &'static mut FogVolume,
    ),
>;

#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn sync_haze(
    mut commands: Commands,
    shader: Res<FogShader>,
    mut cameras: HazeCameras,
    mut volumes: HazeVolumes,
) {
    let mut kept: Vec<Entity> = Vec::new();
    for (volume, owner, mut transform, mut global, mut fog) in &mut volumes {
        let on = cameras
            .get(owner.camera)
            .ok()
            .and_then(|(_, at, haze, own, _, _, temporal)| {
                haze.filter(|haze| !haze.is_off())
                    .map(|h| (at, h, own, temporal))
            });
        let Some((at, haze, own, temporal)) = on else {
            commands.entity(volume).despawn();
            continue;
        };
        if kept.contains(&owner.camera) {
            // A second box for one camera: only one is kept.
            commands.entity(volume).despawn();
            continue;
        }
        kept.push(owner.camera);
        let placed = box_of(at, haze, own);
        if *transform != placed {
            *transform = placed;
            *global = GlobalTransform::from(placed);
        }
        let (_, wanted) = bevy_for(haze, &placed, *shader, temporal);
        if !same_volume(&fog, &wanted) {
            *fog = wanted;
        }
    }

    for (camera, at, haze, own, fog_mark, fog, temporal) in &mut cameras {
        if let Some(haze) = haze.filter(|haze| !haze.is_off()) {
            let placed = box_of(at, haze, own);
            let (wanted, volume) = bevy_for(haze, &placed, *shader, temporal);
            if !fog.is_some_and(|fog| same_fog(fog, &wanted)) {
                commands.entity(camera).insert(wanted);
            }
            match fog_mark {
                Some(mut mark) => {
                    if mark.retiring {
                        mark.retiring = false;
                    }
                }
                None => {
                    commands.entity(camera).insert(HazeFog::default());
                }
            }
            if !kept.contains(&camera) {
                commands.spawn((
                    AshlarHazeVolume { camera },
                    volume,
                    placed,
                    GlobalTransform::from(placed),
                ));
            }
        } else if let Some(mut mark) = fog_mark {
            if mark.retiring {
                commands.entity(camera).remove::<(VolumetricFog, HazeFog)>();
            } else {
                mark.retiring = true;
            }
        }
    }
}

/// On a key light whose `VolumetricLight` the plugin put there, so it takes
/// away only its own and leaves one a game added.
#[derive(Component, Clone, Copy, Debug, Default)]
struct HazeKey;

#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn light_key_for_haze(
    mut commands: Commands,
    hazes: Query<&AshlarHaze>,
    keys: Query<(Entity, Has<VolumetricLight>, Has<HazeKey>), With<AtmosphereKeyLight>>,
) {
    let any = hazes.iter().any(|haze| !haze.is_off());
    for (key, has, ours) in &keys {
        if any && !has {
            commands.entity(key).insert((VolumetricLight, HazeKey));
        } else if !any && ours {
            commands.entity(key).remove::<(VolumetricLight, HazeKey)>();
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    reason = "fields carried as exactly the numbers written"
)]
mod tests {
    use super::*;

    #[test]
    fn off_is_off_and_new_is_on() {
        assert!(AshlarHaze::OFF.is_off());
        let haze = AshlarHaze::new(0.02, 0.9, 0.5, 1.0);
        assert!(!haze.is_off());
        assert_eq!(
            (haze.steps, haze.reach, haze.tint),
            (32, 24.0, LinearRgba::WHITE)
        );
        assert!(haze.with_steps(0).is_off());
        assert!(haze.with_reach(0.0).is_off());
        let tinted = haze
            .with_steps(48)
            .with_reach(16.0)
            .with_tint(LinearRgba::RED);
        assert_eq!(
            (tinted.steps, tinted.reach, tinted.tint),
            (48, 16.0, LinearRgba::RED)
        );
        assert!(
            AshlarHaze {
                density: 0.0,
                ..haze
            }
            .is_off()
        );
    }

    #[test]
    fn bevys_attenuation_is_divided_back_out() {
        for haze in [
            AshlarHaze::new(0.02, 0.9, 0.5, 1.0),
            AshlarHaze::new(0.06, 0.5, 0.65, 2.5).with_reach(16.0),
            AshlarHaze::new(0.004, 1.0, 0.55, 2.0).with_reach(40.0),
        ] {
            let (_, volume) = haze.to_bevy();
            // Bevy's bounding radius for the box `sync_haze` places: the
            // half-diagonal of a cube of edge `2 × reach`.
            let half_diagonal = (Vec3::splat(2.0 * haze.reach) * 0.5).length();
            let bevy =
                (-volume.density_factor * half_diagonal * (volume.absorption + volume.scattering))
                    .exp();
            let light = volume.light_intensity * bevy;
            assert!(
                (light - haze.light).abs() < 1e-4 * haze.light,
                "{haze:?}: {light} reaches the camera, not {}",
                haze.light
            );
            assert!(
                (volume.absorption + volume.scattering - haze.density).abs() < 1e-7,
                "the extinction is the density"
            );
            assert!((volume.scattering - haze.density * haze.scattering).abs() < 1e-7);
        }
    }

    #[test]
    fn the_ambient_term_and_the_jitter_are_off() {
        let (fog, volume) = AshlarHaze::new(0.05, 0.9, 0.5, 1.0)
            .with_steps(48)
            .to_bevy();
        assert_eq!(fog.ambient_intensity, 0.0);
        assert_eq!(fog.jitter, 0.0);
        assert_eq!(fog.step_count, 48);
        assert_eq!(volume.density_factor, 1.0);
        assert!(volume.density_texture.is_none());
    }

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, TransformPlugin))
            .add_plugins(AshlarHazePlugin)
            .add_plugins(AshlarHazePlugin);
        app
    }

    fn volumes(app: &mut App) -> Vec<(AshlarHazeVolume, GlobalTransform)> {
        let world = app.world_mut();
        world
            .query::<(&AshlarHazeVolume, &GlobalTransform)>()
            .iter(world)
            .map(|(volume, at)| (*volume, *at))
            .collect()
    }

    #[test]
    fn the_volume_follows_the_camera_and_goes_with_the_haze() {
        let mut app = app();
        let haze = AshlarHaze::new(0.02, 0.9, 0.5, 1.0).with_reach(10.0);
        let camera = app
            .world_mut()
            .spawn((haze, Transform::from_xyz(1.0, 2.0, 3.0)))
            .id();
        app.update();
        let boxes = volumes(&mut app);
        assert_eq!(boxes.len(), 1, "one box for one camera");
        assert_eq!(boxes[0].0.camera, camera);
        assert_eq!(boxes[0].1.translation(), Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(boxes[0].1.scale(), Vec3::splat(20.0));
        assert!(app.world().get::<VolumetricFog>(camera).is_some());

        app.world_mut()
            .entity_mut(camera)
            .insert(Transform::from_xyz(-4.0, 0.5, 9.0));
        app.update();
        let boxes = volumes(&mut app);
        assert_eq!(boxes.len(), 1);
        assert_eq!(
            boxes[0].1.translation(),
            Vec3::new(-4.0, 0.5, 9.0),
            "the box is at the camera in the frame it moved"
        );

        app.world_mut().entity_mut(camera).insert(AshlarHaze::OFF);
        app.update();
        assert!(volumes(&mut app).is_empty(), "no box while the haze is off");
        app.update();
        assert!(
            app.world().get::<VolumetricFog>(camera).is_none(),
            "and no pass, one frame after the box"
        );

        app.world_mut().entity_mut(camera).insert(haze);
        app.update();
        assert_eq!(volumes(&mut app).len(), 1);
        assert!(app.world().get::<VolumetricFog>(camera).is_some());

        app.world_mut().entity_mut(camera).despawn();
        app.update();
        assert!(volumes(&mut app).is_empty(), "the box goes with its camera");

        // A camera a game gave its own fog keeps it.
        let own = app.world_mut().spawn(VolumetricFog::default()).id();
        app.update();
        app.update();
        assert!(app.world().get::<VolumetricFog>(own).is_some());
    }

    #[test]
    fn a_haze_box_holds_the_haze_where_the_game_puts_it() {
        let mut app = app();
        let haze = AshlarHaze::new(0.04, 0.9, 0.3, 2.0);
        let house = Transform {
            translation: Vec3::new(10.0, 3.0, -4.0),
            rotation: Quat::from_rotation_y(0.7),
            scale: Vec3::new(8.0, 5.0, 6.0),
        };
        let camera = app
            .world_mut()
            .spawn((
                haze,
                AshlarHazeBox(house),
                Transform::from_xyz(50.0, 2.0, 3.0),
            ))
            .id();
        app.update();
        let boxes = volumes(&mut app);
        assert_eq!(boxes.len(), 1);
        let placed = boxes[0].1.compute_transform();
        assert!(placed.translation.distance(house.translation) < 1e-4);
        assert!(placed.scale.distance(house.scale) < 1e-4, "{placed:?}");
        assert!(placed.rotation.angle_between(house.rotation) < 1e-2);
        // Bevy's attenuation across this box, not the camera's, is undone.
        let world = app.world_mut();
        let volume = world
            .query_filtered::<&FogVolume, With<AshlarHazeVolume>>()
            .single(world)
            .expect("one box")
            .clone();
        let radius = 0.5 * house.scale.length();
        let light = volume.light_intensity * (-haze.density * radius).exp();
        assert!((light - haze.light).abs() < 1e-4, "{light}");
        assert_eq!(
            haze.to_bevy().1.light_intensity,
            haze.to_bevy_in(haze.reach * 3.0_f32.sqrt())
                .1
                .light_intensity
        );

        // The camera moves and the box stays; without it the haze is round
        // the camera again.
        app.world_mut()
            .entity_mut(camera)
            .insert(Transform::from_xyz(-9.0, 2.0, 3.0));
        app.update();
        let boxes = volumes(&mut app);
        assert!(boxes[0].1.translation().distance(house.translation) < 1e-4);
        app.world_mut().entity_mut(camera).remove::<AshlarHazeBox>();
        app.update();
        let boxes = volumes(&mut app);
        assert_eq!(boxes.len(), 1);
        assert_eq!(boxes[0].1.translation(), Vec3::new(-9.0, 2.0, 3.0));
        assert_eq!(boxes[0].1.scale(), Vec3::splat(2.0 * haze.reach));
    }

    /// An app whose shaders hold one at Bevy's fog shader's path with `text`,
    /// and a hazed camera; the camera's jitter after two frames.
    fn jitter_with(text: &str) -> (f32, String) {
        let (fog, text) = fog_with(text, false);
        (fog.jitter, text)
    }

    /// [`jitter_with`], the camera `temporal` or not, and its whole fog.
    fn fog_with(text: &str, temporal: bool) -> (VolumetricFog, String) {
        let mut app = app();
        let mut shaders = Assets::<Shader>::default();
        let id = shaders
            .add(Shader::from_wesl(
                text.to_owned(),
                "embedded://bevy_pbr/volumetric_fog/volumetric_fog.wesl",
            ))
            .id();
        app.insert_resource(shaders);
        let camera = app
            .world_mut()
            .spawn((
                AshlarHaze::new(0.02, 0.9, 0.5, 1.0).with_steps(96),
                Transform::default(),
            ))
            .id();
        if temporal {
            app.world_mut()
                .entity_mut(camera)
                .insert(TemporalJitter::default());
        }
        app.update();
        app.update();
        let fog = *app.world().get::<VolumetricFog>(camera).expect("the pass");
        let shaders = app.world().resource::<Assets<Shader>>();
        let Source::Wesl(now) = &shaders.get(id).expect("the shader").source else {
            panic!("not WGSL");
        };
        (fog, now.to_string())
    }

    #[test]
    fn a_temporal_camera_moves_its_dither_and_halves_its_steps() {
        let bevys = format!(
            "fn f() {{\n    {}\n    let a = {}\n    {}\n}}\n",
            FOG_SHADER_PATCH[0], FOG_SHADER_ERODE[0], FOG_SHADER_LOCAL[0]
        );
        let (still, _) = fog_with(&bevys, false);
        assert_eq!((still.jitter, still.step_count), (-DITHER, 96));
        let (moving, text) = fog_with(&bevys, true);
        assert_eq!(moving.jitter, TEMPORAL_DITHER, "a dither that moves");
        const { assert!(TEMPORAL_DITHER <= -2.0 && -(TEMPORAL_DITHER + 2.0) == DITHER) };
        assert_eq!(moving.step_count, 48, "half the steps");
        assert!(
            text.contains("globals.frame_count % 8u"),
            "in step with TAA's eight"
        );
        // A shader that did not take the patch: no dither and every step.
        let (unknown, _) = fog_with("fn f() { let jitter = 0.0; }", true);
        assert_eq!((unknown.jitter, unknown.step_count), (0.0, 96));
    }

    #[test]
    fn the_ray_is_dithered_by_a_still_pattern_once_the_shader_takes_it() {
        // No shaders at all, as under `MinimalPlugins`: no jitter.
        let mut bare = app();
        let camera = bare
            .world_mut()
            .spawn((AshlarHaze::new(0.02, 0.9, 0.5, 1.0), Transform::default()))
            .id();
        bare.update();
        bare.update();
        assert_eq!(
            bare.world().get::<VolumetricFog>(camera).map(|f| f.jitter),
            Some(0.0)
        );

        let bevys = format!(
            "fn f() {{\n    {}\n    let a = {}\n    {}\n}}\n",
            FOG_SHADER_PATCH[0], FOG_SHADER_ERODE[0], FOG_SHADER_LOCAL[0]
        );
        let (jitter, text) = jitter_with(&bevys);
        assert_eq!(jitter, -DITHER, "a negative jitter is the still dither");
        assert!(text.contains(FOG_SHADER_PATCH[1]));
        assert!(text.contains(FOG_SHADER_ERODE[1]));
        assert!(text.contains(FOG_SHADER_LOCAL[1]));
        assert!(
            text.contains("select(0u, globals.frame_count % 8u, ashlar_moving)"),
            "the pattern is of the pixel alone unless the camera asks for a moving one"
        );
        assert!(
            text.contains("let ashlar_moving = jitter_strength <= -2.0;"),
            "only a jitter under -2 moves"
        );
        assert!(
            text.contains("step_size_world"),
            "a share of the ray's step"
        );

        // A shader that is not the one the edit was written for is left
        // alone, and the haze is drawn with no jitter rather than Bevy's.
        let other = "fn f() { let jitter = 0.0; }";
        let (jitter, text) = jitter_with(other);
        assert_eq!(jitter, 0.0);
        assert_eq!(text, other);
    }

    #[test]
    fn the_key_light_scatters_only_while_a_camera_has_haze() {
        let mut app = app();
        let key = app
            .world_mut()
            .spawn((DirectionalLight::default(), AtmosphereKeyLight::default()))
            .id();
        let other = app.world_mut().spawn(DirectionalLight::default()).id();
        app.update();
        assert!(app.world().get::<VolumetricLight>(key).is_none());
        let camera = app
            .world_mut()
            .spawn((AshlarHaze::new(0.02, 0.9, 0.5, 1.0), Transform::default()))
            .id();
        app.update();
        assert!(app.world().get::<VolumetricLight>(key).is_some());
        assert!(
            app.world().get::<VolumetricLight>(other).is_none(),
            "only the key light is marked"
        );
        app.world_mut().entity_mut(camera).insert(AshlarHaze::OFF);
        app.update();
        assert!(app.world().get::<VolumetricLight>(key).is_none());
        app.world_mut()
            .entity_mut(camera)
            .insert(AshlarHaze::new(0.01, 0.9, 0.5, 1.0));
        app.update();
        assert!(app.world().get::<VolumetricLight>(key).is_some());
        app.world_mut().entity_mut(camera).remove::<AshlarHaze>();
        app.update();
        assert!(app.world().get::<VolumetricLight>(key).is_none());

        // A key light the game gave `VolumetricLight` itself keeps it.
        let own = app
            .world_mut()
            .spawn((
                DirectionalLight::default(),
                AtmosphereKeyLight::default(),
                VolumetricLight,
            ))
            .id();
        app.update();
        assert!(
            app.world().get::<VolumetricLight>(own).is_some(),
            "a game's own VolumetricLight stays while no camera has haze"
        );
        app.world_mut()
            .entity_mut(camera)
            .insert(AshlarHaze::new(0.01, 0.9, 0.5, 1.0));
        app.update();
        app.world_mut().entity_mut(camera).insert(AshlarHaze::OFF);
        app.update();
        assert!(
            app.world().get::<VolumetricLight>(own).is_some(),
            "and after"
        );
        assert!(app.world().get::<VolumetricLight>(key).is_none());
    }
}
