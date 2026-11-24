
import bevy_pbr::{
    render::mesh_functions,
    render::mesh_view_bindings::view,
};
import bevy_render::view::View;
@if(PREPASS_FRAGMENT) import bevy_pbr::prepass::io::FragmentOutput;
@if(PREPASS_FRAGMENT && MOTION_VECTOR_PREPASS) import bevy_pbr::prepass::bindings::previous_view_uniforms;

struct AshlarSkyUniform {
    // xyz = unit sun direction (world space), w = solar elevation (radians)
    sun_dir: vec4<f32>,
    // xyz = unit active key direction (sun by day, moon by night), w = effective overcast [0..1]
    body_dir: vec4<f32>,
    // xyz = zenith linear HDR colour, w = haze [0..1]
    zenith: vec4<f32>,
    // xyz = anti-solar horizon linear HDR colour, w = golden_t [0..1]
    horizon: vec4<f32>,
    // xyz = solar-azimuth horizon glow linear HDR colour, w = night_t [0..1]
    solar_glow: vec4<f32>,
    // xyz = active disc/aureole tint, w = star_intensity
    body_tint: vec4<f32>,
    // xy = wind-scrolled cloud UV offset, z = time seconds, w = cloud_contrast
    clouds: vec4<f32>,
};

// The prepass reads nothing of the sky's, and a depth-only prepass binds an
// empty material group.
@if(!PREPASS_PIPELINE) @group(constants::MATERIAL_BIND_GROUP) @binding(0)
var<uniform> sky: AshlarSkyUniform;

// The exposure the palette's colours are written for: Bevy's default camera,
// EV100 9.7, which is `1 / (2^9.7 * 1.2)`. At that exposure a colour of the
// palette is the colour on screen. The dome is drawn at the palette's colour
// times the view's exposure over this one, so a camera that is stopped down
// darkens the sky by what it darkens every lit surface under it.
// `environment.rs` holds the number against Bevy's own.
const SKY_AUTHORED_EXPOSURE: f32 = 0.00100191;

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

@if(!PREPASS_PIPELINE) fn sky_grad2(cell: vec2<i32>) -> vec2<f32> {
    var n = (u32(cell.x) * 1597334677u) ^ (u32(cell.y) * 3812015801u);
    n = (n ^ (n >> 15u)) * 2246822519u;
    n = n ^ (n >> 13u);
    let angle = f32(n & 65535u) * (6.2831853 / 65536.0);
    return vec2<f32>(cos(angle), sin(angle));
}

@if(!PREPASS_PIPELINE) fn sky_noise2(p: vec2<f32>) -> f32 {
    let i0 = vec2<i32>(floor(p));
    let f = fract(p);
    // Quintic C2 Perlin curve eliminates every trace of grid-cell derivative creases.
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let g00 = dot(sky_grad2(i0), f);
    let g10 = dot(sky_grad2(i0 + vec2<i32>(1, 0)), f - vec2<f32>(1.0, 0.0));
    let g01 = dot(sky_grad2(i0 + vec2<i32>(0, 1)), f - vec2<f32>(0.0, 1.0));
    let g11 = dot(sky_grad2(i0 + vec2<i32>(1, 1)), f - vec2<f32>(1.0, 1.0));
    return mix(mix(g00, g10, u.x), mix(g01, g11, u.x), u.y) * 0.72 + 0.5;
}

@if(!PREPASS_PIPELINE) fn sky_fbm_base(uv_in: vec2<f32>) -> f32 {
    var uv = uv_in;
    var sum = 0.0;
    var amp = 0.52;
    let rot = mat2x2<f32>(0.80, -0.60, 0.60, 0.80);
    for (var i = 0; i < 5; i = i + 1) {
        sum += sky_noise2(uv) * amp;
        uv = rot * uv * 2.09 + vec2<f32>(13.7, 29.3);
        amp *= 0.49;
    }
    return sum;
}

@if(!PREPASS_PIPELINE) fn sky_cloud_fbm(uv_in: vec2<f32>) -> f32 {
    // Organic wind-sheared domain warp breaks residual isotropy into natural cumulus/cirrus wisps.
    let warp = vec2<f32>(
        sky_noise2(uv_in * 0.75 + vec2<f32>(4.1, 9.7)) - 0.5,
        sky_noise2(uv_in * 0.75 + vec2<f32>(18.3, 2.9)) - 0.5,
    );
    return sky_fbm_base(uv_in * 1.35 + warp * 0.85);
}

@if(!PREPASS_PIPELINE) fn henyey_greenstein(cos_theta: f32, g: f32) -> f32 {
    let g2 = g * g;
    let denom = max(1.0 + g2 - 2.0 * g * cos_theta, 1e-4);
    return (1.0 - g2) / (12.5663706 * denom * sqrt(denom));
}

