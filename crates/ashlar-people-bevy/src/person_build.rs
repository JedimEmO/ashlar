//! The measures of a person's body that the library and their drivers go by: how tall they
//! are, where their eyes are, how wide they are, and how high a foot may step.

use ashlar_people::{BoneRole, cooked::CookedBone};
use bevy::prelude::*;

use crate::{AshlarPerson, anim, cooked::BodyAsset, dress::PersonBody};

/// The measures of a person's body, on the person's root, in metres.
///
/// [`AnimatePlugin`](crate::AnimatePlugin), and so
/// [`AshlarPeoplePlugin`](crate::AshlarPeoplePlugin), gives a spawned person the one
/// [`of_bones`](Self::of_bones) measures from their body's skeleton, unless they already
/// have one: a game that wants other numbers for somebody inserts its own. Whatever reads a
/// person's build and finds none goes by [`PERSON`](Self::PERSON).
///
/// - The head turns to a look from [`eyes`](Self::eyes), and a villager heeds others at
///   that height.
/// - The levels of detail go by [`height`](Self::height): somebody twice as tall is as
///   large on screen twice as far off. A person outside the camera's view is posed while
///   the ball of [`reach`](Self::reach) about [`middle`](Self::middle) is in it.
/// - A foot stands on ground no further than [`foot_ground`](Self::foot_ground) above or
///   below the root.
/// - Crowd steering keeps a walker as much further from others as their
///   [`half_width`](Self::half_width) is past the default's.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct PersonBuild {
    /// How tall they stand, from their feet to their crown.
    pub height: f32,
    /// How high their eyes are above their feet.
    pub eyes: f32,
    /// Half their width across the shoulders.
    pub half_width: f32,
    /// How high above their feet the middle of them is.
    pub middle: f32,
    /// How far from their middle any part of them comes in any pose.
    pub reach: f32,
    /// How far above or below their root the ground under a foot may be and still be
    /// stood on: a stair's rise and more, short of a bench's seat.
    pub foot_ground: f32,
}

impl PersonBuild {
    /// The build the library went by before it measured anybody: a person 1.7 m tall
    /// with their eyes at 1.55 m, 0.2 m half across, held in a ball of 1.4 m about a
    /// middle 0.9 m up, whose feet find ground within 0.3 m of their root.
    pub const PERSON: Self = Self {
        height: 1.7,
        eyes: 1.55,
        half_width: 0.2,
        middle: 0.9,
        reach: 1.4,
        foot_ground: 0.3,
    };

    /// Measures a body from its skeleton as it is bound, bones before the bones that hang
    /// from them.
    ///
    /// A skeleton with a pelvis, two arms and two legs is measured as a person's:
    ///
    /// - the crown is a tenth of the head joint's height above it, and the eyes are
    ///   between the eye bones or, with none, a thirty-sixth of its height above it;
    /// - the half width is a fifth more than half the span between the shoulder joints;
    /// - a foot finds ground within a third of the hips' height;
    /// - the middle is half the height, and the reach is as much of the height as
    ///   [`PERSON`](Self::PERSON)'s is of theirs.
    ///
    /// Any other skeleton is measured by the box its joints stand in: the crown a tenth
    /// higher than the highest, the eyes at its head bone, or at nine tenths of the height
    /// with none, the half width half the box's width across, the reach to the furthest
    /// joint from the middle and a tenth of the height more, and a foot finds ground within
    /// a sixth of the height. No bones, or bones out of order, are [`PERSON`](Self::PERSON).
    #[must_use]
    pub fn of_bones(bones: &[CookedBone]) -> Self {
        let mut bind: Vec<Vec3> = Vec::with_capacity(bones.len());
        let mut turned: Vec<Quat> = Vec::with_capacity(bones.len());
        for (index, bone) in bones.iter().enumerate() {
            let (at, turn) = match bone.parent.map(usize::from) {
                Some(parent) if parent < index => (bind[parent], turned[parent]),
                Some(_) => return Self::PERSON,
                None => (Vec3::ZERO, Quat::IDENTITY),
            };
            bind.push(at + turn * Vec3::from_array(bone.translation));
            turned.push((turn * Quat::from_array(bone.rotation).normalize()).normalize());
        }
        if bind.is_empty() || !bind.iter().all(|at| at.is_finite()) {
            return Self::PERSON;
        }
        match anim::Rig::from_cooked(bones) {
            Some(rig) => Self::of_rig(&rig, &bind),
            None => Self::of_box(bones, &bind),
        }
    }

