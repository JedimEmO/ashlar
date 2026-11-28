// Eye: corneal refraction parallax, the lids' shade on the eyeball, and a softbox
// catchlight for the key light, over Bevy's PBR lighting.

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
    // xyz = the light that has gone round the room the person stands in, as the walls
    // round them receive it, in linear cd/m²: on the diffuse albedo, under the same
    // occlusion. Zero adds nothing. w = unused.
    indoor: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> eye: EyeUniform;

fn safe_normalize(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let l2 = dot(v, v);
    return select(fallback, v * inverseSqrt(max(l2, 1e-12)), l2 > 1e-10);
}

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var in = vertex_output;
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);

    // Corneal refraction parallax: optically recesses the iris behind the wet cornea dome
    // (IOR 1.336) with zero non-uniform texture sampling.
    let duv = in.uv - vec2<f32>(0.5, 0.5);
    let r = length(duv);
    let iris_r = eye.params.y;
    let mask = smoothstep(iris_r, iris_r * 0.72, r);
    let n = safe_normalize(in.world_normal, vec3<f32>(0.0, 0.0, 1.0));
    let t = safe_normalize(in.world_tangent.xyz, vec3<f32>(1.0, 0.0, 0.0));
    let b = safe_normalize(cross(n, t) * in.world_tangent.w, vec3<f32>(0.0, 1.0, 0.0));
    let v = safe_normalize(view.world_position.xyz - in.world_position.xyz, vec3<f32>(0.0, 0.0, 1.0));
    let refr = refract(-v, n, 1.0 / 1.336);
    let depth = eye.params.x * mask;
    in.uv = in.uv + vec2<f32>(dot(refr, t), dot(refr, b)) * depth;

    var pbr_input = pbr_input_from_standard_material(in, is_front);
    // The wet coat lies on the eyeball. The coat's normal as the material gives it turns away
    // from the camera over the eye, and a coat seen edge on mirrors nearly all the light and
    // lets almost none through to the iris and the white under it.
    pbr_input.clearcoat_N = pbr_input.N;

    // The lids and lashes shade the eyeball: most at the corners and under the upper lid.
    // Without this the white of the eye stays bright when the face around it is in shadow.
    let socket = smoothstep(iris_r * 1.1, iris_r * 3.6, r);
    let under_lid = smoothstep(0.02, -0.14, duv.y);
    // The whole eye sits back in its socket behind the lashes, so even its centre
    // gets less light than the cheek. Fully lit, the white outshines the face.
    let lid_shade = 0.84 * (1.0 - 0.45 * socket) * (1.0 - 0.4 * under_lid);
    pbr_input.diffuse_occlusion = pbr_input.diffuse_occlusion * lid_shade;
    // Whatever shadows the eye from the key light (a hat brim, a hood, a fringe) also
    // stands between it and much of the sky. Without this an eye in shadow mirrors
    // the whole room and turns into a blank grey disc.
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
    // The studio's light panels, and outdoors the open sky, are far brighter than an iris
    // in the shade of its socket. Mirrored at full strength they wash the whole eye out to
    // a pale disc with no iris in it, so the room's reflection is held well under the
    // catchlight drawn below. With the coat on the eyeball, three tenths and the 0.08 held
    // here look alike outdoors; the lower holds the studio's panels down.
    let room_reflection = 0.08;
    pbr_input.specular_occlusion = pbr_input.specular_occlusion * mix(1.0, lid_shade, 0.5) * open_sky * room_reflection;
    var lit = apply_pbr_lighting(pbr_input);
    lit = vec4<f32>(lit.rgb + max(eye.indoor.xyz, vec3<f32>(0.0)) * pbr_input.material.base_color.rgb
        * (1.0 - pbr_input.material.metallic) * pbr_input.diffuse_occlusion * view.exposure, lit.a);

    // Catchlight. A directional light has no size, so its mirror image on the cornea
    // is smaller than a pixel. Draw it as the softbox it stands for: a soft-edged
    // panel about ten degrees across, carrying the light's whole illuminance.
    if lights.n_directional_lights > 0u {
        let key = lights.directional_lights[0];
        // An eye light: the panel is pulled part of the way towards the camera, as a
        // photographer would place one, so the reflection sits on the iris and not
        // under the upper lid.
        let to_light = safe_normalize(
            safe_normalize(key.direction_to_light, vec3<f32>(0.0, 1.0, 0.0)) + 0.7 * v,
            v,
        );

        let mirror = reflect(-v, n);
        let facing = dot(mirror, to_light);
        if facing > 0.0 {
            // A light straight above or below the eye has no right from the world's up.
            let right = safe_normalize(cross(vec3<f32>(0.0, 1.0, 0.0), to_light), vec3<f32>(1.0, 0.0, 0.0));
            let up = cross(to_light, right);
            let half_size = vec2<f32>(0.08, 0.10);
            let offset = abs(vec2<f32>(dot(mirror, right), dot(mirror, up)) / facing);
            let inside = smoothstep(half_size * 1.25, half_size * 0.8, offset);
            let solid_angle = 4.0 * half_size.x * half_size.y;
            let fresnel = 0.025 + 0.975 * pow(1.0 - saturate(dot(n, v)), 5.0);
            let panel = key.color.rgb * (inside.x * inside.y * fresnel / solid_angle);
            lit = vec4<f32>(lit.rgb + panel * (lid_shade * key_light * view.exposure), lit.a);
        }
    }

    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr_input, lit);
    return out;
}
