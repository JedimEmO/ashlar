//! The render world's half of scatter: the buffers of each tile, the pipelines
//! that join this module's vertex stage to a material's fragment stage, and
//! the draws queued into Bevy's own phases.
//!
//! A tile is not a mesh entity. Bevy's mesh path keeps one mesh uniform an
//! entity and finds it by the instance index, which in a draw of many plants
//! counts plants. So each draw binds a mesh bind group of its own at group 2,
//! laid out as Bevy's and holding one uniform, the tile's, and the vertex
//! stage tells the fragment stage to read index 0. Nothing here depends on
//! how a view batches or preprocesses its meshes, and a camera needs no
//! component for it.
//!
//! The pipeline of a draw is built the way Bevy builds the material's own:
//! the mesh pipeline's descriptor, the material's bind group layout at group
//! 3, the material's fragment shader and the material's `specialize`. Then
//! the vertex shader is replaced by `scatter.wesl`, the layout of group 2 by
//! [`ScatterPipeline::draw_layout`], and the instance buffer is added. The
//! prepass and the shadow pass start from Bevy's
//! [`PrepassPipelineSpecializer`] in the same way.
//!
//! An impostor is drawn the same way from the impostor material: its fragment
//! stage and its `specialize`, under `scatter_impostor.wesl`.
//!
//! Thinning, reach and the rung a plant is drawn at are the vertex stage's
//! work, a plant at a time. A draw's own uniform holds the layer's numbers and
//! where the draw's rung starts and ends, and one uniform shared by every
//! draw holds where the camera stands, for the shadow pass, whose view is a
//! light's.
//!
//! A tile across a boundary of its species' ladder is drawn once for each
//! rung, and a plant near the boundary dissolves from one into the other by
//! Bevy's visibility-range dither, which the surface's and the impostor's
//! fragment stages already cut by. The vertex stage writes the dither level
//! itself, so nothing reads Bevy's buffer of visibility ranges. Only the draws
//! of such a tile are given the pipeline with the dither in it, and only in a
//! pass whose prepass cuts by it too: a depth prepass with no fragment output
//! does not, and there a plant changes rung at once.
//!
//! A shadow map is drawn differently: a tile is one draw a piece there, every
//! plant at one rung, by `shadow_rung`. A light's pass draws a tile again for
//! each cascade, and a shadow does not show which rung cast it.
//!
//! Draws are queued as non-mesh items of the opaque and alpha-mask phases,
//! their prepass phases and the shadow phase. Bevy keeps a binned phase from
//! frame to frame, so each queue system first takes out the items it put in
//! on the last one.

use std::{
    any::Any,
    collections::HashMap,
    ops::Range,
    sync::{Arc, Mutex},
};

// Named as Bevy's prelude names its own trait, so `context` is anyhow's.
use anyhow::Context as ContextExt;
use bevy::{
    asset::UntypedAssetId,
    camera::primitives::{Aabb, Frustum},
    core_pipeline::{
        core_3d::{AlphaMask3d, Opaque3d, Opaque3dBatchSetKey, Opaque3dBinKey},
        prepass::{
            AlphaMask3dPrepass, Opaque3dPrepass, OpaqueNoLightmap3dBatchSetKey,
            OpaqueNoLightmap3dBinKey,
        },
    },
    ecs::{
        query::ROQueryItem,
        system::{
            SystemParamItem,
            lifetimeless::{Read, SRes},
        },
    },
    material::{
        MaterialProperties,
        key::{ErasedMaterialPipelineKey, ErasedMeshPipelineKey},
    },
    math::{Affine3, Affine3A},
    mesh::{MeshVertexBufferLayoutRef, VertexBufferLayout},
    pbr::{
        LightEntity, MATERIAL_BIND_GROUP_INDEX, MaterialFragmentShader, MaterialPipeline,
        MeshFlags, MeshPipeline, MeshPipelineKey, MeshPipelineSystems, MeshTransforms, MeshUniform,
        PreparedMaterial, PrepassFragmentShader, PrepassPipeline, PrepassPipelineSpecializer,
        PrepassVertexShader, SetMeshViewBindGroup, SetMeshViewBindingArrayBindGroup,
        SetPrepassViewBindGroup, SetPrepassViewEmptyBindGroup, Shadow, ShadowBatchSetKey,
        ShadowBinKey, ShadowView, ViewKeyCache, ViewKeyPrepassCache, alpha_mode_pipeline_key,
        init_prepass_pipeline,
    },
    prelude::*,
    render::{
        Extract, ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems,
        erased_render_asset::ErasedRenderAssets,
        material_bind_groups::{MaterialBindGroupAllocators, MaterialBindGroupSlot},
        mesh::{RenderMesh, RenderMeshBufferInfo, allocator::MeshAllocator},
        render_asset::RenderAssets,
        render_phase::{
            AddRenderCommand, DrawFunctions, NonMeshEntities, PhaseItem, RenderCommand,
            RenderCommandResult, SetItemPipeline, TrackedRenderPass, ViewBinnedRenderPhases,
        },
        render_resource::{
            BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer,
            BufferInitDescriptor, BufferUsages, CachedRenderPipelineId, GpuArrayBuffer,
            PipelineCache, RenderPipelineDescriptor, ShaderStages, ShaderType,
            SpecializedMeshPipeline, SpecializedMeshPipelineError, StorageBuffer, UniformBuffer,
            VertexAttribute, VertexFormat, VertexStepMode, binding_types::uniform_buffer,
        },
        renderer::{RenderDevice, RenderQueue},
        sync_world::{MainEntity, MainEntityHashMap, MainEntityHashSet},
        view::{ExtractedView, RenderVisibleEntities},
    },
    shader::{Shader, ShaderDefVal},
};

use super::{
    Handover, PieceKind, RungPiece, ScatterEye, ScatterLayerSettings, ScatterSettings, ScatterTile,
    tiles::{INSTANCE_BYTES, SHARE_EDGE},
};
use crate::anti_tiling::NO_GRADIENT_TAG;

/// The ids the scatter shaders are registered under: the vertex stage of a
/// cooked piece, the vertex stage of an impostor, and what the two share.
const SCATTER_SHADER: bevy::asset::uuid::Uuid =
    bevy::asset::uuid::Uuid::from_u128(0x6a1f_0c5e_93b7_4e28_8d41_7f3a_2be9_c05d);
const IMPOSTOR_SHADER: bevy::asset::uuid::Uuid =
    bevy::asset::uuid::Uuid::from_u128(0x2c84_d7a1_5b0e_4f63_9a17_c3e8_41d6_7b92);
const PLANT_SHADER: bevy::asset::uuid::Uuid =
    bevy::asset::uuid::Uuid::from_u128(0x91b3_6e0f_a2c4_4d58_b7e1_05f9_d3a8_6c47);

fn shader_handle(kind: PieceKind) -> Handle<Shader> {
    let id = match kind {
        PieceKind::Surface => SCATTER_SHADER,
        PieceKind::Impostor => IMPOSTOR_SHADER,
    };
    Handle::Uuid(id, std::marker::PhantomData)
}

