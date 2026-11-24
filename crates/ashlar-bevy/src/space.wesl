
// Ten rows, written by `AshlarSpaceUniform::from_space` in `space.rs`.
import bevy_pbr::{
    render::mesh_functions,
    render::mesh_view_bindings::view,
};
import bevy_render::view::View;
@if(PREPASS_FRAGMENT) import bevy_pbr::prepass::io::FragmentOutput;
@if(PREPASS_FRAGMENT && MOTION_VECTOR_PREPASS) import bevy_pbr::prepass::bindings::previous_view_uniforms;

struct AshlarSpaceUniform {
    // xyz = unit direction to the sun, w = its angular radius, rad
    sun: vec4<f32>,
    // xyz = linear tint, w = the disc's luminance, cd/m²
    sun_tint: vec4<f32>,
    // x = share of star cells lit, y = the brightest star, cd/m²,
    // z = the band's strength, w = the seed's bits
    stars: vec4<f32>,
    // xyz = unit normal of the band's great circle, w = 1 with a planet
    galaxy: vec4<f32>,
    // xyz = unit direction to the planet's centre, w = its angular radius, rad
    planet_a: vec4<f32>,
    // xyz = ocean, w = day-side luminance at albedo 1, cd/m²
    planet_b: vec4<f32>,
    // xyz = land, w = land's share
    planet_c: vec4<f32>,
    // xyz = ice, w = cloud cover
    planet_d: vec4<f32>,
    // xyz = the atmosphere's rim colour, w = night lights
    planet_e: vec4<f32>,
    // xyz = the spin axis, w = the turn about it, rad
    planet_f: vec4<f32>,
};

@if(!PREPASS_PIPELINE) @group(constants::MATERIAL_BIND_GROUP) @binding(0)
var<uniform> space: AshlarSpaceUniform;

// dome: begin
struct Vertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
};

struct SkyVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) local_ray: vec3<f32>,
};

@vertex
fn vertex(in: Vertex) -> SkyVertexOutput {
    var out: SkyVertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(in.instance_index);
    // Rotate sphere direction without camera-relative translation drift, then pin
    // directly onto the camera position and project to the reversed-Z far plane (z = 0).
    let world_offset = (world_from_local * vec4<f32>(in.position, 0.0)).xyz;
    out.local_ray = world_offset;
    let centered_world = view.world_position + world_offset;
    let clip = view.clip_from_world * vec4<f32>(centered_world, 1.0);
    // Reversed-Z infinite horizon: z = 0.0 sits behind every finite opaque depth (> 0.0)
    // and passes GreaterEqual against the cleared depth buffer (0.0).
    out.position = vec4<f32>(clip.xy, 0.0, clip.w);
    return out;
}

// The dome in the prepass writes no depth, so SSAO and water still read an
// infinite sky, but it writes how the sky moved: a direction has no position,
// so its motion is the camera's turn alone, this frame's unjittered projection
// of the direction against the previous frame's. A temporal filter then takes
// the sky's history from where the sky was, not from where the dome's pixel
// was. Its normal is zero, as the cleared target is. A depth-only prepass has
// no fragment stage at all.
@if(PREPASS_PIPELINE && PREPASS_FRAGMENT) @fragment
fn fragment(in: SkyVertexOutput) -> FragmentOutput {
    var out: FragmentOutput;
    @if(NORMAL_PREPASS) out.normal = vec4<f32>(0.0);
    @if(MOTION_VECTOR_PREPASS) let dir = vec4<f32>(normalize(in.local_ray), 0.0);
    @if(MOTION_VECTOR_PREPASS) let now = view.unjittered_clip_from_world * dir;
    @if(MOTION_VECTOR_PREPASS) let before = previous_view_uniforms.clip_from_world * dir;
    // A direction behind the previous frame's eye has no place on its screen;
    // it is far outside the history whichever way it is clipped.
    @if(MOTION_VECTOR_PREPASS) let before_w = select(-1e-4, 1e-4, before.w >= 0.0);
    @if(MOTION_VECTOR_PREPASS) let before_safe = select(before_w, before.w, abs(before.w) > 1e-4);
    @if(MOTION_VECTOR_PREPASS) out.motion_vector = (now.xy / now.w - before.xy / before_safe) * vec2<f32>(0.5, -0.5);
    return out;
}
// dome: end

// Star cells along a cube face's side.
@if(!PREPASS_PIPELINE) const CELLS: f32 = 260.0;

