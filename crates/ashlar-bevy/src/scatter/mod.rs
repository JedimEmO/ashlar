//! Draws a streamed world's cooked scatter as instances: one entity for each
//! tile of each species, and no entity for a plant.
//!
//! A content step writes a `.scatter` file a chunk
//! ([`ashlar::scatter::ScatterFile`]) and names it in the world's manifest,
//! with the cooked prop of each species beside it. Add [`ScatterPlugin`] next
//! to [`AshlarPlugin`](crate::baked::AshlarPlugin), and an
//! [`AshlarWorld`] whose manifest names scatter
//! files draws them as its chunks stream in:
//!
//! ```no_run
//! use ashlar_bevy::{prelude::*, scatter::ScatterPlugin};
//! use bevy::prelude::*;
//!
//! App::new()
//!     .add_plugins((DefaultPlugins, AshlarPlugin::default(), ScatterPlugin))
//!     .run();
//! ```
//!
//! # What is drawn
//!
//! Each layer of a chunk is cut into square tiles ([`ScatterSettings`]). A
//! tile is one entity, a [`ScatterTile`], with a box around its plants that
//! Bevy culls against the frustum. Its plants are uploaded once, 24 bytes
//! each, gathered by the cell of the tile they stand in.
//!
//! A species' ladder is its mesh levels and then, where its cooked prop has
//! one, its impostor: one camera-facing quad a plant, in the
//! [`ImpostorMaterial`] a prop of the species wears. With
//! [`FarLevels::LastMeshLevel`] the
//! last mesh level is drawn on to the end of the ladder instead.
//!
//! A plant is drawn at one rung of the ladder, chosen in the vertex stage from
//! the plant's own distance to the camera ([`Handover`]). Every frame a tile
//! works out how near and how far its box is, and draws each piece of every
//! rung one of its plants may be at. A tile that lies inside one rung draws
//! that rung alone. One that lies across a boundary draws both sides of it:
//! each side is handed the cells of the tile that may hold a plant of its
//! own, four by four to a tile, and its vertex stage leaves out the plants
//! that belong to the other side.
//!
//! # Trees and ground cover
//!
//! A layer is drawn by its [`ScatterLayerSettings`], which [`ScatterSettings`]
//! holds by species and by stratum. The default suits trees and shrubs:
//! every plant at any distance, with shadows.
//! [`ScatterLayerSettings::ground_cover`] suits grass: no shadows, smaller
//! tiles, fewer and wider tufts with distance ([`Thinning`]), and an end
//! ([`Reach`]) the field thins out toward.
//!
//! ```
//! use ashlar_bevy::scatter::{ScatterLayerSettings, ScatterSettings};
//!
//! let mut settings = ScatterSettings::default();
//! settings
//!     .strata
//!     .insert("ground-cover".into(), ScatterLayerSettings::ground_cover());
//! ```
//!
//! Thinning, reach and the rung are worked out for each plant in the vertex
//! stage, from the plant's own distance, so none of them shows a tile's
//! outline.
//!
//! A point of a scatter file carries the ground's normal, and
//! [`ScatterLayerSettings::follow_slope`] says how far a layer's plants lean
//! to it. Ground cover follows the slope, so a tuft sits flat on a bank; a
//! tree does not, since a trunk grows up.
//!
//! A piece is shaded by the [`AntiTilingMaterial`] its binding has in the
//! world's material library, the same asset a prop of that species wears, with
//! the material's own fragment stage. The vertex stage is this module's
//! (`scatter.wesl`): it places the plant, and sways it by the surface shader's
//! own wind function. A binding a game answers with a material of its own
//! ([`AshlarPieceMaterials`](crate::AshlarPieceMaterials)) is not drawn.
//! An impostor is shaded by the impostor material's own fragment stage, after
//! a vertex stage of this module (`scatter_impostor.wesl`) that turns the
//! quad to the camera and hands on the plant's turn, so a turned tree shows
//! its turned side.
//!
//! The main pass, the camera's prepass and the shadow pass draw scatter; an
//! impostor casts no shadow. A device without storage buffers draws none.
//!
//! # Plants a game touches
//!
//! A plant has no entity. Its name is its [`ScatterId`], which is the same on
//! every run. Put an id in [`ScatterHidden`] and the plant is not drawn at any
//! level; take it out and it is drawn again. [`ScatterIndex`] answers which
//! tiles may hold an id, and [`ScatterTile::points`] lists a tile's plants.
//!
//! A species whose prop has a cylinder, a capsule or a sphere among its
//! colliders can be touched. [`ScatterIndex::near`], [`ScatterIndex::ray`]
//! and [`ScatterIndex::sweep`] answer which plants stand by a point and which
//! one a ray or a walker meets first, each a [`ScatterPlant`] with its id,
//! transform and collider, and none of them a hidden one. A game copies the
//! solids near its player into its own physics. [`ScatterIndex::promotion`]
//! is what to spawn to stand the species' prop where a plant stood: hide the
//! id, spawn it, and the tree is an entity to fell; despawn it and show the
//! id, and the plant is back.
//!
//! Each world keeps its own plants. [`ScatterIndex::world`] asks the plants
//! of one world, by its root, and the index's own questions ask every
//! world's, which is the same thing in a game with one.
//!
//! A game that places plants itself makes tiles of its own with
//! [`ScatterTile::from_points`], and they are drawn the same way.

mod render;
pub mod tiles;

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    sync::Arc,
};

// Named as Bevy's prelude names its own trait, so `context` is anyhow's.
use anyhow::Context as ContextExt;
use ashlar::scatter::{
    EXTENSION, ScatterCollider, ScatterField, ScatterFile, ScatterHit, ScatterId, ScatterInstance,
    ScatterPlant, ScatterSolid,
};
use bevy::{
    asset::{AssetLoader, LoadContext, LoadState, io::Reader},
    camera::{
        primitives::Aabb,
        visibility::{VisibilityClass, add_visibility_class},
    },
    prelude::*,
};

pub use tiles::{Handover, Reach, Thinning, TileLevel};

use crate::{
    anti_tiling::AntiTilingMaterial,
    baked::{
        AshlarBuilding, AshlarCache, AssetChanges, BakedBuildingAsset, FarLevels,
        MaterialLibraryAsset, boxed, in_source,
    },
    impostor::ImpostorMaterial,
    world::{AshlarChunkReady, AshlarLoadedChunks, AshlarWorld, WorldManifestAsset},
};

/// Metres a tile's box is grown by on every side, for the sway of the wind.
const SWAY_MARGIN: f32 = 1.0;

/// Cells along one side of a tile. A tile's plants are uploaded cell by cell,
/// so a draw can be handed the cells it has plants in and no others.
const CELLS_A_SIDE: usize = 4;

/// Draws the scatter files of every streamed
/// [`AshlarWorld`].
///
/// It is not part of [`AshlarPlugin`](crate::baked::AshlarPlugin): an app
/// that does not add it loads no scatter file and runs none of this module's
/// systems.
#[derive(Clone, Copy, Debug, Default)]
pub struct ScatterPlugin;

impl Plugin for ScatterPlugin {
    fn build(&self, app: &mut App) {
        app.init_asset::<ScatterAsset>()
            .register_asset_loader(ScatterLoader)
            .init_resource::<ScatterSettings>()
            .init_resource::<ScatterEye>()
            .init_resource::<ScatterHidden>()
            .init_resource::<ScatterIndex>()
            .add_systems(
                Update,
                (
                    reload_scatter_files,
                    sync_scatter_chunks,
                    build_scatter_tiles,
                    apply_scatter_hidden,
                )
                    .chain()
                    .after(crate::things::AshlarSystems::Spawn),
            )
            .add_systems(
                PostUpdate,
                choose_tile_levels.after(TransformSystems::Propagate),
            );
        render::build(app);
    }

    fn finish(&self, app: &mut App) {
        render::finish(app);
    }
}

/// A chunk's scatter file, as loaded from `.scatter`.
#[derive(Asset, TypePath, Clone, Debug)]
pub struct ScatterAsset(pub ScatterFile);

/// Loads a [`ScatterAsset`] with [`ScatterFile::decode`].
#[derive(Default, TypePath)]
pub struct ScatterLoader;

impl AssetLoader for ScatterLoader {
    type Asset = ScatterAsset;
    type Settings = ();
    type Error = BevyError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        (): &(),
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let path = load_context.path().to_string();
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let file = ScatterFile::decode(&bytes)
            .map_err(|error| boxed(anyhow::anyhow!("reading scatter file {path}: {error}")))?;
        Ok(ScatterAsset(file))
    }

    fn extensions(&self) -> &[&str] {
        &[EXTENSION]
    }
}

/// How the layers of one species or one stratum are drawn.
///
/// The default draws every plant at any distance and casts shadows, which
/// suits trees and shrubs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScatterLayerSettings {
    /// How the layer is thinned with distance. The default thins nothing.
    pub thinning: Thinning,
    /// How far the layer is drawn. The default has no end.
    pub reach: Reach,
    /// Whether the layer is drawn into shadow maps, where the species' own
    /// level casts shadows and [`ScatterSettings::shadows`] is on. The
    /// default is `true`.
    pub shadows: bool,
    /// The shortest side a tile of the stratum may have, in metres, in place
    /// of [`ScatterSettings::min_tile_side`]. The layers of a stratum share
    /// one grid, so this is read from the stratum's entry in
    /// [`ScatterSettings::strata`] and nowhere else.
    pub min_tile_side: Option<f32>,
    /// How far a plant's seed slides its texture along `u`, in repeats. The
    /// default is 0. At 1 each plant reads the texture from a place of its
    /// own, so a material whose tint drifts along `u`, as a grass blade's
    /// does, gives each plant a tint. It suits no material that draws a
    /// shape in the texture, such as a leaf card's.
    pub seed_tint: f32,
    /// How far a plant leans from straight up to the normal of the ground it
    /// stands on, from 0 to 1. The default is 0, which suits a tree, since a
    /// trunk grows up. At 1 a plant stands square on the ground, which suits
    /// grass and ferns: on a slope an upright tuft shows its roots downhill
    /// and is buried uphill.
    pub follow_slope: f32,
    /// How heavy the plant's wood is in the wind, from 0 to 1. The default is
    /// 0: the wood sways with the leaves it carries, which suits a tree,
    /// since a twig that moved apart from its leaves would leave them in the
    /// air. Above 0 the pieces that pass no light answer a gust up to a
    /// third of a second after the leaves, swing slower and less far, and do
    /// not flutter. It suits a plant whose stalks stand free of its leaves
    /// and carry a weight, as a cattail's do under their heads.
    pub heavy_wood: f32,
    /// How far the layer's plants go for the wind they are given, as a part
    /// of what a vertex's weight asks for. The default is 1. The wind moves a
    /// vertex of weight one the same distance whatever the plant's height,
    /// which is a twig's worth: a tall soft plant, such as a reed, wants more
    /// of it to lean as far as it would. A plant's bounds allow for 1 m of
    /// sway, so keep this under about 3 in a storm.
    pub sway: f32,
    /// How far each plant's colour strays from its kind's, from 0 to 1. The
    /// default is 0: every plant of a kind is the colour its material gives
    /// it, and a wood of one kind seen from above is one even green. Above 0
    /// each plant is a little warmer or cooler and lighter or darker, by a
    /// hash of its seed, so the same plant has the same colour on every run.
    /// At 1 a plant is up to 30 % lighter or darker and its warmth shifts by
    /// as much again in red against blue. Its impostor is tinted as its mesh
    /// is, so a tree keeps its colour as it changes rung.
    pub tint_spread: f32,
}

impl Default for ScatterLayerSettings {
    fn default() -> Self {
        Self::PLANTS
    }
}

impl ScatterLayerSettings {
    /// Every plant at any distance, with shadows: trees and shrubs.
    pub const PLANTS: Self = Self {
        thinning: Thinning::NONE,
        reach: Reach::NONE,
        shadows: true,
        min_tile_side: None,
        seed_tint: 0.0,
        follow_slope: 0.0,
        heavy_wood: 0.0,
        sway: 1.0,
        tint_spread: 0.0,
    };

    /// Grass and other ground cover.
    ///
    /// No shadows: a tuft's shadow is smaller than a shadow map's texel past
    /// a few metres, and the pass would draw every tuft again for each
    /// cascade. Tiles of at least 16 m, so the nearest mesh level is drawn
    /// over less ground than a 32 m tile would give it. Every tuft within 8 m;
    /// a quarter of them, each twice as wide, from 40 m; fewer from 45 m and
    /// none past 75 m. Each tuft slides its texture by its seed, and stands
    /// square on the slope under it.
    #[must_use]
    pub const fn ground_cover() -> Self {
        Self {
            thinning: Thinning {
                thin_from: 8.0,
                thin_to: 40.0,
                keep: 0.25,
            },
            reach: Reach {
                fade_from: 45.0,
                end: 75.0,
            },
            shadows: false,
            min_tile_side: Some(16.0),
            seed_tint: 1.0,
            follow_slope: 1.0,
            heavy_wood: 0.0,
            sway: 1.0,
            tint_spread: 0.0,
        }
    }