    /// A humanoid's build, from its measured skeleton.
    fn of_rig(rig: &anim::Rig, bind: &[Vec3]) -> Self {
        let head = rig.head.map_or_else(
            || bind.iter().map(|at| at.y).fold(f32::NEG_INFINITY, f32::max),
            |head| bind[head].y,
        );
        let height = head * 1.1;
        let eye_bones: Vec<f32> = anim::Side::BOTH
            .iter()
            .filter_map(|side| rig.eye(*side))
            .map(|eye| bind[eye].y)
            .collect();
        let eyes = if eye_bones.is_empty() {
            head * (1.0 + 1.0 / 36.0)
        } else {
            eye_bones.iter().sum::<f32>() / eye_bones.len() as f32
        };
        let shoulders = bind[rig.arm(anim::Side::Left).upper]
            .xz()
            .distance(bind[rig.arm(anim::Side::Right).upper].xz());
        Self {
            height,
            eyes,
            half_width: shoulders * 0.5 * 1.2,
            middle: height * 0.5,
            reach: height * (Self::PERSON.reach / Self::PERSON.height),
            foot_ground: rig.hip_height() / 3.0,
        }
    }

    /// The build of a body that is not a person's, from the box its joints stand in.
    fn of_box(bones: &[CookedBone], bind: &[Vec3]) -> Self {
        let (low, high) = bind.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(low, high), at| (low.min(*at), high.max(*at)),
        );
        let height = (high.y * 1.1).max(0.05);
        let middle = height * 0.5;
        let eyes = bones
            .iter()
            .position(|bone| bone.role == Some(BoneRole::Head))
            .map_or(height * 0.9, |head| bind[head].y);
        let centre = Vec3::new(0.0, middle, 0.0);
        let furthest = bind
            .iter()
            .map(|at| at.distance(centre))
            .fold(height - middle, f32::max);
        Self {
            height,
            eyes,
            half_width: ((high.x - low.x) * 0.5).max(0.05),
            middle,
            reach: furthest + height * 0.1,
            foot_ground: height / 6.0,
        }
    }

    /// The build of somebody who may have none.
    #[must_use]
    pub fn or_person(build: Option<&Self>) -> Self {
        build.copied().unwrap_or(Self::PERSON)
    }
}

impl Default for PersonBuild {
    fn default() -> Self {
        Self::PERSON
    }
}

