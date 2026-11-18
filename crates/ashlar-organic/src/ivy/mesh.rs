//! Stems as tubes, leaves as cards, occlusion ray traced against the host,
//! and the three levels.

use std::f64::consts::PI;

use ashlar::glam::{DVec3, Vec3};
use ashlar::occlusion::{OccluderBvh, append_world_triangles, sample_dual_ao};
use ashlar::prop::{Prop, PropLevel, PropPiece};
use ashlar::{FaceSource, Pose, TriangleMesh, ValidationError, VertexData};

use super::grow::IvyStems;
use super::host::IvyHost;
use super::{IvySpec, LEAF_CLEARANCE, LEAF_STANDOFF, MAX_LEAF_WIND, STEM_GAP};
use crate::noise::hash3;
use crate::tree::{Limb, WoodMeshBuilder};

/// What each level keeps.
struct LevelRule {
    /// The deepest generation of stem drawn.
    deepest: u8,
    /// Every how many nodes a ring is kept.
    ring_step: usize,
    /// Radial sides per generation `[0, 1, 2+]`.
    sides: [u32; 3],
    /// Every how many level-0 cards one is kept.
    card_step: usize,
    /// Card scale over the level-0 card.
    card_scale: f64,
    /// Whether the card is cut 3 x 3 and bulged, or flat 2 x 2.
    fine: bool,
}

const LEVELS: [LevelRule; 3] = [
    LevelRule {
        deepest: 3,
        ring_step: 1,
        sides: [5, 4, 3],
        card_step: 1,
        card_scale: 1.0,
        fine: true,
    },
    LevelRule {
        deepest: 1,
        ring_step: 2,
        sides: [4, 4, 4],
        card_step: 2,
        card_scale: 1.3,
        fine: false,
    },
    LevelRule {
        deepest: 0,
        ring_step: 4,
        sides: [3, 3, 3],
        card_step: 4,
        card_scale: 1.6,
        fine: false,
    },
];

/// A leaf card at level 0, before a level scales it.
struct Card {
    /// Base centre, `LEAF_STANDOFF` off the host.
    base: DVec3,
    /// The host's outward normal at the node.
    normal: DVec3,
    /// The card's forward direction before it tilts out.
    forward: DVec3,
    /// Length in metres.
    length: f64,
}

impl Card {
    /// The card's vertices `(position, u, v)` at `scale`, row by row in `v`.
    fn vertices(&self, scale: f64, fine: bool) -> Vec<(DVec3, f64, f64)> {
        let (sin, cos) = 20_f64.to_radians().sin_cos();
        let f = self.forward * cos + self.normal * sin;
        let r = self.normal.cross(self.forward).normalize();
        let mut c = f.cross(r).normalize();
        if c.dot(self.normal) < 0.0 {
            c = -c;
        }
        let length = self.length * scale;
        let width = 0.8 * length;
        let grid: &[f64] = if fine { &[0.0, 0.5, 1.0] } else { &[0.0, 1.0] };
        let mut out = Vec::with_capacity(grid.len() * grid.len());
        for &v in grid {
            for &u in grid {
                let bulge = 0.06 * length * (PI * v).sin()
                    + 0.08 * (1.0 - (2.0 * u - 1.0).powi(2)) * width / 2.0;
                let p = self.base + f * (v * length) + r * ((u - 0.5) * width) + c * bulge;
                out.push((p, u, v));
            }
        }
        out
    }

    /// The card's shading normal, the same at every vertex.
    fn shading_normal(&self) -> DVec3 {
        let (sin, cos) = 20_f64.to_radians().sin_cos();
        let f = self.forward * cos + self.normal * sin;
        let r = self.normal.cross(self.forward).normalize();
        let mut c = f.cross(r).normalize();
        if c.dot(self.normal) < 0.0 {
            c = -c;
        }
        (self.normal * 0.6 + c * 0.4).normalize()
    }

    /// Whether every vertex at `scale` keeps out of the keep-outs, clear of
    /// the host, and in front of it. A card on an underside that points at
    /// the wall it hangs from would otherwise pass through the wall and be
    /// measured clear from inside it.
    fn fits(&self, host: &IvyHost, scale: f64, fine: bool) -> bool {
        self.vertices(scale, fine).iter().all(|&(p, _, _)| {
            !host.kept_out(p, 0.0) && host.clearance_outside(p, 0.05) >= LEAF_CLEARANCE
        })
    }
}