/// The binding of [`ScatterDrawUniform`] in group 2, clear of every binding
/// Bevy's mesh bind groups use.
const DRAW_BINDING: u32 = 10;

/// The binding of [`ScatterEyeUniform`] in group 2.
const EYE_BINDING: u32 = 11;

pub(super) fn build(app: &mut App) {
    let Some(render) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render
        .init_resource::<ExtractedScatter>()
        .init_resource::<ScatterGpu>()
        .init_resource::<ScatterFrame>()
        .init_resource::<ScatterShared>()
        .add_render_command::<Opaque3d, DrawScatter>()
        .add_render_command::<AlphaMask3d, DrawScatter>()
        .add_render_command::<Opaque3dPrepass, DrawScatterPrepass>()
        .add_render_command::<AlphaMask3dPrepass, DrawScatterPrepass>()
        .add_render_command::<Shadow, DrawScatterPrepass>()
        .add_systems(
            RenderStartup,
            init_scatter_pipeline
                .after(MeshPipelineSystems)
                .after(init_prepass_pipeline),
        )
        .add_systems(ExtractSchedule, extract_scatter)
        .add_systems(
            Render,
            (
                prepare_scatter,
                (
                    queue_scatter_main,
                    queue_scatter_prepass,
                    queue_scatter_shadows,
                ),
            )
                .chain()
                .in_set(RenderSystems::QueueMeshes),
        );
}

pub(super) fn finish(app: &mut App) {
    let Some(mut shaders) = app.world_mut().get_resource_mut::<Assets<Shader>>() else {
        return;
    };
    let texts = [
        (
            PLANT_SHADER,
            include_str!("scatter_plant.wesl"),
            "ashlar/scatter_plant.wesl",
        ),
        (
            SCATTER_SHADER,
            include_str!("scatter.wesl"),
            "ashlar/scatter.wesl",
        ),
        (
            IMPOSTOR_SHADER,
            include_str!("scatter_impostor.wesl"),
            "ashlar/scatter_impostor.wesl",
        ),
    ];
    for (uuid, text, path) in texts {
        let id = Handle::<Shader>::Uuid(uuid, std::marker::PhantomData).id();
        if !shaders.contains(id) {
            let _ = shaders.insert(id, Shader::from_wesl(text, path));
        }
    }
}

// ---------------------------------------------------------------------------
// Extraction

/// One tile that draws this frame, as the render world takes it.
struct ExtractedTile {
    entity: MainEntity,
    world: Affine3A,
    aabb: Aabb,
    bytes: Arc<Vec<u8>>,
    revision: u32,
    settings: ScatterLayerSettings,
    handover: Handover,
    /// The rungs the tile draws this frame, nearest first.
    rungs: Vec<ExtractedRung>,
}

struct ExtractedRung {
    rung: usize,
    /// Metres from which a plant is drawn at the rung, and to which.
    start: f32,
    end: f32,
    dissolves: bool,
    /// The runs of the tile's buffer the rung is handed.
    ranges: Arc<[Range<u32>]>,
    pieces: Arc<[RungPiece]>,
}

#[derive(Resource, Default)]
struct ExtractedScatter {
    tiles: Vec<ExtractedTile>,
    /// Every tile that exists, drawn or not: a tile out of range keeps its
    /// buffers, a despawned one gives them up.
    alive: MainEntityHashSet,
    shadows: bool,
    /// Where the camera that thins shadows stands.
    eye: Vec3,
}

fn extract_scatter(
    mut extracted: ResMut<ExtractedScatter>,
    settings: Extract<Option<Res<ScatterSettings>>>,
    eye: Extract<Option<Res<ScatterEye>>>,
    tiles: Extract<Query<(Entity, &ScatterTile, &GlobalTransform, &InheritedVisibility)>>,
) {
    extracted.tiles.clear();
    extracted.alive.clear();
    extracted.shadows = settings.as_ref().is_none_or(|settings| settings.shadows);
    extracted.eye = eye.as_ref().map_or(Vec3::ZERO, |eye| eye.0);
    for (entity, tile, transform, visible) in &tiles {
        extracted.alive.insert(entity.into());
        if !visible.get() {
            continue;
        }
        let rungs: Vec<ExtractedRung> = tile
            .draws()
            .map(|draw| ExtractedRung {
                rung: draw.rung,
                start: draw.start,
                end: draw.end,
                dissolves: draw.dissolves,
                ranges: draw.ranges.clone(),
                pieces: draw.pieces.clone(),
            })
            .collect();
        if rungs.is_empty() {
            continue;
        }
        extracted.tiles.push(ExtractedTile {
            entity: entity.into(),
            world: transform.affine(),
            aabb: tile.aabb(),
            bytes: tile.bytes.clone(),
            revision: tile.revision,
            settings: tile.settings,
            handover: tile.handover,
            rungs,
        });
    }
}

// ---------------------------------------------------------------------------
// Buffers and bind groups

/// What a draw adds to the tile's mesh uniform; `ScatterDraw` in
/// `scatter.wesl`.
#[derive(ShaderType, Clone, Copy, Default, PartialEq)]
struct ScatterDrawUniform {
    translation: Vec3,
    rotation: Vec4,
    /// `thin_from`, `thin_to`, `keep` and the width of a share's edge.
    thinning: Vec4,
    /// The reach's `fade_from` and `end`, how far a seed slides `u`, and how
    /// far a plant leans to its ground.
    reach: Vec4,
    /// Where the draw's rung starts and ends, and the handover's band and
    /// dissolve.
    levels: Vec4,
    /// How heavy the piece is in the wind, how far its layer sways, how far
    /// a plant's tint strays, and one spare.
    sway: Vec4,
}

impl ScatterDrawUniform {
    fn new(
        piece: &RungPiece,
        settings: &ScatterLayerSettings,
        rung: &ExtractedRung,
        handover: Handover,
    ) -> Self {
        Self {
            translation: piece.translation,
            rotation: Vec4::from(piece.rotation),
            thinning: Vec4::new(
                settings.thinning.thin_from,
                settings.thinning.thin_to,
                settings.thinning.keep.clamp(0.0, 1.0),
                SHARE_EDGE,
            ),
            reach: Vec4::new(
                settings.reach.fade_from,
                settings.reach.end,
                settings.seed_tint,
                settings.follow_slope.clamp(0.0, 1.0),
            ),
            levels: Vec4::new(
                rung.start,
                rung.end,
                handover.band.clamp(0.0, 1.0),
                handover.dissolve.clamp(0.0, 1.0),
            ),
            // Wood is what passes no light: a stalk, a culm, a trunk. A leaf
            // card and an impostor's quad are never heavy.
            sway: Vec4::new(
                if piece.kind == PieceKind::Surface && !piece.transmits {
                    settings.heavy_wood.clamp(0.0, 1.0)
                } else {
                    0.0
                },
                settings.sway.max(0.0),
                settings.tint_spread.clamp(0.0, 1.0),
                0.0,
            ),
        }
    }
}

/// What every draw of a frame shares; `ScatterEye` in `scatter.wesl`.
#[derive(ShaderType, Clone, Copy, Default)]
struct ScatterEyeUniform {
    eye: Vec3,
}

