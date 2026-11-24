// The draw of `ashlar_bevy::particles`: one quad a slot, pulled from the pool.
//
// No vertex buffer: instance `i` of an emitter's draw is slot `oldest + i`
// round its ring (or the reverse, when `flip` is set), and the vertex stage
// builds a quad for it from the pool. A camera-facing square for `Soft` and
// `Puff`, one stretched along the velocity for `Flame` and `Streak`. A quad
// smaller than a pixel and a half on screen is held at that size with its
// opacity scaled by the square of the shortfall, so a far mote is a dim pixel
// rather than one that blinks on and off.
//
// The fragment stage draws the sprite procedurally and, under `PARTICLE_LIT`,
// lights it at the particle's centre: the first directional light through its
// cascades, and the clustered point and spot lights through their shadows.
// Under `DEPTH_PREPASS` it fades into what stands behind it over `soft` metres.
// The output is premultiplied: `PARTICLE_ALPHA` lays it over the frame, and
// without it the alpha is zero and the pipeline adds it.


import bevy_pbr::render::mesh_view_bindings::{view, lights, clustered_lights};
import bevy_pbr::render::mesh_view_types::{
    DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT,
    POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT,
    POINT_LIGHT_FLAGS_SPOT_LIGHT_Y_NEGATIVE,
};
import bevy_pbr::render::view_transformations::{position_world_to_view, depth_ndc_to_view_z};
@if(PARTICLE_LIT) import bevy_pbr::render::shadow_sampling::{
    sample_shadow_map_hardware,
    sample_shadow_cubemap,
    sample_shadow_map,
    SPOT_SHADOW_TEXEL_SIZE
};
@if(PARTICLE_LIT) import bevy_pbr::render::shadows::{get_cascade_index, world_to_directional_light_local};
@if(PARTICLE_LIT) import bevy_pbr::render::clustered_forward as clustering;
@if(PARTICLE_LIT) import bevy_pbr::render::pbr_lighting::getDistanceAttenuation;
@if(PARTICLE_LIT) import bevy_render::maths::orthonormalize;
@if(DEPTH_PREPASS) import bevy_pbr::prepass::utils::prepass_depth;

struct Particle {
    position: vec3<f32>,
    age: f32,
    velocity: vec3<f32>,
    life: f32,
    seed: u32,
    size: f32,
    spin: f32,
    emitter: u32,
}

struct Emitter {
    position: vec3<f32>,
    seed: u32,
    rotation: vec4<f32>,
    direction: vec3<f32>,
    spread: f32,
    extent: vec3<f32>,
    wind: f32,
    acceleration: vec3<f32>,
    drag: f32,
    speed: vec2<f32>,
    lifetime: vec2<f32>,
    turbulence: vec2<f32>,
    size: vec2<f32>,
    colours: vec4<u32>,
    ambient: vec3<f32>,
    emissive: f32,
    fade: vec2<f32>,
    size_jitter: f32,
    birth_base: u32,
    sun: f32,
    lamps: f32,
    soft: f32,
    flags: u32,
    first: u32,
    ring: u32,
    cursor: u32,
    spawn: u32,
}

// One drawn emitter for one view.
struct Draw {
    slot: u32,
    first: u32,
    ring: u32,
    oldest: u32,
    flip: u32,
    alpha: f32,
    pad_a: u32,
    pad_b: u32,
}

@group(1) @binding(0) var<storage, read> particles: array<Particle>;
@group(1) @binding(1) var<storage, read> emitters: array<Emitter>;
@group(1) @binding(2) var<uniform> draw: Draw;

const PI: f32 = 3.141592653589793;
const SPRITE_PUFF: u32 = 1u;
const SPRITE_FLAME: u32 = 2u;
const SPRITE_STREAK: u32 = 3u;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    // The quad's own coordinates, -1 to 1, `y` along the stretch.
    @location(0) uv: vec2<f32>,
    // Linear colour, and its opacity with every fade folded in.
    @location(1) colour: vec4<f32>,
    // Where the particle's centre is, for its light.
    @location(2) @interpolate(flat) centre: vec3<f32>,
    // The key light's weight, the lamps', the glow, and the soft edge.
    @location(3) @interpolate(flat) weights: vec4<f32>,
    @location(4) @interpolate(flat) ambient: vec3<f32>,
    // The sprite, and the particle's own hash.
    @location(5) @interpolate(flat) ids: vec2<u32>,
}

fn unpack_colour(lo: u32, hi: u32) -> vec4<f32> {
    return vec4<f32>(unpack2x16float(lo), unpack2x16float(hi));
}

