//! The render world's half of the particles: the pool on the GPU, the compute
//! pass that steps it, and the draw in Bevy's transparent phase.
//!
//! Nothing here is public beyond what the browser-floor test needs to find:
//! the shader paths `ashlar/particles/simulate.wgsl` and
//! `ashlar/particles/draw.wgsl`, and the compute pipeline's label,
//! [`SIMULATE_LABEL`].
//!
//! The compute pass runs once a frame in the `Render` schedule, after the bind
//! groups are prepared and before the graph renders, as Bevy's own
//! environment-map filter does, under a diagnostic span of the same name as
//! its pipeline. Each planned step is one dispatch with its own uniform at a
//! 256-byte offset.
//!
//! The draw is one `Transparent3d` item per emitter a view sees. Its pipeline
//! is laid out as the camera's own mesh view layout in group 0, so the
//! particles read the same lights, shadow maps and depth prepass the surfaces
//! do, and the particle group in group 1: the pool and the emitter table,
//! read-only in the vertex stage, and one 256-byte uniform per drawn emitter.

use std::sync::atomic::Ordering;

use bevy::{
    asset::uuid::Uuid,
    core_pipeline::core_3d::{CORE_3D_DEPTH_FORMAT, Transparent3d, TransparentSortingInfo3d},
    ecs::{
        query::ROQueryItem,
        system::{SystemParamItem, lifetimeless::SRes},
    },
    pbr::{MeshPipeline, MeshPipelineKey, MeshPipelineSystems, SetMeshViewBindGroup, ViewKeyCache},
    prelude::*,
    render::{
        GpuResourceAppExt, Render, RenderApp, RenderStartup, RenderSystems,
        camera::ExtractedCamera,
        diagnostic::RecordDiagnostics,
        render_phase::{
            AddRenderCommand, DrawFunctions, PhaseItem, PhaseItemExtraIndex, RenderCommand,
            RenderCommandResult, SetItemPipeline, TrackedRenderPass, ViewSortedRenderPhases,
        },
        render_resource::{
            BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries,
            BindingResource, BlendComponent, BlendFactor, BlendOperation, BlendState, Buffer,
            BufferBinding, BufferDescriptor, BufferUsages, CachedComputePipelineId,
            CachedPipelineState, ColorTargetState, ColorWrites, CompareFunction,
            ComputePassDescriptor, ComputePipelineDescriptor, DepthBiasState, DepthStencilState,
            FragmentState, MultisampleState, PipelineCache, PrimitiveState,
            RenderPipelineDescriptor, ShaderStages, ShaderType, SpecializedRenderPipeline,
            SpecializedRenderPipelines, StencilState, VertexState,
            binding_types::{storage_buffer, storage_buffer_read_only, uniform_buffer},
            encase,
        },
        renderer::{RenderContext, RenderDevice, RenderQueue},
        sync_world::MainEntity,
        view::ExtractedView,
    },
    shader::{Shader, ShaderDefVal},
};

use super::{
    ParticleBlend, ParticleFrame,
    sim::{BlockGpu, EmitterGpu, Particle, SIMULATE_WGSL, StepGpu},
};
use crate::clock::SimulationReady;

/// The draw shader's text.
pub const DRAW_WGSL: &str = include_str!("draw.wgsl");

/// The compute pipeline's label, and its diagnostic span's name.
pub const SIMULATE_LABEL: &str = "ashlar_particles_simulate";

/// The draw pipelines' label.
pub const DRAW_LABEL: &str = "ashlar_particles_draw";

/// The ids the two shaders are registered under: random constants, as the
/// film's is.
const SIMULATE_SHADER: Uuid = Uuid::from_u128(0x3c0f_92aa_51d7_4e0b_8a6c_2f91_d4e7_b815);
const DRAW_SHADER: Uuid = Uuid::from_u128(0x7a41_e6c3_0b28_4f95_9d1e_c5a8_3f60_2b47);

fn simulate_shader() -> Handle<Shader> {
    Handle::Uuid(SIMULATE_SHADER, std::marker::PhantomData)
}

fn draw_shader() -> Handle<Shader> {
    Handle::Uuid(DRAW_SHADER, std::marker::PhantomData)
}

/// The stride of a dynamic uniform: the largest offset alignment a device may
/// ask for.
const UNIFORM_STRIDE: u64 = 256;