/// The one buffer of [`ScatterEyeUniform`], written once a frame and bound
/// by every draw.
#[derive(Resource, Default)]
struct ScatterShared {
    eye: UniformBuffer<ScatterEyeUniform>,
}

/// On the render-world entity of one draw: one piece of one level of one
/// tile. A phase item names this entity, and the draw commands read it.
#[derive(Component)]
struct ScatterDraw {
    /// Group 2: the tile's mesh uniform and the draw's own.
    bind_group: BindGroup,
    instances: Buffer,
    /// The runs of the buffer to draw, set each frame.
    ranges: Runs,
    mesh: AssetId<Mesh>,
    material: UntypedAssetId,
}

/// The runs of a tile's buffer one draw covers, shared between the draw's
/// entity and the system that sets them each frame.
type Runs = Arc<Mutex<Arc<[Range<u32>]>>>;

struct DrawGpu {
    entity: Entity,
    mesh_uniform: StorageBuffer<MeshUniform>,
    draw_uniform: UniformBuffer<ScatterDrawUniform>,
    ranges: Runs,
    world: Affine3A,
    own: ScatterDrawUniform,
}

struct TileGpu {
    instances: Buffer,
    revision: u32,
    /// By [`draw_slot`] and piece. A rung a tile has drawn keeps its draws.
    draws: HashMap<(usize, usize), DrawGpu>,
}

/// Where a tile keeps the draws of `rung`: its draws into a camera's passes,
/// or its draws into shadow maps, which are kept apart from them.
///
/// A draw's entity holds the mesh and the material of the piece it was made
/// for, so a slot is of one rung and no other. The rung a tile casts from
/// changes as the camera moves ([`shadow_rung`]), and each rung it has cast
/// from keeps shadow draws of its own.
const fn draw_slot(rung: usize, shadow_only: bool) -> usize {
    if shadow_only { usize::MAX - rung } else { rung }
}

#[derive(Resource, Default)]
struct ScatterGpu {
    tiles: MainEntityHashMap<TileGpu>,
}

/// One draw of this frame, for the queue systems.
struct FrameDraw {
    entity: Entity,
    kind: PieceKind,
    mesh: AssetId<Mesh>,
    material: UntypedAssetId,
    /// Whether a plant of the draw may be part way from one rung to the next.
    dissolves: bool,
    /// Whether the draw is the tile's one draw into shadow maps, by
    /// [`shadow_rung`], and is in no camera's pass. No other draw casts.
    shadow_only: bool,
    world: Affine3A,
    aabb: Aabb,
}

#[derive(Resource, Default)]
struct ScatterFrame {
    draws: Vec<FrameDraw>,
    by_tile: MainEntityHashMap<Range<usize>>,
}

impl ScatterFrame {
    /// The draws of `tile` a camera's pass queues: all but its shadow draw.
    fn seen(&self, tile: &MainEntity) -> impl Iterator<Item = &FrameDraw> {
        self.by_tile
            .get(tile)
            .into_iter()
            .flat_map(|range| &self.draws[range.clone()])
            .filter(|draw| !draw.shadow_only)
    }
}

fn mesh_uniform(world: &Affine3A, transmits: bool) -> MeshUniform {
    let mut flags = MeshFlags::SHADOW_RECEIVER
        | MeshFlags::from_bits_retain(u32::from(u16::MAX) << MeshFlags::LOD_INDEX_SHIFT);
    if transmits {
        flags |= MeshFlags::TRANSMITTED_SHADOW_RECEIVER;
    }
    if world.matrix3.determinant().is_sign_positive() {
        flags |= MeshFlags::SIGN_DETERMINANT_MODEL_3X3;
    }
    let world = Affine3::from(*world);
    MeshUniform::new(
        &MeshTransforms {
            world_from_local: world,
            previous_world_from_local: world,
            flags: flags.bits(),
        },
        0,
        MaterialBindGroupSlot(0),
        None,
        None,
        None,
        // A plant's base differs from its neighbour's and the tag is the
        // tile's, so the surface's height gradient is not drawn.
        Some(NO_GRADIENT_TAG),
        None,
    )
}

/// What a tile draws into shadow maps: every plant that one of its rungs
/// would cast from, at one rung, the coarsest of them the tile draws this
/// frame.
///
/// A camera's pass draws a tile across a boundary once for each rung, so a
/// stand changes rung a plant at a time. A shadow does not show which rung
/// cast it, and a light's pass draws the tile again for every cascade, so
/// there the tile is one draw a piece. The caller leaves out the rung's
/// pieces that cast no shadow.
fn shadow_rung(tile: &ExtractedTile) -> Option<ExtractedRung> {
    if !tile.settings.shadows {
        return None;
    }
    let casting = || {
        tile.rungs
            .iter()
            .filter(|rung| rung.pieces.iter().any(|piece| piece.casts_shadows))
    };
    let coarsest = casting().next_back()?;
    let mut runs: Vec<Range<u32>> = casting()
        .flat_map(|rung| rung.ranges.iter().cloned())
        .collect();
    runs.sort_by_key(|run| run.start);
    let mut merged: Vec<Range<u32>> = Vec::with_capacity(runs.len());
    for run in runs {
        match merged.last_mut() {
            Some(last) if run.start <= last.end => last.end = last.end.max(run.end),
            _ => merged.push(run),
        }
    }
    Some(ExtractedRung {
        rung: coarsest.rung,
        start: casting()
            .map(|rung| rung.start)
            .fold(f32::INFINITY, f32::min),
        end: casting().map(|rung| rung.end).fold(0.0, f32::max),
        dissolves: false,
        ranges: merged.into(),
        pieces: coarsest.pieces.clone(),
    })
}