/// Every card the spec places, in stem and node order, that fits at level 0.
fn place_cards(spec: &IvySpec, host: &IvyHost, stems: &IvyStems) -> Vec<Card> {
    let mut cards = Vec::new();
    let chance = spec.leaf_density * super::IVY_STEP;
    for (stem_index, stem) in stems.stems.iter().enumerate() {
        for (node_index, node) in stem.nodes.iter().enumerate() {
            if node.on_edge || node.along < 0.3 {
                continue;
            }
            let h = |salt: i64| {
                #[expect(clippy::cast_possible_wrap, reason = "an index into a hash")]
                hash3(stem_index as i64, node_index as i64, salt, spec.seed)
            };
            if h(11) >= chance {
                continue;
            }
            let n = node.normal;
            let up = {
                let t = DVec3::Y - n * n.dot(DVec3::Y);
                if t.length_squared() > 1e-6 {
                    t.normalize()
                } else {
                    node.direction
                }
            };
            let angle = (h(12) - 0.5) * 2.4;
            let forward = up * angle.cos() + n.cross(up) * angle.sin();
            let card = Card {
                base: node.surface + n * LEAF_STANDOFF,
                normal: n,
                forward,
                length: spec.leaf_size * (0.85 + 0.3 * h(13)),
            };
            if card.fits(host, 1.0, true) {
                cards.push(card);
            }
        }
    }
    cards
}

/// The leaf mesh of one level: the cards it keeps, scaled and re-checked.
#[expect(
    clippy::cast_possible_truncation,
    reason = "vertex counts and f32 streams"
)]
fn leaf_mesh(cards: &[Card], host: &IvyHost, rule: &LevelRule) -> TriangleMesh {
    let mut mesh = TriangleMesh::default();
    let mut wind = Vec::new();
    let mut curvature = Vec::new();
    let side = if rule.fine { 3 } else { 2 };
    for card in cards.iter().step_by(rule.card_step) {
        // Level 0's cards were checked as they were placed.
        if rule.card_step > 1 && !card.fits(host, rule.card_scale, rule.fine) {
            continue;
        }
        let base = mesh.positions.len() as u32;
        let normal = card.shading_normal();
        for (p, u, v) in card.vertices(rule.card_scale, rule.fine) {
            mesh.positions.push(p);
            mesh.normals.push(normal);
            mesh.uvs.push([u, v]);
            wind.push((0.06 + 0.06 * v as f32).min(MAX_LEAF_WIND));
            curvature.push(0.10_f32);
        }
        // Row `j` is `v`, column `i` is `u`; `(i, j) -> (i, j + 1) -> (i + 1, j)`
        // winds toward the card's outward normal.
        for j in 0..side - 1 {
            for i in 0..side - 1 {
                let at = |i: u32, j: u32| base + j * side + i;
                mesh.indices
                    .extend_from_slice(&[at(i, j), at(i, j + 1), at(i + 1, j)]);
                mesh.indices
                    .extend_from_slice(&[at(i + 1, j), at(i, j + 1), at(i + 1, j + 1)]);
                mesh.sources.push(FaceSource::BODY);
                mesh.sources.push(FaceSource::BODY);
            }
        }
    }
    mesh.attributes
        .insert("ashlar:wind_weight".into(), VertexData::F32(wind));
    mesh.attributes
        .insert("ashlar:curvature".into(), VertexData::F32(curvature));
    mesh
}

