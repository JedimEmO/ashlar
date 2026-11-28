// Eye: corneal refraction parallax, socket shadowing, and NaN-safe outdoor + indoor catchlights.

import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings::{view, lights},
    shadows,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

struct EyeUniform {
    // x = refraction_depth (UV parallax scale), y = iris_radius_uv, zw = unused
    params: vec4<f32>,
    // xyz = room bounce (`AshlarInteriorLight`), linear cd/m², w = unused
    indoor: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> eye: EyeUniform;

fn safe_normalize(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let l2 = dot(v, v);
    return select(fallback, v * inverseSqrt(max(l2, 1e-12)), l2 > 1e-10);
}

fn softbox_catchlight(
    n: vec3<f32>,
    v: vec3<f32>,
    light_dir: vec3<f32>,
    light_color: vec3<f32>,
    half_size: vec2<f32>,
) -> vec3<f32> {
    let to_light = safe_normalize(light_dir + 0.7 * v, v);
    let mirror = reflect(-v, n);
    let facing = dot(mirror, to_light);
    if facing <= 1e-4 {
        return vec3<f32>(0.0);
    }
    // Avoid collinear cross product when `to_light` points straight up/down.
    let up_ref = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(to_light.y) > 0.99);
    let right = safe_normalize(cross(up_ref, to_light), vec3<f32>(1.0, 0.0, 0.0));
    let up = cross(to_light, right);
    let offset = abs(vec2<f32>(dot(mirror, right), dot(mirror, up)) / facing);
    let inside = smoothstep(half_size * 1.25, half_size * 0.8, offset);
    let solid_angle = max(4.0 * half_size.x * half_size.y, 1e-4);
    let fresnel = 0.025 + 0.975 * pow(1.0 - saturate(dot(n, v)), 5.0);
    return light_color * (inside.x * inside.y * fresnel / solid_angle);
}

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var in = vertex_output;
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);

    // Corneal refraction parallax: optically recesses the iris behind the wet cornea dome (IOR 1.336).
    let duv = in.uv - vec2<f32>(0.5, 0.5);
    let r = length(duv);
    let iris_r = max(eye.params.y, 0.05);
    let mask = smoothstep(iris_r, iris_r * 0.72, r);
    let n = safe_normalize(in.world_normal, vec3<f32>(0.0, 0.0, 1.0));
    let t = safe_normalize(in.world_tangent.xyz, vec3<f32>(1.0, 0.0, 0.0));
    let b = safe_normalize(cross(n, t) * in.world_tangent.w, vec3<f32>(0.0, 1.0, 0.0));
    let v = safe_normalize(view.world_position.xyz - in.world_position.xyz, vec3<f32>(0.0, 0.0, 1.0));
    let refr = refract(-v, n, 1.0 / 1.336);
    let depth = eye.params.x * mask;
    in.uv = in.uv + vec2<f32>(dot(refr, t), dot(refr, b)) * depth;

    var pbr_input = pbr_input_from_standard_material(in, is_front);
    pbr_input.clearcoat_N = pbr_input.N;

    // Socket & upper-lid occlusion so the sclera sits naturally inside the orbit.
    let socket = smoothstep(iris_r * 1.1, iris_r * 3.6, r);
    let under_lid = smoothstep(0.02, -0.14, duv.y);
    let lid_shade = 0.84 * (1.0 - 0.45 * socket) * (1.0 - 0.4 * under_lid);
    pbr_input.diffuse_occlusion = pbr_input.diffuse_occlusion * lid_shade;

    var key_light = 1.0;
    if lights.n_directional_lights > 0u {
        let view_z = dot(vec4<f32>(
            view.view_from_world[0].z,
            view.view_from_world[1].z,
            view.view_from_world[2].z,
            view.view_from_world[3].z,
        ), in.world_position);
        key_light = shadows::fetch_directional_shadow(0u, in.world_position, n, view_z, in.position.xy);
    }
    let open_sky = mix(0.2, 1.0, key_light);
    let room_reflection = 0.08;
    pbr_input.specular_occlusion = pbr_input.specular_occlusion * mix(1.0, lid_shade, 0.5) * open_sky * room_reflection;

    var lit = apply_pbr_lighting(pbr_input);
    let bounce = max(eye.indoor.xyz, vec3<f32>(0.0));
    lit = vec4<f32>(
        lit.rgb + bounce * pbr_input.material.base_color.rgb
            * (1.0 - pbr_input.material.metallic) * pbr_input.diffuse_occlusion * view.exposure,
        lit.a,
    );

    // Primary catchlight from directional key light (outdoors / studio).
    if lights.n_directional_lights > 0u {
        let key = lights.directional_lights[0];
        let key_dir = safe_normalize(key.direction_to_light, vec3<f32>(0.0, 1.0, 0.0));
        let panel = softbox_catchlight(n, v, key_dir, key.color.rgb, vec2<f32>(0.08, 0.10));
        lit = vec4<f32>(lit.rgb + panel * (lid_shade * key_light * view.exposure), lit.a);
    }

    // Secondary indoor softbox catchlight driven by interior bounce when indoors or in key shadow.
    let indoor_lum = dot(bounce, vec3<f32>(0.2126, 0.7152, 0.0722));
    if indoor_lum > 0.01 {
        let ceiling_dir = normalize(vec3<f32>(0.25, 0.85, 0.45));
        let indoor_panel = softbox_catchlight(n, v, ceiling_dir, bounce * 18.0, vec2<f32>(0.11, 0.11));
        lit = vec4<f32>(lit.rgb + indoor_panel * (lid_shade * view.exposure), lit.a);
    }

    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr_input, lit);
    return out;
}
