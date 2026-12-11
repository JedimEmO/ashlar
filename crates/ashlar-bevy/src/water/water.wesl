// Water as a material of its own: `ashlar_bevy::water::WaterMaterial`.
//
// A fragment is three things added together. What is seen through the
// surface: the frame behind it, bent by the ripples, absorbed colour by
// colour along its path through the water, with caustics on a shallow bed.
// What the water sends back of its own: light scattered in its depth, and
// foam. And what it mirrors: the sun as glitter and the sky, by Fresnel's
// share. The first is read from the camera's copy of the frame
// (`ScreenSpaceTransmission`) and its depth prepass; a camera without them
// gets the other two blended over the frame.
//
// The detail is one tiling texture, `ashlar::water::detail_texels`: ripples
// as a slope in red and green, foam in blue, caustics in alpha. A flow field
// (`ashlar::water::WaterField`) says where the water runs; the detail is read
// at two places carried along it, half a period apart (Vlachos, "Water Flow
// in Portal 2", 2010).

import bevy_pbr::render::mesh_view_bindings::{view, globals, lights};
import bevy_pbr::render::mesh_bindings::mesh;
import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::view_transformations::{position_world_to_clip, depth_ndc_to_view_z, position_world_to_ndc, position_world_to_view};
import bevy_pbr::render::pbr_types;
import bevy_pbr::render::pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing};
@if(DEPTH_PREPASS) import bevy_pbr::prepass::utils as prepass_utils;
@if(DISTANCE_FOG) import bevy_pbr::render::mesh_view_bindings::fog;
@if(DISTANCE_FOG) import bevy_pbr::render::pbr_functions::apply_fog;
@if(VISIBILITY_RANGE_DITHER) import bevy_pbr::render::pbr_functions::visibility_range_dither;
@if(VIEW_TRANSMISSION_TEXTURE) import bevy_pbr::render::mesh_view_bindings::{view_transmission_texture, view_transmission_sampler};

struct AshlarWater {
    // [absorption r, g, b per metre, scatter density per metre]
    absorb: vec4<f32>,
    // [scatter albedo r, g, b, foam strength]
    scatter: vec4<f32>,
    // [drift x, drift z, ripple steepness, ripple speed]
    shape: vec4<f32>,
    // [refraction, body depth in metres, still roughness, scene reflection steps]
    optics: vec4<f32>,
    // [wind x, wind z, wind strength in metres, rain]
    wind: vec4<f32>,
    // [field origin x, origin z, texels a metre, 1 when a field is bound]
    field: vec4<f32>,
    // [field cols, rows, spare, spare]
    field_size: vec4<f32>,
    // `ashlar::WaterWaves::terms`, each [k_x, k_z, omega, amplitude].
    swell: array<vec4<f32>, 4>,
    // [wind gain, the wind's sway in hertz, far roughness, how broken a gust's
    // front is]
    swell_gain: vec4<f32>,
    // Where something entered the water: [x, z, the second it did, strength].
    rings: array<vec4<f32>, 8>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> water: AshlarWater;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var detail_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var detail_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var field_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var field_sampler: sampler;

// Seconds a read of the detail is carried by the flow before it starts over.
const FLOW_PERIOD: f32 = 2.4;
// `ashlar::water::FLOW_RANGE` and `EDGE_RANGE`.
const FLOW_RANGE: f32 = 6.0;
const EDGE_RANGE: f32 = 2.0;
// `ashlar_terrain::FLOW_LEAN_SPEED`.
const FLOW_LEAN_SPEED: f32 = 8.0;
// `ashlar_terrain::SHEET_PACE`: metres of a falling sheet's along coordinate
// that pass a point of it each second.
const SHEET_PACE: f32 = 3.0;
// The moment a read of the detail starts over differs from place to place by
// a noise of this grain, a metre, and by this many periods. `motion.wesl` has
// both, to say how fast the pattern passes a fragment.
const PHASE_GRAIN: f32 = 0.09;
const PHASE_SPREAD: f32 = 1.5;

struct WaterVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @if(WATER_COMPACT_VERTEX) @location(1) uv: vec2<f32>,
    @if(WATER_COMPACT_VERTEX) @location(8) oct_frame: vec4<f32>,
    @if(WATER_COMPACT_VERTEX) @location(9) surface: vec4<f32>,
    @if(!WATER_COMPACT_VERTEX) @location(1) normal: vec3<f32>,
}

struct WaterVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    // The flow the vertex carries, metres a second, for water with no field.
    @location(2) flow: vec2<f32>,
    // [short-range occlusion, sky visibility, depth fraction, a falling
    // sheet's water]. A vertex of a sheer fall's sheet has some water, a
    // level vertex none, and a sheet's depth fraction is how far down the
    // fall it is.
    @location(3) surface: vec4<f32>,
    @location(4) @interpolate(flat) instance_index: u32,
    // A river's own coordinates: metres across from its centreline and
    // metres along from its source (`ashlar_terrain`'s ribbon).
    @location(5) stream: vec2<f32>,
    @if(VISIBILITY_RANGE_DITHER) @location(6) @interpolate(flat) visibility_range_dither: i32,
}

fn water_oct_decode(oct: vec2<f32>) -> vec3<f32> {
    var xy = oct;
    let z = 1.0 - abs(xy.x) - abs(xy.y);
    if z < 0.0 {
        let s = select(vec2<f32>(-1.0), vec2<f32>(1.0), xy >= vec2<f32>(0.0));
        xy = (1.0 - abs(xy.yx)) * s;
    }
    let v = vec3<f32>(xy.x, xy.y, z);
    let len = length(v);
    if len > 1e-6 {
        return v / len;
    }
    return vec3<f32>(0.0, 1.0, 0.0);
}

fn water_hash(p: vec2<i32>) -> f32 {
    var h = (bitcast<u32>(p.x) * 0x8da6b343u) ^ (bitcast<u32>(p.y) * 0xd8163841u);
    h = h ^ (h >> 13u);
    h = h * 0x27d4eb2du;
    h = h ^ (h >> 15u);
    return f32(h & 0xffffu) / 65535.0;
}

fn water_hash2(p: vec2<i32>) -> vec2<f32> {
    return vec2<f32>(water_hash(p), water_hash(p + vec2<i32>(7919, 104729)));
}

// Smooth value noise in [0, 1] on the unit lattice.
fn water_noise(p: vec2<f32>) -> f32 {
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(water_hash(i), water_hash(i + vec2<i32>(1, 0)), u.x);
    let b = mix(water_hash(i + vec2<i32>(0, 1)), water_hash(i + vec2<i32>(1, 1)), u.x);
    return mix(a, b, u.y);
}

