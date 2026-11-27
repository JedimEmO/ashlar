//! Making a person from a recipe, in one call.
//!
//! A person is a body, a skin, eyes, lashes, brows, hair, a beard and clothes, each with
//! its own maps, and all of it fitted to that one body. [`PeopleWorkshop`] holds what is
//! shared between people, the body pack, the skin bake's cache, the wardrobe and the
//! fabric catalogue, and [`PeopleWorkshop::spawn`] makes one person and spawns them.

use ashlar_people::{
    BodyPack, BodyRegionMask, CharacterSpec, EvalError, GeneratedCharacter, HairClipMode,
    generate_character_with_head,
};
use ashlar_people_bevy::PeopleStores;
use ashlar_people_skin::{
    CanonicalSkinCache, HairStyle, HairTextureSet, MaterialSynthCatalog, PortraitMeshes, RgbaImage,
    SkinTextureSet, generate_beard_card_atlas, generate_beard_texture, generate_eye_texture,
    generate_eyebrow_texture, generate_eyelash_texture, generate_hair_card_atlas,
    generate_hair_textures, generate_skin_textures_cached,
};
use ashlar_people_wardrobe::{
    EquipmentLoadout, EquipmentRegistry, EquippedCharacter, WardrobeSpec,
};
use bevy::prelude::*;

use crate::{
    CharacterMaterialStores, CharacterRenderAssets, SpawnedCharacter,
    spawn_equipped_character_styled,
};

/// How large a person's maps are baked.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each is a saving that can be taken or left without the others"
)]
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
    /// Whether a cooked person's small parts and hair cards are drawn only near.
    /// See [`crate::near_only`].
    pub near_parts: bool,
    /// Whether each file holds the pieces a person is drawn with past street detail, at
    /// the mid and the far level. See [`crate::DISTANT_LEVELS`].
    pub distant: bool,
    /// Whether a head keeps its own skin colour map, at [`Self::skin`], where its skin is
    /// otherwise drawn in the body's. The body's normal and roughness maps serve it either
    /// way, since both are laid out on the one atlas.
    pub head_maps: bool,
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
        near_parts: false,
        distant: false,
        head_maps: false,
    };
    /// For a head cooked for close-ups beside a person cooked at [`Self::STREET`]: the
    /// face keeps its shapes, the eyes and the hair have portrait maps, and the skin has a
    /// colour map of its own, the street body's size, over the body's normal and roughness
    /// maps. At twice the side a close-up's skin looks no sharper: the bake paints nothing
    /// finer than the street's maps hold. A head cooked at it has no pieces for further
    /// off and is drawn near only.
    pub const CLOSE_UP: Self = Self {
        skin: 1024,
        garments: 256,
        cloth: false,
        head_maps: true,
        ..Self::PORTRAIT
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
        near_parts: true,
        distant: true,
        head_maps: false,
    };
}

/// What is shared between every person a game makes.
#[derive(Resource)]
pub struct PeopleWorkshop {
    pack: BodyPack,
    skin_cache: CanonicalSkinCache,
    wardrobe: EquipmentRegistry,
    fabrics: MaterialSynthCatalog,
    detail: PeopleDetail,
    shapes: Option<Vec<String>>,
}

impl PeopleWorkshop {
    /// Sets up a workshop over a body pack. Building the skin cache takes a moment.
    #[must_use]
    pub fn new(pack: BodyPack, detail: PeopleDetail) -> Self {
        Self {
            skin_cache: CanonicalSkinCache::build(&pack.mesh, detail.skin),
            pack,
            wardrobe: EquipmentRegistry::with_builtins(),
            fabrics: MaterialSynthCatalog::with_builtins(),
            detail,
            shapes: None,
        }
    }

    /// Keeps only the face's shapes named in `shapes` where the detail keeps the face's
    /// shapes at all, and the two that blink in any case: what a game's expressions move,
    /// and no more.
    #[must_use]
    pub fn keeping_shapes(mut self, shapes: &[&str]) -> Self {
        self.shapes = Some(shapes.iter().map(|&shape| shape.to_owned()).collect());
        self
    }

    /// The detail people are made at.
    #[must_use]
    pub const fn detail(&self) -> PeopleDetail {
        self.detail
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
        let equipped = self.dress(spec, wardrobe)?;
        let maps = self.maps(&equipped);
        let head = Head {
            maps: &maps,
            hair,
            clip: equipped.hair_clip_mode,
        };
        Ok(self.spawn_dressed(commands, stores, &equipped, Some(&head), transform))
    }

    /// The body `spec` describes, fitted with `wardrobe`, with as many of the face's
    /// shapes as the detail keeps.
    pub(crate) fn dress(
        &self,
        spec: &CharacterSpec,
        wardrobe: &WardrobeSpec,
    ) -> Result<EquippedCharacter, EvalError> {
        let mut equipped = self.wardrobe.assemble_wardrobe(
            &self.pack,
            spec,
            wardrobe,
            &EquipmentLoadout::default(),
        )?;
        self.keep_expressions(&mut equipped.character);
        Ok(equipped)
    }

    /// The body `body` describes, bare, with the head of the person `head` describes on
    /// it, as [`ashlar_people::generate_character_with_head`] puts it there.
    pub(crate) fn bare_with_head(
        &self,
        body: &CharacterSpec,
        head: &CharacterSpec,
        bare: &WardrobeSpec,
    ) -> Result<EquippedCharacter, EvalError> {
        let mut equipped = self.dress(body, bare)?;
        if head != body {
            equipped.character =
                generate_character_with_head(&self.pack, body, head, BodyRegionMask::NONE)?;
            self.keep_expressions(&mut equipped.character);
        }
        Ok(equipped)
    }