@if(!PREPASS_PIPELINE) fn sky_hash33(p: vec3<f32>) -> vec3<f32> {
    let ip = vec3<i32>(p);
    var h = vec3<u32>(
        (u32(ip.x) * 1597334677u) ^ (u32(ip.y) * 3812015801u) ^ (u32(ip.z) * 2798796415u),
        (u32(ip.x) * 2246822519u) ^ (u32(ip.y) * 3266489917u) ^ (u32(ip.z) * 668265263u),
        (u32(ip.x) * 374761393u) ^ (u32(ip.y) * 1597334677u) ^ (u32(ip.z) * 2246822519u),
    );
    h = (h ^ (h >> vec3<u32>(15u))) * 2246822519u;
    h = h ^ (h >> vec3<u32>(13u));
    return vec3<f32>(h & vec3<u32>(65535u)) * (1.0 / 65535.0);
}

@if(!PREPASS_PIPELINE) fn eval_starfield(dir: vec3<f32>, time_s: f32) -> vec3<f32> {
    let horizon_fade = smoothstep(0.03, 0.26, dir.y);
    if horizon_fade <= 0.001 {
        return vec3<f32>(0.0);
    }
    let scale = 185.0;
    let scaled = dir * scale;
    let cell = floor(scaled);
    let rnd = sky_hash33(cell);
    // Sparse bright stars + fainter background field.
    let presence = smoothstep(0.955, 0.9995, rnd.x);
    if presence <= 0.0 {
        return vec3<f32>(0.0);
    }
    let star_center = cell + vec3<f32>(0.22) + rnd * 0.56;
    let d = length(scaled - star_center);
    let spot = smoothstep(0.30, 0.04, d);
    let twinkle = 0.80 + 0.20 * sin(time_s * (1.8 + rnd.y * 3.5) + rnd.z * 31.4);
    // Planck-inspired stellar tint: cool O/B blue-white through warm K/M amber.
    let temp_tint = mix(
        vec3<f32>(1.25, 0.92, 0.68),
        vec3<f32>(0.76, 0.88, 1.28),
        rnd.y,
    );
    return temp_tint * (spot * presence * horizon_fade * twinkle * 1.65);
}

