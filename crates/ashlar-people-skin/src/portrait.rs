//! Procedural face details and hair for an evaluated character.

use ashlar_people::{BakedMesh, CanonicalMesh, GeneratedCharacter, HairClipMode};

use crate::{
    HairStyle, build_beard_cards_mesh_with_morphs, build_beard_mesh_with_morphs,
    build_eye_meshes_for_skeleton, build_eyebrow_meshes_with_morphs, build_fitted_eyelashes,
    build_hair_cards_mesh, build_procedural_hair_mesh, build_tear_meniscus_meshes,
};

/// Fitted portrait meshes in character bind space, shared by the studio and glTF export.
pub struct PortraitMeshes {
    /// Sclera and irises, when the pack supplies eye landmarks.
    pub eyes: Option<BakedMesh>,
    /// Upper and lower lashes with blink morphs.
    pub lashes: Option<BakedMesh>,
    /// Wet lower lid rims.
    pub tears: Option<BakedMesh>,
    /// Hair strips fitted to the brow ridge.
    pub brows: BakedMesh,
    /// Scalp coverage under the strand cards.
    pub hair: Option<BakedMesh>,
    /// Styled hair locks.
    pub hair_cards: Option<BakedMesh>,
    /// Base beard coverage.
    pub beard: Option<BakedMesh>,
    /// Individual beard tufts.
    pub beard_cards: Option<BakedMesh>,
}

impl PortraitMeshes {
    /// Build the face and groom using the same deformed skin, rig and seed as the body.
    pub fn build(
        character: &GeneratedCharacter,
        canonical: &CanonicalMesh,
        style: HairStyle,
        clip: HairClipMode,
    ) -> Self {
        let spec = &character.spec;
        let positions = &character.deformed_canonical_positions;
        let rig = &character.skeleton;
        let look = &spec.appearance;
        let body = Some(&character.body_mesh);
        Self {
            eyes: character
                .eyes
                .map(|eyes| build_eye_meshes_for_skeleton(eyes, rig)),
            lashes: character
                .eyes
                .map(|eyes| build_fitted_eyelashes(eyes, look, &character.body_mesh)),
            tears: character.eyes.map(build_tear_meniscus_meshes),
            brows: build_eyebrow_meshes_with_morphs(
                canonical,
                positions,
                rig,
                look,
                spec.phenotype.sex,
                spec.seed,
                body,
            ),
            hair: build_procedural_hair_mesh(
                style, clip, canonical, positions, rig, look, spec.seed,
            ),
            hair_cards: build_hair_cards_mesh(
                style, clip, canonical, positions, rig, look, spec.seed,
            ),
            beard: build_beard_mesh_with_morphs(
                look.beard, canonical, positions, rig, look, spec.seed, body,
            ),
            beard_cards: build_beard_cards_mesh_with_morphs(
                look.beard, canonical, positions, rig, look, spec.seed, body,
            ),
        }
    }

    /// Collect the pieces present on this character for a downstream renderer or export.
    pub fn into_meshes(self) -> Vec<BakedMesh> {
        [
            self.eyes,
            self.lashes,
            self.tears,
            Some(self.brows),
            self.hair,
            self.hair_cards,
            self.beard,
            self.beard_cards,
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}
