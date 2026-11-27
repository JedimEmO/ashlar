//! Levels of detail: a person costs what their size on screen deserves.
//!
//! A person is drawn at one of three levels, by how many pixels high they stand on the
//! screen of the camera people are seen from, [`PeopleView`]:
//!
//! - **Street**: every part as cooked, the face's shapes, the blinks and the look. A
//!   street person is some twenty draws.
//! - **Mid**: one mesh of the person, merged from the cooked pieces their outfit shows and
//!   coloured at its vertices, and the hair's cards over it. Posed every other frame, with
//!   no face.
//! - **Far**: one smaller mesh, posed every fourth frame. Past a smaller size still it
//!   casts no shadow.
//!
//! The sizes are [`PeopleLevels`], in pixels; the library turns them into metres for the
//! camera's field of view and its height in pixels, and each part of a person is given the
//! [`VisibilityRange`] of its levels. One level gives way to the next over a band, in which
//! Bevy dithers the two together. A person neither in the camera's view nor near is not
//! posed at all, and one who is not seen never is.
//!
//! The levels are a ladder from a portrait to a dot: a cook for close-ups is the rung
//! above street detail, and draws the same recipe nearer.

use bevy::{
    camera::{
        primitives::{Frustum, Sphere},
        visibility::VisibilityRange,
    },
    math::Vec3A,
    prelude::*,
};

use crate::{AnimatePeople, AshlarPerson, PersonAnimation, PersonPart, drive::DrivePeople};

/// The height of the person the sizes in [`PeopleLevels`] are of, metres.
pub const TALL: f32 = 1.7;

/// How far a level reaches past which a part of a person is never drawn, metres: the
/// last level's end.
const BEYOND: f32 = 1.0e6;

/// Where each level of a person ends, as how many pixels high a person [`TALL`] metres
/// tall stands on the screen of the [`PeopleView`] camera, and how often a person at each
/// is posed.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct PeopleLevels {
    /// Below this many pixels a person is drawn at the mid level.
    pub street: f32,
    /// Below this many, at the far level.
    pub mid: f32,
    /// Below this many, a person casts no shadow.
    pub shadows: f32,
    /// The share of a level's end, either side of it, over which it gives way to the next.
    pub margin: f32,
    /// A person at the mid level is posed every this many frames.
    pub mid_every: u32,
    /// And at the far level every this many.
    pub far_every: u32,
}

impl Default for PeopleLevels {
    /// At 800 pixels high with a field of view of 65°, street detail to about 10 m, the
    /// mid level to about 24 m and shadows to 45 m.
    fn default() -> Self {
        Self {
            street: 110.0,
            mid: 45.0,
            shadows: 24.0,
            margin: 0.12,
            mid_every: 2,
            far_every: 4,
        }
    }
}

/// On the camera people are seen from. The levels are worked out for its field of view
/// and its height in pixels, and nobody out of its view is posed. Without one, the first
/// 3D camera is taken, and without a camera at all a camera 1080 pixels high with a field
/// of view of 60°.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct PeopleView;

/// A level of detail a person is drawn at.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PersonLevel {
    /// Every part as cooked.
    #[default]
    Street,
    /// One merged mesh, and the hair's cards.
    Mid,
    /// One smaller merged mesh.
    Far,
}

/// Which levels a part of a person is drawn at, on the part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PartLevels {
    /// A part as cooked, drawn from the person's feet up to the end of level `to`, and no
    /// further than `reach` metres when it was cooked to be drawn only near.
    /// [`PersonLevel::Far`] for a person who has no merged meshes, whose parts are drawn
    /// at every distance.
    Near {
        /// The last level it is drawn at.
        to: PersonLevel,
        /// How far it is drawn at most, metres.
        reach: Option<f32>,
    },
    /// The merged mesh of the mid level.
    Mid,
    /// The merged mesh of the far level, which casts a shadow.
    Far,
    /// The same mesh past where people cast shadows.
    Faint,
}

/// The distances from the [`PeopleView`] camera the levels end at, metres, as
/// [`PeopleLevels`] gives them for the camera this frame.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct LevelDistances {
    /// Where street detail ends.
    pub street: f32,
    /// Where the mid level ends.
    pub mid: f32,
    /// Where shadows end.
    pub shadows: f32,
    /// The share of each, either side, over which one level gives way to the next.
    pub margin: f32,
}