    /// The share of a tile's plants drawn where the nearest point of its box
    /// is `distance` metres off.
    #[must_use]
    pub fn share(&self, distance: f32) -> f32 {
        self.thinning.share(distance) * self.reach.share(distance)
    }
}

/// How scatter is cut into tiles, thinned and lit.
///
/// The tile settings are read when a chunk's tiles are built, so a change
/// reaches the chunks that stream in after it. The rest is read every frame.
#[derive(Resource, Clone, Debug)]
pub struct ScatterSettings {
    /// A tile's side in cells of its stratum's lattice. The default is 8.
    pub tile_footprints: f32,
    /// The shortest side a tile may have, in metres. The default is 32: a
    /// tile is a draw for each piece in each pass, and tiles of 8 m, nine
    /// plants of a 1 m lattice each, cost more in draws than they save in
    /// culling. A tile is never wider than its chunk, and its side is moved
    /// to the nearest one that divides the chunk evenly.
    pub min_tile_side: f32,
    /// How a plant is handed from one rung of its species' ladder to the
    /// next. The default spreads a boundary over a quarter of its distance,
    /// and dissolves a plant across a tenth of it.
    pub handover: Handover,
    /// How a layer no entry below names is drawn. The default is
    /// [`ScatterLayerSettings::PLANTS`].
    pub layer: ScatterLayerSettings,
    /// Settings by species key, which is looked up first.
    pub species: HashMap<String, ScatterLayerSettings>,
    /// Settings by stratum id, which is looked up second.
    pub strata: HashMap<String, ScatterLayerSettings>,
    /// Whether any scatter is drawn into shadow maps. The default is `true`.
    pub shadows: bool,
    /// Chunks whose tiles are built per frame at most. The default is 1.
    pub chunks_per_frame: usize,
}

impl Default for ScatterSettings {
    fn default() -> Self {
        Self {
            tile_footprints: 8.0,
            min_tile_side: 32.0,
            handover: Handover {
                band: 0.25,
                dissolve: 0.1,
            },
            layer: ScatterLayerSettings::PLANTS,
            species: HashMap::new(),
            strata: HashMap::new(),
            shadows: true,
            chunks_per_frame: 1,
        }
    }
}

impl ScatterSettings {
    /// How a layer of `species` in `stratum` is drawn.
    #[must_use]
    pub fn layer_of(&self, species: &str, stratum: &str) -> ScatterLayerSettings {
        self.species
            .get(species)
            .or_else(|| self.strata.get(stratum))
            .copied()
            .unwrap_or(self.layer)
    }

    /// The shortest side a tile of `stratum` may have, in metres.
    #[must_use]
    pub fn min_tile_side_of(&self, stratum: &str) -> f32 {
        self.strata
            .get(stratum)
            .and_then(|layer| layer.min_tile_side)
            .unwrap_or(self.min_tile_side)
    }
}

/// Where the camera that thins shadows stands: the active 3D camera of the
/// lowest order.
///
/// A camera's own passes thin a layer by that camera's place. A shadow map is
/// drawn once for every camera, so it is thinned by this one's.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct ScatterEye(pub Vec3);

/// The plants that are not drawn, by id.
///
/// The set is the game's: a save stores it, and a plant is drawn again when
/// its id leaves it. A change rewrites the instance buffers of the tiles that
/// hold a changed id and of no other.
#[derive(Resource, Clone, Debug, Default)]
pub struct ScatterHidden(pub HashSet<ScatterId>);

/// The plants a game can touch, and the tiles that draw them, of every
/// streamed world.
///
/// Each world's root has a [`WorldScatterIndex`] of its own, which
/// [`Self::world`] answers. Two worlds that both have a chunk `[0, 0]` keep
/// their plants apart, and a world that unloads a chunk takes out its own
/// plants and nobody else's. A plant's position is in the frame of its
/// world's root.
///
/// The questions asked of the index itself, [`Self::near`], [`Self::ray`],
/// [`Self::sweep`], [`Self::get`], [`Self::promotion`] and [`Self::tiles`],
/// are asked of every world and give the nearest answer, which in a game with
/// one world is that world's. With several worlds alive at once, ask
/// [`Self::world`] for the one the player walks in: the worlds' roots may
/// stand apart, and a point in one root's frame is not the same place in
/// another's.
///
/// [`ScatterHidden`] names a plant by its id alone, so an id hides the plant
/// of that id in every world.
#[derive(Resource, Debug, Default)]
pub struct ScatterIndex {
    /// The index of each world, by its root. A game's own plants, filed by
    /// [`Self::plant`], are under [`Entity::PLACEHOLDER`].
    worlds: BTreeMap<Entity, WorldScatterIndex>,
    /// Counts the times a world's field changed.
    revision: u64,
}

/// What [`ScatterIndex`] holds for one world: the plants of its built chunks
/// whose species has a collider, and which of its tiles may hold a plant.
///
/// A [`ScatterId`] is a stratum and a cell of that stratum's lattice, so the
/// cell's place in the world says which chunk and which tile it falls in.
/// Several layers share a stratum, and a cell on a border touches two tiles,
/// so the answer is a short list of tiles to look in, not one tile.
#[derive(Debug, Default)]
pub struct WorldScatterIndex {
    /// Footprint of each stratum seen, by [`ScatterId::stratum`].
    footprints: HashMap<u64, f64>,
    /// Chunk side and tiles a side of each built chunk of each stratum.
    grids: HashMap<(u64, [i32; 2]), (f64, u32)>,
    /// The tiles of every layer at one place of one stratum.
    tiles: HashMap<(u64, [i32; 2], [u32; 2]), Vec<Entity>>,
    /// Chunk sides seen, for finding the chunk of a cell.
    chunk_sizes: Vec<f64>,
    /// The plants of the built chunks whose species has a collider.
    field: ScatterField,
    /// The prop and the library of each species seen.
    props: HashMap<Arc<str>, (Handle<BakedBuildingAsset>, Handle<MaterialLibraryAsset>)>,
}

/// What a game spawns to stand a prop where a scattered plant stood.
///
/// [`ScatterIndex::promotion`] makes it. Put the plant's id in
/// [`ScatterHidden`] and spawn `(building, transform)` under the world's
/// root: the prop is the species' own file, so it stands as the plant was
/// drawn and brings the colliders, joints and shards an ordinary prop has.
/// To put the plant back, despawn the prop and take the id out again.
#[derive(Clone, Debug)]
pub struct ScatterPromotion {
    /// The plant.
    pub plant: ScatterPlant,
    /// The species' prop and the library that dresses it.
    pub building: AshlarBuilding,
    /// Where the plant stands, in the frame of the world's root.
    pub transform: Transform,
}

/// How far `at` is from a plant's solid, measured level: from the point to
/// the solid's axis, less its radius. [`ScatterField::near`] sorts by it.
fn level_gap(plant: &ScatterPlant, at: Vec3) -> f64 {
    let (axis, radius) = match plant.solid() {
        ScatterSolid::Cylinder { base, radius, .. } => (base, radius),
        ScatterSolid::Sphere { center, radius } => (center, radius),
    };
    let at = at.as_dvec3();
    (axis.x - at.x).hypot(axis.z - at.z) - radius
}

impl ScatterIndex {
    /// The index of the world whose root is `root`, while it has a built
    /// chunk with plants or tiles in it.
    #[must_use]
    pub fn world(&self, root: Entity) -> Option<&WorldScatterIndex> {
        self.worlds.get(&root)
    }

    /// Every world's index, by its root.
    pub fn worlds(&self) -> impl Iterator<Item = (Entity, &WorldScatterIndex)> {
        self.worlds.iter().map(|(&root, world)| (root, world))
    }

    /// Counts the times a chunk's plants entered or left a world's field, so
    /// a game that copies trunks into its physics knows when to look again.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// The plant `id` names, while its chunk is built and its species has a
    /// collider, from the first world that has one by that id.
    #[must_use]
    pub fn get(&self, id: ScatterId) -> Option<&ScatterPlant> {
        self.worlds.values().find_map(|world| world.get(id))
    }

    /// The plants not in `hidden` whose solid comes within `radius` metres of
    /// `point`, measured level, nearest first, of every world.
    /// [`WorldScatterIndex::near`].
    #[must_use]
    pub fn near(&self, point: Vec3, radius: f32, hidden: &ScatterHidden) -> Vec<&ScatterPlant> {
        let mut found: Vec<&ScatterPlant> = self
            .worlds
            .values()
            .flat_map(|world| world.near(point, radius, hidden))
            .collect();
        if self.worlds.len() > 1 {
            found.sort_by(|a, b| level_gap(a, point).total_cmp(&level_gap(b, point)));
        }
        found
    }

    /// The first plant not in `hidden` that the ray from `origin` along
    /// `direction` enters within `reach` metres, of every world.
    /// [`WorldScatterIndex::ray`].
    #[must_use]
    pub fn ray(
        &self,
        origin: Vec3,
        direction: Vec3,
        reach: f32,
        hidden: &ScatterHidden,
    ) -> Option<ScatterHit<'_>> {
        self.worlds
            .values()
            .filter_map(|world| world.ray(origin, direction, reach, hidden))
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
    }

    /// The first plant not in `hidden` that an upright capsule `radius` wide
    /// and `height` tall meets as its foot moves from `from` to `to`, of
    /// every world. [`WorldScatterIndex::sweep`].
    #[must_use]
    pub fn sweep(
        &self,
        from: Vec3,
        to: Vec3,
        radius: f32,
        height: f32,
        hidden: &ScatterHidden,
    ) -> Option<ScatterHit<'_>> {
        self.worlds
            .values()
            .filter_map(|world| world.sweep(from, to, radius, height, hidden))
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
    }

    /// What to spawn to stand the plant `id` names as an ordinary prop, from
    /// the first world that has a plant by that id.
    /// [`WorldScatterIndex::promotion`].
    #[must_use]
    pub fn promotion(&self, id: ScatterId, follow_slope: f32) -> Option<ScatterPromotion> {
        let world = self.worlds.values().find(|world| world.get(id).is_some())?;
        world.promotion(id, follow_slope)
    }

    /// The [`ScatterTile`] entities of every world that may hold the plant
    /// `id` names. Empty while the plant's chunk is not streamed in.
    #[must_use]
    pub fn tiles(&self, id: ScatterId) -> Vec<Entity> {
        let mut found = Vec::new();
        for world in self.worlds.values() {
            found.extend(world.tiles(id));
        }
        found
    }

    /// File the plants of `file` whose species has an entry in `colliders`,
    /// in place of what the index held for the file's chunk, in a world of
    /// no root. `ScatterPlugin` files a world's chunks from their props; a
    /// game that makes its own tiles with [`ScatterTile::from_points`] calls
    /// this so its plants can be touched too, and [`Self::set_prop`] so one
    /// can be promoted. [`Self::plant_in`] files them under a root of the
    /// game's choosing.
    pub fn plant(&mut self, file: &ScatterFile, colliders: &BTreeMap<String, ScatterCollider>) {
        self.plant_in(Entity::PLACEHOLDER, file, colliders);
    }

    /// File the plants of `file` as [`Self::plant`] does, in the world whose
    /// root is `root`.
    pub fn plant_in(
        &mut self,
        root: Entity,
        file: &ScatterFile,
        colliders: &BTreeMap<String, ScatterCollider>,
    ) {
        self.worlds
            .entry(root)
            .or_default()
            .field
            .insert(file, colliders);
        self.revision += 1;
    }

    /// The prop a plant of `species` filed by [`Self::plant`] is promoted
    /// to, and the library that dresses it. `ScatterPlugin` sets it for a
    /// world's species.
    pub fn set_prop(
        &mut self,
        species: &str,
        building: Handle<BakedBuildingAsset>,
        materials: Handle<MaterialLibraryAsset>,
    ) {
        self.set_prop_in(Entity::PLACEHOLDER, species, building, materials);
    }

    /// The prop a plant of `species` in the world whose root is `root` is
    /// promoted to, as [`Self::set_prop`] says.
    pub fn set_prop_in(
        &mut self,
        root: Entity,
        species: &str,
        building: Handle<BakedBuildingAsset>,
        materials: Handle<MaterialLibraryAsset>,
    ) {
        self.worlds
            .entry(root)
            .or_default()
            .props
            .insert(species.into(), (building, materials));
    }

    /// File the plants of a built chunk that have a collider, in its world.
    fn plant_chunk(
        &mut self,
        chunk: &ScatterChunk,
        file: &ScatterFile,
        props: &Assets<BakedBuildingAsset>,
    ) {
        let world = self.worlds.entry(chunk.world).or_default();
        let mut colliders = BTreeMap::new();
        for (species, prop) in &chunk.species {
            let Some(asset) = props.get(prop) else {
                continue;
            };
            if let Some(collider) = ScatterCollider::of_prop(&asset.cooked().root_colliders) {
                colliders.insert(species.clone(), collider);
                world.props.insert(
                    species.as_str().into(),
                    (prop.clone(), chunk.materials.clone()),
                );
            }
        }
        if world.field.insert(file, &colliders) > 0 {
            self.revision += 1;
        }
    }

    /// Take the plants of a world's chunk out.
    fn uproot_chunk(&mut self, root: Entity, coords: [i32; 2]) {
        if let Some(world) = self.worlds.get_mut(&root) {
            world.field.remove(coords);
            self.revision += 1;
        }
    }

    /// Forget a world's chunk that has gone: its plants, its tiles and its
    /// grids, from the world's root and the chunk's coordinates alone. Its
    /// entities need not be there to ask, which they are not when the
    /// world's root was despawned and took them with it. A world left with
    /// nothing is forgotten too.
    fn forget_chunk(&mut self, root: Entity, coords: [i32; 2]) {
        let Some(world) = self.worlds.get_mut(&root) else {
            return;
        };
        world.tiles.retain(|(_, of, _), _| *of != coords);
        world.grids.retain(|(_, of), _| *of != coords);
        world.field.remove(coords);
        self.revision += 1;
        if world.field.is_empty() && world.tiles.is_empty() && world.grids.is_empty() {
            self.worlds.remove(&root);
        }
    }

    fn enter(
        &mut self,
        root: Entity,
        key: TileKey,
        (footprint, chunk_size, count): (f64, f64, u32),
        tile: Entity,
    ) {
        self.worlds
            .entry(root)
            .or_default()
            .enter(key, footprint, chunk_size, count, tile);
    }

    fn leave(&mut self, root: Entity, key: TileKey, tile: Entity) {
        if let Some(world) = self.worlds.get_mut(&root) {
            world.leave(key, tile);
        }
    }
}