/// Uploads what changed, makes the draws of tiles that have none yet, and
/// lists this frame's draws.
#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its dependencies"
)]
#[expect(
    clippy::too_many_lines,
    reason = "one pass over the frame's tiles: sweep, upload, make and list"
)]
fn prepare_scatter(
    mut commands: Commands,
    extracted: Res<ExtractedScatter>,
    mut gpu: ResMut<ScatterGpu>,
    mut frame: ResMut<ScatterFrame>,
    mut shared: ResMut<ScatterShared>,
    pipeline: Option<Res<ScatterPipeline>>,
    pipeline_cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
) {
    frame.draws.clear();
    frame.by_tile.clear();
    gpu.tiles.retain(|entity, tile| {
        let keep = extracted.alive.contains(entity);
        if !keep {
            for draw in tile.draws.values() {
                commands.entity(draw.entity).despawn();
            }
        }
        keep
    });
    let Some(pipeline) = pipeline.filter(|pipeline| pipeline.storage_buffers) else {
        return;
    };
    let layout = pipeline_cache.get_bind_group_layout(&pipeline.draw_layout);
    shared.eye.set(ScatterEyeUniform { eye: extracted.eye });
    shared.eye.write_buffer(&device, &queue);
    let Some(eye) = shared.eye.binding() else {
        return;
    };
    for tile in &extracted.tiles {
        if tile.bytes.is_empty() {
            continue;
        }
        let stale = gpu
            .tiles
            .get(&tile.entity)
            .is_some_and(|held| held.revision != tile.revision);
        if stale && let Some(held) = gpu.tiles.remove(&tile.entity) {
            for draw in held.draws.values() {
                commands.entity(draw.entity).despawn();
            }
        }
        let held = gpu.tiles.entry(tile.entity).or_insert_with(|| TileGpu {
            instances: device.create_buffer_with_data(&BufferInitDescriptor {
                label: Some("ashlar scatter instances"),
                contents: tile.bytes.as_slice(),
                usage: BufferUsages::VERTEX,
            }),
            revision: tile.revision,
            draws: HashMap::new(),
        });
        let first = frame.draws.len();
        let shadow = shadow_rung(tile);
        let rungs = tile.rungs.iter().map(|rung| (rung, false));
        for (rung, shadow_only) in rungs.chain(shadow.iter().map(|rung| (rung, true))) {
            for (index, piece) in rung.pieces.iter().enumerate() {
                if shadow_only && !piece.casts_shadows {
                    continue;
                }
                let handover = if shadow_only {
                    Handover {
                        dissolve: 0.0,
                        ..tile.handover
                    }
                } else {
                    tile.handover
                };
                let wanted = ScatterDrawUniform::new(piece, &tile.settings, rung, handover);
                let key = draw_slot(rung.rung, shadow_only);
                let draw = held.draws.entry((key, index)).or_insert_with(|| {
                    let mut mesh = StorageBuffer::from(mesh_uniform(&tile.world, piece.transmits));
                    mesh.set_label(Some("ashlar scatter mesh uniform"));
                    mesh.write_buffer(&device, &queue);
                    let mut own = UniformBuffer::from(wanted);
                    own.set_label(Some("ashlar scatter draw uniform"));
                    own.write_buffer(&device, &queue);
                    let ranges: Runs = Arc::default();
                    let entity = match (mesh.binding(), own.binding()) {
                        (Some(mesh), Some(own)) => commands
                            .spawn(ScatterDraw {
                                bind_group: device.create_bind_group(
                                    "ashlar scatter draw",
                                    &layout,
                                    &BindGroupEntries::with_indices((
                                        (0, mesh),
                                        (DRAW_BINDING, own),
                                        (EYE_BINDING, eye.clone()),
                                    )),
                                ),
                                instances: held.instances.clone(),
                                ranges: ranges.clone(),
                                mesh: piece.mesh.id(),
                                material: piece.material.id(),
                            })
                            .id(),
                        _ => Entity::PLACEHOLDER,
                    };
                    DrawGpu {
                        entity,
                        mesh_uniform: mesh,
                        draw_uniform: own,
                        ranges,
                        world: tile.world,
                        own: wanted,
                    }
                });
                if draw.world != tile.world {
                    draw.world = tile.world;
                    draw.mesh_uniform
                        .set(mesh_uniform(&tile.world, piece.transmits));
                    draw.mesh_uniform.write_buffer(&device, &queue);
                }
                // The layer's settings changed: a draw's own uniform holds them.
                if draw.own != wanted {
                    draw.own = wanted;
                    draw.draw_uniform.set(wanted);
                    draw.draw_uniform.write_buffer(&device, &queue);
                }
                if let Ok(mut runs) = draw.ranges.lock() {
                    *runs = rung.ranges.clone();
                }
                if draw.entity != Entity::PLACEHOLDER {
                    frame.draws.push(FrameDraw {
                        entity: draw.entity,
                        kind: piece.kind,
                        mesh: piece.mesh.id(),
                        material: piece.material.id(),
                        dissolves: rung.dissolves && !shadow_only,
                        shadow_only,
                        world: tile.world,
                        aabb: tile.aabb,
                    });
                }
            }
        }
        let last = frame.draws.len();
        frame.by_tile.insert(tile.entity, first..last);
    }
}

// ---------------------------------------------------------------------------
// Pipelines

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Pass {
    Main,
    /// A camera's prepass.
    Prepass,
    /// A light's shadow map, which thins by [`ScatterEye`] and not by the
    /// view's own place.
    Shadow,
}

/// The scatter pipelines made so far, and what they are made from.
#[derive(Resource)]
struct ScatterPipeline {
    mesh_pipeline: MeshPipeline,
    prepass_pipeline: Option<PrepassPipeline>,
    /// Group 2 of every scatter pipeline: Bevy's mesh uniform at binding 0
    /// and [`ScatterDrawUniform`] at [`DRAW_BINDING`].
    draw_layout: BindGroupLayoutDescriptor,
    /// Whether the device has storage buffers. Without them Bevy's shaders
    /// read the mesh uniform from a batched uniform array at a dynamic
    /// offset, which this module does not make, and nothing is drawn.
    storage_buffers: bool,
    /// By pass, [`material_pipeline_key`] and the mesh's layout: what Bevy
    /// keys a material's own pipelines by. The vertex stage follows from the
    /// material's type, so it is not in the key.
    ///
    /// The key is of what a pipeline is made from and not of the material
    /// asset, so materials alike in type and key share one pipeline, and a
    /// material that is prepared again, as every surface is when the wind or
    /// the weather changes, finds the pipeline it had. Nothing is taken out:
    /// the entries are as many as the kinds of pipeline drawn, and Bevy's
    /// pipeline cache keeps each pipeline whatever is done here.
    pipelines: HashMap<
        (Pass, ErasedMaterialPipelineKey, MeshVertexBufferLayoutRef),
        Option<CachedRenderPipelineId>,
    >,
}

/// What tells one material pipeline from another, the mesh's layout aside:
/// the material's type, the view's and the mesh's key, and the material's own
/// key. Two materials of one type with equal keys get equal answers, whichever
/// asset each is and however often it has been prepared.
fn material_pipeline_key(
    mesh_key: MeshPipelineKey,
    material: UntypedAssetId,
    properties: &MaterialProperties,
) -> ErasedMaterialPipelineKey {
    ErasedMaterialPipelineKey {
        type_id: material.type_id(),
        mesh_key: ErasedMeshPipelineKey::new(mesh_key),
        material_key: properties.material_key.clone(),
    }
}

fn init_scatter_pipeline(
    mut commands: Commands,
    mesh_pipeline: Res<MeshPipeline>,
    prepass_pipeline: Option<Res<PrepassPipeline>>,
    device: Res<RenderDevice>,
) {
    let limits = device.limits();
    let storage_buffers = mesh_pipeline.per_object_buffer_batch_size.is_none();
    if !storage_buffers {
        tracing::warn!(
            "this device has no storage buffers, and ashlar's scatter is not drawn without them"
        );
    }
    commands.insert_resource(ScatterPipeline {
        mesh_pipeline: mesh_pipeline.clone(),
        prepass_pipeline: prepass_pipeline.map(|pipeline| pipeline.clone()),
        draw_layout: BindGroupLayoutDescriptor::new(
            "ashlar scatter draw layout",
            &BindGroupLayoutEntries::with_indices(
                ShaderStages::VERTEX,
                (
                    (
                        0,
                        GpuArrayBuffer::<MeshUniform>::binding_layout(&limits)
                            .visibility(ShaderStages::VERTEX_FRAGMENT),
                    ),
                    (DRAW_BINDING, uniform_buffer::<ScatterDrawUniform>(false)),
                    (EYE_BINDING, uniform_buffer::<ScatterEyeUniform>(false)),
                ),
            ),
        ),
        storage_buffers,
        pipelines: HashMap::new(),
    });
}

