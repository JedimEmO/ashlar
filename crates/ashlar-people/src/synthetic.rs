//! Deterministic procedural humanoid canonical pack (`synthetic-v1`).
//!
//! Provides a clean, anatomically proportioned, articulated humanoid quad cage
//! with all 24 [`BodyRegion`] tags, 6 phenotype identity morphs, 8 ARKit-named
//! facial expression morphs, a 21-bone `GameStandard` skeleton, 17 landmark-
//! anchored sockets, and 12 body capsule colliders.
//!
//! This enables offline testing, CI verification, and immediate Milestone 1
//! Bevy 0.20 / glTF iteration before running `ashlar-people-packer` on upstream
//! CC0 `MakeHuman` `hm08` + Apache-2.0 ANNY assets.

use std::{collections::BTreeMap, f32::consts::TAU};

use glam::{Quat, Vec2, Vec3};

use crate::{
    hero_rig::infer_bone_role,
    mask::{BodyRegion, RegionDef},
    pack::{
        BodyPack, BoneTemplate, CanonicalMesh, ColliderTemplate, FrameRule, HeadSwapSpec,
        HeightPolicy, LandmarkRule, MorphCategory, MorphTargetDef, SocketId, SocketTemplate,
        populate_standard_landmarks,
    },
};

/// Canonical bone indices for the synthetic `GameStandard` skeleton.
pub mod bones {
    /// Pelvis / root bone.
    pub const HIPS: u16 = 0;
    /// Lower spine (lumbar).
    pub const SPINE_01: u16 = 1;
    /// Mid spine (thoracic).
    pub const SPINE_02: u16 = 2;
    /// Upper chest.
    pub const CHEST: u16 = 3;
    /// Neck.
    pub const NECK: u16 = 4;
    /// Head.
    pub const HEAD: u16 = 5;
    /// Jaw.
    pub const JAW: u16 = 6;
    /// Left clavicle.
    pub const CLAVICLE_L: u16 = 7;
    /// Left upper arm.
    pub const UPPERARM_L: u16 = 8;
    /// Left forearm.
    pub const FOREARM_L: u16 = 9;
    /// Left hand.
    pub const HAND_L: u16 = 10;
    /// Right clavicle.
    pub const CLAVICLE_R: u16 = 11;
    /// Right upper arm.
    pub const UPPERARM_R: u16 = 12;
    /// Right forearm.
    pub const FOREARM_R: u16 = 13;
    /// Right hand.
    pub const HAND_R: u16 = 14;
    /// Left thigh.
    pub const THIGH_L: u16 = 15;
    /// Left shin.
    pub const SHIN_L: u16 = 16;
    /// Left foot.
    pub const FOOT_L: u16 = 17;
    /// Right thigh.
    pub const THIGH_R: u16 = 18;
    /// Right shin.
    pub const SHIN_R: u16 = 19;
    /// Right foot.
    pub const FOOT_R: u16 = 20;
}

struct RingSpec {
    center: Vec3,
    axis_x: Vec3,
    axis_z: Vec3,
    rx: f32,
    rz: f32,
    v_coord: f32,
    region_front: BodyRegion,
    region_back: BodyRegion,
    joints: [u16; 4],
    weights: [f32; 4],
}

struct MeshBuilder {
    positions: Vec<Vec3>,
    uvs: Vec<Vec2>,
    uv_pool: Vec<Vec2>,
    face_uvs: Vec<[u32; 4]>,
    quads: Vec<[u32; 4]>,
    face_regions: Vec<BodyRegion>,
    joint_indices: Vec<[u16; 4]>,
    joint_weights: Vec<[f32; 4]>,
}

impl MeshBuilder {
    fn new() -> Self {
        Self {
            positions: Vec::new(),
            uvs: Vec::new(),
            uv_pool: Vec::new(),
            face_uvs: Vec::new(),
            quads: Vec::new(),
            face_regions: Vec::new(),
            joint_indices: Vec::new(),
            joint_weights: Vec::new(),
        }
    }

