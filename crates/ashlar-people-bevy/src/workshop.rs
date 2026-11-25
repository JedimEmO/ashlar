//! Making a person from a recipe, in one call.
//!
//! A person is a body, a skin, eyes, lashes, brows, hair, a beard and clothes, each with
//! its own maps, and all of it fitted to that one body. [`PeopleWorkshop`] holds what is
//! shared between people, the body pack, the skin bake's cache, the wardrobe and the
//! fabric catalogue, and [`PeopleWorkshop::spawn`] makes one person and spawns them.

use ashlar_people::{CharacterSpec, EvalError, MHPack};
use ashlar_people_skin::{
    CanonicalSkinCache, HairStyle, MaterialSynthCatalog, PortraitMeshes, generate_beard_card_atlas,
    generate_beard_texture, generate_eye_texture, generate_eyebrow_texture,
    generate_eyelash_texture, generate_hair_card_atlas, generate_hair_textures,
    generate_skin_textures_cached,
};
use ashlar_people_wardrobe::{EquipmentLoadout, EquipmentRegistry, WardrobeSpec};
use bevy::{ecs::system::SystemParam, mesh::skinning::SkinnedMeshInverseBindposes, prelude::*};

use crate::{
    CharacterMaterialStores, CharacterRenderAssets, ClothMaterial, EyeMaterial, HairMaterial,
    SkinMaterial, SpawnedCharacter, spawn_equipped_character_styled,
};

/// How large a person's maps are baked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeopleDetail {
    /// Side of the skin maps in pixels. One cache is built at this size for everyone.
    pub skin: u32,
    /// Side of the eye map.
    pub eye: u32,
    /// Side of the lash, brow, hair and beard maps.
    pub hair: u32,
    /// Side of the hair-card and beard-card atlases.
    pub cards: u32,
    /// Side of each garment's maps.
    pub garments: u32,
    /// Whether the face keeps all its expression shapes or only the two that blink.
    /// The shapes are a table of every vertex of the body for each one.
    pub expressions: bool,
    /// Whether skirts and cloaks are simulated each frame or only skinned.
    pub cloth: bool,
    /// Whether the small parts cast shadows. See [`crate::ThinShadows`].
    pub small_shadows: bool,
}

impl PeopleDetail {
    /// For a face that fills the frame.
    pub const PORTRAIT: Self = Self {
        skin: 4096,
        eye: 1024,
        hair: 512,
        cards: 1024,
        garments: 1024,
        expressions: true,
        cloth: true,
        small_shadows: true,
    };
    /// For people met in a street, a few metres off.
    pub const STREET: Self = Self {
        skin: 1024,
        eye: 256,
        hair: 256,
        cards: 512,
        garments: 256,
        expressions: false,
        cloth: false,
        small_shadows: false,
    };
}

/// What is shared between every person a game makes.
#[derive(Resource)]
pub struct PeopleWorkshop {
    pack: MHPack,
    skin_cache: CanonicalSkinCache,
    wardrobe: EquipmentRegistry,
    fabrics: MaterialSynthCatalog,
    detail: PeopleDetail,
}

impl PeopleWorkshop {
    /// Sets up a workshop over a body pack. Building the skin cache takes a moment.
    #[must_use]
    pub fn new(pack: MHPack, detail: PeopleDetail) -> Self {
        Self {
            skin_cache: CanonicalSkinCache::build(&pack.mesh, detail.skin),
            pack,
            wardrobe: EquipmentRegistry::with_builtins(),
            fabrics: MaterialSynthCatalog::with_builtins(),
            detail,
        }
    }

