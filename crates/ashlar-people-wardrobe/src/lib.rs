//! First-order equipment, tailored clothing, sculpted armour, position-based cloth
//! simulation, and weapon attachment assembly for ashlar's people.
//!
//! Built around an Ashlar-style extensible wardrobe registry:
//! - [`WardrobeSpec`] & [`EquipmentRegistry`] — declarative slot-based outfits
//!   extended with custom [`EquipmentPartBuilder`] recipes.
//! - [`BodyProfile`] & [`tailor`] — anatomical tailoring directly against each
//!   character's deformed silhouette (tunics, gambesons, doublets, trousers,
//!   boots, belts, sculpted multi-lame plate/brigandine/leather armour, and
//!   draped cloaks/skirts/tabards).
//! - [`ClothSimData`] & [`ClothSimState`] — pure-Rust position-based cloth solver with
//!   bone-attached multi-capsule colliders ([`ClothBoneCollider`]).
//! - [`ConformingGarment`], [`RigidPlateArmor`], and [`SocketAttachment`] —
//!   barycentric garment wrapping, rigid landmark-box plate fitting, and
//!   socket-mounted weapons/shields/accessories with [`BodyRegionMask`] culling.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "the people crates were written under a lint set that allowed numeric casts; \
              each one is to be checked and given its own reason, and until then the crate says so"
)]
pub mod armor;
pub mod attachment;
mod band;
pub mod cloth;
mod fauld;
pub mod folds;
mod footwear;
pub mod garment;
mod gauntlet;
mod harness;
mod hat;
mod panels;
pub mod pattern;
mod pauldron;
mod pouch;
mod sandal;
pub mod starter;
mod surface;
pub mod tailor;
pub mod wardrobe;

pub use armor::{LandmarkBoxRule, RigidPlateArmor, fit_rigid_plate};
pub use attachment::{FittedAttachment, SocketAttachment, fit_socket_attachment};
pub use cloth::{
    ClothBoneCollider, ClothSimData, ClothSimParams, ClothSimState, DistanceConstraint,
    WorldCapsule, posed_cloth_capsules, recompute_smooth_normals_into, rest_cloth_capsules,
    rest_pose_capsules,
};
pub use fauld::FauldPattern;
pub use folds::{FoldStyle, add_folds};
pub use garment::{
    BarycentricBinding, ConformingGarment, GarmentLayer, bind_garment_to_canonical,
    fit_conforming_garment,
};
pub use gauntlet::build_gauntlets;
pub use hat::BrimHatPattern;
pub use panels::{PanelMesh, PanelVertex};
pub use pattern::{ClosureCut, CollarCut, DressNeckline, DressPattern, JacketPattern};
pub use pauldron::{PauldronPattern, ShoulderSide};
pub use pouch::PouchPattern;
pub use sandal::build_sandals;
pub use tailor::{BodyProfile, BootPattern, CapePattern, CloakCut, TailoredOutput, TrouserPattern};
pub use wardrobe::{
    ArmorStyle, BeltStyle, CloakStyle, EquipmentBuildContext, EquipmentPartBuilder,
    EquipmentRegistry, EquipmentSlot, FittingSurfaces, FootwearStyle, HandStyle, LegStyle,
    MetalKind, OutfitPreset, TorsoStyle, WardrobeError, WardrobeSpec, WornSlot, assemble_wardrobe,
};

use ashlar_people::{
    BakedMesh, BodyPack, BodyRegionMask, CharacterSpec, EvalError, GeneratedCharacter,
    HairClipMode, generate_character,
};

/// Declarative loadout of conforming garments, rigid plate armour, and rigid
/// socket attachments to equip on a generated character.
#[derive(Clone, Debug, Default)]
pub struct EquipmentLoadout {
    /// Skinned conforming garments (ordered automatically by [`GarmentLayer`]).
    pub garments: Vec<ConformingGarment>,
    /// Rigid / articulated plate armour pieces.
    pub plates: Vec<RigidPlateArmor>,
    /// Rigid socket attachments (weapons, shields, helmets, packs).
    pub attachments: Vec<SocketAttachment>,
}

impl EquipmentLoadout {
    /// Compute the combined [`BodyRegionMask`] occluded by all equipped items.
    pub fn combined_occlusion_mask(&self) -> BodyRegionMask {
        let mut mask = BodyRegionMask::NONE;
        for g in &self.garments {
            mask = mask.union(g.occludes);
        }
        for p in &self.plates {
            mask = mask.union(p.occludes);
        }
        mask
    }

    /// Compute the strictest [`HairClipMode`] demanded by equipped headgear.
    pub fn combined_hair_clip_mode(&self) -> HairClipMode {
        let mut mode = HairClipMode::Full;
        for g in &self.garments {
            mode = mode.combine(g.hair_mode);
        }
        for p in &self.plates {
            mode = mode.combine(p.hair_mode);
        }
        for a in &self.attachments {
            mode = mode.combine(a.hair_mode);
        }
        mode
    }
}