impl LevelDistances {
    /// The distances `levels` come to for a camera of vertical field of view `fov`,
    /// radians, `height` pixels high.
    #[must_use]
    pub fn for_camera(levels: &PeopleLevels, fov: f32, height: f32) -> Self {
        // A person `TALL` metres tall at `d` metres stands `TALL * focal / d` pixels high.
        let focal = height / (2.0 * (fov * 0.5).tan());
        let at = |pixels: f32| TALL * focal / pixels.max(1.0);
        let street = at(levels.street);
        let mid = at(levels.mid).max(street * (1.0 + 2.0 * levels.margin));
        let shadows = at(levels.shadows).max(mid * (1.0 + levels.margin));
        Self {
            street,
            mid,
            shadows,
            margin: levels.margin,
        }
    }

    /// The band over which `level` gives way to the next.
    fn band(&self, level: PersonLevel) -> std::ops::Range<f32> {
        let end = match level {
            PersonLevel::Street => self.street,
            PersonLevel::Mid => self.mid,
            PersonLevel::Far => return BEYOND..BEYOND,
        };
        end * (1.0 - self.margin)..end * (1.0 + self.margin)
    }

    /// Where a part drawn at `levels` is drawn.
    #[must_use]
    pub fn range(&self, levels: PartLevels) -> VisibilityRange {
        let shadows = self.shadows..self.shadows * 1.01;
        let (start, end) = match levels {
            PartLevels::Near { to, reach } => {
                let mut end = self.band(to);
                if let Some(reach) = reach {
                    end = end.start.min(reach)..end.end.min(reach);
                }
                (0.0..0.0, end)
            }
            PartLevels::Mid => (self.band(PersonLevel::Street), self.band(PersonLevel::Mid)),
            PartLevels::Far => (self.band(PersonLevel::Mid), shadows),
            PartLevels::Faint => (shadows, BEYOND..BEYOND),
        };
        VisibilityRange {
            start_margin: start,
            end_margin: end,
            use_aabb: false,
        }
    }

    /// The level a person `distance` metres off is at, who was at `was`: they keep it
    /// until they are past the band in which it gives way to the next, so a person at its
    /// edge does not change back and forth; past it they are at the level whose distances
    /// they are in.
    #[must_use]
    pub fn level(&self, was: PersonLevel, distance: f32) -> PersonLevel {
        let street = self.band(PersonLevel::Street);
        let mid = self.band(PersonLevel::Mid);
        let holds = match was {
            PersonLevel::Street => distance < street.end,
            PersonLevel::Mid => distance >= street.start && distance < mid.end,
            PersonLevel::Far => distance >= mid.start,
        };
        if holds {
            was
        } else if distance < self.street {
            PersonLevel::Street
        } else if distance < self.mid {
            PersonLevel::Mid
        } else {
            PersonLevel::Far
        }
    }
}

impl Default for LevelDistances {
    fn default() -> Self {
        Self::for_camera(&PeopleLevels::default(), 60f32.to_radians(), 1080.0)
    }
}

/// On a person's root: whether they are posed this frame. The library sets it before it
/// poses people; a person it is false on keeps the pose they had.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Posed(pub bool);

/// Where the levels are worked out and people are given theirs, in `Update`, after the
/// drives are applied and before people are posed.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LevelPeople;

/// Works out the levels and keeps each person's parts drawn at theirs.
/// [`crate::AshlarPeoplePlugin`] adds it.
#[derive(Default)]
pub struct LevelsPlugin;

impl Plugin for LevelsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PeopleLevels>()
            .init_resource::<LevelDistances>()
            .configure_sets(
                Update,
                // After the dressing, so a part is given its range in the frame it is
                // spawned, and never in the frame a change of clothes despawns it.
                LevelPeople
                    .after(DrivePeople::Apply)
                    .after(crate::dress::swap_heads)
                    .before(AnimatePeople),
            )
            .add_systems(
                Update,
                (measure, range_parts, place_people)
                    .chain()
                    .in_set(LevelPeople),
            );
    }
}

