// A painted look: diffuse light in a few soft bands, the albedo laid on in
// strokes, colour a little richer than the albedo, and a soft rim.
//
// Fragment only. Bevy's own vertex stage skins, morphs and places the mesh.

import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_bindings::mesh,
    mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT,
    mesh_view_bindings::{lights, view},
    mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT,
    pbr_functions::{calculate_view, main_pass_post_lighting_processing, winding_corrected_front_facing},
    pbr_types::pbr_input_new,
    shadows::fetch_directional_shadow,
};

@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

// The material's values. Keep in step with `PainterlyUniform` in material.rs.
struct Painterly {
    // Linear base colour and alpha.
    base_color: vec4<f32>,
    // x: stroke width in metres, y: how far strokes lift and darken the
    // albedo, z: rim strength, w: saturation (1 keeps the albedo's).
    style: vec4<f32>,
    // The UV transform's 2x2 part, column by column.
    uv_matrix: vec4<f32>,
    // xy: the UV transform's offset, z: alpha cut-off (0 for none),
    // w: 1 when the alpha is blended.
    offset: vec4<f32>,
    // x: mip bias the albedo map is read at, so its own detail softens;
    // y: 1 for hair cards whose ends fade, 2 for painted glass; z: how soft
    // the band edges are;
    // w: 1 where the frame pass may draw creases (written by the prepass).
    paint: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> painterly: Painterly;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var base_color_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var base_color_sampler: sampler;

const PI: f32 = 3.14159265;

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

fn hash2(p: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(hash(p), hash(p + vec2<f32>(19.19, 7.73)));
}

// One layer of strokes on a plane, in units of the stroke width. The plane
// is cut into cells two widths wide; each holds one stroke four widths long
// and one wide, turned a little off a direction that drifts slowly across
// the surface, and the stroke on top wins. Returns its tone, 0 to 1, with
// bristle lines along it.
fn strokes(p: vec2<f32>) -> f32 {
    let q = p * 0.5;
    let cell = floor(q);
    var top = -1.0;
    var tone = value_noise(p * 0.3);
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let c = cell + vec2<f32>(f32(x), f32(y));
            let d = q - (c + hash2(c));
            let turn = value_noise(c * 0.16) * 3.2 + (hash(c + 3.1) - 0.5) * 0.5;
            let dir = vec2<f32>(cos(turn), sin(turn));
            let along = dot(d, dir);
            // Thinner toward the tail.
            let across = dot(d, vec2<f32>(-dir.y, dir.x)) / (0.25 + 0.06 * along);
            let order = hash(c + 11.7);
            if along * along + across * across < 1.0 && order > top {
                top = order;
                let bristles = value_noise(vec2<f32>(along * 6.0, across * 3.0) + c * 5.0);
                tone = hash(c + 5.3) * 0.7 + bristles * 0.3;
            }
        }
    }
    return tone;
}

// Strokes on the plane the normal faces most, `width` metres wide near the
// camera and doubling with each doubling of distance past 8 m, so a stroke
// keeps about its size on screen. Two sizes are blended across each step.
// The position on the plane the normal faces most.
fn plane(position: vec3<f32>, n: vec3<f32>) -> vec2<f32> {
    let a = abs(n);
    if a.x > a.y && a.x > a.z {
        return position.zy;
    } else if a.y > a.z {
        return position.xz;
    }
    return position.xy;
}

fn stroke(position: vec3<f32>, n: vec3<f32>, width: f32, distance: f32) -> f32 {
    let p = plane(position, n);
    let level = log2(max(distance / 8.0, 1.0));
    let step = floor(level);
    let w = width * exp2(step);
    let fine = strokes(p / w);
    let coarse = strokes(p / (2.0 * w) + 31.0);
    return saturate(mix(fine, coarse, smoothstep(0.0, 1.0, level - step)));
}

fn albedo_alpha(uv: vec2<f32>) -> vec4<f32> {
    let m = painterly.uv_matrix;
    let mapped = vec2<f32>(m.x * uv.x + m.z * uv.y, m.y * uv.x + m.w * uv.y) + painterly.offset.xy;
    return painterly.base_color
        * textureSampleBias(base_color_texture, base_color_sampler, mapped, painterly.paint.x);
}