// The water's travelling waves, as `ashlar::WaterWaves` has them on the CPU:
// the same sum, so a thing floats on the surface that is drawn.
fn water_swell_raise() -> f32 {
    let wind = max(water.wind.z, 0.0);
    return 1.0 + water.swell_gain.x * wind * wind;
}

fn water_swell_height(xz: vec2<f32>, seconds: f32) -> f32 {
    var lift = 0.0;
    for (var i = 0; i < 4; i++) {
        let term = water.swell[i];
        lift += term.w * sin(dot(term.xy, xz) - term.z * seconds);
    }
    return lift * water_swell_raise();
}

fn water_swell_slope(xz: vec2<f32>, seconds: f32) -> vec2<f32> {
    var slope = vec2<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let term = water.swell[i];
        slope += term.xy * (term.w * cos(dot(term.xy, xz) - term.z * seconds));
    }
    return slope * water_swell_raise();
}

// None of the waves at the shore, all of them a third of the way down.
fn water_swell_damp(depth: f32) -> f32 {
    return smoothstep(0.02, 0.34, depth);
}

// Single-grid C1 seam-free expanding concentric raindrop ring normal slope (dx, dz).
// Drop centres stay inside [0.38, 0.62]^2 and taper smoothly to 0 before r = 0.365,
// guaranteeing zero amplitude and zero gradient across every unit cell boundary.
fn water_rain_ring_layer(
    p: vec2<f32>,
    t: f32,
    density_gate: f32,
    seed: vec2<i32>,
) -> vec2<f32> {
    let cell = vec2<i32>(floor(p)) + seed;
    if water_hash(cell + vec2<i32>(2089, 71)) > density_gate {
        return vec2<f32>(0.0);
    }
    let f = fract(p);
    let center = vec2<f32>(0.38) + 0.24 * water_hash2(cell);
    let d_vec = f - center;
    let r = length(d_vec);
    if r >= 0.365 || r < 1e-4 {
        return vec2<f32>(0.0);
    }
    let t_ofs = water_hash(cell + vec2<i32>(491, 1307));
    let age = fract(t + t_ofs);
    let r_front = age * 0.34;
    let behind = r_front - r;
    if behind < -0.035 || behind > 0.20 {
        return vec2<f32>(0.0);
    }
    let packet = exp(-abs(behind) * 26.0) * smoothstep(-0.035, 0.005, behind);
    let spatial_taper = 1.0 - smoothstep(0.26, 0.365, r);
    let time_taper = (1.0 - age) * (1.0 - age) * smoothstep(0.0, 0.06, age);
    let osc = cos(behind * 98.0);
    return (d_vec / r) * (osc * packet * spatial_taper * time_taper);
}

// Three rotated coprime grids of expanding concentric raindrop ripples in world XZ.
fn water_rain_ripples(xz: vec2<f32>, t: f32, intensity: f32) -> vec2<f32> {
    let gate = clamp(intensity * 0.90 + 0.08, 0.0, 1.0);
    let s0 = water_rain_ring_layer(xz * 2.65, t * 0.86, gate, vec2<i32>(0, 0));

    // Rotate 37 degrees: cos = 0.7986355, sin = 0.6018150
    let p1 = vec2<f32>(
        xz.x * 0.7986355 - xz.y * 0.6018150,
        xz.x * 0.6018150 + xz.y * 0.7986355,
    ) * 3.85;
    let g1 = water_rain_ring_layer(p1, t * 0.97 + 0.31, gate, vec2<i32>(137, 593));
    let s1 = vec2<f32>(
        g1.x * 0.7986355 + g1.y * 0.6018150,
        -g1.x * 0.6018150 + g1.y * 0.7986355,
    );

    // Rotate 73 degrees: cos = 0.2923717, sin = 0.9563048
    let p2 = vec2<f32>(
        xz.x * 0.2923717 - xz.y * 0.9563048,
        xz.x * 0.9563048 + xz.y * 0.2923717,
    ) * 5.20;
    let g2 = water_rain_ring_layer(p2, t * 1.11 + 0.67, gate, vec2<i32>(811, 277));
    let s2 = vec2<f32>(
        g2.x * 0.2923717 + g2.y * 0.9563048,
        -g2.x * 0.9563048 + g2.y * 0.2923717,
    );

    return (s0 * 0.45 + s1 * 0.34 + s2 * 0.25) * intensity;
}


// `WaterRings::WAKE_STRIDE` and `WAKE_TOP_SPEED`.
const WAKE_STRIDE: f32 = 0.5;
const WAKE_TOP_SPEED: f32 = 4.0;
// Metres a second a bow wave spreads to each side of the line its maker took.
const WAKE_SPREAD: f32 = 0.42;

// The slope of the rings spreading from where things entered the water and
// of the wakes behind what moves through it (`WaterRings`), in `xy`, and the
// white of a bow wave's crest in `z`.
//
// A ring is a short train of ripples on a front that moves out at under a
// metre a second and dies in four. A wake is laid a stride at a time: each
// stride is a line its maker travelled, and a wave leaves each point of the
// line to both sides from the moment the maker passed it. Abreast of the
// maker the two waves are together and far behind they are wide apart, which
// is the V.
fn water_ring_slope(xz: vec2<f32>, seconds: f32) -> vec3<f32> {
    var slope = vec3<f32>(0.0);
    for (var i = 0; i < 8; i++) {
        let ring = water.rings[i];
        let age = seconds - ring.z;
        if ring.w == 0.0 || age <= 0.0 || age >= 4.0 {
            continue;
        }
        let offset = xz - ring.xy;
        if ring.w < 0.0 {
            let code = -ring.w - 1.0;
            let turn = code - 1024.0 * floor(code / 1024.0);
            let rest = floor(code / 1024.0);
            let pace = (rest - 64.0 * floor(rest / 64.0)) / 63.0 * WAKE_TOP_SPEED;
            let strength = floor(rest / 64.0) / 63.0 * 2.0;
            let heading = turn * (6.2831853 / 1024.0);
            let way = vec2<f32>(cos(heading), sin(heading));
            let across = vec2<f32>(-way.y, way.x);
            let along = dot(offset, way);
            let side = dot(offset, across);
            // Seconds since the maker was abreast of here.
            let since = age - along / pace;
            let left = 1.0 - since / 3.3;
            if since <= 0.0 || left <= 0.0 {
                continue;
            }
            // This stride's share of the line; the next one's begins where
            // it ends.
            let length = pace * WAKE_STRIDE;
            let share = smoothstep(-0.2, 0.2, along) * (1.0 - smoothstep(length - 0.2, length + 0.2, along));
            let reach = 0.12 + WAKE_SPREAD * since;
            // No arm is ruled: a slow noise moves it a hand either way.
            let behind = reach - abs(side) + (water_noise(xz * 1.9) - 0.5) * 0.16;
            // Two or three crests, lying a little across the arm as a
            // wake's feathers do.
            let train = exp(-behind * behind * 16.0) * sin(behind * 24.0 - along * 5.0);
            let out_way = across * sign(side) + way * (WAKE_SPREAD / pace);
            let force = share * strength * left * sqrt(left) * smoothstep(0.0, 0.1, since) / (0.6 + 0.7 * reach);
            slope += vec3<f32>(
                normalize(out_way) * (train * force * 0.7),
                exp(-behind * behind * 90.0) * force * 0.45 * (1.0 - smoothstep(0.2, 1.1, since)),
            );
            continue;
        }
        let reach = length(offset);
        let front = 0.25 + age * 0.85;
        let behind = front - reach;
        // A train of fine ripples, a hand apart, steepest just behind the
        // front and gone half a metre in: a ring and not a band.
        let train = exp(-behind * behind * 5.0) * sin(behind * 36.0) * 1.5;
        let left = 1.0 - age * 0.25;
        slope += vec3<f32>(
            offset / max(reach, 1e-3)
                * (train * ring.w * left * left * smoothstep(0.0, 0.12, age) / (0.6 + front)),
            0.0,
        );
    }
    return slope;
}

