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

struct HairParams {
    // x = anisotropy (0..1), y = strand jitter (0..1), z = root darkening (0..1), w = back-light (0..1)
    params: vec4<f32>,
}

struct HairTint {
    // rgb = linear hair pigment, w = 1 for soft hashed edges, 0 for a hard cutoff
    tint: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> hair_params: HairParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> hair_tint: HairTint;

// The light that has gone round the room the person stands in (`PeopleIndoorLight`), as
// the walls round them receive it: on the diffuse albedo, under the same occlusion.
// Zero, the default, adds nothing.
@group(constants::MATERIAL_BIND_GROUP) @binding(110) var<uniform> indoor_light: vec4<f32>;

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
    let lo = exp2(floor(log2(scale)));
    let hi = exp2(ceil(log2(scale)));
    let a = hash22(floor(lo * coord));
    let b = hash22(floor(hi * coord));
    let blend = fract(log2(scale));
    let x = mix(a, b, blend);
    let m = min(blend, 1.0 - blend);
    let low = x * x / (2.0 * m * (1.0 - m));
    let mid = (x - 0.5 * m) / (1.0 - m);
    let high = 1.0 - (1.0 - x) * (1.0 - x) / (2.0 * m * (1.0 - m));
    let t = select(select(high, mid, x < 1.0 - m), low, x < m);
    // Each frame shifts the threshold by the golden ratio, so over a few frames a
    // texel is kept in proportion to its alpha and the resolve reads as translucent.
    let shifted = fract(t + f32(frame % 64u) * 0.61803399);
    return clamp(shifted, 0.02, 1.0);
}

// A card thins out towards its tip, so a lock ends in wisps and not in a cut edge.
fn tip_fade(v: f32) -> f32 {
    return 1.0 - 0.9 * smoothstep(0.45, 1.0, v);
}

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var in = vertex_output;
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    // Opaque hair shells never set a mask and are left whole.
    let masked = (pbr_input.material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_RESERVED_BITS)
        == pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_MASK;
    // The hash measures how fast the coordinate changes across the pixel. A browser
    // takes such a derivative only outside a branch, so it is taken here for every
    // fragment and used by the masked ones.
    let hashed = hashed_threshold(vertex_output.uv, globals.frame_count);
    if masked {
        let soft = hair_tint.tint.w > 0.5;
        let threshold = select(pbr_input.material.alpha_cutoff, hashed, soft);
        let alpha = pbr_input.material.base_color.a * select(1.0, tip_fade(vertex_output.uv.y), soft);
        if alpha < threshold {
            discard;
        }
        pbr_input.material.base_color.a = 1.0;
    }

    let n = normalize(pbr_input.N);
    let across = normalize(in.world_tangent.xyz - n * dot(in.world_tangent.xyz, n));
    let along_raw = cross(n, across) * in.world_tangent.w;
    let along = normalize(select(vec3<f32>(0.0, -1.0, 0.0), along_raw, dot(along_raw, along_raw) > 1e-6));

    // Each strand sits at a slightly different angle, which breaks the highlight
    // into glints instead of one plastic band.
    let u = in.uv.x;
    let jitter = (sin(u * 310.0) * 0.5 + sin(u * 733.0 + 1.7) * 0.3 + sin(u * 127.0 + in.uv.y * 3.1) * 0.2)
        * hair_params.params.y;
    let tilted_n = normalize(n + along * jitter * 0.35);
    pbr_input.N = tilted_n;
    pbr_input.anisotropy_strength = hair_params.params.x;
    pbr_input.anisotropy_T = normalize(across - tilted_n * dot(across, tilted_n));
    pbr_input.anisotropy_B = normalize(cross(tilted_n, pbr_input.anisotropy_T));

    // Hair shadows itself towards the scalp.
    let root = mix(1.0 - hair_params.params.z, 1.0, smoothstep(0.0, 0.6, in.uv.y));
    pbr_input.diffuse_occlusion = pbr_input.diffuse_occlusion * root;
    pbr_input.specular_occlusion = pbr_input.specular_occlusion * root;

    var lit = apply_pbr_lighting(pbr_input);
    lit = vec4<f32>(lit.rgb + max(indoor_light.xyz, vec3<f32>(0.0)) * pbr_input.material.base_color.rgb
        * (1.0 - pbr_input.material.metallic) * pbr_input.diffuse_occlusion * view.exposure, lit.a);

    // Light from behind passes through the thin outer strands. Its strength follows
    // the light on the surface, recovered from the lit colour.
    let pigment = max(hair_tint.tint.rgb, vec3<f32>(0.01));
    let albedo = max(pbr_input.material.base_color.rgb, vec3<f32>(0.01));
    let ndv = clamp(dot(n, pbr_input.V), 0.0, 1.0);
    let edge = pow(1.0 - ndv, 3.0) * hair_params.params.w;
    let through = min(lit.rgb / albedo, vec3<f32>(4.0)) * sqrt(pigment) * edge * 0.12;
    lit = vec4<f32>(lit.rgb + through, lit.a);

    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr_input, lit);
    return out;
}
