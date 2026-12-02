//! A log afloat on the settlement's pond.
//!
//! The pond's water is lifted by its waves in the vertex stage, and nothing
//! is read back from the GPU. The waves are one description,
//! `ashlar::WaterWaves`, which answers the surface's height and normal at a
//! point and a time on the CPU. [`bob`] asks it each frame, with the clock
//! the shader has and the wind that sways the trees, and sets the log on the
//! answer: it rides the same crests that are drawn, higher in a storm.
//!
//! [`POND`], [`POND_LEVEL`] and [`waves`] say again what the content step
//! says, because the game does not link it; `tools/web-probe`'s
//! `scatter_settings` test holds the two to each other. Delete this module
//! and its line in `lib.rs` and the pond is still there, with nothing on it.
use ashlar_bevy::{
    ashlar::WaterWaves,
    prelude::{AshlarBuilding, AshlarWind, AshlarWorld},
};
use bevy::prelude::*;

use ashlar_bevy::water::{WaterFieldAsset, WaterRings, WaterSurfaces, water_at, water_surface_at};

use crate::{
    air::{self, AirEffect, AirLook, AirOn, Effect, EffectKind},
    colliders::{NoCollision, Player},
    place::Place,
    walk::WalkerSettings,
};

/// The middle of the pond, world `[x, z]`.
pub const POND: [f32; 2] = [184.0, 118.0];
/// The pond's level, world `Y`.
pub const POND_LEVEL: f32 = 1.45;
/// Where the log floats, world `[x, z]`: off the middle, clear of the reeds.
pub const BERTH: [f32; 2] = [185.5, 117.0];
/// How deep the log's own origin, which is the ground it would lie on, sits
/// under the surface, metres: it floats a third out of the water.
pub const DRAUGHT: f32 = 0.16;
/// The cooked prop that floats, under the asset root.
pub const LOG: &str = "world/props/log.ashlar";

/// The pond's waves, as its material has them: the content step's
/// `integration_content::pond_waves`.
#[must_use]
pub fn waves() -> WaterWaves {
    // A pond 22 m across in a light wind lifts by millimetres: an eighth of
    // a small lake's waves, so its mirror holds still under its ripples.
    let mut waves = WaterWaves::pond([1.0, 0.35]);
    for wave in &mut waves.waves {
        wave.amplitude *= 0.125;
    }
    waves
}

/// On the thing that floats: where, on what level, and how it lies in calm.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Afloat {
    /// World `[x, z]`.
    pub at: [f32; 2],
    /// The water's level.
    pub level: f32,
    /// Turn about `Y` in calm water, radians.
    pub yaw: f32,
}

/// Where a thing afloat stands `seconds` on the renderer's clock in a wind of
/// `wind` metres: on the waves' height, less its draught, leant to their
/// normal.
#[must_use]
pub fn berth(afloat: &Afloat, seconds: f32, wind: f32) -> (Vec3, Quat) {
    let swell = waves();
    let lift = swell.height(afloat.at, seconds, wind);
    let normal = Vec3::from(swell.normal(afloat.at, seconds, wind));
    (
        Vec3::new(afloat.at[0], afloat.level + lift - DRAUGHT, afloat.at[1]),
        Quat::from_rotation_arc(Vec3::Y, normal) * Quat::from_rotation_y(afloat.yaw),
    )
}

/// Registers [`launch`] and [`bob`].
pub fn plugin(app: &mut App) {
    app.add_systems(Update, (launch, drift, bob).chain())
        .add_systems(Update, (wade::<WaterSurfaces>, mist));
}

/// The foot of the river's waterfall, where its mist rises: the content
/// step's `settlement::FALL_FOOT`, at the pool's level.
pub const FALL_FOOT: [f32; 3] = [128.0, 2.0, 112.9];

/// How much of its speed the walker keeps a metre or more out in the water.
pub const WADE_PACE: f32 = 0.5;

/// On the waterfall's mist.
#[derive(Component, Clone, Copy, Debug)]
pub struct FallMist;