// The standing waves of broken water, in a river's own coordinates (metres
// across, metres along): a height in `x`, about -1 to 1, and its slope
// across and along in `yz`. They stand where they are while the water runs
// through them, their crests lean downstream toward the banks, and no two
// trains have the same length.
fn water_standing(stream: vec2<f32>) -> vec3<f32> {
    let lean = sqrt(stream.x * stream.x + 0.5);
    let lean_dx = stream.x / lean;
    let wobble = 2.1 * sin(stream.x * 0.9);
    let p1 = (stream.y + 0.6 * lean) * 4.2 + wobble;
    let p2 = stream.y * 6.9 - stream.x * 1.7;
    let p3 = stream.y * 2.4 + stream.x * 0.8 + 1.9;
    let height = 0.5 * sin(p1) + 0.28 * sin(p2) + 0.34 * sin(p3);
    let across = 0.5 * cos(p1) * (0.6 * 4.2 * lean_dx + 2.1 * 0.9 * cos(stream.x * 0.9))
        - 0.28 * 1.7 * cos(p2)
        + 0.34 * 0.8 * cos(p3);
    let along = 0.5 * 4.2 * cos(p1) + 0.28 * 6.9 * cos(p2) + 0.34 * 2.4 * cos(p3);
    return vec3<f32>(height, across, along);
}

// How broken the water is, 0 to 1, by the white water the field marks and
// how fast it runs: what raises the standing waves.
fn water_broken(white: f32, speed: f32) -> f32 {
    return smoothstep(0.12, 0.6, white) * smoothstep(1.1, 2.3, speed);
}

// Metres a standing wave rises where the water is all broken.
const STANDING_HEIGHT: f32 = 0.11;

@vertex
fn vertex(vertex: WaterVertex) -> WaterVertexOutput {
    var out: WaterVertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    @if(WATER_COMPACT_VERTEX) let local_n = water_oct_decode(vertex.oct_frame.xy);
    @if(!WATER_COMPACT_VERTEX) let local_n = vertex.normal;
    // The wind weight's six bits are a sheet's water.
    @if(WATER_COMPACT_VERTEX) let surface = vec4<f32>(
        vertex.surface.xyz,
        f32(u32(round(vertex.surface.w * 255.0)) >> 2u) / 63.0,
    );
    @if(!WATER_COMPACT_VERTEX) let surface = vec4<f32>(1.0, 1.0, 0.65, 0.0);
    let n = mesh_functions::mesh_normal_local_to_world(local_n, vertex.instance_index);
    var world = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(vertex.position, 1.0),
    );
    out.flow = vec2<f32>(0.0);
    out.world_normal = n;
    // Level water carries its flow as the lean of its normal and is lifted
    // by its waves. A steeper face is a shape of its own.
    if n.y > 0.7 && surface.w <= 0.0 {
        out.flow = n.xz / n.y * FLOW_LEAN_SPEED;
        out.world_normal = vec3<f32>(0.0, 1.0, 0.0);
        world.y += water_swell_height(world.xz, globals.time) * water_swell_damp(surface.z);
        // Broken water stands in waves, and is drawn down into a hole
        // where it is white and slack, behind a stone.
        @if(WATER_COMPACT_VERTEX) if water.field.w > 0.5 {
            let texel = (world.xz - water.field.xy) * water.field.z + vec2<f32>(0.5);
            let read = textureSampleLevel(field_texture, field_sampler, texel / water.field_size.xy, 0.0);
            let speed = length((read.rg * 255.0 - vec2<f32>(128.0)) / 127.0 * FLOW_RANGE);
            let broken = water_broken(read.b, speed);
            let hole = smoothstep(0.3, 0.9, read.b) * (1.0 - smoothstep(0.15, 0.7, speed));
            world.y += (water_standing(vertex.uv).x * broken * STANDING_HEIGHT - 0.07 * hole)
                * water_swell_damp(surface.z);
        }
    }
    out.world_position = world;
    out.position = position_world_to_clip(world.xyz);
    out.surface = surface;
    @if(WATER_COMPACT_VERTEX) out.stream = vertex.uv;
    @if(!WATER_COMPACT_VERTEX) out.stream = world.xz;
    out.instance_index = vertex.instance_index;
    @if(VISIBILITY_RANGE_DITHER) out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(
        vertex.instance_index,
        world_from_local[3],
    );
    return out;
}

// How hard the wind blows over `place` at `seconds`, from 0 in a lull to 1 in
// a gust: `ashlar_gust` in `anti_tiling.wesl`, line for line, so the patch of
// raised ripples that crosses a pond is the gust that bends the reeds on its
// bank. A test holds the two to each other.
fn water_gust(place: vec2<f32>, dir: vec2<f32>, hz: f32, seconds: f32) -> f32 {
    let tau = 6.2831855;
    let along = dot(place, dir);
    let across = dot(place, vec2<f32>(-dir.y, dir.x));
    let bow = 0.22 * sin(across * 0.21 + 0.4 * hz * seconds) + 0.13 * sin(across * 0.057 + 1.3);
    let a = 0.5 + 0.5 * sin(tau * (0.27 * hz * seconds - along * 0.095 + bow));
    let b = 0.5 + 0.5 * sin(tau * (0.16 * hz * seconds - along * 0.058 + 0.37 - 0.6 * bow));
    // The two together seldom reach their ends, so the middle is drawn out:
    // a lull is a lull and a gust a gust.
    return smoothstep(0.2, 0.8, a * 0.62 + b * 0.38);
}

