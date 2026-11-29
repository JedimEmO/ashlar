// Oil paint, passes 2 and 3 of 4: a separable Gaussian blur of the structure
// tensor, once across and once down. Ported from the owner's `cozy-trains`
// camera filters.

struct FullscreenVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

struct PaintBlur {
    // (1, 0) across, (0, 1) down.
    direction: vec2<f32>,
    sigma: f32,
    pad: f32,
};

@group(0) @binding(0) var input_texture: texture_2d<f32>;
@group(0) @binding(1) var input_sampler: sampler;
@group(0) @binding(2) var<uniform> blur: PaintBlur;

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(input_texture));
    let radius = i32(ceil(blur.sigma * 3.0));
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var i = -radius; i <= radius; i++) {
        let uv = clamp(in.uv + f32(i) * blur.direction * texel, vec2<f32>(0.0), vec2<f32>(1.0));
        let weight = exp(-f32(i * i) / (2.0 * blur.sigma * blur.sigma));
        sum += textureSampleLevel(input_texture, input_sampler, uv, 0.0) * weight;
        total += weight;
    }
    return sum / max(total, 1.0e-6);
}