/// The log drifts with the water under it and turns as it goes, and leaves
/// a wake where the current carries it and a ring now and then where it lies. The water is the cooked field's
/// (`ashlar_bevy::water::water_at`), so nothing is read back from a frame.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn drift(
    time: Res<Time>,
    fields: Option<Res<Assets<WaterFieldAsset>>>,
    mut rings: Option<ResMut<WaterRings>>,
    mut things: Query<&mut Afloat>,
    mut since: Local<f32>,
) {
    let Some(fields) = fields else {
        return;
    };
    let dt = time.delta_secs();
    *since += dt;
    for mut afloat in &mut things {
        let at = afloat.at.map(f64::from);
        let Some(flow) = water_at(&fields, at) else {
            continue;
        };
        let velocity = Vec2::from_array(flow.velocity);
        afloat.at = (Vec2::from_array(afloat.at) + velocity * dt).to_array();
        // It turns the way the water does, a full turn in about two minutes.
        afloat.yaw += velocity.length() * 0.55 * dt;
        // Carried along it leaves a wake, a stride at a time; nearly at
        // rest, a ring now and then.
        let carried = velocity.length() > 0.2;
        if *since
            > if carried {
                WaterRings::WAKE_STRIDE
            } else {
                2.2
            }
            && let Some(rings) = rings.as_mut()
        {
            *since = 0.0;
            let (at, seconds) = (Vec2::from_array(afloat.at), time.elapsed_secs_wrapped());
            if carried {
                rings.wake(at, velocity, seconds, (velocity.length() * 0.8).min(1.0));
            } else {
                rings.drop_in(at, seconds, 0.45);
            }
        }
    }
}

/// How high the water's surface stands at rest over world `[x, z]`, `None`
/// where no surface is known. The game asks `WaterPlugin`'s
/// [`WaterSurfaces`]; a test can stand a level of its own in.
pub trait WaterLevel: Resource {
    /// The surface's height over `at`, without the swell or the rings.
    fn level_at(&self, at: [f64; 2]) -> Option<f32>;
}

impl WaterLevel for WaterSurfaces {
    fn level_at(&self, at: [f64; 2]) -> Option<f32> {
        water_surface_at(self, at)
    }
}

/// Whether feet at height `feet`, where the water field says the place is
/// wet, are in the water: at or under its `surface`. `None`, where no water
/// piece's surface is known (a chunk of the far ring, or one whose surface
/// has not been read yet), is dry.
///
/// The field alone says where water lies and not how high it stands, so a
/// walker on a bridge was slowed to a wade and left a wake on the river under
/// the deck. Asking the field first keeps the bank dry where a lake's surface
/// dips under it to hide its edge.
#[must_use]
pub fn in_the_water(feet: f32, surface: Option<f32>) -> bool {
    surface.is_some_and(|surface| feet <= surface)
}

/// The walker in the water: slowed, to half its pace a metre out from the
/// bank, and leaving a wake as it wades and a ring where it stands. It is in
/// the water where the field says the place is wet and its feet are at or
/// under the surface ([`in_the_water`]): on a bridge deck or a walkway over
/// a stream, flying, or not yet set down on the ground, it is dry.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn wade<L: WaterLevel>(
    time: Res<Time>,
    fields: Option<Res<Assets<WaterFieldAsset>>>,
    surfaces: Option<Res<L>>,
    mut rings: Option<ResMut<WaterRings>>,
    mut players: Query<&mut Player>,
    mut since: Local<f32>,
    // Where the feet were a frame ago and how fast they have been going.
    mut gone: Local<Option<(Vec2, Vec2)>>,
) {
    let Some(fields) = fields else {
        return;
    };
    let free = WalkerSettings::default();
    let dt = time.delta_secs();
    *since += dt;
    for mut player in &mut players {
        let feet = player.walker.feet;
        let at = [f64::from(feet.x), f64::from(feet.z)];
        let standing = !player.flying && player.landing.is_none();
        let water = water_at(&fields, at).filter(|_| {
            standing
                && in_the_water(
                    feet.y,
                    surfaces.as_ref().and_then(|surfaces| surfaces.level_at(at)),
                )
        });
        let pace = water.map_or(1.0, |flow| 1.0 - (1.0 - WADE_PACE) * flow.edge.min(1.0));
        let (walk, run) = (free.walk_speed * pace, free.run_speed * pace);
        if (player.settings.walk_speed - walk).abs() > 1e-4 {
            player.settings.walk_speed = walk;
            player.settings.run_speed = run;
        }
        // Wading leaves a wake, stronger the faster; standing, a ring. The
        // wake goes by how far the feet did go, so its strides meet end to
        // end whatever moved them.
        let velocity = match *gone {
            Some((was, velocity)) if dt > 0.0 => velocity.lerp((feet.xz() - was) / dt, 0.25),
            _ => player.walker.velocity.xz(),
        };
        *gone = Some((feet.xz(), velocity));
        let moving = velocity.length() > 0.3;
        if water.is_some()
            && *since > if moving { WaterRings::WAKE_STRIDE } else { 1.3 }
            && let Some(rings) = rings.as_mut()
        {
            *since = 0.0;
            let seconds = time.elapsed_secs_wrapped();
            if moving {
                let strength = (velocity.length() / 1.4).clamp(0.4, 1.6);
                rings.wake(feet.xz(), velocity, seconds, strength);
            } else {
                rings.drop_in(feet.xz(), seconds, 0.6);
            }
        }
    }
}

