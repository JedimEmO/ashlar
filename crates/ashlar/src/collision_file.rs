//! The collision of a baked building, alone, as a small file of its own.
//!
//! Physics, on a server as on a client, needs a building's level-zero convex
//! proxies and nothing else, but the `.ashlar` file carries a recipe, every
//! level's structure and a mesh table beside them, and reading it means
//! parsing and revalidating all of that. A [`CollisionFile`] is what
//! [`BakedBuilding::colliders`](crate::MeshedBuilding::colliders) answers for
//! level zero, already posed per instance, written as plain little-endian
//! arrays: identifying bytes, a version, a count, then each proxy as its
//! instance id, its element id and its hull points. Points keep their `f64`
//! width, so what is read back is bit for bit what the `.ashlar` reads to.
//!
//! The proxies of elements on a [joint](crate::Joint) move, so they are not
//! among those. Each joint that carries a proxy follows them as a
//! [`CollisionJoint`]: its placement, its id, its frame in building space,
//! its kind, where it starts, and its proxies at position zero, where a door
//! is shut. [`CollisionJoint::colliders_at`] puts them where the joint stands.
//! A server that ignores joints and reads only [`CollisionFile::colliders`]
//! sees every door open.
//!
//! The file sits beside its building and is named by [`path_for`].
use glam::{DQuat, DVec3};

use crate::{Axis, BakedBuilding, ConvexSolid, InstanceCollider, JointKind, Pose};

/// The twelve bytes every collision file starts with, shaped as the baked
/// building's identifier is.
pub const IDENTIFIER: [u8; 12] = [
    0xAB, b'A', b'S', b'H', b'C', b'O', b'L', b'L', 0x0D, 0x0A, 0x1A, 0x0A,
];

/// The format version this crate writes and the only one it reads. Version 2
/// adds the joints after the static proxies.
pub const VERSION: u32 = 2;

/// Why a collision file could not be made or read.
#[derive(Debug, thiserror::Error)]
pub enum CollisionFileError {
    /// The baked building has no level zero to take proxies from.
    #[error("the baked building has no levels")]
    NoLevels,
    /// The bytes do not start with [`IDENTIFIER`].
    #[error("not a collision file")]
    Identifier,
    /// A version this crate does not read.
    #[error("collision file version {0}; this crate reads version {VERSION}")]
    Version(u32),
    /// A length points past the end of the file, or an id is not UTF-8.
    #[error("collision file is damaged at {0}")]
    Damaged(&'static str),
}

/// A building's level-zero collision proxies, posed in building space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CollisionFile {
    /// The static proxies, in the order
    /// [`MeshedBuilding::colliders`](crate::MeshedBuilding::colliders) gives
    /// them.
    pub colliders: Vec<InstanceCollider>,
    /// The joints that carry a proxy, in instance order and then the part's
    /// joint order.
    pub joints: Vec<CollisionJoint>,
}

/// One joint of one placement, with the proxies that move with it.
#[derive(Clone, Debug, PartialEq)]
pub struct CollisionJoint {
    /// The placement it belongs to.
    pub instance: String,
    /// The part joint's id.
    pub id: String,
    /// Pivot and axes in building space: the placement's pose then the joint's
    /// frame.
    pub frame: Pose,
    /// What the joint allows, its axis and its limits.
    pub kind: JointKind,
    /// Where a spawned building puts it, radians or metres.
    pub initial: f64,
    /// The proxies of its elements at position zero, in building space.
    pub colliders: Vec<InstanceCollider>,
}

impl CollisionJoint {
    /// The building-space motion that takes a proxy from position zero to
    /// `position`: `frame ∘ motion(position) ∘ frame⁻¹`.
    pub fn motion_at(&self, position: f64) -> Pose {
        self.frame
            .compose(self.kind.motion(position))
            .compose(self.frame.inverse())
    }

    /// The joint's proxies where it stands at `position`, in building space.
    #[must_use]
    pub fn colliders_at(&self, position: f64) -> Vec<InstanceCollider> {
        let motion = self.motion_at(position);
        self.colliders
            .iter()
            .map(|collider| InstanceCollider {
                solid: collider.solid.placed(motion),
                ..collider.clone()
            })
            .collect()
    }
}

/// The collision file that belongs to a baked building's path: `.ashlar`
/// becomes `.collision`, and a path without that extension gains it.
#[must_use]
pub fn path_for(building: &str) -> String {
    let stem = building.strip_suffix(".ashlar").unwrap_or(building);
    format!("{stem}.collision")
}