/// One drawn emitter for one view, as `draw.wgsl`'s `Draw` declares it.
#[derive(ShaderType, Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct DrawGpu {
    pub slot: u32,
    pub first: u32,
    pub ring: u32,
    pub oldest: u32,
    pub flip: u32,
    pub alpha: f32,
    pub pad_a: u32,
    pub pad_b: u32,
}

/// The particle pool, for a test that reads it back against the CPU mirror.
/// Not part of the API.
#[doc(hidden)]
#[must_use]
pub fn pool_buffer(render_world: &World) -> Option<Buffer> {
    render_world.get_resource::<ParticleBuffers>()?.pool.clone()
}

/// The render world's flag the main world's planner waits on.
#[derive(Resource, Clone)]
struct ReadyFlag(SimulationReady);

/// The render-world entity every particle draw item is filed under.
#[derive(Resource)]
struct ParticleRenderer(Entity);

impl FromWorld for ParticleRenderer {
    fn from_world(world: &mut World) -> Self {
        Self(world.spawn(Name::new("AshlarParticleRenderer")).id())
    }
}

/// The two layouts, the compute pipeline, and what a draw pipeline is
/// specialised from.
#[derive(Resource, Clone)]
pub(crate) struct ParticlePipelines {
    simulate_layout: BindGroupLayoutDescriptor,
    draw_layout: BindGroupLayoutDescriptor,
    simulate: CachedComputePipelineId,
    mesh_pipeline: MeshPipeline,
}

/// What a draw pipeline varies by.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct ParticleDrawKey {
    view: MeshPipelineKey,
    alpha: bool,
    lit: bool,
}

impl SpecializedRenderPipeline for ParticlePipelines {
    type Key = ParticleDrawKey;

