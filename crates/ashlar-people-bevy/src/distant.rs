//! A person past street detail: one mesh of every piece their outfit shows, in one
//! material.
//!
//! A body, a head and a garment each hold pieces for the mid and the far level
//! ([`CookedDistant`]): fewer triangles, coloured at their vertices, skinned to the body's
//! joints. When a person is spawned or changes clothes, the pieces what they wear shows
//! are merged into one mesh a level, and drawn in [`DistantMaterial`], which is everybody's.
//! So a person far off is one draw and one skin, and their pose is the near one's.
//!
//! Two people on one body, in one head and one outfit, are one mesh a level: the merged
//! meshes are kept by what they were merged from for as long as anybody draws them.

use std::sync::{Arc, Weak};

use ashlar_people::{
    BodyRegionMask, HairClipMode,
    cooked::{CookedDistant, Shown},
};
use bevy::{
    asset::{RenderAssetUsages, StrongHandle, UntypedAssetId},
    mesh::{Indices, PrimitiveTopology, VertexAttributeValues},
    platform::collections::HashMap,
    prelude::*,
};

/// How many levels past street detail a cooked person has: the mid and the far.
pub const DISTANT: usize = 2;

/// The one material every person past street detail is drawn in: the colours are the
/// mesh's own, and the surface is a little rough, between skin and wool.
#[derive(Resource, Clone, Debug)]
pub struct DistantMaterial(pub Handle<StandardMaterial>);

impl DistantMaterial {
    /// The material as made.
    #[must_use]
    pub fn material() -> StandardMaterial {
        StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 0.78,
            reflectance: 0.3,
            // Thin cloth, a cloak's or a skirt's, is seen from inside as well.
            double_sided: true,
            cull_mode: None,
            ..default()
        }
    }
}

/// What a person's merged meshes were made of: their body, their head and what they wear.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct MergedKey {
    pub(crate) body: UntypedAssetId,
    pub(crate) head: Option<UntypedAssetId>,
    pub(crate) garments: Vec<UntypedAssetId>,
}

/// A merged mesh of each level and its triangles; none where no piece has the level.
pub(crate) type Merged = [(Option<Handle<Mesh>>, u32); DISTANT];

/// The merged meshes anybody draws, by what they were made of, held no longer than
/// somebody holds them.
#[derive(Resource, Default)]
pub(crate) struct MergedMeshes(HashMap<MergedKey, [Option<(Weak<StrongHandle>, u32)>; DISTANT]>);

impl MergedMeshes {
    /// The meshes merged from `key`, while somebody holds them.
    pub(crate) fn get(&self, key: &MergedKey) -> Option<Merged> {
        let held = self.0.get(key)?;
        let mut out = Merged::default();
        for (slot, weak) in out.iter_mut().zip(held) {
            if let Some((weak, triangles)) = weak {
                *slot = (Some(Handle::Strong(weak.upgrade()?)), *triangles);
            }
        }
        Some(out)
    }

    /// Keeps `meshes` as merged from `key`, and forgets what nobody holds any more.
    pub(crate) fn keep(&mut self, key: MergedKey, meshes: &Merged) {
        self.0.retain(|_, held| {
            held.iter()
                .flatten()
                .all(|(weak, _)| weak.strong_count() > 0)
        });
        let weak = meshes.clone().map(|(mesh, triangles)| match mesh {
            Some(Handle::Strong(strong)) => Some((Arc::downgrade(&strong), triangles)),
            _ => None,
        });
        self.0.insert(key, weak);
    }
}

/// Whether a piece shown `shown` is drawn on somebody whose clothes cover `covers` and
/// whose hair is cut `cut`, as a near part shown so would be.
#[must_use]
pub(crate) fn shows(shown: Shown, covers: BodyRegionMask, cut: Option<HairClipMode>) -> bool {
    match shown {
        Shown::Always => true,
        Shown::Uncovered(regions) => covers.0 & regions.0 != regions.0,
        Shown::Hair(clip) => Some(clip) == cut,
    }
}

