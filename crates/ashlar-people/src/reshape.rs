//! Sliders that grow and shrink a body about its bones: [`SliderRule::Reshape`].
//!
//! A character of its own has the shapes its maker gave it, and those are seldom a longer
//! leg or a broader shoulder. Its skeleton is what every such character has, so a body is
//! reshaped there: each piece of it is scaled about its bone where the body rests, what
//! hangs from the piece is carried, and every vertex follows the bones it is skinned to
//! by its weights. Skin, hair and clothes are skinned to the same bones, so they all
//! follow, and the skeleton comes out with the new lengths.

use glam::{Mat3, Vec3};

use crate::{
    pack::{BoneRole, BoneTemplate, SliderDef, SliderRule},
    spec::CharacterSpec,
};

/// The least a piece is scaled to along any of its axes, however far sliders shrink it.
const LEAST: f32 = 0.1;

/// Where the points of one piece of the body go: `to + linear * (point - from)`.
#[derive(Clone, Copy)]
struct Piece {
    from: Vec3,
    to: Vec3,
    linear: Mat3,
}

impl Piece {
    /// A piece left where it is.
    const SAME: Self = Self {
        from: Vec3::ZERO,
        to: Vec3::ZERO,
        linear: Mat3::IDENTITY,
    };

    fn at(&self, point: Vec3) -> Vec3 {
        self.to + self.linear * (point - self.from)
    }
}

/// What reshaping did to a body beside moving its vertices.
pub(crate) struct Reshape {
    /// What the surroundings of each vertex were stretched by: the linear part of its
    /// bones' pieces, by its weights. A shape's delta at the vertex is stretched with it.
    linear: Vec<Mat3>,
    /// For each bone, how far its head and its tail are from where the pack's landmarks
    /// put them on the reshaped vertices. A landmark follows the vertex nearest the
    /// joint, which a wider limb carries off the joint.
    fixes: Vec<(Vec3, Vec3)>,
}

impl Reshape {
    /// The delta of a shape at `vertex`, on the reshaped body.
    pub(crate) fn delta(&self, vertex: u32, delta: Vec3) -> Vec3 {
        self.linear
            .get(vertex as usize)
            .map_or(delta, |linear| *linear * delta)
    }

    /// The normal a source drew at `vertex`, on the reshaped body.
    pub(crate) fn normal(&self, vertex: u32, normal: Vec3) -> Vec3 {
        self.linear
            .get(vertex as usize)
            .and_then(|linear| {
                let turned = linear.inverse().transpose() * normal;
                turned.is_finite().then(|| turned.try_normalize()).flatten()
            })
            .unwrap_or(normal)
    }

    /// How far the head and the tail of the bone at `bone` are from where the pack's
    /// landmarks put them, at the pack's own size.
    pub(crate) fn fix(&self, bone: usize) -> (Vec3, Vec3) {
        self.fixes.get(bone).copied().unwrap_or_default()
    }
}

/// Whether a bone of `role` is a piece of the body of its own: a part of the trunk or of
/// a limb, which is not scaled with the bone it hangs from. A finger, a toe, a jaw or a
/// twist bone is part of the piece it hangs from.
fn is_piece(role: Option<&BoneRole>) -> bool {
    matches!(
        role,
        Some(
            BoneRole::Pelvis
                | BoneRole::Spine(_)
                | BoneRole::Neck(_)
                | BoneRole::Head
                | BoneRole::ClavicleLeft
                | BoneRole::ClavicleRight
                | BoneRole::UpperArmLeft
                | BoneRole::UpperArmRight
                | BoneRole::LowerArmLeft
                | BoneRole::LowerArmRight
                | BoneRole::HandLeft
                | BoneRole::HandRight
                | BoneRole::ThighLeft
                | BoneRole::ThighRight
                | BoneRole::CalfLeft
                | BoneRole::CalfRight
                | BoneRole::FootLeft
                | BoneRole::FootRight
        )
    )
}

/// What scales a piece by `growth`, added to its length, its width and its depth as
/// shares of them, about a bone that runs from `head` toward `tail`.
///
/// Its length is along the bone. Its width is across the bone toward the character's
/// side, and for a bone that itself runs sideways, a collar bone or an arm held out, it
/// is up and down. Its depth is across the bone the other way.
fn stretch(head: Vec3, tail: Vec3, growth: Vec3) -> Mat3 {
    let along = (tail - head).try_normalize().unwrap_or(Vec3::Y);
    let toward = if along.x.abs() > 0.7 {
        Vec3::Y
    } else {
        Vec3::X
    };
    let across = (toward - along * toward.dot(along))
        .try_normalize()
        .unwrap_or(Vec3::Z);
    let through = along.cross(across);
    let grown = |axis: Vec3, by: f32| {
        // No axis is scaled to nothing or turned inside out.
        let by = by.max(LEAST - 1.0);
        Mat3::from_cols(axis * axis.x, axis * axis.y, axis * axis.z) * by
    };
    Mat3::IDENTITY + grown(along, growth.x) + grown(across, growth.y) + grown(through, growth.z)
}