    fn specialize(&self, key: Self::Key) -> RenderPipelineDescriptor {
        let view_layout = self.mesh_pipeline.get_view_layout(key.view.into());
        let samples = key.view.msaa_samples();
        let mut vertex_defs: Vec<ShaderDefVal> = Vec::new();
        if samples > 1 {
            vertex_defs.push("MULTISAMPLED".into());
        }
        let mut fragment_defs = vertex_defs.clone();
        fragment_defs.push("SHADOW_FILTER_METHOD_HARDWARE_2X2".into());
        if key.view.contains(MeshPipelineKey::DEPTH_PREPASS) {
            fragment_defs.push("DEPTH_PREPASS".into());
        }
        if key.lit {
            fragment_defs.push("PARTICLE_LIT".into());
        }
        if key.alpha {
            fragment_defs.push("PARTICLE_ALPHA".into());
        }
        let blend = if key.alpha {
            BlendState::PREMULTIPLIED_ALPHA_BLENDING
        } else {
            BlendState {
                color: BlendComponent {
                    src_factor: BlendFactor::One,
                    dst_factor: BlendFactor::One,
                    operation: BlendOperation::Add,
                },
                alpha: BlendComponent {
                    src_factor: BlendFactor::Zero,
                    dst_factor: BlendFactor::One,
                    operation: BlendOperation::Add,
                },
            }
        };
        RenderPipelineDescriptor {
            label: Some(DRAW_LABEL.into()),
            layout: vec![view_layout.main_layout.clone(), self.draw_layout.clone()],
            immediate_size: 0,
            vertex: VertexState {
                shader: draw_shader(),
                shader_defs: vertex_defs,
                entry_point: Some("vertex".into()),
                buffers: Vec::new(),
            },
            primitive: PrimitiveState::default(),
            depth_stencil: Some(DepthStencilState {
                format: CORE_3D_DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(CompareFunction::GreaterEqual),
                stencil: StencilState::default(),
                bias: DepthBiasState::default(),
            }),
            multisample: MultisampleState {
                count: samples,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(FragmentState {
                shader: draw_shader(),
                shader_defs: fragment_defs,
                entry_point: Some("fragment".into()),
                targets: vec![Some(ColorTargetState {
                    format: key.view.target_format(),
                    blend: Some(blend),
                    write_mask: ColorWrites::ALL,
                })],
            }),
            zero_initialize_workgroup_memory: false,
        }
    }
}

/// The GPU buffers and the bind groups over them.
#[derive(Resource, Default)]
pub(crate) struct ParticleBuffers {
    pool: Option<Buffer>,
    emitters: Option<Buffer>,
    blocks: Option<Buffer>,
    steps: Option<Buffer>,
    draws: Option<Buffer>,
    simulate_group: Option<BindGroup>,
    draw_group: Option<BindGroup>,
    /// The frame whose dispatches are written and waiting to run.
    pending: u64,
    /// The last frame simulated.
    simulated: u64,
}

/// What the views draw this frame: one uniform each, in queue order, and the
/// ring each draws.
#[derive(Resource, Default)]
pub(crate) struct ParticleDrawList {
    draws: Vec<DrawGpu>,
}

/// Adds the render world's systems. Called from the plugin's `build`.
pub(crate) fn build(app: &mut App, ready: SimulationReady) {
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .insert_resource(ReadyFlag(ready))
        .init_resource::<ParticleBuffers>()
        .init_resource::<ParticleDrawList>()
        .init_gpu_resource::<SpecializedRenderPipelines<ParticlePipelines>>()
        .add_render_command::<Transparent3d, DrawParticleItem>()
        .add_systems(
            RenderStartup,
            init_particle_pipelines.after(MeshPipelineSystems),
        )
        .add_systems(
            Render,
            (
                queue_particles.in_set(RenderSystems::Queue),
                prepare_particle_buffers.in_set(RenderSystems::PrepareResources),
                prepare_particle_bind_groups.in_set(RenderSystems::PrepareBindGroups),
                simulate_particles
                    .after(RenderSystems::PrepareBindGroups)
                    .before(RenderSystems::Render),
            ),
        );
}

/// Registers the two shaders. Called from the plugin's `finish`.
pub(crate) fn finish(app: &mut App) {
    let Some(mut shaders) = app.world_mut().get_resource_mut::<Assets<Shader>>() else {
        return;
    };
    for (handle, text, path) in [
        (
            simulate_shader(),
            SIMULATE_WGSL,
            "ashlar/particles/simulate.wgsl",
        ),
        (draw_shader(), DRAW_WGSL, "ashlar/particles/draw.wgsl"),
    ] {
        if shaders.contains(handle.id()) {
            continue;
        }
        shaders
            .insert(handle.id(), Shader::from_wgsl(text, path))
            .unwrap_or_else(|error| panic!("registering {path}: {error}"));
    }
}

#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn init_particle_pipelines(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    mesh_pipeline: Res<MeshPipeline>,
) {
    let simulate_layout = BindGroupLayoutDescriptor::new(
        "ashlar_particles_simulate_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                storage_buffer::<Particle>(false),
                storage_buffer_read_only::<EmitterGpu>(false),
                storage_buffer_read_only::<BlockGpu>(false),
                uniform_buffer::<StepGpu>(true),
            ),
        ),
    );
    let draw_layout = BindGroupLayoutDescriptor::new(
        "ashlar_particles_draw_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::VERTEX,
            (
                storage_buffer_read_only::<Particle>(false),
                storage_buffer_read_only::<EmitterGpu>(false),
                uniform_buffer::<DrawGpu>(true),
            ),
        ),
    );
    let simulate = cache.queue_compute_pipeline(ComputePipelineDescriptor {
        label: Some(SIMULATE_LABEL.into()),
        layout: vec![simulate_layout.clone()],
        immediate_size: 0,
        shader: simulate_shader(),
        shader_defs: Vec::new(),
        entry_point: Some("simulate".into()),
        zero_initialize_workgroup_memory: false,
    });
    commands.init_resource::<ParticleRenderer>();
    commands.insert_resource(ParticlePipelines {
        simulate_layout,
        draw_layout,
        simulate,
        mesh_pipeline: mesh_pipeline.clone(),
    });
}