@if(!PREPASS_PIPELINE) fn pcg(v: u32) -> u32 {
    let state = v * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

// A hash in [0, 1).
@if(!PREPASS_PIPELINE) fn unit(h: u32) -> f32 {
    return f32(h & 0x00ffffffu) * (1.0 / 16777216.0);
}

// The cube face a direction leaves through, and where on it, in [-1, 1].
@if(!PREPASS_PIPELINE) fn face_of(d: vec3<f32>) -> vec3<f32> {
    let a = abs(d);
    if a.x >= a.y && a.x >= a.z {
        return vec3<f32>(select(1.0, 0.0, d.x > 0.0), d.z / a.x, d.y / a.x);
    }
    if a.y >= a.z {
        return vec3<f32>(select(3.0, 2.0, d.y > 0.0), d.x / a.y, d.z / a.y);
    }
    return vec3<f32>(select(5.0, 4.0, d.z > 0.0), d.x / a.z, d.y / a.z);
}

// The direction, not unit, through `uv` of `face`; `face_of` undone.
@if(!PREPASS_PIPELINE) fn face_ray(face: u32, uv: vec2<f32>) -> vec3<f32> {
    let side = select(-1.0, 1.0, face % 2u == 0u);
    if face < 2u {
        return vec3<f32>(side, uv.y, uv.x);
    }
    if face < 4u {
        return vec3<f32>(uv.x, side, uv.y);
    }
    return vec3<f32>(uv.x, uv.y, side);
}

// A star's colour from its temperature, cool red through white to blue.
@if(!PREPASS_PIPELINE) fn star_colour(t: f32) -> vec3<f32> {
    let warm = vec3<f32>(1.0, 0.62, 0.36);
    let white = vec3<f32>(1.0, 0.95, 0.90);
    let cool = vec3<f32>(0.70, 0.80, 1.0);
    return select(mix(white, cool, (t - 0.55) / 0.45), mix(warm, white, t / 0.55), t < 0.55);
}

// The radians a pixel covers at the middle of the view.
@if(!PREPASS_PIPELINE) fn pixel_angle() -> f32 {
    return 2.0 / max(view.clip_from_view[1][1] * view.viewport.w, 1.0);
}

// Every star whose spot reaches `d`: the cell `d` falls in and its eight
// neighbours on the same face. A spot is never under a pixel.
@if(!PREPASS_PIPELINE) fn starfield(d: vec3<f32>, seed: u32) -> vec3<f32> {
    let share = space.stars.x;
    if share <= 0.0 {
        return vec3<f32>(0.0);
    }
    let at = face_of(d);
    let face = u32(at.x);
    let cell = floor((at.yz * 0.5 + 0.5) * CELLS);
    // A star is a point: a spot wider than its own size, because a pixel is,
    // carries the same light spread thinner, so a small frame does not glow.
    let smallest = 0.06 * 2.0 / CELLS;
    let radius = max(0.8 * pixel_angle(), smallest);
    let spread = (smallest / radius) * (smallest / radius);
    var sum = vec3<f32>(0.0);
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let c = cell + vec2<f32>(f32(dx), f32(dy));
            if any(c < vec2<f32>(0.0)) || any(c >= vec2<f32>(CELLS)) {
                continue;
            }
            let index = (face * 260u + u32(c.y)) * 260u + u32(c.x);
            let h = pcg(index ^ pcg(seed + 0x9e3779b9u));
            if unit(h) >= share {
                continue;
            }
            let h2 = pcg(h);
            let h3 = pcg(h2);
            let h4 = pcg(h3);
            let h5 = pcg(h4);
            let offset = vec2<f32>(unit(h2), unit(h3)) * 0.6 + 0.2;
            let centre = normalize(face_ray(face, (c + offset) / CELLS * 2.0 - 1.0));
            let off = length(cross(d, centre));
            if dot(d, centre) <= 0.0 || off > radius * 2.0 {
                continue;
            }
            let x = off / radius;
            let spot = exp(-2.0 * x * x);
            sum += star_colour(unit(h5)) * pow(unit(h4), 8.0) * spot;
        }
    }
    return sum * space.stars.y * spread;
}

@if(!PREPASS_PIPELINE) fn lattice(p: vec3<i32>, seed: u32) -> f32 {
    let h = pcg(u32(p.x) ^ pcg(u32(p.y) ^ pcg(u32(p.z) ^ seed)));
    return unit(h);
}