/// The camera people are seen from: its place, its view and its distances.
fn view_of<'a>(
    marked: &'a Query<(&Camera, &Projection, &GlobalTransform, &Frustum), With<PeopleView>>,
    any: &'a Query<(&Camera, &Projection, &GlobalTransform, &Frustum), With<Camera3d>>,
) -> Option<(&'a Camera, &'a Projection, &'a GlobalTransform, &'a Frustum)> {
    marked
        .iter()
        .find(|(camera, ..)| camera.is_active)
        .or_else(|| any.iter().find(|(camera, ..)| camera.is_active))
}

/// Works out where the levels end for the camera this frame.
fn measure(
    levels: Res<PeopleLevels>,
    mut distances: ResMut<LevelDistances>,
    marked: Query<(&Camera, &Projection, &GlobalTransform, &Frustum), With<PeopleView>>,
    any: Query<(&Camera, &Projection, &GlobalTransform, &Frustum), With<Camera3d>>,
) {
    let (fov, height) = match view_of(&marked, &any) {
        Some((camera, Projection::Perspective(perspective), ..)) => (
            perspective.fov,
            camera
                .physical_viewport_size()
                .map_or(1080.0, |size| size.y as f32),
        ),
        _ => (60f32.to_radians(), 1080.0),
    };
    let now = LevelDistances::for_camera(&levels, fov, height);
    if *distances != now {
        *distances = now;
    }
}

/// Gives each part of a person the range of its levels: every part when the distances
/// change, and a new part when it is spawned.
fn range_parts(
    mut commands: Commands,
    distances: Res<LevelDistances>,
    parts: Query<(Entity, Ref<PersonPart>, Option<&VisibilityRange>)>,
) {
    let all = distances.is_changed();
    for (entity, part, had) in &parts {
        if !all && !part.is_changed() {
            continue;
        }
        let range = distances.range(part.levels);
        if had != Some(&range) {
            commands.entity(entity).try_insert(range);
        }
    }
}

/// How far a person's middle is above their feet, and how far round it they reach,
/// metres, for whether the camera sees them.
const MIDDLE: f32 = 0.9;
const REACH: f32 = 1.4;