impl CollisionFile {
    /// The collision of a baked building's level zero.
    ///
    /// # Errors
    ///
    /// [`CollisionFileError::NoLevels`] when the building has none.
    pub fn from_baked(baked: &BakedBuilding) -> Result<Self, CollisionFileError> {
        let level = baked.level(0).ok_or(CollisionFileError::NoLevels)?;
        let mut joints = Vec::new();
        for instance in &level.building.recipe().instances {
            let (Some(part), Some(proxies)) = (
                level.building.part(&instance.part),
                level.part_colliders.get(&instance.part),
            ) else {
                continue;
            };
            for joint in &part.joints {
                let on_joint = |id: &str| {
                    part.elements.iter().any(|element| {
                        element.id == id && element.joint.as_ref() == Some(&joint.id)
                    })
                };
                let colliders: Vec<InstanceCollider> = proxies
                    .iter()
                    .filter(|proxy| on_joint(&proxy.id))
                    .map(|proxy| InstanceCollider {
                        instance: instance.id.clone(),
                        element: proxy.id.clone(),
                        solid: proxy.solid.placed(instance.pose),
                    })
                    .collect();
                if !colliders.is_empty() {
                    joints.push(CollisionJoint {
                        instance: instance.id.clone(),
                        id: joint.id.clone(),
                        frame: instance.pose.compose(joint.frame),
                        kind: joint.kind,
                        initial: joint.initial,
                        colliders,
                    });
                }
            }
        }
        Ok(Self {
            colliders: level.colliders(),
            joints,
        })
    }

    /// The file's bytes.
    #[must_use]
    pub fn write(&self) -> Vec<u8> {
        let points: usize = self.colliders.iter().map(|c| c.solid.vertices.len()).sum();
        let mut bytes = Vec::with_capacity(20 + self.colliders.len() * 16 + points * 24);
        bytes.extend_from_slice(&IDENTIFIER);
        bytes.extend_from_slice(&VERSION.to_le_bytes());
        put_len(&mut bytes, self.colliders.len());
        for collider in &self.colliders {
            put_text(&mut bytes, &collider.instance);
            put_proxy(&mut bytes, collider);
        }
        put_len(&mut bytes, self.joints.len());
        for joint in &self.joints {
            put_text(&mut bytes, &joint.instance);
            put_text(&mut bytes, &joint.id);
            let rotation = joint.frame.rotation.to_array();
            for value in joint
                .frame
                .translation
                .to_array()
                .into_iter()
                .chain(rotation)
            {
                put_f64(&mut bytes, value);
            }
            let (tag, axis, a, b) = match joint.kind {
                JointKind::Hinge { axis, limits } => (0, axis, limits[0], limits[1]),
                JointKind::Slider { axis, range } => (1, axis, range[0], range[1]),
                JointKind::Rotor { axis, speed } => (2, axis, speed, 0.0),
                JointKind::Swing { max_angle, flex } => {
                    (3, Axis::X, max_angle, if flex { 1.0 } else { 0.0 })
                }
            };
            bytes.extend_from_slice(&u32::to_le_bytes(tag));
            put_len(&mut bytes, axis.index());
            for value in [a, b, joint.initial] {
                put_f64(&mut bytes, value);
            }
            put_len(&mut bytes, joint.colliders.len());
            for collider in &joint.colliders {
                put_proxy(&mut bytes, collider);
            }
        }
        bytes
    }