// Value noise in [0, 1], C2-smooth across its lattice.
@if(!PREPASS_PIPELINE) fn noise3(p: vec3<f32>, seed: u32) -> f32 {
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let x00 = mix(lattice(i, seed), lattice(i + vec3<i32>(1, 0, 0), seed), u.x);
    let x10 = mix(lattice(i + vec3<i32>(0, 1, 0), seed), lattice(i + vec3<i32>(1, 1, 0), seed), u.x);
    let x01 = mix(lattice(i + vec3<i32>(0, 0, 1), seed), lattice(i + vec3<i32>(1, 0, 1), seed), u.x);
    let x11 = mix(lattice(i + vec3<i32>(0, 1, 1), seed), lattice(i + vec3<i32>(1, 1, 1), seed), u.x);
    return mix(mix(x00, x10, u.y), mix(x01, x11, u.y), u.z);
}

@if(!PREPASS_PIPELINE) fn fbm3(p_in: vec3<f32>, octaves: i32, seed: u32) -> f32 {
    var p = p_in;
    var sum = 0.0;
    var amp = 0.5;
    var norm = 0.0;
    for (var i = 0; i < octaves; i++) {
        sum += noise3(p, seed + u32(i) * 131u) * amp;
        norm += amp;
        p = p * 2.03 + vec3<f32>(17.1, 5.3, 11.7);
        amp *= 0.5;
    }
    return sum / norm;
}

// The galactic band: a great circle of faint light with dust lanes in it.
@if(!PREPASS_PIPELINE) fn galaxy_band(d: vec3<f32>, seed: u32) -> vec3<f32> {
    let strength = space.stars.z;
    if strength <= 0.0 {
        return vec3<f32>(0.0);
    }
    let pole = normalize(space.galaxy.xyz);
    let across = dot(d, pole);
    let band = exp(-across * across / 0.012);
    if band < 1e-3 {
        return vec3<f32>(0.0);
    }
    let clouds = fbm3(d * 7.0, 4, seed + 7u);
    let dust = smoothstep(0.38, 0.62, fbm3(d * 13.0 + vec3<f32>(3.1), 4, seed + 19u));
    let glow = band * (0.35 + 0.9 * clouds) * (1.0 - 0.75 * dust * band);
    return vec3<f32>(1.0, 0.93, 0.84) * glow * 0.04 * space.stars.y * strength;
}

// The sun: a limb-darkened disc and the glare round it.
@if(!PREPASS_PIPELINE) fn sun_disc(d: vec3<f32>) -> vec3<f32> {
    let sun = normalize(space.sun.xyz);
    let radius = space.sun.w;
    let c = dot(d, sun);
    let off = acos(clamp(c, -1.0, 1.0));
    let edge = max(pixel_angle(), 1e-5);
    let inside = clamp((radius - off) / edge + 0.5, 0.0, 1.0);
    let mu = sqrt(clamp(1.0 - (off / max(radius, 1e-6)) * (off / max(radius, 1e-6)), 0.0, 1.0));
    let limb = 0.4 + 0.6 * mu;
    let k = max(c, 0.0);
    let glare = pow(k, 2000.0) * 0.02 + pow(k, 40.0) * 0.0004;
    return space.sun_tint.xyz * space.sun_tint.w * (inside * limb + glare);
}

// `v` turned by `angle` about the unit `axis`.
@if(!PREPASS_PIPELINE) fn turned(v: vec3<f32>, axis: vec3<f32>, angle: f32) -> vec3<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return v * c + cross(axis, v) * s + axis * dot(axis, v) * (1.0 - c);
}