/// What the reshape sliders of `sliders`, as they stand in `spec`, add to the length, the
/// width and the depth of the piece about each of `bones`, and which bones are pieces of
/// their own. None when no slider reshapes.
fn grown(
    bones: &[BoneTemplate],
    sliders: &[SliderDef],
    spec: &CharacterSpec,
) -> Option<(Vec<Vec3>, Vec<bool>)> {
    let mut growth = vec![Vec3::ZERO; bones.len()];
    let mut own: Vec<bool> = bones
        .iter()
        .map(|bone| is_piece(bone.role.as_ref()))
        .collect();
    for slider in sliders {
        let SliderRule::Reshape { bones: grown } = &slider.rule else {
            continue;
        };
        let value = spec
            .sliders
            .get(slider.name.as_str())
            .copied()
            .filter(|value| value.is_finite())
            .unwrap_or(slider.default)
            .clamp(slider.min, slider.max);
        for grows in grown {
            let Some(at) = bones.iter().position(|bone| bone.name == grows.bone) else {
                continue;
            };
            own[at] = true;
            growth[at] += Vec3::new(grows.length, grows.width, grows.depth) * value;
        }
    }
    if growth
        .iter()
        .all(|growth| growth.abs().max_element() < 1e-6)
    {
        return None;
    }
    Some((growth, own))
}

/// Reshapes `positions`, the pack's vertices at its own size, as the reshape sliders of
/// `sliders` stand in `spec`: each vertex goes where the pieces of `bones` it is skinned
/// to take it, by its weights. None, and nothing moved, when no slider reshapes.
///
/// A piece is a bone and the bones under it that are no piece of their own. A bone is a
/// piece of its own when its role is of the trunk or a limb, or when any reshape slider
/// names it. A piece is scaled about its bone's head, and its head is carried by the
/// piece it hangs from.
pub(crate) fn reshape(
    bones: &[BoneTemplate],
    sliders: &[SliderDef],
    spec: &CharacterSpec,
    positions: &mut [Vec3],
    joint_indices: &[[u16; 4]],
    joint_weights: &[[f32; 4]],
) -> Option<Reshape> {
    let (growth, own) = grown(bones, sliders, spec)?;

    let rest: Vec<(Vec3, Vec3)> = bones
        .iter()
        .map(|bone| (bone.head.evaluate(positions), bone.tail.evaluate(positions)))
        .collect();
    // Where a piece's bone runs to: the piece that carries the trunk on from it, else the
    // one piece that hangs from it, else its own tail, which lies among what hangs from
    // it. A pelvis runs to the spine, not to between the legs.
    let runs_to = |at: usize| {
        let hung: Vec<usize> = (0..bones.len())
            .filter(|&child| own[child] && bones[child].parent.map(usize::from) == Some(at))
            .collect();
        let trunk = hung.iter().copied().find(|&child| {
            matches!(
                bones[child].role,
                Some(BoneRole::Spine(_) | BoneRole::Neck(_) | BoneRole::Head)
            )
        });
        match (trunk, hung.as_slice()) {
            (Some(child), _) | (None, &[child]) => rest[child].0,
            _ if bones[at].role == Some(BoneRole::Pelvis) => rest[at].0 + Vec3::Y,
            _ => rest[at].1,
        }
    };
    let mut pieces: Vec<Piece> = Vec::with_capacity(bones.len());
    let mut carried: Vec<Option<Piece>> = Vec::with_capacity(bones.len());
    for (at, bone) in bones.iter().enumerate() {
        let (head, _) = rest[at];
        let parent = bone
            .parent
            .map(usize::from)
            .filter(|parent| *parent < at)
            .map(|parent| pieces[parent]);
        pieces.push(if own[at] {
            Piece {
                from: head,
                to: parent.map_or(head, |parent| parent.at(head)),
                linear: stretch(head, runs_to(at), growth[at]),
            }
        } else {
            parent.unwrap_or(Piece::SAME)
        });
        carried.push(parent);
    }

    let mut linear = Vec::with_capacity(positions.len());
    for (vertex, position) in positions.iter_mut().enumerate() {
        let mut to = Vec3::ZERO;
        let mut stretched = Mat3::ZERO;
        let mut total = 0.0;
        if let (Some(joints), Some(weights)) =
            (joint_indices.get(vertex), joint_weights.get(vertex))
        {
            for (joint, weight) in joints.iter().zip(weights) {
                if let Some(piece) = pieces.get(usize::from(*joint)).filter(|_| *weight > 0.0) {
                    to += piece.at(*position) * *weight;
                    stretched += piece.linear * *weight;
                    total += *weight;
                }
            }
        }
        if total > 0.0 {
            *position = to / total;
            linear.push(stretched * (1.0 / total));
        } else {
            linear.push(Mat3::IDENTITY);
        }
    }

    // A bone's head is carried by the piece it hangs from, and its tail by its own.
    let fixes = bones
        .iter()
        .enumerate()
        .map(|(at, bone)| {
            let (head, tail) = rest[at];
            let head = carried[at].map_or(head, |parent| parent.at(head));
            let tail = pieces[at].at(tail);
            (
                head - bone.head.evaluate(positions),
                tail - bone.tail.evaluate(positions),
            )
        })
        .collect();
    Some(Reshape { linear, fixes })
}
