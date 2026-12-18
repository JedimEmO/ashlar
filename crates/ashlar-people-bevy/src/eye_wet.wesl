// Eye: corneal refraction parallax, the lids' shade on the eyeball, and a softbox
// catchlight for the key light, over Bevy's PBR lighting.

import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings::{view, lights, clustered_lights},
    mesh_view_types::{POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT, POINT_LIGHT_FLAGS_SPOT_LIGHT_Y_NEGATIVE},
    mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT,
    clustered_forward as clustering,
    pbr_lighting::getDistanceAttenuation,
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
    let iris_r = max(eye.params.y, 0.0001);
    let mask = 1.0 - smoothstep(iris_r * 0.72, iris_r, r);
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
    let under_lid = 1.0 - smoothstep(-0.14, 0.02, duv.y);
    // The whole eye sits back in its socket behind the lashes, so even its centre
    // gets less light than the cheek. Fully lit, the white outshines the face.
    let lid_shade = 0.84 * (1.0 - 0.45 * socket) * (1.0 - 0.4 * under_lid);
    pbr_input.diffuse_occlusion = pbr_input.diffuse_occlusion * lid_shade;
    // Whatever shadows the eye from the key light (a hat brim, a hood, a fringe) also
    // stands between it and much of the sky. Without this an eye in shadow mirrors
    // the whole room and turns into a blank grey disc.
    var key_light = 1.0;
    let view_z = (view.view_from_world * in.world_position).z;
    if lights.n_directional_lights > 0u {
        key_light = shadows::fetch_directional_shadow(0u, in.world_position, n, view_z, in.position.xy);
    }
    let open_sky = mix(0.2, 1.0, key_light);
    // The studio's light panels, and outdoors the open sky, are far brighter than an iris
    // in the shade of its socket. Mirrored at full strength they wash the whole eye out to
    // a pale disc with no iris in it, so the room's reflection is held well under the
    // catchlight drawn below. With the coat on the eyeball, three tenths and the 0.08 held
    // here look alike outdoors; the lower holds the studio's panels down.
    let room_reflection = 0.08;

    // The iris is recessed behind the dome. Concentrate transmitted light
    // on the far side of its annulus, leaving pupil and sclera alone.
    let radial = duv / iris_r;
    let annulus = smoothstep(0.32, 0.61, length(radial)) * mask;
    if lights.n_directional_lights > 0u {
        let sun = lights.directional_lights[0].direction_to_light;
        let across = vec2<f32>(dot(sun, t), dot(sun, b));
        let focus = saturate(-dot(across, radial) * 1.8);
        // Bevy applies material occlusion to indirect light. The high
        // sides of the socket also cut direct light at the corners.
        // Keep the exposed centre and its surface reflection separate.
        let white = smoothstep(0.84, 1.36, length(radial));
        let shelter = 1.0 - key_light * (0.15 + 0.23 * white + 0.26 * under_lid);
        let gain = shelter + 0.92 * focus * annulus * key_light * saturate(dot(n, sun) + 0.35);
        pbr_input.material.base_color = vec4<f32>(
            pbr_input.material.base_color.rgb * gain, pbr_input.material.base_color.a);
    }
    // Filter the reflected panel before subpixel changes in gaze can
    // flick it on and off. Derivatives must precede divergent branches.
    let mirror = reflect(-v, n);
    let footprint = clamp(length(fwidth(mirror)) * 0.32, 0.017, 0.42);
    pbr_input.specular_occlusion = pbr_input.specular_occlusion * mix(1.0, lid_shade, 0.5) * open_sky * room_reflection;
    // The explicit reflection below represents the bright disc. Keep
    // the clear coat broad enough that a single pixel cannot also
    // mirror an unfiltered point sun as the eye turns.
    pbr_input.material.clearcoat_perceptual_roughness =
        max(pbr_input.material.clearcoat_perceptual_roughness, 0.19);
    pbr_input.material.clearcoat *= 0.38;
    var lit = apply_pbr_lighting(pbr_input);
    lit = vec4<f32>(lit.rgb + max(eye.indoor.xyz, vec3<f32>(0.0)) * pbr_input.material.base_color.rgb
        * (1.0 - pbr_input.material.metallic) * pbr_input.diffuse_occlusion * view.exposure, lit.a);

    // A local lamp seen through the cornea lights the opposite edge of
    // the iris. Keep its reflection on the surface, above the pigment.
    // Let ordinary PBR take over when a single pixel covers most of it.
    let detail = (1.0 - smoothstep(0.18, 0.38, footprint)) * mask;
    if detail > 0.0 {
        let cluster = clustering::view_fragment_cluster_index(
            in.position.xy, view_z, pbr_input.is_orthographic);
        let cells = clustering::unpack_clusterable_object_index_ranges(cluster);
        var local = vec3<f32>(0.0);
        for (var i = cells.first_point_light_index_offset; i < cells.first_rect_light_index_offset; i++) {
            let id = clustering::get_clusterable_object_id(i);
            let lamp = &clustered_lights.data[id];
            let offset = (*lamp).position_radius.xyz - in.world_position.xyz;
            let d2 = max(dot(offset, offset), 0.0001);
            let direction = offset * inverseSqrt(d2);
            let source = (*lamp).color_inverse_square_range;
            var strength = getDistanceAttenuation(d2, source.w) * saturate(dot(n, direction));
            if strength <= 0.0 { continue; }

            let spot = i >= cells.first_spot_light_index_offset;
            if spot {
                let cone = (*lamp).light_custom_data;
                let height = sqrt(max(0.0, 1.0 - dot(cone.xy, cone.xy)));
                let negative = ((*lamp).flags & POINT_LIGHT_FLAGS_SPOT_LIGHT_Y_NEGATIVE) != 0u;
                let axis = vec3<f32>(cone.x, select(height, -height, negative), cone.y);
                let inside = saturate(dot(-axis, direction) * cone.z + cone.w);
                strength *= inside * inside;
            }
            if strength <= 0.0 { continue; }
            if (pbr_input.flags & MESH_FLAGS_SHADOW_RECEIVER_BIT) != 0u &&
                    ((*lamp).flags & POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
                if spot {
                    strength *= shadows::fetch_spot_shadow(
                        id, in.world_position, n, (*lamp).shadow_map_near_z, in.position.xy);
                } else {
                    strength *= shadows::fetch_point_shadow(id, in.world_position, n, in.position.xy);
                }
            }

            // Average small emitters over the reflected pixel footprint.
            let radius = clamp((*lamp).position_radius.w * inverseSqrt(d2), 0.045, 0.45);
            let panel = 1.0 - smoothstep(radius - footprint, radius + footprint, length(mirror - direction));
            let reflection = 0.004 * panel / (3.14159 * max(radius * radius, footprint * footprint));
            let across = vec2<f32>(dot(direction, t), dot(direction, b));
            let focus = saturate(-dot(across, radial) * 2.25);
            let transmitted = 0.39 * focus * annulus * pbr_input.material.base_color.rgb;
            local += source.rgb * (strength * view.exposure) * (transmitted + vec3<f32>(reflection));
        }
        lit = vec4<f32>(lit.rgb + local * (detail * lid_shade), lit.a);
    }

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

        // Broad sky reflected through the opening between the lids.
        // This stays visible when the face turns out of direct light.
        // The source follows the horizon, never the painted pupil.
        let sky_dir = safe_normalize(v + vec3<f32>(0.0, 0.54, 0.0) + to_light * 0.28, v);
        let separation = length(mirror - sky_dir);
        let radius = 0.115;
        let sky_mask = 1.0 - smoothstep(radius - footprint, radius + footprint, separation);
        let sky_coverage = min(1.0, radius * radius / (footprint * footprint));
        let sky = key.color.rgb * vec3<f32>(0.062, 0.082, 0.108) * view.exposure;
        lit = vec4<f32>(lit.rgb + sky * (sky_mask * sky_coverage * lid_shade * mask), lit.a);

        let facing = dot(mirror, to_light);
        if facing > 0.0 {
            // A light straight above or below the eye has no right from the world's up.
            let right = safe_normalize(cross(vec3<f32>(0.0, 1.0, 0.0), to_light), vec3<f32>(1.0, 0.0, 0.0));
            let up = cross(to_light, right);
            let half_size = vec2<f32>(0.08, 0.10);
            let offset = abs(vec2<f32>(dot(mirror, right), dot(mirror, up)) / facing);
            let feather = vec2<f32>(footprint);
            let inside = vec2<f32>(1.0) - smoothstep(half_size - feather, half_size + feather, offset);
            let solid_angle = 4.0 * half_size.x * half_size.y;
            let fresnel = 0.025 + 0.975 * pow(1.0 - saturate(dot(n, v)), 5.0);
            let coverage = min(1.0, solid_angle / (4.0 * footprint * footprint));
            let panel = key.color.rgb * (inside.x * inside.y * fresnel * coverage / solid_angle);
            lit = vec4<f32>(lit.rgb + panel * (lid_shade * key_light * view.exposure), lit.a);
        }
    }

    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr_input, lit);
    return out;
}