/// Gives each person their level, and says whether they are posed this frame: one near or
/// in the camera's view is, every frame at street detail and every few further off.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
fn place_people(
    (mut frame, mut seen_last): (Local<u32>, Local<bevy::ecs::entity::EntityHashSet>),
    settings: Res<PeopleLevels>,
    distances: Res<LevelDistances>,
    marked: Query<(&Camera, &Projection, &GlobalTransform, &Frustum), With<PeopleView>>,
    any: Query<(&Camera, &Projection, &GlobalTransform, &Frustum), With<Camera3d>>,
    mut people: Query<
        (
            Entity,
            &Transform,
            Option<&mut PersonLevel>,
            Option<&mut Posed>,
        ),
        (With<AshlarPerson>, With<PersonAnimation>),
    >,
    mut commands: Commands,
) {
    *frame = frame.wrapping_add(1);
    let view = view_of(&marked, &any);
    let mut seen_now = bevy::ecs::entity::EntityHashSet::default();
    for (entity, transform, level, posed) in &mut people {
        let feet = transform.translation;
        let (now, seen) = match view {
            Some((_, _, eye, frustum)) => {
                let distance = eye.translation().distance(feet);
                let was = level.as_deref().copied().unwrap_or_default();
                let now = distances.level(was, distance);
                let middle = Sphere {
                    center: Vec3A::from(feet + Vec3::Y * MIDDLE),
                    radius: REACH,
                };
                (
                    now,
                    now == PersonLevel::Street || frustum.intersects_sphere(&middle, true),
                )
            }
            // With no camera everybody is near.
            None => (PersonLevel::Street, true),
        };
        let every = match now {
            PersonLevel::Street => 1,
            PersonLevel::Mid => settings.mid_every.max(1),
            PersonLevel::Far => settings.far_every.max(1),
        };
        let turn = (frame.wrapping_add(entity.index_u32())).is_multiple_of(every);
        // One who has just come into view is posed at once, and not drawn in the pose
        // they had when they went out of it.
        let came = !seen_last.contains(&entity);
        if seen {
            seen_now.insert(entity);
        }
        let pose = Posed(seen && (turn || came));
        match level {
            Some(mut level) => {
                level.set_if_neq(now);
            }
            None => {
                commands.entity(entity).try_insert(now);
            }
        }
        match posed {
            Some(mut posed) => {
                posed.set_if_neq(pose);
            }
            None => {
                commands.entity(entity).try_insert(pose);
            }
        }
    }
    *seen_last = seen_now;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn distances() -> LevelDistances {
        LevelDistances {
            street: 10.0,
            mid: 25.0,
            shadows: 45.0,
            margin: 0.1,
        }
    }

    #[test]
    fn a_person_changes_level_only_once_past_the_band_between_two() {
        let d = distances();
        let at = |was, distance| d.level(was, distance);
        assert_eq!(at(PersonLevel::Street, 8.0), PersonLevel::Street);
        // Inside the band from 9 to 11 m each stays as they were.
        assert_eq!(at(PersonLevel::Street, 10.5), PersonLevel::Street);
        assert_eq!(at(PersonLevel::Mid, 9.5), PersonLevel::Mid);
        // Past it they change.
        assert_eq!(at(PersonLevel::Street, 11.5), PersonLevel::Mid);
        assert_eq!(at(PersonLevel::Mid, 8.5), PersonLevel::Street);
        assert_eq!(at(PersonLevel::Mid, 26.0), PersonLevel::Mid);
        assert_eq!(at(PersonLevel::Mid, 28.0), PersonLevel::Far);
        assert_eq!(at(PersonLevel::Far, 24.0), PersonLevel::Far);
        assert_eq!(at(PersonLevel::Far, 22.0), PersonLevel::Mid);
        // A jump goes straight to where they are, into a band as well.
        assert_eq!(at(PersonLevel::Street, 100.0), PersonLevel::Far);
        assert_eq!(at(PersonLevel::Far, 2.0), PersonLevel::Street);
        assert_eq!(at(PersonLevel::Street, 24.0), PersonLevel::Mid);
        assert_eq!(at(PersonLevel::Street, 26.0), PersonLevel::Far);
    }

    #[test]
    fn each_level_fades_into_the_next_over_the_same_band() {
        let d = distances();
        let near = d.range(PartLevels::Near {
            to: PersonLevel::Street,
            reach: None,
        });
        let mid = d.range(PartLevels::Mid);
        let far = d.range(PartLevels::Far);
        let faint = d.range(PartLevels::Faint);
        assert_eq!(near.end_margin, mid.start_margin);
        assert_eq!(mid.end_margin, far.start_margin);
        assert_eq!(far.end_margin, faint.start_margin);
        assert!((near.end_margin.start - 9.0).abs() < 1e-4);
        assert!(faint.is_visible_at_all(500.0) && !far.is_visible_at_all(500.0));
        // Lashes cooked to stop at 12 m stop there, and the hair's cards go on to the
        // end of the mid level, as far as they were cooked to.
        let lashes = d.range(PartLevels::Near {
            to: PersonLevel::Street,
            reach: Some(12.0),
        });
        assert_eq!(lashes.end_margin, 9.0..11.0);
        let cards = d.range(PartLevels::Near {
            to: PersonLevel::Mid,
            reach: Some(24.0),
        });
        assert_eq!(cards.end_margin, 22.5..24.0);
        let always = d.range(PartLevels::Near {
            to: PersonLevel::Far,
            reach: None,
        });
        assert!(always.is_visible_at_all(10_000.0 - 1.0));
    }

    #[test]
    fn the_distances_are_by_size_on_screen() {
        let levels = PeopleLevels::default();
        let small = LevelDistances::for_camera(&levels, 65f32.to_radians(), 800.0);
        let large = LevelDistances::for_camera(&levels, 65f32.to_radians(), 1600.0);
        assert!((small.street - 9.7).abs() < 0.2, "{}", small.street);
        assert!((large.street / small.street - 2.0).abs() < 1e-4);
        let narrow = LevelDistances::for_camera(&levels, 30f32.to_radians(), 800.0);
        assert!(narrow.mid > small.mid * 2.0, "a long lens sees further");
    }
}