fn has_def(defs: &[ShaderDefVal], wanted: &str) -> bool {
    defs.iter().any(|def| {
        let (ShaderDefVal::Bool(name, _)
        | ShaderDefVal::Int(name, _)
        | ShaderDefVal::UInt(name, _)) = def;
        name == wanted
    })
}

impl ScatterPipeline {
    /// The pipeline that draws a mesh of `layout` in the material `properties`
    /// describes, or `None` if it cannot be made, which is logged once.
    fn pipeline(
        &mut self,
        pass: Pass,
        mesh_key: MeshPipelineKey,
        (kind, material): (PieceKind, UntypedAssetId),
        layout: &MeshVertexBufferLayoutRef,
        properties: &Arc<MaterialProperties>,
        cache: &PipelineCache,
    ) -> Option<CachedRenderPipelineId> {
        let key = material_pipeline_key(mesh_key, material, properties);
        let slot = (pass, key.clone(), layout.clone());
        if let Some(&made) = self.pipelines.get(&slot) {
            return made;
        }
        let made = match self.descriptor(pass, kind, key, layout, properties) {
            Ok(descriptor) => Some(cache.queue_render_pipeline(descriptor)),
            Err(error) => {
                tracing::error!("a scatter pipeline could not be made: {error}");
                None
            }
        };
        self.pipelines.insert(slot, made);
        made
    }

    /// What Bevy's `MaterialPipelineSpecializer` and
    /// [`PrepassPipelineSpecializer`] make for the material, with this
    /// module's vertex stage, group 2 and instance buffer in place of Bevy's.
    fn descriptor(
        &self,
        pass: Pass,
        kind: PieceKind,
        key: ErasedMaterialPipelineKey,
        layout: &MeshVertexBufferLayoutRef,
        properties: &Arc<MaterialProperties>,
    ) -> anyhow::Result<RenderPipelineDescriptor> {
        let material_layout = properties
            .material_layout
            .clone()
            .context("the material has no bind group layout")?;
        let mut descriptor = match pass {
            Pass::Main => {
                let mut descriptor = self
                    .mesh_pipeline
                    .specialize(key.mesh_key.downcast(), layout)
                    .map_err(specialize_error)?;
                let group = ShaderDefVal::UInt(
                    "MATERIAL_BIND_GROUP".into(),
                    u32::try_from(MATERIAL_BIND_GROUP_INDEX)?,
                );
                descriptor.vertex.shader_defs.push(group.clone());
                let fragment = descriptor
                    .fragment
                    .as_mut()
                    .context("the mesh pipeline has no fragment stage")?;
                fragment.shader_defs.push(group);
                if let Some(shader) = properties.get_shader(MaterialFragmentShader) {
                    fragment.shader = shader;
                }
                if properties.bindless {
                    fragment.shader_defs.push("BINDLESS".into());
                    descriptor.vertex.shader_defs.push("BINDLESS".into());
                }
                descriptor
                    .layout
                    .insert(MATERIAL_BIND_GROUP_INDEX, material_layout);
                if let Some(specialize) = properties.user_specialize {
                    let pipeline = MaterialPipeline {
                        mesh_pipeline: self.mesh_pipeline.clone(),
                    };
                    specialize(&pipeline as &dyn Any, &mut descriptor, layout, key)
                        .map_err(specialize_error)?;
                }
                descriptor
            }
            Pass::Prepass | Pass::Shadow => PrepassPipelineSpecializer {
                pipeline: self
                    .prepass_pipeline
                    .clone()
                    .context("the app has no prepass pipeline")?,
                properties: properties.clone(),
            }
            .specialize(key, layout)
            .map_err(specialize_error)?,
        };
        anyhow::ensure!(
            kind == PieceKind::Impostor
                || has_def(&descriptor.vertex.shader_defs, "ASHLAR_COMPACT_VERTEX"),
            "the material did not ask for ashlar's compact vertex, which is the one scatter decodes"
        );
        anyhow::ensure!(
            descriptor.layout.len() > MATERIAL_BIND_GROUP_INDEX,
            "the pipeline binds no material, and the vertex stage reads from it"
        );
        descriptor.label = Some(
            match (kind, pass) {
                (PieceKind::Surface, Pass::Main) => "ashlar scatter pipeline",
                (PieceKind::Surface, Pass::Prepass) => "ashlar scatter prepass pipeline",
                (PieceKind::Surface, Pass::Shadow) => "ashlar scatter shadow pipeline",
                (PieceKind::Impostor, Pass::Main) => "ashlar scatter impostor pipeline",
                (PieceKind::Impostor, _) => "ashlar scatter impostor prepass pipeline",
            }
            .into(),
        );
        if pass == Pass::Shadow {
            descriptor
                .vertex
                .shader_defs
                .push("SCATTER_SHADOW_PASS".into());
        }
        descriptor.vertex.shader = shader_handle(kind);
        descriptor.vertex.buffers.push(instance_layout());
        descriptor.layout[2] = self.draw_layout.clone();
        Ok(descriptor)
    }
}

/// How a tile's instance buffer is read: [`tiles::pack_instance`]'s bytes, a
/// plant a step.
///
/// [`tiles::pack_instance`]: super::tiles::pack_instance
fn instance_layout() -> VertexBufferLayout {
    VertexBufferLayout {
        array_stride: INSTANCE_BYTES as u64,
        step_mode: VertexStepMode::Instance,
        attributes: vec![
            VertexAttribute {
                format: VertexFormat::Float32x3,
                offset: 0,
                shader_location: 11,
            },
            VertexAttribute {
                format: VertexFormat::Unorm16x2,
                offset: 12,
                shader_location: 12,
            },
            VertexAttribute {
                format: VertexFormat::Float32,
                offset: 16,
                shader_location: 13,
            },
            VertexAttribute {
                format: VertexFormat::Snorm8x4,
                offset: 20,
                shader_location: 14,
            },
        ],
    }
}

fn specialize_error(error: SpecializedMeshPipelineError) -> anyhow::Error {
    anyhow::anyhow!("{error}")
}

/// Whether the material's prepass shaders read its bind group, as Bevy asks
/// it of a material.
fn prepass_reads_material(properties: &MaterialProperties) -> bool {
    properties.get_shader(PrepassVertexShader).is_some()
        || properties.get_shader(PrepassFragmentShader).is_some()
}

// ---------------------------------------------------------------------------
// Queueing

/// The prepasses whose fragment stage cuts by the visibility-range dither: the
/// ones that write something besides depth.
const PREPASS_CUTS: MeshPipelineKey = MeshPipelineKey::NORMAL_PREPASS
    .union(MeshPipelineKey::MOTION_VECTOR_PREPASS)
    .union(MeshPipelineKey::DEFERRED_PREPASS);

