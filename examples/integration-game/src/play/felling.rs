//! Felling a tree, and growing it back.
//!
//! The settlement's oaks and birches are scattered instances with no entity.
//! `X` fells the one the crosshair is on: its id goes into `ScatterHidden`,
//! so the instance is no longer drawn at any distance and its trunk leaves
//! the collision world, and the species' own prop is spawned where it stood,
//! from [`ScatterIndex::promotion`]. From there it is an ordinary entity, and
//! this module tips it over in [`FALL_SECONDS`] and lets it lie. `V` grows
//! the last felled tree back: the prop is despawned and the id leaves the
//! set.
//!
//! A lying tree collides with nothing ([`NoCollision`]). A game that wants
//! logs spawns them here in place of the fall.
//!
//! [`FellAhead`] fells the tree ahead of the camera once, without a key, and
//! holds it part way down: `--fell SECONDS` on a still.
use ashlar_bevy::{
    ashlar::scatter::{ScatterCollider, ScatterId, ScatterPlant},
    prelude::AshlarWorld,
    scatter::{ScatterHidden, ScatterIndex, ScatterSettings},
};
use bevy::prelude::*;

use super::{PlaySet, Say};
use crate::{
    SliceCamera,
    colliders::{Collisions, NoCollision, Player, ScatterTrunks},
};

/// How far from the eye a tree can be felled, metres.
pub const FELL_REACH: f32 = 3.5;

/// How long a felled tree takes to come down, seconds.
pub const FALL_SECONDS: f32 = 2.2;

/// How far from upright a felled tree lies, radians: a little short of flat,
/// on its crown.
pub const LYING: f32 = 1.48;

/// On the prop that stands in for a felled tree.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Felled {
    /// The scattered plant it was.
    pub id: ScatterId,
    /// How it stood.
    pub upright: Quat,
    /// The level direction it falls in.
    pub toward: Vec3,
    /// Seconds since it was cut.
    pub age: f32,
    /// Whether time moves it. A still holds it where it is.
    pub held: bool,
}

impl Felled {
    /// How the tree is turned at its age: from upright, slowly and then
    /// fast, to [`LYING`] toward where it falls.
    #[must_use]
    pub fn rotation(&self) -> Quat {
        let t = (self.age / FALL_SECONDS).clamp(0.0, 1.0);
        let axis = Vec3::Y
            .cross(self.toward)
            .try_normalize()
            .unwrap_or(Vec3::X);
        Quat::from_axis_angle(axis, LYING * t * t) * self.upright
    }
}

/// The felled trees, oldest first.
#[derive(Resource, Clone, Debug, Default)]
pub struct Fellings(pub Vec<Entity>);

/// Fell the tree nearest the point a quarter of `reach` ahead of the camera,
/// once it is there, and hold it `age` seconds into its fall.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct FellAhead {
    /// Four times how far ahead to look, metres.
    pub reach: f32,
    /// How far into the fall to hold the tree, seconds.
    pub age: f32,
}

/// What `--fell SECONDS` adds to a run: the order, and this module's
/// systems, which a headless run without the play layer has not got.
pub fn ahead(age: Option<f32>) -> impl Fn(&mut App) {
    move |app: &mut App| {
        if let Some(age) = age {
            app.insert_resource(FellAhead { reach: 40.0, age })
                .add_plugins(plugin);
        }
    }
}

/// Registers [`fell`], [`fall`] and [`regrow`].
pub fn plugin(app: &mut App) {
    // Once, whether the play layer or `--fell` asks first.
    if app.world().contains_resource::<Fellings>() {
        return;
    }
    app.init_resource::<Fellings>().add_systems(
        Update,
        (
            (fell, regrow).chain().in_set(PlaySet::Act),
            fall.in_set(PlaySet::Tick),
        ),
    );
}

/// Take the plant `id` names out of scatter and stand its prop in its place,
/// to fall along `toward`. `None` when the index has no prop for it.
pub fn promote(
    commands: &mut Commands,
    (index, settings, hidden): (&ScatterIndex, Option<&ScatterSettings>, &mut ScatterHidden),
    root: Option<Entity>,
    id: ScatterId,
    toward: Vec3,
) -> Option<Entity> {
    let plant = index.get(id)?;
    let follow = settings.map_or(0.0, |settings| {
        settings
            .layer_of(&plant.species, &plant.stratum)
            .follow_slope
    });
    let promotion = index.promotion(id, follow)?;
    hidden.0.insert(id);
    let felled = Felled {
        id,
        upright: promotion.transform.rotation,
        toward: Vec3::new(toward.x, 0.0, toward.z)
            .try_normalize()
            .unwrap_or(Vec3::X),
        age: 0.0,
        held: false,
    };
    let mut prop = commands.spawn((promotion.building, promotion.transform, NoCollision, felled));
    if let Some(root) = root {
        prop.insert(ChildOf(root));
    }
    Some(prop.id())
}

