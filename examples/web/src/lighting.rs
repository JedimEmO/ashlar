//! Day and night, ported from the preview's rig (`--night`): a key and a fill,
//! an ambient, a sky, and by night bloom and a lamp in every small strong
//! emitter.
//!
//! The numbers are the preview's, and its doc comments say why each is what
//! it is; the one thing this adds is a budget. Every lit fragment loops over
//! the lamps of its cluster and a metropolis has hundreds of them, so every
//! lamp is spawned and only the ones nearest the camera are lit.
use ashlar_bevy::{
    browser::prefiltered_environment_light,
    prelude::{DAY_ENVIRONMENT_INTENSITY, NIGHT_ENVIRONMENT_INTENSITY, sky_environment_cubemap},
};
use bevy::{
    camera::visibility::RenderLayers,
    light::{CascadeShadowConfigBuilder, EnvironmentMapLight, GeneratedEnvironmentMapLight},
    post_process::bloom::Bloom,
    prelude::*,
};

use crate::{Mode, Quality, View, camera::MainCamera};

/// Prebuilt day and night HDR sky cubemaps, the camera's image-based light.
///
/// The full tier hands them to Bevy's filter, a compute pass that writes 6
/// storage textures. A phone at WebGPU's guaranteed limits has 4, and there
/// Bevy turns the filter off and the camera would get no light from the sky.
/// So the handheld tier lights with the same two skies filtered once on the
/// CPU, whatever the device.
#[derive(Resource)]
struct SkyCubemaps {
    day: Handle<Image>,
    night: Handle<Image>,
    /// The day and night skies filtered on the CPU, on the handheld tier.
    prefiltered: Option<[EnvironmentMapLight; 2]>,
}

/// Registers the rig.
pub(crate) fn plugin(app: &mut App) {
    app.insert_resource(ClearColor(DAY_SKY))
        .add_systems(Startup, spawn)
        .add_systems(Update, (rig, budget_lamps));
}

/// The key by day, in lux.
const DAY_KEY: f32 = 14_000.0;

/// The fill by day, as a share of the key.
const DAY_FILL: f32 = 2500.0 / 14_000.0;

/// The ambient by day.
const DAY_AMBIENT: f32 = 350.0;

/// The sky by day.
const DAY_SKY: Color = Color::srgb(0.075, 0.09, 0.115);

/// The moon, in lux: far above a real one, because the camera keeps its
/// daytime exposure and what matters is the ratio to the emissive surfaces.
const NIGHT_KEY: f32 = 600.0;

/// The fill by night, as a share of the key: the sky glow over a city.
const NIGHT_FILL: f32 = 0.12;

/// The ambient by night: enough that a wall in shadow is not a hole.
const NIGHT_AMBIENT: f32 = 30.0;

/// The sky by night: blue-black, so a roofline reads against it.
const NIGHT_SKY: Color = Color::srgb(0.012, 0.016, 0.03);

/// How much of a definition's emission shows by day. The library's emissive
/// values are tuned by night; against the sun they turn every lit office into
/// an orange panel.
pub(crate) const DAY_EMISSIVE: f32 = 0.25;

/// The most lamps lit at once. The preview's metropolis lights 384, so the
/// nearest ones are chosen.
const LIT_LAMPS: usize = 128;

/// The most lamps lit at once on a phone, where every lit fragment loops over
/// the lamps of its cluster: the street around the camera, and no further.
const HANDHELD_LAMPS: usize = 16;

/// The key light.
#[derive(Component)]
struct Key;

/// The fill light.
#[derive(Component)]
struct Fill;

/// A lamp the night rig may light: spawned hidden, and shown when it is one of
/// the [`LIT_LAMPS`] nearest the camera by night.
#[derive(Component)]
pub(crate) struct Lamp;

