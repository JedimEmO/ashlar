//! Pure-Rust, zero-Bevy procedural skin, SSS LUT, eye, hair/beard card, and
//! Ashlar-keyed equipment PBR material synthesis.
//!
//! Produces all visual textures and anatomical detail meshes needed to lift
//! canonical humanoid geometry out of the uncanny valley:
//! - [`generate_preintegrated_sss_lut`] — analytical Eric Penner skin diffusion
//!   lookup table.
//! - [`generate_skin_textures`] & [`CanonicalSkinCache`] — UV-aligned biophysical
//!   melanin/hemoglobin albedo, cellular Voronoi micro-pore normal map, 3D cavity
//!   AO, and zonal T-zone ORM map.
//! - [`generate_eye_texture`] & [`build_eye_meshes`] — procedural radial-fiber
//!   iris/sclera texture, wet corneal meshes, blink-coupled eyelashes, tear
//!   meniscus, and layered eyebrow cards.
//! - [`generate_hair_card_atlas`], [`build_hair_cards_mesh`], and
//!   [`build_beard_cards_mesh`] — feathered strand-wisp hair & beard cards
//!   obeying `HairClipMode`.
//! - [`MaterialSynthCatalog`] — extensible Ashlar-keyed procedural PBR texture
//!   synthesizer for cloth weaves, cured/tooled leather, hammered metals, and wood.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "the people crates were written under a lint set that allowed numeric casts; \
              each one is to be checked and given its own reason, and until then the crate says so"
)]
pub mod eyes;
pub mod hair;
pub mod materials;
pub mod skin_tex;
pub mod sss_lut;

mod lids;
mod portrait;
pub use eyes::{
    IRIS_RADIUS_UV, build_eye_meshes, build_eyebrow_meshes, build_eyelash_meshes,
    build_fitted_eyelashes, build_tear_meniscus_meshes, generate_eye_texture,
    generate_eyebrow_texture, generate_eyelash_texture,
};
pub use hair::{
    HairStyle, HairTextureSet, build_beard_cards_mesh, build_beard_mesh, build_hair_cards_mesh,
    build_procedural_hair_mesh, generate_beard_card_atlas, generate_beard_texture,
    generate_hair_card_atlas, generate_hair_card_texture, generate_hair_textures,
};
pub use portrait::PortraitMeshes;

pub use materials::{
    MaterialGeneratorFn, MaterialSynthCatalog, PbrTextureSet, synthesize_material,
};
pub use skin_tex::{
    CanonicalSkinCache, FabricTextureSet, SkinTextureSet, generate_fabric_textures,
    generate_skin_textures, generate_skin_textures_cached, generate_skin_textures_with_age,
};
pub use sss_lut::{RgbaImage, generate_preintegrated_sss_lut};

#[cfg(test)]
mod tests {
    use ashlar_people::{AppearanceSpec, build_synthetic_pack};

    use super::*;

    #[test]
    fn procedural_bakers_produce_valid_buffers() {
        let lut = generate_preintegrated_sss_lut(64);
        assert_eq!(lut.data.len(), 64 * 64 * 4);
        // High N·L corner should be bright, opposite dark corner dim.
        let bright = lut.data[((63 * 64 + 63) * 4) as usize];
        let dark = lut.data[0];
        assert!(bright > 200 && dark < 40);

        let pack = build_synthetic_pack();
        let app = AppearanceSpec::default();
        let skin = generate_skin_textures_with_age(&pack.mesh, &app, None, 48.0, 1, 128);
        assert_eq!(skin.albedo.data.len(), 128 * 128 * 4);
        assert_eq!(skin.normal.data.len(), 128 * 128 * 4);
        assert_eq!(skin.orm.data.len(), 128 * 128 * 4);

        let eye = generate_eye_texture(&app, 128);
        assert_eq!(eye.data.len(), 128 * 128 * 4);

        let lashes = generate_eyelash_texture(&app, 128);
        assert_eq!(lashes.data.len(), 128 * 128 * 4);

        let brows = generate_eyebrow_texture(&app, 128);
        assert_eq!(brows.data.len(), 128 * 64 * 4);

        let hair_tex = generate_hair_textures(&app, 128);
        assert_eq!(hair_tex.albedo.data.len(), 128 * 128 * 4);
        assert_eq!(hair_tex.normal.data.len(), 128 * 128 * 4);

        let hair_cards = generate_hair_card_atlas(&app, 128);
        assert_eq!(hair_cards.albedo.data.len(), 128 * 128 * 4);
        assert_eq!(hair_cards.normal.data.len(), 128 * 128 * 4);

        let fabric = generate_fabric_textures([0.15, 0.22, 0.34], 128);
        assert_eq!(fabric.albedo.data.len(), 128 * 128 * 4);
        assert_eq!(fabric.normal.data.len(), 128 * 128 * 4);
    }