/// Fully assembled, rigged, and equipped character ready for Bevy 0.20 upload
/// or glTF 2.0 (`.glb`) export.
#[derive(Clone, Debug)]
pub struct EquippedCharacter {
    /// Core generated body, skeleton, sockets, and colliders (with occluded body
    /// triangles already culled).
    pub character: GeneratedCharacter,
    /// Fitted conforming garments and rigid plate armour (all skinned to
    /// `character.skeleton`).
    pub skinned_equipment: Vec<BakedMesh>,
    /// The slot of the wardrobe that made each of `skinned_equipment`, or `None` for one
    /// from an [`EquipmentLoadout`].
    pub equipment_slots: Vec<Option<EquipmentSlot>>,
    /// What each slot of the wardrobe put on, inner slots first.
    pub worn: Vec<WornSlot>,
    /// Live position-based cloth simulation metadata for draped cloaks, skirts, and tabards
    /// (each entry matches a mesh in `skinned_equipment` by `mesh_name`).
    pub simulated_cloth: Vec<ClothSimData>,
    /// Anatomically measured bone-attached cloth collision capsules (oval torso,
    /// pelvis hip-bridge, 2-stage tapered thighs, calves/boots, shoulders/pauldrons).
    pub cloth_colliders: Vec<ClothBoneCollider>,
    /// Fitted rigid socket attachments (parented to bones via `parent_bone`).
    pub rigid_attachments: Vec<FittedAttachment>,
    /// Effective hair clipping mode for downstream hair systems.
    pub hair_clip_mode: HairClipMode,
}

/// Generate a character and fit every item in `loadout` in one deterministic pass.
pub fn assemble_equipped_character(
    pack: &BodyPack,
    spec: &CharacterSpec,
    loadout: &EquipmentLoadout,
) -> Result<EquippedCharacter, EvalError> {
    let occlusion = loadout.combined_occlusion_mask();
    let hair_clip_mode = loadout.combined_hair_clip_mode();
    let character = generate_character(pack, spec, occlusion)?;

    let mut skinned_equipment = Vec::with_capacity(loadout.garments.len() + loadout.plates.len());

    // Sort conforming garments by stacking layer and compute incremental clearance.
    let mut garment_order: Vec<&ConformingGarment> = loadout.garments.iter().collect();
    garment_order.sort_by_key(|g| g.layer);

    let mut max_layer_clearance = 0.0_f32;
    for g in garment_order {
        let layer_clearance = g.layer.default_clearance_m();
        let mesh = fit_conforming_garment(
            g,
            &pack.mesh,
            &character.deformed_canonical_positions,
            layer_clearance,
        );
        max_layer_clearance = max_layer_clearance.max(layer_clearance + g.extra_clearance_m);
        skinned_equipment.push(mesh);
    }

    // Fit rigid plate armour cleanly outside any underlying clothing layer.
    for plate in &loadout.plates {
        let mesh = fit_rigid_plate(
            plate,
            &pack.mesh,
            &character.deformed_canonical_positions,
            &character.skeleton,
            max_layer_clearance,
        );
        skinned_equipment.push(mesh);
    }

    // Fit rigid socket attachments against solved landmark sockets.
    let mut rigid_attachments = Vec::with_capacity(loadout.attachments.len());
    for att in &loadout.attachments {
        if let Some(fitted) = fit_socket_attachment(att, &character.sockets) {
            rigid_attachments.push(fitted);
        }
    }

    Ok(EquippedCharacter {
        character,
        equipment_slots: vec![None; skinned_equipment.len()],
        worn: Vec::new(),
        skinned_equipment,
        simulated_cloth: Vec::new(),
        cloth_colliders: Vec::new(),
        rigid_attachments,
        hair_clip_mode,
    })
}

#[cfg(test)]
mod tests {
    use ashlar_people::build_synthetic_pack;
    use proptest::prelude::*;

    use super::*;

    fn canonical_pack() -> Option<BodyPack> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/people/canonical.bodypack");
        match std::fs::read(path) {
            Ok(bytes) => {
                Some(ashlar_people::decode_body_pack(&bytes).expect("decode canonical pack"))
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => panic!("reading canonical pack: {err}"),
        }
    }

