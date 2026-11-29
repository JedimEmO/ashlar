// A sketchy outline: Sobel edges of the frame's luminance, with a threshold
// that wanders by a noise and a tinted, multiplied line. Ported from the
// owner's `cozy-trains` camera filters.
//
// `fragment_prepass` also draws an edge where the depth or the normal
// prepass jumps, so a silhouette is drawn where both sides are one colour.

struct FullscreenVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// Keep in step with `AshlarOutline` in paint.rs.
struct AshlarOutline {
    threshold: f32,
    noise_scale: f32,
    noise_strength: f32,
    thickness: f32,
    tint: vec3<f32>,
    intensity: f32,
    depth: f32,
    depth_step: f32,
    normal: f32,
    normal_step: f32,
    near: f32,
};

@group(0) @binding(0) var screen_texture: texture_2d<f32>;
@group(0) @binding(1) var screen_sampler: sampler;
@group(0) @binding(2) var<uniform> outline: AshlarOutline;
@group(0) @binding(3) var depth_texture: texture_depth_2d;
@group(0) @binding(4) var normal_texture: texture_2d<f32>;

const LUMINANCE: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

fn hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash21(i), hash21(i + vec2<f32>(1.0, 0.0)), u.x),
        mix(hash21(i + vec2<f32>(0.0, 1.0)), hash21(i + vec2<f32>(1.0, 1.0)), u.x),
        u.y,
    );
}

fn fbm(p: vec2<f32>) -> f32 {
    var value = 0.0;
    var amplitude = 0.5;
    var frequency = 1.0;
    for (var i = 0; i < 3; i++) {
        value += amplitude * value_noise(p * frequency);
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    return value;
}

fn luminance_at(uv: vec2<f32>) -> f32 {
    return dot(textureSampleLevel(screen_texture, screen_sampler, uv, 0.0).rgb, LUMINANCE);
}

// The owner's edge: the Sobel gradient against a threshold the noise moves.
fn luminance_edge(uv: vec2<f32>, texel: vec2<f32>) -> f32 {
    let s00 = luminance_at(uv + vec2<f32>(-1.0, -1.0) * texel);
    let s01 = luminance_at(uv + vec2<f32>(0.0, -1.0) * texel);
    let s02 = luminance_at(uv + vec2<f32>(1.0, -1.0) * texel);
    let s10 = luminance_at(uv + vec2<f32>(-1.0, 0.0) * texel);
    let s12 = luminance_at(uv + vec2<f32>(1.0, 0.0) * texel);
    let s20 = luminance_at(uv + vec2<f32>(-1.0, 1.0) * texel);
    let s21 = luminance_at(uv + vec2<f32>(0.0, 1.0) * texel);
    let s22 = luminance_at(uv + vec2<f32>(1.0, 1.0) * texel);
    let gx = -s00 + s02 - 2.0 * s10 + 2.0 * s12 - s20 + s22;
    let gy = -s00 - 2.0 * s01 - s02 + s20 + 2.0 * s21 + s22;
    let gradient = sqrt(gx * gx + gy * gy);
    let wander = (fbm(uv * outline.noise_scale) - 0.5) * 2.0 * outline.noise_strength;
    let threshold = outline.threshold * (1.0 + wander);
    let thickness = outline.thickness * (0.5 + gradient * 0.5);
    return smoothstep(threshold * 0.8, threshold, gradient * thickness);
}

// Draws the line, tinted and multiplied, as the owner's does.
fn ink(uv: vec2<f32>, edge: f32) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(screen_texture));
    let colour = textureSampleLevel(screen_texture, screen_sampler, uv, 0.0).rgb;
    let grain = hash21(uv * size * 0.5);
    let e = clamp(edge * (0.9 + grain * 0.1), 0.0, 1.0);
    return vec4<f32>(mix(colour, colour * outline.tint, e * outline.intensity), 1.0);
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(screen_texture));
    return ink(in.uv, luminance_edge(in.uv, texel));
}

// The view distance at a pixel from reverse-Z depth; `near` is the camera's.
fn distance_at(p: vec2<i32>, size: vec2<i32>) -> f32 {
    let d = textureLoad(depth_texture, clamp(p, vec2<i32>(0), size - 1), 0);
    return outline.near / max(d, 1.0e-7);
}

// An edge where the depth steps by more than `depth_step` of the distance,
// or the normal turns by more than `normal_step` (one less the cosine). The
// noise moves the steps as it moves the luminance threshold.
fn prepass_edge(uv: vec2<f32>) -> f32 {
    let size = vec2<i32>(textureDimensions(depth_texture));
    let p = vec2<i32>(uv * vec2<f32>(size));
    let z = distance_at(p, size);
    let n = textureLoad(normal_texture, clamp(p, vec2<i32>(0), size - 1), 0).xyz * 2.0 - 1.0;
    let wander = 1.0 + (fbm(uv * outline.noise_scale) - 0.5) * 2.0 * outline.noise_strength;
    var depth_step = 0.0;
    var normal_turn = 0.0;
    let offsets = array<vec2<i32>, 4>(
        vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1),
    );
    for (var i = 0; i < 4; i++) {
        let q = p + offsets[i] * i32(max(round(outline.thickness), 1.0));
        let zq = distance_at(q, size);
        depth_step = max(depth_step, (zq - z) / min(z, zq));
        let nq = textureLoad(normal_texture, clamp(q, vec2<i32>(0), size - 1), 0).xyz * 2.0 - 1.0;
        normal_turn = max(normal_turn, 1.0 - dot(n, nq));
    }
    let silhouette = smoothstep(outline.depth_step * wander, 2.0 * outline.depth_step * wander, depth_step);
    let crease = smoothstep(outline.normal_step * wander, 2.0 * outline.normal_step * wander, normal_turn);
    return max(silhouette * outline.depth, crease * outline.normal);
}

@fragment
fn fragment_prepass(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(screen_texture));
    let edge = max(luminance_edge(in.uv, texel), prepass_edge(in.uv));
    return ink(in.uv, edge);
}
