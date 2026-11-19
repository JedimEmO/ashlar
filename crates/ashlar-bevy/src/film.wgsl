// Film grain and a vignette for `ashlar_bevy::film::AshlarFilm`.
//
// One full-screen pass, Bevy's `FullscreenMaterial`: it reads the frame as
// drawn so far and writes it back. On an HDR camera that is before the
// tonemapper, on a camera without `Hdr` it is the tonemapped colour. Both
// effects are multiplications of the colour, so they read the same either way.
//
// The grain is a hash of the pixel's cell and the frame number, no texture, so
// a capture on a manual clock repeats. It is a share of each pixel's own value
// and fades out over the highlights, where film shows the least of it. The
// vignette is a smoothstep from `vignette_from` of the half diagonal to the
// corner, measured in pixels so it is round on any aspect.

#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput

struct AshlarFilm {
    grain: f32,
    grain_size: f32,
    vignette: f32,
    vignette_from: f32,
    frame: f32,
    pad_a: f32,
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

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let colour = textureSample(screen_texture, screen_sampler, in.uv);
    if film.grain <= 0.0 && film.vignette <= 0.0 {
        return colour;
    }
    var rgb = colour.rgb;

    if film.grain > 0.0 {
        let cell = floor(in.position.xy / max(film.grain_size, 1.0));
        let n = film_hash(vec3<u32>(
            u32(max(cell.x, 0.0)),
            u32(max(cell.y, 0.0)),
            u32(max(film.frame, 0.0)),
        ));
        let luma = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        let weight = 1.0 - smoothstep(0.6, 1.2, luma);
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