    /// Drops the face's shapes the detail does not keep, from the skin and from the
    /// teeth and the tongue.
    fn keep_expressions(&self, character: &mut GeneratedCharacter) {
        let kept = |name: &str| {
            name.starts_with("eyeBlink")
                || (self.detail.expressions
                    && self
                        .shapes
                        .as_ref()
                        .is_none_or(|shapes| shapes.iter().any(|shape| shape == name)))
        };
        character
            .body_mesh
            .morph_targets
            .retain(|shape| kept(&shape.name));
        for part in &mut character.aux_meshes {
            part.morph_targets.retain(|shape| kept(&shape.name));
        }
    }

    /// The strictest way the slots `wardrobe` fills clip the hair: the cut of hair a body
    /// needs to wear it.
    ///
    /// # Errors
    ///
    /// [`EvalError::UnknownEquipmentRecipe`] for a slot whose recipe is not registered.
    pub fn hair_clip_mode(&self, wardrobe: &WardrobeSpec) -> Result<HairClipMode, EvalError> {
        self.wardrobe.hair_clip_mode(wardrobe)
    }

    /// The maps of a person's skin, eyes and hair, at the workshop's detail.
    pub(crate) fn maps(&self, equipped: &EquippedCharacter) -> PersonMaps {
        let spec = &equipped.character.spec;
        let look = &spec.appearance;
        let detail = self.detail;
        PersonMaps {
            skin: generate_skin_textures_cached(
                &self.skin_cache,
                look,
                equipped.character.eyes,
                spec.phenotype.age,
                spec.seed,
            ),
            eye: generate_eye_texture(look, detail.eye),
            lashes: generate_eyelash_texture(look, detail.hair),
            brows: generate_eyebrow_texture(look, detail.hair),
            hair: generate_hair_textures(look, detail.hair),
            beard: generate_beard_texture(look, detail.hair),
            hair_cards: generate_hair_card_atlas(look, detail.cards),
            beard_cards: generate_beard_card_atlas(look, detail.cards),
        }
    }

    /// Spawns a dressed body. With no `head` the body is drawn plain and has no face,
    /// eyes or hair: what is wanted of it then is what it wears.
    pub(crate) fn spawn_dressed(
        &self,
        commands: &mut Commands,
        stores: &mut CharacterMaterialStores<'_>,
        equipped: &EquippedCharacter,
        head: Option<&Head<'_>>,
        transform: Transform,
    ) -> SpawnedCharacter {
        let detail = self.detail;
        let portrait = head.map(|head| {
            PortraitMeshes::build(&equipped.character, &self.pack.mesh, head.hair, head.clip)
        });
        let maps = head.map(|head| head.maps);
        let assets = CharacterRenderAssets {
            skin_textures: maps.map(|maps| &maps.skin),
            soft_hair_edges: true,
            simulate_cloth: detail.cloth,
            garment_map_size: detail.garments,
            standard_materials_only: false,
            eye_texture: maps.map(|maps| &maps.eye),
            eye_mesh: portrait.as_ref().and_then(|p| p.eyes.as_ref()),
            eyelash_texture: maps.map(|maps| &maps.lashes),
            eyelash_mesh: portrait.as_ref().and_then(|p| p.lashes.as_ref()),
            tear_meniscus_mesh: portrait.as_ref().and_then(|p| p.tears.as_ref()),
            eyebrow_texture: maps.map(|maps| &maps.brows),
            eyebrow_mesh: portrait.as_ref().map(|p| &p.brows),
            hair_textures: maps.map(|maps| &maps.hair),
            hair_mesh: portrait.as_ref().and_then(|p| p.hair.as_ref()),
            hair_card_textures: maps.map(|maps| &maps.hair_cards),
            hair_cards_mesh: portrait.as_ref().and_then(|p| p.hair_cards.as_ref()),
            beard_textures: maps.map(|maps| &maps.beard),
            beard_mesh: portrait.as_ref().and_then(|p| p.beard.as_ref()),
            beard_card_textures: maps.map(|maps| &maps.beard_cards),
            beard_cards_mesh: portrait.as_ref().and_then(|p| p.beard_cards.as_ref()),
            material_catalog: Some(&self.fabrics),
        };
        let spawned =
            spawn_equipped_character_styled(commands, stores, equipped, &assets, transform);
        if !detail.small_shadows {
            commands.entity(spawned.root).insert(crate::ThinShadows);
        }
        spawned
    }
}

/// The maps of one person's skin, eyes and hair.
pub(crate) struct PersonMaps {
    skin: SkinTextureSet,
    eye: RgbaImage,
    lashes: RgbaImage,
    brows: RgbaImage,
    hair: HairTextureSet,
    beard: HairTextureSet,
    hair_cards: HairTextureSet,
    beard_cards: HairTextureSet,
}

/// What is wanted of a person's head when they are spawned: their maps, their hair and
/// how it is clipped.
pub(crate) struct Head<'a> {
    pub(crate) maps: &'a PersonMaps,
    pub(crate) hair: HairStyle,
    pub(crate) clip: HairClipMode,
}

/// The stores, borrowed for one [`PeopleWorkshop::spawn`].
pub fn stores_of<'a>(stores: &'a mut PeopleStores<'_>) -> CharacterMaterialStores<'a> {
    CharacterMaterialStores {
        meshes: &mut stores.meshes,
        images: &mut stores.images,
        standard: &mut stores.standard,
        skin: &mut stores.skin,
        hair: &mut stores.hair,
        eye: &mut stores.eye,
        cloth: &mut stores.cloth,
        inverse_bindposes: &mut stores.inverse_bindposes,
    }
}
