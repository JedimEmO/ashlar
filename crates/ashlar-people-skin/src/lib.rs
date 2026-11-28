//! Pure-Rust, zero-Bevy procedural skin, eye, hair/beard card, and
//! `ashlar-material`-backed equipment PBR material synthesis.
//!
//! Produces all visual textures (`ashlar_material::bake::Planes` and level-0
//! [`RgbaImage`]s) and anatomical detail meshes for parametric characters:
//! - [`generate_skin_planes_cached`] & [`CanonicalSkinCache`] — pack-landmark-aligned
//!   biophysical melanin/hemoglobin albedo, resolution-independent micro-pore
//!   normal map, 3D cavity AO, zonal T-zone ORM, bald scalp control, and
//!   composable [`SkinDetailLayer`]s (makeup, scars, tattoos).
//! - [`generate_eye_planes`] & [`build_eye_meshes_for_skeleton`] — seamless
//!   periodic-polar radial-fiber iris/sclera texture, wet corneal meshes
//!   (split onto `eye_l`/`eye_r` bones on `HeroRig`), blink-coupled eyelashes,
//!   tear meniscus, and expression-morphed eyebrow cards.
//! - [`generate_hair_card_planes`], [`build_hair_cards_mesh`], and
//!   [`build_beard_cards_mesh_with_morphs`] — feathered strand-wisp hair & beard
//!   cards with neck/spine shoulder-hair skinning and jaw/mouth morph transfer.
//! - [`MaterialSynthCatalog`] & [`people_material_library`] — validated
//!   `ashlar-material` [`MaterialGraph`](ashlar_material::MaterialGraph) library
//!   for cloth weaves, cured/tooled leather, hammered metals, polymer, and wood.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "the people crates were written under a lint set that allowed numeric casts; \
              each one is to be checked and given its own reason, and until then the crate says so"
)]
pub mod eyes;
pub mod fabrics;
pub mod hair;
pub mod image;
pub mod skin_tex;

mod lids;
mod portrait;

pub use eyes::{
    IRIS_RADIUS_UV, build_eye_meshes_for_skeleton, build_eyebrow_meshes_with_morphs,
    build_fitted_eyelashes, build_tear_meniscus_meshes, generate_eye_planes, generate_eye_texture,
    generate_eyebrow_texture, generate_eyelash_texture,
};
pub use fabrics::{
    FabricError, MaterialGeneratorFn, MaterialSynthCatalog, PbrTextureSet, people_material_library,
};
pub use hair::{
    GroomSpec, HairStyle, HairTextureSet, build_beard_cards_mesh_with_morphs,
    build_beard_mesh_with_morphs, build_hair_cards_mesh, build_procedural_hair_mesh,
    generate_beard_card_atlas, generate_beard_card_planes, generate_beard_texture,
    generate_hair_card_atlas, generate_hair_card_planes, generate_hair_textures,
};
pub use image::{RgbaImage, downsample_rgba, make_planes, planes_to_rgba, texture_set_to_rgba};
pub use portrait::PortraitMeshes;
pub use skin_tex::{
    CanonicalSkinCache, FacialLandmarks, SkinBakeOptions, SkinDetailLayer, SkinTextureSet,
    generate_skin_planes_cached, generate_skin_textures, generate_skin_textures_cached,
    generate_skin_textures_with_age, generate_skin_textures_with_options,
};

#[cfg(test)]
mod tests {
    use ashlar_people::{AppearanceSpec, build_synthetic_pack};

    use super::*;

    #[test]
    fn procedural_bakers_produce_valid_buffers() {
        let pack = build_synthetic_pack();
        let app = AppearanceSpec::default();
        let cache = CanonicalSkinCache::build_for_pack(&pack, 128);
        let skin = generate_skin_textures_with_options(
            &cache,
            &app,
            None,
            &SkinBakeOptions {
                age_years: 48.0,
                bald: true,
                detail_layers: vec![SkinDetailLayer::Scar {
                    center: [0.02, 1.56, 0.11],
                    length_m: 0.025,
                    width_m: 0.0025,
                    angle_rad: 0.4,
                    strength: 0.8,
                }],
                ..Default::default()
            },
            1,
        );
        assert_eq!(skin.albedo.data.len(), 128 * 128 * 4);
        assert_eq!(skin.normal.data.len(), 128 * 128 * 4);
        assert_eq!(skin.orm.data.len(), 128 * 128 * 4);

        let eye = generate_eye_texture(&app, 128);
        assert_eq!(eye.data.len(), 128 * 128 * 4);
        // Periodic polar iris must not exhibit a jump across the 9-o'clock (-π/+π) branch cut.
        let mid_y = 64usize;
        let sample_x = 56usize; // inside the iris, at r ≈ 0.06
        let above = eye.data[((mid_y - 1) * 128 + sample_x) * 4];
        let below = eye.data[(mid_y * 128 + sample_x) * 4];
        assert!(
            above.abs_diff(below) < 28,
            "iris seam jump across -π/+π: {above} vs {below}"
        );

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
    }