/// Hang the waterfall's mist once: spray thrown up from where the sheet
/// lands, lit by the sun or the grow lamps and carried off by the air. Not
/// with the air off (`--air off`).
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn mist(
    mut commands: Commands,
    air: Option<Res<AirOn>>,
    place: Option<Res<Place>>,
    worlds: Query<(), With<AshlarWorld>>,
    hung: Query<(), With<FallMist>>,
) {
    let place = place.as_deref().copied().unwrap_or(Place::Settlement);
    // The settlement's river falls, and so does the station's arboretum's
    // water, a smaller fall into a pool.
    let (at, extent, name) = match place {
        Place::Settlement => (FALL_FOOT, Vec3::new(3.4, 0.0, 1.0), "river:fall"),
        Place::Station => (
            crate::landmarks::station::ARBORETUM_FALL_FOOT,
            Vec3::new(1.8, 0.0, 0.6),
            "arboretum:fall",
        ),
        Place::Metropolis => return,
    };
    // With the air off `air::hang_effects` takes every effect down each
    // frame, so one hung here would be spawned and despawned for good.
    let off = air.is_some_and(|air| !air.0);
    if off || worlds.is_empty() || !hung.is_empty() {
        return;
    }
    let effect = Effect {
        kind: EffectKind::Spray,
        room: None,
        at: Vec3::from_array(at),
        aim: Vec3::Z,
        extent,
        seed: air::seed_of(name, 0),
    };
    commands.spawn((
        Name::new("waterfall mist"),
        FallMist,
        AirEffect {
            root: None,
            effect,
            room: None,
        },
        mist_emitter(&effect, place),
        Transform::from_translation(effect.at),
    ));
}

/// The fall's spray in `place`, as [`air::drive_effects`] keeps it.
fn mist_emitter(effect: &Effect, place: Place) -> ashlar_bevy::prelude::AshlarEmitter {
    let mut emitter = air::emitter(effect, &AirLook::SOFT, 0.0, 0.0);
    if place == Place::Station {
        air::under_roof(&mut emitter);
    }
    emitter
}

/// Put the log on the pond once the settlement's world is there.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn launch(
    mut commands: Commands,
    place: Option<Res<Place>>,
    server: Option<Res<AssetServer>>,
    worlds: Query<(Entity, &AshlarWorld)>,
    afloat: Query<(), With<Afloat>>,
) {
    if !place.is_none_or(|place| *place == Place::Settlement) || !afloat.is_empty() {
        return;
    }
    let (Some(server), Some((root, world))) = (server, worlds.iter().next()) else {
        return;
    };
    commands.spawn((
        Name::new("the pond's log"),
        AshlarBuilding {
            building: server.load(LOG),
            materials: world.materials.clone(),
        },
        Afloat {
            at: BERTH,
            level: POND_LEVEL,
            yaw: 0.6,
        },
        NoCollision,
        ChildOf(root),
    ));
}