// Four levels of light with steps `s` wide between them. `x` is the lit
// share of a surface, 0 in shade and 1 facing the light.
fn bands(x: f32, s: f32) -> f32 {
    return 0.42 * smoothstep(0.1 - s, 0.1 + s, x)
        + 0.33 * smoothstep(0.36 - s, 0.36 + s, x)
        + 0.25 * smoothstep(0.72 - s, 0.72 + s, x);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);

    var uv = vec2<f32>(0.0);
@if(VERTEX_UVS_A)
    uv = in.uv;
    var colour = albedo_alpha(uv);
@if(VERTEX_COLORS)
    colour = colour * in.color;
    // A soft hair card thins toward its tip (V runs root 0 to tip 1).
    if abs(painterly.paint.y - 1.0) < 0.5 {
        colour.a *= 1.0 - 0.9 * smoothstep(0.45, 1.0, uv.y);
    }
    if painterly.offset.z > 0.0 && colour.a < painterly.offset.z {
        discard;
    }

    let flags = mesh[in.instance_index].flags;
    var n = normalize(in.world_normal);
    if !winding_corrected_front_facing(flags, is_front) {
        n = -n;
    }
    let is_orthographic = view.clip_from_view[3].w == 1.0;
    let v = calculate_view(in.world_position, is_orthographic);

    // Strokes: the albedo is brightened and darkened along them, and the
    // band edges follow them.
    let distance = length(view.world_position.xyz - in.world_position.xyz);
    let brush = stroke(in.world_position.xyz, n, painterly.style.x, distance);
    var albedo = colour.rgb * mix(1.0 - painterly.style.y, 1.0 + painterly.style.y, brush);
    // Glass is a flat dark pane with one pale stroke across it on the diagonal.
    if painterly.paint.y > 1.5 {
        let d = dot(plane(in.world_position.xyz, n), vec2<f32>(0.7071, 0.7071));
        let streak = 1.0 - smoothstep(0.015, 0.09, abs(fract(d / 0.9) - 0.5));
        albedo = mix(albedo, vec3<f32>(0.55, 0.6, 0.66), streak * 0.5);
    }

    let view_z = dot(vec4<f32>(
        view.view_from_world[0].z,
        view.view_from_world[1].z,
        view.view_from_world[2].z,
        view.view_from_world[3].z,
    ), in.world_position);

    var direct = vec3<f32>(0.0);
    var key = vec3<f32>(0.0);
    var sunlit = 0.0;
    for (var i: u32 = 0u; i < lights.n_directional_lights; i = i + 1u) {
        let light = &lights.directional_lights[i];
        var shadow = 1.0;
        if (flags & MESH_FLAGS_SHADOW_RECEIVER_BIT) != 0u
            && ((*light).flags & DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
            shadow = fetch_directional_shadow(i, in.world_position, n, view_z, in.position.xy);
        }
        let lit = saturate(dot(n, (*light).direction_to_light)) * shadow;
        // The strokes move the band edges, but never lift full shade.
        let band = bands(lit + (brush - 0.5) * 0.16 * saturate(lit * 8.0), painterly.paint.z);
        direct += (*light).color.rgb * band;
        sunlit = max(sunlit, band);
        key += (*light).color.rgb;
    }

    // Bevy's own ambient takes a little under half of it on a rough surface.
    let ambient = lights.ambient_color.rgb * albedo * 0.45;
    let diffuse = albedo * direct / PI;
    let facing = saturate(dot(n, v));
    // The rim is mostly on the lit side, so shade stays dark.
    let rim = pow(1.0 - facing, 3.0) * painterly.style.z * (0.25 + 0.75 * sunlit)
        * mix(albedo, vec3<f32>(1.0), 0.5) * key / PI;

    // Saturation is lifted after the light, so a cool ambient does not grey
    // a warm wall in shade.
    var shaded = diffuse + ambient + rim;
    let luma = dot(shaded, vec3<f32>(0.2126, 0.7152, 0.0722));
    shaded = max(mix(vec3<f32>(luma), shaded, painterly.style.w), vec3<f32>(0.0));
    var lit = vec4<f32>(view.exposure * shaded, 1.0);
    if painterly.offset.w > 0.5 {
        lit.a = colour.a;
    }

    var post = pbr_input_new();
    post.frag_coord = in.position;
    post.world_position = in.world_position;
    post.material.flags = 0u;
    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(post, lit);
    return out;
}
