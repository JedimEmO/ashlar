// The vertex stage of `ashlar_bevy::scatter`: one cooked piece drawn once for
// every plant of a tile.
//
// The fragment stage is the surface material's own (`anti_tiling.wesl`), in
// the main pass, the prepass and the shadow pass, and it is handed what the
// surface shader's vertex stage hands it. Three things differ here.
//
// The plant is placed by its instance: the piece's pose in the prop, the
// plant's scale and turn, its position in the tile, and then the tile's
// transform.
//
// The mesh uniform at group 2 is the tile's and holds one entry, so every
// read of it is at index 0, here and in the fragment stage, which finds it by
// the `instance_index` this stage writes. The index the GPU counts plants by
// is never read.
//
// The wind is the surface shader's `ashlar_vertex_wind`, about the place a
// prop of the plant would have its origin, with the plant's seed moving the
// phase of its sway, and with the wood of a layer that asks for it answering
// as heavy wood does.
//
// How much of a plant a draw shows, and how the plant stands on its ground,
// are `scatter_plant.wesl`'s, which the impostor's vertex stage asks as well.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::view_transformations::position_world_to_clip;
@if(PREPASS_PIPELINE) import bevy_pbr::prepass::io::VertexOutput;
@if(PREPASS_PIPELINE) import bevy_render::globals::Globals;
@if(!PREPASS_PIPELINE) import bevy_pbr::render::forward_io::VertexOutput;
@if(!PREPASS_PIPELINE) import bevy_pbr::render::mesh_view_bindings::globals;
import package::ashlar::anti_tiling::{ashlar_oct_decode, ashlar_vertex_wind};
import package::ashlar::scatter_plant::{
    ScatterPlant, ScatterPresence, scatter_draw, scatter_plant, scatter_presence, scatter_stand,
    scatter_tint_code,
};

@if(PREPASS_PIPELINE) @group(0) @binding(1) var<uniform> scatter_globals: Globals;

struct ScatterVertex {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(8) oct_frame: vec4<f32>,
    @location(9) surface: vec4<f32>,
    // The plant's place in the tile, metres.
    @location(11) at: vec3<f32>,
    // x: its turn about Y as a fraction of a full turn; y: its seed in 0..1.
    @location(12) turn_seed: vec2<f32>,
    @location(13) scale: f32,
    // xy: the ground's normal as two signed bytes; zw: the plant's rank in
    // its tile, as its high and its low seven bits.
    @location(14) ground: vec4<f32>,
}

fn scatter_plant_of(vertex: ScatterVertex) -> ScatterPlant {
    return scatter_plant(vertex.at, vertex.turn_seed, vertex.scale, vertex.ground);
}

// `ashlar_vertex_wind` takes the phase of a plant's sway from its origin, at
// 0.073 of a cycle a metre of the origin's height. Raising the plant and its
// origin together by this many metres, and lowering the result again, moves
// the phase one full cycle and the plant nowhere.
const SCATTER_PHASE_METRES: f32 = 13.699;

// Where every vertex of a plant a draw does not show is put: one point, so
// its triangles have no area, and on the wrong side of the near plane, so
// they are thrown out before they are set up.
const SCATTER_NOWHERE: vec4<f32> = vec4<f32>(0.0, 0.0, 2.0, 1.0);

fn scatter_pose(v: vec3<f32>) -> vec3<f32> {
    let q = scatter_draw.rotation;
    return v + 2.0 * cross(q.xyz, cross(q.xyz, v) + q.w * v);
}

// A direction of the piece's mesh, in the tile's frame.
fn scatter_direction(v: vec3<f32>, plant: ScatterPlant) -> vec3<f32> {
    return scatter_stand(scatter_pose(v), plant);
}

// A point of the piece's mesh, in the tile's frame.
fn scatter_point(position: vec3<f32>, plant: ScatterPlant, presence: ScatterPresence) -> vec3<f32> {
    var p = scatter_draw.translation + scatter_pose(position);
    p = vec3<f32>(p.x * presence.wider, p.y, p.z * presence.wider);
    return plant.at + scatter_stand(p * (plant.scale * presence.size), plant);
}

// The plant's texture coordinate, slid along u by its seed where its layer
// asks for it.
fn scatter_uv(uv: vec2<f32>, plant: ScatterPlant) -> vec2<f32> {
    return vec2<f32>(uv.x + plant.seed * scatter_draw.reach.z, uv.y);
}

// Where a prop of this plant would have the piece's origin, in the tile's
// frame: the pivot the wind sways about.
fn scatter_origin(plant: ScatterPlant) -> vec3<f32> {
    return plant.at + scatter_stand(scatter_draw.translation * plant.scale, plant);
}