/// Whether a view's main pass may cut by the dither: its prepass has to cut
/// the same pixels, or the depth it left would hide the rung behind.
fn main_pass_cuts(view_key: MeshPipelineKey) -> bool {
    !view_key.contains(MeshPipelineKey::DEPTH_PREPASS) || view_key.intersects(PREPASS_CUTS)
}

/// A draw's place in a bin. A draw is its own render entity, and a bin's
/// entities are keyed by main entity, so the draw's entity stands for both.
fn seat(entity: Entity) -> (MainEntity, Entity) {
    (MainEntity::from(entity), entity)
}

#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its dependencies"
)]
fn queue_scatter_main(
    frame: Res<ScatterFrame>,
    mut pipeline: Option<ResMut<ScatterPipeline>>,
    pipeline_cache: Res<PipelineCache>,
    meshes: Res<RenderAssets<RenderMesh>>,
    allocator: Res<MeshAllocator>,
    materials: Res<ErasedRenderAssets<PreparedMaterial>>,
    view_keys: Res<ViewKeyCache>,
    views: Query<(&ExtractedView, &RenderVisibleEntities)>,
    (mut opaque_phases, mut mask_phases): (
        ResMut<ViewBinnedRenderPhases<Opaque3d>>,
        ResMut<ViewBinnedRenderPhases<AlphaMask3d>>,
    ),
    (opaque_draws, mask_draws): (
        Res<DrawFunctions<Opaque3d>>,
        Res<DrawFunctions<AlphaMask3d>>,
    ),
) {
    let draw_opaque = opaque_draws.read().id::<DrawScatter>();
    let draw_mask = mask_draws.read().id::<DrawScatter>();
    for (view, visible) in &views {
        let view_id = &view.retained_view_entity;
        let (Some(opaque), Some(mask)) =
            (opaque_phases.get_mut(view_id), mask_phases.get_mut(view_id))
        else {
            continue;
        };
        opaque
            .non_mesh_items
            .retain(|(set, _), _| set.draw_function != draw_opaque);
        mask.non_mesh_items
            .retain(|(set, _), _| set.draw_function != draw_mask);
        let (Some(pipeline), Some(&view_key), Some(tiles)) = (
            pipeline.as_deref_mut(),
            view_keys.get(view_id),
            visible.get::<ScatterTile>(),
        ) else {
            continue;
        };
        let msaa = Msaa::from_samples(view_key.msaa_samples());
        for (_, tile) in &tiles.entities_cpu_culling {
            for draw in frame.seen(tile) {
                let (Some(material), Some(mesh), Some(slabs)) = (
                    materials.get(draw.material),
                    meshes.get(draw.mesh),
                    allocator.mesh_slabs(&draw.mesh),
                ) else {
                    continue;
                };
                let properties = &material.properties;
                let masked = match properties.alpha_mode {
                    AlphaMode::Opaque | AlphaMode::AlphaToCoverage => false,
                    AlphaMode::Mask(_) => true,
                    // A blended surface belongs in the sorted phase, which
                    // scatter does not queue into.
                    _ => continue,
                };
                let mut mesh_key = view_key
                    | MeshPipelineKey::from_bits_retain(mesh.key_bits.bits())
                    | properties
                        .mesh_pipeline_key_bits
                        .downcast::<MeshPipelineKey>()
                    | alpha_mode_pipeline_key(properties.alpha_mode, &msaa);
                mesh_key.set(
                    MeshPipelineKey::VISIBILITY_RANGE_DITHER,
                    draw.dissolves && main_pass_cuts(view_key),
                );
                let Some(id) = pipeline.pipeline(
                    Pass::Main,
                    mesh_key,
                    (draw.kind, draw.material),
                    &mesh.layout,
                    properties,
                    &pipeline_cache,
                ) else {
                    continue;
                };
                let group = Some(material.binding.group.0);
                let (main, render) = seat(draw.entity);
                if masked {
                    mask.non_mesh_items
                        .entry((
                            OpaqueNoLightmap3dBatchSetKey {
                                pipeline: id,
                                draw_function: draw_mask,
                                material_bind_group_index: group,
                                slabs,
                            },
                            OpaqueNoLightmap3dBinKey {
                                asset_id: draw.mesh.untyped(),
                            },
                        ))
                        .or_insert_with(empty_bin)
                        .entities
                        .insert(main, render);
                } else {
                    opaque
                        .non_mesh_items
                        .entry((
                            Opaque3dBatchSetKey {
                                pipeline: id,
                                draw_function: draw_opaque,
                                material_bind_group_index: group,
                                slabs,
                                lightmap_slab: None,
                            },
                            Opaque3dBinKey {
                                asset_id: draw.mesh.untyped(),
                            },
                        ))
                        .or_insert_with(empty_bin)
                        .entities
                        .insert(main, render);
                }
            }
        }
    }
}

fn empty_bin() -> NonMeshEntities {
    NonMeshEntities {
        entities: MainEntityHashMap::default(),
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its dependencies"
)]
fn queue_scatter_prepass(
    frame: Res<ScatterFrame>,
    mut pipeline: Option<ResMut<ScatterPipeline>>,
    pipeline_cache: Res<PipelineCache>,
    meshes: Res<RenderAssets<RenderMesh>>,
    allocator: Res<MeshAllocator>,
    materials: Res<ErasedRenderAssets<PreparedMaterial>>,
    view_keys: Res<ViewKeyPrepassCache>,
    views: Query<(&ExtractedView, &RenderVisibleEntities)>,
    (mut opaque_phases, mut mask_phases): (
        ResMut<ViewBinnedRenderPhases<Opaque3dPrepass>>,
        ResMut<ViewBinnedRenderPhases<AlphaMask3dPrepass>>,
    ),
    (opaque_draws, mask_draws): (
        Res<DrawFunctions<Opaque3dPrepass>>,
        Res<DrawFunctions<AlphaMask3dPrepass>>,
    ),
) {
    let draw_opaque = opaque_draws.read().id::<DrawScatterPrepass>();
    let draw_mask = mask_draws.read().id::<DrawScatterPrepass>();
    for (view, visible) in &views {
        let view_id = &view.retained_view_entity;
        let (Some(opaque), Some(mask)) =
            (opaque_phases.get_mut(view_id), mask_phases.get_mut(view_id))
        else {
            continue;
        };
        opaque
            .non_mesh_items
            .retain(|(set, _), _| set.draw_function != draw_opaque);
        mask.non_mesh_items
            .retain(|(set, _), _| set.draw_function != draw_mask);
        let (Some(pipeline), Some(&view_key), Some(tiles)) = (
            pipeline.as_deref_mut(),
            view_keys.get(view_id),
            visible.get::<ScatterTile>(),
        ) else {
            continue;
        };
        let msaa = Msaa::from_samples(view_key.msaa_samples());
        for (_, tile) in &tiles.entities_cpu_culling {
            for draw in frame.seen(tile) {
                let (Some(material), Some(mesh), Some(slabs)) = (
                    materials.get(draw.material),
                    meshes.get(draw.mesh),
                    allocator.mesh_slabs(&draw.mesh),
                ) else {
                    continue;
                };
                let properties = &material.properties;
                if !properties.prepass_enabled || !prepass_reads_material(properties) {
                    continue;
                }
                let masked = match properties.alpha_mode {
                    AlphaMode::Opaque | AlphaMode::AlphaToCoverage => false,
                    AlphaMode::Mask(_) => true,
                    _ => continue,
                };
                let mut mesh_key = view_key
                    | MeshPipelineKey::from_bits_retain(mesh.key_bits.bits())
                    | alpha_mode_pipeline_key(properties.alpha_mode, &msaa)
                    | MeshPipelineKey::PREPASS_READS_MATERIAL;
                mesh_key.set(
                    MeshPipelineKey::VISIBILITY_RANGE_DITHER,
                    draw.dissolves && view_key.intersects(PREPASS_CUTS),
                );
                let Some(id) = pipeline.pipeline(
                    Pass::Prepass,
                    mesh_key,
                    (draw.kind, draw.material),
                    &mesh.layout,
                    properties,
                    &pipeline_cache,
                ) else {
                    continue;
                };
                let (main, render) = seat(draw.entity);
                let set = OpaqueNoLightmap3dBatchSetKey {
                    pipeline: id,
                    draw_function: if masked { draw_mask } else { draw_opaque },
                    material_bind_group_index: Some(material.binding.group.0),
                    slabs,
                };
                let bin = OpaqueNoLightmap3dBinKey {
                    asset_id: draw.mesh.untyped(),
                };
                let items = if masked {
                    mask.non_mesh_items.entry((set, bin))
                } else {
                    opaque.non_mesh_items.entry((set, bin))
                };
                items
                    .or_insert_with(empty_bin)
                    .entities
                    .insert(main, render);
            }
        }
    }
}

