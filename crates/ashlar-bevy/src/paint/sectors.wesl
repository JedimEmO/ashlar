// Oil paint in one pass: the classic Kuwahara filter, four quadrants or
// eight overlapping boxes with Gaussian weights, the flattest one winning.
// Ported from the owner's `cozy-trains` camera filters.

struct FullscreenVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// Keep in step with `PaintUniform` in paint.rs.
struct AshlarPaint {
    radius: u32,
    sectors: u32,
    sigma: f32,
    intensity: f32,
    sharpness: f32,
    hardness: f32,
    zeta: f32,
    near: f32,
    near_scale: f32,
    camera_near: f32,
    pad_a: f32,
    pad_b: f32,
};

@group(0) @binding(0) var screen_texture: texture_2d<f32>;
@group(0) @binding(1) var screen_sampler: sampler;
@group(0) @binding(2) var<uniform> paint: AshlarPaint;

const LUMINANCE: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

// The mean colour of a box of offsets, and its variance in w.
fn stats(uv: vec2<f32>, texel: vec2<f32>, low: vec2<i32>, high: vec2<i32>) -> vec4<f32> {
    var sum = vec3<f32>(0.0);
    var square = vec3<f32>(0.0);
    var total = 0.0;
    for (var y = low.y; y <= high.y; y++) {
        for (var x = low.x; x <= high.x; x++) {
            let p = vec2<f32>(f32(x), f32(y));
            let colour = textureSampleLevel(screen_texture, screen_sampler, uv + p * texel, 0.0).rgb;
            var w = 1.0;
            if paint.sigma > 0.0 {
                w = exp(-dot(p, p) / (2.0 * paint.sigma * paint.sigma));
            }
            sum += colour * w;
            square += colour * colour * w;
            total += w;
        }
    }
    let mean = sum / max(total, 1.0e-6);
    let variance = square / max(total, 1.0e-6) - mean * mean;
    return vec4<f32>(mean, dot(variance, LUMINANCE));
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(screen_texture));
    let original = textureSampleLevel(screen_texture, screen_sampler, in.uv, 0.0).rgb;
    let k = i32(paint.radius);
    let h = k / 2;
    var boxes: array<vec4<i32>, 8>;
    boxes[0] = vec4<i32>(-k, -k, 0, 0);
    boxes[1] = vec4<i32>(0, -k, k, 0);
    boxes[2] = vec4<i32>(-k, 0, 0, k);
    boxes[3] = vec4<i32>(0, 0, k, k);
    boxes[4] = vec4<i32>(-k, -h, 0, h);
    boxes[5] = vec4<i32>(0, -h, k, h);
    boxes[6] = vec4<i32>(-h, -k, h, 0);
    boxes[7] = vec4<i32>(-h, 0, h, k);
    let count = select(4, 8, paint.sectors >= 8u);
    var best = stats(in.uv, texel, boxes[0].xy, boxes[0].zw);
    for (var i = 1; i < count; i++) {
        let s = stats(in.uv, texel, boxes[i].xy, boxes[i].zw);
        if s.w < best.w {
            best = s;
        }
    }
    return vec4<f32>(mix(original, best.rgb, paint.intensity), 1.0);
}
