// How the water's surface moved, for a temporal resolve:
// `ashlar_bevy::water::WaterMotionMaterial`.
//
// Water is drawn after the opaque scene and writes no motion vectors, so a
// resolve takes its history from where the bed was. Foam carried at a metre a
// second is then averaged over every place it has been, and a still camera
// sees it as streaks that point down the current. This material draws the
// water's mesh once more in the prepass, after everything opaque, and writes
// nothing but the motion: where the pattern at each fragment was a frame ago,
// by the flow field on level water and by the fall on a sheet. It writes no
// depth, so the water still reads the bed behind itself, and no colour in the
// main pass.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::position_world_to_clip;
@if(PREPASS_FRAGMENT) import bevy_pbr::prepass::io::FragmentOutput;
@if(PREPASS_FRAGMENT && MOTION_VECTOR_PREPASS) import bevy_pbr::prepass::bindings::previous_view_uniforms;
@if(PREPASS_FRAGMENT && MOTION_VECTOR_PREPASS) import bevy_render::globals::Globals;

// The prepass has the globals at its own binding.
@if(PREPASS_FRAGMENT && MOTION_VECTOR_PREPASS) @group(0) @binding(1) var<uniform> globals: Globals;

struct AshlarWaterMotion {
    // [field origin x, origin z, texels a metre, 1 when a field is bound]
    field: vec4<f32>,
    // [field cols, rows, spare, spare]
    field_size: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> motion: AshlarWaterMotion;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var field_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var field_sampler: sampler;

// As `water.wesl` has them.
const FLOW_RANGE: f32 = 6.0;
const FLOW_LEAN_SPEED: f32 = 8.0;
const SHEET_PACE: f32 = 3.0;
const FLOW_PERIOD: f32 = 2.4;
const PHASE_GRAIN: f32 = 0.09;
const PHASE_SPREAD: f32 = 1.5;

struct MotionVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @if(WATER_COMPACT_VERTEX) @location(1) uv: vec2<f32>,
    @if(WATER_COMPACT_VERTEX) @location(8) oct_frame: vec4<f32>,
    @if(WATER_COMPACT_VERTEX) @location(9) surface: vec4<f32>,
    @if(!WATER_COMPACT_VERTEX) @location(1) normal: vec3<f32>,
}

struct MotionVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    // Straight up on level water, the face's own on a steeper one.
    @location(1) world_normal: vec3<f32>,
    // The flow a level vertex carries, metres a second.
    @location(2) flow: vec2<f32>,
    // A falling sheet's water, none on level water.
    @location(3) pour: f32,
    // Metres across the river and metres along it.
    @location(4) stream: vec2<f32>,
}

fn motion_oct_decode(oct: vec2<f32>) -> vec3<f32> {
    var xy = oct;
    let z = 1.0 - abs(xy.x) - abs(xy.y);
    if z < 0.0 {
        let s = select(vec2<f32>(-1.0), vec2<f32>(1.0), xy >= vec2<f32>(0.0));
        xy = (1.0 - abs(xy.yx)) * s;
    }
    let v = vec3<f32>(xy.x, xy.y, z);
    let len = length(v);
    if len > 1e-6 {
        return v / len;
    }
    return vec3<f32>(0.0, 1.0, 0.0);
}

@vertex
fn vertex(vertex: MotionVertex) -> MotionVertexOutput {
    var out: MotionVertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    @if(WATER_COMPACT_VERTEX) let local_n = motion_oct_decode(vertex.oct_frame.xy);
    @if(!WATER_COMPACT_VERTEX) let local_n = vertex.normal;
    @if(WATER_COMPACT_VERTEX) let pour = f32(u32(round(vertex.surface.w * 255.0)) >> 2u) / 63.0;
    @if(!WATER_COMPACT_VERTEX) let pour = 0.0;
    let n = mesh_functions::mesh_normal_local_to_world(local_n, vertex.instance_index);
    // The surface as cooked: `water.wesl` lifts a level vertex by the swell
    // and the standing waves, a few centimetres this stage leaves out. The
    // vectors are of the pattern's travel along the surface, which the lift
    // does not change.
    let world = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(vertex.position, 1.0),
    );
    out.flow = vec2<f32>(0.0);
    out.world_normal = n;
    if n.y > 0.7 && pour <= 0.0 {
        out.flow = n.xz / n.y * FLOW_LEAN_SPEED;
        out.world_normal = vec3<f32>(0.0, 1.0, 0.0);
    }
    out.world_position = world;
    out.position = position_world_to_clip(world.xyz);
    out.pour = pour;
    @if(WATER_COMPACT_VERTEX) out.stream = vertex.uv;
    @if(!WATER_COMPACT_VERTEX) out.stream = world.xz;
    return out;
}