/// The stem mesh of one level: a tube per stem it keeps, through the nodes it
/// keeps. A coarse level skips up to `ring_step - 1` nodes at a time, but
/// never one where the surface turns, so its chord does not cut a corner or a
/// column, and never a run whose chord would pass into a keep-out.
#[expect(clippy::cast_precision_loss, reason = "a few nodes")]
fn stem_mesh(stems: &IvyStems, host: &IvyHost, rule: &LevelRule) -> TriangleMesh {
    let mut wood = WoodMeshBuilder::new();
    for stem in &stems.stems {
        if stem.generation > rule.deepest || stem.nodes.len() < 2 {
            continue;
        }
        let nodes = &stem.nodes;
        let last = nodes.len() - 1;
        let turns = |k: usize| {
            let flat = |a: usize, b: usize| nodes[a].normal.dot(nodes[b].normal) > 0.9999;
            nodes[k].on_edge || (k > 0 && !flat(k - 1, k)) || (k < last && !flat(k, k + 1))
        };
        let clear = |i: usize, j: usize| {
            (i + 1..j).all(|m| {
                let t = (m - i) as f64 / (j - i) as f64;
                let p = nodes[i].centre.lerp(nodes[j].centre, t);
                !host.kept_out(p, nodes[m].radius + STEM_GAP)
            })
        };
        let mut kept = vec![0];
        let mut i = 0;
        while i < last {
            let mut j = (i + rule.ring_step).min(last);
            if let Some(turn) = (i + 1..j).find(|&k| turns(k)) {
                j = turn;
            }
            while j > i + 1 && !clear(i, j) {
                j -= 1;
            }
            kept.push(j);
            i = j;
        }
        let mut spine: Vec<(DVec3, f64, f32, f32)> = kept
            .iter()
            .map(|&k| (nodes[k].centre, nodes[k].radius, 0.0_f32, 1.0_f32))
            .collect();
        // A branch starts inside its parent, at the parent node's centre.
        if let Some((parent, node)) = stem.parent {
            spine[0].0 = stems.stems[parent].nodes[node].centre;
        }
        let sides = rule.sides[usize::from(stem.generation.min(2))];
        let limb = Limb {
            sky: vec![1.0; spine.len()],
            spine,
            level: stem.generation,
            root: false,
            segs: Some(sides),
            buttress: Vec::new(),
            buttress_height: 1.0,
            flute: false,
        };
        wood.push(&limb, sides, 1);
    }
    wood.finish()
}

/// Ray trace `ashlar:ao_sky` for every vertex of `mesh` against `bvh`.
fn bake_occlusion(mesh: &mut TriangleMesh, bvh: &OccluderBvh) {
    let ao_sky: Vec<[f32; 2]> = mesh
        .positions
        .iter()
        .zip(&mesh.normals)
        .map(|(p, n)| {
            let [ao, sky] = sample_dual_ao(bvh, p.as_vec3(), n.as_vec3());
            [ao.clamp(0.16, 1.0), sky.clamp(0.20, 1.0)]
        })
        .collect();
    mesh.attributes
        .insert("ashlar:ao_sky".into(), VertexData::F32x2(ao_sky));
}

/// Mesh grown stems into the three-level prop [`grow_ivy`](super::grow_ivy) returns.
pub(crate) fn cook(
    spec: &IvySpec,
    host: &IvyHost,
    stems: &IvyStems,
) -> Result<Prop, ValidationError> {
    let cards = place_cards(spec, host, stems);
    let mut meshes: Vec<(TriangleMesh, TriangleMesh)> = LEVELS
        .iter()
        .map(|rule| (stem_mesh(stems, host, rule), leaf_mesh(&cards, host, rule)))
        .collect();

    // The host and the near stems shade every level; the leaves shade nothing,
    // or a dense patch would turn itself black.
    let mut occluders: Vec<[Vec3; 3]> = host.triangles().to_vec();
    append_world_triangles(&meshes[0].0, Pose::default(), &mut occluders);
    let bvh = OccluderBvh::build(&occluders);
    for (stem, leaves) in &mut meshes {
        bake_occlusion(stem, &bvh);
        bake_occlusion(leaves, &bvh);
    }

    let untils = [
        Some(spec.lod_distances[0]),
        Some(spec.lod_distances[1]),
        None,
    ];
    let levels = meshes
        .into_iter()
        .zip(untils)
        .map(|((stem, leaves), until)| {
            let mut pieces = vec![PropPiece {
                mesh: stem,
                material: spec.stem_material.clone(),
            }];
            if leaves.triangle_count() > 0 {
                pieces.push(PropPiece {
                    mesh: leaves,
                    material: spec.leaf_material.clone(),
                });
            }
            PropLevel {
                until,
                cast_shadows: until.is_some(),
                pieces,
                impostor: None,
            }
        })
        .collect();
    let prop = Prop::new(spec.id.clone(), levels, Vec::new());
    prop.check()?;
    Ok(prop)
}