    #[test]
    fn bald_scalp_keeps_skin_roughness_and_color() {
        let pack = build_synthetic_pack();
        let cache = CanonicalSkinCache::build_for_pack(&pack, 128);
        let app = AppearanceSpec {
            hair_color: [0.02, 0.02, 0.02],
            ..Default::default()
        };
        let haired = generate_skin_planes_cached(
            &cache,
            &app,
            None,
            &SkinBakeOptions {
                bald: false,
                ..Default::default()
            },
            7,
        );
        let bald = generate_skin_planes_cached(
            &cache,
            &app,
            None,
            &SkinBakeOptions {
                bald: true,
                ..Default::default()
            },
            7,
        );
        // Haired scalp paints roughness=1.0 on under-hair scalp; bald must keep skin roughness < 0.95.
        let max_haired_rough = haired.roughness.iter().copied().fold(0.0_f32, f32::max);
        let max_bald_rough = bald.roughness.iter().copied().fold(0.0_f32, f32::max);
        assert!(
            max_haired_rough > 0.98,
            "haired scalp should mark under-hair roughness"
        );
        assert!(
            max_bald_rough < 0.92,
            "bald scalp should not paint rough=1.0 hair cap (got {max_bald_rough})"
        );
    }

    #[test]
    fn hero_rig_skins_eyes_to_dedicated_eye_bones_and_long_hair_to_neck_spine() {
        let pack = build_synthetic_pack();
        let spec = ashlar_people::CharacterSpec {
            rig: ashlar_people::RigProfile::HeroRig,
            ..Default::default()
        };
        let ch =
            ashlar_people::generate_character(&pack, &spec, ashlar_people::BodyRegionMask::NONE)
                .expect("hero rig");
        let portrait = PortraitMeshes::build(
            &ch,
            &pack.mesh,
            HairStyle::LongWaves,
            ashlar_people::HairClipMode::Full,
        );
        if let Some(eyes) = &portrait.eyes {
            let eye_l = ch
                .skeleton
                .find_role(&ashlar_people::BoneRole::EyeLeft)
                .expect("eye_l");
            let eye_r = ch
                .skeleton
                .find_role(&ashlar_people::BoneRole::EyeRight)
                .expect("eye_r");
            assert!(eyes.joint_indices.iter().any(|ji| ji[0] == eye_l));
            assert!(eyes.joint_indices.iter().any(|ji| ji[0] == eye_r));
        }
        let cards = portrait.hair_cards.expect("long waves cards");
        let head = ch.skeleton.find_any_bone(&["head"]).unwrap_or(0);
        let has_secondary_bone = cards
            .joint_indices
            .iter()
            .zip(&cards.joint_weights)
            .any(|(ji, jw)| ji.iter().zip(jw).any(|(&b, &w)| b != head && w > 0.05));
        assert!(
            has_secondary_bone,
            "shoulder-length hair cards should blend neck/spine/clavicle skinning weights"
        );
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

        let bm = build_beard_mesh_with_morphs(
            spec.appearance.beard,
            &pack.mesh,
            &evaluated.deformed_canonical_positions,
            &evaluated.skeleton,
            &spec.appearance,
            spec.seed,
            Some(&evaluated.body_mesh),
        )
        .expect("beard_mesh");
        check_mesh("beard_mesh", &bm);
        let bcm = build_beard_cards_mesh_with_morphs(
            spec.appearance.beard,
            &pack.mesh,
            &evaluated.deformed_canonical_positions,
            &evaluated.skeleton,
            &spec.appearance,
            spec.seed,
            Some(&evaluated.body_mesh),
        )
        .expect("beard_cards_mesh");
        check_mesh("beard_cards_mesh", &bcm);

        if let Some(eyes) = evaluated.eyes {
            check_mesh(
                "eye_mesh",
                &build_eye_meshes_for_skeleton(eyes, &evaluated.skeleton),
            );
            check_mesh(
                "eyelash_mesh",
                &build_fitted_eyelashes(eyes, &spec.appearance, &evaluated.body_mesh),
            );
            check_mesh("tear_meniscus_mesh", &build_tear_meniscus_meshes(eyes));
        }
        let brow = build_eyebrow_meshes_with_morphs(
            &pack.mesh,
            &evaluated.deformed_canonical_positions,
            &evaluated.skeleton,
            &spec.appearance,
            spec.phenotype.sex,
            spec.seed,
            Some(&evaluated.body_mesh),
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