// The projection a particle is placed by. Under `ASHLAR_RESOLVED` it is drawn
// after a temporal resolve, into a frame that is no longer jittered, so it
// takes the unjittered projection and holds still on the resolved surfaces.
fn particle_clip_from_world() -> mat4x4<f32> {
    @if(ASHLAR_RESOLVED) return view.unjittered_clip_from_world;
    @if(!ASHLAR_RESOLVED) return view.clip_from_world;
}

@vertex
fn vertex(
    @builtin(vertex_index) vertex_index: u32,
    @builtin(instance_index) instance_index: u32,
) -> VertexOutput {
    var out: VertexOutput;
    let ring = max(draw.ring, 1u);
    let i = instance_index % ring;
    var slot_local = (draw.oldest + i) % ring;
    if draw.flip != 0u {
        slot_local = (draw.oldest + ring - 1u - i) % ring;
    }
    let p = particles[draw.first + slot_local];
    let e = emitters[draw.slot];
    if p.life <= 0.0 {
        // A dead slot: every corner at one point outside the clip volume.
        out.position = vec4<f32>(0.0, 0.0, 2.0, 1.0);
        return out;
    }

    let t = clamp(p.age / p.life, 0.0, 1.0);
    var colour = mix(
        unpack_colour(e.colours.x, e.colours.y),
        unpack_colour(e.colours.z, e.colours.w),
        t,
    );
    var fade = 1.0;
    if e.fade.x > 0.0 {
        fade *= clamp(t / e.fade.x, 0.0, 1.0);
    }
    if e.fade.y > 0.0 {
        fade *= clamp((1.0 - t) / e.fade.y, 0.0, 1.0);
    }
    var size = mix(e.size.x, e.size.y, t) * p.size;

    // The corner of the quad this vertex is: two triangles.
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    let corner = corners[vertex_index % 6u];

    // A sub-pixel quad is held at a pixel and a half, dimmed instead.
    let centre_clip = particle_clip_from_world() * vec4<f32>(p.position, 1.0);
    let pixels = size * view.clip_from_view[1][1] * view.viewport.w * 0.5 / max(centre_clip.w, 1.0e-4);
    if pixels < 1.5 {
        let share = max(pixels, 1.0e-4) / 1.5;
        size = size / share;
        fade *= share * share;
    }

    // A particle at the lens would be a disc across the view: it fades out
    // from 0.6 m to 0.2 m.
    fade *= smoothstep(0.2, 0.6, centre_clip.w);

    let sprite = e.flags & 3u;
    let right_view = view.world_from_view[0].xyz;
    let up_view = view.world_from_view[1].xyz;
    var offset: vec3<f32>;
    if sprite >= SPRITE_FLAME {
        var axis = vec3<f32>(0.0, 1.0, 0.0);
        if dot(p.velocity, p.velocity) > 1.0e-8 {
            axis = normalize(p.velocity);
        }
        let to_camera = normalize(view.world_position - p.position);
        var across = cross(axis, to_camera);
        if dot(across, across) < 1.0e-8 {
            across = right_view;
        }
        across = normalize(across);
        var aspect = 2.5;
        if sprite == SPRITE_STREAK {
            aspect = 8.0;
        }
        offset = across * (corner.x * 0.5 * size) + axis * (corner.y * 0.5 * size * aspect);
    } else {
        let c = cos(p.spin);
        let s = sin(p.spin);
        let turned = vec2<f32>(corner.x * c - corner.y * s, corner.x * s + corner.y * c);
        offset = (right_view * turned.x + up_view * turned.y) * (0.5 * size);
    }

    out.position = particle_clip_from_world() * vec4<f32>(p.position + offset, 1.0);
    out.uv = corner;
    out.colour = vec4<f32>(colour.rgb, colour.a * fade * draw.alpha);
    out.centre = p.position;
    out.weights = vec4<f32>(e.sun, e.lamps, e.emissive, e.soft);
    out.ambient = e.ambient;
    out.ids = vec2<u32>(sprite, p.seed);
    return out;
}

