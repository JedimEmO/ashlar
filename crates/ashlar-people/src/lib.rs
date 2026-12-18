//! The domain of ashlar's people, with no Bevy.
//!
//! - The `.bodypack` a character is packed into: its meshes, morphs, sliders,
//!   regions, bone roles, sockets and materials, read with a pure-Rust decoder
//!   and checked by hash.
//! - [`CharacterSpec`], which says who one person is, and [`Species`], which
//!   says what kind of humanoid.
//! - [`generate_character`], which makes one person of a pack and a spec: the
//!   shaped mesh with its normals and tangents, a skeleton fitted to it,
//!   sockets, colliders and the morphs a face moves by.
//! - The cooked `.body`, `.head`, `.garment` and `.person` files, in [`cooked`].

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "the people crates were written under a lint set that allowed numeric casts; \
              each one is to be checked and given its own reason, and until then the crate says so"
)]
pub mod cooked;
pub mod eval;
mod figure;
mod headwear;
pub use headwear::HatOpening;
mod face;
pub mod hero_rig;
pub mod mask;
pub mod material;
pub use face::FaceFrame;
pub mod pack;
mod reshape;
pub mod spec;
pub mod species;
pub mod subdiv;
pub mod synthetic;

/// Hard upper bound matching Bevy's `bevy_pbr::render::skin::MAX_JOINTS`.
pub const MAX_JOINTS: usize = 256;
/// Hard upper bound matching Bevy's `bevy_mesh::morph::MAX_MORPH_WEIGHTS`.
pub const MAX_MORPH_TARGETS: usize = 256;

