//! Keeping only the levels of a building that can be seen out of the draw
//! loop.
//!
//! [`spawn_buildings`](crate::baked) puts every level of a building in the
//! world at once, each piece with its own [`VisibilityRange`], so a level
//! 300 m away is still visibility-checked, range-checked, change-scanned and
//! extracted every frame to be drawn as nothing. A root wearing
//! [`AshlarLevelHold`] has the pieces of a level it cannot reach from any
//! active camera taken out with [`Disabled`] and put back as a camera comes
//! within reach, with a margin so a camera standing on a band's edge does not
//! switch it every frame. The crossfade stays the piece's own range: a level
//! is brought back before its fade-in starts and kept until its fade-out has
//! ended.
//!
//! It is opt-in because a game that streams pieces finer than a building (the
//! city's cells, say) takes its own pieces out of play, and two systems
//! writing `Disabled` on the same pieces would undo each other.

use std::collections::BTreeMap;

use bevy::{
    camera::{Camera, Camera3d, visibility::VisibilityRange},
    ecs::entity_disabling::Disabled,
    prelude::*,
};

use crate::baked::{AshlarImpostor, AshlarPiece, AshlarSpawned};

/// Put on an [`AshlarBuilding`](crate::baked::AshlarBuilding) root to hold
/// only the levels its cameras can reach.
///
/// Measured in the root's frame from each active 3D camera to the bounds of a
/// level's pieces' origins, which is what a [`VisibilityRange`] with
/// `use_aabb: false` measures to.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct AshlarLevelHold {
    /// How far outside its band a level comes back into play, metres: ahead
    /// of its fade-in, so the first frame of the fade has the pieces.
    pub early: f32,
    /// How far outside its band a level in play stays, metres. At least
    /// `early`, or a level would be brought back and dropped on one spot.
    pub late: f32,
}

impl Default for AshlarLevelHold {
    fn default() -> Self {
        Self {
            early: 8.0,
            late: 16.0,
        }
    }
}

/// How finely a hold tells pieces' band ends apart, metres.
///
/// A piece a coarser level carries on unchanged keeps its first level but its
/// band ends later, and a group is in play to its farthest member's end, so
/// carried pieces would hold the finest level's pieces in play out to their
/// own, far longer, reach. Bucketing the end keeps a group within this much
/// of any member's end.
const END_STEP: f32 = 32.0;

/// One level's pieces (one bucket of band ends) of one building.
struct Held {
    /// The bounds of the pieces' origins in the root's frame.
    low: Vec3,
    high: Vec3,
    /// The nearest start and the farthest end of the members' bands.
    near: f32,
    far: f32,
    members: Vec<Entity>,
    enabled: bool,
}

/// What a root with [`AshlarLevelHold`] has filed of its pieces.
#[derive(Component)]
pub(crate) struct LevelHolds(Vec<Held>);

/// Whether pieces whose origins lie in `low..=high` (the root's frame) and
/// whose bands run `near..far` could be in band seen from `eye`, with the
/// hold's margin by whether they are in play now.
#[must_use]
pub fn in_reach(
    bounds: (Vec3, Vec3),
    band: (f32, f32),
    eye: Vec3,
    enabled: bool,
    hold: AshlarLevelHold,
) -> bool {
    let (low, high) = bounds;
    let slack = if enabled { hold.late } else { hold.early };
    let nearest = eye.clamp(low, high).distance(eye);
    let farthest = (eye - low).abs().max((eye - high).abs()).length();
    farthest + slack >= band.0 && nearest - slack < band.1
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "band ends in steps of tens of metres"
)]
fn bucket(end: f32) -> i32 {
    // The last level draws to any distance, `f32::MAX`.
    if end < f32::MAX / 2.0 {
        (end / END_STEP).floor() as i32
    } else {
        i32::MAX
    }
}

type Pieces<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static AshlarPiece>,
        Option<&'static AshlarImpostor>,
        &'static Transform,
        Option<&'static Visibility>,
        Option<&'static VisibilityRange>,
    ),
    Allow<Disabled>,
>;

/// The joint and shard entities under a root, with their pieces.
type Nodes<'w, 's> = Query<
    'w,
    's,
    (&'static Transform, &'static Children),
    (With<crate::joints::AshlarNode>, Allow<Disabled>),
>;