    #[test]
    fn skirt_motion_agrees_across_render_frame_rates() {
        let pack = build_synthetic_pack();
        let equipped = assemble_wardrobe(
            &pack,
            &CharacterSpec::default(),
            &OutfitPreset::Traveler.build(),
            &EquipmentLoadout::default(),
        )
        .expect("traveler");
        let skirt = equipped
            .simulated_cloth
            .iter()
            .find(|c| c.mesh_name == "traveler_coat_skirt")
            .expect("skirt");
        let capsules = rest_cloth_capsules(&equipped.cloth_colliders);
        let wind = glam::Vec3::new(0.95, 0.0, -1.9);
        let mut reference = ClothSimState::new(skirt);
        reference.step(skirt, &skirt.rest_positions, &capsules, wind, 1.0 / 60.0);
        let mut uneven = reference.clone();
        let mut peak = 0.0_f32;
        for pair in 0..60 {
            // Both render schedules cover 1/30 s. The character walks 12 cm/s.
            let advance = |state: &mut ClothSimState, ticks: &[u32]| {
                let mut time = pair * 8;
                for &tick in ticks {
                    time += tick;
                    let shift = glam::Vec3::X * (time as f32 / 240.0 * 0.12);
                    let targets: Vec<_> = skirt.rest_positions.iter().map(|p| *p + shift).collect();
                    let posed: Vec<_> = capsules
                        .iter()
                        .map(|c| WorldCapsule {
                            start: c.start + shift,
                            end: c.end + shift,
                            radius: c.radius,
                        })
                        .collect();
                    state.step(skirt, &targets, &posed, wind, tick as f32 / 240.0);
                }
            };
            advance(&mut reference, &[4, 4]);
            advance(&mut uneven, &[2, 6]);
            for (a, b) in reference.positions.iter().zip(&uneven.positions) {
                peak = peak.max(a.distance(*b));
            }
        }
        assert!(peak < 0.001, "skirt paths differ by {peak:.5} m");
    }

    #[test]
    fn starter_loadout_culls_occluded_body_and_fits_all_archetypes() {
        let pack = build_synthetic_pack();
        let spec = CharacterSpec::default();
        let loadout = EquipmentLoadout {
            garments: vec![
                starter::starter_tunic(&pack),
                starter::starter_trousers(&pack),
            ],
            plates: vec![
                starter::starter_cuirass(),
                starter::starter_pauldron(true),
                starter::starter_pauldron(false),
            ],
            attachments: vec![starter::starter_longsword(), starter::starter_kite_shield()],
        };
        let bare = generate_character(&pack, &spec, BodyRegionMask::NONE).expect("bare");
        let equipped = assemble_equipped_character(&pack, &spec, &loadout).expect("equipped");

        // Occluded skin triangles were culled.
        assert!(equipped.character.body_mesh.indices.len() < bare.body_mesh.indices.len());
        // 2 garments + 3 rigid plates = 5 skinned equipment meshes.
        assert_eq!(equipped.skinned_equipment.len(), 5);
        // Sword + shield mounted to valid skeleton bones.
        assert_eq!(equipped.rigid_attachments.len(), 2);
        for att in &equipped.rigid_attachments {
            assert!((att.parent_bone as usize) < equipped.character.skeleton.bones.len());
            assert!(att.bone_local_translation.is_finite());
            assert!(att.bone_local_rotation.is_finite());
        }
    }

    proptest! {
        #[test]
        fn equipment_fits_cleanly_across_random_phenotypes(seed in any::<u64>()) {
            let pack = build_synthetic_pack();
            let spec = CharacterSpec::random(seed);
            let loadout = EquipmentLoadout {
                garments: vec![starter::starter_tunic(&pack), starter::starter_trousers(&pack)],
                plates: vec![starter::starter_cuirass()],
                attachments: vec![starter::starter_longsword(), starter::starter_kite_shield()],
            };
            let equipped = assemble_equipped_character(&pack, &spec, &loadout).expect("assemble");

            for eq in &equipped.skinned_equipment {
                prop_assert!(!eq.positions.is_empty());
                for p in &eq.positions {
                    prop_assert!(p.is_finite());
                }
                for n in &eq.normals {
                    prop_assert!(n.is_finite());
                    prop_assert!((n.length() - 1.0).abs() < 1e-3);
                }
                for w in &eq.joint_weights {
                    let s: f32 = w.iter().sum();
                    prop_assert!((s - 1.0).abs() < 1e-4);
                }
            }
        }
    }

    #[test]
    fn a_bound_neck_leaves_the_shoulders_uncovered_and_a_collar_covers_them() {
        use ashlar_people::BodyRegion;
        let pack = build_synthetic_pack();
        let spec = CharacterSpec::default();
        let covers = |preset: OutfitPreset| {
            assemble_wardrobe(&pack, &spec, &preset.build(), &EquipmentLoadout::default())
                .expect("assemble wardrobe")
                .worn
                .iter()
                .fold(BodyRegionMask::NONE, |mask, worn| mask.union(worn.covers))
        };
        let robe = covers(OutfitPreset::Robe);
        assert!(robe.contains(BodyRegion::UpperArmL) && robe.contains(BodyRegion::UpperArmR));
        assert!(!robe.contains(BodyRegion::ShoulderL) && !robe.contains(BodyRegion::ShoulderR));
        let gambeson = covers(OutfitPreset::Gambeson);
        assert!(
            gambeson.contains(BodyRegion::ShoulderL) && gambeson.contains(BodyRegion::ShoulderR)
        );
    }