/// Gives each spawned person who has no [`PersonBuild`] the one their body's skeleton
/// measures.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a Bevy system's parameters are its inputs"
)]
pub(crate) fn measure_people(
    mut commands: Commands,
    bodies: Option<Res<Assets<BodyAsset>>>,
    people: Query<(Entity, &PersonBody), (With<AshlarPerson>, Without<PersonBuild>)>,
) {
    // With no cooked bodies, as in an app that poses people it spawns itself, nobody is
    // measured.
    let Some(bodies) = bodies else {
        return;
    };
    for (person, body) in &people {
        if let Some(body) = bodies.get(&body.0) {
            commands
                .entity(person)
                .try_insert(PersonBuild::of_bones(&body.bones));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A person's skeleton, its joints at a 1.75 m person's heights times `scale`, with
    /// eye bones when `eyes` says.
    fn person(scale: f32, eyes: bool) -> Vec<CookedBone> {
        let mut bones: Vec<CookedBone> = Vec::new();
        let mut at: Vec<Vec3> = Vec::new();
        let mut bone = |name: &str, role: BoneRole, parent: Option<u16>, place: [f32; 3]| {
            let place = Vec3::from_array(place) * scale;
            let from = parent.map_or(Vec3::ZERO, |parent| at[usize::from(parent)]);
            at.push(place);
            bones.push(CookedBone {
                name: name.to_owned(),
                parent,
                translation: (place - from).to_array(),
                rotation: [0.0, 0.0, 0.0, 1.0],
                relaxed: [0.0, 0.0, 0.0, 1.0],
                relaxed_offset: [0.0; 3],
                role: Some(role),
                twist: None,
            });
            u16::try_from(bones.len() - 1).expect("a few bones")
        };
        let pelvis = bone("pelvis", BoneRole::Pelvis, None, [0.0, 0.95, 0.0]);
        let chest = bone(
            "spine_03",
            BoneRole::Spine(2),
            Some(pelvis),
            [0.0, 1.3, 0.0],
        );
        let neck = bone("neck_01", BoneRole::Neck(0), Some(chest), [0.0, 1.48, 0.0]);
        let head = bone("head", BoneRole::Head, Some(neck), [0.0, 1.59, 0.0]);
        if eyes {
            bone("eye_l", BoneRole::EyeLeft, Some(head), [0.03, 1.64, 0.09]);
            bone("eye_r", BoneRole::EyeRight, Some(head), [-0.03, 1.64, 0.09]);
        }
        for (x, [upper, lower, hand]) in [
            (
                1.0,
                [
                    BoneRole::UpperArmLeft,
                    BoneRole::LowerArmLeft,
                    BoneRole::HandLeft,
                ],
            ),
            (
                -1.0,
                [
                    BoneRole::UpperArmRight,
                    BoneRole::LowerArmRight,
                    BoneRole::HandRight,
                ],
            ),
        ] {
            let a = bone("upperarm", upper, Some(chest), [0.17 * x, 1.4, 0.0]);
            let b = bone("lowerarm", lower, Some(a), [0.33 * x, 1.15, 0.0]);
            bone("hand", hand, Some(b), [0.45 * x, 0.95, 0.0]);
        }
        for (x, [thigh, calf, foot]) in [
            (
                1.0,
                [BoneRole::ThighLeft, BoneRole::CalfLeft, BoneRole::FootLeft],
            ),
            (
                -1.0,
                [
                    BoneRole::ThighRight,
                    BoneRole::CalfRight,
                    BoneRole::FootRight,
                ],
            ),
        ] {
            let a = bone("thigh", thigh, Some(pelvis), [0.1 * x, 0.93, 0.0]);
            let b = bone("calf", calf, Some(a), [0.12 * x, 0.5, 0.0]);
            bone("foot", foot, Some(b), [0.13 * x, 0.08, 0.0]);
        }
        bones
    }

    #[test]
    fn a_smaller_body_has_lower_eyes_a_shorter_reach_and_a_lower_step() {
        let tall = PersonBuild::of_bones(&person(1.0, false));
        let short = PersonBuild::of_bones(&person(0.7, false));
        // A person 1.75 m tall measures near the build the library went by before.
        assert!((tall.height - 1.75).abs() < 0.01, "{tall:?}");
        assert!((tall.eyes - 1.634).abs() < 0.01, "{tall:?}");
        assert!((tall.half_width - 0.204).abs() < 1e-3, "{tall:?}");
        assert!((tall.foot_ground - 0.31).abs() < 1e-3, "{tall:?}");
        assert!((tall.reach - 1.44).abs() < 0.01, "{tall:?}");
        let fields: [(&str, fn(&PersonBuild) -> f32); 6] = [
            ("height", |b: &PersonBuild| b.height),
            ("eyes", |b: &PersonBuild| b.eyes),
            ("half width", |b: &PersonBuild| b.half_width),
            ("middle", |b: &PersonBuild| b.middle),
            ("reach", |b: &PersonBuild| b.reach),
            ("foot ground", |b: &PersonBuild| b.foot_ground),
        ];
        for (of, measure) in fields {
            assert!(
                (measure(&short) - 0.7 * measure(&tall)).abs() < 1e-4,
                "{of}: {short:?} against {tall:?}"
            );
        }
        // Eye bones are where the eyes are.
        let seeing = PersonBuild::of_bones(&person(1.0, true));
        assert!((seeing.eyes - 1.64).abs() < 1e-5, "{seeing:?}");
    }

    #[test]
    fn a_body_that_is_not_a_person_is_measured_by_its_joints() {
        // A beast on four legs: its back 0.7 m up, its head forward at 0.9 m, its tail
        // behind, 0.3 m across.
        let joint = |name: &str, role: Option<BoneRole>, place: [f32; 3]| CookedBone {
            name: name.to_owned(),
            parent: Some(0),
            translation: (Vec3::from_array(place) - Vec3::new(0.0, 0.7, 0.0)).to_array(),
            rotation: [0.0, 0.0, 0.0, 1.0],
            relaxed: [0.0, 0.0, 0.0, 1.0],
            relaxed_offset: [0.0; 3],
            role,
            twist: None,
        };
        let mut beast = vec![CookedBone {
            parent: None,
            translation: [0.0, 0.7, 0.0],
            ..joint("body", None, [0.0, 0.7, 0.0])
        }];
        beast.push(joint("head", Some(BoneRole::Head), [0.0, 0.9, 0.6]));
        beast.push(joint("tail", Some(BoneRole::Tail(0)), [0.0, 0.6, -0.8]));
        for (x, z) in [(0.15, 0.4), (-0.15, 0.4), (0.15, -0.4), (-0.15, -0.4)] {
            beast.push(joint("paw", None, [x, 0.0, z]));
        }
        let build = PersonBuild::of_bones(&beast);
        assert!((build.height - 0.99).abs() < 1e-4, "{build:?}");
        assert!((build.eyes - 0.9).abs() < 1e-4, "at its head: {build:?}");
        assert!((build.half_width - 0.15).abs() < 1e-4, "{build:?}");
        assert!(
            build.reach >= Vec3::new(0.0, 0.6, -0.8).distance(Vec3::Y * build.middle),
            "the ball holds its tail: {build:?}"
        );
        assert!(build.foot_ground < PersonBuild::PERSON.foot_ground);
        assert_eq!(PersonBuild::of_bones(&[]), PersonBuild::PERSON);
    }

    #[test]
    fn a_spawned_person_is_measured_once_and_a_build_the_game_gave_is_kept() {
        use std::sync::Arc;

        use bevy::ecs::system::RunSystemOnce;

        let mut world = World::new();
        let mut bodies = Assets::<BodyAsset>::default();
        let body = bodies.add(BodyAsset {
            bones: person(0.7, false),
            sockets: Vec::new(),
            parts: Vec::new(),
            inverse_bindposes: Handle::default(),
            clips: Arc::default(),
            fit: 0,
            distant: Vec::new(),
            skin_base: Vec3::ONE,
            feet: None,
            eye_shapes: None,
            eyes_of_head: false,
            sways: None,
        });
        world.insert_resource(bodies);
        let spawned = || AshlarPerson {
            bone_entities: default(),
            socket_entities: default(),
            body_entity: Entity::PLACEHOLDER,
            eyelash_entity: None,
            morph_names: Vec::new(),
            shaped_parts: Vec::new(),
        };
        let measured = world.spawn((PersonBody(body.clone()), spawned())).id();
        let given = PersonBuild {
            eyes: 2.5,
            ..PersonBuild::PERSON
        };
        let kept = world
            .spawn((PersonBody(body.clone()), spawned(), given))
            .id();
        let waiting = world.spawn(PersonBody(body)).id();
        world
            .run_system_once(measure_people)
            .expect("the system runs");
        world.flush();
        let build = world.get::<PersonBuild>(measured).expect("measured");
        assert!((build.height - 0.7 * 1.75).abs() < 0.01, "{build:?}");
        assert_eq!(world.get::<PersonBuild>(kept), Some(&given));
        assert!(
            world.get::<PersonBuild>(waiting).is_none(),
            "not before they are spawned"
        );
    }
}