impl WorldScatterIndex {
    /// The plants a game can touch: those of the world's built chunks whose
    /// species' prop has a cylinder, a capsule or a sphere among its
    /// colliders. Positions are in the frame of the world's root. It holds
    /// hidden plants too; the questions below leave them out.
    #[must_use]
    pub const fn field(&self) -> &ScatterField {
        &self.field
    }

    /// The plant `id` names, while its chunk is built and its species has a
    /// collider.
    #[must_use]
    pub fn get(&self, id: ScatterId) -> Option<&ScatterPlant> {
        self.field.plant(id)
    }

    /// The plants not in `hidden` whose solid comes within `radius` metres of
    /// `point`, measured level, nearest first. [`ScatterField::near`].
    #[must_use]
    pub fn near(&self, point: Vec3, radius: f32, hidden: &ScatterHidden) -> Vec<&ScatterPlant> {
        self.field.near(point.as_dvec3(), f64::from(radius), |id| {
            hidden.0.contains(&id)
        })
    }

    /// The first plant not in `hidden` that the ray from `origin` along
    /// `direction` enters within `reach` metres. [`ScatterField::ray`].
    #[must_use]
    pub fn ray(
        &self,
        origin: Vec3,
        direction: Vec3,
        reach: f32,
        hidden: &ScatterHidden,
    ) -> Option<ScatterHit<'_>> {
        self.field.ray(
            origin.as_dvec3(),
            direction.as_dvec3(),
            f64::from(reach),
            |id| hidden.0.contains(&id),
        )
    }

    /// The first plant not in `hidden` that an upright capsule `radius` wide
    /// and `height` tall meets as its foot moves from `from` to `to`.
    /// [`ScatterField::sweep`].
    #[must_use]
    pub fn sweep(
        &self,
        from: Vec3,
        to: Vec3,
        radius: f32,
        height: f32,
        hidden: &ScatterHidden,
    ) -> Option<ScatterHit<'_>> {
        self.field.sweep(
            from.as_dvec3(),
            to.as_dvec3(),
            f64::from(radius),
            f64::from(height),
            |id| hidden.0.contains(&id),
        )
    }

    /// What to spawn to stand the plant `id` names as an ordinary prop, or
    /// `None` while its chunk is not built or its species has no collider.
    ///
    /// `follow_slope` is the plant's layer's [`ScatterLayerSettings::follow_slope`],
    /// so the prop leans as the plant was drawn.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a place in the world narrows to Bevy's f32"
    )]
    pub fn promotion(&self, id: ScatterId, follow_slope: f32) -> Option<ScatterPromotion> {
        let plant = self.field.plant(id)?;
        let (building, materials) = self.props.get(&plant.species)?;
        let up = Vec3::Y
            .lerp(plant.up.as_vec3(), follow_slope.clamp(0.0, 1.0))
            .try_normalize()
            .unwrap_or(Vec3::Y);
        let rotation =
            Quat::from_rotation_arc(Vec3::Y, up) * Quat::from_rotation_y(plant.yaw as f32);
        Some(ScatterPromotion {
            plant: plant.clone(),
            building: AshlarBuilding {
                building: building.clone(),
                materials: materials.clone(),
            },
            transform: Transform {
                translation: plant.position.as_vec3(),
                rotation,
                scale: Vec3::splat(plant.scale as f32),
            },
        })
    }

    /// The [`ScatterTile`] entities that may hold the plant `id` names. Empty
    /// while the plant's chunk is not streamed in.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "a lattice cell of a world a few kilometres wide"
    )]
    pub fn tiles(&self, id: ScatterId) -> Vec<Entity> {
        let mut found = Vec::new();
        let Some(&footprint) = self.footprints.get(&id.stratum) else {
            return found;
        };
        for &chunk_size in &self.chunk_sizes {
            // A point stands in the middle 80 % of its cell.
            for (fx, fz) in [(0.1, 0.1), (0.1, 0.9), (0.9, 0.1), (0.9, 0.9)] {
                let world = [
                    (id.cell[0] as f64 + fx) * footprint,
                    (id.cell[1] as f64 + fz) * footprint,
                ];
                let chunk = world.map(|v| (v / chunk_size + 0.5).floor());
                let coords = chunk.map(|c| c as i32);
                let Some(&(size, count)) = self.grids.get(&(id.stratum, coords)) else {
                    continue;
                };
                if (size - chunk_size).abs() > f64::EPSILON {
                    continue;
                }
                let local = [
                    (world[0] - chunk[0] * size) as f32,
                    0.0,
                    (world[1] - chunk[1] * size) as f32,
                ];
                let tile = tiles::tile_of(local, size, count);
                for &entity in self
                    .tiles
                    .get(&(id.stratum, coords, tile))
                    .into_iter()
                    .flatten()
                {
                    if !found.contains(&entity) {
                        found.push(entity);
                    }
                }
            }
        }
        found
    }

    fn enter(&mut self, key: TileKey, footprint: f64, chunk_size: f64, count: u32, tile: Entity) {
        self.footprints.insert(key.0, footprint);
        self.grids.insert((key.0, key.1), (chunk_size, count));
        if !self
            .chunk_sizes
            .iter()
            .any(|&size| (size - chunk_size).abs() <= f64::EPSILON)
        {
            self.chunk_sizes.push(chunk_size);
        }
        self.tiles.entry(key).or_default().push(tile);
    }

    fn leave(&mut self, key: TileKey, tile: Entity) {
        if let Some(tiles) = self.tiles.get_mut(&key) {
            tiles.retain(|&entity| entity != tile);
            if tiles.is_empty() {
                self.tiles.remove(&key);
            }
        }
    }
}

/// A stratum, a chunk and a tile of the chunk's grid for that stratum.
type TileKey = (u64, [i32; 2], [u32; 2]);

/// The scatter of one chunk of a world: a child of the world's root, parent
/// of the chunk's [`ScatterTile`]s.
///
/// There is one for a chunk whether its near self, its far self or both are
/// streamed in, and it is shown once either of them is ready.
#[derive(Component, Clone, Debug)]
#[require(Transform, Visibility)]
pub struct ScatterChunk {
    /// The [`AshlarWorld`] root the chunk belongs to.
    pub world: Entity,
    /// The chunk's grid coordinates `[cx, cz]`.
    pub coords: [i32; 2],
    /// The chunk's scatter file.
    pub file: Handle<ScatterAsset>,
    /// The cooked prop of each species the world's manifest names.
    pub species: BTreeMap<String, Handle<BakedBuildingAsset>>,
    /// The library that dresses the props.
    pub materials: Handle<MaterialLibraryAsset>,
}

/// On a [`ScatterChunk`] whose tiles have been spawned, or whose file failed.
#[derive(Component, Debug, Default)]
pub struct ScatterChunkBuilt {
    tiles: Vec<(TileKey, Entity)>,
}

/// One piece of one mesh level of a species, as a tile draws it: a mesh in
/// ashlar's compact vertex layout and the surface material it wears.
#[derive(Clone, Debug)]
pub struct ScatterPiece {
    /// The piece's mesh, as a cooked file's
    /// [`mesh_handles`](BakedBuildingAsset::mesh_handles) hold it.
    pub mesh: Handle<Mesh>,
    /// The material whose bind group and fragment stage shade the piece.
    pub material: Handle<AntiTilingMaterial>,
    /// Where the piece stands in the plant's own frame.
    pub translation: Vec3,
    /// How the piece is turned in the plant's own frame.
    pub rotation: Quat,
    /// Whether the piece is drawn into shadow maps.
    pub casts_shadows: bool,
    /// Whether the material passes diffuse light, and so receives the shadow
    /// of what is behind it.
    pub transmits: bool,
}

/// One mesh level of a species: its pieces, and the distance it is drawn to.
#[derive(Clone, Debug)]
pub struct ScatterLevel {
    /// Metres at which the level hands over to the next, or past which
    /// nothing is drawn if it is the last. `None` is drawn at any distance.
    pub until: Option<f32>,
    /// The pieces drawn for every plant at this level.
    pub pieces: Vec<ScatterPiece>,
}

/// The impostor of a species: what a plant is drawn as past its last mesh
/// level.
#[derive(Clone, Debug)]
pub struct ScatterImpostor {
    /// Metres past which nothing is drawn. `None` is drawn at any distance.
    pub until: Option<f32>,
    /// The quad [`impostor_quad`](crate::impostor::impostor_quad) makes for
    /// the impostor's layout.
    pub quad: Handle<Mesh>,
    /// The material whose bind group and fragment stage shade the quad.
    pub material: Handle<ImpostorMaterial>,
}

/// What a plant of one species is drawn as at every distance.
#[derive(Clone, Debug)]
pub struct ScatterLadder {
    /// The species' mesh levels, nearest first.
    pub levels: Vec<ScatterLevel>,
    /// What is drawn past the last mesh level, if anything.
    pub impostor: Option<ScatterImpostor>,
    /// The box of one plant in its own frame, which a tile's box is grown
    /// from.
    pub bounds: [Vec3; 2],
}

/// Which vertex stage draws a piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PieceKind {
    /// A cooked mesh in ashlar's compact vertex layout.
    Surface,
    /// An impostor's quad.
    Impostor,
}

/// One piece of one rung as the render world draws it.
#[derive(Clone, Debug)]
pub(crate) struct RungPiece {
    pub(crate) kind: PieceKind,
    pub(crate) mesh: Handle<Mesh>,
    pub(crate) material: UntypedHandle,
    pub(crate) translation: Vec3,
    pub(crate) rotation: Quat,
    pub(crate) casts_shadows: bool,
    pub(crate) transmits: bool,
}

/// The ladder of one species in one material library.
#[derive(Debug)]
pub(crate) struct LevelTable {
    /// Where each rung ends, `None` for one drawn at any distance.
    untils: Vec<Option<f32>>,
    /// The pieces of each rung: the mesh levels, and then the impostor's quad
    /// if the species has one.
    rungs: Vec<Arc<[RungPiece]>>,
    /// Whether the last rung is the impostor.
    impostor: bool,
    /// The prop's box in its own frame.
    bounds: [Vec3; 2],
}

impl LevelTable {
    fn new(ladder: ScatterLadder) -> Self {
        let ScatterLadder {
            levels,
            impostor,
            bounds,
        } = ladder;
        let mut untils: Vec<Option<f32>> = levels.iter().map(|level| level.until).collect();
        let mut rungs: Vec<Arc<[RungPiece]>> = levels
            .into_iter()
            .map(|level| {
                level
                    .pieces
                    .into_iter()
                    .map(|piece| RungPiece {
                        kind: PieceKind::Surface,
                        mesh: piece.mesh,
                        material: piece.material.untyped(),
                        translation: piece.translation,
                        rotation: piece.rotation,
                        casts_shadows: piece.casts_shadows,
                        transmits: piece.transmits,
                    })
                    .collect()
            })
            .collect();
        let has_impostor = impostor.is_some();
        if let Some(impostor) = impostor {
            untils.push(impostor.until);
            rungs.push(Arc::from([RungPiece {
                kind: PieceKind::Impostor,
                mesh: impostor.quad,
                material: impostor.material.untyped(),
                translation: Vec3::ZERO,
                rotation: Quat::IDENTITY,
                casts_shadows: false,
                transmits: false,
            }]));
        }
        Self {
            untils,
            rungs,
            impostor: has_impostor,
            bounds,
        }
    }

    /// The rung of this index as a game names it.
    fn level(&self, rung: usize) -> TileLevel {
        if rung >= self.rungs.len() {
            TileLevel::Beyond
        } else if self.impostor && rung + 1 == self.rungs.len() {
            TileLevel::Impostor
        } else {
            TileLevel::Mesh(rung)
        }
    }
}

