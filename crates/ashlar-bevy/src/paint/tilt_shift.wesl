// Tilt shift: a band of the frame stays sharp and the rest is blurred more
// the further it is from the band, as a miniature photographed close up.
// Ported from the owner's `cozy-trains` camera filters.

struct FullscreenVertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// Keep in step with `AshlarTiltShift` in paint.rs.
struct AshlarTiltShift {
    focus_center: f32,
    band_width: f32,
    blur_strength: f32,
    falloff: f32,
    rotation: f32,
    pad: vec3<f32>,
};

@group(0) @binding(0) var screen_texture: texture_2d<f32>;
@group(0) @binding(1) var screen_sampler: sampler;
@group(0) @binding(2) var<uniform> tilt: AshlarTiltShift;

fn sigma_at(uv: vec2<f32>) -> f32 {
    let centred = uv - vec2<f32>(0.5);
    let across = -sin(tilt.rotation) * centred.x + cos(tilt.rotation) * centred.y + 0.5;
    let half_band = tilt.band_width * 0.5;
    let outside = max(abs(across - tilt.focus_center) - half_band, 0.0);
    let furthest = max(tilt.focus_center - half_band, 1.0 - tilt.focus_center - half_band);
    let t = clamp(outside / max(furthest, 0.001), 0.0, 1.0);
    return tilt.blur_strength * pow(t, 1.0 / tilt.falloff);
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(screen_texture));
    let sigma = sigma_at(in.uv);
    if sigma < 0.5 {
        return textureSampleLevel(screen_texture, screen_sampler, in.uv, 0.0);
    }
    let radius = min(i32(ceil(sigma * 3.0)), 24);
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    // A cross of samples, across and down, as the owner's filter takes.
    for (var x = -radius; x <= radius; x++) {
        let uv = clamp(in.uv + vec2<f32>(f32(x), 0.0) * texel, vec2<f32>(0.0), vec2<f32>(1.0));
        let w = exp(-f32(x * x) / (2.0 * sigma * sigma));
        sum += textureSampleLevel(screen_texture, screen_sampler, uv, 0.0) * w;
        total += w;
    }
    for (var y = -radius; y <= radius; y++) {
        if y == 0 {
            continue;
        }
        let uv = clamp(in.uv + vec2<f32>(0.0, f32(y)) * texel, vec2<f32>(0.0), vec2<f32>(1.0));
        let w = exp(-f32(y * y) / (2.0 * sigma * sigma));
        sum += textureSampleLevel(screen_texture, screen_sampler, uv, 0.0) * w;
        total += w;
    }
    return sum / max(total, 1.0e-6);
}