/// Queues every shadow-casting draw whose tile's box touches a shadow view's
/// frustum. Bevy lists what a light sees among mesh entities alone, so the
/// test is made here.
#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its dependencies"
)]
fn queue_scatter_shadows(
    frame: Res<ScatterFrame>,
    extracted: Res<ExtractedScatter>,
    mut pipeline: Option<ResMut<ScatterPipeline>>,
    pipeline_cache: Res<PipelineCache>,
    meshes: Res<RenderAssets<RenderMesh>>,
    allocator: Res<MeshAllocator>,
    materials: Res<ErasedRenderAssets<PreparedMaterial>>,
    views: Query<(&LightEntity, &ExtractedView, Option<&Frustum>), With<ShadowView>>,
    mut phases: ResMut<ViewBinnedRenderPhases<Shadow>>,
    draws: Res<DrawFunctions<Shadow>>,
) {
    let draw_shadow = draws.read().id::<DrawScatterPrepass>();
    for (light, view, frustum) in &views {
        let Some(phase) = phases.get_mut(&view.retained_view_entity) else {
            continue;
        };
        phase
            .non_mesh_items
            .retain(|(set, _), _| set.draw_function != draw_shadow);
        let Some(pipeline) = pipeline.as_deref_mut().filter(|_| extracted.shadows) else {
            continue;
        };
        let directional = matches!(light, LightEntity::Directional { .. });
        let mut light_key = MeshPipelineKey::DEPTH_PREPASS;
        light_key.set(
            MeshPipelineKey::VIEW_PROJECTION_ORTHOGRAPHIC | MeshPipelineKey::UNCLIPPED_DEPTH_ORTHO,
            directional,
        );
        light_key.set(MeshPipelineKey::VIEW_PROJECTION_PERSPECTIVE, !directional);
        for draw in &frame.draws {
            if !draw.shadow_only
                || frustum.is_some_and(|frustum| {
                    !frustum.intersects_obb(&draw.aabb, &draw.world, true, true)
                })
            {
                continue;
            }
            let (Some(material), Some(mesh), Some(slabs)) = (
                materials.get(draw.material),
                meshes.get(draw.mesh),
                allocator.mesh_slabs(&draw.mesh),
            ) else {
                continue;
            };
            let properties = &material.properties;
            if !properties.shadows_enabled || !prepass_reads_material(properties) {
                continue;
            }
            let mut mesh_key = light_key
                | MeshPipelineKey::from_bits_retain(mesh.key_bits.bits())
                | MeshPipelineKey::PREPASS_READS_MATERIAL;
            if !matches!(properties.alpha_mode, AlphaMode::Opaque) {
                mesh_key |= MeshPipelineKey::MAY_DISCARD;
            }
            let Some(id) = pipeline.pipeline(
                Pass::Shadow,
                mesh_key,
                (draw.kind, draw.material),
                &mesh.layout,
                properties,
                &pipeline_cache,
            ) else {
                continue;
            };
            let (main, render) = seat(draw.entity);
            phase
                .non_mesh_items
                .entry((
                    ShadowBatchSetKey {
                        pipeline: id,
                        draw_function: draw_shadow,
                        material_bind_group_index: Some(material.binding.group.0),
                        slabs,
                    },
                    ShadowBinKey {
                        asset_id: draw.mesh.untyped(),
                    },
                ))
                .or_insert_with(empty_bin)
                .entities
                .insert(main, render);
        }
    }
}

// ---------------------------------------------------------------------------
// Drawing

type DrawScatter = (
    SetItemPipeline,
    SetMeshViewBindGroup<0>,
    SetMeshViewBindingArrayBindGroup<1>,
    SetScatterBindGroups,
    DrawScatterMesh,
);

type DrawScatterPrepass = (
    SetItemPipeline,
    SetPrepassViewBindGroup<0>,
    SetPrepassViewEmptyBindGroup<1>,
    SetScatterBindGroups,
    DrawScatterMesh,
);

/// Binds the draw's own group 2 and its material's bind group at group 3.
struct SetScatterBindGroups;

impl<P: PhaseItem> RenderCommand<P> for SetScatterBindGroups {
    type Param = (
        SRes<ErasedRenderAssets<PreparedMaterial>>,
        SRes<MaterialBindGroupAllocators>,
    );
    type ViewQuery = ();
    type ItemQuery = Read<ScatterDraw>;

    fn render<'w>(
        _item: &P,
        _view: ROQueryItem<'w, '_, Self::ViewQuery>,
        draw: Option<ROQueryItem<'w, '_, Self::ItemQuery>>,
        (materials, allocators): SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let Some(draw) = draw else {
            return RenderCommandResult::Skip;
        };
        let (materials, allocators) = (materials.into_inner(), allocators.into_inner());
        let bind_group = materials.get(draw.material).and_then(|material| {
            allocators
                .get(&draw.material.type_id())?
                .get(material.binding.group)?
                .bind_group()
        });
        let Some(bind_group) = bind_group else {
            return RenderCommandResult::Skip;
        };
        pass.set_bind_group(2, &draw.bind_group, &[]);
        pass.set_bind_group(MATERIAL_BIND_GROUP_INDEX, bind_group, &[]);
        RenderCommandResult::Success
    }
}

/// Draws the draw's mesh once for each plant of each run it is handed.
struct DrawScatterMesh;