// The gust over the water at `place`, from 0 in a lull to 1 in a gust: the
// plants' gust, with its front broken into patches by `swell_gain.w`.
//
// The plants' gust comes in fronts straight across the wind, ten and seventeen
// metres apart. On grass that reads as wind; on water it was bands of rough and
// smooth, steps down a river and a moire on the far sea. Broken, the front is
// read at a place a slow noise moves by up to nine metres, so it wanders, and
// it is laid over patches of two sizes that drift with it: catspaws, darker
// where the wind touches the water. A pixel that spans more than a patch sees
// the gust's average, so nothing far off flickers or beats against the pixels.
// At 0 the front is the plants' own, straight; a reed on the bank bends to the
// same gust that crosses the water by it either way.
fn water_catspaw(place: vec2<f32>, dir: vec2<f32>, hz: f32, seconds: f32, footprint: f32) -> f32 {
    let broken = clamp(water.swell_gain.w, 0.0, 1.0);
    // The fronts cross the water at about 2.8 m a second for each hertz of sway.
    let carried = place - dir * (2.8 * hz * seconds);
    let wander = vec2<f32>(
        water_noise(carried * 0.071 + vec2<f32>(3.1, 7.7)),
        water_noise(carried * 0.071 + vec2<f32>(11.3, 1.9)),
    ) - vec2<f32>(0.5);
    let front = water_gust(place + wander * (18.0 * broken), dir, hz, seconds);
    let patches = water_noise(carried * 0.043 + vec2<f32>(0.7, 5.3)) * 0.6
        + water_noise(carried * 0.13 + vec2<f32>(9.1, 2.6)) * 0.4;
    let gust = mix(front, smoothstep(0.2, 0.85, front * 0.5 + patches * 0.7 - 0.1), broken);
    // The smallest patch is about seven metres across; past a metre a pixel
    // the gust fades to its middle.
    let unseen = smoothstep(0.35, 1.4, footprint) * broken;
    return mix(gust, 0.5, unseen);
}

// The ripples' slope at `pos`, three sizes of the one texture, each drifting
// its own way with the wind. `jitter` moves the read to another part of the
// texture, so a read that starts over does not start where it was.
fn water_ripple_slope(pos: vec2<f32>, jitter: vec2<f32>, t: f32, fine: f32) -> vec2<f32> {
    let wind = water.shape.xy;
    let cross_wind = vec2<f32>(-wind.y, wind.x);
    let uv0 = pos / 3.1 + jitter + (wind * 0.050 + cross_wind * 0.012) * t;
    // Turned by 53 degrees and by 127, so no two sizes line up.
    let p1 = vec2<f32>(pos.x * 0.6018 - pos.y * 0.7986, pos.x * 0.7986 + pos.y * 0.6018);
    let uv1 = p1 / 0.97 + jitter * 1.7 + (wind * 0.11 - cross_wind * 0.05) * t;
    let p2 = vec2<f32>(-pos.x * 0.6018 - pos.y * 0.7986, pos.x * 0.7986 - pos.y * 0.6018);
    let uv2 = p2 / 0.34 + jitter * 2.9 + (wind * 0.23 + cross_wind * 0.09) * t;
    let s0 = textureSample(detail_texture, detail_sampler, uv0).rg - 0.5;
    let s1 = textureSample(detail_texture, detail_sampler, uv1).rg - 0.5;
    let s2 = textureSample(detail_texture, detail_sampler, uv2).rg - 0.5;
    // Each read's slope is in its own turned frame; turn it back.
    let r1 = vec2<f32>(s1.x * 0.6018 + s1.y * 0.7986, -s1.x * 0.7986 + s1.y * 0.6018);
    let r2 = vec2<f32>(-s2.x * 0.6018 + s2.y * 0.7986, -s2.x * 0.7986 - s2.y * 0.6018);
    return s0 * 0.9 + r1 * 0.8 + r2 * (0.55 * fine);
}

// What a mirrored ray from `origin` along `dir` meets in the frame: the
// frame's colour there in `rgb` and how sure the hit is in `a`. The ray is
// walked in strides that grow, each tested against the depth prepass, and the
// stride that crosses a surface is halved a few times to find where. A ray
// that leaves the frame, or passes behind something thinner than its stride,
// meets nothing, and the sky stands in.
@if(VIEW_TRANSMISSION_TEXTURE && DEPTH_PREPASS)
fn water_scene_mirror(origin: vec3<f32>, dir: vec3<f32>, steps: i32, dither: f32) -> vec4<f32> {
    var near = 0.0;
    var far = 0.0;
    var stride = 0.12 * (1.0 + dither);
    var hit = false;
    for (var i = 0; i < steps; i++) {
        near = far;
        far += stride;
        stride *= 1.55;
        let at = origin + dir * far;
        let ndc = position_world_to_ndc(at);
        if ndc.z <= 0.0 || abs(ndc.x) >= 1.0 || abs(ndc.y) >= 1.0 {
            break;
        }
        let coord = (ndc.xy * vec2<f32>(0.5, -0.5) + 0.5) * view.viewport.zw + view.viewport.xy;
        let scene_ndc = prepass_utils::prepass_depth(vec4<f32>(coord, 0.0, 0.0), 0u);
        if scene_ndc <= 1e-7 {
            continue;
        }
        let behind = depth_ndc_to_view_z(scene_ndc) - position_world_to_view(at).z;
        if behind > 0.0 && behind < (far - near) * 2.0 + 0.6 {
            hit = true;
            break;
        }
    }
    if !hit {
        return vec4<f32>(0.0);
    }
    for (var i = 0; i < 4; i++) {
        let middle = (near + far) * 0.5;
        let at = origin + dir * middle;
        let ndc = position_world_to_ndc(at);
        let coord = (ndc.xy * vec2<f32>(0.5, -0.5) + 0.5) * view.viewport.zw + view.viewport.xy;
        let scene_ndc = prepass_utils::prepass_depth(vec4<f32>(coord, 0.0, 0.0), 0u);
        let behind = depth_ndc_to_view_z(scene_ndc) - position_world_to_view(at).z;
        if scene_ndc > 1e-7 && behind > 0.0 {
            far = middle;
        } else {
            near = middle;
        }
    }
    let ndc = position_world_to_ndc(origin + dir * far);
    let uv = ndc.xy * vec2<f32>(0.5, -0.5) + 0.5;
    let full_size = vec2<f32>(textureDimensions(view_transmission_texture));
    let rgb = textureSampleLevel(
        view_transmission_texture,
        view_transmission_sampler,
        (uv * view.viewport.zw + view.viewport.xy) / full_size,
        0.0,
    ).rgb;
    // Fade toward the frame's edge, where the next pixel is not there.
    let margin = min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));
    return vec4<f32>(rgb, smoothstep(0.0, 0.08, margin));
}