    /// Makes the person a recipe describes and spawns them at `transform`.
    ///
    /// The person's root carries a [`crate::PersonRig`], which is what clips are
    /// retargeted against.
    pub fn spawn(
        &self,
        commands: &mut Commands,
        stores: &mut CharacterMaterialStores<'_>,
        spec: &CharacterSpec,
        hair: HairStyle,
        wardrobe: &WardrobeSpec,
        transform: Transform,
    ) -> Result<SpawnedCharacter, EvalError> {
        let mut equipped = self.wardrobe.assemble_wardrobe(
            &self.pack,
            spec,
            wardrobe,
            &EquipmentLoadout::default(),
        )?;
        if !self.detail.expressions {
            equipped
                .character
                .body_mesh
                .morph_targets
                .retain(|shape| shape.name.starts_with("eyeBlink"));
        }
        let look = &spec.appearance;
        let detail = self.detail;
        let skin = generate_skin_textures_cached(
            &self.skin_cache,
            look,
            equipped.character.eyes,
            spec.phenotype.age,
            spec.seed,
        );
        let eye = generate_eye_texture(look, detail.eye);
        let lashes = generate_eyelash_texture(look, detail.hair);
        let brows = generate_eyebrow_texture(look, detail.hair);
        let hair_maps = generate_hair_textures(look, detail.hair);
        let beard = generate_beard_texture(look, detail.hair);
        let hair_cards = generate_hair_card_atlas(look, detail.cards);
        let beard_cards = generate_beard_card_atlas(look, detail.cards);
        let portrait = PortraitMeshes::build(
            &equipped.character,
            &self.pack.mesh,
            hair,
            equipped.hair_clip_mode,
        );
        let assets = CharacterRenderAssets {
            skin_textures: Some(&skin),
            soft_hair_edges: true,
            simulate_cloth: detail.cloth,
            garment_map_size: detail.garments,
            standard_materials_only: false,
            eye_texture: Some(&eye),
            eye_mesh: portrait.eyes.as_ref(),
            eyelash_texture: Some(&lashes),
            eyelash_mesh: portrait.lashes.as_ref(),
            tear_meniscus_mesh: portrait.tears.as_ref(),
            eyebrow_texture: Some(&brows),
            eyebrow_mesh: Some(&portrait.brows),
            hair_textures: Some(&hair_maps),
            hair_mesh: portrait.hair.as_ref(),
            hair_card_textures: Some(&hair_cards),
            hair_cards_mesh: portrait.hair_cards.as_ref(),
            beard_textures: Some(&beard),
            beard_mesh: portrait.beard.as_ref(),
            beard_card_textures: Some(&beard_cards),
            beard_cards_mesh: portrait.beard_cards.as_ref(),
            material_catalog: Some(&self.fabrics),
        };
        let spawned =
            spawn_equipped_character_styled(commands, stores, &equipped, &assets, transform);
        if !detail.small_shadows {
            commands.entity(spawned.root).insert(crate::ThinShadows);
        }
        Ok(spawned)
    }
}

/// Every asset store a person's meshes, maps and materials go into, as one system parameter.
#[derive(SystemParam)]
pub struct PeopleStores<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    images: ResMut<'w, Assets<Image>>,
    standard: ResMut<'w, Assets<StandardMaterial>>,
    skin: ResMut<'w, Assets<SkinMaterial>>,
    hair: ResMut<'w, Assets<HairMaterial>>,
    eye: ResMut<'w, Assets<EyeMaterial>>,
    cloth: ResMut<'w, Assets<ClothMaterial>>,
    inverse_bindposes: ResMut<'w, Assets<SkinnedMeshInverseBindposes>>,
}

impl PeopleStores<'_> {
    /// The stores, borrowed for one [`PeopleWorkshop::spawn`].
    pub fn stores(&mut self) -> CharacterMaterialStores<'_> {
        CharacterMaterialStores {
            meshes: &mut self.meshes,
            images: &mut self.images,
            standard: &mut self.standard,
            skin: &mut self.skin,
            hair: &mut self.hair,
            eye: &mut self.eye,
            cloth: &mut self.cloth,
            inverse_bindposes: &mut self.inverse_bindposes,
        }
    }
}