/// Files one transparent item per emitter each `Hdr` view sees, and builds
/// the uniform list the items point into.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
#[allow(clippy::too_many_arguments, reason = "one queue system's inputs")]
fn queue_particles(
    frame: Option<Res<ParticleFrame>>,
    pipelines: Option<Res<ParticlePipelines>>,
    renderer: Option<Res<ParticleRenderer>>,
    mut specialized: ResMut<SpecializedRenderPipelines<ParticlePipelines>>,
    cache: Res<PipelineCache>,
    draw_functions: Res<DrawFunctions<Transparent3d>>,
    mut phases: ResMut<ViewSortedRenderPhases<Transparent3d>>,
    views: Query<(&ExtractedView, &ExtractedCamera)>,
    key_cache: Res<ViewKeyCache>,
    mut list: ResMut<ParticleDrawList>,
    mut warned: Local<bool>,
) {
    list.draws.clear();
    let (Some(frame), Some(pipelines), Some(renderer)) = (frame, pipelines, renderer) else {
        return;
    };
    if frame.draws.is_empty() {
        return;
    }
    let Some(draw_function) = draw_functions.read().get_id::<DrawParticleItem>() else {
        return;
    };
    for (view, camera) in &views {
        let Some(phase) = phases.get_mut(&view.retained_view_entity) else {
            continue;
        };
        let Some(&view_key) = key_cache.get(&view.retained_view_entity) else {
            continue;
        };
        let main = view.retained_view_entity.main_entity.id();
        let view_position = view.world_from_view.translation();
        for draw in &frame.draws {
            let Some(&(_, share)) = draw.cameras.iter().find(|(camera, _)| *camera == main) else {
                continue;
            };
            if !camera.hdr {
                if !*warned {
                    *warned = true;
                    tracing::warn!(
                        "ashlar particles are drawn on cameras with `Hdr` only; a camera \
                         without it sees none"
                    );
                }
                break;
            }
            let pipeline = specialized.specialize(
                &cache,
                &pipelines,
                ParticleDrawKey {
                    view: view_key,
                    alpha: draw.blend == ParticleBlend::Alpha,
                    lit: draw.lit,
                },
            );
            let flip = draw.blend == ParticleBlend::Alpha
                && (view_position - draw.centre).dot(draw.mean_velocity) > 0.0;
            #[expect(
                clippy::cast_possible_truncation,
                reason = "one entry per drawn emitter per view, a few thousand at most"
            )]
            let index = list.draws.len() as u32;
            list.draws.push(DrawGpu {
                slot: draw.slot,
                first: draw.first,
                ring: draw.ring,
                oldest: draw.oldest,
                flip: u32::from(flip),
                alpha: share,
                pad_a: 0,
                pad_b: 0,
            });
            phase.add_transient(Transparent3d {
                sorting_info: TransparentSortingInfo3d::Sorted {
                    mesh_center: draw.middle,
                    depth_bias: 0.0,
                },
                distance: 0.0,
                pipeline,
                entity: (renderer.0, MainEntity::from(draw.entity)),
                draw_function,
                batch_range: 0..1,
                extra_index: PhaseItemExtraIndex::DynamicOffset(index),
                indexed: false,
            });
        }
    }
}

/// A buffer of at least `size` bytes, made again larger when it is not.
fn ensure(
    device: &RenderDevice,
    buffer: &mut Option<Buffer>,
    label: &'static str,
    size: u64,
    usage: BufferUsages,
) -> bool {
    let size = size.max(16).next_power_of_two();
    if buffer.as_ref().is_some_and(|buffer| buffer.size() >= size) {
        return false;
    }
    *buffer = Some(device.create_buffer(&BufferDescriptor {
        label: Some(label),
        size,
        usage,
        mapped_at_creation: false,
    }));
    true
}

/// `items` as a storage array, in encase's layout.
fn storage_bytes<T>(items: &[T]) -> Vec<u8>
where
    [T]: ShaderType + encase::internal::WriteInto,
{
    let mut bytes = encase::StorageBuffer::new(Vec::<u8>::new());
    bytes
        .write(items)
        .unwrap_or_else(|error| panic!("laying out a particle buffer: {error}"));
    bytes.into_inner()
}

/// `items` as dynamic uniforms, one each [`UNIFORM_STRIDE`] bytes.
fn uniform_bytes<T: ShaderType + encase::internal::WriteInto>(items: &[T]) -> Vec<u8> {
    let mut bytes =
        encase::DynamicUniformBuffer::new_with_alignment(Vec::<u8>::new(), UNIFORM_STRIDE);
    for item in items {
        bytes
            .write(item)
            .unwrap_or_else(|error| panic!("laying out a particle uniform: {error}"));
    }
    bytes.into_inner()
}

