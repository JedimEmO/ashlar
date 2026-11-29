// The prepass and shadow pass of the painted look: cut a masked surface out
// by the same alpha the main pass cuts by, so hair cards cast and occlude
// only where they are drawn. Bevy runs it only for a material whose alpha
// may discard, or for a camera with a normal or motion vector prepass.

import bevy_pbr::prepass::io::VertexOutput;

@if(PREPASS_FRAGMENT)
import bevy_pbr::prepass::io::FragmentOutput;
@if(MOTION_VECTOR_PREPASS)
import bevy_pbr::render::pbr_prepass_functions::calculate_motion_vector;
@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

// The same values as in painterly.wesl.
struct Painterly {
    base_color: vec4<f32>,
    style: vec4<f32>,
    uv_matrix: vec4<f32>,
    offset: vec4<f32>,
    paint: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> painterly: Painterly;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var base_color_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var base_color_sampler: sampler;

fn cut(in: VertexOutput) {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    var alpha = painterly.base_color.a;
@if(VERTEX_UVS_A) {
    let m = painterly.uv_matrix;
    let uv = vec2<f32>(m.x * in.uv.x + m.z * in.uv.y, m.y * in.uv.x + m.w * in.uv.y)
        + painterly.offset.xy;
    alpha *= textureSample(base_color_texture, base_color_sampler, uv).a;
    if abs(painterly.paint.y - 1.0) < 0.5 {
        alpha *= 1.0 - 0.9 * smoothstep(0.45, 1.0, in.uv.y);
    }
}
    if painterly.offset.z > 0.0 && alpha < painterly.offset.z {
        discard;
    }
}

@if(PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    cut(in);
    var out: FragmentOutput;
@if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    out.frag_depth = in.unclipped_depth;
@if(NORMAL_PREPASS) {
    var n = normalize(in.world_normal);
    if !is_front {
        n = -n;
    }
    // Alpha is 1 on most surfaces and 0 on skin. ashlar's paint reads only 2/3 as a
    // face (`ashlar_bevy::paint::FACE_MARK`), so 0 is the game's own and the skin
    // here is painted like the rest.
    out.normal = vec4<f32>(n * 0.5 + vec3<f32>(0.5), painterly.paint.w);
}
@if(MOTION_VECTOR_PREPASS)
    out.motion_vector = calculate_motion_vector(in.world_position, in.previous_world_position);
    return out;
}
@else
@fragment
fn fragment(in: VertexOutput) {
    cut(in);
}