fn scatter_sway(
    world_from_tile: mat4x4<f32>,
    position: vec3<f32>,
    plant: ScatterPlant,
    presence: ScatterPresence,
    weight: f32,
    seconds: f32,
) -> vec4<f32> {
    let world = mesh_functions::mesh_position_local_to_world(
        world_from_tile,
        vec4<f32>(scatter_point(position, plant, presence), 1.0),
    );
    let origin = mesh_functions::mesh_position_local_to_world(
        world_from_tile,
        vec4<f32>(scatter_origin(plant), 1.0),
    ).xyz;
    let lift = plant.seed * SCATTER_PHASE_METRES;
    let told = vec3<f32>(origin.x, origin.y + lift, origin.z);
    let lifted = vec3<f32>(world.x, world.y + lift, world.z);
    // A plant on the edge of its share sways by its size, so it does not
    // wave about a point as it goes.
    let swayed = ashlar_vertex_wind(lifted, told, weight * presence.size, seconds, scatter_draw.sway.xy);
    return vec4<f32>(swayed.x, swayed.y - lift, swayed.z, world.w);
}

@if(!PREPASS_PIPELINE) @vertex
fn vertex(vertex: ScatterVertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_tile = mesh_functions::get_world_from_local(0u);
    let plant = scatter_plant_of(vertex);
    let presence = scatter_presence(world_from_tile, plant);
    // A plant that is another draw's, or past its share, is not worked out:
    // its vertices all go to one place outside the view.
    if presence.size <= 0.0 {
        out.position = SCATTER_NOWHERE;
        return out;
    }
    let flags = u32(round(vertex.surface.w * 255.0));
    let is_cut = f32(flags & 1u);
    let tangent_w = select(1.0, -1.0, (flags & 2u) != 0u);
    let wind_weight = f32(flags >> 2u) / 63.0;

    let local_n = scatter_direction(ashlar_oct_decode(vertex.oct_frame.xy), plant);
    let local_t = scatter_direction(ashlar_oct_decode(vertex.oct_frame.zw), plant);
    out.world_normal = mesh_functions::mesh_normal_local_to_world(local_n, 0u);
    let world_mat3 = mat3x3<f32>(
        world_from_tile[0].xyz,
        world_from_tile[1].xyz,
        world_from_tile[2].xyz,
    );
    let wt_raw = world_mat3 * local_t;
    let wt_len = length(wt_raw);
    let wt_dir = select(vec3<f32>(1.0, 0.0, 0.0), wt_raw / max(wt_len, 1e-6), wt_len > 1e-6);
    out.world_tangent = vec4<f32>(wt_dir, tangent_w);

    let world = scatter_sway(
        world_from_tile,
        vertex.position,
        plant,
        presence,
        wind_weight,
        globals.time,
    );
    out.world_position = world;
    out.position = position_world_to_clip(world.xyz);
    out.uv = scatter_uv(vertex.uv, plant);
    @if(VISIBILITY_RANGE_DITHER) out.visibility_range_dither = presence.dither;
    // `[local_ao, sky_visibility, signed_curvature, cut_flag]`, as the surface
    // shader packs them, with the plant's own tint in place of the cut flag
    // where its layer gives it one: the surface's fragment stage reads no cut
    // flag of a plant.
    let tint = scatter_tint_code(plant);
    out.color = vec4<f32>(vertex.surface.x, vertex.surface.y, vertex.surface.z, select(is_cut, tint, tint > 1.5));
    out.instance_index = 0u;
    return out;
}

@if(PREPASS_PIPELINE) @vertex
fn vertex(vertex: ScatterVertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_tile = mesh_functions::get_world_from_local(0u);
    let plant = scatter_plant_of(vertex);
    let presence = scatter_presence(world_from_tile, plant);
    if presence.size <= 0.0 {
        out.position = SCATTER_NOWHERE;
        return out;
    }
    let flags = u32(round(vertex.surface.w * 255.0));
    let wind_weight = f32(flags >> 2u) / 63.0;

    let world = scatter_sway(
        world_from_tile,
        vertex.position,
        plant,
        presence,
        wind_weight,
        scatter_globals.time,
    );
    out.position = position_world_to_clip(world.xyz);
    out.world_position = world;

    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) out.unclipped_depth = out.position.z;
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) out.position.z = min(out.position.z, 1.0);

    @if(VERTEX_UVS_A) out.uv = scatter_uv(vertex.uv, plant);

    @if(NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_NORMALS) out.world_normal = mesh_functions::mesh_normal_local_to_world(
        scatter_direction(ashlar_oct_decode(vertex.oct_frame.xy), plant),
        0u,
    );

    // Where the vertex was a frame ago: the tile's previous transform and the
    // wind of the previous clock.
    @if(MOTION_VECTOR_PREPASS) out.previous_world_position = scatter_sway(
        mesh_functions::get_previous_world_from_local(0u),
        vertex.position,
        plant,
        presence,
        wind_weight,
        scatter_globals.time - scatter_globals.delta_time,
    );

    @if(VISIBILITY_RANGE_DITHER) out.visibility_range_dither = presence.dither;

    @if(VERTEX_OUTPUT_INSTANCE_INDEX) out.instance_index = 0u;
    return out;
}
