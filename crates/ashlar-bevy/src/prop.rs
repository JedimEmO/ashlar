//! Baked props as Bevy assets: trees, rocks and crates beside the buildings.
//!
//! A content step writes a game's props to `.ashprop` files
//! (`ashlar::prop::Prop`, ADR 0007). [`AshlarPlugin`](crate::baked::AshlarPlugin)
//! loads them as [`PropAsset`]s, whose meshes are uploaded once, in the loader,
//! as labelled sub-assets: every copy of a prop draws the same meshes, and a
//! piece a coarser level did not change is one mesh at both.
//!
//! [`AshlarProp`] on an entity asks for one prop dressed in one material
//! library, the way [`AshlarBuilding`](crate::baked::AshlarBuilding) asks for a
//! building. When both have loaded, the plugin spawns one child per piece per
//! level, each with its level's [`VisibilityRange`] band (the same bands and
//! crossfade a building gets, from [`AshlarPlugin::crossfade`] and
//! [`AshlarPlugin::bands`]), and [`NotShadowCaster`] on a level that does not
//! cast shadows. It then marks the entity [`AshlarSpawned`] and sends
//! [`AshlarPropSpawned`]; a failure is [`AshlarFailed`], as for a building,
//! and a changed file respawns what wears it.
//!
//! A last level with an impostor is one more child: [`impostor_quad`] wearing
//! an [`ImpostorMaterial`] over the two atlas files the level names, marked
//! [`AshlarPropImpostor`], in the level's band and with [`NotShadowCaster`],
//! since an impostor has no shadow pass to cast from. The quad and the
//! material are made once per prop file and shared by every copy, whatever
//! library its pieces wear: the atlas is the prop's own. `AshlarPlugin` adds
//! [`ImpostorPlugin`](crate::impostor::ImpostorPlugin), which is what draws it.
//!
//! The component is for the handful of props a scene places by hand. A game
//! drawing tens of thousands, a forest say, reads [`PropAsset::meshes`] and
//! the material handles itself and manages its own entities, with
//! [`prop_level_range`] for the same bands. A prop's
//! colliders are on the asset, [`PropAsset::prop`], in the prop's frame,
//! which is its entity's frame.
//!
//! ```no_run
//! use ashlar_bevy::prelude::{AshlarPlugin, AshlarProp};
//! use bevy::prelude::*;
//!
//! fn setup(mut commands: Commands, server: Res<AssetServer>) {
//!     commands.spawn((
//!         AshlarProp {
//!             prop: server.load("props/oak.ashprop"),
//!             materials: server.load("materials/library.materials.ron"),
//!         },
//!         Transform::from_xyz(4.0, 0.0, -2.0),
//!     ));
//! }
//!
//! App::new()
//!     .add_plugins((DefaultPlugins, AshlarPlugin::default()))
//!     .add_systems(Startup, setup)
//!     .run();
//! ```
//!
//! [`AshlarPlugin::crossfade`]: crate::baked::AshlarPlugin::crossfade
//! [`AshlarPlugin::bands`]: crate::baked::AshlarPlugin::bands
use std::collections::HashMap;

use anyhow::{Context, Result};
use ashlar::prop::Prop;
use bevy::{
    asset::{AssetLoader, LoadContext, LoadState, UntypedAssetId, io::Reader},
    camera::visibility::VisibilityRange,
    light::NotShadowCaster,
    prelude::*,
    render::renderer::RenderDevice,
};

use crate::baked::{
    AshlarCache, AshlarCrossfade, AshlarFailed, AshlarSpawned, AssetChanges, MaterialLibraryAsset,
    abrupt, band, boxed, content_hash, extend_band, in_source,
};
use crate::impostor::{ImpostorMaterial, impostor_material, impostor_quad, load_impostor_images};

/// The file extension a baked prop is loaded from.
pub const PROP_EXTENSION: &str = "ashprop";

/// A baked prop, as loaded from a `.ashprop` file, with its meshes uploaded.
#[derive(Asset, TypePath, Debug)]
pub struct PropAsset {
    /// The prop as read: levels, colliders, bounds.
    pub prop: Prop,
    /// One mesh per piece per level, indexed as `prop.levels[l].pieces[p]`.
    /// Each is a labelled sub-asset of the file ([`piece_label`]), so every
    /// copy of the prop shares it; a piece identical to one an earlier level
    /// drew is that earlier piece's mesh and has no label of its own. An
    /// impostor level has none.
    #[dependency]
    pub meshes: Vec<Vec<Handle<Mesh>>>,
}

/// The label of piece `piece` of level `level` in a `.ashprop` file, as in
/// `props/oak.ashprop#level0/piece1`.
#[must_use]
pub fn piece_label(level: usize, piece: usize) -> String {
    format!("level{level}/piece{piece}")
}