/// Files a root's pieces and impostors by level and band end, and the pieces
/// of its joint and shard entities at the node's own translation, which is
/// where their bands are measured to. A child with no range draws at every
/// distance and is never held.
fn file(children: &Children, pieces: &Pieces, nodes: &Nodes) -> Vec<Held> {
    let mut by_key: BTreeMap<(usize, i32), Held> = BTreeMap::new();
    let walked = children.iter().flat_map(|child| {
        let under = nodes.get(child).ok();
        std::iter::once((child, None)).chain(under.into_iter().flat_map(|(transform, pieces)| {
            pieces
                .iter()
                .map(move |piece| (piece, Some(transform.translation)))
        }))
    });
    for (child, node) in walked {
        let Ok((piece, impostor, transform, _, Some(range))) = pieces.get(child) else {
            continue;
        };
        let Some(level) = piece.map(|p| p.level).or_else(|| impostor.map(|i| i.level)) else {
            continue;
        };
        let at = node.unwrap_or(transform.translation);
        let (near, far) = (range.start_margin.start, range.end_margin.end);
        let held = by_key.entry((level, bucket(far))).or_insert_with(|| Held {
            low: at,
            high: at,
            near,
            far,
            members: Vec::new(),
            enabled: true,
        });
        held.low = held.low.min(at);
        held.high = held.high.max(at);
        held.near = held.near.min(near);
        held.far = held.far.max(far);
        held.members.push(child);
    }
    by_key.into_values().collect()
}

fn settle(
    commands: &mut Commands,
    groups: &mut [Held],
    eyes: &[Vec3],
    hold: AshlarLevelHold,
    pieces: &Pieces,
) {
    for group in groups {
        let wanted = eyes.iter().any(|&eye| {
            in_reach(
                (group.low, group.high),
                (group.near, group.far),
                eye,
                group.enabled,
                hold,
            )
        });
        if wanted == group.enabled {
            continue;
        }
        group.enabled = wanted;
        for &member in &group.members {
            if wanted {
                // While disabled no propagation reached the piece, so what it
                // had is stale; inserting both marks them changed.
                if let Ok((_, _, transform, visibility, _)) = pieces.get(member) {
                    let mut piece = commands.entity(member);
                    piece.try_remove::<Disabled>().try_insert(*transform);
                    if let Some(visibility) = visibility {
                        piece.try_insert(*visibility);
                    }
                }
            } else {
                commands.entity(member).try_insert(Disabled);
            }
        }
    }
}

/// Takes the levels of each held building out of play and brings them back.
pub(crate) fn hold_levels(
    mut commands: Commands,
    cameras: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut roots: Query<
        (
            Entity,
            &GlobalTransform,
            &AshlarLevelHold,
            Option<&mut LevelHolds>,
            Option<&Children>,
        ),
        With<AshlarSpawned>,
    >,
    pieces: Pieces,
    nodes: Nodes,
) {
    let eyes: Vec<Vec3> = cameras
        .iter()
        .filter(|(camera, _)| camera.is_active)
        .map(|(_, transform)| transform.translation())
        .collect();
    if eyes.is_empty() {
        return;
    }
    for (root, transform, hold, holds, children) in &mut roots {
        let to_local = transform.affine().inverse();
        let local: Vec<Vec3> = eyes
            .iter()
            .map(|&eye| to_local.transform_point3(eye))
            .collect();
        if let Some(mut holds) = holds {
            settle(&mut commands, &mut holds.0, &local, *hold, &pieces);
        } else if let Some(children) = children {
            let mut held = file(children, &pieces, &nodes);
            settle(&mut commands, &mut held, &local, *hold, &pieces);
            commands.entity(root).insert(LevelHolds(held));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOLD: AshlarLevelHold = AshlarLevelHold {
        early: 8.0,
        late: 16.0,
    };

    fn bounds() -> (Vec3, Vec3) {
        (Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0))
    }

    #[test]
    fn a_level_comes_back_a_little_before_its_band_and_stays_a_little_after() {
        // A band from 100 m to 300 m.
        let band = (100.0, 300.0);
        let eye = |d: f32| Vec3::new(-d, 0.0, 0.0);
        // The farthest origin is ten metres past the nearest; a group comes
        // back once any of its pieces is within the early margin of the start.
        assert!(!in_reach(bounds(), band, eye(75.0), false, HOLD));
        assert!(in_reach(bounds(), band, eye(85.0), false, HOLD));
        // Past the end, a level in play stays for the late margin.
        assert!(in_reach(bounds(), band, eye(310.0), true, HOLD));
        assert!(!in_reach(bounds(), band, eye(330.0), true, HOLD));
        // One not in play does not come back there.
        assert!(!in_reach(bounds(), band, eye(310.0), false, HOLD));
    }

    #[test]
    fn a_camera_on_an_edge_is_not_switched_by_a_step() {
        let band = (0.0, 100.0);
        let eye = |d: f32| Vec3::new(-d, 0.0, 0.0);
        // In play at 105 m, out of play at 105 m: both stand.
        assert!(in_reach(bounds(), band, eye(105.0), true, HOLD));
        assert!(!in_reach(bounds(), band, eye(115.0), false, HOLD));
    }
}