impl<P: PhaseItem> RenderCommand<P> for DrawScatterMesh {
    type Param = (SRes<RenderAssets<RenderMesh>>, SRes<MeshAllocator>);
    type ViewQuery = ();
    type ItemQuery = Read<ScatterDraw>;

    fn render<'w>(
        _item: &P,
        _view: ROQueryItem<'w, '_, Self::ViewQuery>,
        draw: Option<ROQueryItem<'w, '_, Self::ItemQuery>>,
        (meshes, allocator): SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let Some(draw) = draw else {
            return RenderCommandResult::Skip;
        };
        let allocator = allocator.into_inner();
        let Ok(ranges) = draw.ranges.lock().map(|runs| runs.clone()) else {
            return RenderCommandResult::Skip;
        };
        let (Some(mesh), Some(vertices)) = (
            meshes.into_inner().get(draw.mesh),
            allocator.mesh_vertex_slice(&draw.mesh),
        ) else {
            return RenderCommandResult::Skip;
        };
        if ranges.is_empty() {
            return RenderCommandResult::Skip;
        }
        pass.set_vertex_buffer(0, vertices.buffer.slice(..));
        pass.set_vertex_buffer(1, draw.instances.slice(..));
        match &mesh.buffer_info {
            RenderMeshBufferInfo::Indexed {
                index_format,
                count: indices,
            } => {
                let Some(slice) = allocator.mesh_index_slice(&draw.mesh) else {
                    return RenderCommandResult::Skip;
                };
                pass.set_index_buffer(slice.buffer.slice(..), *index_format);
                for range in ranges.iter() {
                    #[expect(clippy::cast_possible_wrap, reason = "a base vertex inside one slab")]
                    pass.draw_indexed(
                        slice.range.start..(slice.range.start + indices),
                        vertices.range.start as i32,
                        range.clone(),
                    );
                }
            }
            RenderMeshBufferInfo::NonIndexed => {
                for range in ranges.iter() {
                    pass.draw(vertices.range.clone(), range.clone());
                }
            }
        }
        RenderCommandResult::Success
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rung(rung: usize, start: f32, end: f32, spans: &[(u32, u32)], casts: bool) -> ExtractedRung {
        ExtractedRung {
            rung,
            start,
            end,
            dissolves: true,
            ranges: spans.iter().map(|&(from, to)| from..to).collect(),
            pieces: Arc::from([RungPiece {
                kind: PieceKind::Surface,
                mesh: Handle::default(),
                material: Handle::<StandardMaterial>::default().untyped(),
                translation: Vec3::ZERO,
                rotation: Quat::IDENTITY,
                casts_shadows: casts,
                transmits: false,
            }]),
        }
    }

    fn tile(shadows: bool, rungs: Vec<ExtractedRung>) -> ExtractedTile {
        ExtractedTile {
            entity: Entity::PLACEHOLDER.into(),
            world: Affine3A::IDENTITY,
            aabb: Aabb::default(),
            bytes: Arc::default(),
            revision: 0,
            settings: ScatterLayerSettings {
                shadows,
                ..ScatterLayerSettings::PLANTS
            },
            handover: Handover::NONE,
            rungs,
        }
    }

    /// A tile across two casting rungs and one that casts nothing draws one
    /// rung into a shadow map: the coarser of the two that cast, over the
    /// plants and the distances of both and of neither more.
    #[test]
    fn a_tile_casts_from_one_rung_over_the_plants_of_all_that_cast() {
        let rungs = vec![
            rung(0, 0.0, 12.0, &[(0, 40), (60, 80)], true),
            rung(1, 12.0, 30.0, &[(30, 70)], true),
            rung(2, 30.0, f32::MAX, &[(70, 200)], false),
        ];
        let shadow = shadow_rung(&tile(true, rungs)).expect("two rungs cast");
        assert_eq!(shadow.rung, 1);
        assert!(shadow.start == 0.0 && (shadow.end - 30.0).abs() < 1e-6);
        assert_eq!(shadow.ranges.to_vec(), vec![0..80]);
        assert!(!shadow.dissolves);

        // A layer that casts none, and a tile with no casting rung in view.
        let near = || vec![rung(0, 0.0, 12.0, &[(0, 40)], true)];
        assert!(shadow_rung(&tile(false, near())).is_none());
        let far = vec![rung(2, 30.0, f32::MAX, &[(0, 9)], false)];
        assert!(shadow_rung(&tile(true, far)).is_none());
        let alone = shadow_rung(&tile(true, near())).expect("it casts");
        assert_eq!(alone.ranges.to_vec(), vec![0..40]);
    }

    /// A tile's shadow draws are kept by the rung they cast from. The rung
    /// changes as the camera moves, and a draw holds the mesh and material of
    /// the piece it was made for: one slot for every rung would cast the
    /// first rung's mesh for ever.
    #[test]
    fn a_shadow_draw_is_kept_by_the_rung_it_casts_from() {
        let mut slots: Vec<usize> = (0..8)
            .flat_map(|rung| [draw_slot(rung, false), draw_slot(rung, true)])
            .collect();
        assert_eq!(draw_slot(3, false), 3);
        slots.sort_unstable();
        slots.dedup();
        assert_eq!(slots.len(), 16, "a slot for each rung, twice over");

        // As the camera leaves, the tile casts from rung 0 and then rung 1.
        let near = tile(true, vec![rung(0, 0.0, 12.0, &[(0, 40)], true)]);
        let across = tile(
            true,
            vec![
                rung(0, 0.0, 12.0, &[(0, 10)], true),
                rung(1, 12.0, 30.0, &[(10, 40)], true),
            ],
        );
        let first = shadow_rung(&near).expect("it casts");
        let second = shadow_rung(&across).expect("it casts");
        assert_ne!(
            draw_slot(first.rung, true),
            draw_slot(second.rung, true),
            "the coarser rung's shadow is not drawn with the nearer one's draw"
        );
    }

    /// A material prepared again has new properties at a new address and the
    /// pipelines it had: the key is of the material's type and keys alone.
    #[test]
    fn a_material_prepared_again_asks_for_the_pipeline_it_had() {
        let material = Handle::<StandardMaterial>::default().id().untyped();
        let other = Handle::<Mesh>::default().id().untyped();
        let mesh_key = MeshPipelineKey::DEPTH_PREPASS | MeshPipelineKey::MAY_DISCARD;
        let before = Arc::new(MaterialProperties::default());
        let after = Arc::new(MaterialProperties::default());
        assert!(!Arc::ptr_eq(&before, &after));
        let key = material_pipeline_key(mesh_key, material, &before);
        assert_eq!(key, material_pipeline_key(mesh_key, material, &after));
        // A different view or mesh key, a different type or a different
        // material key is a different pipeline.
        assert_ne!(
            key,
            material_pipeline_key(MeshPipelineKey::DEPTH_PREPASS, material, &after)
        );
        assert_ne!(key, material_pipeline_key(mesh_key, other, &after));
        let keyed = MaterialProperties {
            material_key: bevy::material::key::ErasedMaterialKey::new(7_u32),
            ..default()
        };
        assert_ne!(key, material_pipeline_key(mesh_key, material, &keyed));
    }
}