pub use eval::{
    BakedMesh, BodyCollider, EvalError, EyeAnchor, FittedBone, FittedSkeleton, GeneratedCharacter,
    RuntimeMorphTarget, SPECIES_PART_KEY, SocketTable, SolvedSocket, compute_mikktspace_tangents,
    compute_smooth_normals, crosses_uv_seam, generate_character, generate_character_with_head,
    normalize_weights, seam_density_bound,
};
pub use hero_rig::{ensure_hero_rig, infer_bone_role};
pub use mask::{BodyRegion, BodyRegionMask, HairClipMode, MAX_REGIONS, RegionDef, RegionSet};
pub use material::{MaterialBinding, MaterialParam, PbrFallback};
pub use pack::{
    AuxMorphPolicy, AuxSubmeshTemplate, BODY_PACK_MAGIC, BODY_PACK_V2_VERSION, BODY_PACK_V3_MAGIC,
    BODY_PACK_VERSION, BodyPack, BoneGrowth, BoneRole, BoneTemplate, CanonicalMesh,
    ColliderTemplate, EyeTemplate, FrameRule, HeadSwapSpec, HeightPolicy, LandmarkRule, Looseness,
    MAX_BODYPACK_BYTES, MorphCategory, MorphTargetDef, PackAbility, PackAlpha, PackDye, PackError,
    PackImage, PackMaterial, PackPart, PackSway, PackTrait, PersonColour, PersonMeasure, Recolor,
    SliderDef, SliderRule, SocketId, SocketTemplate, SparseDelta, TwistDriver, decode_body_pack,
    encode_body_pack, populate_standard_landmarks, upgrade_v2_to_v3, uv_identity,
};
pub use spec::{
    AdultBase, AppearanceSpec, BeardStyle, BodySculptSpec, CharacterSpec, FaceSculptSpec,
    LIBRARY_CONTROLS, LodLevel, Phenotype, RigProfile, SkinPigment,
};
pub use species::{
    ColourRange, ControlRange, PigmentRange, Species, SpeciesPart, SpeciesTable, Tusks,
};
pub use subdiv::{
    MorphSource, SubdividedCage, subdivide_catmull_clark, subdivide_catmull_clark_split_uv,
};
pub use synthetic::build_synthetic_pack;

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn figure_controls_work_independently_on_packs_without_authored_targets() {
        let pack = build_synthetic_pack();
        let base = CharacterSpec::default();
        let positions = |spec: &CharacterSpec| {
            generate_character(&pack, spec, BodyRegionMask::NONE)
                .expect("bake figure")
                .deformed_canonical_positions
        };
        let neutral = positions(&base);
        let setters: [fn(&mut BodySculptSpec, f32); 7] = [
            |s, v| s.bust_volume = v,
            |s, v| s.bust_lift = v,
            |s, v| s.bust_spacing = v,
            |s, v| s.bust_firmness = v,
            |s, v| s.waist = v,
            |s, v| s.seat = v,
            |s, v| s.thigh = v,
        ];
        for set in setters {
            let mut spec = base.clone();
            set(&mut spec.body_sculpt, 1.);
            let larger = positions(&spec);
            set(&mut spec.body_sculpt, -1.);
            let smaller = positions(&spec);
            let mut peak = 0.0_f32;
            for ((a, b), rest) in larger.iter().zip(&smaller).zip(&neutral) {
                let delta = *a - *rest;
                peak = peak.max(delta.length());
                assert!((delta + *b - *rest).length() < 1e-5);
                if rest.y > base.phenotype.height_m * 0.85
                    || rest.y < base.phenotype.height_m * 0.24
                {
                    assert_eq!(a, rest);
                }
            }
            assert!(peak > 0.001, "control did not move the mesh");
        }
    }

    #[test]
    fn authored_figure_target_replaces_only_its_own_fallback() {
        let mut pack = build_synthetic_pack();
        let mut spec = CharacterSpec::default();
        let mut baseline = pack.mesh.positions.clone();
        let mut actual = baseline.clone();
        spec.body_sculpt.waist = 0.6;
        figure::fit_missing_targets(&pack, &spec, &mut baseline);
        pack.morphs.push(MorphTargetDef {
            name: "figure.bust_volume_incr".into(),
            category: MorphCategory::Identity,
            scale: 0.02,
            deltas: vec![SparseDelta {
                vertex: 0,
                d: [0, 0, i16::MAX],
            }],
        });
        spec.body_sculpt.bust_volume = 0.8;
        figure::fit_missing_targets(&pack, &spec, &mut actual);
        assert_eq!(actual, baseline);
        let fitted = generate_character(&pack, &spec, BodyRegionMask::NONE).expect("bake figure");
        spec.body_sculpt.bust_volume = 0.;
        let rest = generate_character(&pack, &spec, BodyRegionMask::NONE).expect("bake figure");
        assert!(
            fitted.deformed_canonical_positions[0].z - rest.deformed_canonical_positions[0].z
                > 0.01
        );
    }

    #[test]
    fn another_persons_head_moves_the_head_and_neck_and_nothing_of_the_body() {
        let pack = build_synthetic_pack();
        let body = CharacterSpec::default();
        let mut head = CharacterSpec::random(7);
        head.phenotype.sex = -0.9;
        head.phenotype.weight = 0.8;
        let plain = generate_character(&pack, &body, BodyRegionMask::NONE).expect("the body");
        let own = generate_character_with_head(&pack, &body, &body, BodyRegionMask::NONE)
            .expect("the body with its own head");
        assert_eq!(
            own.deformed_canonical_positions,
            plain.deformed_canonical_positions
        );
        let theirs = generate_character_with_head(&pack, &body, &head, BodyRegionMask::NONE)
            .expect("the body with another head");
        for (a, b) in plain.skeleton.bones.iter().zip(&theirs.skeleton.bones) {
            assert_eq!(a.world_position, b.world_position, "{}", a.name);
        }
        assert_eq!(theirs.spec.appearance, head.appearance);
        assert_eq!(theirs.spec.phenotype.height_m, body.phenotype.height_m);
        let mut in_head = vec![false; pack.mesh.positions.len()];
        let mut on_body = in_head.clone();
        for (quad, region) in pack.mesh.quads.iter().zip(&pack.mesh.face_regions) {
            for &vertex in quad {
                if BodyRegionMask::HEAD_AND_NECK.contains(*region) {
                    in_head[vertex as usize] = true;
                } else {
                    on_body[vertex as usize] = true;
                }
            }
        }
        let mut moved = 0.0_f32;
        for (vertex, (a, b)) in plain
            .deformed_canonical_positions
            .iter()
            .zip(&theirs.deformed_canonical_positions)
            .enumerate()
        {
            if on_body[vertex] {
                assert_eq!(a, b, "vertex {vertex} of the body or the neck's edge moved");
            } else if in_head[vertex] {
                moved = moved.max(a.distance(*b));
            }
        }
        assert!(moved > 0.002, "the head moved only {moved} m");
    }

    #[test]
    fn body_pack_round_trip_v3_and_malformed_safety() {
        let mut pack = build_synthetic_pack();
        // A slider of its own, so the round trip carries one.
        pack.sliders.push(SliderDef {
            name: "ear_length".into(),
            min: 0.0,
            max: 1.0,
            default: 0.25,
            rule: SliderRule::Direct {
                target: "jawOpen".into(),
                bias: 0.1,
            },
        });
        assert!(
            pack.mesh.face_regions.contains(&BodyRegion::Ears),
            "synthetic pack covers all 24 regions including Ears"
        );
        for compress in [false, cfg!(feature = "encode")] {
            let bytes = encode_body_pack(&pack, compress).expect("encode v3");
            assert_eq!(&bytes[..12], &BODY_PACK_V3_MAGIC);
            let decoded = decode_body_pack(&bytes).expect("decode v3");
            assert_eq!(decoded.mesh.positions.len(), pack.mesh.positions.len());
            assert_eq!(decoded.mesh.quads.len(), pack.mesh.quads.len());
            assert_eq!(decoded.morphs.len(), pack.morphs.len());
            assert_eq!(decoded.bones.len(), pack.bones.len());
            assert_eq!(decoded.sockets.len(), pack.sockets.len());
            assert_eq!(decoded.colliders.len(), pack.colliders.len());
            // The pack has no `PartialEq`; its fields' printed values are compared instead,
            // which a float written and read back exactly keeps.
            let fields: [(&str, fn(&BodyPack) -> String); 22] = [
                ("name", |p| format!("{:?}", p.name)),
                ("license", |p| format!("{:?}", p.license)),
                ("positions", |p| format!("{:?}", p.mesh.positions)),
                ("uvs", |p| format!("{:?}", p.mesh.uvs)),
                ("uv pool", |p| format!("{:?}", p.mesh.uv_pool)),
                ("face uvs", |p| format!("{:?}", p.mesh.face_uvs)),
                ("quads", |p| format!("{:?}", p.mesh.quads)),
                ("face regions", |p| format!("{:?}", p.mesh.face_regions)),
                ("joints", |p| format!("{:?}", p.mesh.joint_indices)),
                ("weights", |p| format!("{:?}", p.mesh.joint_weights)),
                ("regions", |p| format!("{:?}", p.regions)),
                ("morphs", |p| format!("{:?}", p.morphs)),
                ("bones", |p| format!("{:?}", p.bones)),
                ("sockets", |p| format!("{:?}", p.sockets)),
                ("colliders", |p| format!("{:?}", p.colliders)),
                ("eyes", |p| format!("{:?}", p.eyes)),
                ("aux meshes", |p| format!("{:?}", p.aux_submeshes)),
                ("landmarks", |p| format!("{:?}", p.landmarks)),
                ("sliders", |p| format!("{:?}", p.sliders)),
                ("head swap", |p| format!("{:?}", p.head_swap)),
                ("height policy", |p| format!("{:?}", p.height_policy)),
                ("face region ids", |p| {
                    format!("{:?}", p.mesh.face_region_ids)
                }),
            ];
            for (what, field) in fields {
                // An empty list of face region ids reads back as the ids the regions give.
                if what == "face region ids" && pack.mesh.face_region_ids.is_empty() {
                    continue;
                }
                assert!(field(&decoded) == field(&pack), "{what} differs");
            }
        }

        // Crafted header claiming u32::MAX uncompressed bytes must error cleanly, never OOM.
        let mut bomb = Vec::new();
        bomb.extend_from_slice(&BODY_PACK_V3_MAGIC);
        bomb.extend_from_slice(&BODY_PACK_VERSION.to_le_bytes());
        bomb.push(1);
        bomb.extend_from_slice(&[0u8; 32]);
        bomb.extend_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            decode_body_pack(&bomb),
            Err(PackError::Malformed(_))
        ));
    }

    #[test]
    fn synthetic_arms_both_have_outward_winding_and_non_identity_rig_works() {
        let mut pack = build_synthetic_pack();
        let ch = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("synthetic generates");
        // Verify both left (+X) and right (-X) arm front (+Z) normals point outward (+Z).
        let mut checked_l = 0usize;
        let mut checked_r = 0usize;
        for (p, n) in ch.body_mesh.positions.iter().zip(&ch.body_mesh.normals) {
            if (0.95..1.30).contains(&p.y) && p.z > 0.03 {
                if p.x > 0.28 {
                    assert!(n.z > 0.2, "left arm front normal should face +Z, got {n}");
                    checked_l += 1;
                } else if p.x < -0.28 {
                    assert!(n.z > 0.2, "right arm front normal should face +Z, got {n}");
                    checked_r += 1;
                }
            }
        }
        assert!(checked_l > 5 && checked_r > 5);

        // Non-identity bind rotations and pack-declared custom sliders work cleanly.
        let rot = glam::Quat::from_rotation_y(0.5);
        pack.bones[0].world_bind_rotation = rot;
        pack.morphs.push(MorphTargetDef {
            name: "custom.ear_len".into(),
            category: MorphCategory::Identity,
            scale: 0.05,
            deltas: vec![SparseDelta {
                vertex: 0,
                d: [0, i16::MAX, 0],
            }],
        });
        pack.sliders.push(SliderDef {
            name: "ear_length".into(),
            min: 0.0,
            max: 1.0,
            default: 0.0,
            rule: SliderRule::Direct {
                target: "custom.ear_len".into(),
                bias: 0.0,
            },
        });
        let mut spec = CharacterSpec::default();
        spec.sliders.insert("ear_length".into(), 1.0);
        let custom = generate_character(&pack, &spec, BodyRegionMask::NONE).expect("custom rig");
        assert!((custom.skeleton.bones[0].world_rotation.dot(rot)).abs() > 0.999);
        assert!(
            (custom.skeleton.bones[0].inverse_bind_matrix
                * glam::Mat4::from_rotation_translation(
                    custom.skeleton.bones[0].world_rotation,
                    custom.skeleton.bones[0].world_position,
                )
                - glam::Mat4::IDENTITY)
                .abs_diff_eq(glam::Mat4::IDENTITY - glam::Mat4::IDENTITY, 1e-4)
        );
    }

    #[test]
    fn body_region_culling_reduces_triangles_and_preserves_morphs() {
        let pack = build_synthetic_pack();
        let spec = CharacterSpec::default();
        let full = generate_character(&pack, &spec, BodyRegionMask::NONE).expect("full");
        let culled = generate_character(&pack, &spec, BodyRegionMask::TORSO).expect("culled");
        assert!(culled.body_mesh.indices.len() < full.body_mesh.indices.len());
        assert_eq!(
            culled.body_mesh.morph_targets.len(),
            full.body_mesh.morph_targets.len()
        );
        // Facial morphs survive torso culling intact.
        let jaw = culled
            .body_mesh
            .morph_targets
            .iter()
            .find(|m| m.name == "jawOpen")
            .expect("jawOpen target");
        assert!(jaw.position_deltas.iter().any(|d| d.length() > 1e-4));
    }

    proptest! {
        #[test]
        fn random_characters_maintain_geometry_and_rig_invariants(seed in any::<u64>()) {
            let pack = build_synthetic_pack();
            let spec = CharacterSpec::random(seed);
            let ch = generate_character(&pack, &spec, BodyRegionMask::NONE).expect("generate");

            prop_assert!(ch.skeleton.bones.len() <= MAX_JOINTS);
            prop_assert!(ch.body_mesh.morph_targets.len() <= MAX_MORPH_TARGETS);
            prop_assert!(!ch.body_mesh.positions.is_empty());
            prop_assert_eq!(ch.body_mesh.positions.len(), ch.body_mesh.normals.len());
            prop_assert_eq!(ch.body_mesh.positions.len(), ch.body_mesh.tangents.len());

            // All positions, normals, tangents finite & weights normalized.
            for p in &ch.body_mesh.positions {
                prop_assert!(p.is_finite());
            }
            for n in &ch.body_mesh.normals {
                prop_assert!(n.is_finite());
                prop_assert!((n.length() - 1.0).abs() < 1e-3);
            }
            for t in &ch.body_mesh.tangents {
                prop_assert!(t.is_finite());
            }
            for w in &ch.body_mesh.joint_weights {
                let sum: f32 = w.iter().sum();
                prop_assert!((sum - 1.0).abs() < 1e-4);
            }
            // Inverse bind matrices invertible & finite.
            for bone in &ch.skeleton.bones {
                prop_assert!(bone.inverse_bind_matrix.is_finite());
                prop_assert!(bone.inverse_bind_matrix.determinant().abs() > 1e-4);
            }
            // Grounded feet & target height within 1cm.
            let mut min_y = f32::INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for p in &ch.deformed_canonical_positions {
                min_y = min_y.min(p.y);
                max_y = max_y.max(p.y);
            }
            prop_assert!(min_y.abs() < 1e-3);
            prop_assert!(((max_y - min_y) - spec.phenotype.height_m).abs() < 1e-2);
        }
    }
}