    #[test]
    fn slip_strap_triangles_clear_the_back_of_the_shoulder() {
        let Some(pack) = canonical_pack() else {
            return;
        };
        let mut spec = CharacterSpec::default();
        ashlar_people::AdultBase::Female.apply(&mut spec);
        let outfit = assemble_wardrobe(
            &pack,
            &spec,
            &OutfitPreset::SlipDress.build(),
            &EquipmentLoadout::default(),
        )
        .expect("slip");
        let mesh = outfit
            .skinned_equipment
            .iter()
            .find(|m| m.name == "slip_dress_upper")
            .expect("bodice");
        let profile = BodyProfile::build(
            &pack.mesh,
            &outfit.character.deformed_canonical_positions,
            &outfit.character.skeleton,
        );
        let shoulder = profile.bone_pos(&["upperarm_l"], glam::Vec3::ZERO);
        let body = crate::surface::RaySurface::new(
            &profile,
            BodyRegionMask::TORSO.union(BodyRegionMask::UPPER_ARMS),
        );
        let mut checked = 0;
        for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = [a, b, c].map(|i| mesh.positions[i as usize]);
            let center = (a + b + c) / 3.;
            if center.y < shoulder.y - 0.065
                || center.z > shoulder.z
                || center.x.abs() > shoulder.x.abs() * 0.90
            {
                continue;
            }
            if let Some(hit) = body.radius(center - glam::Vec3::Z * 0.30, glam::Vec3::Z, 0.60) {
                assert!(
                    hit >= 0.299,
                    "shoulder strap triangle sank into skin at {center:?} by {} m",
                    0.30 - hit
                );
                checked += 1;
            }
        }
        assert!(checked > 20, "expected triangles over both shoulders");
    }

    #[test]
    fn keyhole_has_skin_between_two_finished_edges_on_both_adult_bases() {
        let Some(pack) = canonical_pack() else {
            return;
        };
        for base in [
            ashlar_people::AdultBase::Female,
            ashlar_people::AdultBase::Male,
        ] {
            let mut spec = CharacterSpec::default();
            base.apply(&mut spec);
            let wardrobe = OutfitPreset::KeyholeDress.build();
            assert!(wardrobe.combined_occlusion_mask().is_empty());
            let outfit = assemble_wardrobe(&pack, &spec, &wardrobe, &EquipmentLoadout::default())
                .expect("dress");
            let profile = BodyProfile::build(
                &pack.mesh,
                &outfit.character.deformed_canonical_positions,
                &outfit.character.skeleton,
            );
            let upper = outfit
                .skinned_equipment
                .iter()
                .find(|mesh| mesh.name == "keyhole_dress_upper")
                .expect("bodice");
            let bodice = crate::surface::RaySurface::from_mesh(upper);
            let chest = crate::surface::RaySurface::new(
                &profile,
                ashlar_people::BodyRegionMask::TORSO.with(ashlar_people::BodyRegion::Neck),
            );
            let top = profile.bone_pos(&["neck_01"], glam::Vec3::ZERO).y + 0.035;
            let mut transitions = Vec::new();
            for i in 1..80 {
                let y = profile.waist_y() + (top - profile.waist_y()) * i as f32 / 80.;
                let origin = glam::Vec3::new(0.003, y, 0.5);
                if let Some(skin) = chest.radius(origin, glam::Vec3::NEG_Z, 0.7) {
                    let covered = bodice.radius(origin, glam::Vec3::NEG_Z, skin).is_some();
                    if transitions.last() != Some(&covered) {
                        transitions.push(covered);
                    }
                }
            }
            assert_eq!(
                transitions,
                [true, false, true, false],
                "{base:?} centre-front cut"
            );
        }
    }

    #[test]
    fn all_wardrobe_presets_assemble_and_simulate_cleanly() {
        let pack = build_synthetic_pack();
        let spec = CharacterSpec::default();
        for preset in [
            OutfitPreset::Ranger,
            OutfitPreset::Paladin,
            OutfitPreset::Scholar,
            OutfitPreset::Commoner,
            OutfitPreset::Robe,
            OutfitPreset::Traveler,
            OutfitPreset::Gambeson,
            OutfitPreset::Sundress,
            OutfitPreset::SlipDress,
            OutfitPreset::KeyholeDress,
        ] {
            let wardrobe = preset.build();
            let equipped = assemble_wardrobe(&pack, &spec, &wardrobe, &EquipmentLoadout::default())
                .expect("assemble wardrobe");
            assert!(!equipped.skinned_equipment.is_empty());
            // Every piece is known by the slot that made it, and the slots between them
            // hide what the wardrobe hides.
            assert_eq!(
                equipped.equipment_slots.len(),
                equipped.skinned_equipment.len()
            );
            assert!(equipped.equipment_slots.iter().all(Option::is_some));
            let covered = equipped
                .worn
                .iter()
                .fold(BodyRegionMask::NONE, |mask, worn| mask.union(worn.covers));
            assert_eq!(covered, equipped.character.hidden_regions, "{preset:?}");
            assert!(
                !equipped.simulated_cloth.is_empty(),
                "{preset:?} should have simulated cloth panels"
            );

            for eq in &equipped.skinned_equipment {
                assert!(!eq.positions.is_empty(), "{} empty", eq.name);
                assert!(!eq.indices.is_empty(), "{} no tris", eq.name);
                for &p in &eq.positions {
                    assert!(p.is_finite(), "{} non-finite pos", eq.name);
                }
                for &n in &eq.normals {
                    assert!(n.is_finite(), "{} non-finite normal", eq.name);
                }
                for &t in &eq.tangents {
                    assert!(t.is_finite(), "{} non-finite tangent", eq.name);
                }
            }

            let capsules = if equipped.cloth_colliders.is_empty() {
                rest_pose_capsules(&equipped.character.colliders)
            } else {
                rest_cloth_capsules(&equipped.cloth_colliders)
            };
            for cloth in &equipped.simulated_cloth {
                assert!(
                    !cloth.constraints.is_empty(),
                    "{} no constraints",
                    cloth.mesh_name
                );
                let mut state = ClothSimState::new(cloth);
                state.settle_offline(cloth, &capsules, glam::Vec3::new(0.8, 0.0, -1.6), 45);
                let mut moved_any = false;
                for (i, (&p, &rest)) in state
                    .positions
                    .iter()
                    .zip(&cloth.rest_positions)
                    .enumerate()
                {
                    assert!(p.is_finite(), "{} cloth NaN at {i}", cloth.mesh_name);
                    assert!(
                        state.normals[i].is_finite(),
                        "{} cloth normal NaN",
                        cloth.mesh_name
                    );
                    if cloth.pin_weights[i] >= 0.999 {
                        assert!(p.distance(rest) < 1e-5, "pinned vertex drifted");
                    } else if p.distance(rest) > 0.002 {
                        moved_any = true;
                    }
                }
                assert!(
                    moved_any,
                    "{} free cloth vertices did not respond to physics",
                    cloth.mesh_name
                );
            }
        }
    }

    #[test]
    fn the_crew_presets_assemble_with_their_suit_coats_harness_and_boots() {
        let pack = build_synthetic_pack();
        let spec = CharacterSpec::default();
        for (preset, pieces) in [
            (
                OutfitPreset::CrewJumpsuit,
                &[
                    "work_suit_upper",
                    "work_suit_pockets",
                    "work_suit_thigh_pockets",
                ][..],
            ),
            (
                OutfitPreset::CrewHarness,
                &["work_harness", "work_harness_buckle"][..],
            ),
            (
                OutfitPreset::CrewLabCoat,
                &["lab_coat_upper", "lab_coat_skirt"][..],
            ),
            (
                OutfitPreset::CrewDutyJacket,
                &["duty_jacket_upper", "duty_jacket_collar"][..],
            ),
        ] {
            let equipped =
                assemble_wardrobe(&pack, &spec, &preset.build(), &EquipmentLoadout::default())
                    .expect("a crew preset assembles");
            for name in pieces {
                assert!(
                    equipped.skinned_equipment.iter().any(|m| m.name == *name),
                    "{preset:?} has no {name}"
                );
            }
            let covered = equipped
                .worn
                .iter()
                .fold(BodyRegionMask::NONE, |mask, worn| mask.union(worn.covers));
            assert_eq!(covered, equipped.character.hidden_regions, "{preset:?}");
            for mesh in &equipped.skinned_equipment {
                assert!(!mesh.indices.is_empty(), "{} has no triangles", mesh.name);
                assert!(
                    mesh.positions.iter().all(|p| p.is_finite()),
                    "{}",
                    mesh.name
                );
                for w in &mesh.joint_weights {
                    assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-3, "{}", mesh.name);
                }
            }
        }
        // Over a suit, a coat's sleeve stands off the suit's.
        let coat = assemble_wardrobe(
            &pack,
            &spec,
            &OutfitPreset::CrewLabCoat.build(),
            &EquipmentLoadout::default(),
        )
        .expect("a coat");
        let reach = |name: &str| {
            coat.skinned_equipment
                .iter()
                .find(|m| m.name == name)
                .expect("a piece")
                .positions
                .iter()
                .map(|p| p.x.abs())
                .fold(0.0_f32, f32::max)
        };
        assert!(reach("lab_coat_upper") > reach("work_suit_upper"));
    }

    #[test]
    fn paladin_belt_encloses_the_plate_and_follows_its_joint() {
        let pack = build_synthetic_pack();
        for seed in [3, 11, 37] {
            let equipped = assemble_wardrobe(
                &pack,
                &CharacterSpec::random(seed),
                &OutfitPreset::Paladin.build(),
                &EquipmentLoadout::default(),
            )
            .expect("paladin");
            let mesh = |name| {
                equipped
                    .skinned_equipment
                    .iter()
                    .find(|m| m.name == name)
                    .expect("piece")
            };
            let plate = mesh("plate_cuirass");
            let belt = mesh("leather_belt");
            let low = belt
                .positions
                .iter()
                .map(|p| p.y)
                .fold(f32::INFINITY, f32::min);
            let high = belt
                .positions
                .iter()
                .map(|p| p.y)
                .fold(f32::NEG_INFINITY, f32::max);
            let points: Vec<_> = plate
                .positions
                .iter()
                .filter(|p| (low..=high).contains(&p.y))
                .collect();
            assert!(
                points.len() >= 3,
                "plate must cross the belt around its waist"
            );
            // The first row is the inner edge. Each vertical edge plane faces outward.
            let bottom: Vec<_> = belt
                .positions
                .iter()
                .take_while(|p| (p.y - low).abs() < 1e-5)
                .collect();
            assert!(bottom.len() > 3);
            for pair in bottom.windows(2) {
                let outward =
                    glam::Vec3::new(pair[0].z - pair[1].z, 0.0, pair[1].x - pair[0].x).normalize();
                for p in &points {
                    assert!((**p - *pair[0]).dot(outward) < -0.001);
                }
            }
            for part in [belt, mesh("belt_buckle")] {
                assert!(
                    part.joint_indices
                        .iter()
                        .all(|ids| ids[0] == plate.joint_indices[0][0])
                );
                assert!(part.joint_weights.iter().all(|w| w[0] > 0.999));
            }
        }
    }

    #[test]
    fn canonical_traveler_hem_stays_quiet_in_a_steady_breeze() {
        let Some(pack) = canonical_pack() else { return };
        let dressed = assemble_wardrobe(
            &pack,
            &CharacterSpec::default(),
            &OutfitPreset::Traveler.build(),
            &EquipmentLoadout::default(),
        )
        .expect("traveler");
        let skirt = dressed
            .simulated_cloth
            .iter()
            .find(|c| c.mesh_name == "traveler_coat_skirt")
            .expect("skirt");
        let capsules = rest_cloth_capsules(&dressed.cloth_colliders);
        let wind = glam::Vec3::new(0.95, 0.0, -1.9);
        let mut state = ClothSimState::new(skirt);
        state.settle_offline(skirt, &capsules, wind, 90);
        let mut earlier = state.positions.clone();
        let mut previous = earlier.clone();
        let mut jitter = 0.0_f32;
        for frame in 0..90 {
            state.step(skirt, &skirt.rest_positions, &capsules, wind, 1.0 / 60.0);
            if frame > 0 {
                for (i, &now) in state.positions.iter().enumerate() {
                    // High-frequency reversals move the middle frame away from its neighbours' midpoint.
                    jitter = jitter.max(previous[i].distance(earlier[i].midpoint(now)));
                }
            }
            earlier.copy_from_slice(&previous);
            previous.copy_from_slice(&state.positions);
        }
        assert!(jitter < 0.001, "settled skirt jumps by {jitter:.5} m");
    }

    #[test]
    fn robe_fits_the_belt_inside_the_cuffs_and_keeps_its_waist_in_motion() {
        let Some(pack) = canonical_pack() else { return };
        let mut spec = CharacterSpec::default();
        ashlar_people::AdultBase::Female.apply(&mut spec);
        let wardrobe = OutfitPreset::Robe.build();
        let robe =
            assemble_wardrobe(&pack, &spec, &wardrobe, &EquipmentLoadout::default()).expect("robe");
        let no_cuffs = WardrobeSpec {
            jacket: Some(JacketPattern {
                sleeve_length: 0.25,
                ..JacketPattern::robe()
            }),
            ..wardrobe
        };
        let short = assemble_wardrobe(&pack, &spec, &no_cuffs, &EquipmentLoadout::default())
            .expect("short sleeves");
        let belt_width = |eq: &EquippedCharacter| {
            eq.skinned_equipment
                .iter()
                .find(|m| m.name == "leather_belt")
                .expect("belt")
                .positions
                .iter()
                .map(|p| p.x.abs())
                .fold(0., f32::max)
        };
        assert!(
            (belt_width(&robe) - belt_width(&short)).abs() < 0.002,
            "cuff changed the waist measurement"
        );
        let cloth = &robe.simulated_cloth[0];
        let mut settled = ClothSimState::new(cloth);
        settled.settle_offline(
            cloth,
            &rest_cloth_capsules(&robe.cloth_colliders),
            glam::Vec3::ZERO,
            55,
        );
        let waist = cloth.rest_positions[0].y;
        for (&p, &target) in settled.positions.iter().zip(&cloth.rest_positions) {
            if target.y > waist - 0.06 {
                assert!(
                    p.distance(target) < 0.012,
                    "proxy displaced waist by {} m",
                    p.distance(target)
                );
            }
        }
    }

    #[test]
    fn adult_bases_have_distinct_proportions_and_a_continuous_plate_front() {
        use ashlar_people::{AdultBase, BodyRegion};
        let Some(pack) = canonical_pack() else { return };

        // Intersect front-facing rays with the actual triangles of each dressed character.
        let front_z = |mesh: &BakedMesh, x: f32, y: f32| {
            mesh.indices
                .as_chunks::<3>()
                .0
                .iter()
                .filter_map(|tri| {
                    let [origin, second, third] = tri.map(|i| mesh.positions[i as usize]);
                    let (ab, ac) = (second - origin, third - origin);
                    let offset = glam::Vec2::new(x - origin.x, y - origin.y);
                    let det = ab.truncate().perp_dot(ac.truncate());
                    if det.abs() < 1e-10 {
                        return None;
                    }
                    let u = offset.perp_dot(ac.truncate()) / det;
                    let v = ab.truncate().perp_dot(offset) / det;
                    (u >= -1e-5 && v >= -1e-5 && u + v <= 1.00001)
                        .then_some(origin.z + u * ab.z + v * ac.z)
                })
                .reduce(f32::max)
                .expect("covered chest")
        };

        let ratios = [AdultBase::Male, AdultBase::Female].map(|base| {
            let mut spec = CharacterSpec::default();
            base.apply(&mut spec);
            spec.phenotype.height_m = 1.75;
            let equipped = assemble_wardrobe(
                &pack,
                &spec,
                &OutfitPreset::Paladin.build(),
                &EquipmentLoadout::default(),
            )
            .expect("paladin");
            let profile = BodyProfile::build(
                &pack.mesh,
                &equipped.character.deformed_canonical_positions,
                &equipped.character.skeleton,
            );
            let width = |mask| {
                let (lo, hi) = profile.region_bounds(mask).expect("body region");
                hi.x - lo.x
            };
            let part = |name| {
                equipped
                    .skinned_equipment
                    .iter()
                    .find(|mesh| mesh.name == name)
                    .expect("paladin layer")
            };
            let plate = part("plate_cuirass");
            let lining = part("quilted_gambeson_upper");
            let waist = profile.waist_y();
            for level in [0.32, 0.50, 0.68] {
                let y = waist + (profile.collar_y() - waist) * level;
                let mut previous = front_z(plate, 0.0, y);
                for x in [0.035, 0.070, 0.100] {
                    let depth = front_z(plate, x, y);
                    assert!(
                        previous > depth,
                        "{base:?} chest peaks off-center at ({x}, {y})"
                    );
                    assert!(
                        depth > front_z(lining, x, y),
                        "{base:?} padding protrudes at ({x}, {y})"
                    );
                    previous = depth;
                }
            }
            width(BodyRegion::ShoulderL.bit().with(BodyRegion::ShoulderR))
                / width(BodyRegion::Pelvis.bit())
        });
        assert!(
            ratios[0] > ratios[1] + 0.06,
            "shoulder-to-hip ratios at the same height: {ratios:?}"
        );
    }

    #[test]
    fn canonical_garment_triangles_stay_on_their_uv_chart() {
        let Some(pack) = canonical_pack() else { return };
        let mut spec = CharacterSpec::default();
        spec.phenotype.shoulder_width = 0.85;
        spec.phenotype.muscle = 0.72;
        let equipped = assemble_wardrobe(
            &pack,
            &spec,
            &OutfitPreset::Ranger.build(),
            &EquipmentLoadout::default(),
        )
        .expect("ranger");
        for name in ["quilted_gambeson_upper", "wool_trousers"] {
            let mesh = equipped
                .skinned_equipment
                .iter()
                .find(|m| m.name == name)
                .expect("garment");
            for tri in mesh.indices.as_chunks::<3>().0 {
                let u = tri.map(|i| mesh.uvs[i as usize].x);
                let span = u[0].max(u[1]).max(u[2]) - u[0].min(u[1]).min(u[2]);
                assert!(span < 0.5, "{name} triangle spans {span} UV repeats");
            }
        }
    }

    #[test]
    fn missing_recipe_identifies_the_slot_and_requested_key() {
        let mut wardrobe = OutfitPreset::Paladin.build();
        wardrobe
            .custom_slots
            .insert(EquipmentSlot::Armor, "armor:missing".into());
        let result = assemble_wardrobe(
            &build_synthetic_pack(),
            &CharacterSpec::default(),
            &wardrobe,
            &EquipmentLoadout::default(),
        );
        assert!(matches!(
            result,
            Err(WardrobeError::UnknownRecipe {
                slot: EquipmentSlot::Armor,
                key
            }) if key == "armor:missing"
        ));
    }

    /// Every wardrobe saved in the repository still reads and names registered recipes.
    #[test]
    fn saved_portrait_wardrobes_deserialize() {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/people/portraits");
        let mut read = 0;
        for entry in std::fs::read_dir(&dir).expect("portraits directory") {
            let path = entry.expect("entry").path();
            if !path.to_string_lossy().ends_with("-wardrobe.json") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("readable");
            let wardrobe: WardrobeSpec = serde_json::from_str(&text)
                .unwrap_or_else(|err| panic!("{}: {err}", path.display()));
            assemble_wardrobe(
                &build_synthetic_pack(),
                &CharacterSpec::default(),
                &wardrobe,
                &EquipmentLoadout::default(),
            )
            .unwrap_or_else(|err| panic!("{}: {err}", path.display()));
            read += 1;
        }
        assert!(read >= 3, "found {read} saved wardrobes");
    }

    #[test]
    fn hands_slot_stacks_with_armor_and_an_emptied_slot_is_cleared() {
        let pack = build_synthetic_pack();
        let spec = CharacterSpec::default();
        let mut wardrobe = OutfitPreset::Paladin.build();
        wardrobe.hands = HandStyle::TrainingGloves;
        // An empty key clears the slot even though the preset has a cloak.
        wardrobe
            .custom_slots
            .insert(EquipmentSlot::Cloak, String::new());

        let equipped = assemble_wardrobe(&pack, &spec, &wardrobe, &EquipmentLoadout::default())
            .expect("wardrobe");
        assert!(
            equipped
                .skinned_equipment
                .iter()
                .any(|m| m.name == "plate_cuirass"),
            "armor should remain active alongside hands"
        );
        assert!(
            equipped
                .skinned_equipment
                .iter()
                .any(|m| m.name == "training_gloves"),
            "hands slot should build training_gloves"
        );
        assert!(
            !equipped
                .skinned_equipment
                .iter()
                .any(|m| m.name.contains("cloak")),
            "an empty Cloak key must clear the preset's cloak"
        );

        // Verify custom_slots clearing footwear updates covered_by & leg tucking consistently.
        let mut no_boots = OutfitPreset::Commoner.build();
        no_boots
            .custom_slots
            .insert(EquipmentSlot::Footwear, String::new());
        assert!(!no_boots.has_shafted_footwear());
        assert!(
            !no_boots
                .covered_by(EquipmentSlot::Footwear)
                .contains(ashlar_people::BodyRegion::Feet)
        );
        assert!(
            !no_boots
                .covered_by(EquipmentSlot::Legs)
                .contains(ashlar_people::BodyRegion::ShinL)
        );
    }

    #[test]
    fn custom_registry_recipe_extends_wardrobe_slot() {
        struct CustomBannerBuilder;
        impl EquipmentPartBuilder for CustomBannerBuilder {
            fn build(&self, ctx: &EquipmentBuildContext<'_>) -> TailoredOutput {
                let mat = tailor::make_material_binding(
                    "cloth:custom_banner",
                    ctx.wardrobe.cloak_dye,
                    Some(ctx.wardrobe.trim_color),
                    0.0,
                    0.85,
                    0.1,
                );
                tailor::build_cloak_over_surface(
                    "custom_guild_cloak",
                    ctx.profile,
                    tailor::CloakCut::HalfCape,
                    ctx.under_clearance_m,
                    false,
                    mat,
                    ctx.wardrobe.metal.material_binding(None, 0.1),
                    tailor::CapePattern::for_cut(tailor::CloakCut::HalfCape),
                    None,
                )
            }
        }

        let pack = build_synthetic_pack();
        let spec = CharacterSpec::default();
        let mut reg = EquipmentRegistry::with_builtins();
        reg.register(
            EquipmentSlot::Cloak,
            "guild:custom_cape",
            Box::new(CustomBannerBuilder),
        );

        let mut wardrobe = OutfitPreset::Commoner.build();
        wardrobe
            .custom_slots
            .insert(EquipmentSlot::Cloak, "guild:custom_cape".into());

        let equipped = reg
            .assemble_wardrobe(&pack, &spec, &wardrobe, &EquipmentLoadout::default())
            .expect("custom assemble");
        assert!(
            equipped
                .skinned_equipment
                .iter()
                .any(|m| m.name == "custom_guild_cloak")
        );
        assert!(
            equipped
                .simulated_cloth
                .iter()
                .any(|c| c.mesh_name == "custom_guild_cloak")
        );
    }
}
