//! Pure-Rust workshop holding shared baking state (`BodyPack`, `CanonicalSkinCache`,
//! `EquipmentRegistry`, `MaterialSynthCatalog`, and `PeopleDetail`).

use ashlar_people::{
    BodyPack, BodyRegionMask, CharacterSpec, GeneratedCharacter, HairClipMode,
    generate_character_with_head,
};
use ashlar_people_skin::{CanonicalSkinCache, MaterialSynthCatalog};
use ashlar_people_wardrobe::{
    EquipmentLoadout, EquipmentRegistry, EquippedCharacter, WardrobeError, WardrobeSpec,
};

/// How large a person's maps are baked and which detail features are cooked.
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
    pub expressions: bool,
    /// Whether skirts and cloaks are marked as live simulated cloth (rejected by offline cook).
    pub cloth: bool,
    /// Whether small parts cast shadows.
    pub small_shadows: bool,
    /// Whether a cooked person's small parts and hair cards are drawn only near.
    pub near_parts: bool,
    /// Whether each file holds the mid and far vertex-colored distant LOD pieces.
    pub distant: bool,
    /// Whether a head keeps its own skin colour map (at [`Self::skin`]) over the body's
    /// normal and roughness maps.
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

    /// For a head cooked for close-ups beside a person cooked at [`Self::STREET`].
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

/// Shared pure-Rust cooking context over a [`BodyPack`], skin cache, wardrobe registry,
/// and `ashlar-material` fabric library. Zero Bevy dependencies.
pub struct PeopleWorkshop {
    pub(crate) pack: BodyPack,
    pub(crate) skin_cache: CanonicalSkinCache,
    pub(crate) wardrobe: EquipmentRegistry,
    pub(crate) fabrics: MaterialSynthCatalog,
    pub(crate) detail: PeopleDetail,
    pub(crate) shapes: Option<Vec<String>>,
}

impl PeopleWorkshop {
    /// Sets up a pure-Rust cooking workshop over `pack` at `detail`.
    #[must_use]
    pub fn new(pack: BodyPack, detail: PeopleDetail) -> Self {
        let skin_cache = CanonicalSkinCache::build_for_pack(&pack, detail.skin);
        Self {
            pack,
            skin_cache,
            wardrobe: EquipmentRegistry::with_builtins(),
            fabrics: MaterialSynthCatalog::with_builtins(),
            detail,
            shapes: None,
        }
    }

    /// Keeps only the face's shapes named in `shapes` where the detail keeps expressions,
    /// always keeping the blink morphs.
    #[must_use]
    pub fn keeping_shapes(mut self, shapes: &[&str]) -> Self {
        self.shapes = Some(shapes.iter().map(|&shape| shape.to_owned()).collect());
        self
    }

    /// Mutable access to register custom garment recipes on the workshop's [`EquipmentRegistry`].
    pub fn wardrobe_mut(&mut self) -> &mut EquipmentRegistry {
        &mut self.wardrobe
    }

    /// Mutable access to register custom `ashlar-material` graphs on the fabric catalog.
    pub fn fabrics_mut(&mut self) -> &mut MaterialSynthCatalog {
        &mut self.fabrics
    }

    /// The underlying [`BodyPack`].
    #[must_use]
    pub const fn pack(&self) -> &BodyPack {
        &self.pack
    }

    /// The detail level this workshop cooks at.
    #[must_use]
    pub const fn detail(&self) -> PeopleDetail {
        self.detail
    }

    /// The strictest way the slots `wardrobe` fills clip the hair, without fitting anything.
    ///
    /// # Errors
    ///
    /// [`WardrobeError::UnknownRecipe`] for a slot whose recipe is not registered.
    pub fn hair_clip_mode(&self, wardrobe: &WardrobeSpec) -> Result<HairClipMode, WardrobeError> {
        self.wardrobe.hair_clip_mode(wardrobe)
    }

    /// Evaluates and dresses `spec` in `wardrobe`, trimming unkept facial morph targets.
    pub(crate) fn dress(
        &self,
        spec: &CharacterSpec,
        wardrobe: &WardrobeSpec,
    ) -> Result<EquippedCharacter, WardrobeError> {
        let mut equipped = self.wardrobe.assemble_wardrobe(
            &self.pack,
            spec,
            wardrobe,
            &EquipmentLoadout::default(),
        )?;
        self.keep_expressions(&mut equipped.character);
        Ok(equipped)
    }

    /// Evaluates a bare `body` with `head`'s head and neck seamlessly stitched on.
    pub(crate) fn bare_with_head(
        &self,
        body: &CharacterSpec,
        head: &CharacterSpec,
        bare: &WardrobeSpec,
    ) -> Result<EquippedCharacter, WardrobeError> {
        let mut equipped = self.dress(body, bare)?;
        if head != body {
            equipped.character =
                generate_character_with_head(&self.pack, body, head, BodyRegionMask::NONE)?;
            self.keep_expressions(&mut equipped.character);
        }
        Ok(equipped)
    }

    /// Drops facial morph targets not requested by [`Self::detail`] / [`Self::shapes`].
    pub(crate) fn keep_expressions(&self, character: &mut GeneratedCharacter) {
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
}
