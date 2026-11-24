// Film grain, a vignette and a colour fringe for `ashlar_bevy::film::AshlarFilm`.
//
// One full-screen pass, Bevy's `FullscreenMaterial`: it reads the frame as
// drawn so far and writes it back, after the tonemapper, so the colour is
// display-referred, 0 to 1, on any camera.
//
// The fringe moves red outward and blue inward along the line from the centre,
// by half of `fringe` of the half diagonal each at the corners, so red and blue
// part by `fringe` there. Inside half the half diagonal, which holds the whole
// middle half of the frame, they do not part at all; past it the parting grows
// with the square of the distance, as a lens's lateral colour does toward the
// edge of its field. The shift is a few pixels at most and rarely whole, and
// Bevy's sampler for this pass is nearest, so red and blue are read bilinearly
// by hand from four texels each.
//
// The grain is value noise: hashes of a lattice `grain_size` pixels apart and
// the frame number, blended smoothly, no texture, so a capture on a manual
// clock repeats. It is a share of each pixel's own value
// and fades out over the highlights, where film shows the least of it. The
// vignette is a smoothstep from `vignette_from` of the half diagonal to the
// corner, measured in pixels so it is round on any aspect.


import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

struct AshlarFilm {
    grain: f32,
    grain_size: f32,
    vignette: f32,
    vignette_from: f32,
    frame: f32,
    fringe: f32,
    pad_b: f32,
    pad_c: f32,
};

@group(0) @binding(0) var screen_texture: texture_2d<f32>;
@group(0) @binding(1) var screen_sampler: sampler;
@group(0) @binding(2) var<uniform> film: AshlarFilm;

// A uniform value in [0, 1) from three whole numbers: the pixel cell's column
// and row and the frame. Jarzynski and Olano's `pcg3d`, which is integer
// arithmetic GLSL ES 3.00 has.
fn film_hash(p: vec3<u32>) -> f32 {
    var v = p * 1664525u + vec3<u32>(1013904223u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v = v ^ (v >> vec3<u32>(16u));
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return f32(v.x >> 8u) / 16777216.0;
}

// The frame at a point in pixels, read bilinearly from the four texels around
// it and clamped to the frame's edge.
fn film_bilinear(at: vec2<f32>, size: vec2<i32>) -> vec4<f32> {
    let p = at - vec2<f32>(0.5);
    let base = floor(p);
    let t = p - base;
    let top = size - vec2<i32>(1);
    let a = clamp(vec2<i32>(base), vec2<i32>(0), top);
    let b = clamp(vec2<i32>(base) + vec2<i32>(1, 0), vec2<i32>(0), top);
    let c = clamp(vec2<i32>(base) + vec2<i32>(0, 1), vec2<i32>(0), top);
    let d = clamp(vec2<i32>(base) + vec2<i32>(1, 1), vec2<i32>(0), top);
    let upper = mix(textureLoad(screen_texture, a, 0), textureLoad(screen_texture, b, 0), t.x);
    let lower = mix(textureLoad(screen_texture, c, 0), textureLoad(screen_texture, d, 0), t.x);
    return mix(upper, lower, t.y);
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let colour = textureSample(screen_texture, screen_sampler, in.uv);
    if film.grain <= 0.0 && film.vignette <= 0.0 && film.fringe <= 0.0 {
        return colour;
    }
    var rgb = colour.rgb;

    if film.fringe > 0.0 {
        let size = vec2<i32>(textureDimensions(screen_texture));
        let half_size = vec2<f32>(size) * 0.5;
        let half_diagonal = max(length(half_size), 1.0);
        let from_centre = in.position.xy - half_size;
        let r = length(from_centre) / half_diagonal;
        // 0 inside half the half diagonal, 1 at the corners.
        let edge = clamp(2.0 * r - 1.0, 0.0, 1.0);
        // Half the parting each way, in pixels, along the radius.
        let shift = from_centre * (0.5 * film.fringe * edge * edge / max(r, 1e-6));
        rgb.r = film_bilinear(in.position.xy + shift, size).r;
        rgb.b = film_bilinear(in.position.xy - shift, size).b;
    }

    if film.grain > 0.0 {
        // Value noise: a hash at each corner of a lattice `grain_size` pixels
        // apart, blended smoothly between them, so a grain has no square edge
        // and a size that is not a whole number of pixels lays no grid of one-
        // and two-pixel cells over the frame. Divided by 0.743, the share of
        // its spread the blend keeps, so `grain` means what it did.
        let at = in.position.xy / max(film.grain_size, 1.0) + vec2<f32>(1.0);
        let cell = floor(at);
        let t = at - cell;
        let s = t * t * (vec2<f32>(3.0) - 2.0 * t);
        let c = vec2<u32>(cell);
        let frame = u32(max(film.frame, 0.0));
        let n00 = film_hash(vec3<u32>(c.x, c.y, frame));
        let n10 = film_hash(vec3<u32>(c.x + 1u, c.y, frame));
        let n01 = film_hash(vec3<u32>(c.x, c.y + 1u, frame));
        let n11 = film_hash(vec3<u32>(c.x + 1u, c.y + 1u, frame));
        let blended = mix(mix(n00, n10, s.x), mix(n01, n11, s.x), s.y);
        let n = 0.5 + (blended - 0.5) / 0.743;
        let luma = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        // Display-referred, so white is 1.0 and nothing is brighter.
        let weight = 1.0 - smoothstep(0.55, 1.0, luma);
        rgb = rgb * (1.0 + film.grain * (n - 0.5) * 2.0 * weight);
    }

    if film.vignette > 0.0 {
        let half_size = vec2<f32>(textureDimensions(screen_texture)) * 0.5;
        let r = length(in.position.xy - half_size) / max(length(half_size), 1.0);
        let start = clamp(film.vignette_from, 0.0, 0.999);
        rgb = rgb * (1.0 - clamp(film.vignette, 0.0, 1.0) * smoothstep(start, 1.0, r));
    }

    return vec4<f32>(max(rgb, vec3<f32>(0.0)), colour.a);
}
