// Oil paint, pass 1 of 4: the structure tensor of the frame's luminance.
//
// Sobel gradients over the 3x3 neighbourhood, written as (gx*gx, gy*gy,
// gx*gy). Ported from the owner's `cozy-trains` camera filters.

struct FullscreenVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@group(0) @binding(0) var screen_texture: texture_2d<f32>;
@group(0) @binding(1) var screen_sampler: sampler;

const LUMINANCE: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

fn luminance_at(uv: vec2<f32>) -> f32 {
    return dot(textureSampleLevel(screen_texture, screen_sampler, uv, 0.0).rgb, LUMINANCE);
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(screen_texture));
    let s00 = luminance_at(in.uv + vec2<f32>(-1.0, -1.0) * texel);
    let s01 = luminance_at(in.uv + vec2<f32>(0.0, -1.0) * texel);
    let s02 = luminance_at(in.uv + vec2<f32>(1.0, -1.0) * texel);
    let s10 = luminance_at(in.uv + vec2<f32>(-1.0, 0.0) * texel);
    let s12 = luminance_at(in.uv + vec2<f32>(1.0, 0.0) * texel);
    let s20 = luminance_at(in.uv + vec2<f32>(-1.0, 1.0) * texel);
    let s21 = luminance_at(in.uv + vec2<f32>(0.0, 1.0) * texel);
    let s22 = luminance_at(in.uv + vec2<f32>(1.0, 1.0) * texel);
    let gx = -s00 + s02 - 2.0 * s10 + 2.0 * s12 - s20 + s22;
    let gy = -s00 - 2.0 * s01 - s02 + s20 + 2.0 * s21 + s22;
    return vec4<f32>(gx * gx, gy * gy, gx * gy, 1.0);
}