fn spawn(mut commands: Commands, mut images: ResMut<Assets<Image>>, quality: Res<Quality>) {
    let (day, night) = (
        sky_environment_cubemap(false),
        sky_environment_cubemap(true),
    );
    let prefiltered = (*quality == Quality::Handheld).then(|| {
        [
            prefiltered_environment_light(&mut images, &day, DAY_ENVIRONMENT_INTENSITY),
            prefiltered_environment_light(&mut images, &night, NIGHT_ENVIRONMENT_INTENSITY),
        ]
    });
    commands.insert_resource(SkyCubemaps {
        day: images.add(day),
        night: images.add(night),
        prefiltered,
    });
    commands.spawn((
        Key,
        DirectionalLight {
            illuminance: DAY_KEY,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(-10.0, 18.0, -14.0).looking_at(Vec3::ZERO, Vec3::Y),
        // The scene's own layer and the one the stand-ins cast on.
        RenderLayers::from_layers(&[0, STAND_IN_SHADOWS]),
    ));
    commands.spawn((
        Fill,
        DirectionalLight {
            illuminance: DAY_KEY * DAY_FILL,
            color: Color::srgb(0.65, 0.78, 1.0),
            ..default()
        },
        Transform::from_xyz(10.0, 8.0, 8.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

/// The render layer the sun alone renders, where every tower's stand-in casts
/// its shadow in place of its storeys'. See `ashlar_bevy`'s
/// `AshlarShadowCaster`.
pub(crate) const STAND_IN_SHADOWS: usize = 7;

/// The lighting a mode and a view ask for. The material stage is always lit
/// by day: a material is judged under the light it was tuned in.
fn is_night(mode: Mode, view: &View) -> bool {
    mode == Mode::Scenes && view.night
}

/// Set the key, fill, ambient, sky and bloom from the view, and the shadow
/// reach from the scene's size.
#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its inputs"
)]
fn rig(
    mut commands: Commands,
    mode: Res<Mode>,
    view: Res<View>,
    quality: Res<Quality>,
    extent: Res<crate::scenes::Extent>,
    mut key: Query<(&mut DirectionalLight, Entity), (With<Key>, Without<Fill>)>,
    mut fill: Query<&mut DirectionalLight, (With<Fill>, Without<Key>)>,
    camera: Query<Entity, With<MainCamera>>,
    mut clear: ResMut<ClearColor>,
    mut ambient: ResMut<GlobalAmbientLight>,
    cubemaps: Res<SkyCubemaps>,
) {
    if !(mode.is_changed() || view.is_changed() || extent.is_changed()) {
        return;
    }
    let night = is_night(*mode, &view);
    // The stage is a few metres across whatever scene was last loaded.
    let reach = if *mode == Mode::Materials {
        8.0
    } else {
        extent.0
    };
    let (illuminance, sky, glow) = if night {
        (NIGHT_KEY, NIGHT_SKY, NIGHT_AMBIENT)
    } else {
        (DAY_KEY, DAY_SKY, DAY_AMBIENT)
    };
    for (mut light, entity) in &mut key {
        light.illuminance = illuminance;
        // A shadow map draws the scene a second time, so a phone draws none.
        light.shadow_maps_enabled = *quality != Quality::Handheld;
        // Moonlight is sunlight, but the eye reads it cold.
        light.color = if night {
            Color::srgb(0.62, 0.72, 1.0)
        } else {
            Color::WHITE
        };
        // Shadows reach past the far side of the scene from where the camera
        // opens on it, and no further: a cascade spread over a kilometre is a
        // blur on the street in front of you, and one that ends short of the
        // building leaves it standing over a shadow cut in half.
        commands.entity(entity).insert(
            CascadeShadowConfigBuilder {
                num_cascades: 3,
                maximum_distance: (reach * 2.5).clamp(40.0, 500.0),
                first_cascade_far_bound: (reach * 0.3).clamp(10.0, 120.0),
                ..default()
            }
            .build(),
        );
    }
    for mut light in &mut fill {
        light.illuminance = illuminance * if night { NIGHT_FILL } else { DAY_FILL };
        light.color = if night {
            Color::srgb(0.4, 0.45, 0.75)
        } else {
            Color::srgb(0.65, 0.78, 1.0)
        };
    }
    clear.0 = sky;
    ambient.brightness = glow * 0.2;
    for camera in &camera {
        if let Some([day, night_light]) = &cubemaps.prefiltered {
            let light = if night { night_light } else { day };
            commands.entity(camera).insert(light.clone());
        } else {
            let (environment_map, intensity) = if night {
                (cubemaps.night.clone(), NIGHT_ENVIRONMENT_INTENSITY)
            } else {
                (cubemaps.day.clone(), DAY_ENVIRONMENT_INTENSITY)
            };
            commands
                .entity(camera)
                .insert(GeneratedEnvironmentMapLight {
                    environment_map,
                    intensity,
                    ..default()
                });
        }
        if night {
            // Bloom is what turns a neon tube into a glow.
            commands.entity(camera).insert(Bloom::NATURAL);
        } else {
            commands.entity(camera).remove::<Bloom>();
        }
    }
}

/// How often the lit lamps are chosen again, in seconds.
const REBUDGET: f32 = 0.25;

/// Light the lamps nearest the camera, by night; none by day.
fn budget_lamps(
    mode: Res<Mode>,
    view: Res<View>,
    quality: Res<Quality>,
    time: Res<Time>,
    mut since: Local<f32>,
    camera: Query<&GlobalTransform, With<MainCamera>>,
    mut lamps: Query<(Entity, &GlobalTransform, &mut Visibility), With<Lamp>>,
) {
    *since += time.delta_secs();
    if *since < REBUDGET && !view.is_changed() && !mode.is_changed() {
        return;
    }
    *since = 0.0;
    let night = is_night(*mode, &view);
    let Ok(eye) = camera.single().map(GlobalTransform::translation) else {
        return;
    };
    let mut near: Vec<(f32, Entity)> = lamps
        .iter()
        .map(|(entity, at, _)| (at.translation().distance_squared(eye), entity))
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let lit = match (night, *quality) {
        (false, _) => 0,
        (true, Quality::Full) => LIT_LAMPS,
        (true, Quality::Handheld) => HANDHELD_LAMPS,
    };
    near.truncate(lit);
    for (entity, _, mut visibility) in &mut lamps {
        let lit = near.iter().any(|(_, lamp)| *lamp == entity);
        visibility.set_if_neq(if lit {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

#[cfg(test)]
mod tests {
    use bevy::light::CascadeShadowConfig;

    use super::*;
    use crate::{LodView, scenes::Extent};

    /// After one run of [`rig`] at night on the full tier, the browser and the
    /// desktop light alike: the key casts shadows over three cascades, and the
    /// fill and the environment map are there.
    /// One `Startup` spawn and one run of [`rig`] at `quality`, by night, with
    /// no renderer: the app and its camera.
    fn rigged_at_night(quality: Quality) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Assets<Image>>()
            .init_resource::<GlobalAmbientLight>()
            .insert_resource(ClearColor(DAY_SKY))
            .insert_resource(Mode::Scenes)
            .insert_resource(quality)
            .insert_resource(Extent(60.0))
            .insert_resource(View {
                scene: 0,
                night: true,
                max_storey: None,
                hide_exterior: false,
                lod: LodView::default(),
                walk: false,
            })
            .add_systems(Startup, spawn)
            .add_systems(Update, rig);
        let camera = app.world_mut().spawn(MainCamera).id();
        app.update();
        (app, camera)
    }

    /// The handheld tier lights from a sky filtered on the CPU and not from
    /// Bevy's compute filter, which a phone at WebGPU's guaranteed limits does
    /// not run. `crates/ashlar-bevy/tests/webgpu_limits.rs` draws this camera
    /// on such a device.
    #[test]
    fn the_handheld_tier_lights_without_compute() {
        let (app, camera) = rigged_at_night(Quality::Handheld);
        let camera = app.world().entity(camera);
        assert!(!camera.contains::<GeneratedEnvironmentMapLight>());
        let light = camera
            .get::<EnvironmentMapLight>()
            .expect("the handheld camera has an environment light");
        assert!((light.intensity - NIGHT_ENVIRONMENT_INTENSITY).abs() < f32::EPSILON);
        let images = app.world().resource::<Assets<Image>>();
        let specular = images.get(&light.specular_map).expect("the specular map");
        assert!(specular.texture_descriptor.mip_level_count > 1);
        assert!(camera.contains::<Bloom>());
    }

    #[test]
    fn the_rig_lights_the_same_everywhere() {
        let (mut app, camera) = rigged_at_night(Quality::Full);

        let world = app.world_mut();
        let (key, cascades) = world
            .query_filtered::<(&DirectionalLight, &CascadeShadowConfig), With<Key>>()
            .single(world)
            .expect("one key light");
        assert!(key.shadow_maps_enabled, "the key casts by night");
        assert_eq!(cascades.bounds.len(), 3);
        assert_eq!(
            world
                .query_filtered::<(), (With<Fill>, With<DirectionalLight>)>()
                .iter(world)
                .count(),
            1,
            "the fill light is spawned"
        );
        let ambient = world.resource::<GlobalAmbientLight>().brightness;
        assert!(
            (ambient - NIGHT_AMBIENT * 0.2).abs() < 1e-4,
            "the ambient is not raised for a missing fill: {ambient}"
        );
        assert!(
            world
                .entity(camera)
                .contains::<GeneratedEnvironmentMapLight>()
        );
    }
}