/// Whether a plant is a tree: its solid is a trunk and not a bush's sphere.
fn is_trunk(plant: &ScatterPlant) -> bool {
    matches!(plant.collider, ScatterCollider::Cylinder { .. })
}

/// `X` fells the tree the crosshair is on, if nothing stands between.
#[allow(
    clippy::too_many_arguments,
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn fell(
    mut commands: Commands,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    ahead: Option<Res<FellAhead>>,
    index: Option<Res<ScatterIndex>>,
    hidden: Option<ResMut<ScatterHidden>>,
    settings: Option<Res<ScatterSettings>>,
    (collisions, trunks): (Res<Collisions>, Res<ScatterTrunks>),
    cameras: Query<&Transform, With<SliceCamera>>,
    players: Query<&Player>,
    worlds: Query<Entity, With<AshlarWorld>>,
    mut fellings: ResMut<Fellings>,
    mut say: Option<ResMut<Messages<Say>>>,
) {
    let (Some(index), Some(mut hidden)) = (index, hidden) else {
        return;
    };
    let keyed = keys.is_some_and(|keys| keys.just_pressed(KeyCode::KeyX))
        && players
            .iter()
            .all(|player| player.controlled && !player.flying);
    let reach = match (&ahead, keyed) {
        (Some(ahead), _) => ahead.reach,
        (None, true) => FELL_REACH,
        (None, false) => return,
    };
    let Some(eye) = cameras.iter().next() else {
        return;
    };
    let (from, forward) = (eye.translation, *eye.forward());
    // A key fells what the crosshair is on. A still fells the plant nearest
    // the point a quarter of its reach ahead, so the camera need not be
    // aimed at a trunk.
    let found = if ahead.is_some() {
        let middle = from + forward * (reach * 0.25);
        index
            .near(middle, reach * 0.25, &hidden)
            .into_iter()
            .find(|plant| is_trunk(plant))
            .map(|plant| (plant.id, 0.0))
    } else {
        index
            .ray(from, forward, reach, &hidden)
            .filter(|hit| is_trunk(hit.plant))
            .map(|hit| (hit.plant.id, hit.distance))
    };
    let Some((id, distance)) = found else {
        return;
    };
    // A wall or a fence nearer than the trunk is in the way.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a few metres narrow to the walker's f32"
    )]
    let blocked = collisions
        .0
        .cast_ray(from, forward, reach)
        .is_some_and(|hit| {
            trunks.plant(hit.owner) != Some(id) && hit.distance < distance as f32 - 0.05
        });
    if blocked && ahead.is_none() {
        return;
    }
    let species = index.get(id).map(|plant| plant.species.clone());
    let Some(entity) = promote(
        &mut commands,
        (&index, settings.as_deref(), &mut hidden),
        worlds.iter().next(),
        id,
        forward,
    ) else {
        return;
    };
    if let Some(ahead) = ahead {
        commands.entity(entity).insert(Felled {
            id,
            upright: Quat::IDENTITY,
            toward: Vec3::X,
            age: ahead.age,
            held: true,
        });
        commands.queue(move |world: &mut World| hold(world, entity));
        commands.remove_resource::<FellAhead>();
    }
    fellings.0.push(entity);
    if let (Some(say), Some(species)) = (say.as_mut(), species) {
        say.write(Say(format!("The {species} comes down.")));
    }
}

/// Give a tree felled for a still its own stance back under its held age.
fn hold(world: &mut World, entity: Entity) {
    let Some(transform) = world.get::<Transform>(entity).copied() else {
        return;
    };
    let toward = world
        .query_filtered::<&Transform, With<SliceCamera>>()
        .iter(world)
        .next()
        .map_or(Vec3::X, |eye| {
            // Across the view, so the still shows the whole of it.
            let right = *eye.right();
            Vec3::new(right.x, 0.0, right.z)
                .try_normalize()
                .unwrap_or(Vec3::X)
        });
    if let Some(mut felled) = world.get_mut::<Felled>(entity) {
        felled.upright = transform.rotation;
        felled.toward = toward;
    }
}

/// Tip each felled tree over about its foot.
pub fn fall(time: Res<Time>, mut trees: Query<(&mut Felled, &mut Transform)>) {
    for (mut felled, mut transform) in &mut trees {
        if !felled.held && felled.age < FALL_SECONDS {
            felled.age = (felled.age + time.delta_secs()).min(FALL_SECONDS);
        }
        let rotation = felled.rotation();
        if transform.rotation != rotation {
            transform.rotation = rotation;
        }
    }
}