// What the planet's surface sends at the unit normal `n` toward `-d`:
// radiance, and how much of it is lit by the sun.
@if(!PREPASS_PIPELINE) fn planet_surface(n: vec3<f32>, d: vec3<f32>, seed: u32) -> vec4<f32> {
    let sun = normalize(space.sun.xyz);
    let pole = normalize(space.planet_f.xyz);
    let luminance = space.planet_b.w;
    let nn = turned(n, pole, space.planet_f.w);
    let lat = asin(clamp(dot(n, pole), -1.0, 1.0));
    let share = clamp(space.planet_c.w, 0.0, 1.0);
    let continents = fbm3(nn * 2.2 + vec3<f32>(5.0), 6, seed + 101u);
    let threshold = 0.5 + (0.5 - share) * 0.35;
    let land = smoothstep(threshold - 0.012, threshold + 0.012, continents);
    let relief = fbm3(nn * 9.0, 5, seed + 211u);
    // Forest and steppe in the wetter lands, desert in the dry, mountains
    // pale: the land's colour is its mean.
    let wet = smoothstep(0.4, 0.62, fbm3(nn * 4.0 + vec3<f32>(2.0), 4, seed + 251u));
    let green = space.planet_c.xyz * vec3<f32>(0.45, 0.75, 0.40);
    let dry = space.planet_c.xyz * vec3<f32>(1.35, 1.15, 0.95);
    let peaks = smoothstep(0.62, 0.75, relief);
    let ground = mix(mix(dry, green, wet), space.planet_c.xyz * 1.6, peaks * 0.5) * (0.7 + 0.6 * relief);
    let shallow = smoothstep(threshold - 0.06, threshold, continents) * (1.0 - land);
    let sea = space.planet_b.xyz * (1.0 + 0.8 * shallow);
    let polar = abs(lat) + (fbm3(nn * 6.0, 3, seed + 307u) - 0.5) * 0.12;
    let ice = smoothstep(1.17, 1.25, polar);
    var albedo = mix(mix(sea, ground, land), space.planet_d.xyz, ice);
    let warp = fbm3(nn * 3.0 + vec3<f32>(11.0), 4, seed + 401u);
    let swirl = fbm3(nn * 4.5 + vec3<f32>(warp * 2.2), 6, seed + 503u);
    // Streets of small cloud along the large systems' edges.
    let fine = fbm3(nn * 22.0 + vec3<f32>(warp * 4.0), 4, seed + 557u);
    let cover = clamp(space.planet_d.w, 0.0, 1.0);
    let body = swirl + (fine - 0.5) * 0.18;
    let cloud = smoothstep(0.6 - cover * 0.2, 0.74 - cover * 0.12, body) * min(cover * 1.6, 1.0);
    albedo = mix(albedo, vec3<f32>(0.88, 0.90, 0.93), cloud * 0.92);
    let ndl = dot(n, sun);
    let lit = smoothstep(-0.05, 0.15, ndl);
    var radiance = albedo * luminance * lit * (0.25 + 0.75 * clamp(ndl, 0.0, 1.0));
    let towards = -d;
    let glint = pow(max(dot(reflect(-sun, n), towards), 0.0), 60.0);
    radiance += vec3<f32>(1.0, 0.95, 0.85) * glint * (1.0 - land) * (1.0 - ice) * (1.0 - cloud) * lit * luminance * 0.6;
    let city = vec3<i32>(floor(nn * 90.0));
    let spark = lattice(city, seed + 601u);
    let lights = smoothstep(0.86, 0.97, spark) * land * (1.0 - ice) * (1.0 - cloud * 0.8);
    let dark = (1.0 - lit) * (1.0 - lit);
    radiance += vec3<f32>(1.0, 0.72, 0.38) * lights * dark * space.planet_e.w * luminance * 0.12;
    let rim = pow(1.0 - clamp(dot(n, towards), 0.0, 1.0), 4.0);
    radiance += space.planet_e.xyz * rim * (0.15 + lit) * luminance * 0.6;
    return vec4<f32>(radiance, lit);
}

@if(!PREPASS_PIPELINE) @fragment
fn fragment(in: SkyVertexOutput) -> @location(0) vec4<f32> {
    let d = normalize(in.local_ray);
    let seed = bitcast<u32>(space.stars.w);
    var radiance = starfield(d, seed) + galaxy_band(d, seed) + sun_disc(d);
    if space.galaxy.w > 0.5 {
        let centre = normalize(space.planet_a.xyz);
        let distance = 1.0 / sin(clamp(space.planet_a.w, 1e-3, 1.45));
        let b = dot(d, centre) * distance;
        if b > 0.0 {
            // How near the ray passes the planet's centre, in planet radii.
            let q = sqrt(max(distance * distance - b * b, 0.0));
            let k = b * b - distance * distance + 1.0;
            let t = b - sqrt(max(k, 0.0));
            let n = normalize(d * t - centre * distance);
            let pixel = pixel_angle() * distance;
            let cover = clamp((1.0 - q) / max(pixel, 1e-5) + 0.5, 0.0, 1.0);
            let sun = normalize(space.sun.xyz);
            if cover > 0.0 {
                let surface = planet_surface(n, d, seed);
                radiance = mix(radiance, surface.xyz, cover);
            }
            if q > 1.0 - pixel && q < 1.03 {
                let fall = 1.0 - clamp((q - 1.0) / 0.03, 0.0, 1.0);
                let lit = smoothstep(-0.25, 0.2, dot(n, sun));
                radiance += space.planet_e.xyz * fall * fall * (0.1 + lit) * space.planet_b.w * 0.35 * (1.0 - cover);
            }
        }
    }
    let exposed = radiance * view.exposure;
    return vec4<f32>(max(exposed, vec3<f32>(0.0)), 1.0);
}