/// Loads [`PropAsset`]s, uploading every piece once.
#[derive(Default, TypePath)]
pub struct PropLoader;

impl AssetLoader for PropLoader {
    type Asset = PropAsset;
    type Settings = ();
    type Error = BevyError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        (): &(),
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let path = load_context.path().to_string();
        let mut prop = Prop::read(&bytes)
            .with_context(|| format!("reading prop {path}"))
            .map_err(boxed)?;
        // An impostor's atlas keys are paths in the source the prop came from,
        // as a library's maps are in its own; qualified here, so a prop in a
        // named source draws the atlas beside it.
        let source = load_context.path().source().clone_owned();
        if !matches!(source, bevy::asset::io::AssetSourceId::Default) {
            for impostor in prop.levels.iter_mut().filter_map(|l| l.impostor.as_mut()) {
                impostor.albedo = in_source(&impostor.albedo, &source).to_string();
                impostor.normal_depth = in_source(&impostor.normal_depth, &source).to_string();
            }
        }
        let meshes = upload(&prop, load_context)
            .with_context(|| format!("uploading prop {path}"))
            .map_err(boxed)?;
        Ok(PropAsset { prop, meshes })
    }

    fn extensions(&self) -> &[&str] {
        &[PROP_EXTENSION]
    }
}

/// Every piece's mesh as a labelled sub-asset, one upload per distinct mesh.
fn upload(prop: &Prop, load_context: &mut LoadContext<'_>) -> Result<Vec<Vec<Handle<Mesh>>>> {
    let mut uploaded: HashMap<u64, Handle<Mesh>> = HashMap::new();
    let mut meshes = Vec::with_capacity(prop.levels.len());
    for (level_index, level) in prop.levels.iter().enumerate() {
        let mut level_meshes = Vec::with_capacity(level.pieces.len());
        for (piece_index, piece) in level.pieces.iter().enumerate() {
            let key = content_hash(&piece.mesh, Vec3::ZERO);
            let handle = if let Some(handle) = uploaded.get(&key) {
                handle.clone()
            } else {
                let label = piece_label(level_index, piece_index);
                let mesh = crate::mesh(&piece.mesh).with_context(|| label.clone())?;
                let handle = load_context.add_labeled_asset(label, mesh);
                uploaded.insert(key, handle.clone());
                handle
            };
            level_meshes.push(handle);
        }
        meshes.push(level_meshes);
    }
    Ok(meshes)
}

/// Ask for a baked prop dressed in a material library. The entity's own
/// [`Transform`] places the prop; its pieces are spawned as children.
#[derive(Component, Clone, Debug)]
#[require(Transform, Visibility)]
pub struct AshlarProp {
    /// The `.ashprop` file.
    pub prop: Handle<PropAsset>,
    /// The `.materials.ron` library its pieces' material keys resolve in.
    pub materials: Handle<MaterialLibraryAsset>,
}

/// One drawable piece of a spawned prop.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct AshlarPropPiece {
    /// The first level that draws it. A piece coarser levels left unchanged
    /// draws on through them, and its [`VisibilityRange`] says to what distance.
    pub level: usize,
    /// Its index among that level's pieces.
    pub piece: usize,
}

/// The child that draws a prop's impostor level.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct AshlarPropImpostor {
    /// The level it draws, which is the prop's last.
    pub level: usize,
}

/// Sent once per [`AshlarProp`] entity when its children have been spawned.
#[derive(Message, Clone, Copy, Debug)]
pub struct AshlarPropSpawned {
    /// The [`AshlarProp`] entity.
    pub entity: Entity,
}

/// The [`VisibilityRange`] of level `level` of `prop`, by the one rule
/// buildings and props are both drawn with: from where the level before
/// ends to the level's own `until`, crossfading over `crossfade` of each
/// distance ([`AshlarPlugin::crossfade`] is what the spawner passes).
///
/// `None` for a prop with one level that draws at every distance, and for a
/// level the prop does not have. A game placing its own entities, a forest
/// of thousands, gives each level's entity this and gets the bands
/// [`AshlarProp`] would have spawned; on a device that cannot crossfade, pass
/// the answer through [`abrupt`].
///
/// [`AshlarPlugin::crossfade`]: crate::baked::AshlarPlugin::crossfade
#[must_use]
pub fn prop_level_range(prop: &Prop, level: usize, crossfade: f32) -> Option<VisibilityRange> {
    let untils: Vec<Option<f32>> = prop.levels.iter().map(|level| level.until).collect();
    band(&untils, level, crossfade)
}

