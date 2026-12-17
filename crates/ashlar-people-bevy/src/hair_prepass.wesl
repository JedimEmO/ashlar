// Depth, normal and motion prepass for hair. It cuts the cards out exactly as
// `hair_kajiya.wesl` does, and leaves opaque hair shells whole as it does, so the
// main pass finds the depth it expects.

import bevy_render::globals::Globals;
import bevy_pbr::{
    prepass::io::{VertexOutput, FragmentOutput},
    render::{pbr_bindings, pbr_prepass_functions, pbr_types, mesh_view_bindings::view},
};

@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

// `hair_kajiya.wesl`'s uniform; the prepass reads only `tint.w`: a hard cutoff at 0, soft
// edges at 1, and at 2 the soft edges of cards made elsewhere, which are not thinned by
// where `v` stands and keep their normals whichever way they face.
struct HairUniform {
    params: vec4<f32>,
    tint: vec4<f32>,
    indoor: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> hair: HairUniform;

// The prepass binds the globals here; the main pass has them in `mesh_view_bindings`.
@group(0) @binding(1) var<uniform> globals: Globals;

fn hash22(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    p3 = p3 + dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

// Hashed alpha testing (Wyman and McGuire 2017). The threshold is a hash of the
// surface position at about one cell per pixel, so it follows the surface, and
// temporal anti-aliasing resolves it into a soft edge.
// Keep in step with the copy in `hair_kajiya.wesl`.
fn hashed_threshold(uv: vec2<f32>, frame: u32) -> f32 {
    let coord = uv * 4096.0;
    let rate = max(length(dpdx(coord)), length(dpdy(coord)));
    let scale = 1.0 / max(1.5 * rate, 1e-6);
    let log_scale = log2(scale);
    let lo = exp2(floor(log_scale));
    let hi = exp2(ceil(log_scale));
    let a = hash22(floor(lo * coord));
    let b = hash22(floor(hi * coord));
    let blend = fract(log_scale);
    let x = mix(a, b, blend);
    let m = min(blend, 1.0 - blend);
    let denom = max(2.0 * m * (1.0 - m), 1e-6);
    let one_minus_m = max(1.0 - m, 1e-6);
    let low = x * x / denom;
    let mid = (x - 0.5 * m) / one_minus_m;
    let high = 1.0 - (1.0 - x) * (1.0 - x) / denom;
    let t = select(select(select(high, mid, x < 1.0 - m), low, x < m), x, m < 1e-5);
    // Each frame shifts the threshold by the golden ratio, so over a few frames a
    // texel is kept in proportion to its alpha and the resolve reads as translucent.
    let shifted = fract(t + f32(frame % 64u) * 0.61803399);
    return clamp(shifted, 0.02, 1.0);
}

// A card thins out towards its tip, so a lock ends in wisps and not in a cut edge.
fn tip_fade(v: f32) -> f32 {
    return 1.0 - 0.9 * smoothstep(0.45, 1.0, v);
}

// Cards made elsewhere were drawn to be cut at their own cutoff, so that is where their
// edge lies. It is softened about the cutoff, and what lies well inside it stays whole:
// taken as it stands, the alpha of a baked lock is seldom 1, and the scalp would show
// through the middle of every card. The band is narrow: a strand a pixel or two across
// lies wholly in a wide one, and is drawn as specks. Keep in step with `hair_kajiya.wesl`.
fn cut_softly(alpha: f32, cutoff: f32) -> f32 {
    return smoothstep(0.6 * cutoff, 1.4 * cutoff, alpha);
}

fn cut_out(in: VertexOutput) {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);

@if(VERTEX_UVS) {
    let material = pbr_bindings::material;
    let masked = (material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_RESERVED_BITS)
        == pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_MASK;
    // The sample and the hash take derivatives, which a browser allows only outside a
    // branch, so both are taken for every fragment and used by the masked ones.
    let uv = (material.uv_transform * vec3<f32>(in.uv, 1.0)).xy;
    let sampled_a = textureSampleBias(
        pbr_bindings::base_color_texture,
        pbr_bindings::base_color_sampler,
        uv,
        view.mip_bias,
    ).a;
    let hashed = hashed_threshold(in.uv, globals.frame_count);
    if masked {
        let whole = material.base_color.a * sampled_a;
        let soft = hair.tint.w > 0.5;
        let threshold = select(material.alpha_cutoff, hashed, soft);
        let alpha = select(
            whole * select(1.0, tip_fade(in.uv.y), soft),
            cut_softly(whole, material.alpha_cutoff),
            hair.tint.w > 1.5,
        );
        if alpha < threshold {
            discard;
        }
    }
}
}

@if(PREPASS_FRAGMENT)
@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    cut_out(in);

    var out: FragmentOutput;

@if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    out.frag_depth = in.unclipped_depth;

@if(NORMAL_PREPASS)
    out.normal = vec4<f32>(normalize(select(-in.world_normal, in.world_normal, is_front || hair.tint.w > 1.5)) * 0.5 + vec3<f32>(0.5), 1.0);

@if(MOTION_VECTOR_PREPASS)
    out.motion_vector = pbr_prepass_functions::calculate_motion_vector(in.world_position, in.previous_world_position);

    return out;
}
@else
@fragment
fn fragment(in: VertexOutput) {
    cut_out(in);
}