/// Set everything afloat on the waves as they stand this frame.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn bob(
    time: Res<Time>,
    wind: Option<Res<AshlarWind>>,
    mut things: Query<(&Afloat, &mut Transform)>,
) {
    // The shader's `globals.time`, and the strength the wind uniform carries.
    let seconds = time.elapsed_secs_wrapped();
    let wind = wind.map_or(0.0, |wind| wind.strength.max(0.0));
    for (afloat, mut transform) in &mut things {
        let (translation, rotation) = berth(afloat, seconds, wind);
        transform.translation = translation;
        transform.rotation = rotation;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_rides_the_waves_higher_in_a_storm_and_leans_with_them() {
        let afloat = Afloat {
            at: BERTH,
            level: POND_LEVEL,
            yaw: 0.6,
        };
        let swell = waves();
        let (mut calm, mut storm) = (0.0_f32, 0.0_f32);
        for step in 0..600_u16 {
            let seconds = f32::from(step) * 0.05;
            let (at, turn) = berth(&afloat, seconds, 0.17);
            let lift = at.y - (POND_LEVEL - DRAUGHT);
            assert!((lift - swell.height(BERTH, seconds, 0.17)).abs() < 1e-6);
            // The log's up is the water's normal.
            let normal = Vec3::from(swell.normal(BERTH, seconds, 0.17));
            // A pond's lean is so slight that Bevy takes the arc for none: the
            // log's up is the surface's to within a tenth of a degree.
            assert!((turn * Vec3::Y - normal).length() < 2e-3);
            calm = calm.max(lift.abs());
            storm = storm.max((berth(&afloat, seconds, 0.25).0.y - (POND_LEVEL - DRAUGHT)).abs());
        }
        assert!(calm > 0.005 && calm < 0.03, "it rides {calm} m in a breeze");
        assert!(storm > calm * 1.6, "{storm} m in a storm against {calm}");
    }

    /// A level water surface at a height of its own, standing in for
    /// `WaterPlugin`'s surfaces.
    #[derive(Resource)]
    struct Level(Option<f32>);

    impl WaterLevel for Level {
        fn level_at(&self, _: [f64; 2]) -> Option<f32> {
            self.0
        }
    }

    /// The content step's river at its source, the highest it stands
    /// anywhere: `integration_content::settlement::spec`.
    const RIVER_SOURCE: f32 = 2.05;

    /// An app with [`wade`] alone over water everywhere near the origin, its
    /// surface at `surface` (`None`: not known), half a second a frame, and a
    /// player whose feet are at `feet`.
    fn wading(feet: f32, surface: Option<f32>, player: impl FnOnce(&mut Player)) -> (App, Entity) {
        use ashlar_bevy::ashlar::water::{WaterField, WaterFlow};

        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
                std::time::Duration::from_millis(500),
            ))
            .init_resource::<WaterRings>()
            .insert_resource(Level(surface))
            .add_systems(Update, wade::<Level>);
        let mut fields = Assets::<WaterFieldAsset>::default();
        fields.add(WaterFieldAsset(WaterField::from_fn(
            [-8.0, -8.0],
            1.0,
            17,
            17,
            |_| WaterFlow {
                edge: 2.0,
                ..WaterFlow::default()
            },
        )));
        app.insert_resource(fields);
        let mut walker = Player::at([0.0, 0.0], 0.0);
        walker.landing = None;
        walker.walker.feet.y = feet;
        player(&mut walker);
        let walker = app.world_mut().spawn(walker).id();
        for _ in 0..8 {
            app.update();
        }
        (app, walker)
    }

    fn pace_and_rings(app: &App, player: Entity) -> (f32, bool) {
        let speed = app
            .world()
            .get::<Player>(player)
            .expect("the player")
            .settings
            .walk_speed;
        let rings = app.world().resource::<WaterRings>().rings();
        (
            speed / WalkerSettings::default().walk_speed,
            rings.iter().any(|ring| *ring != Vec4::ZERO),
        )
    }

    fn assert_dry((app, player): &(App, Entity), case: &str) {
        let (pace, rings) = pace_and_rings(app, *player);
        assert!((pace - 1.0).abs() < 1e-4, "{case}: {pace} of its pace");
        assert!(!rings, "{case}: a ring in the water");
    }

    #[test]
    fn the_walker_wades_under_the_surface_and_not_on_a_bridge_a_walkway_or_in_flight() {
        // On the bed under 0.6 m of water, a metre and more from the bank:
        // half pace, and rings.
        let (app, player) = wading(0.0, Some(0.6), |_| {});
        let (pace, rings) = pace_and_rings(&app, player);
        assert!((pace - WADE_PACE).abs() < 1e-4, "{pace} of its pace");
        assert!(rings, "a wader leaves no ring");
        // The settlement's bridge deck over the river, at its highest.
        assert_dry(
            &wading(crate::landmarks::BRIDGE_DECK, Some(RIVER_SOURCE), |_| {}),
            "on the bridge",
        );
        // The arboretum's walkway, on the station's deck, over the garden's
        // pool at the waterfall's foot.
        assert_dry(
            &wading(
                crate::landmarks::station::DECK,
                Some(crate::landmarks::station::ARBORETUM_FALL_FOOT[1]),
                |_| {},
            ),
            "on the arboretum's walkway",
        );
        // Flying, the walker left where it stood in the water: dry.
        assert_dry(
            &wading(0.0, Some(0.6), |player| player.flying = true),
            "flying",
        );
        // Not yet set down on the ground that has not arrived.
        assert_dry(
            &wading(0.0, Some(0.6), |player| player.landing = Some(0.0)),
            "landing",
        );
        // Where no surface is known, a chunk of the far ring: dry.
        assert_dry(&wading(0.0, None, |_| {}), "with no surface");
        // A bank the surface dips under is above it.
        assert!(in_the_water(0.6, Some(0.6)) && !in_the_water(0.61, Some(0.6)));
        assert!(!in_the_water(-5.0, None));
    }

    /// With the air off nothing hangs the fall's mist, which
    /// `air::hang_effects` would take down again every frame.
    #[test]
    fn no_mist_is_hung_with_the_air_off() {
        let hung = |on: bool| {
            let mut app = App::new();
            app.add_plugins(MinimalPlugins)
                .insert_resource(AirOn(on))
                .add_systems(Update, mist);
            app.world_mut()
                .spawn(AshlarWorld::new(Handle::default(), Handle::default()));
            app.update();
            app.update();
            let mut mists = app.world_mut().query::<&FallMist>();
            mists.iter(app.world()).count()
        };
        assert_eq!(hung(true), 1);
        assert_eq!(hung(false), 0);
    }
}