fn noise_hash(p: vec2<u32>, seed: u32) -> f32 {
    var v = vec3<u32>(p, seed) * 1664525u + vec3<u32>(1013904223u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v = v ^ (v >> vec3<u32>(16u));
    v.x += v.y * v.z;
    return f32(v.x >> 8u) / 16777216.0;
}

// Value noise of the quad's coordinates, seeded per particle, in 0 to 1.
fn puff_noise(uv: vec2<f32>, seed: u32) -> f32 {
    let q = uv * 2.5 + vec2<f32>(4.0);
    let cell = floor(q);
    let g = q - cell;
    let f = g * g * (vec2<f32>(3.0) - 2.0 * g);
    let c = vec2<u32>(cell);
    let a = noise_hash(c, seed);
    let b = noise_hash(c + vec2<u32>(1u, 0u), seed);
    let d = noise_hash(c + vec2<u32>(0u, 1u), seed);
    let e = noise_hash(c + vec2<u32>(1u, 1u), seed);
    return mix(mix(a, b, f.x), mix(d, e, f.x), f.y);
}

fn sprite_alpha(uv: vec2<f32>, sprite: u32, seed: u32) -> f32 {
    let r = length(uv);
    if sprite == SPRITE_PUFF {
        let disc = 1.0 - smoothstep(0.35, 1.0, r);
        return clamp(disc * (0.45 + 1.1 * puff_noise(uv, seed)), 0.0, 1.0);
    }
    if sprite == SPRITE_FLAME {
        // A teardrop: round at the root, narrowing to the tip.
        let narrow = 1.0 - 0.55 * (uv.y * 0.5 + 0.5);
        let d = length(vec2<f32>(uv.x / max(narrow, 0.05), uv.y));
        return 1.0 - smoothstep(0.45, 1.0, d);
    }
    if sprite == SPRITE_STREAK {
        return (1.0 - smoothstep(0.2, 1.0, abs(uv.x))) * (1.0 - smoothstep(0.6, 1.0, abs(uv.y)));
    }
    return exp(-4.0 * r * r) * (1.0 - smoothstep(0.85, 1.0, r));
}

// `fetch_point_shadow_without_normal` and `fetch_spot_shadow_without_normal`
// from Bevy 0.19.1's `volumetric_fog.wgsl` (lines 444-524), unchanged: a
// particle has no normal, as a sample of haze has none.
@if(PARTICLE_LIT) fn fetch_point_shadow_without_normal(light_id: u32, frag_position: vec4<f32>, frag_coord_xy: vec2<f32>) -> f32 {
    let light = &clustered_lights.data[light_id];
    let surface_to_light = (*light).position_radius.xyz - frag_position.xyz;
    let surface_to_light_abs = abs(surface_to_light);
    let distance_to_light = max(surface_to_light_abs.x, max(surface_to_light_abs.y, surface_to_light_abs.z));
    let depth_offset = (*light).shadow_depth_bias * normalize(surface_to_light.xyz);
    let offset_position = frag_position.xyz + depth_offset;
    let frag_ls = offset_position.xyz - (*light).position_radius.xyz;
    let abs_position_ls = abs(frag_ls);
    let major_axis_magnitude = max(abs_position_ls.x, max(abs_position_ls.y, abs_position_ls.z));
    let zw = -major_axis_magnitude * (*light).light_custom_data.xy + (*light).light_custom_data.zw;
    let depth = zw.x / zw.y;
    let flip_z = vec3(1.0, 1.0, -1.0);
    return sample_shadow_cubemap(frag_ls * flip_z, distance_to_light, depth, light_id, frag_coord_xy);
}

@if(PARTICLE_LIT) fn fetch_spot_shadow_without_normal(light_id: u32, frag_position: vec4<f32>, frag_coord_xy: vec2<f32>) -> f32 {
    let light = &clustered_lights.data[light_id];
    let surface_to_light = (*light).position_radius.xyz - frag_position.xyz;
    var spot_dir = vec3<f32>((*light).light_custom_data.x, 0.0, (*light).light_custom_data.y);
    spot_dir.y = sqrt(max(0.0, 1.0 - spot_dir.x * spot_dir.x - spot_dir.z * spot_dir.z));
    if (((*light).flags & POINT_LIGHT_FLAGS_SPOT_LIGHT_Y_NEGATIVE) != 0u) {
        spot_dir.y = -spot_dir.y;
    }
    let fwd = -spot_dir;
    let offset_position =
        -surface_to_light
        + ((*light).shadow_depth_bias * normalize(surface_to_light));
    let light_inv_rot = orthonormalize(fwd);
    let projected_position = offset_position * light_inv_rot;
    let f_div_minus_z = 1.0 / ((*light).spot_light_tan_angle * -projected_position.z);
    let shadow_xy_ndc = projected_position.xy * f_div_minus_z;
    let shadow_uv = shadow_xy_ndc * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5, 0.5);
    let depth = 0.1 / -projected_position.z;
    return sample_shadow_map(
        shadow_uv,
        depth,
        i32(light_id) + lights.spot_light_shadowmap_offset,
        frag_coord_xy,
        SPOT_SHADOW_TEXEL_SIZE
    );
}