/// One tile of one layer of a chunk's scatter: every plant of a species that
/// stands in one square of the chunk, drawn as instances.
#[derive(Component, Debug)]
#[require(Transform, Visibility, VisibilityClass)]
#[component(on_add = add_visibility_class::<ScatterTile>)]
pub struct ScatterTile {
    species: Arc<str>,
    stratum: Arc<str>,
    /// Every plant of the tile, hidden ones included, in rank order.
    points: Vec<(ScatterId, ScatterInstance)>,
    table: Arc<LevelTable>,
    pub(crate) settings: ScatterLayerSettings,
    /// The tile's cells, in the order their plants are packed.
    cells: Vec<TileCell>,
    /// The plants that are not hidden, packed for the instance buffer, cell
    /// by cell and in rank order within a cell.
    pub(crate) bytes: Arc<Vec<u8>>,
    /// Every packed plant as one run.
    whole: Arc<[Range<u32>]>,
    /// How many plants `bytes` holds.
    shown: u32,
    /// Counts the times `bytes` was rebuilt.
    pub(crate) revision: u32,
    /// The rungs some plant of the tile is at this frame, or `None` before
    /// the tile's first.
    rungs: Option<Range<usize>>,
    /// What each rung drawn this frame is handed.
    spans: Vec<RungSpan>,
    /// How this frame's plants are handed from rung to rung.
    pub(crate) handover: Handover,
    /// The tile's box in its own frame.
    min: Vec3,
    max: Vec3,
}

impl ScatterTile {
    /// A tile of a game's own points, for a game that places plants itself
    /// and wants them drawn as a world's scatter is.
    ///
    /// `points` are local to the entity the tile is put on, in rank order: a
    /// thinned tile keeps the plants that come first. `ladder` is what a
    /// plant of the species is drawn as. `settings` are the tile's until
    /// [`ScatterSettings`] next changes, when it takes the ones its species
    /// and stratum have there. Spawn the tile with a `Transform`
    /// and its [`aabb`](Self::aabb); a plant whose id is in [`ScatterHidden`]
    /// when the tile is made is left out until the tile is made again.
    #[must_use]
    pub fn from_points(
        species: &str,
        stratum: &str,
        points: Vec<(ScatterId, ScatterInstance)>,
        ladder: ScatterLadder,
        settings: ScatterLayerSettings,
        hidden: &ScatterHidden,
    ) -> Self {
        let table = Arc::new(LevelTable::new(ladder));
        Self::build(
            species.into(),
            stratum.into(),
            points,
            table,
            settings,
            &hidden.0,
        )
    }

    /// The tile of `points`, with its box and its packed plants.
    fn build(
        species: Arc<str>,
        stratum: Arc<str>,
        points: Vec<(ScatterId, ScatterInstance)>,
        table: Arc<LevelTable>,
        settings: ScatterLayerSettings,
        hidden: &HashSet<ScatterId>,
    ) -> Self {
        let [low, high] = table.bounds;
        let reach = low
            .x
            .abs()
            .max(high.x.abs())
            .hypot(low.z.abs().max(high.z.abs()));
        let widest = settings.thinning.widest();
        // A plant that leans to the slope swings its top sideways by up to
        // its height, and dips its rim by up to its width.
        let leans = settings.follow_slope > 0.0;
        let tall = if leans {
            low.y.abs().max(high.y.abs())
        } else {
            0.0
        };
        let dip = if leans { reach * widest } else { 0.0 };
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for (_, instance) in &points {
            let at = Vec3::from(instance.position);
            let r = (reach * widest).hypot(tall) * instance.scale + SWAY_MARGIN;
            let (down, up) = (
                (low.y.min(0.0) - dip) * instance.scale,
                (high.y.max(0.0) + dip) * instance.scale,
            );
            min = min.min(at + Vec3::new(-r, down, -r));
            max = max.max(at + Vec3::new(r, up, r));
        }
        if points.is_empty() {
            (min, max) = (Vec3::ZERO, Vec3::ZERO);
        }
        let cells = TileCell::split(&points);
        let mut tile = Self {
            species,
            stratum,
            points,
            table,
            settings,
            cells,
            bytes: Arc::default(),
            whole: Arc::from([]),
            shown: 0,
            revision: 0,
            rungs: None,
            spans: Vec::new(),
            handover: Handover::NONE,
            min,
            max,
        };
        tile.pack(hidden);
        tile
    }

    /// The species key of the tile's plants.
    #[must_use]
    pub fn species(&self) -> &str {
        &self.species
    }

    /// The id of the stratum the tile's layer belongs to.
    #[must_use]
    pub fn stratum(&self) -> &str {
        &self.stratum
    }

    /// Every plant of the tile with its id, in rank order, hidden ones
    /// included. A position is local to the tile's entity.
    pub fn points(&self) -> impl Iterator<Item = (ScatterId, &ScatterInstance)> {
        self.points.iter().map(|(id, instance)| (*id, instance))
    }

    /// How many of the tile's plants are not hidden.
    #[must_use]
    pub fn shown(&self) -> u32 {
        self.shown
    }

    /// How many instances the tile handed to the GPU on the last frame, over
    /// every rung it drew. A plant in a cell that lies across a boundary is
    /// handed once to each side, and drawn by one. With thinning or a reach
    /// the vertex stage draws fewer still, each by its own distance.
    #[must_use]
    pub fn drawn(&self) -> u32 {
        self.spans
            .iter()
            .flat_map(|span| span.ranges.iter())
            .map(|range| range.end - range.start)
            .sum()
    }

    /// The nearest rung the tile drew on the last frame, [`TileLevel::Beyond`]
    /// if it drew none, or `None` before its first frame.
    #[must_use]
    pub fn level(&self) -> Option<TileLevel> {
        let rungs = self.rungs.as_ref()?;
        Some(if rungs.is_empty() {
            TileLevel::Beyond
        } else {
            self.table.level(rungs.start)
        })
    }

    /// Every rung the tile drew on the last frame, nearest first. A tile
    /// whose plants lie across a boundary draws the rungs on both sides, and
    /// each plant is drawn at one of them.
    pub fn levels(&self) -> impl Iterator<Item = TileLevel> + '_ {
        self.rungs
            .clone()
            .unwrap_or(0..0)
            .map(|rung| self.table.level(rung))
    }

    /// The rung a plant `distance` metres from the camera is drawn at where a
    /// pass cannot dissolve it, by the rule the vertex stage follows.
    #[must_use]
    pub fn level_of(&self, distance: f32, seed: u16) -> TileLevel {
        let own = self.handover.own_distance(distance, seed);
        Handover::rung_of(&self.table.untils, own)
            .map_or(TileLevel::Beyond, |rung| self.table.level(rung))
    }

    /// How many mesh levels the tile's species has.
    #[must_use]
    pub fn mesh_levels(&self) -> usize {
        self.table.rungs.len() - usize::from(self.table.impostor)
    }

    /// Whether the tile's species has an impostor past its last mesh level.
    #[must_use]
    pub fn has_impostor(&self) -> bool {
        self.table.impostor
    }

    /// The rungs the tile draws this frame: for each its index, where it
    /// starts and ends in metres, whether a plant may be part way through
    /// one of its boundaries, the runs of the tile's buffer it is handed,
    /// and its pieces.
    pub(crate) fn draws(&self) -> impl Iterator<Item = RungDraw<'_>> {
        let untils = &self.table.untils;
        self.spans.iter().filter_map(move |span| {
            Some(RungDraw {
                rung: span.rung,
                start: span
                    .rung
                    .checked_sub(1)
                    .and_then(|before| untils.get(before).copied().flatten())
                    .unwrap_or(0.0),
                end: untils.get(span.rung).copied().flatten().unwrap_or(f32::MAX),
                dissolves: span.dissolves,
                ranges: &span.ranges,
                pieces: self.table.rungs.get(span.rung)?,
            })
        })
    }

    /// Works out what the tile draws for cameras at `eyes`, in the tile's own
    /// frame, where a metre of the tile is `scale` metres of the world.
    fn choose(&mut self, eyes: &[Vec3], scale: f32, handover: Handover) {
        let span = |min: Vec3, max: Vec3| {
            let (mut near, mut far) = (f32::INFINITY, 0.0_f32);
            for &eye in eyes {
                near = near.min(tiles::distance_to_box(eye, min, max) * scale);
                far = far.max(tiles::farthest_in_box(eye, min, max) * scale);
            }
            (near, far)
        };
        let untils = &self.table.untils;
        let (near, far) = span(self.min, self.max);
        let rungs = handover.rungs(untils, near, far);
        self.handover = handover;
        self.spans.clear();
        let share = self.settings.share(near);
        // Inside one rung and unthinned, a tile is one run of every plant.
        if rungs.len() == 1 && share * (1.0 + tiles::SHARE_EDGE) >= 1.0 {
            self.spans.push(RungSpan {
                rung: rungs.start,
                dissolves: handover.dissolves(untils, rungs.start, near, far),
                ranges: self.whole.clone(),
            });
        } else if share > 0.0 {
            // Otherwise each rung is handed the cells that may hold a plant
            // of its own, and of each cell the plants its share may draw.
            let cells: Vec<(Range<usize>, Range<u32>)> = self
                .cells
                .iter()
                .map(|cell| {
                    let (near, far) = span(cell.min, cell.max);
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "a cell's plants, far under 2^32"
                    )]
                    let kept = tiles::kept(&cell.ranks, self.settings.share(near)) as u32;
                    (
                        handover.rungs(untils, near, far),
                        cell.start..cell.start + kept,
                    )
                })
                .collect();
            for rung in rungs.clone() {
                let mut ranges: Vec<Range<u32>> = Vec::new();
                for (of_cell, run) in &cells {
                    if run.is_empty() || !of_cell.contains(&rung) {
                        continue;
                    }
                    match ranges.last_mut() {
                        Some(last) if last.end == run.start => last.end = run.end,
                        _ => ranges.push(run.clone()),
                    }
                }
                if !ranges.is_empty() {
                    self.spans.push(RungSpan {
                        rung,
                        dissolves: handover.dissolves(untils, rung, near, far),
                        ranges: ranges.into(),
                    });
                }
            }
        }
        self.rungs = Some(rungs);
    }

    /// The box around the tile's plants in the tile's own frame, which the
    /// tile's entity carries as its `Aabb`.
    #[must_use]
    pub fn aabb(&self) -> Aabb {
        Aabb::from_min_max(self.min, self.max)
    }

    /// Packs the plants `hidden` does not name, cell by cell, each with its
    /// rank among them.
    fn pack(&mut self, hidden: &HashSet<ScatterId>) {
        // A plant's place in rank order among the plants that are drawn.
        let mut places: Vec<Option<u32>> = Vec::with_capacity(self.points.len());
        let mut shown = 0_u32;
        for (id, _) in &self.points {
            places.push((!hidden.contains(id)).then(|| {
                shown += 1;
                shown - 1
            }));
        }
        let mut bytes = Vec::with_capacity(shown as usize * tiles::INSTANCE_BYTES);
        let mut packed = 0_u32;
        for cell in &mut self.cells {
            cell.start = packed;
            cell.ranks.clear();
            for &member in &cell.members {
                let Some(place) = places[member as usize] else {
                    continue;
                };
                let rank = tiles::rank_step(place, shown);
                tiles::pack_instance(&mut bytes, &self.points[member as usize].1, rank);
                cell.ranks.push(rank);
                packed += 1;
            }
        }
        self.bytes = Arc::new(bytes);
        self.shown = shown;
        self.whole = if shown > 0 {
            std::iter::once(0..shown).collect()
        } else {
            Arc::from([])
        };
        // The runs of the last frame are of the buffer that was.
        self.spans.clear();
        self.revision = self.revision.wrapping_add(1);
    }
}

/// One cell of a tile: the plants that stand in one square of it.
#[derive(Debug)]
struct TileCell {
    /// Its plants as indices into the tile's points, in rank order.
    members: Vec<u32>,
    /// The box around the feet of its plants.
    min: Vec3,
    max: Vec3,
    /// Where its plants start in the packed buffer.
    start: u32,
    /// The rank of each of its packed plants, ascending.
    ranks: Vec<u16>,
}

impl TileCell {
    /// Cuts the square around `points` into [`CELLS_A_SIDE`] cells a side and
    /// leaves out the cells no plant stands in.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a cell index held to the grid before it narrows"
    )]
    fn split(points: &[(ScatterId, ScatterInstance)]) -> Vec<Self> {
        let mut low = Vec3::splat(f32::INFINITY);
        let mut high = Vec3::splat(f32::NEG_INFINITY);
        for (_, instance) in points {
            low = low.min(Vec3::from(instance.position));
            high = high.max(Vec3::from(instance.position));
        }
        let side = (high - low).max(Vec3::splat(1.0e-3));
        let last = (CELLS_A_SIDE - 1) as f32;
        let mut cells: Vec<Option<Self>> = (0..CELLS_A_SIDE * CELLS_A_SIDE).map(|_| None).collect();
        for (index, (_, instance)) in points.iter().enumerate() {
            let at = Vec3::from(instance.position);
            let along = ((at - low) / side * CELLS_A_SIDE as f32)
                .floor()
                .clamp(Vec3::ZERO, Vec3::splat(last));
            let cell =
                cells[along.z as usize * CELLS_A_SIDE + along.x as usize].get_or_insert(Self {
                    members: Vec::new(),
                    min: at,
                    max: at,
                    start: 0,
                    ranks: Vec::new(),
                });
            cell.members.push(index as u32);
            cell.min = cell.min.min(at);
            cell.max = cell.max.max(at);
        }
        cells.into_iter().flatten().collect()
    }
}