    /// Add a closed lofted tube of elliptical rings and return the vertex index
    /// ranges `(ring_start, ring_len)` for each ring.
    fn add_loft(
        &mut self,
        rings: &[RingSpec],
        radial_segs: usize,
        cap_bottom: bool,
        cap_top: bool,
        u_offset: f32,
        u_span: f32,
    ) -> Vec<(u32, u32)> {
        let mut ring_ranges = Vec::with_capacity(rings.len());
        let mut uv_ring_starts = Vec::with_capacity(rings.len());
        for ring in rings {
            let start = self.positions.len() as u32;
            let uv_start = self.uv_pool.len() as u32;
            for i in 0..radial_segs {
                let frac = (i as f32) / (radial_segs as f32);
                let theta = frac * TAU;
                let (s, c) = theta.sin_cos();
                let mut pos =
                    ring.center + ring.axis_x * (s * ring.rx) + ring.axis_z * (c * ring.rz);
                if ring.region_front == BodyRegion::Face && c > 0.72 {
                    let nose_band = ((ring.center.y - 1.61).abs() / 0.032).min(1.0);
                    let nose_bump = (1.0 - nose_band * nose_band) * ((c - 0.72) / 0.28).powi(2);
                    pos += ring.axis_z * (nose_bump * 0.022);
                }
                let uv = Vec2::new(u_offset + frac * u_span, ring.v_coord);
                self.positions.push(pos);
                self.uvs.push(uv);
                self.uv_pool.push(uv);
                self.joint_indices.push(ring.joints);
                self.joint_weights.push(ring.weights);
            }
            // Extra seam UV column at frac = 1.0 so the closing quad never wraps across the atlas.
            self.uv_pool
                .push(Vec2::new(u_offset + u_span, ring.v_coord));
            ring_ranges.push((start, radial_segs as u32));
            uv_ring_starts.push(uv_start);
        }

        for r in 0..(rings.len().saturating_sub(1)) {
            let (s0, seg_count) = ring_ranges[r];
            let (s1, _) = ring_ranges[r + 1];
            let u0 = uv_ring_starts[r];
            let u1 = uv_ring_starts[r + 1];
            let reg_front = rings[r].region_front;
            let reg_back = rings[r].region_back;
            for i in 0..seg_count {
                let next = (i + 1) % seg_count;
                let v0 = s0 + i;
                let v1 = s0 + next;
                let v2 = s1 + next;
                let v3 = s1 + i;
                let uv_next = i + 1; // hits the dedicated `frac = 1.0` seam column when i == seg_count - 1
                let mid_theta = ((i as f32 + 0.5) / (seg_count as f32)) * TAU;
                let region = if reg_front == BodyRegion::Face && mid_theta.sin().abs() > 0.88 {
                    BodyRegion::Ears
                } else if mid_theta.cos() >= 0.0 {
                    reg_front
                } else {
                    reg_back
                };
                self.quads.push([v0, v1, v2, v3]);
                self.face_uvs
                    .push([u0 + i, u0 + uv_next, u1 + uv_next, u1 + i]);
                self.face_regions.push(region);
            }
        }

        if cap_bottom && !rings.is_empty() {
            let first = &rings[0];
            let center_idx = self.positions.len() as u32;
            let center_uv_idx = self.uv_pool.len() as u32;
            let cap_uv = Vec2::new(u_offset + u_span * 0.5, first.v_coord);
            self.positions.push(first.center);
            self.uvs.push(cap_uv);
            self.uv_pool.push(cap_uv);
            self.joint_indices.push(first.joints);
            self.joint_weights.push(first.weights);
            let (s0, n) = ring_ranges[0];
            let u0 = uv_ring_starts[0];
            for i in 0..n {
                let next = (i + 1) % n;
                self.quads.push([center_idx, s0 + next, s0 + i, s0 + i]);
                self.face_uvs
                    .push([center_uv_idx, u0 + i + 1, u0 + i, u0 + i]);
                self.face_regions.push(first.region_front);
            }
        }

        if cap_top && !rings.is_empty() {
            let last = &rings[rings.len() - 1];
            let center_idx = self.positions.len() as u32;
            let center_uv_idx = self.uv_pool.len() as u32;
            let cap_uv = Vec2::new(u_offset + u_span * 0.5, last.v_coord);
            self.positions.push(last.center);
            self.uvs.push(cap_uv);
            self.uv_pool.push(cap_uv);
            self.joint_indices.push(last.joints);
            self.joint_weights.push(last.weights);
            let (s_last, n) = ring_ranges[rings.len() - 1];
            let u_last = uv_ring_starts[rings.len() - 1];
            for i in 0..n {
                let next = (i + 1) % n;
                self.quads
                    .push([center_idx, s_last + i, s_last + next, s_last + next]);
                self.face_uvs
                    .push([center_uv_idx, u_last + i, u_last + i + 1, u_last + i + 1]);
                self.face_regions.push(last.region_front);
            }
        }

        ring_ranges
    }
}

fn ring_vertices(range: (u32, u32)) -> Vec<u32> {
    (range.0..(range.0 + range.1)).collect()
}