    #[test]
    fn brim_contains_the_crown_and_preserves_exposed_locks() {
        use ashlar_people::{
            BodyRegionMask, CharacterSpec, HairClipMode, HatOpening, generate_character,
        };
        let pack = build_synthetic_pack();
        let body = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("body");
        let scalp = &body.deformed_canonical_positions;
        let opening = HatOpening::measure(&pack.mesh, scalp).expect("scalp");
        for style in [
            HairStyle::CenterPart,
            HairStyle::HighPonytail,
            HairStyle::LowBun,
        ] {
            let full = PortraitMeshes::build(&body, &pack.mesh, style, HairClipMode::Full);
            let hat = PortraitMeshes::build(&body, &pack.mesh, style, HairClipMode::UnderBrim);
            for (loose, tucked) in [(full.hair, hat.hair), (full.hair_cards, hat.hair_cards)] {
                let loose = loose.expect("loose groom");
                let tucked = tucked.expect("tucked groom");
                assert_eq!(loose.indices, tucked.indices);
                assert!(
                    loose
                        .positions
                        .iter()
                        .any(|p| p.y > opening.center.y + 0.025)
                );
                for (&a, &b) in loose.positions.iter().zip(&tucked.positions) {
                    if a.y < opening.center.y - 0.08 {
                        assert_eq!(a, b);
                    }
                    if b.y >= opening.center.y {
                        let d = b - opening.center;
                        assert!((glam::Vec2::new(d.x, d.z) / opening.radii).length() < 0.95);
                        assert!(d.y < 0.009);
                    }
                }
            }
        }
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn hair_and_beard_meshes_have_finite_attributes_and_nonempty_alpha() {
        let pack_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/people/canonical.bodypack");
        let pack = match std::fs::read(&pack_path) {
            Ok(bytes) => {
                ashlar_people::decode_body_pack(&bytes).expect("decode canonical.bodypack")
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => build_synthetic_pack(),
            Err(err) => panic!("reading {}: {err}", pack_path.display()),
        };
        let mut spec = ashlar_people::CharacterSpec {
            seed: 42,
            ..Default::default()
        };
        spec.phenotype.height_m = 1.84;
        spec.phenotype.sex = -0.85;
        spec.phenotype.muscle = 0.65;
        spec.face.jaw_width = 0.65;
        spec.face.chin_prominence = 0.45;
        spec.appearance.beard = ashlar_people::BeardStyle::ShortBeard;
        spec.appearance.hair_color = [0.14, 0.09, 0.055];
        let evaluated = ashlar_people::generate_character(
            &pack,
            &spec,
            ashlar_people::BodyRegionMask::default(),
        )
        .expect("eval");

        let check_mesh = |label: &str, m: &ashlar_people::BakedMesh| {
            assert!(!m.positions.is_empty(), "{label} empty");
            assert!(!m.indices.is_empty(), "{label} no indices");
            assert_eq!(m.normals.len(), m.positions.len(), "{label} normals len");
            assert_eq!(m.tangents.len(), m.positions.len(), "{label} tangents len");
            assert_eq!(m.uvs.len(), m.positions.len(), "{label} uvs len");
            assert_eq!(
                m.joint_indices.len(),
                m.positions.len(),
                "{label} joint_indices len"
            );
            assert_eq!(
                m.joint_weights.len(),
                m.positions.len(),
                "{label} joint_weights len"
            );
            for (i, &p) in m.positions.iter().enumerate() {
                assert!(p.is_finite(), "{label} non-finite pos at {i}: {p:?}");
                assert!(m.normals[i].is_finite(), "{label} non-finite normal at {i}");
                assert!(
                    m.tangents[i].is_finite(),
                    "{label} non-finite tangent at {i}"
                );
                assert!(m.uvs[i].is_finite(), "{label} non-finite uv at {i}");
                let w_sum: f32 = m.joint_weights[i].iter().sum();
                assert!(
                    w_sum.is_finite() && w_sum > 0.5,
                    "{label} bad skin weights at {i}: {:?}",
                    m.joint_weights[i]
                );
            }
        };

        for style in [
            HairStyle::ShortCrop,
            HairStyle::SweptMedium,
            HairStyle::LongWaves,
            HairStyle::CenterPart,
            HairStyle::SidePartBob,
            HairStyle::HighPonytail,
            HairStyle::LowBun,
        ] {
            let hm = build_procedural_hair_mesh(
                style,
                ashlar_people::HairClipMode::Full,
                &pack.mesh,
                &evaluated.deformed_canonical_positions,
                &evaluated.skeleton,
                &spec.appearance,
                spec.seed,
            )
            .expect("hair_mesh");
            check_mesh(&format!("hair_mesh({style:?})"), &hm);
            let hcm = build_hair_cards_mesh(
                style,
                ashlar_people::HairClipMode::Full,
                &pack.mesh,
                &evaluated.deformed_canonical_positions,
                &evaluated.skeleton,
                &spec.appearance,
                spec.seed,
            )
            .expect("hair_cards_mesh");
            check_mesh(&format!("hair_cards_mesh({style:?})"), &hcm);
        }

        let bm = build_beard_mesh(
            spec.appearance.beard,
            &pack.mesh,
            &evaluated.deformed_canonical_positions,
            &evaluated.skeleton,
            &spec.appearance,
            spec.seed,
        )
        .expect("beard_mesh");
        check_mesh("beard_mesh", &bm);
        let bcm = build_beard_cards_mesh(
            spec.appearance.beard,
            &pack.mesh,
            &evaluated.deformed_canonical_positions,
            &evaluated.skeleton,
            &spec.appearance,
            spec.seed,
        )
        .expect("beard_cards_mesh");
        check_mesh("beard_cards_mesh", &bcm);

        if let Some(eyes) = evaluated.eyes {
            check_mesh("eye_mesh", &build_eye_meshes(eyes));
            check_mesh(
                "eyelash_mesh",
                &build_eyelash_meshes(eyes, &spec.appearance),
            );
            check_mesh("tear_meniscus_mesh", &build_tear_meniscus_meshes(eyes));
        }
        let brow = build_eyebrow_meshes(
            &pack.mesh,
            &evaluated.deformed_canonical_positions,
            &evaluated.skeleton,
            &spec.appearance,
            spec.phenotype.sex,
            spec.seed,
        );
        check_mesh("eyebrow_mesh", &brow);

        let bt = generate_beard_texture(&spec.appearance, 256);
        let bct = generate_beard_card_atlas(&spec.appearance, 512);
        let hct = generate_hair_card_atlas(&spec.appearance, 512);
        let pct_gt = |img: &RgbaImage, thr: u8| {
            let n = img
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] >= thr)
                .count();
            (n as f32) * 100.0 / ((img.width * img.height) as f32)
        };
        assert!(pct_gt(&bt.albedo, 128) > 25.0, "beard alpha too sparse");
        assert!(
            pct_gt(&bct.albedo, 128) > 25.0,
            "beard card alpha too sparse"
        );
        assert!(
            pct_gt(&hct.albedo, 128) > 30.0,
            "hair card alpha too sparse"
        );
    }
}