/// Makes the pool once, and writes this frame's table, blocks, steps and
/// draws.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn prepare_particle_buffers(
    frame: Option<Res<ParticleFrame>>,
    list: Res<ParticleDrawList>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut buffers: ResMut<ParticleBuffers>,
) {
    let Some(frame) = frame else {
        return;
    };
    let Some(budget) = frame.budget else {
        return;
    };
    let buffers = &mut *buffers;
    if buffers.pool.is_none() {
        // wgpu zeroes a new buffer, so every slot starts dead.
        buffers.pool = Some(device.create_buffer(&BufferDescriptor {
            label: Some("ashlar_particles_pool"),
            size: (u64::from(budget.pool.max(1)) * Particle::min_size().get()).max(16),
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST | BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        }));
        buffers.emitters = Some(device.create_buffer(&BufferDescriptor {
            label: Some("ashlar_particles_emitters"),
            size: (u64::from(budget.emitters.max(1)) * EmitterGpu::min_size().get()).max(16),
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }));
    }
    if frame.generation != buffers.pending && frame.generation != buffers.simulated {
        buffers.pending = frame.generation;
        if !frame.table.is_empty()
            && let Some(emitters) = &buffers.emitters
        {
            let bytes = storage_bytes(&frame.table);
            let fits = usize::try_from(emitters.size()).unwrap_or(usize::MAX);
            queue.write_buffer(emitters, 0, &bytes[..bytes.len().min(fits)]);
        }
        if !frame.dispatches.is_empty() {
            let blocks = storage_bytes(&frame.blocks);
            ensure(
                &device,
                &mut buffers.blocks,
                "ashlar_particles_blocks",
                blocks.len() as u64,
                BufferUsages::STORAGE | BufferUsages::COPY_DST,
            );
            let steps: Vec<StepGpu> = frame.dispatches.iter().map(|d| d.step).collect();
            let steps = uniform_bytes(&steps);
            ensure(
                &device,
                &mut buffers.steps,
                "ashlar_particles_steps",
                steps.len() as u64,
                BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            );
            if let (Some(block_buffer), Some(step_buffer)) = (&buffers.blocks, &buffers.steps) {
                queue.write_buffer(block_buffer, 0, &blocks);
                queue.write_buffer(step_buffer, 0, &steps);
            }
        }
    }
    if !list.draws.is_empty() {
        let draws = uniform_bytes(&list.draws);
        ensure(
            &device,
            &mut buffers.draws,
            "ashlar_particles_draws",
            draws.len() as u64,
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );
        if let Some(draw_buffer) = &buffers.draws {
            queue.write_buffer(draw_buffer, 0, &draws);
        }
    }
}

/// The buffer as a binding of one `T`, for a dynamic uniform.
fn one_of<T: ShaderType>(buffer: &Buffer) -> BindingResource<'_> {
    BindingResource::Buffer(BufferBinding {
        buffer,
        offset: 0,
        size: Some(T::min_size()),
    })
}

#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn prepare_particle_bind_groups(
    frame: Option<Res<ParticleFrame>>,
    list: Res<ParticleDrawList>,
    pipelines: Option<Res<ParticlePipelines>>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    mut buffers: ResMut<ParticleBuffers>,
) {
    let buffers = &mut *buffers;
    buffers.simulate_group = None;
    buffers.draw_group = None;
    let (Some(frame), Some(pipelines)) = (frame, pipelines) else {
        return;
    };
    let (Some(pool), Some(emitters)) = (&buffers.pool, &buffers.emitters) else {
        return;
    };
    if !frame.dispatches.is_empty()
        && buffers.pending != buffers.simulated
        && let (Some(blocks), Some(steps)) = (&buffers.blocks, &buffers.steps)
    {
        buffers.simulate_group = Some(device.create_bind_group(
            "ashlar_particles_simulate_group",
            &cache.get_bind_group_layout(&pipelines.simulate_layout),
            &BindGroupEntries::sequential((
                pool.as_entire_binding(),
                emitters.as_entire_binding(),
                blocks.as_entire_binding(),
                one_of::<StepGpu>(steps),
            )),
        ));
    }
    if !list.draws.is_empty()
        && let Some(draws) = &buffers.draws
    {
        buffers.draw_group = Some(device.create_bind_group(
            "ashlar_particles_draw_group",
            &cache.get_bind_group_layout(&pipelines.draw_layout),
            &BindGroupEntries::sequential((
                pool.as_entire_binding(),
                emitters.as_entire_binding(),
                one_of::<DrawGpu>(draws),
            )),
        ));
    }
}