@fragment
fn fragment(in: WaterVertexOutput) -> @location(0) vec4<f32> {
    @if(VISIBILITY_RANGE_DITHER) visibility_range_dither(in.position, in.visibility_range_dither);
    let xz = in.world_position.xz;
    let to_eye = view.world_position.xyz - in.world_position.xyz;
    let cam_dist = length(to_eye);
    let V = to_eye / max(cam_dist, 1e-4);
    // A sheer fall's sheet: how much water it has here and how far down
    // the fall this is.
    let pour = in.surface.w;
    let free = pour > 0.0;
    let fallen = clamp(in.surface.z, 0.0, 1.0);
    let level = in.world_normal.y > 0.7 && !free;
    // How much of a falling sheet this fragment is: none of level water,
    // all of a face steeper than about one in one and of a sheer fall.
    let sheet = select(1.0 - smoothstep(0.6, 0.85, in.world_normal.y), 1.0, free);
    let seconds = globals.time;

    // Where the water runs: the field's answer, or the vertex's.
    var flow = in.flow;
    var white = 0.0;
    var edge = EDGE_RANGE;
    if water.field.w > 0.5 {
        let texel = (xz - water.field.xy) * water.field.z + vec2<f32>(0.5);
        let read = textureSampleLevel(field_texture, field_sampler, texel / water.field_size.xy, 0.0);
        flow = (read.rg * 255.0 - vec2<f32>(128.0)) / 127.0 * FLOW_RANGE;
        white = read.b;
        edge = read.a * EDGE_RANGE;
    }
    var speed = length(flow);
    if free {
        // A sheet's along coordinate is laid out by the time fallen.
        speed = SHEET_PACE;
        white = 0.0;
        edge = EDGE_RANGE;
    }

    // How deep the water is under this fragment and how far the view runs
    // through it: from the depth prepass, or from the vertex.
    let depth_frac = select(clamp(in.surface.z, 0.0, 1.0), 0.6, free);
    var depth_v = depth_frac * water.optics.y;
    var slant = depth_v / max(V.y, 0.2);
    var has_scene_depth = false;
    @if(DEPTH_PREPASS) let water_view_z = depth_ndc_to_view_z(in.position.z);
    @if(DEPTH_PREPASS) let ray_scale = cam_dist / max(-water_view_z, 1e-3);
    @if(DEPTH_PREPASS) let bed_ndc = prepass_utils::prepass_depth(in.position, 0u);
    @if(DEPTH_PREPASS) if bed_ndc > 1e-7 {
        slant = max(water_view_z - depth_ndc_to_view_z(bed_ndc), 0.0) * ray_scale;
        depth_v = slant * max(V.y, 0.06);
        has_scene_depth = true;
    }

    // The ripples, read at two places the flow carries, half a period apart.
    // One is at full weight while the other starts over, and the moment
    // differs from place to place by a slow noise.
    let phase = seconds / FLOW_PERIOD + water_noise(xz * PHASE_GRAIN) * PHASE_SPREAD;
    let phase_a = fract(phase);
    let phase_b = fract(phase + 0.5);
    let weight_a = 1.0 - abs(2.0 * phase_a - 1.0);
    let weight_b = 1.0 - weight_a;
    let pos_a = xz - flow * ((phase_a - 0.5) * FLOW_PERIOD);
    let pos_b = xz - flow * ((phase_b - 0.5) * FLOW_PERIOD);
    let jitter_a = water_hash2(vec2<i32>(i32(floor(phase)), 17));
    let jitter_b = water_hash2(vec2<i32>(i32(floor(phase + 0.5)), 91));
    let ripple_t = seconds * water.shape.w;
    let fine = smoothstep(30.0, 6.0, cam_dist);
    let slope_a = water_ripple_slope(pos_a, jitter_a, ripple_t, fine);
    let slope_b = water_ripple_slope(pos_b, jitter_b, ripple_t, fine);
    // A current draws its ripples out along itself. That read is made in
    // the river's own coordinates, long down the channel and narrow across
    // it, and carried down it at the water's speed: it is what says which
    // way the water goes in a still frame. Still water has none of it.
    let run = select(vec2<f32>(1.0, 0.0), flow / max(speed, 1e-3), speed > 0.05);
    let run_across = vec2<f32>(-run.y, run.x);
    let drawn = smoothstep(0.5, 1.8, speed);
    let stream_a = vec2<f32>(in.stream.x, in.stream.y - speed * ((phase_a - 0.5) * FLOW_PERIOD));
    let stream_b = vec2<f32>(in.stream.x, in.stream.y - speed * ((phase_b - 0.5) * FLOW_PERIOD));
    let long_a = textureSample(detail_texture, detail_sampler, stream_a / vec2<f32>(0.75, 4.2) + jitter_a);
    let long_b = textureSample(detail_texture, detail_sampler, stream_b / vec2<f32>(0.75, 4.2) + jitter_b);
    // Two reads at half weight each are flatter than one at full weight;
    // dividing by the length of the weights keeps the ripples' height even
    // through the cycle, so nothing pulses.
    let even = inverseSqrt(weight_a * weight_a + weight_b * weight_b);
    var slope = (slope_a * weight_a + slope_b * weight_b) * even;
    let long_slope = ((long_a.rg - 0.5) * weight_a + (long_b.rg - 0.5) * weight_b) * even;
    slope += (run_across * long_slope.x + run * (long_slope.y * 0.18)) * (0.7 * drawn);
    // Fast water is rougher, wind raises the ripples, and they lie down in
    // the last hand of depth and against a bank.
    // By the gust over this water: under half in a lull, half as much again
    // in a gust, and as it was on the average.
    // How far apart on the water two neighbouring pixels are.
    let footprint = max(length(dpdx(xz)), length(dpdy(xz)));
    let gust = water_catspaw(xz, water.wind.xy, max(water.swell_gain.y, 0.05), globals.time, footprint);
    let wind_raise = 1.0 + 9.0 * water.wind.z * (0.45 + 1.1 * gust);
    let ripple_gain = water.shape.z
        * (0.3 + 0.75 * smoothstep(0.6, 1.9, speed))
        * wind_raise
        * (0.35 + 0.65 * smoothstep(0.0, 0.30, depth_v))
        * (0.5 + 0.5 * smoothstep(0.0, 0.5, edge));
    slope *= ripple_gain;
    if level {
        // The swell leans the mirror by a third of its slope. At its full
        // slope a wave three metres long swings the whole mirrored sky
        // across a low camera's view twice a second, which reads as flicker
        // and not as waves; the vertices still rise and fall by all of it.
        slope += water_swell_slope(xz, seconds) * (0.35 * water_swell_damp(depth_frac));
    }
    // Standing waves where the water is broken: the slope the vertices
    // were raised by, and more of it than they can show.
    var crest = 0.0;
    if level {
        let broken = water_broken(white, speed);
        let stand = water_standing(in.stream);
        // `stream.x` grows to the right of the way the river runs.
        slope += (run * stand.z - run_across * stand.y)
            * (broken * STANDING_HEIGHT * 1.6 * water_swell_damp(depth_frac));
        // A crest breaks in places and not along its whole length.
        crest = broken * smoothstep(0.25, 0.95, stand.x + (water_noise(in.stream * vec2<f32>(1.1, 0.7)) - 0.5) * 1.3);
    }
    let rings = water_ring_slope(xz, seconds);
    slope += rings.xy * 0.9;
    // Rain: rings where the drops land, near the camera and under open sky.
    let rain = water.wind.w * smoothstep(30.0, 3.0, cam_dist) * smoothstep(0.12, 0.85, in.surface.y);
    if water.wind.w > 0.005 {
        slope += water_rain_ripples(xz, seconds * 1.1 + 1.17, rain) * 0.35;
    }
    var N = normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
    if !level {
        N = normalize(in.world_normal + vec3<f32>(-slope.x, 0.0, -slope.y) * 0.5);
    } else {
        // A crest steep enough to mirror what is under the horizon would
        // mirror the environment's ground, which is not there: the water
        // is. It mirrors the horizon.
        let down = reflect(-V, N);
        if down.y < 0.03 {
            N = normalize(V + normalize(vec3<f32>(down.x, 0.03, down.z)));
        }
    }

    // What a pixel cannot show of the ripples widens its highlight.
    let lost = smoothstep(0.004, 0.25, footprint) * ripple_gain;
    let blown = 0.35 * max(water.wind.z - 0.17, 0.0);
    // With no far roughness set, the lost ripples add to the still roughness
    // up to 0.6. Set, they add as slopes do, their spreads squared, and bring
    // at most that much: still water and lost ripples are not rougher together
    // than the rougher of them by much, and the sun lies on far water as a
    // path and not a sheet.
    let far = water.swell_gain.z;
    let lost_alpha = far * far * min(lost, 1.0) * min(lost, 1.0);
    let still = max(water.optics.z, 0.0);
    let spread = sqrt(sqrt(still * still * still * still + lost_alpha * lost_alpha)) + blown;
    let roughness = select(
        clamp(water.optics.z + 0.55 * lost + blown, 0.045, 0.6),
        clamp(spread, 0.045, 1.0),
        far > 0.0,
    );

    let ndotv = clamp(dot(N, V), 0.0, 1.0);
    let omc = 1.0 - ndotv;
    let omc2 = omc * omc;
    let fresnel = 0.02 + 0.98 * omc2 * omc2 * omc;

    // The frame behind the water, read where the ripples bend the view to.
    var scene = vec3<f32>(0.0);
    var seen_through = false;
    @if(VIEW_TRANSMISSION_TEXTURE) {
        let n_view = (view.view_from_world * vec4<f32>(N.x, 0.0, N.z, 0.0)).xy;
        var bend = n_view * vec2<f32>(1.0, -1.0)
            * (0.45 * water.optics.x * min(depth_v, 1.5) / max(cam_dist, 0.5));
        // A steep crest bends the view no further than a twentieth of the
        // frame: past that it reads the far bank into the middle of a pond.
        bend *= min(1.0, 0.05 / max(length(bend), 1e-5));
        @if(DEPTH_PREPASS) {
            // A bent read that lands on something in front of the water is
            // not behind it: read straight through there.
            let bent_coord = in.position.xy + bend * view.viewport.zw;
            let bent_ndc = prepass_utils::prepass_depth(vec4<f32>(bent_coord, 0.0, 0.0), 0u);
            let bent_z = depth_ndc_to_view_z(bent_ndc);
            if bent_ndc <= 1e-7 || bent_z > water_view_z {
                bend = vec2<f32>(0.0);
            } else if has_scene_depth {
                slant = max(water_view_z - bent_z, 0.0) * ray_scale;
                depth_v = slant * max(V.y, 0.06);
            }
        }
        let full_size = vec2<f32>(textureDimensions(view_transmission_texture));
        let scene_uv = (in.position.xy + bend * view.viewport.zw) / full_size;
        scene = textureSampleLevel(view_transmission_texture, view_transmission_sampler, scene_uv, 0.0).rgb;
        seen_through = true;
    }

    // Absorption along the way down and the way back, colour by colour, and
    // what the water scatters back from its depth.
    if free {
        // A sheet is a hand of water, whatever stands behind it.
        depth_v = 0.6 * pour;
        slant = depth_v;
    }
    let path = min(slant + depth_v, 24.0);
    let transmittance = exp(-water.absorb.rgb * path);
    let scatter_share = 1.0 - exp(-water.absorb.w * path);
    // The waterline is soft: in the last few centimetres the water gives
    // way to the bed, mirror and all.
    // A falling sheet lies close over its rock all the way down and is
    // water all the same.
    var shore = max(
        select(
            smoothstep(0.0, 0.06, depth_frac),
            smoothstep(0.0, 0.05, depth_v),
            has_scene_depth,
        ),
        sheet,
    );
    let sky_open = smoothstep(0.12, 0.85, in.surface.y);

    // Caustics on a shallow bed: the web, read twice and drifting apart.
    let caustic_uv = xz - V.xz / max(V.y, 0.25) * depth_v * 0.6;
    let web_a = textureSample(detail_texture, detail_sampler, caustic_uv / 2.3 + water.shape.xy * (0.045 * ripple_t)).a;
    let web_b = textureSample(detail_texture, detail_sampler, caustic_uv.yx / 1.7 - water.shape.xy * (0.038 * ripple_t) + vec2<f32>(0.37, 0.11)).a;
    let caustics = min(web_a, web_b) * 2.2
        * smoothstep(0.03, 0.25, depth_v)
        * (1.0 - smoothstep(0.7, 2.2, depth_v))
        * sky_open
        * select(1.0, 0.0, free);

    // Foam: white water the field marks, a broken line against a bank, and
    // flecks drawn out along the current. Each of the flow's two reads makes
    // its own foam and the two are blended, so a clump fades in as another
    // fades out and none changes shape where it lies.
    var foam = 0.0;
    if water.scatter.w > 0.0 {
        // White water breaks on the crests of its standing waves and is
        // green in their troughs.
        // A bow wave's crest is white while it is new.
        var amount = white * (1.0 - 0.45 * water_broken(white, speed)) + 0.5 * crest + rings.z;
        if water.field.w > 0.5 {
            // A line against a bank or a rock, wider and whiter the faster
            // the water passes it.
            amount += (1.0 - smoothstep(0.08, 0.75, edge)) * (0.3 + 0.45 * smoothstep(0.2, 1.2, speed));
            // And a ring where something stands in open water: a reed's
            // foot, a log, a leg. The frame is close behind the surface
            // there though the field says the bank is not.
            amount += (1.0 - smoothstep(0.02, 0.16, slant)) * smoothstep(0.35, 0.8, edge) * 0.75;
        } else {
            amount += (1.0 - smoothstep(0.03, 0.16, depth_v)) * 0.3;
        }
        // Flecks are drawn out along a current. Churned water has none:
        // seen along the river they would be smears that point at the eye.
        let flecks = smoothstep(0.9, 1.8, speed) * 0.75 * (1.0 - smoothstep(0.3, 0.8, white));
        let lace_a = textureSample(detail_texture, detail_sampler, pos_a / 2.3 + jitter_a).b * 0.6
            + textureSample(detail_texture, detail_sampler, pos_a.yx / 0.71 + jitter_a * 1.9).b * 0.4;
        let lace_b = textureSample(detail_texture, detail_sampler, pos_b / 2.3 + jitter_b).b * 0.6
            + textureSample(detail_texture, detail_sampler, pos_b.yx / 0.71 + jitter_b * 1.9).b * 0.4;
        let streak_a = textureSample(detail_texture, detail_sampler, stream_a / vec2<f32>(1.3, 9.0) + jitter_a.yx).b;
        let streak_b = textureSample(detail_texture, detail_sampler, stream_b / vec2<f32>(1.3, 9.0) + jitter_b.yx).b;
        let amount_a = clamp((amount + smoothstep(0.5, 0.8, streak_a) * flecks) * water.scatter.w, 0.0, 1.0);
        let amount_b = clamp((amount + smoothstep(0.5, 0.8, streak_b) * flecks) * water.scatter.w, 0.0, 1.0);
        // A wide soft threshold: thin foam is a lace the water shows
        // through, thick foam closes.
        let mask_a = smoothstep(1.0 - amount_a, 1.35 - amount_a * 0.85, lace_a);
        let mask_b = smoothstep(1.0 - amount_b, 1.35 - amount_b * 0.85, lace_b);
        // Bubbles: the fine grain that makes it foam and not paint.
        let grain = textureSample(detail_texture, detail_sampler, pos_a.yx / 0.23).b * weight_a
            + textureSample(detail_texture, detail_sampler, pos_b.yx / 0.23).b * weight_b;
        foam = (mask_a * weight_a + mask_b * weight_b) * (0.55 + 0.45 * grain) * shore * 0.92;
    }

    // A falling sheet is white water in long streaks that run down it at
    // the water's speed, with gaps the rock shows through.
    // Only some fragments are a sheet, so its reads are given the slope of
    // their coordinates, worked out here where every fragment does it.
    let stream_dx = dpdx(in.stream);
    let stream_dy = dpdy(in.stream);
    var sheet_shade = 1.0;
    if sheet > 0.0 {
        let fall_scale = vec2<f32>(0.45, 2.6);
        let fall_a = textureSampleGrad(detail_texture, detail_sampler, stream_a / fall_scale + jitter_a, stream_dx / fall_scale, stream_dy / fall_scale).b;
        let fall_b = textureSampleGrad(detail_texture, detail_sampler, stream_b / fall_scale + jitter_b, stream_dx / fall_scale, stream_dy / fall_scale).b;
        let streaks = fall_a * weight_a + fall_b * weight_b;
        if free {
            // Strands: where the sheet is thin only the thickest of them
            // are there at all, and the rock shows between them.
            let strand_scale = vec2<f32>(0.21, 3.4);
            let strand_a = textureSampleGrad(detail_texture, detail_sampler, stream_a / strand_scale + jitter_a.yx, stream_dx / strand_scale, stream_dy / strand_scale).b;
            let strand_b = textureSampleGrad(detail_texture, detail_sampler, stream_b / strand_scale + jitter_b.yx, stream_dx / strand_scale, stream_dy / strand_scale).b;
            let fine = strand_a * weight_a + strand_b * weight_b;
            let strands = fine * 0.6 + streaks * 0.4;
            // The streaks are broad in one place across the sheet and fine
            // in the next.
            let streaked = mix(streaks, fine, water_noise(vec2<f32>(in.stream.x * 1.6, 2.5)));
            // White water is not one white: threads of it stand in front
            // of others and shade them.
            let thread_scale = vec2<f32>(0.085, 1.5);
            let thread_a = textureSampleGrad(detail_texture, detail_sampler, stream_a / thread_scale + jitter_a * 2.3, stream_dx / thread_scale, stream_dy / thread_scale).b;
            let thread_b = textureSampleGrad(detail_texture, detail_sampler, stream_b / thread_scale + jitter_b * 2.3, stream_dx / thread_scale, stream_dy / thread_scale).b;
            let threads = thread_a * weight_a + thread_b * weight_b;
            // The water does not come over evenly: thicker pulses of it go
            // down the fall, a different one in each strand's width.
            let fall_time = in.stream.y - SHEET_PACE * seconds;
            let surge = water_noise(vec2<f32>(in.stream.x * 2.3, fall_time * 0.55))
                + 0.5 * water_noise(vec2<f32>(in.stream.x * 7.0 + 3.1, fall_time * 1.3));
            // The shade deepens down the fall, where the strands have come
            // apart and stand in front of each other.
            let depth_in = smoothstep(0.1, 0.7, fallen);
            sheet_shade = mix(0.4, 0.2, depth_in)
                + mix(0.6, 0.8, depth_in) * smoothstep(0.15, 0.8, threads * 0.55 + strands * 0.3 + surge * 0.2);
            // It leaves the lip whole and tears as it falls.
            let water = pour * (1.25 - 0.5 * fallen) * (0.74 + 0.38 * surge);
            shore = smoothstep(0.92 - water, 1.06 - water, strands)
                // Its thin edge is strands or nothing, never a film.
                * smoothstep(0.06, 0.28, pour)
                // And it ends in spray, not in a line on the pool.
                * (1.0 - smoothstep(0.84, 1.0, fallen + (strands - 0.5) * 0.5));
            // Glass over the lip, streaked a little way down and white
            // below, where the air has got into it.
            let broken = smoothstep(0.04, 0.62, fallen);
            let start = mix(0.8, 0.2, broken);
            foam = shore * smoothstep(start, start + 0.3, streaked) * mix(0.8, 0.97, smoothstep(0.3, 0.9, fallen));
        } else {
            foam = max(foam, sheet * smoothstep(0.2, 0.75, streaks) * 0.95);
        }
    }

    // The waterline, where the water meets a rock or a stone. In the first
    // few centimetres of depth a thin line of broken water stands against
    // what it meets, brighter the faster the water passes: the ripple a
    // stone throws. It is not laced as foam is, so it is one line round the
    // stone and not flecks. Only against what stands steeply out of the
    // water, by how fast the depth falls away across the surface: on a
    // shelving bank the same few centimetres are a hand wide and the line
    // was a white stripe down both sides of a brook. A sheet has none.
    let shelving = (abs(dpdx(depth_v)) + abs(dpdy(depth_v)))
        / max(length(abs(dpdx(xz)) + abs(dpdy(xz))), 1e-5);
    let meets = (smoothstep(0.004, 0.02, depth_v) - smoothstep(0.03, 0.075, depth_v))
        * smoothstep(0.7, 1.8, shelving)
        * (0.1 + 0.9 * smoothstep(0.2, 1.0, speed))
        * (1.0 - sheet)
        * select(1.0, 0.0, free);
    foam = max(foam, 0.6 * meets);
    // And under it what is wet and in the water's shade is darker than the
    // same rock in the air: the bed in the first hand of depth comes through
    // at two thirds, easing to all of it by 12 cm.
    let wet_line = select(mix(0.66, 1.0, smoothstep(0.0, 0.12, depth_v)), 1.0, free);

    // The water's own light: Bevy's lighting on a surface whose diffuse
    // colour is what the depth scatters back, or foam, under a mirror of
    // water's 2 %.
    var pbr_input = pbr_types::pbr_input_new();
    pbr_input.frag_coord = in.position;
    pbr_input.world_position = in.world_position;
    pbr_input.world_normal = in.world_normal;
    pbr_input.N = N;
    pbr_input.V = V;
    pbr_input.is_orthographic = view.clip_from_view[3].w == 1.0;
    pbr_input.flags = mesh[in.instance_index].flags;
    let body = water.scatter.rgb * scatter_share;
    pbr_input.material.base_color = vec4<f32>(mix(body, vec3<f32>(0.62, 0.66, 0.66) * sheet_shade, foam), 1.0);
    pbr_input.material.perceptual_roughness = mix(roughness, 0.85, foam);
    pbr_input.material.metallic = 0.0;
    pbr_input.material.reflectance = vec3<f32>(0.354);
    // A mirrored ray that leaves near the horizon meets the far bank and its
    // trees and not the sky, so the sky's share falls off there. Under a
    // bridge the cooked sky visibility shuts it out.
    let mirrored = reflect(-V, N);
    // The dimming goes by the level surface's mirror, not the rippled one:
    // a swell that tilts a few square metres at once would otherwise swing
    // them all in and out of the dimmed band together.
    let bank = smoothstep(-0.02, 0.2, V.y);
    pbr_input.diffuse_occlusion = vec3<f32>(mix(0.35, 1.0, sky_open));
    // With scene reflections on, the frame itself is asked what the ray
    // meets, and where it answers the sky's mirror gives way to it.
    var mirror = vec4<f32>(0.0);
    @if(VIEW_TRANSMISSION_TEXTURE && DEPTH_PREPASS) if water.optics.w > 0.5 {
        // Where along its first stride each pixel's ray starts: interleaved
        // gradient noise. Under a temporal filter it moves with the frame, so
        // the filter averages the strides' grain away; held still, the filter
        // keeps it, and the far end of a mirror is a halftone.
        @if(TEMPORAL_JITTER) let frame = globals.frame_count % 64u;
        @if(!TEMPORAL_JITTER) let frame = 0u;
        let grain = in.position.xy + 5.588238 * f32(frame);
        let dither = fract(52.9829189 * fract(dot(grain, vec2<f32>(0.06711056, 0.00583715))));
        mirror = water_scene_mirror(
            in.world_position.xyz + vec3<f32>(0.0, 0.02, 0.0),
            normalize(vec3<f32>(mirrored.x, max(mirrored.y, 0.01), mirrored.z)),
            i32(water.optics.w),
            dither,
        );
    }
    pbr_input.specular_occlusion = mix(0.08, 1.0, sky_open * sky_open)
        * mix(0.3, 1.0, bank)
        * (1.0 - mirror.a);
    var own = apply_pbr_lighting(pbr_input).rgb;
    own += mirror.rgb * (mirror.a * fresnel * (1.0 - foam));
    own *= shore;

    // What comes through: all of it at the waterline, Fresnel's and the
    // water's share of it in the depth, none of it under foam.
    let through = mix(vec3<f32>(1.0), transmittance * (1.0 - fresnel), shore) * (1.0 - foam);
    let lit_bed = scene * (1.0 + caustics) * wet_line;

    var color = own;
    @if(DISTANCE_FOG) {
        // The frame behind the water has its fog already. Fog is affine in
        // the colour, so fogging black gives what it adds, and the share
        // seen through takes that back.
        let fogged = apply_fog(fog, vec4<f32>(own, 1.0), in.world_position.xyz, view.world_position.xyz, in.position.xy).rgb;
        let fog_only = apply_fog(fog, vec4<f32>(0.0, 0.0, 0.0, 1.0), in.world_position.xyz, view.world_position.xyz, in.position.xy).rgb;
        let seen = select(vec3<f32>(0.0), through, seen_through);
        color = max(fogged - fog_only * seen, vec3<f32>(0.0));
    }
    var alpha = 1.0;
    if seen_through {
        color += lit_bed * through;
    } else {
        // No copy of the frame: blend over it by what does not come through.
        alpha = 1.0 - dot(through, vec3<f32>(0.2126, 0.7152, 0.0722));
    }
    return main_pass_post_lighting_processing(pbr_input, vec4<f32>(color, alpha));
}
