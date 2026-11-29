// A painted sky: a gradient by height with a few soft clouds laid over it.

import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings::view,
    pbr_functions::main_pass_post_lighting_processing,
    pbr_types::pbr_input_new,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> zenith: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<uniform> horizon: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var<uniform> cloud: vec4<f32>;

fn hash(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(123.34, 456.21));
    let r = q + dot(q, q + 45.32);
    return fract(r.x * r.y);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash(i), hash(i + vec2<f32>(1.0, 0.0)), u.x),
        mix(hash(i + vec2<f32>(0.0, 1.0)), hash(i + vec2<f32>(1.0, 1.0)), u.x),
        u.y,
    );
}

fn fbm(p: vec2<f32>) -> f32 {
    var sum = 0.0;
    var amplitude = 0.5;
    var q = p;
    for (var i = 0; i < 4; i = i + 1) {
        sum += amplitude * value_noise(q);
        q = q * 2.03 + 7.1;
        amplitude *= 0.5;
    }
    return sum;
}

@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    let dir = normalize(in.world_position.xyz - view.world_position.xyz);
    let up = max(dir.y, 0.0);
    var colour = mix(horizon.rgb, zenith.rgb, pow(up, 0.55));
    // Clouds on a plane overhead, stretched along the wind and thinning to the horizon.
    let plane = dir.xz / max(dir.y, 0.06) * vec2<f32>(0.55, 1.1);
    let n = fbm(plane + vec2<f32>(3.0, 1.0));
    let cover = smoothstep(1.0 - cloud.w, 1.0 - cloud.w + 0.22, n) * smoothstep(0.03, 0.2, up);
    // Shade the clouds' undersides a little toward the horizon colour.
    let underside = mix(horizon.rgb * 0.85, cloud.rgb, smoothstep(0.45, 0.8, n));
    colour = mix(colour, underside, cover);
    var post = pbr_input_new();
    post.frag_coord = in.position;
    post.world_position = in.world_position;
    post.material.flags = 0u;
    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(post, vec4<f32>(colour, 1.0));
    return out;
}