/// Build the deterministic synthetic humanoid [`BodyPack`] (`~1.75m` neutral adult).
#[allow(clippy::too_many_lines)]
pub fn build_synthetic_pack() -> BodyPack {
    let mut b = MeshBuilder::new();

    // ------------------------------------------------------------------------
    // 1. Torso + Neck + Head (vertical loft from pelvis y=0.84 to crown y=1.75)
    // ------------------------------------------------------------------------
    let torso_rings = vec![
        RingSpec {
            center: Vec3::new(0.0, 0.84, 0.0),
            axis_x: Vec3::X,
            axis_z: Vec3::Z,
            rx: 0.145,
            rz: 0.105,
            v_coord: 0.48,
            region_front: BodyRegion::Pelvis,
            region_back: BodyRegion::Pelvis,
            joints: [bones::HIPS, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
        },
        RingSpec {
            center: Vec3::new(0.0, 0.93, 0.0),
            axis_x: Vec3::X,
            axis_z: Vec3::Z,
            rx: 0.165,
            rz: 0.115,
            v_coord: 0.53,
            region_front: BodyRegion::Pelvis,
            region_back: BodyRegion::Pelvis,
            joints: [bones::HIPS, bones::SPINE_01, 0, 0],
            weights: [0.8, 0.2, 0.0, 0.0],
        },
        RingSpec {
            center: Vec3::new(0.0, 1.04, 0.005),
            axis_x: Vec3::X,
            axis_z: Vec3::Z,
            rx: 0.142,
            rz: 0.104,
            v_coord: 0.60,
            region_front: BodyRegion::Abdomen,
            region_back: BodyRegion::LowerBack,
            joints: [bones::SPINE_01, bones::HIPS, 0, 0],
            weights: [0.75, 0.25, 0.0, 0.0],
        },
        RingSpec {
            center: Vec3::new(0.0, 1.15, 0.008),
            axis_x: Vec3::X,
            axis_z: Vec3::Z,
            rx: 0.155,
            rz: 0.114,
            v_coord: 0.66,
            region_front: BodyRegion::Abdomen,
            region_back: BodyRegion::LowerBack,
            joints: [bones::SPINE_02, bones::SPINE_01, 0, 0],
            weights: [0.7, 0.3, 0.0, 0.0],
        },
        RingSpec {
            center: Vec3::new(0.0, 1.28, 0.010),
            axis_x: Vec3::X,
            axis_z: Vec3::Z,
            rx: 0.180,
            rz: 0.125,
            v_coord: 0.73,
            region_front: BodyRegion::Chest,
            region_back: BodyRegion::UpperBack,
            joints: [bones::CHEST, bones::SPINE_02, 0, 0],
            weights: [0.75, 0.25, 0.0, 0.0],
        },
        RingSpec {
            center: Vec3::new(0.0, 1.39, 0.002),
            axis_x: Vec3::X,
            axis_z: Vec3::Z,
            rx: 0.185,
            rz: 0.105,
            v_coord: 0.79,
            region_front: BodyRegion::Chest,
            region_back: BodyRegion::UpperBack,
            joints: [bones::CHEST, bones::NECK, 0, 0],
            weights: [0.85, 0.15, 0.0, 0.0],
        },
        RingSpec {
            center: Vec3::new(0.0, 1.44, -0.002),
            axis_x: Vec3::X,
            axis_z: Vec3::Z,
            rx: 0.068,
            rz: 0.066,
            v_coord: 0.82,
            region_front: BodyRegion::Neck,
            region_back: BodyRegion::Neck,
            joints: [bones::NECK, bones::CHEST, 0, 0],
            weights: [0.75, 0.25, 0.0, 0.0],
        },
        RingSpec {
            center: Vec3::new(0.0, 1.51, 0.002),
            axis_x: Vec3::X,
            axis_z: Vec3::Z,
            rx: 0.060,
            rz: 0.062,
            v_coord: 0.86,
            region_front: BodyRegion::Neck,
            region_back: BodyRegion::Neck,
            joints: [bones::NECK, bones::HEAD, 0, 0],
            weights: [0.5, 0.5, 0.0, 0.0],
        },
        // Chin / Jaw ring
        RingSpec {
            center: Vec3::new(0.0, 1.545, 0.014),
            axis_x: Vec3::X,
            axis_z: Vec3::Z,
            rx: 0.066,
            rz: 0.082,
            v_coord: 0.885,
            region_front: BodyRegion::Face,
            region_back: BodyRegion::Scalp,
            joints: [bones::HEAD, bones::JAW, 0, 0],
            weights: [0.65, 0.35, 0.0, 0.0],
        },
        // Mouth / Cheek ring
        RingSpec {
            center: Vec3::new(0.0, 1.59, 0.012),
            axis_x: Vec3::X,
            axis_z: Vec3::Z,
            rx: 0.078,
            rz: 0.095,
            v_coord: 0.91,
            region_front: BodyRegion::Face,
            region_back: BodyRegion::Scalp,
            joints: [bones::HEAD, bones::JAW, 0, 0],
            weights: [0.85, 0.15, 0.0, 0.0],
        },
        // Nose / Eye ring
        RingSpec {
            center: Vec3::new(0.0, 1.635, 0.008),
            axis_x: Vec3::X,
            axis_z: Vec3::Z,
            rx: 0.082,
            rz: 0.100,
            v_coord: 0.935,
            region_front: BodyRegion::Face,
            region_back: BodyRegion::Scalp,
            joints: [bones::HEAD, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
        },
        // Forehead / Brow ring
        RingSpec {
            center: Vec3::new(0.0, 1.685, 0.003),
            axis_x: Vec3::X,
            axis_z: Vec3::Z,
            rx: 0.079,
            rz: 0.098,
            v_coord: 0.96,
            region_front: BodyRegion::Face,
            region_back: BodyRegion::Scalp,
            joints: [bones::HEAD, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
        },
        // Upper cranium / Scalp
        RingSpec {
            center: Vec3::new(0.0, 1.73, -0.003),
            axis_x: Vec3::X,
            axis_z: Vec3::Z,
            rx: 0.055,
            rz: 0.068,
            v_coord: 0.985,
            region_front: BodyRegion::Scalp,
            region_back: BodyRegion::Scalp,
            joints: [bones::HEAD, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
        },
        // Crown cap ring
        RingSpec {
            center: Vec3::new(0.0, 1.75, -0.004),
            axis_x: Vec3::X,
            axis_z: Vec3::Z,
            rx: 0.012,
            rz: 0.014,
            v_coord: 1.0,
            region_front: BodyRegion::Scalp,
            region_back: BodyRegion::Scalp,
            joints: [bones::HEAD, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
        },
    ];
    let torso_ranges = b.add_loft(&torso_rings, 20, true, true, 0.0, 0.5);

    // ------------------------------------------------------------------------
    // 2. Left & Right Arms (A-pose, angled ~35 deg downward from shoulder)
    // ------------------------------------------------------------------------
    let build_arm = |b: &mut MeshBuilder, side: f32| -> Vec<(u32, u32)> {
        let (j_clav, j_up, j_fore, j_hand) = if side > 0.0 {
            (
                bones::CLAVICLE_L,
                bones::UPPERARM_L,
                bones::FOREARM_L,
                bones::HAND_L,
            )
        } else {
            (
                bones::CLAVICLE_R,
                bones::UPPERARM_R,
                bones::FOREARM_R,
                bones::HAND_R,
            )
        };
        let (r_sh, r_up, r_fo, r_wr, r_ha) = if side > 0.0 {
            (
                BodyRegion::ShoulderL,
                BodyRegion::UpperArmL,
                BodyRegion::ForearmL,
                BodyRegion::WristL,
                BodyRegion::HandL,
            )
        } else {
            (
                BodyRegion::ShoulderR,
                BodyRegion::UpperArmR,
                BodyRegion::ForearmR,
                BodyRegion::WristR,
                BodyRegion::HandR,
            )
        };

        let shoulder = Vec3::new(side * 0.195, 1.38, -0.005);
        let dir = Vec3::new(side * 0.62, -0.785, 0.02).normalize();
        // Right-handed cross-section axes: `axis_x × dir = +axis_z` gives outward
        // CCW normals on both left (+X) and right (-X) arms.
        let axis_z = Vec3::Z;
        let axis_x = dir.cross(axis_z).normalize();

        let pts: &[(f32, f32, f32, BodyRegion, [u16; 4], [f32; 4])] = &[
            (
                0.00,
                0.064,
                0.060,
                r_sh,
                [j_clav, j_up, bones::CHEST, 0],
                [0.4, 0.4, 0.2, 0.0],
            ),
            (
                0.07,
                0.058,
                0.056,
                r_up,
                [j_up, j_clav, 0, 0],
                [0.85, 0.15, 0.0, 0.0],
            ),
            (
                0.18,
                0.052,
                0.050,
                r_up,
                [j_up, 0, 0, 0],
                [1.0, 0.0, 0.0, 0.0],
            ),
            (
                0.28,
                0.046,
                0.045,
                r_up,
                [j_up, j_fore, 0, 0],
                [0.55, 0.45, 0.0, 0.0],
            ),
            (
                0.39,
                0.043,
                0.041,
                r_fo,
                [j_fore, 0, 0, 0],
                [1.0, 0.0, 0.0, 0.0],
            ),
            (
                0.51,
                0.032,
                0.028,
                r_wr,
                [j_fore, j_hand, 0, 0],
                [0.5, 0.5, 0.0, 0.0],
            ),
            (
                0.58,
                0.040,
                0.022,
                r_ha,
                [j_hand, 0, 0, 0],
                [1.0, 0.0, 0.0, 0.0],
            ),
            (
                0.67,
                0.034,
                0.015,
                r_ha,
                [j_hand, 0, 0, 0],
                [1.0, 0.0, 0.0, 0.0],
            ),
        ];

        let rings: Vec<RingSpec> = pts
            .iter()
            .enumerate()
            .map(|(i, &(dist, rx, rz, reg, j, w))| RingSpec {
                center: shoulder + dir * dist,
                axis_x,
                axis_z,
                rx,
                rz,
                v_coord: (i as f32) / ((pts.len() - 1) as f32),
                region_front: reg,
                region_back: reg,
                joints: j,
                weights: w,
            })
            .collect();
        let u_off = if side > 0.0 { 0.50 } else { 0.62 };
        b.add_loft(&rings, 12, true, true, u_off, 0.12)
    };
    let arm_l = build_arm(&mut b, 1.0);
    let arm_r = build_arm(&mut b, -1.0);

    // ------------------------------------------------------------------------
    // 3. Left & Right Legs (hip y=0.88 down to foot y=0.0)
    // ------------------------------------------------------------------------
    let build_leg = |b: &mut MeshBuilder, side: f32| -> Vec<(u32, u32)> {
        let (joint_thigh, joint_shin, joint_foot) = if side > 0.0 {
            (bones::THIGH_L, bones::SHIN_L, bones::FOOT_L)
        } else {
            (bones::THIGH_R, bones::SHIN_R, bones::FOOT_R)
        };
        let (reg_thigh, reg_shin) = if side > 0.0 {
            (BodyRegion::ThighL, BodyRegion::ShinL)
        } else {
            (BodyRegion::ThighR, BodyRegion::ShinR)
        };
        let x = side * 0.095;
        let rings = vec![
            RingSpec {
                center: Vec3::new(x, 0.00, 0.055),
                axis_x: Vec3::X,
                axis_z: Vec3::Z,
                rx: 0.048,
                rz: 0.115,
                v_coord: 0.0,
                region_front: BodyRegion::Feet,
                region_back: BodyRegion::Feet,
                joints: [joint_foot, 0, 0, 0],
                weights: [1.0, 0.0, 0.0, 0.0],
            },
            RingSpec {
                center: Vec3::new(x, 0.065, 0.025),
                axis_x: Vec3::X,
                axis_z: Vec3::Z,
                rx: 0.044,
                rz: 0.068,
                v_coord: 0.08,
                region_front: BodyRegion::Feet,
                region_back: BodyRegion::Feet,
                joints: [joint_foot, joint_shin, 0, 0],
                weights: [0.65, 0.35, 0.0, 0.0],
            },
            RingSpec {
                center: Vec3::new(x, 0.14, 0.0),
                axis_x: Vec3::X,
                axis_z: Vec3::Z,
                rx: 0.042,
                rz: 0.046,
                v_coord: 0.18,
                region_front: reg_shin,
                region_back: reg_shin,
                joints: [joint_shin, 0, 0, 0],
                weights: [1.0, 0.0, 0.0, 0.0],
            },
            RingSpec {
                center: Vec3::new(x, 0.32, -0.004),
                axis_x: Vec3::X,
                axis_z: Vec3::Z,
                rx: 0.058,
                rz: 0.062,
                v_coord: 0.40,
                region_front: reg_shin,
                region_back: reg_shin,
                joints: [joint_shin, 0, 0, 0],
                weights: [1.0, 0.0, 0.0, 0.0],
            },
            RingSpec {
                center: Vec3::new(x, 0.47, 0.005),
                axis_x: Vec3::X,
                axis_z: Vec3::Z,
                rx: 0.058,
                rz: 0.060,
                v_coord: 0.56,
                region_front: reg_shin,
                region_back: reg_shin,
                joints: [joint_thigh, joint_shin, 0, 0],
                weights: [0.5, 0.5, 0.0, 0.0],
            },
            RingSpec {
                center: Vec3::new(x, 0.67, 0.004),
                axis_x: Vec3::X,
                axis_z: Vec3::Z,
                rx: 0.078,
                rz: 0.082,
                v_coord: 0.78,
                region_front: reg_thigh,
                region_back: reg_thigh,
                joints: [joint_thigh, 0, 0, 0],
                weights: [1.0, 0.0, 0.0, 0.0],
            },
            RingSpec {
                center: Vec3::new(x, 0.88, 0.0),
                axis_x: Vec3::X,
                axis_z: Vec3::Z,
                rx: 0.086,
                rz: 0.088,
                v_coord: 1.0,
                region_front: reg_thigh,
                region_back: reg_thigh,
                joints: [joint_thigh, bones::HIPS, 0, 0],
                weights: [0.65, 0.35, 0.0, 0.0],
            },
        ];
        let u_off = if side > 0.0 { 0.74 } else { 0.87 };
        b.add_loft(&rings, 14, true, true, u_off, 0.13)
    };
    let leg_l = build_leg(&mut b, 1.0);
    let leg_r = build_leg(&mut b, -1.0);

    // ------------------------------------------------------------------------
    // 4. Phenotype Identity Morphs + ARKit-Named Expression Morphs
    // ------------------------------------------------------------------------
    let n_verts = b.positions.len();
    let mut morphs = Vec::new();

    // Weight morph: radially inflates waist/belly/hips/thighs/upper-arms.
    let weight_deltas: Vec<Vec3> = b
        .positions
        .iter()
        .map(|&p| {
            let belly = (-(p.y - 1.08).powi(2) / 0.06).exp();
            let hip = (-(p.y - 0.88).powi(2) / 0.08).exp();
            let radial = Vec3::new(p.x, 0.0, p.z);
            let dir = radial.normalize_or(Vec3::ZERO);
            let fwd_belly = if p.z > 0.0 { p.z * 0.55 * belly } else { 0.0 };
            dir * (0.045 * belly + 0.032 * hip) + Vec3::new(0.0, 0.0, fwd_belly)
        })
        .collect();
    morphs.push(MorphTargetDef::from_dense(
        "phenotype.weight",
        MorphCategory::Identity,
        &weight_deltas,
        1e-4,
    ));

    // Muscle morph: broadens chest, deltoids, arms, and thighs.
    let muscle_deltas: Vec<Vec3> = b
        .positions
        .iter()
        .map(|&p| {
            let chest = (-(p.y - 1.32).powi(2) / 0.025).exp();
            let thigh = (-(p.y - 0.66).powi(2) / 0.035).exp();
            let arm_zone = if p.x.abs() > 0.19 && p.y > 0.80 && p.y < 1.44 {
                1.0
            } else {
                0.0
            };
            Vec3::new(
                p.x.signum() * (0.032 * chest + 0.015 * thigh + 0.014 * arm_zone),
                0.008 * chest,
                p.z * (0.18 * chest + 0.12 * thigh),
            )
        })
        .collect();
    morphs.push(MorphTargetDef::from_dense(
        "phenotype.muscle",
        MorphCategory::Identity,
        &muscle_deltas,
        1e-4,
    ));

    // Sex dimorphism morph (-1 masculine -> +1 feminine: narrower shoulders, softer waist, fuller hips).
    let sex_deltas: Vec<Vec3> = b
        .positions
        .iter()
        .map(|&p| {
            let shoulder = (-(p.y - 1.36).powi(2) / 0.025).exp();
            let waist = (-(p.y - 1.06).powi(2) / 0.016).exp();
            let hip = (-(p.y - 0.90).powi(2) / 0.022).exp();
            let dx = p.x.signum() * (-0.028 * shoulder - 0.018 * waist + 0.026 * hip);
            let dz = if p.z > 0.0 {
                0.012 * (-(p.y - 1.29).powi(2) / 0.008).exp() - 0.008 * waist
            } else {
                0.010 * hip
            };
            Vec3::new(dx, 0.0, dz)
        })
        .collect();
    morphs.push(MorphTargetDef::from_dense(
        "phenotype.sex",
        MorphCategory::Identity,
        &sex_deltas,
        1e-4,
    ));

    // Age morph: subtle thoracic posture stoop & softer jawline.
    let age_deltas: Vec<Vec3> = b
        .positions
        .iter()
        .map(|&p| {
            let upper = ((p.y - 1.15) / 0.60).clamp(0.0, 1.0);
            Vec3::new(0.0, -0.018 * upper * upper, 0.025 * upper * upper)
        })
        .collect();
    morphs.push(MorphTargetDef::from_dense(
        "phenotype.age",
        MorphCategory::Identity,
        &age_deltas,
        1e-4,
    ));

    // Shoulder width morph.
    let shoulder_deltas: Vec<Vec3> = b
        .positions
        .iter()
        .map(|&p| {
            let band = (-(p.y - 1.35).powi(2) / 0.045).exp();
            let arm_follow = if p.x.abs() > 0.17 && p.y > 0.72 && p.y < 1.46 {
                1.0
            } else {
                band
            };
            Vec3::new(p.x.signum() * 0.038 * arm_follow, 0.0, 0.0)
        })
        .collect();
    morphs.push(MorphTargetDef::from_dense(
        "phenotype.shoulder_width",
        MorphCategory::Identity,
        &shoulder_deltas,
        1e-4,
    ));

    // Hip width morph.
    let hip_deltas: Vec<Vec3> = b
        .positions
        .iter()
        .map(|&p| {
            let band = (-(p.y - 0.88).powi(2) / 0.04).exp();
            Vec3::new(p.x.signum() * 0.032 * band, 0.0, 0.0)
        })
        .collect();
    morphs.push(MorphTargetDef::from_dense(
        "phenotype.hip_width",
        MorphCategory::Identity,
        &hip_deltas,
        1e-4,
    ));

    // ARKit facial expression morphs (operating on front face vertices).
    let make_face_morph = |name: &str, f: &dyn Fn(Vec3) -> Vec3| -> MorphTargetDef {
        let mut dense = vec![Vec3::ZERO; n_verts];
        for (i, &p) in b.positions.iter().enumerate() {
            if p.y > 1.50 && p.z > 0.02 {
                dense[i] = f(p);
            }
        }
        MorphTargetDef::from_dense(name, MorphCategory::Expression, &dense, 1e-4)
    };

    morphs.push(make_face_morph("jawOpen", &|p| {
        let jaw = (-(p.y - 1.555).powi(2) / 0.0012).exp();
        Vec3::new(0.0, -0.026 * jaw, -0.006 * jaw)
    }));
    morphs.push(make_face_morph("mouthSmileLeft", &|p| {
        let m = (-(p.y - 1.585).powi(2) / 0.0008).exp() * ((p.x / 0.05).clamp(0.0, 1.0));
        Vec3::new(0.010 * m, 0.012 * m, -0.005 * m)
    }));
    morphs.push(make_face_morph("mouthSmileRight", &|p| {
        let m = (-(p.y - 1.585).powi(2) / 0.0008).exp() * ((-p.x / 0.05).clamp(0.0, 1.0));
        Vec3::new(-0.010 * m, 0.012 * m, -0.005 * m)
    }));
    morphs.push(make_face_morph("eyeBlinkLeft", &|p| {
        let e = (-(p.y - 1.64).powi(2) / 0.0006).exp() * ((p.x / 0.045).clamp(0.0, 1.0));
        Vec3::new(0.0, -0.008 * e, -0.004 * e)
    }));
    morphs.push(make_face_morph("eyeBlinkRight", &|p| {
        let e = (-(p.y - 1.64).powi(2) / 0.0006).exp() * ((-p.x / 0.045).clamp(0.0, 1.0));
        Vec3::new(0.0, -0.008 * e, -0.004 * e)
    }));
    morphs.push(make_face_morph("browInnerUp", &|p| {
        let br = (-(p.y - 1.68).powi(2) / 0.0009).exp() * (1.0 - (p.x.abs() / 0.06).min(1.0));
        Vec3::new(0.0, 0.012 * br, 0.004 * br)
    }));
    morphs.push(make_face_morph("browDownLeft", &|p| {
        let br = (-(p.y - 1.68).powi(2) / 0.0009).exp() * ((p.x / 0.055).clamp(0.0, 1.0));
        Vec3::new(-0.004 * br, -0.010 * br, 0.004 * br)
    }));
    morphs.push(make_face_morph("browDownRight", &|p| {
        let br = (-(p.y - 1.68).powi(2) / 0.0009).exp() * ((-p.x / 0.055).clamp(0.0, 1.0));
        Vec3::new(0.004 * br, -0.010 * br, 0.004 * br)
    }));

    // ------------------------------------------------------------------------
    // 5. Landmark-Driven Skeleton (21 canonical GameStandard bones)
    // ------------------------------------------------------------------------
    let lr = |range: (u32, u32)| LandmarkRule {
        vertices: ring_vertices(range),
        offset: Vec3::ZERO,
    };

    let bone =
        |name: &str, parent: Option<u16>, head: LandmarkRule, tail: LandmarkRule| BoneTemplate {
            name: name.into(),
            parent,
            head,
            tail,
            world_bind_rotation: Quat::IDENTITY,
            role: infer_bone_role(name),
            twist: None,
        };

    let bone_templates = vec![
        bone("hips", None, lr(torso_ranges[1]), lr(torso_ranges[2])),
        bone(
            "spine_01",
            Some(bones::HIPS),
            lr(torso_ranges[2]),
            lr(torso_ranges[3]),
        ),
        bone(
            "spine_02",
            Some(bones::SPINE_01),
            lr(torso_ranges[3]),
            lr(torso_ranges[4]),
        ),
        bone(
            "chest",
            Some(bones::SPINE_02),
            lr(torso_ranges[4]),
            lr(torso_ranges[6]),
        ),
        bone(
            "neck",
            Some(bones::CHEST),
            lr(torso_ranges[6]),
            lr(torso_ranges[7]),
        ),
        bone(
            "head",
            Some(bones::NECK),
            lr(torso_ranges[7]),
            lr(torso_ranges[13]),
        ),
        bone(
            "jaw",
            Some(bones::HEAD),
            lr(torso_ranges[8]),
            LandmarkRule {
                vertices: vec![torso_ranges[8].0],
                offset: Vec3::ZERO,
            },
        ),
        // Left arm
        bone(
            "clavicle_l",
            Some(bones::CHEST),
            lr(torso_ranges[5]),
            lr(arm_l[0]),
        ),
        bone(
            "upperarm_l",
            Some(bones::CLAVICLE_L),
            lr(arm_l[0]),
            lr(arm_l[3]),
        ),
        bone(
            "forearm_l",
            Some(bones::UPPERARM_L),
            lr(arm_l[3]),
            lr(arm_l[5]),
        ),
        bone("hand_l", Some(bones::FOREARM_L), lr(arm_l[5]), lr(arm_l[7])),
        // Right arm
        bone(
            "clavicle_r",
            Some(bones::CHEST),
            lr(torso_ranges[5]),
            lr(arm_r[0]),
        ),
        bone(
            "upperarm_r",
            Some(bones::CLAVICLE_R),
            lr(arm_r[0]),
            lr(arm_r[3]),
        ),
        bone(
            "forearm_r",
            Some(bones::UPPERARM_R),
            lr(arm_r[3]),
            lr(arm_r[5]),
        ),
        bone("hand_r", Some(bones::FOREARM_R), lr(arm_r[5]), lr(arm_r[7])),
        // Left leg
        bone("thigh_l", Some(bones::HIPS), lr(leg_l[6]), lr(leg_l[4])),
        bone("shin_l", Some(bones::THIGH_L), lr(leg_l[4]), lr(leg_l[1])),
        bone("foot_l", Some(bones::SHIN_L), lr(leg_l[1]), lr(leg_l[0])),
        // Right leg
        bone("thigh_r", Some(bones::HIPS), lr(leg_r[6]), lr(leg_r[4])),
        bone("shin_r", Some(bones::THIGH_R), lr(leg_r[4]), lr(leg_r[1])),
        bone("foot_r", Some(bones::SHIN_R), lr(leg_r[1]), lr(leg_r[0])),
    ];

    // ------------------------------------------------------------------------
    // 6. Landmark-Anchored Rigid Equipment Sockets
    //    Ring index 0 = +Z front, index N/2 = -Z back, index N/4 = +X left, index 3N/4 = -X right
    // ------------------------------------------------------------------------
    let ring_pt = |range: (u32, u32), frac_idx: u32, offset: Vec3| LandmarkRule {
        vertices: vec![range.0 + (frac_idx % range.1)],
        offset,
    };
    let sock = |id: SocketId, parent_bone: u16, origin: LandmarkRule, forward_dir: Vec3| {
        let mut forward_target = origin.clone();
        forward_target.offset += forward_dir;
        SocketTemplate::standard(
            id,
            parent_bone,
            origin,
            FrameRule {
                forward_target,
                up_hint: Vec3::Y,
            },
        )
    };

    let sockets = vec![
        sock(SocketId::HandGripR, bones::HAND_R, lr(arm_r[6]), Vec3::Z),
        sock(SocketId::HandGripL, bones::HAND_L, lr(arm_l[6]), Vec3::Z),
        sock(
            SocketId::ForearmShieldL,
            bones::FOREARM_L,
            LandmarkRule {
                vertices: ring_vertices(arm_l[4]),
                offset: Vec3::new(0.055, 0.0, 0.0),
            },
            Vec3::X,
        ),
        sock(
            SocketId::ForearmShieldR,
            bones::FOREARM_R,
            LandmarkRule {
                vertices: ring_vertices(arm_r[4]),
                offset: Vec3::new(-0.055, 0.0, 0.0),
            },
            -Vec3::X,
        ),
        sock(
            SocketId::BackPrimary,
            bones::CHEST,
            ring_pt(torso_ranges[4], 10, Vec3::new(0.0, 0.0, -0.02)),
            -Vec3::Z,
        ),
        sock(
            SocketId::BackSecondary,
            bones::CHEST,
            ring_pt(torso_ranges[4], 10, Vec3::new(0.0, 0.0, -0.045)),
            -Vec3::Z,
        ),
        sock(
            SocketId::BackPack,
            bones::CHEST,
            ring_pt(torso_ranges[4], 10, Vec3::new(0.0, -0.03, -0.03)),
            -Vec3::Z,
        ),
        sock(
            SocketId::HipLeft,
            bones::HIPS,
            ring_pt(torso_ranges[1], 5, Vec3::new(0.02, 0.0, 0.0)),
            Vec3::Z,
        ),
        sock(
            SocketId::HipRight,
            bones::HIPS,
            ring_pt(torso_ranges[1], 15, Vec3::new(-0.02, 0.0, 0.0)),
            Vec3::Z,
        ),
        sock(
            SocketId::BeltFront,
            bones::HIPS,
            ring_pt(torso_ranges[1], 0, Vec3::new(0.0, 0.0, 0.015)),
            Vec3::Z,
        ),
        sock(
            SocketId::BeltBack,
            bones::HIPS,
            ring_pt(torso_ranges[1], 10, Vec3::new(0.0, 0.0, -0.015)),
            -Vec3::Z,
        ),
        sock(
            SocketId::HeadCrown,
            bones::HEAD,
            lr(torso_ranges[12]),
            Vec3::Z,
        ),
        sock(
            SocketId::FaceVisor,
            bones::HEAD,
            ring_pt(torso_ranges[10], 0, Vec3::new(0.0, 0.0, 0.01)),
            Vec3::Z,
        ),
        sock(
            SocketId::NeckPendant,
            bones::CHEST,
            ring_pt(torso_ranges[5], 0, Vec3::new(0.0, -0.02, 0.015)),
            Vec3::Z,
        ),
        sock(
            SocketId::ShoulderL,
            bones::UPPERARM_L,
            LandmarkRule {
                vertices: ring_vertices(arm_l[0]),
                offset: Vec3::new(0.02, 0.04, 0.0),
            },
            Vec3::Z,
        ),
        sock(
            SocketId::ShoulderR,
            bones::UPPERARM_R,
            LandmarkRule {
                vertices: ring_vertices(arm_r[0]),
                offset: Vec3::new(-0.02, 0.04, 0.0),
            },
            Vec3::Z,
        ),
        sock(
            SocketId::ChestEmblem,
            bones::CHEST,
            ring_pt(torso_ranges[4], 0, Vec3::new(0.0, 0.0, 0.015)),
            Vec3::Z,
        ),
    ];

    // ------------------------------------------------------------------------
    // 7. Auto-Fitted Anatomical Capsule Colliders (for ashlar-cloth & physics)
    // ------------------------------------------------------------------------
    let colliders = vec![
        ColliderTemplate {
            name: "pelvis".into(),
            bone: bones::HIPS,
            sample_vertices: ring_vertices(torso_ranges[1]),
        },
        ColliderTemplate {
            name: "abdomen".into(),
            bone: bones::SPINE_01,
            sample_vertices: ring_vertices(torso_ranges[2]),
        },
        ColliderTemplate {
            name: "chest".into(),
            bone: bones::CHEST,
            sample_vertices: ring_vertices(torso_ranges[4]),
        },
        ColliderTemplate {
            name: "head".into(),
            bone: bones::HEAD,
            sample_vertices: ring_vertices(torso_ranges[10]),
        },
        ColliderTemplate {
            name: "upperarm_l".into(),
            bone: bones::UPPERARM_L,
            sample_vertices: ring_vertices(arm_l[2]),
        },
        ColliderTemplate {
            name: "forearm_l".into(),
            bone: bones::FOREARM_L,
            sample_vertices: ring_vertices(arm_l[4]),
        },
        ColliderTemplate {
            name: "upperarm_r".into(),
            bone: bones::UPPERARM_R,
            sample_vertices: ring_vertices(arm_r[2]),
        },
        ColliderTemplate {
            name: "forearm_r".into(),
            bone: bones::FOREARM_R,
            sample_vertices: ring_vertices(arm_r[4]),
        },
        ColliderTemplate {
            name: "thigh_l".into(),
            bone: bones::THIGH_L,
            sample_vertices: ring_vertices(leg_l[5]),
        },
        ColliderTemplate {
            name: "shin_l".into(),
            bone: bones::SHIN_L,
            sample_vertices: ring_vertices(leg_l[3]),
        },
        ColliderTemplate {
            name: "thigh_r".into(),
            bone: bones::THIGH_R,
            sample_vertices: ring_vertices(leg_r[5]),
        },
        ColliderTemplate {
            name: "shin_r".into(),
            bone: bones::SHIN_R,
            sample_vertices: ring_vertices(leg_r[3]),
        },
    ];

    let face_region_ids: Vec<u16> = b.face_regions.iter().map(|&r| u16::from(r as u8)).collect();
    let mut pack = BodyPack {
        name: "synthetic-humanoid-v3".into(),
        license: "MIT OR Apache-2.0".into(),
        mesh: CanonicalMesh {
            positions: b.positions,
            uvs: b.uvs,
            uv_pool: b.uv_pool,
            face_uvs: b.face_uvs,
            quads: b.quads,
            face_regions: b.face_regions,
            face_region_ids,
            joint_indices: b.joint_indices,
            joint_weights: b.joint_weights,
            face_materials: Vec::new(),
            normals: Vec::new(),
            colors: Vec::new(),
        },
        regions: RegionDef::standard_humanoid(),
        morphs,
        bones: bone_templates,
        sockets,
        colliders,
        eyes: None,
        aux_submeshes: Vec::new(),
        landmarks: BTreeMap::new(),
        sliders: Vec::new(),
        head_swap: Some(HeadSwapSpec {
            head_regions: vec![
                u16::from(BodyRegion::Scalp as u8),
                u16::from(BodyRegion::Face as u8),
                u16::from(BodyRegion::Ears as u8),
                u16::from(BodyRegion::Neck as u8),
            ],
            head_bone: Some(bones::HEAD),
            held_m: 0.015,
            free_m: 0.07,
        }),
        height_policy: HeightPolicy::default(),
        materials: Vec::new(),
        images: Vec::new(),
        sways: Vec::new(),
        parts: Vec::new(),
        dyes: Vec::new(),
        traits: Vec::new(),
    };
    populate_standard_landmarks(&mut pack);
    pack
}
