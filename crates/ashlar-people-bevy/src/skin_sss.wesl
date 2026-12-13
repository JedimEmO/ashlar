// Skin: soft, per-channel diffuse over a sharp two-lobe specular.
//
// All light comes through Bevy's `apply_pbr_lighting`, so every light type,
// shadow, the environment map and the camera exposure apply to skin the way
// they apply to everything else in the scene.

import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings::view,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

struct SkinUniform {
    // x = melanin (0..1), y = scatter (0..1), z = vellus sheen (0..1), w = pore relief (0..1)
    params: vec4<f32>,
    // xyz = the light that has gone round the room the person stands in, as the walls
    // round them receive it, in linear cd/m²: on the diffuse albedo, under the same
    // occlusion. Zero adds nothing. w = unused.
    indoor: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> skin: SkinUniform;

fn hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    p3 = p3 + dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn pore_height(uv: vec2<f32>) -> f32 {
    return value_noise(uv * 900.0) * 0.6 + value_noise(uv * 2100.0) * 0.4;
}

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var in = vertex_output;
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);

    var pbr_input = pbr_input_from_standard_material(in, is_front);

    let melanin = clamp(skin.params.x, 0.0, 1.0);
    let scatter = clamp(skin.params.y, 0.0, 1.0);
    let sheen = skin.params.z;
    let pore_relief = skin.params.w;

    // The bake writes full roughness for scalp under hair. That skin is matte: no oil
    // coat and little specular, so it reads as depth between locks and not as a
    // shiny patch.
    let under_hair = smoothstep(0.86, 0.98, pbr_input.material.perceptual_roughness);
    pbr_input.material.clearcoat = pbr_input.material.clearcoat * (1.0 - under_hair);
    pbr_input.material.reflectance = pbr_input.material.reflectance * (1.0 - 0.7 * under_hair);

    // Baked roughness runs smoother than skin under a softbox, so it is lifted here.
    pbr_input.material.perceptual_roughness =
        clamp(pbr_input.material.perceptual_roughness * 0.75 + 0.18, 0.3, 0.95);

    // Pores only break up the specular. They fade out before they would alias.
    let uv_rate = length(fwidth(in.uv));
    let detail_fade = clamp(1.0 - uv_rate * 900.0, 0.0, 1.0) * pore_relief;
    var n_spec = pbr_input.N;
    if detail_fade > 0.01 {
        let eps = 1.0 / 2100.0;
        let h0 = pore_height(in.uv);
        let hx = pore_height(in.uv + vec2<f32>(eps, 0.0)) - h0;
        let hy = pore_height(in.uv + vec2<f32>(0.0, eps)) - h0;
        let t_raw = in.world_tangent.xyz;
        let t = normalize(select(vec3<f32>(1.0, 0.0, 0.0), t_raw, dot(t_raw, t_raw) > 1e-6));
        let b_raw = cross(pbr_input.N, t) * in.world_tangent.w;
        let b = normalize(select(vec3<f32>(0.0, 1.0, 0.0), b_raw, dot(b_raw, b_raw) > 1e-6));
        n_spec = normalize(pbr_input.N - (t * hx + b * hy) * (0.4 * detail_fade));
        pbr_input.material.perceptual_roughness = clamp(
            pbr_input.material.perceptual_roughness + (h0 - 0.5) * 0.10 * detail_fade,
            0.2,
            0.95,
        );
    }

    // The geometric normal varies across the pixel at grazing angles.
    // Fold that unresolved variance into the width of the specular lobe.
    let dx = dpdx(pbr_input.world_normal);
    let dy = dpdy(pbr_input.world_normal);
    let variance = min(0.035, 0.12 * (dot(dx, dx) + dot(dy, dy)));
    let rough = pbr_input.material.perceptual_roughness;
    pbr_input.material.perceptual_roughness =
        min(1.0, sqrt(sqrt(rough * rough * rough * rough + variance)));

    // Specular and everything else, from the detailed normal.
    var full_input = pbr_input;
    full_input.N = n_spec;
    full_input.clearcoat_N = n_spec;
    let full = apply_pbr_lighting(full_input);

    // Only resolve colour-dependent diffusion while the face is
    // large enough to show it. Use world-space derivatives because
    // the face, ear and body do not share a texel density.
    let mm = 1000.0 * max(length(dpdx(in.world_position.xyz)), length(dpdy(in.world_position.xyz)));
    let near_weight = 1.0 - smoothstep(1.4, 3.6, mm);
    let reach = scatter * (1.0 - 0.45 * melanin) * near_weight;
    var color = full.rgb;
    var irradiance_sample = full.rgb;
    if reach > 0.001 {
        var diffuse_input = pbr_input;
        diffuse_input.material.reflectance = vec3<f32>(0.0);
        diffuse_input.material.clearcoat = 0.0;
        diffuse_input.N = n_spec;
        let sharp = apply_pbr_lighting(diffuse_input).rgb;
        diffuse_input.N = normalize(mix(pbr_input.N, pbr_input.world_normal, 0.85));
        let soft = apply_pbr_lighting(diffuse_input).rgb;
        color = color + (soft - sharp) * vec3<f32>(0.95, 0.62, 0.32) * reach;
        irradiance_sample = mix(full.rgb, soft, near_weight);
    }
    color = color + max(skin.indoor.xyz, vec3<f32>(0.0)) * pbr_input.material.base_color.rgb
        * (1.0 - pbr_input.material.metallic) * pbr_input.diffuse_occlusion * view.exposure;

    // Vellus hair catches light at grazing angles. Its brightness follows the light
    // that reaches the skin, recovered from the diffuse result.
    let albedo = max(pbr_input.material.base_color.rgb, vec3<f32>(0.02));
    let irradiance = min(irradiance_sample / albedo, vec3<f32>(4.0));
    let ndv = clamp(dot(pbr_input.N, pbr_input.V), 0.0, 1.0);
    let fuzz = pow(1.0 - ndv, 4.0) * sheen * 0.05;
    color = color + irradiance * vec3<f32>(1.0, 0.95, 0.9) * fuzz;

    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr_input, vec4<f32>(color, full.a));
    return out;
}
