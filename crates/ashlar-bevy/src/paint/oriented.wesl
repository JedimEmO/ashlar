// Oil paint, pass 4 of 4: the anisotropic Kuwahara filter.
//
// The kernel is an ellipse turned along the smoothed structure tensor and
// stretched by how directional it is, cut into eight sectors with
// polynomial weights; each sector's mean counts by how flat it is.
// Kyprianidis, Kang and Döllner, "Image and Video Abstraction by Anisotropic
// Kuwahara Filtering" (2009), and Kyprianidis et al. in GPU Pro (2010).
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
@group(0) @binding(1) var structure_texture: texture_2d<f32>;
@group(0) @binding(2) var screen_sampler: sampler;
@group(0) @binding(3) var<uniform> paint: AshlarPaint;
// Only `fragment_near` reads it.
@group(0) @binding(4) var depth_texture: texture_depth_2d;

const SECTORS: i32 = 8;
const ZERO_CROSSING: f32 = 0.58;
// cos and sin of each sector's centre, i * 45 degrees.
const SECTOR_COS: array<f32, 8> = array<f32, 8>(1.0, 0.70710678, 0.0, -0.70710678, -1.0, -0.70710678, 0.0, 0.70710678);
const SECTOR_SIN: array<f32, 8> = array<f32, 8>(0.0, 0.70710678, 1.0, 0.70710678, 0.0, -0.70710678, -1.0, -0.70710678);

// The tensor's orientation and how directional it is, 0 to 1.
fn orientation(tensor: vec3<f32>) -> vec2<f32> {
    let trace = tensor.x + tensor.y;
    let det = tensor.x * tensor.y - tensor.z * tensor.z;
    let root = sqrt(max(trace * trace - 4.0 * det, 0.0));
    let l1 = 0.5 * (trace + root);
    let l2 = 0.5 * (trace - root);
    let anisotropy = select((l1 - l2) / (l1 + l2 + 0.0001), 0.0, l1 + l2 < 0.0001);
    let phi = 0.5 * atan2(2.0 * tensor.z, tensor.x - tensor.y);
    return vec2<f32>(phi, anisotropy);
}

// The filtered colour at `uv`, with the kernel's radius times `scale`.
fn painted(uv: vec2<f32>, scale: f32) -> vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(screen_texture));
    let original = textureSampleLevel(screen_texture, screen_sampler, uv, 0.0).rgb;
    let o = orientation(textureSampleLevel(structure_texture, screen_sampler, uv, 0.0).xyz);
    let c = cos(o.x);
    let s = sin(o.x);
    let k = max(f32(paint.radius) * scale, 1.0);
    let a = k * clamp(1.0 + o.y, 0.1, 2.0);
    let b = k * clamp(1.0 / (1.0 + o.y), 0.1, 2.0);
    let reach = i32(paint.radius) + 1;
    let eta = (paint.zeta + 1.0) / (ZERO_CROSSING * ZERO_CROSSING);

    var mean: array<vec3<f32>, 8>;
    var square: array<vec3<f32>, 8>;
    var weight: array<f32, 8>;
    for (var i = 0; i < SECTORS; i++) {
        mean[i] = vec3<f32>(0.0);
        square[i] = vec3<f32>(0.0);
        weight[i] = 0.0;
    }
    for (var y = -reach; y <= reach; y++) {
        for (var x = -reach; x <= reach; x++) {
            let p = vec2<f32>(f32(x), f32(y));
            let turned = vec2<f32>(c * p.x + s * p.y, -s * p.x + c * p.y);
            let v = vec2<f32>(turned.x / a, turned.y / b);
            if dot(v, v) > 1.0 {
                continue;
            }
            let colour = textureSampleLevel(screen_texture, screen_sampler, uv + p * texel, 0.0).rgb;
            let radial = exp(-3.125 * dot(v, v));
            for (var i = 0; i < SECTORS; i++) {
                let lx = SECTOR_COS[i] * v.x + SECTOR_SIN[i] * v.y;
                let ly = -SECTOR_SIN[i] * v.x + SECTOR_COS[i] * v.y;
                let poly = paint.zeta - eta * ly * ly;
                if lx > 0.0 && poly > 0.0 {
                    let w = radial * poly * poly;
                    mean[i] += colour * w;
                    square[i] += colour * colour * w;
                    weight[i] += w;
                }
            }
        }
    }

    var means: array<vec3<f32>, 8>;
    var spread: array<f32, 8>;
    var least = 1000.0;
    for (var i = 0; i < SECTORS; i++) {
        if weight[i] > 0.0 {
            means[i] = mean[i] / weight[i];
            let variance = square[i] / weight[i] - means[i] * means[i];
            spread[i] = max(dot(variance, vec3<f32>(0.299, 0.587, 0.114)), 0.0);
            least = min(least, spread[i]);
        } else {
            means[i] = original;
            spread[i] = 1000.0;
        }
    }
    var sum = vec3<f32>(0.0);
    var total = 0.0;
    for (var i = 0; i < SECTORS; i++) {
        if weight[i] > 0.0 {
            let w = exp(-(spread[i] - least) * paint.sharpness * 100.0)
                * pow(weight[i], paint.hardness / 16.0);
            sum += means[i] * w;
            total += w;
        }
    }
    var filtered = original;
    if total > 0.0 {
        filtered = sum / total;
    }
    return vec4<f32>(mix(original, filtered, paint.intensity), 1.0);
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    return painted(in.uv, 1.0);
}

// The same filter with a kernel that narrows toward the camera: from all
// of its radius at `near` metres to `near_scale` of it at the camera, so a
// face close by keeps its features.
@fragment
fn fragment_near(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(depth_texture));
    let p = clamp(vec2<i32>(in.uv * vec2<f32>(size)), vec2<i32>(0), size - 1);
    let distance = paint.camera_near / max(textureLoad(depth_texture, p, 0), 1.0e-7);
    // Linear in distance, as a thing's size on screen falls with distance.
    let scale = mix(paint.near_scale, 1.0, clamp(distance / paint.near, 0.0, 1.0));
    return painted(in.uv, scale);
}