// The illuminance at `centre` from the first directional light, through its
// cascades when it has shadows.
@if(PARTICLE_LIT) fn sun_light(centre: vec3<f32>) -> vec3<f32> {
    if lights.n_directional_lights == 0u {
        return vec3<f32>(0.0);
    }
    let light = &lights.directional_lights[0];
    var shadow = 1.0;
    if ((*light).flags & DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
        let view_z = position_world_to_view(centre).z;
        let cascade = get_cascade_index(0u, view_z);
        if cascade < (*light).num_cascades {
            let offset = (*light).direction_to_light * (*light).shadow_depth_bias;
            let local = world_to_directional_light_local(0u, cascade, vec4<f32>(centre + offset, 1.0));
            if local.w != 0.0 {
                shadow = sample_shadow_map_hardware(
                    local.xy,
                    local.z,
                    i32((*light).depth_texture_base_index + cascade),
                );
            }
        }
    }
    return (*light).color.rgb * shadow;
}

// The illuminance at `centre` from the clustered point and spot lights of the
// cluster `frag_coord` and `centre` fall in.
@if(PARTICLE_LIT) fn lamp_light(centre: vec3<f32>, frag_coord: vec2<f32>) -> vec3<f32> {
    let is_orthographic = view.clip_from_view[3].w == 1.0;
    let view_z = position_world_to_view(centre).z;
    let cluster_index = clustering::view_fragment_cluster_index(frag_coord, view_z, is_orthographic);
    let ranges = clustering::unpack_clusterable_object_index_ranges(cluster_index);
    var total = vec3<f32>(0.0);
    for (var i: u32 = ranges.first_point_light_index_offset;
        i < ranges.first_reflection_probe_index_offset;
        i = i + 1u)
    {
        let light_id = clustering::get_clusterable_object_id(i);
        let light = &clustered_lights.data[light_id];
        let light_to_centre = (*light).position_radius.xyz - centre;
        let distance_square = dot(light_to_centre, light_to_centre);
        var attenuation = getDistanceAttenuation(distance_square, (*light).color_inverse_square_range.w);
        var shadow = 1.0;
        if i < ranges.first_spot_light_index_offset {
            if ((*light).flags & POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
                shadow = fetch_point_shadow_without_normal(light_id, vec4<f32>(centre, 1.0), frag_coord);
            }
        } else {
            var spot_dir = vec3<f32>((*light).light_custom_data.x, 0.0, (*light).light_custom_data.y);
            spot_dir.y = sqrt(max(0.0, 1.0 - spot_dir.x * spot_dir.x - spot_dir.z * spot_dir.z));
            if ((*light).flags & POINT_LIGHT_FLAGS_SPOT_LIGHT_Y_NEGATIVE) != 0u {
                spot_dir.y = -spot_dir.y;
            }
            let cd = dot(-spot_dir, normalize(light_to_centre));
            let cone = saturate(cd * (*light).light_custom_data.z + (*light).light_custom_data.w);
            attenuation *= cone * cone;
            if ((*light).flags & POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
                shadow = fetch_spot_shadow_without_normal(light_id, vec4<f32>(centre, 1.0), frag_coord);
            }
        }
        total += (*light).color_inverse_square_range.rgb * attenuation * shadow;
    }
    return total;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    var alpha = in.colour.a * sprite_alpha(in.uv, in.ids.x, in.ids.y);

    @if(DEPTH_PREPASS) let soft = in.weights.w;
    @if(DEPTH_PREPASS) if soft > 0.0 {
        let behind = prepass_depth(in.position, 0u);
        if behind > 0.0 {
            let gap = depth_ndc_to_view_z(in.position.z) - depth_ndc_to_view_z(behind);
            alpha *= clamp(gap / soft, 0.0, 1.0);
        }
    }

    if alpha <= 0.0 {
        discard;
    }

    var light = in.ambient;
    @if(PARTICLE_LIT) light += (sun_light(in.centre) * in.weights.x
        + lamp_light(in.centre, in.position.xy) * in.weights.y) / PI;
    let rgb = in.colour.rgb * (light + vec3<f32>(in.weights.z)) * view.exposure;

    @if(PARTICLE_ALPHA) return vec4<f32>(rgb * alpha, alpha);
    @if(!PARTICLE_ALPHA) return vec4<f32>(rgb * alpha, 0.0);
}
