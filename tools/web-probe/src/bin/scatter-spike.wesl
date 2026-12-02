// The instanced mode's whole shader: a plant per instance, placed by the
// instance's position, yaw and scale, lit by one direction and cut by the
// texture's alpha. It reads the view and nothing of the mesh's own uniform, so
// it draws the same with and without indirect drawing.

import bevy_pbr::render::mesh_view_bindings::view;

@group(3) @binding(0) var plant_texture: texture_2d<f32>;
@group(3) @binding(1) var plant_sampler: sampler;

// Towards the sun; `SUN` in scatter-spike.rs is the same direction.
const TO_SUN: vec3<f32> = vec3<f32>(0.40161, 0.72290, 0.56225);
const CUTOFF: f32 = 0.42;

struct Vertex {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    // The plant's place in the world, metres.
    @location(8) at: vec3<f32>,
    // x: yaw as a fraction of a turn; y: scale as a fraction of four.
    @location(9) turn_scale: vec2<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
};

@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    let yaw = vertex.turn_scale.x * 6.2831853;
    let scale = vertex.turn_scale.y * 4.0;
    let c = cos(yaw);
    let s = sin(yaw);
    let turn = mat3x3<f32>(
        vec3<f32>(c, 0.0, -s),
        vec3<f32>(0.0, 1.0, 0.0),
        vec3<f32>(s, 0.0, c),
    );
    let world = turn * (vertex.position * scale) + vertex.at;
    var out: VertexOutput;
    out.clip_position = view.clip_from_world * vec4<f32>(world, 1.0);
    out.world_normal = turn * vertex.normal;
    out.uv = vertex.uv;
    return out;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let texel = textureSample(plant_texture, plant_sampler, in.uv);
    if texel.a < CUTOFF {
        discard;
    }
    var normal = normalize(in.world_normal);
    if !front {
        normal = -normal;
    }
    let lit = 0.35 + 0.65 * max(dot(normal, TO_SUN), 0.0);
    return vec4<f32>(texel.rgb * lit, 1.0);
}