/// `V` grows the last felled tree back: its prop goes and its id leaves
/// `ScatterHidden`, so the instance is drawn and collides again.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub fn regrow(
    mut commands: Commands,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    hidden: Option<ResMut<ScatterHidden>>,
    trees: Query<&Felled>,
    mut fellings: ResMut<Fellings>,
    mut say: Option<ResMut<Messages<Say>>>,
) {
    let Some(mut hidden) = hidden else {
        return;
    };
    if !keys.is_some_and(|keys| keys.just_pressed(KeyCode::KeyV)) {
        return;
    }
    while let Some(entity) = fellings.0.pop() {
        let Ok(felled) = trees.get(entity) else {
            continue;
        };
        hidden.0.remove(&felled.id);
        commands.entity(entity).despawn();
        if let Some(say) = say.as_mut() {
            say.write(Say("The tree stands again.".into()));
        }
        break;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_felled_tree_goes_from_upright_to_lying_the_way_it_falls() {
        let mut tree = Felled {
            id: ScatterId::new("trees", [3, 4]),
            upright: Quat::from_rotation_y(0.7),
            toward: Vec3::NEG_Z,
            age: 0.0,
            held: false,
        };
        assert!((tree.rotation() * Vec3::Y - Vec3::Y).length() < 1e-6);
        tree.age = FALL_SECONDS * 0.5;
        let half = tree.rotation() * Vec3::Y;
        // A quarter of the way down at half the time, toward -Z.
        assert!((half.angle_between(Vec3::Y) - LYING * 0.25).abs() < 1e-4);
        assert!(half.z < 0.0 && half.x.abs() < 1e-5);
        tree.age = FALL_SECONDS * 3.0;
        let down = tree.rotation() * Vec3::Y;
        assert!((down.angle_between(Vec3::Y) - LYING).abs() < 1e-4);
        assert!(down.z < -0.99);
    }

    /// The whole path: the tree ahead is promoted, its id hidden and its prop
    /// spawned where it stood; `V` despawns the prop and shows the plant.
    #[test]
    fn a_tree_is_felled_to_a_prop_and_grown_back_to_an_instance() {
        use ashlar_bevy::{
            ashlar::{
                glam::DVec3,
                scatter::{
                    ScatterCollider, ScatterFile, ScatterFileLayer, ScatterFileStratum,
                    ScatterInstance,
                },
            },
            prelude::AshlarBuilding,
        };

        let file = ScatterFile {
            coords: [0, 0],
            chunk_size: 64.0,
            strata: vec![ScatterFileStratum {
                id: "trees".into(),
                footprint: 0.5,
            }],
            layers: vec![ScatterFileLayer {
                stratum: 0,
                id: "oak".into(),
                species: "oak".into(),
                scale_range: [1.0, 1.5],
                points: vec![ScatterInstance {
                    position: [0.25, 0.0, -6.25],
                    yaw: 1.0,
                    scale: 1.25,
                    ..ScatterInstance::default()
                }],
            }],
        };
        let id = file.id(0, 0).expect("the oak");
        let trunk = ScatterCollider::Cylinder {
            base: DVec3::ZERO,
            radius: 0.3,
            height: 4.0,
        };
        let mut index = ScatterIndex::default();
        index.plant(&file, &[("oak".to_owned(), trunk)].into());
        index.set_prop("oak", Handle::default(), Handle::default());

        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<Collisions>()
            .init_resource::<ScatterTrunks>()
            .init_resource::<ScatterHidden>()
            .insert_resource(index)
            .add_plugins(ahead(Some(FALL_SECONDS)));
        app.world_mut()
            .spawn((SliceCamera, Transform::from_xyz(0.25, 1.6, 0.0)));
        app.update();
        app.update();

        assert!(app.world().resource::<ScatterHidden>().0.contains(&id));
        assert!(!app.world().contains_resource::<FellAhead>());
        let mut trees = app
            .world_mut()
            .query::<(Entity, &Felled, &Transform, &AshlarBuilding, &NoCollision)>();
        let (entity, felled, transform, ..) = trees.single(app.world()).expect("one prop");
        assert_eq!(felled.id, id);
        assert!((transform.translation - Vec3::new(0.25, 0.0, -6.25)).length() < 1e-3);
        assert!((transform.scale - Vec3::splat(1.25)).length() < 1e-6);
        // Held at the end of its fall, across the view.
        let up = transform.rotation * Vec3::Y;
        assert!((up.angle_between(Vec3::Y) - LYING).abs() < 1e-3, "{up}");
        assert!(up.x > 0.9);
        // The index still knows the plant, so it can come back.
        assert!(app.world().resource::<ScatterIndex>().get(id).is_some());

        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyV);
        app.update();
        assert!(app.world().resource::<ScatterHidden>().0.is_empty());
        assert!(app.world().get_entity(entity).is_err());
        assert_eq!(app.world().resource::<Fellings>().0.len(), 0);
    }
}