/// What one rung of a tile is handed on a frame.
#[derive(Debug)]
struct RungSpan {
    rung: usize,
    /// Whether a plant of the tile may be part way through a boundary of the
    /// rung.
    dissolves: bool,
    /// Runs of the tile's packed buffer.
    ranges: Arc<[Range<u32>]>,
}

/// One rung a tile draws on a frame.
pub(crate) struct RungDraw<'a> {
    pub(crate) rung: usize,
    /// Metres from which a plant is drawn at this rung, and to which.
    pub(crate) start: f32,
    pub(crate) end: f32,
    /// Whether the rung's draws need the dither that dissolves a plant.
    pub(crate) dissolves: bool,
    /// The runs of the tile's packed buffer the rung is handed.
    pub(crate) ranges: &'a Arc<[Range<u32>]>,
    pub(crate) pieces: &'a Arc<[RungPiece]>,
}

/// Builds the tiles of one layer: the split, the ids and the boxes, with no
/// asset or ECS in it.
///
/// Returns each tile's place on the grid and the tile, ready to spawn.
fn layer_tiles(
    file: &ScatterFile,
    layer_index: usize,
    table: &Arc<LevelTable>,
    settings: ScatterLayerSettings,
    count: u32,
    hidden: &HashSet<ScatterId>,
) -> Vec<([u32; 2], ScatterTile)> {
    let Some(layer) = file.layers.get(layer_index) else {
        return Vec::new();
    };
    let stratum = file
        .strata
        .get(layer.stratum as usize)
        .map_or("", |stratum| stratum.id.as_str());
    let (species, stratum): (Arc<str>, Arc<str>) = (layer.species.as_str().into(), stratum.into());
    tiles::split_layer(layer, file.chunk_size, count)
        .into_iter()
        .map(|split| {
            let points: Vec<(ScatterId, ScatterInstance)> = split
                .points
                .iter()
                .filter_map(|&at| {
                    let instance = *layer.points.get(at as usize)?;
                    Some((file.id(layer_index, at as usize)?, instance))
                })
                .collect();
            let tile = ScatterTile::build(
                species.clone(),
                stratum.clone(),
                points,
                table.clone(),
                settings,
                hidden,
            );
            (split.tile, tile)
        })
        .collect()
}

/// What a cooked prop's ladder gives scatter: where each mesh level ends, and
/// the index and the end of the impostor's level if one follows them.
///
/// Each level is given as its end, whether it has pieces and whether it has
/// an impostor. The mesh levels stop at the last level that has pieces. With
/// `to_the_end` that level is drawn to where the whole ladder ends and there
/// is no impostor, as [`FarLevels::LastMeshLevel`] draws a prop.
fn level_ends(
    levels: impl Iterator<Item = (Option<f32>, bool, bool)>,
    to_the_end: bool,
) -> (Vec<Option<f32>>, Option<(usize, Option<f32>)>) {
    let all: Vec<(Option<f32>, bool, bool)> = levels.collect();
    let Some(last) = all.iter().rposition(|&(_, has_pieces, _)| has_pieces) else {
        return (Vec::new(), None);
    };
    let mut untils: Vec<Option<f32>> = all[..=last].iter().map(|&(until, _, _)| until).collect();
    if to_the_end {
        untils[last] = all.last().and_then(|&(until, _, _)| until);
        return (untils, None);
    }
    let impostor = all
        .iter()
        .enumerate()
        .skip(last + 1)
        .find(|&(_, &(_, _, has_impostor))| has_impostor)
        .map(|(index, &(until, _, _))| (index, until));
    (untils, impostor)
}

/// Rebuilds the chunks whose scatter file, a species' prop or the library
/// that dresses them changed on disk.
///
/// It runs after the spawn set, so `AshlarPlugin` has let go of the cached
/// materials and impostors of the changed files before a chunk is built
/// again.
fn reload_scatter_files(
    mut commands: Commands,
    mut files: MessageReader<AssetEvent<ScatterAsset>>,
    mut props: MessageReader<AssetEvent<BakedBuildingAsset>>,
    mut libraries: MessageReader<AssetEvent<MaterialLibraryAsset>>,
    chunks: Query<(Entity, &ScatterChunk, &ScatterChunkBuilt)>,
    mut index: ResMut<ScatterIndex>,
) {
    let files = AssetChanges::read(&mut files).modified;
    let props = AssetChanges::read(&mut props).modified;
    let libraries = AssetChanges::read(&mut libraries).modified;
    if files.is_empty() && props.is_empty() && libraries.is_empty() {
        return;
    }
    for (entity, chunk, built) in &chunks {
        let changed = files.contains(&chunk.file.id())
            || libraries.contains(&chunk.materials.id())
            || chunk
                .species
                .values()
                .any(|prop| props.contains(&prop.id()));
        if !changed {
            continue;
        }
        for &(key, tile) in &built.tiles {
            index.leave(chunk.world, key, tile);
            commands.entity(tile).despawn();
        }
        index.uproot_chunk(chunk.world, chunk.coords);
        commands.entity(entity).remove::<ScatterChunkBuilt>();
    }
}

/// Keeps one [`ScatterChunk`] for every streamed chunk whose manifest entry
/// names a scatter file, and shows it once the chunk's ground is.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a chunk's centre narrows from f64 to Bevy's f32"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its dependencies"
)]
fn sync_scatter_chunks(
    mut commands: Commands,
    server: Res<AssetServer>,
    manifests: Res<Assets<WorldManifestAsset>>,
    worlds: Query<(Entity, &AshlarWorld, &AshlarLoadedChunks)>,
    ready: Query<(), With<AshlarChunkReady>>,
    mut chunks: Query<&mut Visibility, With<ScatterChunk>>,
    mut index: ResMut<ScatterIndex>,
    // Every streamed chunk seen, and its scatter chunk if it has one.
    mut known: Local<HashMap<(Entity, [i32; 2]), Option<Entity>>>,
) {
    known.retain(|(world, coords), scatter| {
        let wanted = worlds.get(*world).is_ok_and(|(_, _, loaded)| {
            loaded.active.contains_key(coords) || loaded.far.contains_key(coords)
        });
        if !wanted && let Some(entity) = *scatter {
            // By its world and coordinates and not by its entity: a world's
            // root that was despawned took the scatter chunk with it.
            index.forget_chunk(*world, *coords);
            if let Ok(mut entity) = commands.get_entity(entity) {
                entity.despawn();
            }
        }
        wanted
    });

    for (world_entity, world, loaded) in &worlds {
        let Some(WorldManifestAsset(manifest)) = manifests.get(&world.manifest) else {
            continue;
        };
        for (coords, chunk_entity) in loaded.active.iter().chain(&loaded.far) {
            match known.get(&(world_entity, *coords)) {
                Some(Some(scatter)) => {
                    if ready.contains(*chunk_entity)
                        && let Ok(mut visibility) = chunks.get_mut(*scatter)
                        && *visibility != Visibility::Inherited
                    {
                        *visibility = Visibility::Inherited;
                    }
                }
                Some(None) => {}
                None => {
                    let entry = manifest
                        .chunks
                        .iter()
                        .find(|chunk| chunk.coords == *coords)
                        .and_then(|chunk| Some((chunk, chunk.scatter_asset.as_ref()?)));
                    let Some((chunk, file)) = entry else {
                        known.insert((world_entity, *coords), None);
                        continue;
                    };
                    // Paths are relative to the asset root of the source the
                    // manifest came from.
                    let source = server
                        .get_path(world.manifest.id())
                        .map(|path| path.source().clone_owned());
                    let resolve = |path: &str| match &source {
                        Some(source) if !path.contains("://") => in_source(path, source),
                        _ => bevy::asset::AssetPath::from(path.to_owned()),
                    };
                    let species = manifest
                        .scatter_species
                        .iter()
                        .map(|(key, path)| (key.clone(), server.load(resolve(path))))
                        .collect();
                    let scatter = commands
                        .spawn((
                            ScatterChunk {
                                world: world_entity,
                                coords: *coords,
                                file: server.load(resolve(file)),
                                species,
                                materials: world.materials.clone(),
                            },
                            Transform::from_xyz(
                                chunk.center_xz[0] as f32,
                                0.0,
                                chunk.center_xz[1] as f32,
                            ),
                            Visibility::Hidden,
                            ChildOf(world_entity),
                        ))
                        .id();
                    known.insert((world_entity, *coords), Some(scatter));
                }
            }
        }
    }
}

/// Spawns the tiles of each [`ScatterChunk`] whose file, props and library
/// have loaded, a few chunks a frame.
#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its dependencies"
)]
#[expect(
    clippy::too_many_lines,
    reason = "one chunk from its loaded files to its spawned tiles, which share the running state"
)]
fn build_scatter_tiles(
    mut commands: Commands,
    chunks: Query<(Entity, &ScatterChunk), Without<ScatterChunkBuilt>>,
    server: Res<AssetServer>,
    files: Res<Assets<ScatterAsset>>,
    props: Res<Assets<BakedBuildingAsset>>,
    libraries: Res<Assets<MaterialLibraryAsset>>,
    (mut meshes, mut standard, mut surfaces, mut impostors): (
        ResMut<Assets<Mesh>>,
        ResMut<Assets<StandardMaterial>>,
        ResMut<Assets<AntiTilingMaterial>>,
        Option<ResMut<Assets<ImpostorMaterial>>>,
    ),
    mut cache: ResMut<AshlarCache>,
    provider: Option<Res<crate::AshlarPieceMaterials>>,
    far_levels: Option<Res<FarLevels>>,
    settings: Res<ScatterSettings>,
    hidden: Res<ScatterHidden>,
    mut index: ResMut<ScatterIndex>,
) {
    let to_the_end = far_levels.is_some_and(|far| *far == FarLevels::LastMeshLevel);
    let mut budget = settings.chunks_per_frame.max(1);
    for (entity, chunk) in &chunks {
        if budget == 0 {
            break;
        }
        let failed = std::iter::once(chunk.file.id().untyped())
            .chain(chunk.species.values().map(|prop| prop.id().untyped()))
            .chain([chunk.materials.id().untyped()])
            .find_map(|id| match server.get_load_state(id) {
                Some(LoadState::Failed(error)) => Some(error),
                _ => None,
            });
        if let Some(error) = failed {
            tracing::error!(
                "the scatter of chunk {:?} is not drawn, a file failed to load: {error}",
                chunk.coords
            );
            commands.entity(entity).insert(ScatterChunkBuilt::default());
            continue;
        }
        let (Some(ScatterAsset(file)), Some(library)) =
            (files.get(&chunk.file), libraries.get(&chunk.materials))
        else {
            continue;
        };
        // Every species a layer with points names has to be in before any
        // tile is built, so a chunk's plants arrive together.
        let needed = || {
            file.layers
                .iter()
                .filter(|layer| !layer.points.is_empty())
                .map(|layer| layer.species.as_str())
        };
        if needed().any(|species| {
            chunk
                .species
                .get(species)
                .is_some_and(|prop| props.get(prop).is_none())
        }) {
            continue;
        }
        budget -= 1;

        let mut cx = crate::UploadContext {
            server: &server,
            meshes: &mut meshes,
            materials: &mut standard,
            anti_tiled: Some(&mut surfaces),
        };
        let mut tables: HashMap<&str, Option<Arc<LevelTable>>> = HashMap::new();
        let mut built = ScatterChunkBuilt::default();
        for (layer_index, layer) in file.layers.iter().enumerate() {
            if layer.points.is_empty() {
                continue;
            }
            let table = tables.entry(layer.species.as_str()).or_insert_with(|| {
                let Some(prop) = chunk.species.get(&layer.species) else {
                    tracing::error!(
                        "the world's manifest names no prop for scatter species {:?}",
                        layer.species
                    );
                    return None;
                };
                let asset = props.get(prop)?;
                match level_table(
                    (prop.id(), asset),
                    (chunk.materials.id(), library),
                    to_the_end,
                    &mut cache,
                    (&mut cx, provider.as_deref(), impostors.as_deref_mut()),
                ) {
                    Ok(table) => Some(Arc::new(table)),
                    Err(error) => {
                        tracing::error!(
                            "scatter species {:?} is not drawn: {error:#}",
                            layer.species
                        );
                        None
                    }
                }
            });
            let Some(table) = table.clone() else {
                continue;
            };
            let Some(stratum) = file.strata.get(layer.stratum as usize) else {
                continue;
            };
            let (count, _) = tiles::tile_grid(
                stratum.footprint,
                file.chunk_size,
                settings.tile_footprints,
                settings.min_tile_side_of(&stratum.id),
            );
            let drawn_as = settings.layer_of(&layer.species, &stratum.id);
            let hash = ashlar::scatter::stratum_hash(&stratum.id);
            for (place, tile) in layer_tiles(file, layer_index, &table, drawn_as, count, &hidden.0)
            {
                let aabb = tile.aabb();
                let id = commands
                    .spawn((
                        tile,
                        Transform::IDENTITY,
                        Visibility::Inherited,
                        aabb,
                        ChildOf(entity),
                    ))
                    .id();
                let key = (hash, chunk.coords, place);
                index.enter(
                    chunk.world,
                    key,
                    (stratum.footprint, file.chunk_size, count),
                    id,
                );
                built.tiles.push((key, id));
            }
        }
        index.plant_chunk(chunk, file, &props);
        commands.entity(entity).insert(built);
    }
}

