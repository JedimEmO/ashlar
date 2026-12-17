// Hair: an anisotropic highlight across the strands, darker roots, cut-out cards.
//
// The highlight comes from Bevy's anisotropic specular, so it follows every light,
// its shadow and the environment map. The strand runs along the V axis of the card.

import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings::{globals, view},
    pbr_types,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

struct HairUniform {
    // x = anisotropy (0..1), y = strand jitter (0..1), z = root darkening (0..1), w = back-light (0..1)
    params: vec4<f32>,
    // rgb = linear hair pigment, w = 1 for soft hashed edges, 0 for a hard cutoff, 2 for
    // the soft edges of cards made elsewhere
    tint: vec4<f32>,
    // xyz = the light that has gone round the room the person stands in, as the walls
    // round them receive it, in linear cd/m²: on the diffuse albedo, under the same
    // occlusion. Zero adds nothing. w = unused.
    indoor: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> hair: HairUniform;

fn hash22(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    p3 = p3 + dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

// Hashed alpha testing (Wyman and McGuire 2017). Keep in step with `hair_prepass.wesl`,
// which has to cut out the same texels.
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
// lies wholly in a wide one, and is drawn as specks. Keep in step with `hair_prepass.wesl`.
fn cut_softly(alpha: f32, cutoff: f32) -> f32 {
    return smoothstep(0.6 * cutoff, 1.4 * cutoff, alpha);
}

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var in = vertex_output;
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);

    // Cards made elsewhere lie anywhere in an atlas, so nothing is read from where `v`
    // stands: the map's alpha thins them, and their roots are as dark as the map has
    // them. They carry the normals of the mass of hair they make up, and those hold
    // whichever way a card faces.
    let elsewhere = hair.tint.w > 1.5;
    var pbr_input = pbr_input_from_standard_material(in, is_front || elsewhere);

    // Opaque hair shells never set a mask and are left whole.
    let masked = (pbr_input.material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_RESERVED_BITS)
        == pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_MASK;
    // The hash measures how fast the coordinate changes across the pixel. A browser
    // takes such a derivative only outside a branch, so it is taken here for every
    // fragment and used by the masked ones.
    let hashed = hashed_threshold(vertex_output.uv, globals.frame_count);
    if masked {
        let soft = hair.tint.w > 0.5;
        let threshold = select(pbr_input.material.alpha_cutoff, hashed, soft);
        let whole = pbr_input.material.base_color.a;
        let alpha = select(
            whole * select(1.0, tip_fade(vertex_output.uv.y), soft),
            cut_softly(whole, pbr_input.material.alpha_cutoff),
            elsewhere,
        );
        if alpha < threshold {
            discard;
        }
        pbr_input.material.base_color.a = 1.0;
    }

    let n = normalize(pbr_input.N);
    let across_raw = in.world_tangent.xyz - n * dot(in.world_tangent.xyz, n);
    let across = normalize(select(vec3<f32>(1.0, 0.0, 0.0), across_raw, dot(across_raw, across_raw) > 1e-6));
    let along_raw = cross(n, across) * in.world_tangent.w;
    let along = normalize(select(vec3<f32>(0.0, -1.0, 0.0), along_raw, dot(along_raw, along_raw) > 1e-6));

    // Each strand sits at a slightly different angle, which breaks the highlight
    // into glints instead of one plastic band.
    let u = in.uv.x;
    let jitter = (sin(u * 310.0) * 0.5 + sin(u * 733.0 + 1.7) * 0.3 + sin(u * 127.0 + in.uv.y * 3.1) * 0.2)
        * hair.params.y;
    let tilted_n = normalize(n + along * jitter * 0.35);
    pbr_input.N = tilted_n;
    pbr_input.anisotropy_strength = hair.params.x;
    let aniso_t_raw = across - tilted_n * dot(across, tilted_n);
    pbr_input.anisotropy_T = normalize(select(vec3<f32>(1.0, 0.0, 0.0), aniso_t_raw, dot(aniso_t_raw, aniso_t_raw) > 1e-6));
    let aniso_b_raw = cross(tilted_n, pbr_input.anisotropy_T);
    pbr_input.anisotropy_B = normalize(select(vec3<f32>(0.0, 1.0, 0.0), aniso_b_raw, dot(aniso_b_raw, aniso_b_raw) > 1e-6));

    // Hair shadows itself towards the scalp.
    let root = select(mix(1.0 - hair.params.z, 1.0, smoothstep(0.0, 0.6, in.uv.y)), 1.0, elsewhere);
    pbr_input.diffuse_occlusion = pbr_input.diffuse_occlusion * root;
    pbr_input.specular_occlusion = pbr_input.specular_occlusion * root;

    var lit = apply_pbr_lighting(pbr_input);
    lit = vec4<f32>(
        lit.rgb + max(hair.indoor.xyz, vec3<f32>(0.0)) * pbr_input.material.base_color.rgb
            * (1.0 - pbr_input.material.metallic) * pbr_input.diffuse_occlusion * view.exposure,
        lit.a,
    );

    // Light from behind passes through the thin outer strands. Its strength follows
    // the light on the surface, recovered from the lit colour.
    let pigment = max(hair.tint.rgb, vec3<f32>(0.01));
    let albedo = max(pbr_input.material.base_color.rgb, vec3<f32>(0.01));
    let ndv = clamp(dot(n, pbr_input.V), 0.0, 1.0);
    let edge = pow(1.0 - ndv, 3.0) * hair.params.w;
    let through = min(lit.rgb / albedo, vec3<f32>(4.0)) * sqrt(pigment) * edge * 0.12;
    lit = vec4<f32>(lit.rgb + through, lit.a);

    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr_input, lit);
    return out;
}