    /// Read a file [`write`](Self::write) produced.
    ///
    /// # Errors
    ///
    /// The identifier, the version, or a length the bytes cannot account for.
    pub fn read(bytes: &[u8]) -> Result<Self, CollisionFileError> {
        let mut cursor = Cursor { bytes, at: 0 };
        if cursor.take(IDENTIFIER.len(), "identifier")? != IDENTIFIER {
            return Err(CollisionFileError::Identifier);
        }
        let version = cursor.u32("version")?;
        if version != VERSION {
            return Err(CollisionFileError::Version(version));
        }
        let count = cursor.u32("count")? as usize;
        // Each proxy is at least three lengths, so a count past that is a lie
        // and must not size an allocation.
        if count > cursor.rest() / 12 {
            return Err(CollisionFileError::Damaged("count"));
        }
        let mut colliders = Vec::with_capacity(count);
        for _ in 0..count {
            let instance = cursor.text("instance")?;
            colliders.push(cursor.proxy(instance)?);
        }
        let count = cursor.u32("joint count")? as usize;
        // Each joint is at least three lengths, two tags and ten numbers.
        if count > cursor.rest() / 100 {
            return Err(CollisionFileError::Damaged("joint count"));
        }
        let mut joints = Vec::with_capacity(count);
        for _ in 0..count {
            let instance = cursor.text("joint instance")?;
            let id = cursor.text("joint id")?;
            let mut frame = [0.0; 7];
            for value in &mut frame {
                *value = cursor.f64("joint frame")?;
            }
            let frame = Pose {
                translation: DVec3::new(frame[0], frame[1], frame[2]),
                rotation: DQuat::from_xyzw(frame[3], frame[4], frame[5], frame[6]),
            };
            let tag = cursor.u32("joint kind")?;
            let axis = match cursor.u32("joint axis")? {
                0 => Axis::X,
                1 => Axis::Y,
                2 => Axis::Z,
                _ => return Err(CollisionFileError::Damaged("joint axis")),
            };
            let (a, b) = (cursor.f64("joint kind")?, cursor.f64("joint kind")?);
            let kind = match tag {
                0 => JointKind::Hinge {
                    axis,
                    limits: [a, b],
                },
                1 => JointKind::Slider {
                    axis,
                    range: [a, b],
                },
                2 => JointKind::Rotor { axis, speed: a },
                3 => JointKind::Swing {
                    max_angle: a,
                    flex: b != 0.0,
                },
                _ => return Err(CollisionFileError::Damaged("joint kind")),
            };
            let initial = cursor.f64("joint initial")?;
            let n = cursor.u32("joint proxy count")? as usize;
            if n > cursor.rest() / 8 {
                return Err(CollisionFileError::Damaged("joint proxy count"));
            }
            let mut proxies = Vec::with_capacity(n);
            for _ in 0..n {
                proxies.push(cursor.proxy(instance.clone())?);
            }
            joints.push(CollisionJoint {
                instance,
                id,
                frame,
                kind,
                initial,
                colliders: proxies,
            });
        }
        Ok(Self { colliders, joints })
    }

    /// The bare solids, which is all physics asks.
    #[must_use]
    pub fn into_solids(self) -> Vec<ConvexSolid> {
        self.colliders.into_iter().map(|c| c.solid).collect()
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "a building has far fewer than 2^32 proxies, points or id bytes"
)]
fn put_len(bytes: &mut Vec<u8>, len: usize) {
    bytes.extend_from_slice(&(len as u32).to_le_bytes());
}

fn put_text(bytes: &mut Vec<u8>, text: &str) {
    put_len(bytes, text.len());
    bytes.extend_from_slice(text.as_bytes());
}

fn put_f64(bytes: &mut Vec<u8>, value: f64) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