/// One child of a spawned prop: its mesh, material, piece, band, and whether
/// it casts shadows.
type PieceSpawn = (
    Handle<Mesh>,
    crate::MaterialHandle,
    AshlarPropPiece,
    Option<VisibilityRange>,
    bool,
);

/// What a prop's impostor level draws: one quad and its material.
#[derive(Clone)]
pub(crate) struct ImpostorDrawing {
    mesh: Handle<Mesh>,
    material: Handle<ImpostorMaterial>,
}

/// Everything one prop spawns, resolved once per prop and library pair.
pub(crate) struct PropSpawn {
    pieces: Vec<PieceSpawn>,
    /// The impostor level's drawing, its index and its band.
    impostor: Option<(ImpostorDrawing, usize, Option<VisibilityRange>)>,
}

/// Register the prop half of [`AshlarPlugin`](crate::baked::AshlarPlugin).
pub(crate) fn build(app: &mut App) {
    app.init_asset::<PropAsset>()
        .register_asset_loader(PropLoader)
        .add_message::<AshlarPropSpawned>()
        .add_systems(Update, (reload_props, spawn_props).chain());
}

#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its dependencies"
)]
fn spawn_props(
    mut commands: Commands,
    roots: Query<(Entity, &AshlarProp), (Without<AshlarSpawned>, Without<AshlarFailed>)>,
    props: Res<Assets<PropAsset>>,
    libraries: Res<Assets<MaterialLibraryAsset>>,
    server: Res<AssetServer>,
    mut assets: PropAssets,
    mut cache: ResMut<AshlarCache>,
    lod: Res<AshlarCrossfade>,
    device: Option<Res<RenderDevice>>,
    mut spawned: MessageWriter<AshlarPropSpawned>,
) {
    // Decided per spawn, as for a building: a browser's device arrives late.
    let cut = lod.bands.abrupt_on(device.as_deref());
    for (entity, request) in &roots {
        for (id, what) in [
            (request.prop.id().untyped(), "prop"),
            (request.materials.id().untyped(), "material library"),
        ] {
            if let Some(LoadState::Failed(error)) = server.get_load_state(id) {
                let reason = format!("the {what} failed to load: {error}");
                tracing::error!("{reason}");
                commands.entity(entity).insert(AshlarFailed(reason));
            }
        }
        let (Some(prop), Some(library)) =
            (props.get(&request.prop), libraries.get(&request.materials))
        else {
            continue;
        };
        let key = (request.prop.id(), request.materials.id());
        let resolved = match cache.prop_templates.get(&key) {
            Some(template) => Ok(template.clone()),
            None => resolve(
                (request.prop.id(), prop),
                (request.materials.id(), library),
                lod.crossfade,
                &mut cache,
                &server,
                &mut assets,
            )
            .map(|spawn| {
                let template = std::sync::Arc::new(spawn);
                cache.prop_templates.insert(key, template.clone());
                template
            }),
        };
        match resolved {
            Ok(spawn) => {
                commands.entity(entity).with_children(|parent| {
                    for (mesh, material, piece, range, casts) in &spawn.pieces {
                        let mut child =
                            parent.spawn((Mesh3d(mesh.clone()), Transform::IDENTITY, *piece));
                        material.insert(&mut child);
                        if let Some(range) = range {
                            child.insert(if cut { abrupt(range) } else { range.clone() });
                        }
                        if !casts {
                            child.insert(NotShadowCaster);
                        }
                    }
                    if let Some((drawing, level, range)) = &spawn.impostor {
                        let mut child = parent.spawn((
                            Mesh3d(drawing.mesh.clone()),
                            MeshMaterial3d(drawing.material.clone()),
                            Transform::IDENTITY,
                            AshlarPropImpostor { level: *level },
                            NotShadowCaster,
                        ));
                        if let Some(range) = range {
                            child.insert(if cut { abrupt(range) } else { range.clone() });
                        }
                    }
                });
                commands.entity(entity).insert(AshlarSpawned);
                spawned.write(AshlarPropSpawned { entity });
            }
            Err(error) => {
                let reason = format!("{error:#}");
                tracing::error!("spawning a prop: {reason}");
                commands.entity(entity).insert(AshlarFailed(reason));
            }
        }
    }
}

/// The asset stores a prop spawn creates in.
#[derive(bevy::ecs::system::SystemParam)]
struct PropAssets<'w> {
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
    anti_tiled: ResMut<'w, Assets<crate::anti_tiling::AntiTilingMaterial>>,
    impostors: ResMut<'w, Assets<ImpostorMaterial>>,
}