@if(!PREPASS_PIPELINE) @fragment
fn fragment(in: SkyVertexOutput) -> @location(0) vec4<f32> {
    let dir = normalize(in.local_ray);
    let sun_dir = normalize(sky.sun_dir.xyz);
    let body_dir = normalize(sky.body_dir.xyz);
    let overcast = clamp(sky.body_dir.w, 0.0, 1.0);
    let haze = clamp(sky.zenith.w, 0.0, 1.0);
    let golden_t = clamp(sky.horizon.w, 0.0, 1.0);
    let night_t = clamp(sky.solar_glow.w, 0.0, 1.0);

    // Azimuthal alignment toward the sun for asymmetric golden-hour / dawn horizon glow.
    let dir_xz = dir.xz;
    let sun_xz = sun_dir.xz;
    let dir_xz_len = length(dir_xz);
    let sun_xz_len = length(sun_xz);
    var sun_azim = 0.0;
    if dir_xz_len > 1e-4 && sun_xz_len > 1e-4 {
        sun_azim = clamp(dot(dir_xz / dir_xz_len, sun_xz / sun_xz_len) * 0.5 + 0.5, 0.0, 1.0);
    }
    let azim_lobe = pow(sun_azim, mix(2.8, 1.6, haze));
    let horizon_rgb = mix(sky.horizon.xyz, sky.solar_glow.xyz, azim_lobe);

    let up_y = max(dir.y, 0.0);
    let horizon_exp = mix(3.5, 2.0, clamp(haze + overcast * 0.35, 0.0, 1.0));
    let horizon_band = pow(1.0 - up_y, horizon_exp);
    var radiance = mix(sky.zenith.xyz, horizon_rgb, horizon_band);

    // Henyey-Greenstein circumsolar / circumlunar Mie aureole.
    let cos_body = dot(dir, body_dir);
    let clear_sky = 1.0 - overcast * 0.88;
    let mie_scale = mix(1.0, 0.14, night_t);
    let mie_wide = henyey_greenstein(cos_body, 0.74) * (0.28 + 0.44 * haze + 0.35 * golden_t);
    let mie_tight = henyey_greenstein(cos_body, 0.91) * 0.085;
    let horizon_extinct = smoothstep(-0.18, 0.14, dir.y);
    radiance += sky.body_tint.xyz * (mie_wide + mie_tight) * mie_scale * clear_sky * (0.20 + 0.80 * horizon_extinct);

    // Night starfield behind clouds and above the horizon.
    if night_t > 0.01 && sky.body_tint.w > 0.001 && dir.y > 0.0 {
        radiance += eval_starfield(dir, sky.clouds.z) * night_t * sky.body_tint.w * (1.0 - overcast);
    }

    // Crisp limb-darkened solar or lunar disc above the horizon.
    if dir.y > -0.02 {
        let disc_vis = smoothstep(-0.015, 0.025, dir.y) * (1.0 - overcast * 0.94);
        if night_t < 0.65 {
            // Solar disc (~0.95 deg visual radius for anti-aliased hero presence).
            let sun_cos = dot(dir, sun_dir);
            let sun_edge = smoothstep(0.99980, 0.99993, sun_cos);
            if sun_edge > 0.0 {
                let mu = sqrt(clamp((sun_cos - 0.99980) / 0.00020, 0.0, 1.0));
                let limb = 0.42 + 0.58 * mu;
                radiance += sky.body_tint.xyz * (sun_edge * limb * disc_vis * 11.5 * (1.0 - night_t));
            }
        } else {
            // Lunar disc with subtle procedural mare relief.
            let moon_edge = smoothstep(0.99983, 0.99993, cos_body);
            if moon_edge > 0.0 {
                let mare = 0.82 + 0.18 * sky_noise2(dir.xy * 190.0 + dir.zy * 130.0);
                let mu = sqrt(clamp((cos_body - 0.99983) / 0.00017, 0.0, 1.0));
                let limb = 0.55 + 0.45 * mu;
                radiance += sky.body_tint.xyz * (moon_edge * limb * mare * disc_vis * 2.35);
            }
        }
    }

    // Curved atmospheric cloud deck drifting with AshlarWind & thickening with AshlarWetness.
    if dir.y > 0.002 && (overcast > 0.02 || sky.clouds.w > 0.02) {
        let shell_y = dir.y + 0.11;
        let cloud_uv = (dir.xz / shell_y) * 0.72 + sky.clouds.xy;
        let d0 = sky_cloud_fbm(cloud_uv);
        let coverage_threshold = mix(0.68, 0.20, overcast);
        let softness = mix(0.24, 0.34, overcast);
        let raw_cloud = smoothstep(coverage_threshold, coverage_threshold + softness, d0);
        let horizon_taper = smoothstep(0.005, 0.16, dir.y);
        let cloud_alpha = clamp(raw_cloud * horizon_taper * mix(0.55, 0.96, overcast), 0.0, 0.97);

        if cloud_alpha > 0.002 {
            let sun_step_uv = cloud_uv + body_dir.xz * 0.14;
            let d_sun = sky_cloud_fbm(sun_step_uv);
            let optical_thick = clamp((d_sun - coverage_threshold) * 2.6, 0.0, 1.0);
            let lit = exp(-optical_thick * mix(1.35, 2.4, overcast));
            // Forward-scattered silver/golden lining near the sun or moon.
            let forward_lining = pow(clamp(cos_body * 0.5 + 0.5, 0.0, 1.0), 6.0)
                * (1.0 - optical_thick * 0.65)
                * (1.0 - overcast * 0.55);

            let day_cloud_lit = mix(
                vec3<f32>(0.92, 0.94, 0.98),
                sky.body_tint.xyz * 1.05,
                0.35 + 0.48 * golden_t,
            );
            let day_cloud_shadow = mix(
                vec3<f32>(0.30, 0.35, 0.44),
                vec3<f32>(0.11, 0.13, 0.17),
                overcast,
            ) * mix(vec3<f32>(1.0), vec3<f32>(0.95, 0.72, 0.68), golden_t * 0.55);

            let night_cloud_lit = vec3<f32>(0.085, 0.105, 0.16);
            let night_cloud_shadow = vec3<f32>(0.016, 0.022, 0.038);

            let cloud_lit = mix(day_cloud_lit, night_cloud_lit, night_t);
            let cloud_shadow = mix(day_cloud_shadow, night_cloud_shadow, night_t);
            var cloud_rgb = mix(cloud_shadow, cloud_lit, lit);
            cloud_rgb += sky.body_tint.xyz * forward_lining * mix(0.55, 0.18, night_t);
            // Aerial perspective blends distant low-angle clouds seamlessly into horizon haze.
            let cloud_haze_mix = 1.0 - smoothstep(0.02, 0.34, dir.y);
            cloud_rgb = mix(cloud_rgb, horizon_rgb, cloud_haze_mix * 0.72);

            radiance = mix(radiance, cloud_rgb, cloud_alpha);
        }
    }

    // Below the astronomical horizon, glide C1-continuously from the exact y=0
    // horizon radiance (including Mie glow) into ground-mist bounce so far terrain
    // edges never expose a seam.
    if dir.y < 0.0 {
        let nadir_t = smoothstep(0.0, 0.42, -dir.y);
        let ground_mist = horizon_rgb * mix(0.46, 0.32, night_t);
        radiance = mix(radiance, ground_mist, nadir_t);
    }

    let exposed = radiance * (view.exposure / SKY_AUTHORED_EXPOSURE);
    return vec4<f32>(max(exposed, vec3<f32>(0.0)), 1.0);
}