/// A proxy's element id and hull points; its instance is written, or known,
/// by the caller.
fn put_proxy(bytes: &mut Vec<u8>, collider: &InstanceCollider) {
    put_text(bytes, &collider.element);
    put_len(bytes, collider.solid.vertices.len());
    for point in &collider.solid.vertices {
        for axis in point.to_array() {
            put_f64(bytes, axis);
        }
    }
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn rest(&self) -> usize {
        self.bytes.len() - self.at
    }

    fn take(&mut self, n: usize, what: &'static str) -> Result<&'a [u8], CollisionFileError> {
        let end = self
            .at
            .checked_add(n)
            .filter(|&end| end <= self.bytes.len())
            .ok_or(CollisionFileError::Damaged(what))?;
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }

    fn u32(&mut self, what: &'static str) -> Result<u32, CollisionFileError> {
        let raw = self.take(4, what)?;
        Ok(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]))
    }

    fn f64(&mut self, what: &'static str) -> Result<f64, CollisionFileError> {
        let raw = self.take(8, what)?;
        let mut eight = [0; 8];
        eight.copy_from_slice(raw);
        Ok(f64::from_le_bytes(eight))
    }

    fn text(&mut self, what: &'static str) -> Result<String, CollisionFileError> {
        let n = self.u32(what)? as usize;
        let raw = self.take(n, what)?;
        String::from_utf8(raw.to_vec()).map_err(|_| CollisionFileError::Damaged(what))
    }

    /// What [`put_proxy`] wrote, for a proxy of placement `instance`.
    fn proxy(&mut self, instance: String) -> Result<InstanceCollider, CollisionFileError> {
        let element = self.text("element")?;
        let n = self.u32("point count")? as usize;
        if n > self.rest() / 24 {
            return Err(CollisionFileError::Damaged("point count"));
        }
        let mut vertices = Vec::with_capacity(n);
        for _ in 0..n {
            vertices.push(DVec3::new(
                self.f64("point")?,
                self.f64("point")?,
                self.f64("point")?,
            ));
        }
        Ok(InstanceCollider {
            instance,
            element,
            solid: ConvexSolid { vertices },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> CollisionFile {
        CollisionFile {
            colliders: vec![
                InstanceCollider {
                    instance: "wall-a".into(),
                    element: "body".into(),
                    solid: ConvexSolid::from_bounds(
                        DVec3::new(-1.5, 0.0, 0.25),
                        DVec3::new(2.0, 3.0, 0.75),
                    ),
                },
                InstanceCollider {
                    instance: "roof".into(),
                    element: "slab".into(),
                    solid: ConvexSolid {
                        vertices: vec![DVec3::new(0.1, 1.0 / 3.0, -7.0e-9); 4],
                    },
                },
            ],
            joints: vec![
                CollisionJoint {
                    instance: "gate".into(),
                    id: "leaf".into(),
                    frame: Pose::at([1.0, 0.0, 0.5]).rotated(DQuat::from_rotation_y(0.3)),
                    kind: JointKind::Hinge {
                        axis: Axis::Y,
                        limits: [-1.6, 0.0],
                    },
                    initial: -1.25,
                    colliders: vec![InstanceCollider {
                        instance: "gate".into(),
                        element: "leaf_west".into(),
                        solid: ConvexSolid::from_bounds(
                            DVec3::new(1.0, 0.0, 0.45),
                            DVec3::new(2.0, 2.0, 0.55),
                        ),
                    }],
                },
                CollisionJoint {
                    instance: "yard".into(),
                    id: "slide".into(),
                    frame: Pose::default(),
                    kind: JointKind::Slider {
                        axis: Axis::Z,
                        range: [0.0, 2.3],
                    },
                    initial: 0.0,
                    colliders: Vec::new(),
                },
                CollisionJoint {
                    instance: "mill".into(),
                    id: "sails".into(),
                    frame: Pose::at([0.0, 5.6, 0.0]),
                    kind: JointKind::Rotor {
                        axis: Axis::X,
                        speed: -0.9,
                    },
                    initial: 0.5,
                    colliders: Vec::new(),
                },
                CollisionJoint {
                    instance: "flag".into(),
                    id: "banner".into(),
                    frame: Pose::default(),
                    kind: JointKind::Swing {
                        max_angle: 0.15,
                        flex: true,
                    },
                    initial: 0.0,
                    colliders: Vec::new(),
                },
            ],
        }
    }

    #[test]
    fn a_joint_puts_its_proxies_where_it_stands() {
        let file = sample();
        let joint = &file.joints[0];
        let shut = joint.colliders_at(0.0);
        assert!(
            shut[0]
                .solid
                .vertices
                .iter()
                .zip(&joint.colliders[0].solid.vertices)
                .all(|(a, b)| a.abs_diff_eq(*b, 1e-12)),
            "position zero is the proxy as written"
        );
        // A quarter turn about the pivot's Y keeps every point's distance from
        // the hinge line and moves the far edge.
        let pivot = joint.frame.translation;
        let turned = joint.colliders_at(-std::f64::consts::FRAC_PI_2);
        for (before, after) in joint.colliders[0]
            .solid
            .vertices
            .iter()
            .zip(&turned[0].solid.vertices)
        {
            let radius = |p: DVec3| (p - pivot).with_y(0.0).length();
            assert!((radius(*before) - radius(*after)).abs() < 1e-9);
            assert!((before.y - after.y).abs() < 1e-12);
        }
        let far = joint.colliders[0]
            .solid
            .vertices
            .iter()
            .zip(&turned[0].solid.vertices);
        assert!(far.map(|(a, b)| a.distance(*b)).fold(0.0, f64::max) > 1.0);
    }

    #[test]
    fn a_file_reads_back_as_written() {
        let file = sample();
        assert_eq!(CollisionFile::read(&file.write()).expect("reads"), file);
        let empty = CollisionFile::default();
        assert_eq!(CollisionFile::read(&empty.write()).expect("reads"), empty);
    }

    #[test]
    fn a_damaged_file_is_refused() {
        let bytes = sample().write();
        for cut in [0, 5, 14, 30, bytes.len() - 1] {
            assert!(CollisionFile::read(&bytes[..cut]).is_err(), "cut at {cut}");
        }
        let mut wrong = bytes.clone();
        wrong[0] = 0;
        assert!(matches!(
            CollisionFile::read(&wrong),
            Err(CollisionFileError::Identifier)
        ));
        let mut future = bytes.clone();
        future[12] = 9;
        assert!(matches!(
            CollisionFile::read(&future),
            Err(CollisionFileError::Version(9))
        ));
        let mut huge = bytes;
        huge[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(CollisionFile::read(&huge).is_err());
    }

    #[test]
    fn the_path_follows_the_building() {
        assert_eq!(
            path_for("settlements/a/b.ashlar"),
            "settlements/a/b.collision"
        );
        assert_eq!(path_for("odd"), "odd.collision");
    }
}