/// Resolve every piece of one prop against one library: its material, created
/// through the shared cache, and its band; and the impostor level's drawing,
/// created once per prop.
fn resolve(
    (asset_id, asset): (AssetId<PropAsset>, &PropAsset),
    (library_id, library): (AssetId<MaterialLibraryAsset>, &MaterialLibraryAsset),
    crossfade: f32,
    cache: &mut AshlarCache,
    server: &AssetServer,
    assets: &mut PropAssets,
) -> Result<PropSpawn> {
    let levels = &asset.prop.levels;
    let mut pieces: Vec<PieceSpawn> = Vec::new();
    let mut impostor = None;
    // The pieces of the level before, by what makes two the same drawing: one
    // that did not change at this level extends that entity's band.
    let mut previous: HashMap<(AssetId<Mesh>, UntypedAssetId, bool), usize> = HashMap::new();
    for (level_index, level) in levels.iter().enumerate() {
        let range = prop_level_range(&asset.prop, level_index, crossfade);
        if let Some(atlas) = &level.impostor {
            let drawing = cache
                .prop_impostors
                .entry(asset_id)
                .or_insert_with(|| {
                    let (albedo, normal_depth) = load_impostor_images(
                        server,
                        atlas.albedo.clone(),
                        atlas.normal_depth.clone(),
                    );
                    ImpostorDrawing {
                        mesh: assets.meshes.add(impostor_quad(&atlas.layout)),
                        material: assets.impostors.add(impostor_material(
                            &atlas.layout,
                            albedo,
                            normal_depth,
                        )),
                    }
                })
                .clone();
            impostor = Some((drawing, level_index, range));
            previous.clear();
            continue;
        }
        let mut current = HashMap::new();
        for (piece_index, piece) in level.pieces.iter().enumerate() {
            let label = format!(
                "prop {} {}",
                asset.prop.id,
                piece_label(level_index, piece_index)
            );
            let binding = ashlar::Binding::new(piece.material.clone());
            let definition = library.0.materials.get(&piece.material).with_context(|| {
                format!(
                    "{label} wears {}, which the material library does not hold",
                    piece.material
                )
            })?;
            crate::files_only(definition, &binding, &label)?;
            if piece.mesh.positions.is_empty() {
                continue;
            }
            let mesh = asset
                .meshes
                .get(level_index)
                .and_then(|level| level.get(piece_index))
                .with_context(|| format!("{label} has no uploaded mesh"))?
                .clone();
            let material = cache.material(
                library_id,
                &binding,
                definition,
                server,
                &mut assets.materials,
                Some(&mut assets.anti_tiled),
            );
            let same = (mesh.id(), material.id(), level.cast_shadows);
            if let Some(&at) = previous.get(&same) {
                let spawn: &mut PieceSpawn = &mut pieces[at];
                spawn.3 = extend_band(spawn.3.as_ref(), range.as_ref());
                current.insert(same, at);
                continue;
            }
            current.insert(same, pieces.len());
            pieces.push((
                mesh,
                material,
                AshlarPropPiece {
                    level: level_index,
                    piece: piece_index,
                },
                range.clone(),
                level.cast_shadows,
            ));
        }
        previous = current;
    }
    Ok(PropSpawn { pieces, impostor })
}

/// Keep spawned props in step with their files, as buildings are: a changed
/// prop or library respawns what wears it, a file that finished loading clears
/// an earlier failure, and an asset nothing holds leaves the cache.
fn reload_props(
    mut commands: Commands,
    mut prop_events: MessageReader<AssetEvent<PropAsset>>,
    mut library_events: MessageReader<AssetEvent<MaterialLibraryAsset>>,
    roots: Query<(Entity, &AshlarProp, Option<&Children>, Has<AshlarFailed>)>,
    pieces: Query<(), Or<(With<AshlarPropPiece>, With<AshlarPropImpostor>)>>,
    mut cache: ResMut<AshlarCache>,
) {
    let props = AssetChanges::read(&mut prop_events);
    let libraries = AssetChanges::read(&mut library_events);
    if props.is_empty() && libraries.is_empty() {
        return;
    }
    cache
        .prop_templates
        .retain(|(prop, _), _| !props.stale.contains(prop));
    cache
        .prop_impostors
        .retain(|prop, _| !props.stale.contains(prop));
    cache.purge_libraries(&libraries.stale);
    for (entity, request, children, failed) in &roots {
        let prop = request.prop.id();
        let materials = request.materials.id();
        if props.modified.contains(&prop) || libraries.modified.contains(&materials) {
            for child in children.into_iter().flatten() {
                if pieces.contains(*child) {
                    commands.entity(*child).despawn();
                }
            }
            commands
                .entity(entity)
                .remove::<(AshlarSpawned, AshlarFailed)>();
        } else if failed && (props.loaded.contains(&prop) || libraries.loaded.contains(&materials))
        {
            commands.entity(entity).remove::<AshlarFailed>();
        }
    }
}