/// One mesh of level `level` of `pieces`, each with the colour its vertices are drawn
/// in multiplied by, skinned to the body's joints; and its triangles. `None` when no
/// piece has any at that level.
#[must_use]
pub(crate) fn merged<'a>(
    pieces: impl IntoIterator<Item = (&'a CookedDistant, Vec3)>,
    level: usize,
) -> Option<(Mesh, u32)> {
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut colors: Vec<[f32; 4]> = Vec::new();
    let mut joints: Vec<[u16; 4]> = Vec::new();
    let mut weights: Vec<[f32; 4]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    for (piece, tint) in pieces {
        let Some(mesh) = piece.levels.get(level) else {
            continue;
        };
        let base = u32::try_from(positions.len()).unwrap_or(u32::MAX);
        positions.extend(&mesh.positions);
        normals.extend(&mesh.normals);
        colors.extend(
            mesh.colors
                .iter()
                .map(|[r, g, b, a]| [r * tint.x, g * tint.y, b * tint.z, *a]),
        );
        joints.extend(&mesh.joint_indices);
        weights.extend(&mesh.joint_weights);
        indices.extend(mesh.indices.iter().map(|index| index + base));
    }
    if indices.is_empty() {
        return None;
    }
    let triangles = u32::try_from(indices.len() / 3).unwrap_or(u32::MAX);
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_JOINT_INDEX,
        VertexAttributeValues::Uint16x4(joints),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, weights);
    // A seated actor can move a small part entirely outside its
    // bind-pose bounds. Keep the per-joint boxes after extraction.
    if let Err(error) = mesh.generate_skinned_mesh_bounds() {
        warn!("Could not calculate character bounds: {error}");
    }
    mesh.insert_indices(Indices::U32(indices));
    Some((mesh, triangles))
}

#[cfg(test)]
mod tests {
    use ashlar_people::cooked::CookedMesh;

    use super::*;

    fn piece(shown: Shown, color: f32) -> CookedDistant {
        let mesh = CookedMesh {
            positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            colors: vec![[color, color, color, 1.0]; 3],
            joint_indices: vec![[1, 0, 0, 0]; 3],
            joint_weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
            indices: vec![0, 1, 2],
            ..CookedMesh::default()
        };
        CookedDistant {
            shown,
            skin: false,
            levels: vec![mesh.clone(), mesh],
        }
    }

    #[test]
    fn pieces_are_merged_one_after_another_in_their_tint() {
        let a = piece(Shown::Always, 0.5);
        let b = piece(Shown::Always, 0.25);
        let (mesh, triangles) =
            merged([(&a, Vec3::ONE), (&b, Vec3::new(2.0, 1.0, 1.0))], 1).expect("two pieces");
        assert_eq!(triangles, 2);
        let Some(Indices::U32(indices)) = mesh.indices() else {
            panic!("u32 indices");
        };
        assert_eq!(indices, &[0, 1, 2, 3, 4, 5]);
        let Some(VertexAttributeValues::Float32x4(colors)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            panic!("colours");
        };
        assert_eq!(colors[3], [0.5, 0.25, 0.25, 1.0]);
        assert!(merged([(&a, Vec3::ONE)], 2).is_none(), "no third level");
    }

    #[test]
    fn a_piece_shows_as_the_part_it_stands_for_would() {
        let chest = BodyRegionMask(1 << 4);
        assert!(shows(Shown::Uncovered(chest), BodyRegionMask::NONE, None));
        assert!(!shows(Shown::Uncovered(chest), chest, None));
        let full = Some(HairClipMode::Full);
        assert!(shows(Shown::Hair(HairClipMode::Full), chest, full));
        assert!(!shows(Shown::Hair(HairClipMode::UnderBrim), chest, full));
    }
}