/// The ladder of `asset` dressed by `library`, each piece with the material a
/// prop of the same file wears, and the impostor a prop of it would draw.
fn level_table(
    (asset_id, asset): (AssetId<BakedBuildingAsset>, &BakedBuildingAsset),
    (library_id, library): (AssetId<MaterialLibraryAsset>, &MaterialLibraryAsset),
    to_the_end: bool,
    cache: &mut AshlarCache,
    (cx, provider, impostors): (
        &mut crate::UploadContext<'_>,
        Option<&crate::AshlarPieceMaterials>,
        Option<&mut Assets<ImpostorMaterial>>,
    ),
) -> anyhow::Result<LevelTable> {
    let cooked = asset.cooked();
    let library = &library.0;
    let pivots: HashMap<&str, Vec3> = cooked
        .group_pivots()
        .into_iter()
        .map(|(id, pivot)| (id, Vec3::from(pivot)))
        .collect();
    let (untils, impostor) = level_ends(
        (0..cooked.levels.len()).map(|index| {
            (
                cooked.levels[index].until,
                cooked.pieces(index).next().is_some(),
                cooked.levels[index].impostor.is_some(),
            )
        }),
        to_the_end,
    );
    let mut levels = Vec::with_capacity(untils.len());
    for index in 0..untils.len() {
        let cast_shadows = cooked.levels[index].cast_shadows;
        let mut pieces = Vec::new();
        for piece in cooked.pieces(index) {
            anyhow::ensure!(
                piece.joint.is_none(),
                "a piece of the prop hangs from a joint, which scatter does not move"
            );
            let definition = crate::definition(library, piece.binding)
                .with_context(|| format!("material {}", piece.binding))?;
            let label = format!("a scattered piece of {}", cooked.id);
            crate::files_only(&definition, piece.binding, &label)?;
            let cached = cache.material(
                (library_id, library),
                piece.binding,
                &definition,
                provider,
                cx,
            )?;
            let crate::MaterialHandle::AntiTiled(material) = cached.handle().clone() else {
                anyhow::bail!(
                    "material {} is not ashlar's surface material, and scatter draws no other",
                    piece.binding
                );
            };
            let transmits = cx
                .anti_tiled
                .as_deref()
                .and_then(|surfaces| surfaces.get(&material))
                .is_some_and(|surface| surface.base.diffuse_transmission > 0.0);
            let mesh = asset
                .mesh_handles()
                .get(piece.mesh as usize)
                .with_context(|| format!("the prop has no mesh {}", piece.mesh))?
                .clone();
            let pivot = match piece.origin {
                ashlar::PieceOrigin::Group { group, .. } => {
                    pivots.get(group).copied().unwrap_or(Vec3::ZERO)
                }
                _ => Vec3::ZERO,
            };
            let rotation = piece.pose.rotation.as_quat();
            pieces.push(ScatterPiece {
                mesh,
                material,
                translation: piece.pose.translation.as_vec3() + rotation * pivot,
                rotation,
                casts_shadows: cast_shadows
                    && definition.water.is_none()
                    && definition.stained_glass.is_none()
                    && definition.glazing.is_none(),
                transmits,
            });
        }
        levels.push(ScatterLevel {
            until: untils[index],
            pieces,
        });
    }
    // An app without the impostor material's assets draws no impostor, and
    // the ladder ends at its last mesh level.
    let impostor = impostor.zip(impostors).and_then(|((index, until), store)| {
        let baked = cooked.levels[index].impostor.as_ref()?;
        let (quad, material, _) =
            cache.impostor(asset_id, index, baked, cx.server, cx.meshes, store);
        Some(ScatterImpostor {
            until,
            quad,
            material,
        })
    });
    Ok(LevelTable::new(ScatterLadder {
        levels,
        impostor,
        bounds: cooked.bounds.map(ashlar::glam::DVec3::as_vec3),
    }))
}

/// Rewrites the instance buffers of the tiles that hold an id which entered
/// or left [`ScatterHidden`] since the last frame.
fn apply_scatter_hidden(
    hidden: Res<ScatterHidden>,
    index: Res<ScatterIndex>,
    mut tiles: Query<&mut ScatterTile>,
    mut previous: Local<HashSet<ScatterId>>,
) {
    if !hidden.is_changed() {
        return;
    }
    let mut touched: Vec<Entity> = Vec::new();
    for id in hidden.0.symmetric_difference(&previous) {
        for tile in index.tiles(*id) {
            if !touched.contains(&tile) {
                touched.push(tile);
            }
        }
    }
    for entity in touched {
        if let Ok(mut tile) = tiles.get_mut(entity) {
            tile.pack(&hidden.0);
        }
    }
    previous.clone_from(&hidden.0);
}