fn motion_hash(p: vec2<i32>) -> f32 {
    var h = (bitcast<u32>(p.x) * 0x8da6b343u) ^ (bitcast<u32>(p.y) * 0xd8163841u);
    h = h ^ (h >> 13u);
    h = h * 0x27d4eb2du;
    h = h ^ (h >> 15u);
    return f32(h & 0xffffu) / 65535.0;
}

// The slope of `water.wesl`'s `water_noise` at `p`.
fn motion_noise_slope(p: vec2<f32>) -> vec2<f32> {
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let du = 6.0 * f * (1.0 - f);
    let h00 = motion_hash(i);
    let h10 = motion_hash(i + vec2<i32>(1, 0));
    let h01 = motion_hash(i + vec2<i32>(0, 1));
    let h11 = motion_hash(i + vec2<i32>(1, 1));
    return vec2<f32>(
        du.x * mix(h10 - h00, h11 - h01, u.y),
        du.y * (mix(h01, h11, u.x) - mix(h00, h10, u.x)),
    );
}

// Where the surface's pattern at this fragment was a frame ago, as a motion
// vector. Water too slow to smear writes none and keeps the bed's.
@if(PREPASS_FRAGMENT && MOTION_VECTOR_PREPASS)
fn water_motion(in: MotionVertexOutput) -> vec2<f32> {
    let world = in.world_position.xyz;
    let world_dx = dpdx(world);
    let world_dy = dpdy(world);
    let stream_dx = dpdx(in.stream);
    let stream_dy = dpdy(in.stream);
    let free = in.pour > 0.0;
    let level = in.world_normal.y > 0.7 && !free;

    var flow = in.flow;
    if motion.field.w > 0.5 {
        let texel = (world.xz - motion.field.xy) * motion.field.z + vec2<f32>(0.5);
        let read = textureSampleLevel(field_texture, field_sampler, texel / motion.field_size.xy, 0.0);
        flow = (read.rg * 255.0 - vec2<f32>(128.0)) / 127.0 * FLOW_RANGE;
    }
    // The water's detail is read where the flow carried it from, and the
    // moment that read starts over differs from place to place by a slow
    // noise. Where the moment changes along the flow the pattern is drawn
    // closer or wider, and it passes a fragment slower or faster than the
    // water does.
    let late = dot(flow, motion_noise_slope(world.xz * PHASE_GRAIN))
        * (PHASE_GRAIN * PHASE_SPREAD * FLOW_PERIOD);
    flow /= clamp(1.0 - late, 0.4, 2.5);
    var velocity = vec3<f32>(flow.x, 0.0, flow.y);
    if !level {
        // A face's streaks run along the river's own coordinate. How far
        // the world moves for a metre of it comes from how both change
        // across the screen.
        let det = stream_dx.x * stream_dy.y - stream_dx.y * stream_dy.x;
        let safe = select(det, 1.0, abs(det) < 1e-12);
        var along = (world_dy * stream_dx.x - world_dx * stream_dy.x) / safe;
        let reach = length(along);
        along *= min(reach, 3.0) / max(reach, 1e-6);
        velocity = along * select(length(flow), SHEET_PACE, free);
        if abs(det) < 1e-12 {
            velocity = vec3<f32>(0.0);
        }
    }
    // A sheet's thin edge is mostly the rock behind it.
    if (free && in.pour < 0.12) || dot(velocity, velocity) < 0.0009 {
        discard;
    }
    let now = view.unjittered_clip_from_world * vec4<f32>(world, 1.0);
    let before = previous_view_uniforms.unjittered_clip_from_world
        * vec4<f32>(world - velocity * globals.delta_time, 1.0);
    let before_w = select(-1e-4, 1e-4, before.w >= 0.0);
    let before_safe = select(before_w, before.w, abs(before.w) > 1e-4);
    return (now.xy / now.w - before.xy / before_safe) * vec2<f32>(0.5, -0.5);
}

@if(PREPASS_PIPELINE && PREPASS_FRAGMENT) @fragment
fn fragment(in: MotionVertexOutput) -> FragmentOutput {
    var out: FragmentOutput;
    // The pipeline masks the normal off; SSAO keeps the bed's.
    @if(NORMAL_PREPASS) out.normal = vec4<f32>(0.0);
    @if(MOTION_VECTOR_PREPASS) out.motion_vector = water_motion(in);
    return out;
}

// A prepass with no target has nothing to write.
@if(PREPASS_PIPELINE && !PREPASS_FRAGMENT) @fragment
fn fragment(in: MotionVertexOutput) {
    discard;
}

// The main pass draws none of it: its depth test never passes.
@if(!PREPASS_PIPELINE) @fragment
fn fragment(in: MotionVertexOutput) -> @location(0) vec4<f32> {
    discard;
    return vec4<f32>(0.0);
}
