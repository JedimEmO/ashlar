// Skin: single-pass PBR lighting + pre-integrated subsurface wrap scatter + pore micro-relief.
//
// Calls Bevy's `apply_pbr_lighting` exactly ONCE per fragment (instead of three times),
// then adds physically-weighted per-channel subsurface wrap scatter across the normal-map
// terminator so red light penetrates deeper than green/blue while preserving crisp specular
// pores and full shadow/environment/exposure integration.

import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings::{view, lights},
    shadows,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

struct SkinUniform {
    // x = melanin (0..1), y = scatter (0..1), z = vellus sheen (0..1), w = pore relief (0..1)
    params: vec4<f32>,
    // xyz = room bounce (`AshlarInteriorLight`), linear cd/m², w = unused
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

    // Full roughness under hair marks scalp: kill oil coat and most specular.
    let under_hair = smoothstep(0.86, 0.98, pbr_input.material.perceptual_roughness);
    pbr_input.material.clearcoat = pbr_input.material.clearcoat * (1.0 - under_hair);
    pbr_input.material.reflectance = pbr_input.material.reflectance * (1.0 - 0.7 * under_hair);

    // Baked roughness runs smoother than skin under a softbox, so it is lifted here.
    pbr_input.material.perceptual_roughness =
        clamp(pbr_input.material.perceptual_roughness * 0.75 + 0.18, 0.3, 0.95);

    // Close-up pore relief only breaks up specular and fades out before aliasing.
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

    // Single PBR pass using detailed specular normal.
    pbr_input.N = n_spec;
    pbr_input.clearcoat_N = n_spec;
    let full = apply_pbr_lighting(pbr_input);

    // Pre-integrated per-channel subsurface wrap scatter using the smooth geometric normal.
    // Red scatters furthest across the shadow terminator, green moderately, blue least.
    let n_soft = normalize(mix(pbr_input.N, pbr_input.world_normal, 0.85));
    let reach = scatter * (1.0 - 0.45 * melanin) * (1.0 - under_hair);
    let albedo = pbr_input.material.base_color.rgb;
    var sss_scatter = vec3<f32>(0.0);
    if lights.n_directional_lights > 0u && reach > 0.001 {
        let key = lights.directional_lights[0];
        let l_dir = normalize(key.direction_to_light);
        let view_z = dot(vec4<f32>(
            view.view_from_world[0].z,
            view.view_from_world[1].z,
            view.view_from_world[2].z,
            view.view_from_world[3].z,
        ), in.world_position);
        let key_shadow = shadows::fetch_directional_shadow(0u, in.world_position, n_soft, view_z, in.position.xy);
        let ndotl_sharp = max(dot(n_spec, l_dir), 0.0);
        let ndotl_soft = dot(n_soft, l_dir);
        let wrap = vec3<f32>(0.42, 0.19, 0.07) * reach;
        let wrapped = clamp((vec3<f32>(ndotl_soft) + wrap) / (vec3<f32>(1.0) + wrap), vec3<f32>(0.0), vec3<f32>(1.0));
        // Soften sharp micro-normal shadows and add warm red-shifted terminator bleed.
        let sss_delta = max(wrapped - vec3<f32>(ndotl_sharp), vec3<f32>(0.0));
        let shadow_gate = mix(0.18, 1.0, key_shadow);
        sss_scatter = key.color.rgb * albedo * sss_delta * shadow_gate
            * pbr_input.diffuse_occlusion * (view.exposure * 0.28 / 3.14159265);
    }

    let indoor_bounce = max(skin.indoor.xyz, vec3<f32>(0.0)) * albedo
        * (1.0 - pbr_input.material.metallic) * pbr_input.diffuse_occlusion * view.exposure;
    var color = full.rgb + sss_scatter + indoor_bounce;

    // Vellus hair catches light at grazing angles, driven by recovered surface irradiance.
    let safe_albedo = max(albedo, vec3<f32>(0.02));
    let irradiance = min((full.rgb + indoor_bounce) / safe_albedo, vec3<f32>(6.0));
    let ndv = clamp(dot(n_soft, pbr_input.V), 0.0, 1.0);
    let fuzz = pow(1.0 - ndv, 4.0) * sheen * (1.0 - under_hair) * 0.05;
    color = color + irradiance * vec3<f32>(1.0, 0.95, 0.9) * fuzz;

    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr_input, vec4<f32>(color, full.a));
    return out;
}