/// Works out the rungs each tile draws and which of its plants it hands to
/// each, from how near and how far its box and its cells are from the 3D
/// cameras, and notes where the camera that thins shadows stands.
fn choose_tile_levels(
    settings: Res<ScatterSettings>,
    mut eye: ResMut<ScatterEye>,
    cameras: Query<(&GlobalTransform, &Camera), With<Camera3d>>,
    mut tiles: Query<(&mut ScatterTile, &GlobalTransform)>,
) {
    // A camera that is switched off draws nothing, and a tile near it has
    // no rung to draw for it.
    let active = || cameras.iter().filter(|(_, camera)| camera.is_active);
    let eyes: Vec<Vec3> = active()
        .map(|(transform, _)| transform.translation())
        .collect();
    if eyes.is_empty() {
        return;
    }
    let first = active()
        .min_by_key(|(_, camera)| camera.order)
        .map_or(eyes[0], |(transform, _)| transform.translation());
    eye.set_if_neq(ScatterEye(first));
    let retune = settings.is_changed();
    tiles.par_iter_mut().for_each(|(mut tile, transform)| {
        let to_local = transform.affine().inverse();
        let scale = transform.affine().matrix3.x_axis.length();
        let local: Vec<Vec3> = eyes
            .iter()
            .map(|&eye| to_local.transform_point3(eye))
            .collect();
        let tile = tile.bypass_change_detection();
        if retune {
            tile.settings = settings.layer_of(&tile.species, &tile.stratum);
        }
        tile.choose(&local, scale, settings.handover);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use ashlar::scatter::{ScatterFileLayer, ScatterFileStratum};

    /// A 64 m chunk at `[1, 0]` with one stratum of 4 m cells and one layer
    /// of a plant in every cell, in rank order.
    #[expect(
        clippy::cast_precision_loss,
        reason = "a lattice of sixteen cells a side"
    )]
    fn file() -> ScatterFile {
        let mut points = Vec::new();
        for iz in 0..16 {
            for ix in 0..16 {
                points.push(ScatterInstance {
                    position: [
                        (ix as f32 + 0.5) * 4.0 - 32.0,
                        2.0,
                        (iz as f32 + 0.5) * 4.0 - 32.0,
                    ],
                    yaw: 0.0,
                    scale: 1.0,
                    rank: (points.len() as f32 + 0.5) / 256.0,
                    // Half way round `SEED_SPREAD`: a plant that measures
                    // its distance as it is.
                    seed: 32768,
                    ..default()
                });
            }
        }
        ScatterFile {
            coords: [1, 0],
            chunk_size: 64.0,
            strata: vec![ScatterFileStratum {
                id: "trees".into(),
                footprint: 4.0,
            }],
            layers: vec![ScatterFileLayer {
                stratum: 0,
                id: "oak".into(),
                species: "oak".into(),
                scale_range: [1.0, 1.0],
                points,
            }],
        }
    }

    fn table() -> Arc<LevelTable> {
        let level = |until| ScatterLevel {
            until: Some(until),
            pieces: Vec::new(),
        };
        Arc::new(LevelTable::new(ScatterLadder {
            levels: vec![level(30.0), level(90.0)],
            impostor: None,
            bounds: [Vec3::new(-2.0, 0.0, -2.0), Vec3::new(2.0, 9.0, 2.0)],
        }))
    }

    /// [`table`] with an impostor from 90 m to 400 m.
    fn table_with_impostor() -> Arc<LevelTable> {
        let level = |until| ScatterLevel {
            until: Some(until),
            pieces: Vec::new(),
        };
        Arc::new(LevelTable::new(ScatterLadder {
            levels: vec![level(30.0), level(90.0)],
            impostor: Some(ScatterImpostor {
                until: Some(400.0),
                quad: Handle::default(),
                material: Handle::default(),
            }),
            bounds: [Vec3::new(-2.0, 0.0, -2.0), Vec3::new(2.0, 9.0, 2.0)],
        }))
    }

    #[test]
    fn a_layer_is_cut_into_tiles_that_keep_rank_order_and_every_point() {
        let file = file();
        let (count, side) = tiles::tile_grid(4.0, 64.0, 8.0, 32.0);
        assert_eq!((count, side), (2, 32.0));
        let tiles = layer_tiles(
            &file,
            0,
            &table(),
            ScatterLayerSettings::PLANTS,
            count,
            &HashSet::new(),
        );
        assert_eq!(tiles.len(), 4);
        let mut seen = 0;
        for (place, tile) in &tiles {
            assert_eq!(tile.shown(), 64);
            assert_eq!(tile.bytes.len(), 64 * tiles::INSTANCE_BYTES);
            seen += tile.points.len();
            assert!(
                tile.points
                    .windows(2)
                    .all(|pair| pair[0].1.rank < pair[1].1.rank),
                "tile {place:?} is out of rank order"
            );
            // The box holds every plant with its crown, and the ground under it.
            for (_, point) in &tile.points {
                let at = Vec3::from(point.position);
                assert!(tile.min.cmple(at - Vec3::new(2.0, 0.0, 2.0)).all());
                assert!(tile.max.cmpge(at + Vec3::new(2.0, 9.0, 2.0)).all());
            }
        }
        assert_eq!(seen, 256);
    }

    #[test]
    fn hiding_a_plant_repacks_its_tile_alone_and_showing_it_brings_it_back() {
        let file = file();
        let mut index = ScatterIndex::default();
        let mut world = World::new();
        let mut entities = Vec::new();
        for (place, tile) in layer_tiles(
            &file,
            0,
            &table(),
            ScatterLayerSettings::PLANTS,
            2,
            &HashSet::new(),
        ) {
            let entity = world.spawn(tile).id();
            let key = (ashlar::scatter::stratum_hash("trees"), file.coords, place);
            index.enter(Entity::PLACEHOLDER, key, (4.0, 64.0, 2), entity);
            entities.push(entity);
        }
        world.insert_resource(index);
        world.insert_resource(ScatterHidden::default());
        let mut schedule = Schedule::default();
        schedule.add_systems(apply_scatter_hidden);
        schedule.run(&mut world);

        // The plant in the chunk's first cell: world x from 32 to 36.
        let id = file.id(0, 0).expect("the first point");
        assert_eq!(id, ScatterId::new("trees", [8, -8]));
        let holders = world.resource::<ScatterIndex>().tiles(id);
        assert_eq!(holders, vec![entities[0]]);

        let revisions = |world: &World| -> Vec<u32> {
            entities
                .iter()
                .map(|&entity| world.get::<ScatterTile>(entity).expect("a tile").revision)
                .collect()
        };
        let before = revisions(&world);
        world.resource_mut::<ScatterHidden>().0.insert(id);
        schedule.run(&mut world);
        let after = revisions(&world);
        assert_eq!(after[0], before[0] + 1, "the plant's tile is repacked");
        assert_eq!(after[1..], before[1..], "and no other tile is");
        let tile = world.get::<ScatterTile>(entities[0]).expect("a tile");
        assert_eq!(tile.shown(), 63);
        assert_eq!(tile.bytes.len(), 63 * tiles::INSTANCE_BYTES);
        assert_eq!(tile.points().count(), 64, "the point is kept, not drawn");

        world.resource_mut::<ScatterHidden>().0.remove(&id);
        schedule.run(&mut world);
        let tile = world.get::<ScatterTile>(entities[0]).expect("a tile");
        assert_eq!(tile.shown(), 64);
    }

    #[test]
    fn a_tile_built_while_a_plant_is_hidden_leaves_it_out() {
        let file = file();
        let hidden: HashSet<ScatterId> = [file.id(0, 0).expect("the first point")].into();
        let tiles = layer_tiles(&file, 0, &table(), ScatterLayerSettings::PLANTS, 2, &hidden);
        assert_eq!(tiles[0].1.shown(), 63);
        assert_eq!(tiles[1].1.shown(), 64);
    }

    /// Checks that every plant the vertex stage draws at a rung, for a camera
    /// at `eye` in the tile's frame, is in a run that rung was handed, and
    /// that no plant is handed twice to one rung.
    fn assert_handed(tile: &ScatterTile, eye: Vec3) {
        let mut handed: HashMap<usize, Vec<u32>> = HashMap::new();
        for span in &tile.spans {
            let seen = handed.entry(span.rung).or_default();
            seen.extend(span.ranges.iter().flat_map(Clone::clone));
        }
        for cell in &tile.cells {
            for (place, &member) in cell.members.iter().enumerate() {
                let point = &tile.points[member as usize].1;
                let distance = Vec3::from(point.position).distance(eye);
                let rank = (f32::from(cell.ranks[place]) + 0.5) / f32::from(tiles::RANK_STEPS);
                if tile.settings.share(distance) * (1.0 + tiles::SHARE_EDGE) <= rank {
                    continue;
                }
                let own = tile.handover.own_distance(distance, point.seed);
                let Some(rung) = Handover::rung_of(&tile.table.untils, own) else {
                    continue;
                };
                let packed = cell.start + u32::try_from(place).expect("a few plants");
                assert!(
                    handed.get(&rung).is_some_and(|seen| seen.contains(&packed)),
                    "the plant at {:?}, {distance} m off, is not handed to rung {rung}",
                    point.position
                );
            }
        }
        for seen in handed.values_mut() {
            let count = seen.len();
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), count, "a plant is handed twice to one rung");
        }
    }

    #[test]
    fn a_tile_takes_its_rungs_and_its_plants_from_the_camera_s_distance() {
        let file = file();
        let thin = ScatterLayerSettings {
            thinning: Thinning {
                thin_from: 20.0,
                thin_to: 60.0,
                keep: 0.25,
            },
            reach: Reach {
                fade_from: 60.0,
                end: 80.0,
            },
            ..default()
        };
        let mut app = App::new();
        app.insert_resource(ScatterSettings {
            layer: thin,
            handover: Handover::NONE,
            ..default()
        })
        .init_resource::<ScatterEye>()
        .add_systems(Update, choose_tile_levels);
        let camera = app
            .world_mut()
            .spawn((Camera3d::default(), GlobalTransform::IDENTITY))
            .id();
        // The tile of the chunk's low corner: its box is about 41 m wide once
        // the crowns, their widening and the sway are in.
        let (_, tile) = layer_tiles(&file, 0, &table(), thin, 2, &HashSet::new()).remove(0);
        let (min, max) = (tile.min, tile.max);
        let tile = app
            .world_mut()
            .spawn((tile, GlobalTransform::IDENTITY))
            .id();
        let stand = |app: &mut App, distance: f32| {
            let eye = Vec3::new(
                max.x + distance,
                f32::midpoint(min.y, max.y),
                f32::midpoint(min.z, max.z),
            );
            app.world_mut()
                .entity_mut(camera)
                .insert(GlobalTransform::from_translation(eye));
            app.update();
            assert!((app.world().resource::<ScatterEye>().0 - eye).length() < 1e-4);
            let tile = app.world().get::<ScatterTile>(tile).expect("the tile");
            assert_handed(tile, eye);
            (tile.levels().collect::<Vec<_>>(), tile.drawn())
        };
        let (near, mid) = (TileLevel::Mesh(0), TileLevel::Mesh(1));
        // At its edge the box reaches from 0 m to past 30 m: both levels.
        // The plants are 8 m to 38 m off, in sixteen cells of four. The
        // nearest cells are all of the first level and the farthest all of
        // the second, so fewer than twice the tile's 64 plants are handed,
        // and the far ones are thinned.
        let (levels, drawn) = stand(&mut app, 0.0);
        assert_eq!(levels, vec![near, mid]);
        assert!((50..100).contains(&drawn), "{drawn} plants handed");
        // 32 m off, every plant is past the first level's 30 m.
        assert_eq!(stand(&mut app, 32.0).0, vec![mid]);
        // At 40 m the tile's nearest point draws five eighths, and with the
        // edge of that share 45 of 64. A cell is thinned by its own nearest
        // point, so fewer than that are handed.
        let (levels, drawn) = stand(&mut app, 40.0);
        assert_eq!(levels, vec![mid]);
        assert!((16..45).contains(&drawn), "{drawn} plants handed");
        // Past its reach nothing is handed over, inside a level or not.
        assert_eq!(stand(&mut app, 85.0), (vec![mid], 0));
        let (levels, drawn) = stand(&mut app, 120.0);
        assert_eq!((levels, drawn), (Vec::new(), 0));
        let tile = app.world().get::<ScatterTile>(tile).expect("the tile");
        assert_eq!(tile.level(), Some(TileLevel::Beyond));
    }

    #[test]
    fn past_its_last_mesh_level_a_tile_draws_its_impostor() {
        let file = file();
        let settings = ScatterLayerSettings::PLANTS;
        let mut app = App::new();
        app.init_resource::<ScatterSettings>()
            .init_resource::<ScatterEye>()
            .add_systems(Update, choose_tile_levels);
        let camera = app
            .world_mut()
            .spawn((Camera3d::default(), GlobalTransform::IDENTITY))
            .id();
        let (_, tile) = layer_tiles(
            &file,
            0,
            &table_with_impostor(),
            settings,
            2,
            &HashSet::new(),
        )
        .remove(0);
        assert_eq!(tile.mesh_levels(), 2);
        assert!(tile.has_impostor());
        let (min, max) = (tile.min, tile.max);
        let tile = app
            .world_mut()
            .spawn((tile, GlobalTransform::IDENTITY))
            .id();
        let mut stand = |distance: f32| {
            let eye = Vec3::new(
                max.x + distance,
                f32::midpoint(min.y, max.y),
                f32::midpoint(min.z, max.z),
            );
            app.world_mut()
                .entity_mut(camera)
                .insert(GlobalTransform::from_translation(eye));
            app.update();
            let tile = app.world().get::<ScatterTile>(tile).expect("the tile");
            assert_handed(tile, eye);
            let queued: Vec<(usize, Option<PieceKind>, bool)> = tile
                .draws()
                .map(|draw| {
                    let kind = draw.pieces.first().map(|piece| piece.kind);
                    (draw.rung, kind, draw.dissolves)
                })
                .collect();
            (tile.levels().collect::<Vec<_>>(), queued, tile.drawn())
        };
        let (mid, quad) = (TileLevel::Mesh(1), TileLevel::Impostor);
        // The box is 38 m deep. From 60 m it lies across the 90 m boundary,
        // and both sides of it need the dither.
        let (levels, queued, drawn) = stand(60.0);
        assert_eq!(levels, vec![mid, quad]);
        assert_eq!(
            queued,
            vec![(1, None, true), (2, Some(PieceKind::Impostor), true)]
        );
        // Each side is handed the cells it may have a plant in.
        assert!((64..128).contains(&drawn), "{drawn} plants handed");
        // From 150 m every plant is an impostor, and none is changing.
        let (levels, queued, drawn) = stand(150.0);
        assert_eq!(drawn, 64);
        assert_eq!(levels, vec![quad]);
        assert_eq!(queued, vec![(2, Some(PieceKind::Impostor), false)]);
        // Past the impostor's own end nothing is drawn.
        let (levels, queued, drawn) = stand(500.0);
        assert_eq!((levels, queued.len(), drawn), (Vec::new(), 0, 0));
        // A plant 80 m off is a mesh, and one 100 m off its impostor. This
        // file's plants measure their distance as it is.
        let tile = app.world().get::<ScatterTile>(tile).expect("the tile");
        assert_eq!(tile.level_of(80.0, 32768), mid);
        assert_eq!(tile.level_of(100.0, 32768), quad);
        assert_eq!(tile.level_of(450.0, 32768), TileLevel::Beyond);
    }

    #[test]
    fn a_layer_that_follows_the_slope_has_room_to_lean() {
        let file = file();
        let upright = layer_tiles(
            &file,
            0,
            &table(),
            ScatterLayerSettings::PLANTS,
            2,
            &HashSet::new(),
        )
        .remove(0)
        .1;
        let leaning = layer_tiles(
            &file,
            0,
            &table(),
            ScatterLayerSettings {
                follow_slope: 1.0,
                ..ScatterLayerSettings::PLANTS
            },
            2,
            &HashSet::new(),
        )
        .remove(0)
        .1;
        // A 9 m plant on its side reaches 9 m out, and its rim dips.
        assert!(leaning.min.x < upright.min.x - 5.0);
        assert!(leaning.min.y < upright.min.y - 2.0);
        assert!(leaning.max.y > upright.max.y);
    }

    #[test]
    fn a_layer_takes_its_species_settings_before_its_stratum_s() {
        let mut settings = ScatterSettings::default();
        assert_eq!(
            settings.layer_of("oak", "trees"),
            ScatterLayerSettings::PLANTS
        );
        assert!((settings.min_tile_side_of("trees") - 32.0).abs() < f32::EPSILON);
        let cover = ScatterLayerSettings::ground_cover();
        settings.strata.insert("cover".into(), cover);
        assert_eq!(settings.layer_of("tuft", "cover"), cover);
        assert!(!cover.shadows);
        assert!((settings.min_tile_side_of("cover") - 16.0).abs() < f32::EPSILON);
        let own = ScatterLayerSettings {
            shadows: true,
            ..cover
        };
        settings.species.insert("tuft".into(), own);
        assert_eq!(settings.layer_of("tuft", "cover"), own);
        // Within 8 m every tuft, a quarter from 40 m, none past 75 m.
        assert!((cover.share(5.0) - 1.0).abs() < f32::EPSILON);
        assert!((cover.share(42.0) - 0.25).abs() < 1e-6);
        assert!((cover.share(60.0) - 0.125).abs() < 1e-6);
        assert!(cover.share(75.0).abs() < f32::EPSILON);
    }

    /// A strip of 60 m chunks that load at 20 m, each naming a scatter file
    /// that is not on disk, streamed with a far ring around an origin.
    fn streamed(coords: &[[i32; 2]], with_scatter: bool) -> (App, Entity) {
        use crate::world::{WorldFarRing, WorldStreamOrigin, WorldStreamingPlugin};
        use ashlar::world::{ChunkManifest, WORLD_MANIFEST_VERSION, WorldManifest};

        let chunks = coords
            .iter()
            .map(|&[cx, cz]| {
                let center_xz = [f64::from(cx) * 60.0, f64::from(cz) * 60.0];
                ChunkManifest {
                    coords: [cx, cz],
                    center_xz,
                    terrain_asset: format!("terrain_{cx}_{cz}.ashlar"),
                    terrain_translation: [center_xz[0], 0.0, center_xz[1]],
                    structures: Vec::new(),
                    props: Vec::new(),
                    scatter_asset: with_scatter.then(|| format!("scatter_{cx}_{cz}.scatter")),
                    water_asset: None,
                }
            })
            .collect();
        let manifest = WorldManifest {
            version: WORLD_MANIFEST_VERSION,
            id: "test:world".into(),
            chunk_size: 60.0,
            stream_load_distance: 20.0,
            stream_unload_distance: 25.0,
            chunks,
            scatter_species: [("oak".to_owned(), "props/oak.ashlar".to_owned())].into(),
        };
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<BakedBuildingAsset>()
            .init_asset::<MaterialLibraryAsset>()
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .init_asset::<AntiTilingMaterial>()
            .init_resource::<AshlarCache>()
            .add_plugins((WorldStreamingPlugin, ScatterPlugin));
        let handle = app
            .world_mut()
            .resource_mut::<Assets<WorldManifestAsset>>()
            .add(WorldManifestAsset(manifest));
        app.world_mut()
            .spawn((WorldStreamOrigin, Transform::default()));
        let world = app
            .world_mut()
            .spawn(
                AshlarWorld::new(handle, Handle::default()).with_far_ring(WorldFarRing::new(100.0)),
            )
            .id();
        (app, world)
    }

    fn scatter_chunks(app: &mut App) -> Vec<[i32; 2]> {
        let world = app.world_mut();
        let mut coords: Vec<[i32; 2]> = world
            .query::<&ScatterChunk>()
            .iter(world)
            .map(|chunk| chunk.coords)
            .collect();
        coords.sort_unstable();
        coords
    }

    #[test]
    fn a_chunk_has_one_scatter_chunk_whether_it_is_near_far_or_both() {
        use crate::world::WorldStreamOrigin;

        let (mut app, world) = streamed(&[[0, 0], [1, 0], [3, 0]], true);
        for _ in 0..4 {
            app.update();
        }
        // [0, 0] is near, [1, 0] is 30 m off and far, [3, 0] is past the ring.
        assert_eq!(scatter_chunks(&mut app), vec![[0, 0], [1, 0]]);

        // At x = 40 the far chunk comes near: its near self spawns beside its
        // far self, which stays until the near one's ground is in.
        app.world_mut()
            .query_filtered::<&mut Transform, With<WorldStreamOrigin>>()
            .single_mut(app.world_mut())
            .expect("one origin")
            .translation
            .x = 40.0;
        for _ in 0..3 {
            app.update();
            let loaded = app
                .world()
                .get::<AshlarLoadedChunks>(world)
                .expect("the world's chunks");
            assert!(loaded.active.contains_key(&[1, 0]) && loaded.far.contains_key(&[1, 0]));
            assert_eq!(scatter_chunks(&mut app), vec![[0, 0], [1, 0]]);
        }

        // Past everything, the scatter goes with the chunks.
        app.world_mut()
            .query_filtered::<&mut Transform, With<WorldStreamOrigin>>()
            .single_mut(app.world_mut())
            .expect("one origin")
            .translation
            .x = -500.0;
        app.update();
        app.update();
        assert_eq!(scatter_chunks(&mut app), Vec::<[i32; 2]>::new());
    }

    /// A world whose root is despawned takes its scatter chunks with it, and
    /// the index forgets their plants and tiles all the same: a game that
    /// leaves one place for another is not stopped by the trees of the last.
    #[test]
    fn a_despawned_world_leaves_nothing_in_the_index() {
        let (mut app, world) = streamed(&[[0, 0], [1, 0]], true);
        for _ in 0..4 {
            app.update();
        }
        assert_eq!(scatter_chunks(&mut app), vec![[0, 0], [1, 0]]);
        // What building chunk `[1, 0]` files, without the files on disk: its
        // trunks and a tile.
        let file = file();
        let id = file.id(0, 0).expect("the plant");
        let trunk = ScatterCollider::Cylinder {
            base: ashlar::glam::DVec3::ZERO,
            radius: 0.25,
            height: 3.0,
        };
        let tile = app.world_mut().spawn_empty().id();
        {
            let mut index = app.world_mut().resource_mut::<ScatterIndex>();
            index.plant_in(world, &file, &[("oak".to_owned(), trunk)].into());
            let key = (id.stratum, file.coords, [0, 0]);
            index.enter(world, key, (4.0, file.chunk_size, 2), tile);
            assert!(index.get(id).is_some());
            assert_eq!(index.tiles(id), vec![tile]);
        }

        app.world_mut().entity_mut(world).despawn();
        app.update();
        app.update();
        assert_eq!(scatter_chunks(&mut app), Vec::<[i32; 2]>::new());
        let index = app.world().resource::<ScatterIndex>();
        assert!(index.get(id).is_none(), "its trunks are gone");
        assert!(index.tiles(id).is_empty(), "and its tiles");
        assert!(index.world(world).is_none(), "and the world, grids and all");
    }

    /// Two worlds streamed at once both have a chunk `[1, 0]`. Each answers
    /// its own plants, and the one despawned takes nothing of the other's.
    #[test]
    fn two_worlds_keep_their_plants_apart() {
        let (mut app, first) = streamed(&[[0, 0], [1, 0]], true);
        let manifest = app
            .world()
            .get::<AshlarWorld>(first)
            .expect("the first world")
            .manifest
            .clone();
        let second = app
            .world_mut()
            .spawn(
                AshlarWorld::new(manifest, Handle::default())
                    .with_far_ring(crate::world::WorldFarRing::new(100.0)),
            )
            .id();
        for _ in 0..4 {
            app.update();
        }
        assert_eq!(
            scatter_chunks(&mut app),
            vec![[0, 0], [0, 0], [1, 0], [1, 0]]
        );

        // The same chunk of each: oaks in the first, thicker birches in the
        // second, at the same cells and so under the same ids.
        let oaks = file();
        let mut birches = file();
        birches.layers[0].species = "birch".into();
        let id = oaks.id(0, 0).expect("the plant");
        assert_eq!(birches.id(0, 0), Some(id));
        let trunk = |radius| ScatterCollider::Cylinder {
            base: ashlar::glam::DVec3::ZERO,
            radius,
            height: 3.0,
        };
        let (first_tile, second_tile) = (
            app.world_mut().spawn_empty().id(),
            app.world_mut().spawn_empty().id(),
        );
        let key = (id.stratum, oaks.coords, [0, 0]);
        {
            let mut index = app.world_mut().resource_mut::<ScatterIndex>();
            index.plant_in(first, &oaks, &[("oak".to_owned(), trunk(0.25))].into());
            index.plant_in(second, &birches, &[("birch".to_owned(), trunk(0.5))].into());
            index.enter(first, key, (4.0, oaks.chunk_size, 2), first_tile);
            index.enter(second, key, (4.0, birches.chunk_size, 2), second_tile);
        }

        let hidden = ScatterHidden::default();
        // The plant stands at [34, 2, -30], in either world's frame.
        let eye = Vec3::new(30.0, 3.0, -30.0);
        let index = app.world().resource::<ScatterIndex>();
        let species = |world: Entity| -> Vec<Arc<str>> {
            let world = index.world(world).expect("the world's index");
            world
                .near(eye, 8.0, &hidden)
                .into_iter()
                .map(|plant| plant.species.clone())
                .collect()
        };
        assert!(!species(first).is_empty() && species(first).iter().all(|s| &**s == "oak"));
        assert!(!species(second).is_empty() && species(second).iter().all(|s| &**s == "birch"));
        let ray = |world: Entity| {
            index
                .world(world)
                .expect("the world's index")
                .ray(eye, Vec3::X, 10.0, &hidden)
                .expect("a trunk ahead")
                .distance
        };
        assert!((ray(first) - (4.0 - 0.25)).abs() < 1e-4, "{}", ray(first));
        assert!((ray(second) - (4.0 - 0.5)).abs() < 1e-4, "{}", ray(second));
        // Asked of the index itself, the nearer face wins: the birch's.
        let hit = index.ray(eye, Vec3::X, 10.0, &hidden).expect("a trunk");
        assert_eq!(&*hit.plant.species, "birch");
        let mut both = index.tiles(id);
        both.sort_unstable();
        let mut expected = vec![first_tile, second_tile];
        expected.sort_unstable();
        assert_eq!(both, expected);
        assert_eq!(
            index.world(first).expect("the first").tiles(id),
            vec![first_tile]
        );

        app.world_mut().entity_mut(first).despawn();
        app.update();
        app.update();
        assert_eq!(scatter_chunks(&mut app), vec![[0, 0], [1, 0]]);
        let index = app.world().resource::<ScatterIndex>();
        assert!(index.world(first).is_none(), "the first world is forgotten");
        let left = index.world(second).expect("the second keeps its own");
        assert_eq!(left.get(id).map(|plant| &*plant.species), Some("birch"));
        assert_eq!(left.tiles(id), vec![second_tile]);
        assert_eq!(index.get(id).map(|plant| &*plant.species), Some("birch"));
    }

    /// A chunk is built again when its file, a species' prop or its library
    /// changes on disk, and not when another chunk's does.
    #[test]
    fn a_changed_prop_or_library_rebuilds_the_chunks_that_wear_it() {
        use bevy::ecs::message::Messages;

        let mut world = World::new();
        world.init_resource::<Messages<AssetEvent<ScatterAsset>>>();
        world.init_resource::<Messages<AssetEvent<BakedBuildingAsset>>>();
        world.init_resource::<Messages<AssetEvent<MaterialLibraryAsset>>>();
        world.init_resource::<ScatterIndex>();
        let mut schedule = Schedule::default();
        schedule.add_systems(reload_scatter_files);
        let prop = |n: u128| -> Handle<BakedBuildingAsset> {
            Handle::Uuid(
                bevy::asset::uuid::Uuid::from_u128(n),
                std::marker::PhantomData,
            )
        };
        let library = AssetId::<MaterialLibraryAsset>::Uuid {
            uuid: bevy::asset::uuid::Uuid::from_u128(9),
        };
        let root = world.spawn_empty().id();
        let chunk = |world: &mut World, coords, species: Handle<BakedBuildingAsset>| {
            world
                .spawn((
                    ScatterChunk {
                        world: root,
                        coords,
                        file: Handle::default(),
                        species: [("oak".to_owned(), species)].into(),
                        materials: Handle::default(),
                    },
                    ScatterChunkBuilt::default(),
                ))
                .id()
        };
        let oaks = chunk(&mut world, [0, 0], prop(1));
        let birches = chunk(&mut world, [1, 0], prop(2));
        let built = |world: &World, entity| world.get::<ScatterChunkBuilt>(entity).is_some();

        world.write_message(AssetEvent::Modified { id: prop(1).id() });
        schedule.run(&mut world);
        assert!(!built(&world, oaks), "the oak's prop changed");
        assert!(built(&world, birches), "the birch's did not");

        world.entity_mut(oaks).insert(ScatterChunkBuilt::default());
        world.write_message(AssetEvent::Modified { id: library });
        schedule.run(&mut world);
        assert!(
            built(&world, oaks) && built(&world, birches),
            "a library neither wears"
        );
    }

    #[test]
    fn a_world_that_names_no_scatter_file_gets_no_scatter_chunk() {
        let (mut app, _) = streamed(&[[0, 0], [1, 0]], false);
        for _ in 0..4 {
            app.update();
        }
        assert_eq!(scatter_chunks(&mut app), Vec::<[i32; 2]>::new());
        let world = app.world_mut();
        assert_eq!(world.query::<&ScatterTile>().iter(world).count(), 0);
    }

    #[test]
    fn the_ladder_is_the_mesh_levels_and_then_the_impostor() {
        let ladder = [
            (Some(35.0), true, false),
            (Some(95.0), true, false),
            (None, false, true),
        ];
        assert_eq!(
            level_ends(ladder.into_iter(), false),
            (vec![Some(35.0), Some(95.0)], Some((2, None)))
        );
        assert_eq!(
            level_ends(ladder.into_iter(), true),
            (vec![Some(35.0), None], None),
            "the last mesh level is drawn to where the ladder ends"
        );
        // A level with neither pieces nor an impostor is not a rung.
        let empty_last = [(Some(35.0), true, false), (None, false, false)];
        assert_eq!(
            level_ends(empty_last.into_iter(), false),
            (vec![Some(35.0)], None)
        );
        let meshes_only = [(Some(35.0), true, false), (None, true, false)];
        assert_eq!(
            level_ends(meshes_only.into_iter(), false),
            (vec![Some(35.0), None], None)
        );
        assert_eq!(level_ends(std::iter::empty(), false), (Vec::new(), None));
    }

    /// The index answers for the plants of a built chunk that have a
    /// collider, leaves out the hidden ones, and says what to spawn to stand
    /// a prop where one stood.
    #[test]
    fn the_index_finds_a_trunk_skips_a_hidden_one_and_promotes_it_where_it_stood() {
        let mut file = file();
        // The plant by the chunk's centre: turned a quarter, half as big
        // again, on ground that leans along `X`.
        let leaning = Vec3::new(0.6, 0.8, 0.0);
        let at = 8 * 16 + 8;
        file.layers[0].scale_range = [1.0, 2.0];
        file.layers[0].points[at].yaw = std::f32::consts::FRAC_PI_2;
        file.layers[0].points[at].scale = 1.5;
        file.layers[0].points[at].normal = leaning.to_array();
        let trunk = ScatterCollider::Cylinder {
            base: ashlar::glam::DVec3::ZERO,
            radius: 0.25,
            height: 3.0,
        };
        let mut index = ScatterIndex::default();
        index.plant(&file, &[("oak".to_owned(), trunk)].into());
        index.set_prop("oak", Handle::default(), Handle::default());
        let mut hidden = ScatterHidden::default();

        // The chunk's centre is at x = 64; the plant stands at [66, 2, 2].
        let eye = Vec3::new(64.0, 3.0, 2.0);
        let hit = index
            .ray(eye, Vec3::X, 30.0, &hidden)
            .expect("a trunk ahead");
        let id = hit.plant.id;
        assert_eq!(id, file.id(0, at).expect("the plant"));
        assert!(
            (hit.distance - (2.0 - 0.375)).abs() < 1e-4,
            "{}",
            hit.distance
        );
        assert_eq!(index.near(eye, 6.0, &hidden)[0].id, id);
        let feet = Vec3::new(64.0, 2.0, 2.0);
        let stopped = index
            .sweep(feet, feet + Vec3::X * 10.0, 0.35, 1.8, &hidden)
            .expect("the walker is stopped");
        assert_eq!(stopped.plant.id, id);

        let promotion = index.promotion(id, 1.0).expect("a prop for it");
        assert_eq!(&*promotion.plant.species, "oak");
        assert!((promotion.transform.translation - Vec3::new(66.0, 2.0, 2.0)).length() < 1e-3);
        assert!((promotion.transform.scale - Vec3::splat(1.5)).length() < 1e-6);
        // The prop's up is the plant's normal, and a layer that does not
        // follow the slope stands it upright.
        assert!((promotion.transform.rotation * Vec3::Y - leaning).length() < 0.02);
        let upright = index.promotion(id, 0.0).expect("a prop for it");
        assert!((upright.transform.rotation * Vec3::Y - Vec3::Y).length() < 1e-6);
        assert!((upright.transform.rotation * Vec3::X - Vec3::NEG_Z).length() < 1e-5);

        // Hidden, the plant is met by nothing; the next trunk is 4 m on.
        hidden.0.insert(id);
        let next = index.ray(eye, Vec3::X, 30.0, &hidden).expect("the next");
        assert!((next.distance - (6.0 - 0.25)).abs() < 1e-4);
        assert!(
            index
                .near(eye, 6.0, &hidden)
                .iter()
                .all(|plant| plant.id != id)
        );
        // It is still there to be put back.
        assert!(index.get(id).is_some());
        index.uproot_chunk(Entity::PLACEHOLDER, file.coords);
        assert!(index.get(id).is_none() && index.promotion(id, 1.0).is_none());
    }
}