/// Runs the frame's clears and dispatches, and tells the main world when the
/// pipeline has compiled.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn simulate_particles(
    frame: Option<Res<ParticleFrame>>,
    pipelines: Option<Res<ParticlePipelines>>,
    ready: Option<Res<ReadyFlag>>,
    cache: Res<PipelineCache>,
    mut buffers: ResMut<ParticleBuffers>,
    mut ctx: RenderContext,
) {
    let Some(pipelines) = pipelines else {
        return;
    };
    if let Some(ready) = &ready {
        match cache.get_compute_pipeline_state(pipelines.simulate) {
            CachedPipelineState::Ok(_) => ready.0.0.store(true, Ordering::Release),
            CachedPipelineState::Err(error) if !ready.0.0.swap(true, Ordering::AcqRel) => {
                tracing::error!(
                    "the particle simulation's pipeline did not compile, so no particle \
                     moves: {error}"
                );
            }
            _ => {}
        }
    }
    let Some(frame) = frame else {
        return;
    };
    if buffers.pending == buffers.simulated || frame.generation != buffers.pending {
        return;
    }
    let Some(pipeline) = cache.get_compute_pipeline(pipelines.simulate) else {
        return;
    };
    let Some(pool) = buffers.pool.clone() else {
        return;
    };
    buffers.simulated = buffers.pending;
    let particle = Particle::min_size().get();
    for &(first, count) in &frame.clears {
        let end = u64::from(first + count) * particle;
        if count == 0 || end > pool.size() {
            continue;
        }
        ctx.command_encoder().clear_buffer(
            &pool,
            u64::from(first) * particle,
            Some(u64::from(count) * particle),
        );
    }
    let Some(group) = &buffers.simulate_group else {
        return;
    };
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let mut pass = ctx
        .command_encoder()
        .begin_compute_pass(&ComputePassDescriptor {
            label: Some(SIMULATE_LABEL),
            timestamp_writes: None,
        });
    let span = diagnostics.pass_span(&mut pass, SIMULATE_LABEL);
    pass.set_pipeline(pipeline);
    for (index, dispatch) in frame.dispatches.iter().enumerate() {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a frame's dispatches, a few hundred at most, times 256 bytes"
        )]
        let offset = (index as u64 * UNIFORM_STRIDE) as u32;
        pass.set_bind_group(0, group, &[offset]);
        pass.dispatch_workgroups(dispatch.blocks, 1, 1);
    }
    span.end(&mut pass);
}

/// Sets the particle group at its draw's offset and draws its ring.
pub(crate) struct DrawParticles;

impl<P: PhaseItem> RenderCommand<P> for DrawParticles {
    type Param = (SRes<ParticleBuffers>, SRes<ParticleDrawList>);
    type ViewQuery = ();
    type ItemQuery = ();

    fn render<'w>(
        item: &P,
        _view: ROQueryItem<'w, '_, Self::ViewQuery>,
        _entity: Option<ROQueryItem<'w, '_, Self::ItemQuery>>,
        (buffers, list): SystemParamItem<'w, '_, Self::Param>,
        pass: &mut TrackedRenderPass<'w>,
    ) -> RenderCommandResult {
        let PhaseItemExtraIndex::DynamicOffset(index) = item.extra_index() else {
            return RenderCommandResult::Skip;
        };
        let Some(group) = &buffers.into_inner().draw_group else {
            return RenderCommandResult::Skip;
        };
        let Some(draw) = list.into_inner().draws.get(index as usize) else {
            return RenderCommandResult::Skip;
        };
        #[expect(
            clippy::cast_possible_truncation,
            reason = "an index below a few thousand, times 256 bytes"
        )]
        let offset = (u64::from(index) * UNIFORM_STRIDE) as u32;
        pass.set_bind_group(1, group, &[offset]);
        pass.draw(0..6, 0..draw.ring);
        RenderCommandResult::Success
    }
}

/// The whole draw of one emitter.
type DrawParticleItem = (SetItemPipeline, SetMeshViewBindGroup<0>, DrawParticles);

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "the shader's own text, a failure of which is the test failing"
)]
mod tests {
    use std::num::NonZero;

    use super::*;

    #[test]
    fn the_draw_uniform_is_laid_out_as_the_wgsl_declares_it() {
        assert_eq!(DrawGpu::min_size().get(), 32);
        let body = &DRAW_WGSL[DRAW_WGSL.find("struct Draw {").unwrap()..];
        let body = &body[..body.find('}').unwrap()];
        let fields: Vec<&str> = body
            .lines()
            .skip(1)
            .map(|line| line.trim().trim_end_matches(','))
            .filter(|line| !line.is_empty())
            .collect();
        assert_eq!(
            fields,
            [
                "slot: u32",
                "first: u32",
                "ring: u32",
                "oldest: u32",
                "flip: u32",
                "alpha: f32",
                "pad_a: u32",
                "pad_b: u32"
            ]
        );
        assert_eq!(
            NonZero::new(32_u64),
            Some(DrawGpu::min_size()),
            "a draw's uniform is two vec4s"
        );
    }
}
