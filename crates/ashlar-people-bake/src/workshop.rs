//! What every person cooked at one detail shares: the body pack, the skin cache, the
//! wardrobe's recipes, the fabric graphs, and how many threads a bake may take.

use std::num::NonZeroUsize;

use ashlar_people::{BodyPack, CharacterSpec, GeneratedCharacter, HairClipMode, PackAbility};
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
    /// Whether skirts and cloaks are simulated cloth. A live preview simulates them; the
    /// cook refuses them.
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

/// What cooking people at one detail needs, made once: a [`BodyPack`], the skin cache at
/// the detail's skin size, the wardrobe's recipes and the fabric graphs.
pub struct PeopleWorkshop {
    pub(crate) pack: BodyPack,
    pub(crate) skin_cache: CanonicalSkinCache,
    pub(crate) wardrobe: EquipmentRegistry,
    pub(crate) fabrics: MaterialSynthCatalog,
    pub(crate) detail: PeopleDetail,
    pub(crate) shapes: Option<Vec<String>>,
    pub(crate) threads: NonZeroUsize,
    pub(crate) sleeve_roots: bool,
    pub(crate) moving_hems: bool,
}

impl PeopleWorkshop {
    /// A workshop over `pack` at `detail`, whose bakes each take one thread.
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
            threads: NonZeroUsize::MIN,
            sleeve_roots: false,
            moving_hems: false,
        }
    }

    /// Fit tunics and closed dress skirts with folds driven by the legs in
    /// ashlar-people-bevy. Leave disabled on a renderer without that driver.
    #[must_use]
    pub const fn with_moving_hems(mut self, enabled: bool) -> Self {
        self.moving_hems = enabled;
        self
    }

    /// Cut a removable piece of skin at the root of each arm for the
    /// wardrobe's short sleeves. Adds one draw per skin material when the
    /// arms are bare. The original full arm remains the default.
    #[must_use]
    pub const fn with_sleeve_roots(mut self, enabled: bool) -> Self {
        self.sleeve_roots = enabled;
        self
    }

    /// The workshop with each bake (the skin, a garment's graph) divided across at most
    /// `threads` threads. A caller cooking several people at once divides its own budget
    /// between them; the cook never takes a thread a core of its own accord.
    #[must_use]
    pub const fn with_threads(mut self, threads: NonZeroUsize) -> Self {
        self.threads = threads;
        self
    }

    /// How many threads a bake may take.
    #[must_use]
    pub const fn threads(&self) -> NonZeroUsize {
        self.threads
    }

    /// Keeps only the face's shapes named in `shapes` where the detail keeps expressions,
    /// always keeping the blink morphs.
    #[must_use]
    pub fn keeping_shapes(mut self, shapes: &[&str]) -> Self {
        self.shapes = Some(shapes.iter().map(|&shape| shape.to_owned()).collect());
        self
    }

    /// The wardrobe's recipes, to register a game's own garments on.
    pub fn wardrobe_mut(&mut self) -> &mut EquipmentRegistry {
        &mut self.wardrobe
    }

    /// The fabric graphs, to register a game's own on.
    pub fn fabrics_mut(&mut self) -> &mut MaterialSynthCatalog {
        &mut self.fabrics
    }

    /// The fabric graphs garments are baked from.
    #[must_use]
    pub const fn fabrics(&self) -> &MaterialSynthCatalog {
        &self.fabrics
    }

    /// The skin cache, at the detail's skin size.
    #[must_use]
    pub const fn skin_cache(&self) -> &CanonicalSkinCache {
        &self.skin_cache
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

    /// Makes `spec` and dresses them in `wardrobe` with `loadout` in their hands, keeping
    /// the face's shapes this workshop keeps: the person [`Self::drawn_whole`] draws.
    ///
    /// # Errors
    ///
    /// A [`WardrobeError`] when the recipe does not evaluate or names an unknown garment.
    pub fn dress_with(
        &self,
        spec: &CharacterSpec,
        wardrobe: &WardrobeSpec,
        loadout: &EquipmentLoadout,
    ) -> Result<EquippedCharacter, WardrobeError> {
        let mut equipped = self
            .wardrobe
            .assemble_wardrobe(&self.pack, spec, wardrobe, loadout)?;
        self.keep_expressions(&mut equipped.character);
        Ok(equipped)
    }

    /// Makes `spec` and dresses them in `wardrobe`, with nothing in their hands.
    pub(crate) fn dress(
        &self,
        spec: &CharacterSpec,
        wardrobe: &WardrobeSpec,
    ) -> Result<EquippedCharacter, WardrobeError> {
        self.dress_with(spec, wardrobe, &EquipmentLoadout::default())
    }

    /// Drops facial morph targets not requested by [`Self::detail`] / [`Self::shapes`]. A
    /// pack whose face is its own keeps every shape it has: they are not a generated
    /// face's, which the detail drops.
    pub(crate) fn keep_expressions(&self, character: &mut GeneratedCharacter) {
        if !self.pack.has(PackAbility::GeneratedFace) {
            return;
        }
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
