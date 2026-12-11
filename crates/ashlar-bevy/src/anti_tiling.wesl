// Anti-tiling for `ashlar_bevy::anti_tiling::AntiTilingMaterial`.
//
// An extension of Bevy's StandardMaterial whose base colour, normal and ORM
// maps are bound here instead of on the base, so the fragment reads them its
// own way and Bevy's reads of them never happen. Everything else, constants,
// emissive, lighting, fog and shadows received, is the standard material's.
//
// Repetition. A baked set repeats every tile, and a long wall shows the same
// stain fifty times in a row. Here the surface is cut into a triangular
// lattice a fraction of a repeat wide (Heitz and Neyret's layout), each
// lattice vertex gets a random offset into the texture, and optionally a
// random quarter turn, and a fragment blends the reads of the three vertices
// of the triangle it lies in. The blend of three shifted reads would lose
// contrast, so the colour is renormalised about the map's mean (its last mip),
// the variance-preserving average of Quilez's texture repetition notes. The
// triangles are the halves of a row-sheared square lattice, which keeps the
// arithmetic to one floor per axis.
//
// Distance. A slow two-octave value noise in world space multiplies the
// albedo, and a little of the roughness, so a facade seen whole is not one
// flat tone however well its detail is broken up. The same code is the
// terrain's in the game this was written for, ported onto a StandardMaterial.
//
// Both passes are this one module: the prepass pipeline defines
// PREPASS_PIPELINE, and there the fragment cuts a mask out with the same
// reads of the base colour's alpha, so the depth, normal and shadow passes
// agree with the colour pass about where the surface is. The normal a
// prepass writes is the vertex normal, not the map's.
//
// Two materials draw through it, and ASHLAR_TERRAIN_SPLAT says which. A wall,
// floor or prop binds four 2D maps; a splatted terrain binds four 2D arrays,
// a layer of each array for each of its four layers. Never both: a fragment
// stage on the web samples sixteen textures across all of its bind groups,
// the view takes five or six of them and StandardMaterial six more, which
// leaves four. The def is set by the material's type, so the bindings below
// are the ones that type's bind group layout declares.

import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::mesh_functions::{get_world_from_local, get_tag};
@if(ASHLAR_COMPACT_VERTEX) import bevy_pbr::render::view_transformations::position_world_to_clip;
@if(PREPASS_PIPELINE) import bevy_pbr::{
    prepass::io::{VertexOutput, FragmentOutput},
    render::pbr_bindings,
    render::pbr_functions,
    render::pbr_types,
};
@if(PREPASS_PIPELINE && ASHLAR_COMPACT_VERTEX) import bevy_render::globals::Globals;
@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS) import bevy_pbr::render::pbr_prepass_functions::calculate_motion_vector;
@if(!PREPASS_PIPELINE) import bevy_pbr::{
    render::pbr_ambient as ambient,
    render::clustered_forward as clustering,
    render::forward_io::{VertexOutput, FragmentOutput},
    render::pbr_lighting as lighting,
    render::mesh_types,
    render::mesh_view_bindings::{clustered_lights, globals, lights},
    render::mesh_view_types,
    render::pbr_bindings,
    render::pbr_fragment::pbr_input_from_standard_material,
    render::pbr_functions::{alpha_discard, apply_pbr_lighting, calculate_tbn_mikktspace, main_pass_post_lighting_processing},
    render::pbr_types,
    render::shadows,
};
@if(!PREPASS_PIPELINE && ENVIRONMENT_MAP) import bevy_pbr::light_probe::environment_map;
@if(!PREPASS_PIPELINE && CONTACT_SHADOWS && DEPTH_PREPASS) import bevy_pbr::render::mesh_view_bindings::contact_shadows_settings;
@if(!PREPASS_PIPELINE && CONTACT_SHADOWS && DEPTH_PREPASS) import bevy_pbr::render::pbr_functions::calculate_contact_shadow;
@if(!PREPASS_PIPELINE && DEPTH_PREPASS) import bevy_pbr::prepass::utils as prepass_utils;
@if(!PREPASS_PIPELINE && DEPTH_PREPASS) import bevy_pbr::render::view_transformations::depth_ndc_to_view_z;
@if(!PREPASS_PIPELINE && DISTANCE_FOG) import bevy_pbr::render::mesh_view_bindings::fog;
@if(!PREPASS_PIPELINE && DISTANCE_FOG) import bevy_pbr::render::pbr_functions::apply_fog;
@if(VISIBILITY_RANGE_DITHER) import bevy_pbr::render::pbr_functions::visibility_range_dither;

@if(PREPASS_PIPELINE && ASHLAR_COMPACT_VERTEX) @group(0) @binding(1) var<uniform> ashlar_globals: Globals;

struct AshlarAntiTiling {
    // x: stochastic reads on, y: quarter turns on, z: lattice cells per
    // repeat, w: the normal map's green points down a rising image row.
    lattice: vec4<f32>,
    // x: macro wavelength in metres, y: albedo strength, z: roughness
    // strength, w: close-up parallax occlusion depth in metres (0: disabled).
    variation: vec4<f32>,
    // x: base colour map bound, y: normal map bound, z: ORM map bound, w:
    // occlusion read from the ORM map's red.
    maps: vec4<f32>,
    // xyz: the shade's colour, a multiplier on the indirect diffuse (one: none).
    shade: vec4<f32>,
    // The height gradient. x: metres of grime at the foot, y: how much
    // darker the foot is (0 to 1), z: metres above the grime over which the
    // wall lifts toward the cornice, w: how much lighter the cornice is.
    // Zero in y and w draws none.
    gradient: vec4<f32>,
    // xyz: the grime's colour lean, a multiplier at the foot.
    warm: vec4<f32>,
    // xy: unit wind direction, z: sway amplitude (m), w: sway frequency (Hz).
    wind: vec4<f32>,
    // [edge_wear, cavity_grime, moss, rising_damp]
    smart: vec4<f32>,
    // [tint_variation, micro_detail, foliage_translucency, water_wave_speed]
    smart_extra: vec4<f32>,
    // [room_w, room_h, room_d, night_lit_fraction] (room_d <= 0: disabled)
    interior_room: vec4<f32>,
    // [emissive_r, emissive_g, emissive_b, glass_reflectance]
    interior_emission: vec4<f32>,
    // [deep_r, deep_g, deep_b, clarity_metres] (clarity <= 0: disabled)
    water_optics: vec4<f32>,
    // [flow_x, flow_z, wave_amplitude, foam_strength]
    water_waves: vec4<f32>,
    // The water's travelling waves, each [k_x, k_z, omega, amplitude]
    // (`ashlar::WaterWaves::terms`). All zero for still water.
    water_swell: array<vec4<f32>, 4>,
    // x: how much the square of the wind's strength raises the waves.
    water_swell_gain: vec4<f32>,
    // [enabled, height_sharpness, triplanar_rock, lattice_cells]
    splat_control: vec4<f32>,
    // Per-layer linear RGB base-colour tint (.xyz) and roughness (.w)
    splat_tint: array<vec4<f32>, 4>,
    // Per-layer [1 / tile_u, 1 / tile_v, offset_u, offset_v]
    splat_uv: array<vec4<f32>, 4>,
    // Per-layer [packed_flags, metallic, parallax_depth, micro_detail]
    splat_props: array<vec4<f32>, 4>,
    // Wrap scatter: xyz the tint of the light it moves past the terminator,
    // w how far it wraps (0 to 1).
    subsurface: vec4<f32>,
    // [unused, horizon_occlusion, puddle_response, wrap_scatter_strength]
    surface_polish: vec4<f32>,
    // Per-layer wrap scatter strengths for 4-layer TerrainSplat
    splat_sss: vec4<f32>,
    // [wetness, rain_intensity, puddle_coverage, ripple_speed]
    weather_wetness: vec4<f32>,
    // [sheen_r, sheen_g, sheen_b, sheen_roughness]
    lobe_sheen: vec4<f32>,
    // x: one where the surface is a stained-glass pane, y: the pane's optical
    // thickness, in the thicknesses at which a texel's colour is what the
    // glass lets through. z: the share of virtual interior rooms with
    // blinds. w: unused.
    lobe_glass: vec4<f32>,
    // x: bit flags, a whole number (ASHLAR_FLAG_THIN_LEAF). y, z: unused; the
    // shader asks each map for its level count with `textureNumLevels`. w: one
    // where the normal map is ASTC's two-channel layout.
    flags: vec4<f32>,
    // A window-by-window lit pattern (`WindowLights`). x, y: windows a
    // texture repeat holds across and up (zero: off); z: classes; w: seed.
    window_grid: vec4<f32>,
    // The pattern's thresholds, whole numbers up to 2^24: the dark rows' share,
    // then the running weights after glazings 0, 1 and 2.
    window_cuts: vec4<f32>,
    // Each glazing's colour in xyz. w, in order: how deep the glass stands
    // behind the face, how far a fin stands out of it, how far a fin stands
    // from the opening beside it, and how far a blade down a window's middle
    // stands out, in metres (`WindowLights::depth`, `fins`, `blade`).
    window_glazing: array<vec4<f32>, 4>,
    // A see-through pane (`GlazingProfile`): xyz the tint it passes, w the
    // share of the view its own colour covers. Zero in w: no glazing.
    glazing: vec4<f32>,
    // The pane's glow from afar: xyz linear radiance, w the metres from the
    // camera where it starts to fade in, over 20 m.
    glazing_glow: vec4<f32>,
    // `AshlarInteriorLight`. xyz: the bounce, linear cd/m², added where the
    // sky gate shuts the sky out; w: `window_glow`, a multiplier on every
    // pane's far glow and every interior-mapped pane's emission.
    interior_light: vec4<f32>,
    // x: `mapped_room_light`, a multiplier on the scene light an
    // interior-mapped pane's virtual room takes. yzw unused.
    interior_windows: vec4<f32>,
};

// Metres over which a pane's far glow fades in, from `glazing_glow.w`.
const ASHLAR_GLAZING_GLOW_FADE: f32 = 20.0;
// The most of the view a smudged pane may cover, whatever its opacity.
const ASHLAR_GLAZING_MAX_COVER: f32 = 0.85;

// `flags.x`, bit 0: the surface is a thin leaf, one that passes diffuse light
// through, and is shaded matte.
const ASHLAR_FLAG_THIN_LEAF: u32 = 1u;

// A terrain layer lighter than this at a fragment is not read, and its blend
// gate opens from here; the gate is fully open at ASHLAR_SPLAT_WEIGHT_FULL.
// One number for the cut and the gate's foot, so a layer never arrives with
// weight already in hand.
const ASHLAR_SPLAT_WEIGHT_CUT: f32 = 0.004;
const ASHLAR_SPLAT_WEIGHT_FULL: f32 = 0.035;

// How far under a surface the wrap scatter takes a directional light to
// reach, in metres: the shadow it is cut by is looked up this much nearer the
// light, so a surface does not shadow its own terminator. Eight centimetres
// is wax, snow and a leaf's canopy; stone lets light a tenth as far, and the
// shadow map cannot tell.
const ASHLAR_SCATTER_REACH: f32 = 0.08;
// The fit `ashlar_sheen_albedo_bound` evaluates, `exp(x + y / r - v (z + w / r))`,
// and the roughest-to-finest sheen it was fitted over. The same numbers are
// `SHEEN_ALBEDO_FIT` and `SHEEN_MIN_ROUGHNESS` in `anti_tiling.rs`.
const ASHLAR_SHEEN_FIT: vec4<f32> = vec4<f32>(-0.647, 0.307, 0.065, 1.366);
const ASHLAR_SHEEN_MIN_ROUGHNESS: f32 = 0.2;

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> ashlar_anti_tiling: AshlarAntiTiling;
@if(ASHLAR_TERRAIN_SPLAT) @group(constants::MATERIAL_BIND_GROUP) @binding(109) var ashlar_splat_base_texture: texture_2d_array<f32>;
@if(ASHLAR_TERRAIN_SPLAT) @group(constants::MATERIAL_BIND_GROUP) @binding(110) var ashlar_splat_sampler: sampler;
@if(ASHLAR_TERRAIN_SPLAT) @group(constants::MATERIAL_BIND_GROUP) @binding(111) var ashlar_splat_normal_texture: texture_2d_array<f32>;
@if(ASHLAR_TERRAIN_SPLAT) @group(constants::MATERIAL_BIND_GROUP) @binding(112) var ashlar_splat_orm_texture: texture_2d_array<f32>;
@if(ASHLAR_TERRAIN_SPLAT) @group(constants::MATERIAL_BIND_GROUP) @binding(113) var ashlar_splat_height_texture: texture_2d_array<f32>;
@if(!ASHLAR_TERRAIN_SPLAT) @group(constants::MATERIAL_BIND_GROUP) @binding(101) var ashlar_base_color_texture: texture_2d<f32>;
@if(!ASHLAR_TERRAIN_SPLAT) @group(constants::MATERIAL_BIND_GROUP) @binding(102) var ashlar_base_color_sampler: sampler;
@if(!ASHLAR_TERRAIN_SPLAT) @group(constants::MATERIAL_BIND_GROUP) @binding(103) var ashlar_normal_texture: texture_2d<f32>;
@if(!ASHLAR_TERRAIN_SPLAT) @group(constants::MATERIAL_BIND_GROUP) @binding(104) var ashlar_normal_sampler: sampler;
@if(!ASHLAR_TERRAIN_SPLAT) @group(constants::MATERIAL_BIND_GROUP) @binding(105) var ashlar_orm_texture: texture_2d<f32>;
@if(!ASHLAR_TERRAIN_SPLAT) @group(constants::MATERIAL_BIND_GROUP) @binding(106) var ashlar_orm_sampler: sampler;
@if(!ASHLAR_TERRAIN_SPLAT) @group(constants::MATERIAL_BIND_GROUP) @binding(107) var ashlar_height_texture: texture_2d<f32>;
@if(!ASHLAR_TERRAIN_SPLAT) @group(constants::MATERIAL_BIND_GROUP) @binding(108) var ashlar_height_sampler: sampler;

// What the game's `SurfaceQuality` compiles in. Off, a material that asks for
// the lattice or for parallax takes the plain read instead, and the code that
// would have run is folded away as a constant branch.
@if(ASHLAR_NO_LATTICE) const ASHLAR_LATTICE: bool = false;
@if(!ASHLAR_NO_LATTICE) const ASHLAR_LATTICE: bool = true;
@if(ASHLAR_NO_PARALLAX) const ASHLAR_PARALLAX: bool = false;
@if(!ASHLAR_NO_PARALLAX) const ASHLAR_PARALLAX: bool = true;

// Whether a wall's maps are read through the lattice.
fn ashlar_stochastic() -> bool {
    return ASHLAR_LATTICE && ashlar_anti_tiling.lattice.x >= 0.5;
}

// A terrain's lattice cells a repeat, zero for none.
fn ashlar_splat_cells() -> f32 {
    return select(0.0, ashlar_anti_tiling.splat_control.w, ASHLAR_LATTICE);
}

// A wall's parallax depth in metres, zero for none.
fn ashlar_parallax_depth() -> f32 {
    return select(0.0, ashlar_anti_tiling.variation.w, ASHLAR_PARALLAX);
}

// An integer hash of a lattice point in [0, 1); stable however far from the
// origin, where a sine-based hash breaks down.
fn ashlar_hash(p: vec2<i32>) -> f32 {
    var h = (bitcast<u32>(p.x) * 0x8da6b343u) ^ (bitcast<u32>(p.y) * 0xd8163841u);
    h = h ^ (h >> 13u);
    h = h * 0x27d4eb2du;
    h = h ^ (h >> 15u);
    return f32(h & 0xffffu) / 65535.0;
}

// Two independent hashes of a lattice point, as an offset in [0, 1)^2.
fn ashlar_hash2(p: vec2<i32>) -> vec2<f32> {
    return vec2<f32>(ashlar_hash(p), ashlar_hash(p + vec2<i32>(7919, 104729)));
}

// A hash of a point of a 3D lattice, folded onto the 2D one.
fn ashlar_hash3(p: vec3<i32>) -> f32 {
    return ashlar_hash(p.xy + vec2<i32>(p.z * 1619, p.z * 31337));
}

// Smooth value noise in [0, 1] on the unit 3D lattice.
fn ashlar_value_noise(p: vec3<f32>) -> f32 {
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let x00 = mix(ashlar_hash3(i), ashlar_hash3(i + vec3<i32>(1, 0, 0)), u.x);
    let x10 = mix(ashlar_hash3(i + vec3<i32>(0, 1, 0)), ashlar_hash3(i + vec3<i32>(1, 1, 0)), u.x);
    let x01 = mix(ashlar_hash3(i + vec3<i32>(0, 0, 1)), ashlar_hash3(i + vec3<i32>(1, 0, 1)), u.x);
    let x11 = mix(ashlar_hash3(i + vec3<i32>(0, 1, 1)), ashlar_hash3(i + vec3<i32>(1, 1, 1)), u.x);
    return mix(mix(x00, x10, u.y), mix(x01, x11, u.y), u.z);
}

// The slow variation, centred on one half: two octaves, the second a third
// the wavelength of the first.
fn ashlar_macro(world: vec3<f32>) -> f32 {
    let wavelength = max(ashlar_anti_tiling.variation.x, 1e-3);
    return ashlar_value_noise(world / wavelength) * 0.65
        + ashlar_value_noise(world / (wavelength / 3.0) + vec3<f32>(17.0, 31.0, 7.0)) * 0.35;
}

// The three lattice vertices a point blends between and their weights.
// Vertex (i, j) sits at (i + j / 2, j) in cell units: every row is shifted
// half a cell, so the cell is a parallelogram whose two halves are near
// equilateral triangles, and the weights are the point's barycentric
// coordinates in its triangle.
struct AshlarLattice {
    corner: array<vec2<i32>, 3>,
    weight: vec3<f32>,
};

fn ashlar_lattice(p: vec2<f32>) -> AshlarLattice {
    let j = floor(p.y);
    let u = p.x - 0.5 * j;
    let i = floor(u);
    let f = vec2<f32>(u - i, p.y - j);
    let base = vec2<i32>(i32(i), i32(j));
    var cells: AshlarLattice;
    if f.x + f.y < 1.0 {
        cells.corner[0] = base;
        cells.corner[1] = base + vec2<i32>(1, 0);
        cells.corner[2] = base + vec2<i32>(0, 1);
        cells.weight = vec3<f32>(1.0 - f.x - f.y, f.x, f.y);
    } else {
        cells.corner[0] = base + vec2<i32>(1, 0);
        cells.corner[1] = base + vec2<i32>(0, 1);
        cells.corner[2] = base + vec2<i32>(1, 1);
        cells.weight = vec3<f32>(1.0 - f.y, 1.0 - f.x, f.x + f.y - 1.0);
    }
    return cells;
}

// A quarter-turn rotation `k` of a 2D vector, anticlockwise.
fn ashlar_turn(v: vec2<f32>, k: u32) -> vec2<f32> {
    switch k {
        case 1u: { return vec2<f32>(-v.y, v.x); }
        case 2u: { return -v; }
        case 3u: { return vec2<f32>(v.y, -v.x); }
        default: { return v; }
    }
}

// The slope of a tangent-space normal read at a lookup turned `k` quarters,
// in the frame of the surface it is drawn on.
//
// The lookup is `R uv`, so the height the surface shows is `h(R uv)` and its
// gradient in (u, v) is the map's turned back, by R's inverse. A normal's
// slope is not written in (u, v) though. Its x runs along u and its y runs
// *against* v, because green points up the image and v runs down it, and
// the bitangent follows green: the slope is the gradient mirrored in v. A
// rotation seen through a mirror runs the other way, so in the normal's own
// frame the inverse of R is R, and the slope turns the way the lookup did.
// Turning it back, by `4 - k`, negates the slope of every odd turn and
// shades its bumps as dents.
fn ashlar_turn_normal(xy: vec2<f32>, k: u32) -> vec2<f32> {
    return ashlar_turn(xy, k);
}

// What the three maps say at one point, with each absent map's neutral value.
struct AshlarRead {
    base_color: vec4<f32>,
    // Tangent space, OpenGL's green up, unit length.
    normal: vec3<f32>,
    // Occlusion, roughness, metallic.
    orm: vec3<f32>,
};

// Where a parallax march ended: the UV to read at, and how deep it went.
struct AshlarPomHit {
    uv: vec2<f32>,
    cavity_depth: f32,
};

// One plain read at `uv` with the given gradients: what a map says with no
// lattice, and each corner's read on it.
@if(!ASHLAR_TERRAIN_SPLAT) fn ashlar_read_once(uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>) -> AshlarRead {
    var read: AshlarRead;
    read.base_color = vec4<f32>(1.0);
    read.normal = vec3<f32>(0.0, 0.0, 1.0);
    read.orm = vec3<f32>(1.0);
    let maps = ashlar_anti_tiling.maps;
    if maps.x > 0.5 {
        read.base_color = textureSampleGrad(ashlar_base_color_texture, ashlar_base_color_sampler, uv, ddx, ddy);
    }
    if maps.y > 0.5 {
        let sampled = textureSampleGrad(ashlar_normal_texture, ashlar_normal_sampler, uv, ddx, ddy);
        // An ASTC normal map keeps x in red and y in alpha; it is read as
        // the two-channel map it is.
        let stored = select(sampled.rgb, vec3<f32>(sampled.r, sampled.a, 0.0), ashlar_anti_tiling.flags.w > 0.5);
        var n = stored * 2.0 - 1.0;
        // A two-channel map (BC5, ASTC) reads blue as exactly zero, which a
        // three-channel one never stores: that would be z of minus one, a
        // normal pointing into the surface. Rebuild z from x and y as Bevy's
        // own read does for the maps it flags two-component.
        if stored.b == 0.0 {
            n.z = sqrt(max(1.0 - dot(n.xy, n.xy), 0.0));
        }
        if ashlar_anti_tiling.lattice.w > 0.5 {
            n.y = -n.y;
        }
        read.normal = n;
    }
    if maps.z > 0.5 {
        read.orm = textureSampleGrad(ashlar_orm_texture, ashlar_orm_sampler, uv, ddx, ddy).rgb;
        if maps.w < 0.5 {
            read.orm.x = 1.0;
        }
    }
    return read;
}

// The three maps at `uv`, in texture repeats, read through the lattice.
//
// Explicit gradients keep mip selection right across the cell borders, where
// each corner's own offset would otherwise make the implicit derivatives
// jump; they are scaled by the view's mip bias, which is what a
// textureSampleBias would have added.
@if(!ASHLAR_TERRAIN_SPLAT) fn ashlar_read(uv: vec2<f32>, uv_dx: vec2<f32>, uv_dy: vec2<f32>) -> AshlarRead {
    let bias = exp2(view.mip_bias);
    let ddx = uv_dx * bias;
    let ddy = uv_dy * bias;
    if !ashlar_stochastic() {
        return ashlar_read_once(uv, ddx, ddy);
    }
    let cells = ashlar_lattice(uv * ashlar_anti_tiling.lattice.z);
    let turns = ashlar_anti_tiling.lattice.y > 0.5;
    var reads: array<AshlarRead, 3>;
    var weight: vec3<f32>;
    for (var k = 0; k < 3; k++) {
        let corner = cells.corner[k];
        var turn = 0u;
        if turns {
            turn = u32(ashlar_hash(corner + vec2<i32>(3571, 6311)) * 3.999);
        }
        let cuv = ashlar_turn(uv, turn) + ashlar_hash2(corner);
        reads[k] = ashlar_read_once(cuv, ashlar_turn(ddx, turn), ashlar_turn(ddy, turn));
        reads[k].normal = vec3<f32>(ashlar_turn_normal(reads[k].normal.xy, turn), reads[k].normal.z);
        let w = cells.weight[k];
        weight[k] = w * w * w;
    }
    weight = weight / max(weight.x + weight.y + weight.z, 1e-5);
    var blended: AshlarRead;
    blended.base_color = vec4<f32>(0.0);
    blended.normal = vec3<f32>(0.0);
    blended.orm = vec3<f32>(0.0);
    for (var k = 0; k < 3; k++) {
        blended.base_color += weight[k] * reads[k].base_color;
        blended.normal += weight[k] * reads[k].normal;
        blended.orm += weight[k] * reads[k].orm;
    }
    blended.normal = normalize(blended.normal);
    // Variance-preserving blend about the map's mean colour: the weights sum
    // to one, so the plain average loses contrast by the norm of the weight
    // vector. A map with no mip chain has no mean to hand, and keeps the
    // plain average.
    if ashlar_anti_tiling.maps.x > 0.5 {
        let last_level = f32(textureNumLevels(ashlar_base_color_texture) - 1u);
        if last_level > 0.5 {
            let mean = textureSampleLevel(
                ashlar_base_color_texture,
                ashlar_base_color_sampler,
                vec2<f32>(0.5),
                last_level,
            ).rgb;
            let contrast = 1.0 / max(length(weight), 1e-3);
            blended.base_color = vec4<f32>(
                max(mean + (blended.base_color.rgb - mean) * contrast, vec3<f32>(0.0)),
                blended.base_color.a,
            );
        }
    }
    return blended;
}

// Sample the scalar height map (`0` = recessed joint, `1` = proud crown) through
// the exact same single-sample or 3-corner stochastic lattice as `ashlar_read`,
// using explicit `lod` so raymarching inside dynamic loops stays derivative-safe.
@if(!ASHLAR_TERRAIN_SPLAT) fn ashlar_sample_height(uv: vec2<f32>, lod: f32) -> f32 {
    if !ashlar_stochastic() {
        return textureSampleLevel(ashlar_height_texture, ashlar_height_sampler, uv, lod).r;
    }
    let cells = ashlar_lattice(uv * ashlar_anti_tiling.lattice.z);
    let turns = ashlar_anti_tiling.lattice.y > 0.5;
    var weight = vec3<f32>(0.0);
    for (var k = 0; k < 3; k++) {
        let w = cells.weight[k];
        weight[k] = w * w * w;
    }
    weight = weight / max(weight.x + weight.y + weight.z, 1e-5);
    var h = 0.0;
    for (var k = 0; k < 3; k++) {
        let corner = cells.corner[k];
        var turn = 0u;
        if turns {
            turn = u32(ashlar_hash(corner + vec2<i32>(3571, 6311)) * 3.999);
        }
        let cuv = ashlar_turn(uv, turn) + ashlar_hash2(corner);
        h += weight[k] * textureSampleLevel(ashlar_height_texture, ashlar_height_sampler, cuv, lod).r;
    }
    return h;
}

// Adaptive 5..12-step Steep Parallax Occlusion Mapping + 1-step secant refinement.
@if(!ASHLAR_TERRAIN_SPLAT) fn ashlar_pom_raymarch(
    base_uv: vec2<f32>,
    total_delta_uv: vec2<f32>,
    steepness: f32,
    lod: f32,
) -> AshlarPomHit {
    let layers = round(mix(12.0, 5.0, clamp(steepness, 0.0, 1.0)));
    let step_depth = 1.0 / layers;
    let step_uv = total_delta_uv * step_depth;

    var curr_uv = base_uv;
    var curr_layer = 0.0;
    var curr_map_depth = 1.0 - ashlar_sample_height(curr_uv, lod);
    var prev_uv = curr_uv;
    var prev_diff = curr_map_depth;

    for (var s = 0; s < 12; s++) {
        if curr_layer >= 1.0 || curr_layer >= curr_map_depth {
            break;
        }
        prev_uv = curr_uv;
        prev_diff = curr_map_depth - curr_layer;
        curr_uv += step_uv;
        curr_layer += step_depth;
        curr_map_depth = 1.0 - ashlar_sample_height(curr_uv, lod);
    }

    let curr_diff = max(curr_layer - curr_map_depth, 0.0);
    let w_sec = clamp(curr_diff / max(curr_diff + max(prev_diff, 0.0), 1e-5), 0.0, 1.0);
    var res: AshlarPomHit;
    res.uv = mix(curr_uv, prev_uv, w_sec);
    res.cavity_depth = clamp(curr_layer - w_sec * step_depth, 0.0, 1.0);
    return res;
}

@if(ASHLAR_TERRAIN_SPLAT) struct AshlarSplatRead {
    base_color: vec3<f32>,
    normal: vec3<f32>,
    orm: vec3<f32>,
    height: f32,
}

@if(ASHLAR_TERRAIN_SPLAT) fn ashlar_read_splat_once(
    layer: i32,
    flags: u32,
    uv: vec2<f32>,
    ddx: vec2<f32>,
    ddy: vec2<f32>,
) -> AshlarSplatRead {
    var read: AshlarSplatRead;
    read.base_color = vec3<f32>(1.0);
    read.normal = vec3<f32>(0.0, 0.0, 1.0);
    read.orm = vec3<f32>(1.0);
    read.height = 0.5;

    if (flags & 1u) != 0u {
        read.base_color = textureSampleGrad(
            ashlar_splat_base_texture,
            ashlar_splat_sampler,
            uv,
            layer,
            ddx,
            ddy,
        ).rgb;
    }
    if (flags & 2u) != 0u {
        let sampled = textureSampleGrad(
            ashlar_splat_normal_texture,
            ashlar_splat_sampler,
            uv,
            layer,
            ddx,
            ddy,
        );
        let stored = select(sampled.rgb, vec3<f32>(sampled.r, sampled.a, 0.0), ashlar_anti_tiling.flags.w > 0.5);
        var n = stored * 2.0 - 1.0;
        if stored.b == 0.0 {
            n.z = sqrt(max(1.0 - dot(n.xy, n.xy), 0.0));
        }
        if (flags & 16u) != 0u {
            n.y = -n.y;
        }
        read.normal = n;
    }
    if (flags & 4u) != 0u {
        read.orm = textureSampleGrad(
            ashlar_splat_orm_texture,
            ashlar_splat_sampler,
            uv,
            layer,
            ddx,
            ddy,
        ).rgb;
    }
    if (flags & 8u) != 0u {
        read.height = textureSampleGrad(
            ashlar_splat_height_texture,
            ashlar_splat_sampler,
            uv,
            layer,
            ddx,
            ddy,
        ).r;
    } else {
        // Synthesize stone/crevice relief from cavity AO & luminance when a layer
        // was exported block-compressed without a separate 16-bit height plane.
        let lum = dot(read.base_color, vec3<f32>(0.299, 0.587, 0.114));
        read.height = clamp(0.5 + (lum - 0.5) * 0.24 - (1.0 - read.orm.x) * 0.42, 0.0, 1.0);
    }
    return read;
}

@if(ASHLAR_TERRAIN_SPLAT) fn ashlar_read_splat_uv(
    layer: i32,
    flags: u32,
    uv: vec2<f32>,
    uv_dx: vec2<f32>,
    uv_dy: vec2<f32>,
) -> AshlarSplatRead {
    let bias = exp2(view.mip_bias);
    let ddx = uv_dx * bias;
    let ddy = uv_dy * bias;
    let cells_per_repeat = ashlar_splat_cells();
    if cells_per_repeat <= 0.0 {
        return ashlar_read_splat_once(layer, flags, uv, ddx, ddy);
    }
    let layer_f = f32(layer);
    let cells = ashlar_lattice(uv * cells_per_repeat + vec2<f32>(layer_f * 13.7, layer_f * 7.3));
    let turns = (flags & 32u) != 0u;
    let seed_ofs = vec2<i32>(layer * 1973, layer * 4099);
    var reads: array<AshlarSplatRead, 3>;
    var weight = vec3<f32>(0.0);
    for (var k = 0; k < 3; k++) {
        let corner = cells.corner[k] + seed_ofs;
        var turn = 0u;
        if turns {
            turn = u32(ashlar_hash(corner + vec2<i32>(3571, 6311)) * 3.999);
        }
        let cuv = ashlar_turn(uv, turn) + ashlar_hash2(corner);
        reads[k] = ashlar_read_splat_once(
            layer,
            flags,
            cuv,
            ashlar_turn(ddx, turn),
            ashlar_turn(ddy, turn),
        );
        reads[k].normal = vec3<f32>(ashlar_turn_normal(reads[k].normal.xy, turn), reads[k].normal.z);
        let w = cells.weight[k];
        weight[k] = w * w * w;
    }
    weight = weight / max(weight.x + weight.y + weight.z, 1e-5);
    var blended: AshlarSplatRead;
    blended.base_color = vec3<f32>(0.0);
    blended.normal = vec3<f32>(0.0);
    blended.orm = vec3<f32>(0.0);
    blended.height = 0.0;
    for (var k = 0; k < 3; k++) {
        blended.base_color += weight[k] * reads[k].base_color;
        blended.normal += weight[k] * reads[k].normal;
        blended.orm += weight[k] * reads[k].orm;
        blended.height += weight[k] * reads[k].height;
    }
    blended.normal = normalize(blended.normal);
    if (flags & 1u) != 0u {
        let last_level = f32(textureNumLevels(ashlar_splat_base_texture) - 1u);
        if last_level > 0.5 {
            let mean = textureSampleLevel(
                ashlar_splat_base_texture,
                ashlar_splat_sampler,
                vec2<f32>(0.5),
                layer,
                last_level,
            ).rgb;
            let contrast = 1.0 / max(length(weight), 1e-3);
            blended.base_color = max(
                mean + (blended.base_color - mean) * contrast,
                vec3<f32>(0.0),
            );
            blended.height = clamp(0.5 + (blended.height - 0.5) * min(contrast, 1.45), 0.0, 1.0);
        }
    }
    return blended;
}

@if(ASHLAR_TERRAIN_SPLAT) fn ashlar_sample_splat_height(layer: i32, flags: u32, uv: vec2<f32>, lod: f32) -> f32 {
    let cells_per_repeat = ashlar_splat_cells();
    if cells_per_repeat <= 0.0 {
        return textureSampleLevel(ashlar_splat_height_texture, ashlar_splat_sampler, uv, layer, lod).r;
    }
    let layer_f = f32(layer);
    let cells = ashlar_lattice(uv * cells_per_repeat + vec2<f32>(layer_f * 13.7, layer_f * 7.3));
    let turns = (flags & 32u) != 0u;
    let seed_ofs = vec2<i32>(layer * 1973, layer * 4099);
    var weight = vec3<f32>(0.0);
    for (var k = 0; k < 3; k++) {
        let w = cells.weight[k];
        weight[k] = w * w * w;
    }
    weight = weight / max(weight.x + weight.y + weight.z, 1e-5);
    var h = 0.0;
    for (var k = 0; k < 3; k++) {
        let corner = cells.corner[k] + seed_ofs;
        var turn = 0u;
        if turns {
            turn = u32(ashlar_hash(corner + vec2<i32>(3571, 6311)) * 3.999);
        }
        let cuv = ashlar_turn(uv, turn) + ashlar_hash2(corner);
        h += weight[k] * textureSampleLevel(
            ashlar_splat_height_texture,
            ashlar_splat_sampler,
            cuv,
            layer,
            lod,
        ).r;
    }
    return h;
}

@if(ASHLAR_TERRAIN_SPLAT) fn ashlar_splat_pom_raymarch(
    layer: i32,
    flags: u32,
    base_uv: vec2<f32>,
    total_delta_uv: vec2<f32>,
    steepness: f32,
    lod: f32,
) -> AshlarPomHit {
    let layers = round(mix(10.0, 5.0, clamp(steepness, 0.0, 1.0)));
    let step_depth = 1.0 / layers;
    let step_uv = total_delta_uv * step_depth;

    var curr_uv = base_uv;
    var curr_layer = 0.0;
    var curr_map_depth = 1.0 - ashlar_sample_splat_height(layer, flags, curr_uv, lod);
    var prev_uv = curr_uv;
    var prev_diff = curr_map_depth;

    for (var s = 0; s < 10; s++) {
        if curr_layer >= 1.0 || curr_layer >= curr_map_depth {
            break;
        }
        prev_uv = curr_uv;
        prev_diff = curr_map_depth - curr_layer;
        curr_uv += step_uv;
        curr_layer += step_depth;
        curr_map_depth = 1.0 - ashlar_sample_splat_height(layer, flags, curr_uv, lod);
    }

    let curr_diff = max(curr_layer - curr_map_depth, 0.0);
    let w_sec = clamp(curr_diff / max(curr_diff + max(prev_diff, 0.0), 1e-5), 0.0, 1.0);
    var res: AshlarPomHit;
    res.uv = mix(curr_uv, prev_uv, w_sec);
    res.cavity_depth = clamp(curr_layer - w_sec * step_depth, 0.0, 1.0);
    return res;
}

// The albedo and roughness factors of the slow variation at a world point.
fn ashlar_variation(world: vec3<f32>) -> vec2<f32> {
    let variation = ashlar_anti_tiling.variation;
    if variation.y <= 0.0 && variation.z <= 0.0 {
        return vec2<f32>(1.0);
    }
    let n = (ashlar_macro(world) - 0.5) * 2.0;
    // Darker reads a little rougher, as grime and weather do.
    return vec2<f32>(1.0 + variation.y * n, 1.0 - variation.z * n);
}

// High-frequency 3D mineral/wood grain scalar field for close-up micro-detail.
fn ashlar_micro_grain(p: vec3<f32>) -> f32 {
    return ashlar_value_noise(p) * 0.65
        + ashlar_value_noise(p * 2.75 + vec3<f32>(13.7, 29.1, 7.3)) * 0.35;
}

// Fine ripples on water as a slope, d(height)/dx and d(height)/dz, and in `z`
// how much of their slope's variance the pixel is too coarse to show.
//
// Three scales of noise, 1.1 m, 37 cm and 12 cm across, with no direction of
// their own, each drifting its own way. A scale is faded out as a pixel
// comes to cover one of its ripples (`foot` is metres a pixel), which is what
// happens toward the horizon: there the ripples would otherwise alias into
// streaks that point at the camera. What is faded is handed back as variance
// and widens the highlight in its place, so far water glitters and does not
// stripe.
fn ashlar_water_ripples(xz: vec2<f32>, t: f32, foot: f32) -> vec3<f32> {
    var slope = vec2<f32>(0.0);
    var lost = 0.0;
    var freq = 0.9;
    var steep = 0.11;
    var drift = vec2<f32>(0.21, 0.13);
    for (var i = 0; i < 3; i++) {
        let keep = 1.0 - smoothstep(0.22, 0.55, foot * freq);
        if keep > 0.003 {
            let q = vec3<f32>(xz * freq + drift * t, t * 0.31 + f32(i) * 5.7);
            let e = 0.18;
            let h = ashlar_value_noise(q);
            let hx = ashlar_value_noise(q + vec3<f32>(e, 0.0, 0.0));
            let hz = ashlar_value_noise(q + vec3<f32>(0.0, e, 0.0));
            slope += vec2<f32>(hx - h, hz - h) * (steep / e * 3.2 * keep);
        }
        lost += steep * steep * (1.0 - keep * keep);
        freq *= 3.0;
        steep *= 0.8;
        drift = vec2<f32>(-drift.y, drift.x) * 1.7;
    }
    return vec3<f32>(slope, lost);
}

// The water's travelling waves, as `ashlar::WaterWaves` has them on the CPU:
// the same sum, so a thing floats on the surface that is drawn. The wind
// that sways the trees raises them.
fn ashlar_swell_raise() -> f32 {
    let wind = max(ashlar_anti_tiling.wind.z, 0.0);
    return 1.0 + ashlar_anti_tiling.water_swell_gain.x * wind * wind;
}

// Metres the surface stands over its level at world `xz`.
fn ashlar_swell_height(xz: vec2<f32>, seconds: f32) -> f32 {
    var lift = 0.0;
    for (var i = 0; i < 4; i++) {
        let term = ashlar_anti_tiling.water_swell[i];
        lift += term.w * sin(dot(term.xy, xz) - term.z * seconds);
    }
    return lift * ashlar_swell_raise();
}

// The surface's slope there, d(height)/dx and d(height)/dz.
fn ashlar_swell_slope(xz: vec2<f32>, seconds: f32) -> vec2<f32> {
    var slope = vec2<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let term = ashlar_anti_tiling.water_swell[i];
        slope += term.xy * (term.w * cos(dot(term.xy, xz) - term.z * seconds));
    }
    return slope * ashlar_swell_raise();
}

// How much of the waves a water vertex of depth fraction `depth` takes: none
// at the shore, where a wave would lift the water over its bank, all of them
// from a third of the way down.
fn ashlar_swell_damp(depth: f32) -> f32 {
    return smoothstep(0.02, 0.34, depth);
}

// Multi-directional trochoidal river/water wave slopes, crest sharpness and shallow caustics.
// Returns vec4(slope_x, slope_z, crest, caustic).
fn ashlar_water_waves(
    xz: vec2<f32>,
    flow: vec2<f32>,
    t: f32,
    amp: f32,
    fine_fade: f32,
) -> vec4<f32> {
    let cross_f = vec2<f32>(-flow.y, flow.x);
    let warp = (ashlar_value_noise(vec3<f32>(xz * 0.42, t * 0.16)) - 0.5) * 2.0;

    let d1 = normalize(flow + cross_f * 0.22);
    let d2 = normalize(flow * 0.80 - cross_f * 0.60);
    let d3 = normalize(flow * 0.52 + cross_f * 0.85);
    let d4 = normalize(flow * 0.30 - cross_f * 0.95);

    let ph1 = dot(xz, d1) * 2.60 - t * 2.15 + warp * 1.15;
    let ph2 = dot(xz, d2) * 4.70 - t * 2.95 - warp * 1.40;
    let ph3 = dot(xz, d3) * 10.80 - t * 4.30 + warp * 1.85;
    let ph4 = dot(xz, d4) * 24.50 - t * 6.40 - warp * 2.10;

    let u1 = clamp(sin(ph1) * 0.5 + 0.5, 1e-4, 1.0);
    let u2 = clamp(sin(ph2) * 0.5 + 0.5, 1e-4, 1.0);
    let u3 = clamp(sin(ph3) * 0.5 + 0.5, 1e-4, 1.0);
    let u4 = clamp(sin(ph4) * 0.5 + 0.5, 1e-4, 1.0);

    let dh1 = 1.65 * pow(u1, 0.65) * 0.5 * cos(ph1) * 2.60 * 0.140;
    let dh2 = 1.65 * pow(u2, 0.65) * 0.5 * cos(ph2) * 4.70 * 0.085;
    let dh3 = 1.75 * pow(u3, 0.75) * 0.5 * cos(ph3) * 10.80 * 0.036;
    let dh4 = 1.75 * pow(u4, 0.75) * 0.5 * cos(ph4) * 24.50 * 0.015 * fine_fade;

    let slope = (d1 * dh1 + d2 * dh2 + d3 * dh3 + d4 * dh4) * amp;
    let crest = (pow(u1, 1.65) * 0.40 + pow(u2, 1.65) * 0.32 + pow(u3, 1.75) * 0.28);

    // Organic counter-drifting cellular caustic filaments & focal cusps for sunlit shallow beds.
    let p_c1 = vec3<f32>(xz * 2.15 - flow * (t * 0.58) + vec2<f32>(warp * 0.42), t * 0.34);
    let p_c2 = vec3<f32>(
        xz * 3.15 - flow * (t * 0.42) + cross_f * (t * 0.28) - vec2<f32>(warp * 0.36),
        -t * 0.29 + 7.3,
    );
    let r1 = 1.0 - clamp(abs(ashlar_value_noise(p_c1) - 0.5) * 5.4, 0.0, 1.0);
    let r2 = 1.0 - clamp(abs(ashlar_value_noise(p_c2) - 0.5) * 5.8, 0.0, 1.0);
    let caustic = clamp(pow(max(r1, r2 * 0.85), 2.6) * 0.65 + r1 * r2 * 1.35, 0.0, 1.2);

    return vec4<f32>(slope.x, slope.y, crest, caustic);
}

// Single-grid C1 seam-free expanding concentric raindrop ring normal slope (dx, dz).
// Drop centres stay inside [0.38, 0.62]^2 and taper smoothly to 0 before r = 0.365,
// guaranteeing zero amplitude and zero gradient across every unit cell boundary.
fn ashlar_rain_ring_layer(
    p: vec2<f32>,
    t: f32,
    density_gate: f32,
    seed: vec2<i32>,
) -> vec2<f32> {
    let cell = vec2<i32>(floor(p)) + seed;
    if ashlar_hash(cell + vec2<i32>(2089, 71)) > density_gate {
        return vec2<f32>(0.0);
    }
    let f = fract(p);
    let center = vec2<f32>(0.38) + 0.24 * ashlar_hash2(cell);
    let d_vec = f - center;
    let r = length(d_vec);
    if r >= 0.365 || r < 1e-4 {
        return vec2<f32>(0.0);
    }
    let t_ofs = ashlar_hash(cell + vec2<i32>(491, 1307));
    let age = fract(t + t_ofs);
    let r_front = age * 0.34;
    let behind = r_front - r;
    if behind < -0.035 || behind > 0.20 {
        return vec2<f32>(0.0);
    }
    let packet = exp(-abs(behind) * 26.0) * smoothstep(-0.035, 0.005, behind);
    let spatial_taper = 1.0 - smoothstep(0.26, 0.365, r);
    let time_taper = (1.0 - age) * (1.0 - age) * smoothstep(0.0, 0.06, age);
    let osc = cos(behind * 98.0);
    return (d_vec / r) * (osc * packet * spatial_taper * time_taper);
}

// Three rotated coprime grids of expanding concentric raindrop ripples in world XZ.
fn ashlar_rain_ripples(xz: vec2<f32>, t: f32, intensity: f32) -> vec2<f32> {
    let gate = clamp(intensity * 0.90 + 0.08, 0.0, 1.0);
    let s0 = ashlar_rain_ring_layer(xz * 2.65, t * 0.86, gate, vec2<i32>(0, 0));

    // Rotate 37 degrees: cos = 0.7986355, sin = 0.6018150
    let p1 = vec2<f32>(
        xz.x * 0.7986355 - xz.y * 0.6018150,
        xz.x * 0.6018150 + xz.y * 0.7986355,
    ) * 3.85;
    let g1 = ashlar_rain_ring_layer(p1, t * 0.97 + 0.31, gate, vec2<i32>(137, 593));
    let s1 = vec2<f32>(
        g1.x * 0.7986355 + g1.y * 0.6018150,
        -g1.x * 0.6018150 + g1.y * 0.7986355,
    );

    // Rotate 73 degrees: cos = 0.2923717, sin = 0.9563048
    let p2 = vec2<f32>(
        xz.x * 0.2923717 - xz.y * 0.9563048,
        xz.x * 0.9563048 + xz.y * 0.2923717,
    ) * 5.20;
    let g2 = ashlar_rain_ring_layer(p2, t * 1.11 + 0.67, gate, vec2<i32>(811, 277));
    let s2 = vec2<f32>(
        g2.x * 0.2923717 + g2.y * 0.9563048,
        -g2.x * 0.9563048 + g2.y * 0.2923717,
    );

    return (s0 * 0.45 + s1 * 0.34 + s2 * 0.25) * intensity;
}

// `WindowLights`' hash, integer for integer: Wellons' `lowbias32`, and a
// draw in [0, 2^24) of a row, a class, a seed and a stream. A change here is a
// change to `window_mix` and `window_draw` in ashlar-surface, whose test pins
// three draws.
fn ashlar_window_mix(x: u32) -> u32 {
    var h = x;
    h = h ^ (h >> 16u);
    h = h * 0x7feb352du;
    h = h ^ (h >> 15u);
    h = h * 0x846ca68bu;
    h = h ^ (h >> 16u);
    return h;
}

fn ashlar_window_draw(row: i32, kind: u32, seed: u32, stream: u32) -> u32 {
    let salt = ashlar_window_mix(seed ^ (stream * 0x9e3779b9u));
    return ashlar_window_mix(bitcast<u32>(row) ^ ashlar_window_mix(kind ^ salt)) >> 8u;
}

// The glazing, 0 to 3, of the window in row `cell.y` and column `cell.x`,
// both whole numbers. The class is taken in floats, exact below 2^24, because
// GLSL ES leaves an integer `%` of a negative number undefined.
fn ashlar_window_glazing(cell: vec2<f32>) -> u32 {
    let grid = ashlar_anti_tiling.window_grid;
    let cuts = vec4<u32>(ashlar_anti_tiling.window_cuts);
    let seed = u32(grid.w);
    let row = i32(cell.y);
    if ashlar_window_draw(row, 0u, seed, 1u) < cuts.x {
        return 0u;
    }
    let classes = max(grid.z, 1.0);
    let kind = u32(cell.x - classes * floor(cell.x / classes));
    let draw = ashlar_window_draw(row, kind, seed, 2u);
    return select(0u, 1u, draw >= cuts.y) + select(0u, 1u, draw >= cuts.z)
        + select(0u, 1u, draw >= cuts.w);
}

// How much of a window's glass the fragment at `world` (UV `uv`) shows: one
// head on, falling to none where the jamb of a reveal `window_glazing[0].w`
// deep, a fin or a blade stands between it and the eye. The glass lies that deep
// behind the face, so the line of sight meets it displaced from the fragment
// across the face; the emissive map says where the glass is, and is read
// again there. One on wall, where there is no glass to hide.
@if(VERTEX_UVS_A) fn ashlar_window_seen(world: vec3<f32>, uv: vec2<f32>, pbr_input: pbr_types::PbrInput) -> f32 {
    let depth = ashlar_anti_tiling.window_glazing[0].w;
    let fin = vec2<f32>(ashlar_anti_tiling.window_glazing[1].w, ashlar_anti_tiling.window_glazing[2].w);
    let blade = ashlar_anti_tiling.window_glazing[3].w;
    let here = pbr_input.material.emissive.rgb;
    let lit_here = max(here.r, max(here.g, here.b));
    let constant = pbr_bindings::material.emissive.rgb;
    // The face's metres a unit of U and of V, from the screen-space
    // derivatives of the position and the UV.
    let dpx = dpdx(world);
    let dpy = dpdy(world);
    let dux = dpdx(uv);
    let duy = dpdy(uv);
    if depth <= 0.0 || lit_here <= 1e-5 {
        return 1.0;
    }
    let det = dux.x * duy.y - duy.x * dux.y;
    if abs(det) < 1e-20 {
        return 1.0;
    }
    let along_u = (dpx * duy.y - dpy * dux.y) / det;
    let along_v = (dpy * dux.x - dpx * duy.x) / det;
    let metres = vec2<f32>(length(along_u), length(along_v));
    let n = normalize(pbr_input.world_normal);
    let facing = max(dot(pbr_input.V, n), 0.05);
    // Tangents of the view angle across the face and up it.
    let slope = vec2<f32>(
        dot(pbr_input.V, along_u / max(metres.x, 1e-6)),
        dot(pbr_input.V, along_v / max(metres.y, 1e-6)),
    ) / facing;
    // A blade hides a strip as deep as itself and the reveal; a fin `fin.x`
    // out, `fin.y` from the opening, hides more than either once the view is
    // steep enough along the face.
    let across = select(
        depth + blade,
        max(depth + blade, depth + fin.x - fin.y / max(abs(slope.x), 1e-4)),
        fin.x > 0.0,
    );
    let shift = -slope * vec2<f32>(across, depth) / max(metres, vec2<f32>(1e-6));
    let there = constant * textureSampleGrad(
        pbr_bindings::emissive_texture,
        pbr_bindings::emissive_sampler,
        uv + shift,
        dux,
        duy,
    ).rgb;
    let lit_there = max(there.r, max(there.g, there.b));
    return clamp(lit_there / lit_here, 0.0, 1.0);
}

struct AshlarTagInfo {
    base_y: f32,
    has_gradient: bool,
    tint: vec3<f32>,
    wetness: f32,
    wear: f32,
    seed: u32,
};

fn ashlar_unpack_tag(tag: u32, origin_y: f32) -> AshlarTagInfo {
    var info: AshlarTagInfo;
    info.base_y = origin_y;
    info.has_gradient = true;
    info.tint = vec3<f32>(1.0);
    info.wetness = 0.0;
    info.wear = 0.0;
    info.seed = 0u;
    if tag == 0u {
        return info;
    }
    if tag == 0xffffffffu {
        info.has_gradient = false;
        return info;
    }
    let y_code = tag & 0xfffu;
    // 0xfff: no gradient; 0xffe: a swaying piece, which has none either.
    if y_code >= 0xffeu {
        info.has_gradient = false;
    } else if y_code > 0u {
        info.base_y = (f32(y_code) - 1024.0) * 0.125;
    }
    let tint_bits = (tag >> 12u) & 0x1ffu;
    if tint_bits != 0u {
        let tr = tint_bits & 7u;
        let tg = (tint_bits >> 3u) & 7u;
        let tb = (tint_bits >> 6u) & 7u;
        info.tint = vec3<f32>(
            select(1.0, 0.65 + f32(tr - 1u) * 0.10, tr > 0u),
            select(1.0, 0.65 + f32(tg - 1u) * 0.10, tg > 0u),
            select(1.0, 0.65 + f32(tb - 1u) * 0.10, tb > 0u),
        );
    }
    info.wetness = f32((tag >> 21u) & 0xfu) / 15.0;
    let wear_bits = (tag >> 25u) & 0xfu;
    if wear_bits != 0u {
        info.wear = (f32(wear_bits) - 5.0) * 0.1;
    }
    info.seed = (tag >> 29u) & 0x7u;
    return info;
}

// A scatter plant's own tint, as `scatter_tint_code` in `scatter_plant.wesl`
// packs it: past 2, its warmth and its value as six bits apiece. Anything under
// 1.5 is no tint.
fn ashlar_plant_tint(code: f32) -> vec3<f32> {
    if code < 1.5 {
        return vec3<f32>(1.0);
    }
    let bits = u32(round(code - 2.0));
    let warm = (f32((bits >> 6u) & 63u) - 31.5) / 31.5;
    let value = (f32(bits & 63u) - 31.5) / 31.5;
    return (1.0 + 0.3 * value) * vec3<f32>(1.0 + 0.15 * warm, 1.0 + 0.03 * warm, 1.0 - 0.15 * warm);
}

fn ashlar_gradient_from_info(world_y: f32, info: AshlarTagInfo) -> vec3<f32> {
    let g = ashlar_anti_tiling.gradient;
    if !info.has_gradient || (g.y <= 0.0 && g.w <= 0.0) {
        return vec3<f32>(1.0);
    }
    let h = world_y - info.base_y;
    let grime_m = max(g.x, 1e-3);
    let grime = 1.0 - smoothstep(0.0, grime_m, h);
    let cornice = smoothstep(grime_m, grime_m + max(g.z, 1e-3), h);
    let foot = (1.0 - g.y * grime) * mix(vec3<f32>(1.0), ashlar_anti_tiling.warm.xyz, grime);
    return foot * (1.0 + g.w * cornice);
}

struct AshlarInteriorHit {
    diffuse: vec3<f32>,
    emissive: vec3<f32>,
    fresnel: f32,
};

fn ashlar_interior_mapping(
    world_pos: vec3<f32>,
    geom_normal: vec3<f32>,
    shaded_normal: vec3<f32>,
    origin_pos: vec3<f32>,
    info: AshlarTagInfo,
) -> AshlarInteriorHit {
    let room = max(ashlar_anti_tiling.interior_room.xyz, vec3<f32>(0.25));
    let lit_fraction = ashlar_anti_tiling.interior_room.w;
    let emission = ashlar_anti_tiling.interior_emission.xyz;
    let f0 = clamp(ashlar_anti_tiling.interior_emission.w, 0.0, 1.0);

    let gn_len = length(geom_normal);
    let n_out = select(vec3<f32>(0.0, 0.0, 1.0), geom_normal / max(gn_len, 1e-6), gn_len > 1e-6);
    var up_raw = vec3<f32>(0.0, 1.0, 0.0) - n_out * n_out.y;
    if length(up_raw) < 1e-3 {
        up_raw = vec3<f32>(0.0, 0.0, 1.0) - n_out * n_out.z;
    }
    let room_up = normalize(up_raw);
    let room_right = normalize(cross(room_up, n_out));
    let room_in = -n_out;

    let ray_dir = normalize(world_pos - view.world_position);
    let n_dot_v = max(dot(-ray_dir, shaded_normal), 0.0);
    let omc = 1.0 - n_dot_v;
    let omc2 = omc * omc;
    let fresnel = clamp(f0 + (1.0 - f0) * omc2 * omc2 * omc, 0.0, 0.94);

    let anchor = vec3<f32>(origin_pos.x, info.base_y, origin_pos.z);
    let rel = world_pos - anchor;
    let u = dot(rel, room_right) / room.x;
    let v = dot(rel, room_up) / room.y;
    let depth_slice = i32(floor(dot(rel, n_out) / room.z));
    let cell = vec3<i32>(i32(floor(u)), i32(floor(v)), depth_slice + i32(info.seed) * 19);

    let p0 = vec3<f32>(fract(u), fract(v), 0.0);
    let rd = vec3<f32>(
        dot(ray_dir, room_right) / room.x,
        dot(ray_dir, room_up) / room.y,
        max(dot(ray_dir, room_in), 1e-3) / room.z,
    );

    let tx = select(
        1e6,
        (select(0.0, 1.0, rd.x >= 0.0) - p0.x) / select(rd.x, 1e-5, abs(rd.x) < 1e-5),
        abs(rd.x) >= 1e-5,
    );
    let ty = select(
        1e6,
        (select(0.0, 1.0, rd.y >= 0.0) - p0.y) / select(rd.y, 1e-5, abs(rd.y) < 1e-5),
        abs(rd.y) >= 1e-5,
    );
    let tz = 1.0 / rd.z;
    let t_hit = max(min(min(tx, ty), tz), 0.0);
    let hit = clamp(p0 + rd * t_hit, vec3<f32>(0.0), vec3<f32>(1.0));

    let h_lit = ashlar_hash3(cell);
    let h_temp = ashlar_hash3(cell + vec3<i32>(31, 17, 53));
    let h_blind = ashlar_hash3(cell + vec3<i32>(73, 11, 97));
    let h_furn = ashlar_hash3(cell + vec3<i32>(109, 43, 7));

    let is_lit = h_lit < lit_fraction;
    let kelvin = mix(
        vec3<f32>(1.22, 0.90, 0.62),
        vec3<f32>(0.86, 0.97, 1.16),
        smoothstep(0.25, 0.85, h_temp),
    );

    let hit_y = ty <= tx && ty <= tz;
    let hit_ceiling = hit_y && rd.y > 0.0;
    let hit_floor = hit_y && rd.y <= 0.0;
    let hit_back = tz <= tx && tz <= ty;

    // Base architectural finish per interior surface.
    var wall_albedo = mix(
        vec3<f32>(0.42, 0.40, 0.37),
        vec3<f32>(0.30, 0.33, 0.36),
        h_furn,
    );
    if hit_ceiling {
        wall_albedo = vec3<f32>(0.58, 0.58, 0.57);
    } else if hit_floor {
        wall_albedo = mix(vec3<f32>(0.18, 0.14, 0.10), vec3<f32>(0.22, 0.22, 0.24), h_furn);
    } else if hit_back {
        // Subtle partition / credenza band along lower back wall.
        let credenza = step(hit.y, 0.34) * step(0.14, hit.x) * step(hit.x, 0.86);
        wall_albedo = mix(wall_albedo, vec3<f32>(0.16, 0.13, 0.11), credenza * 0.72);
    }

    // Mid-room desk / partition silhouette at z = 0.56 for depth parallax.
    if h_furn > 0.28 {
        let t_mid = 0.56 / rd.z;
        if t_mid < t_hit {
            let p_mid = p0 + rd * t_mid;
            let desk_x = abs(p_mid.x - (0.35 + 0.30 * h_temp)) < 0.24;
            if desk_x && p_mid.y < 0.30 {
                wall_albedo = vec3<f32>(0.11, 0.10, 0.09);
            }
        }
    }

    // Soft room-corner & depth ambient occlusion.
    let edge_x = min(hit.x, 1.0 - hit.x);
    let edge_y = min(hit.y, 1.0 - hit.y);
    let corner_ao = (0.42 + 0.58 * smoothstep(0.0, 0.22, edge_x))
        * (0.42 + 0.58 * smoothstep(0.0, 0.22, edge_y))
        * (1.0 - 0.34 * hit.z);

    // Recessed ceiling luminaire panel + smooth vertical room illumination.
    var fixture = 0.0;
    if hit_ceiling {
        let px = 1.0 - smoothstep(0.20, 0.27, abs(hit.x - 0.5));
        let pz = 1.0 - smoothstep(0.18, 0.26, abs(hit.z - 0.48));
        fixture = px * pz;
    }

    // Venetian blinds pulled partly down on a subset of rooms.
    var blind_mask = 0.0;
    if h_blind > 1.0 - ashlar_anti_tiling.lobe_glass.z {
        let drop = 0.62 + 0.30 * fract(h_blind * 7.3);
        if p0.y > drop {
            let slats = 0.72 + 0.28 * sin(p0.y * room.y * 95.0);
            blind_mask = slats * 0.86;
        }
    }

    var room_diffuse = wall_albedo * corner_ao * (0.28 + 0.45 * (1.0 - hit.z));
    room_diffuse = mix(room_diffuse, vec3<f32>(0.48, 0.46, 0.42) * blind_mask, blind_mask);

    var room_emissive = vec3<f32>(0.0);
    if is_lit {
        let bounce = (0.44 + 0.56 * smoothstep(0.0, 1.0, hit.y)) * corner_ao;
        let lit_interior = wall_albedo * emission * kelvin * bounce * 0.92
            + emission * kelvin * fixture * 1.75;
        room_emissive = mix(lit_interior, emission * kelvin * 0.36 * blind_mask, blind_mask);
    }

    var res: AshlarInteriorHit;
    res.diffuse = room_diffuse;
    res.emissive = room_emissive;
    res.fresnel = fresnel;
    return res;
}

@if(ASHLAR_COMPACT_VERTEX) struct AshlarCompactVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(8) oct_frame: vec4<f32>,
    @location(9) surface: vec4<f32>,
    @if(ASHLAR_SPLAT_WEIGHTS) @location(10) splat: vec4<f32>,
}

@if(ASHLAR_COMPACT_VERTEX) fn ashlar_oct_decode(oct: vec2<f32>) -> vec3<f32> {
    var xy = oct;
    let z = 1.0 - abs(xy.x) - abs(xy.y);
    if z < 0.0 {
        let s = select(vec2<f32>(-1.0), vec2<f32>(1.0), xy >= vec2<f32>(0.0));
        xy = (1.0 - abs(xy.yx)) * s;
    }
    let v = vec3<f32>(xy.x, xy.y, z);
    let len = length(v);
    if len > 1e-6 {
        return v / len;
    }
    return vec3<f32>(0.0, 1.0, 0.0);
}

// How hard the wind blows over `place` at `seconds`, from 0 in a lull to 1 in
// a gust. Two waves travel down the wind at about 2.8 m for each hertz of the
// sway, 10 and 17 m long, and their fronts bow across it, so a gust comes over
// a bank or a meadow as a patch and not as a ruled line. Everything that
// sways reads this one field: a tree, a reed and a tuft by `ashlar_vertex_wind`,
// a banner by `ashlar_sway_angle`, and the water's ripples by `water_gust` in
// `water.wesl`, which is this function again and is held to it by a test.
@if(ASHLAR_COMPACT_VERTEX) fn ashlar_gust(place: vec2<f32>, dir: vec2<f32>, hz: f32, seconds: f32) -> f32 {
    let tau = 6.2831855;
    let along = dot(place, dir);
    let across = dot(place, vec2<f32>(-dir.y, dir.x));
    let bow = 0.22 * sin(across * 0.21 + 0.4 * hz * seconds) + 0.13 * sin(across * 0.057 + 1.3);
    let a = 0.5 + 0.5 * sin(tau * (0.27 * hz * seconds - along * 0.095 + bow));
    let b = 0.5 + 0.5 * sin(tau * (0.16 * hz * seconds - along * 0.058 + 0.37 - 0.6 * bow));
    // The two together seldom reach their ends, so the middle is drawn out:
    // a lull is a lull and a gust a gust.
    return smoothstep(0.2, 0.8, a * 0.62 + b * 0.38);
}

// A vertex of a plant in the wind. `origin` is the plant's foot, `weight` how
// much of the wind the vertex takes, none at the foot and one at a free tip.
// `kind.x` is how heavy the piece is: 0 for leaves and light wood, and up to
// 1 for wood that stands free of its leaves and carries a weight, as a
// cattail's stalk does, which answers the gust later, swings slower and less,
// and does not flutter. `kind.y` is how far the plant goes for the wind it
// is given, 1 for most; a tall soft plant goes further than a tree's twig.
//
// The plant leans down the wind by the gust over it and swings a little
// about that lean at a pace of its own, so a bank of reeds goes over as the
// gust crosses it and each clump comes back in its own time. A vertex higher
// up answers a little later than one below it, which is the follow-through of
// a blade. The vertex keeps its distance from the foot: what it moves along
// the ground it gives up in height, so a blade bends and does not stretch.
@if(ASHLAR_COMPACT_VERTEX) fn ashlar_vertex_wind(world: vec3<f32>, origin: vec3<f32>, weight: f32, seconds: f32, kind: vec2<f32>) -> vec3<f32> {
    let heavy = kind.x;
    let amp = ashlar_anti_tiling.wind.z;
    if weight <= 0.0 || amp <= 0.0 {
        return world;
    }
    let dir_raw = ashlar_anti_tiling.wind.xy;
    let dir_len = length(dir_raw);
    if dir_len < 1e-4 {
        return world;
    }
    let dir = dir_raw / dir_len;
    let cross_dir = vec2<f32>(-dir.y, dir.x);
    let hz = max(ashlar_anti_tiling.wind.w, 0.05);
    let tau = 6.2831855;

    // A phase for the plant from where it stands, and a gentle offset through
    // it, so a tree or a clump moves as one thing and no two in step.
    let tree_phase = fract(dot(origin.xz, vec2<f32>(0.137, 0.271)) + origin.y * 0.073);
    let branch_phase = fract(tree_phase + dot(world.xz - origin.xz, vec2<f32>(0.19, -0.14)) + (world.y - origin.y) * 0.06);
    // How stiff the plant is and how fast it swings, its own from the same
    // number: 0.72 to 1.12 of the push, 0.86 to 1.14 of the pace.
    let stiff = (0.72 + 0.40 * fract(tree_phase * 7.31 + 0.19)) * (1.0 - 0.30 * heavy);
    let pace = (0.86 + 0.28 * fract(tree_phase * 3.17 + 0.61)) * (1.0 - 0.22 * heavy);
    // The clock the vertex answers by: late by a third of a second for heavy
    // wood, and by up to a seventh more toward a tip.
    let t = seconds - 0.32 * heavy - 0.14 * weight;

    let blow = 0.08 + 0.92 * ashlar_gust(world.xz, dir, hz, t);
    let lever = weight * (0.35 + 0.65 * weight);
    let sway = sin(tau * (hz * pace * t + branch_phase));
    let slow = sin(tau * (0.41 * hz * pace * t + branch_phase * 2.3 + 0.17));
    let eddy = sin(tau * (0.73 * hz * pace * t + branch_phase * 1.61 + 0.21));

    // The lean down the wind with the swing about it, and the eddy across.
    let push = amp * lever * stiff * kind.y;
    let along_disp = push * blow * (0.68 + 0.17 * sway + 0.10 * slow);
    let cross_disp = push * 0.20 * eddy * (0.30 + 0.70 * blow);

    // The flutter of an outer leaf or a blade's tip.
    let flutter_mask = smoothstep(0.32, 0.86, weight) * (1.0 - heavy);
    let leaf_phase = dot(world, vec3<f32>(1.37, 1.91, 1.13));
    let flutter = amp * kind.y * 0.09 * flutter_mask * sin(tau * (2.35 * hz * t) + leaf_phase) * blow;

    let dx = dir.x * (along_disp + flutter) + cross_dir.x * cross_disp;
    let dz = dir.y * (along_disp + flutter) + cross_dir.y * cross_disp;

    // The same distance from the foot as before. Only for what stands over
    // its foot: a leaf far out to the side of it, as an ivy's on a wall, is
    // not on a stem from there and keeps its height.
    let r = world - origin;
    let upright = smoothstep(0.2, 0.7, r.y * inverseSqrt(max(dot(r, r), 1e-6)));
    let given = 2.0 * (r.x * dx + r.z * dz) + dx * dx + dz * dz;
    let stood = sqrt(max(r.y * r.y - given, 0.25 * r.y * r.y));

    return vec3<f32>(world.x + dx, world.y + upright * (stood - r.y), world.z + dz);
}

// A swing joint's pieces: a banner, a lantern. The piece's tag carries height
// code 0xffe, its mesh is cooked in the joint's frame, so the pivot is the
// mesh origin and the rod it hangs from the mesh's +X, and the wind weight of
// each vertex is the share of the swing's angle it turns by.
@if(ASHLAR_COMPACT_VERTEX) const ASHLAR_SWAY_TAG: u32 = 0xffeu;
// `ashlar::SWAY_MAX_ANGLE`: the angle at weight one under the default wind.
@if(ASHLAR_COMPACT_VERTEX) const ASHLAR_SWAY_MAX: f32 = 0.35;
// `AshlarWind::default().strength`, the wind that angle is reached in.
@if(ASHLAR_COMPACT_VERTEX) const ASHLAR_SWAY_REFERENCE: f32 = 0.168;

@if(ASHLAR_COMPACT_VERTEX) fn ashlar_sways(tag: u32) -> bool {
    return tag != 0xffffffffu && (tag & 0xfffu) == ASHLAR_SWAY_TAG;
}

// The swing's angle at weight one, about the rod, for a pivot at `pivot` whose
// frame's +Z is `side` in world space. Negative turns the hem toward +Z, so a
// wind along +Z pushes the hem downwind.
@if(ASHLAR_COMPACT_VERTEX) fn ashlar_sway_angle(pivot: vec3<f32>, side: vec3<f32>, seconds: f32) -> f32 {
    let amp = ashlar_anti_tiling.wind.z;
    let dir_raw = ashlar_anti_tiling.wind.xy;
    let dir_len = length(dir_raw);
    if amp <= 0.0 || dir_len < 1e-4 {
        return 0.0;
    }
    let dir = dir_raw / dir_len;
    let strength = min(amp / ASHLAR_SWAY_REFERENCE, 1.5);
    let side_len = length(side.xz);
    var along = 0.0;
    if side_len > 1e-4 {
        along = dot(side.xz / side_len, dir);
    }
    // A cloth broadside to the wind swings most; one edge-on still flutters.
    let drive = select(-1.0, 1.0, along >= 0.0) * (0.4 + 0.6 * abs(along));
    let hz = max(ashlar_anti_tiling.wind.w, 0.05);
    let tau = 6.2831855;
    let phase = fract(dot(pivot.xz, vec2<f32>(0.137, 0.271)) + pivot.y * 0.073);
    // The canopy's two travelling gust fronts, read at the pivot.
    let gust_env = 0.38 + 0.62 * ashlar_gust(pivot.xz, dir, hz, seconds);
    let swing = gust_env * (0.35 + 0.65 * sin(tau * (0.7 * hz * seconds + phase)));
    return -ASHLAR_SWAY_MAX * strength * drive * swing;
}

// `v` turned by `angle` about the unit axis `k` (Rodrigues).
@if(ASHLAR_COMPACT_VERTEX) fn ashlar_rotate(v: vec3<f32>, k: vec3<f32>, angle: f32) -> vec3<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return v * c + cross(k, v) * s + k * dot(k, v) * (1.0 - c);
}

// The rod a swaying piece turns about: its mesh's +X in world space.
@if(ASHLAR_COMPACT_VERTEX) fn ashlar_sway_axis(world_from_local: mat4x4<f32>) -> vec3<f32> {
    let x = world_from_local[0].xyz;
    let len = length(x);
    return select(vec3<f32>(1.0, 0.0, 0.0), x / max(len, 1e-6), len > 1e-6);
}


@if(PREPASS_PIPELINE && ASHLAR_COMPACT_VERTEX) @vertex
fn vertex(vertex: AshlarCompactVertex) -> VertexOutput {
    var out: VertexOutput;
    let mesh_world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    let flags = u32(round(vertex.surface.w * 255.0));
    let wind_weight = f32(flags >> 2u) / 63.0;
    // Water does not sway. A sheer fall's sheet carries how much water it
    // has in the wind weight's bits, which is not a plant's weight.
    let plant_weight = select(wind_weight, 0.0, ashlar_anti_tiling.water_optics.w > 0.0);

    var world = mesh_functions::mesh_position_local_to_world(
        mesh_world_from_local,
        vec4<f32>(vertex.position, 1.0),
    );
    // A swing turns about its pivot, so its shadow and depth swing with it.
    let sways = ashlar_sways(get_tag(vertex.instance_index));
    let pivot = mesh_world_from_local[3].xyz;
    let sway_axis = ashlar_sway_axis(mesh_world_from_local);
    var sway = 0.0;
    if sways {
        sway = wind_weight * ashlar_sway_angle(pivot, mesh_world_from_local[2].xyz, ashlar_globals.time);
        world = vec4<f32>(pivot + ashlar_rotate(world.xyz - pivot, sway_axis, sway), world.w);
    } else {
        world = vec4<f32>(
            ashlar_vertex_wind(world.xyz, pivot, plant_weight, ashlar_globals.time, vec2<f32>(0.0, 1.0)),
            world.w,
        );
    }
    out.position = position_world_to_clip(world.xyz);

    // The prepass output always has the world position, and the motion
    // vector below is measured from it. No def of Bevy's guards it: under
    // `VERTEX_OUTPUT_WORLD_POSITION`, which Bevy never sets, it was left at
    // zero and every motion vector was not a number.
    out.world_position = world;

    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) out.unclipped_depth = out.position.z;
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) out.position.z = min(out.position.z, 1.0);

    @if(VERTEX_UVS_A) out.uv = vertex.uv;

    @if(NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_NORMALS) let local_n = ashlar_oct_decode(vertex.oct_frame.xy);
    @if(NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_NORMALS) out.world_normal = ashlar_rotate(
        mesh_functions::mesh_normal_local_to_world(local_n, vertex.instance_index),
        sway_axis,
        sway,
    );

    // Where the vertex was a frame ago: the previous transform, and the sway
    // or wind of the previous clock, `delta_time` earlier. A door on its
    // joint, a swinging banner and a branch in the wind then report their own
    // motion, and a temporal filter takes their history from where they were.
    @if(MOTION_VECTOR_PREPASS) let previous_world_from_local = mesh_functions::get_previous_world_from_local(vertex.instance_index);
    @if(MOTION_VECTOR_PREPASS) let previous_seconds = ashlar_globals.time - ashlar_globals.delta_time;
    @if(MOTION_VECTOR_PREPASS) var previous = mesh_functions::mesh_position_local_to_world(
        previous_world_from_local,
        vec4<f32>(vertex.position, 1.0),
    );
    @if(MOTION_VECTOR_PREPASS) let previous_pivot = previous_world_from_local[3].xyz;
    @if(MOTION_VECTOR_PREPASS) if sways {
        let previous_sway = wind_weight * ashlar_sway_angle(
            previous_pivot,
            previous_world_from_local[2].xyz,
            previous_seconds,
        );
        previous = vec4<f32>(
            previous_pivot + ashlar_rotate(
                previous.xyz - previous_pivot,
                ashlar_sway_axis(previous_world_from_local),
                previous_sway,
            ),
            previous.w,
        );
    } else {
        previous = vec4<f32>(
            ashlar_vertex_wind(previous.xyz, previous_pivot, plant_weight, previous_seconds, vec2<f32>(0.0, 1.0)),
            previous.w,
        );
    }
    @if(MOTION_VECTOR_PREPASS) out.previous_world_position = previous;

    @if(VERTEX_OUTPUT_INSTANCE_INDEX) out.instance_index = vertex.instance_index;

    @if(VISIBILITY_RANGE_DITHER) out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(
        vertex.instance_index,
        mesh_world_from_local[3],
    );

    return out;
}

// Sample only base-colour alpha for mask cutouts, avoiding normal/ORM reads.
@if(PREPASS_PIPELINE) fn ashlar_read_alpha(uv: vec2<f32>, uv_dx: vec2<f32>, uv_dy: vec2<f32>) -> f32 {
    // A terrain has no base colour map of its own to cut out with: its
    // layers are the arrays, and ground is solid.
    @if(ASHLAR_TERRAIN_SPLAT) return 1.0;
    @if(!ASHLAR_TERRAIN_SPLAT) if ashlar_anti_tiling.maps.x < 0.5 {
        return 1.0;
    }
    @if(!ASHLAR_TERRAIN_SPLAT) let bias = exp2(view.mip_bias);
    @if(!ASHLAR_TERRAIN_SPLAT) let ddx = uv_dx * bias;
    @if(!ASHLAR_TERRAIN_SPLAT) let ddy = uv_dy * bias;
    @if(!ASHLAR_TERRAIN_SPLAT) if !ashlar_stochastic() {
        return textureSampleGrad(ashlar_base_color_texture, ashlar_base_color_sampler, uv, ddx, ddy).a;
    }
    @if(!ASHLAR_TERRAIN_SPLAT) let cells = ashlar_lattice(uv * ashlar_anti_tiling.lattice.z);
    @if(!ASHLAR_TERRAIN_SPLAT) let turns = ashlar_anti_tiling.lattice.y > 0.5;
    @if(!ASHLAR_TERRAIN_SPLAT) var alpha = 0.0;
    @if(!ASHLAR_TERRAIN_SPLAT) var weight = vec3<f32>(0.0);
    @if(!ASHLAR_TERRAIN_SPLAT) for (var k = 0; k < 3; k++) {
        let w = cells.weight[k];
        weight[k] = w * w * w;
    }
    @if(!ASHLAR_TERRAIN_SPLAT) weight = weight / max(weight.x + weight.y + weight.z, 1e-5);
    @if(!ASHLAR_TERRAIN_SPLAT) for (var k = 0; k < 3; k++) {
        let corner = cells.corner[k];
        var turn = 0u;
        if turns {
            turn = u32(ashlar_hash(corner + vec2<i32>(3571, 6311)) * 3.999);
        }
        let cuv = ashlar_turn(uv, turn) + ashlar_hash2(corner);
        let a = textureSampleGrad(
            ashlar_base_color_texture,
            ashlar_base_color_sampler,
            cuv,
            ashlar_turn(ddx, turn),
            ashlar_turn(ddy, turn),
        ).a;
        alpha += weight[k] * a;
    }
    @if(!ASHLAR_TERRAIN_SPLAT) return alpha;
}

// The cut-out of a mask; opaque surfaces never sample textures in the prepass.
@if(PREPASS_PIPELINE) fn ashlar_discard(alpha: f32) {
    @if(MAY_DISCARD) let material = pbr_bindings::material;
    @if(MAY_DISCARD) let mode = material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_RESERVED_BITS;
    @if(MAY_DISCARD) if mode == pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_MASK && alpha < material.alpha_cutoff {
        discard;
    }
}

@if(PREPASS_PIPELINE && PREPASS_FRAGMENT) @fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    @if(VISIBILITY_RANGE_DITHER) visibility_range_dither(in.position, in.visibility_range_dither);
    let material = pbr_bindings::material;
    @if(MAY_DISCARD && VERTEX_UVS_A) let uv = (material.uv_transform * vec3<f32>(in.uv, 1.0)).xy;
    @if(MAY_DISCARD && VERTEX_UVS_A) let tex_alpha = ashlar_read_alpha(uv, dpdx(uv), dpdy(uv));
    @if(MAY_DISCARD && !VERTEX_UVS_A) let tex_alpha = 1.0;
    @if(MAY_DISCARD) ashlar_discard(material.base_color.a * tex_alpha);
    var out: FragmentOutput;
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) out.frag_depth = in.unclipped_depth;
    @if(NORMAL_PREPASS) let double_sided = (material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_DOUBLE_SIDED_BIT) != 0u;
    @if(NORMAL_PREPASS) var normal = pbr_functions::prepare_world_normal(in.world_normal, double_sided, is_front);
    @if(NORMAL_PREPASS) if (material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT) != 0u {
        normal = in.world_normal;
    }
    @if(NORMAL_PREPASS) out.normal = vec4<f32>(normal * 0.5 + vec3<f32>(0.5), 1.0);
    @if(MOTION_VECTOR_PREPASS) out.motion_vector = calculate_motion_vector(in.world_position, in.previous_world_position);
    return out;
}
@if(PREPASS_PIPELINE && !PREPASS_FRAGMENT) @fragment
fn fragment(in: VertexOutput) {
    @if(MAY_DISCARD && VERTEX_UVS_A) let material = pbr_bindings::material;
    @if(MAY_DISCARD && VERTEX_UVS_A) let uv = (material.uv_transform * vec3<f32>(in.uv, 1.0)).xy;
    @if(MAY_DISCARD && VERTEX_UVS_A) ashlar_discard(material.base_color.a * ashlar_read_alpha(uv, dpdx(uv), dpdy(uv)));
}


@if(!PREPASS_PIPELINE && ASHLAR_COMPACT_VERTEX) @vertex
fn vertex(vertex: AshlarCompactVertex) -> VertexOutput {
    var out: VertexOutput;
    let mesh_world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    let local_n = ashlar_oct_decode(vertex.oct_frame.xy);
    let local_t = ashlar_oct_decode(vertex.oct_frame.zw);
    let flags = u32(round(vertex.surface.w * 255.0));
    let is_cut = f32(flags & 1u);
    let tangent_w = select(1.0, -1.0, (flags & 2u) != 0u);
    let wind_weight = f32(flags >> 2u) / 63.0;
    // Water does not sway. A sheer fall's sheet carries how much water it
    // has in the wind weight's bits, which is not a plant's weight.
    let plant_weight = select(wind_weight, 0.0, ashlar_anti_tiling.water_optics.w > 0.0);

    out.world_normal = mesh_functions::mesh_normal_local_to_world(local_n, vertex.instance_index);
    let world_mat3 = mat3x3<f32>(
        mesh_world_from_local[0].xyz,
        mesh_world_from_local[1].xyz,
        mesh_world_from_local[2].xyz,
    );
    let wt_raw = world_mat3 * local_t;
    let wt_len = length(wt_raw);
    let wt_dir = select(vec3<f32>(1.0, 0.0, 0.0), wt_raw / max(wt_len, 1e-6), wt_len > 1e-6);
    out.world_tangent = vec4<f32>(wt_dir, tangent_w);

    var world = mesh_functions::mesh_position_local_to_world(
        mesh_world_from_local,
        vec4<f32>(vertex.position, 1.0),
    );
    let pivot = mesh_world_from_local[3].xyz;
    if ashlar_sways(get_tag(vertex.instance_index)) {
        // A swing in place of the canopy's sway: the whole frame turns about
        // the rod, by the share of the angle this vertex's weight says.
        let axis = ashlar_sway_axis(mesh_world_from_local);
        let angle = wind_weight * ashlar_sway_angle(pivot, mesh_world_from_local[2].xyz, globals.time);
        world = vec4<f32>(pivot + ashlar_rotate(world.xyz - pivot, axis, angle), world.w);
        out.world_normal = ashlar_rotate(out.world_normal, axis, angle);
        out.world_tangent = vec4<f32>(ashlar_rotate(wt_dir, axis, angle), tangent_w);
    } else {
        world = vec4<f32>(
            ashlar_vertex_wind(world.xyz, pivot, plant_weight, globals.time, vec2<f32>(0.0, 1.0)),
            world.w,
        );
    }
    // Level water is lifted by its waves. Its depth fraction is the third
    // surface byte, and its normal is left as cooked: it carries the flow.
    // A sheet's lip is level too and is not lifted, as in `water.wesl`: the
    // rest of the sheet would not follow it.
    if ashlar_anti_tiling.water_optics.w > 0.0 && out.world_normal.y > 0.7 && wind_weight <= 0.0 {
        world.y += ashlar_swell_height(world.xz, globals.time) * ashlar_swell_damp(vertex.surface.z);
    }
    out.world_position = world;
    out.position = position_world_to_clip(world.xyz);
    out.uv = vertex.uv;
    // Pack `[local_ao, sky_visibility, signed_curvature, splat_rock]` in `out.color`
    // and `[splat_scree, splat_road]` in `out.uv_b`; `splat_turf = 1 - sum`.
    @if(ASHLAR_SPLAT_WEIGHTS) out.color = vec4<f32>(vertex.surface.x, vertex.surface.y, vertex.surface.z, vertex.splat.y);
    @if(ASHLAR_SPLAT_WEIGHTS && VERTEX_UVS_B) out.uv_b = vertex.splat.zw;
    // Pack `[local_ao, sky_visibility, signed_curvature, cut_flag]` through `out.color`.
    // Water has no cut faces: its fourth is a falling sheet's water, which
    // its vertices carry in the wind weight's bits.
    @if(!ASHLAR_SPLAT_WEIGHTS) out.color = vec4<f32>(
        vertex.surface.x,
        vertex.surface.y,
        vertex.surface.z,
        select(is_cut, wind_weight, ashlar_anti_tiling.water_optics.w > 0.0),
    );
    out.instance_index = vertex.instance_index;

    @if(VISIBILITY_RANGE_DITHER) out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(
        vertex.instance_index,
        mesh_world_from_local[3],
    );

    return out;
}

// The lobes of this material, and whose they are.
//
// Clearcoat, anisotropy, specular transmission (stained glass) and diffuse
// transmission (leaves, and the haze of a stained pane) are Bevy's: the
// fragment below hands `apply_pbr_lighting` their inputs and Bevy lights them
// with every light, their shadows and the environment map. Two things Bevy
// does not have are drawn here, after its lighting, and each is one
// approximation that gives back no more light than it takes:
//
// - sheen, the grazing glow of cloth: the Charlie distribution with Neubelt's
//   visibility, for directional, point and spot lights and for the
//   environment, with the surface under it dimmed by what the sheen sends
//   back;
// - wrap scatter, what stands in for subsurface scattering: part of each
//   directional light's diffuse moved from the lit side to the terminator.
//   It is not evaluated for point or spot lights, and not on a thin leaf,
//   whose scatter is the light Bevy passes through the sheet.

// The sheen's microfacet term, distribution times visibility: Estevez and
// Kulla's "Charlie" distribution, `(2 + 1/a) sin^(1/a) / 2 pi`, and Neubelt
// and Pettineo's visibility, `1 / 4 (l + v - l v)`.
@if(!PREPASS_PIPELINE) fn ashlar_sheen_lobe(ndotl: f32, ndotv: f32, ndoth: f32, roughness: f32) -> f32 {
    let inv_alpha = 1.0 / (roughness * roughness);
    let sin2h = max(1.0 - ndoth * ndoth, 1e-5);
    let distribution = (2.0 + inv_alpha) * pow(sin2h, 0.5 * inv_alpha) * 0.15915494;
    let visibility = 1.0 / max(4.0 * (ndotl + ndotv - ndotl * ndotv), 1e-4);
    return distribution * visibility;
}

// No less than the share of light from one direction that `ashlar_sheen_lobe`
// sends back over the whole hemisphere, for a roughness of 0.2 to 1: its
// directional albedo, from above. A fit to the integral, which has no closed
// form, raised until it is nowhere under it (a unit test in `anti_tiling.rs`
// integrates the lobe and holds this to that). It passes one near grazing
// and at low roughness, where the lobe alone would return more light than
// arrives; the caller clamps it and scales the lobe down by the excess.
@if(!PREPASS_PIPELINE) fn ashlar_sheen_albedo_bound(ndotv: f32, roughness: f32) -> f32 {
    let inv_r = 1.0 / roughness;
    return exp(ASHLAR_SHEEN_FIT.x + ASHLAR_SHEEN_FIT.y * inv_r
        - ndotv * (ASHLAR_SHEEN_FIT.z + ASHLAR_SHEEN_FIT.w * inv_r));
}

// One of the fragment's clustered lights, a point or a spot light, as it
// arrives: `xyz` the direction to it and `w` how much of its colour is left
// after distance, the spot's cone and its shadow. The same falloff, cone and
// shadow lookup Bevy lights the surface with (`point_light` and `spot_light`
// in `bevy_pbr`'s `pbr_lighting.wgsl`), less two things: a light's texture
// is not read and its contact shadow is not marched.
@if(!PREPASS_PIPELINE) fn ashlar_local_light(
    light_id: u32,
    is_spot: bool,
    world_position: vec4<f32>,
    world_normal: vec3<f32>,
    frag_coord: vec2<f32>,
    receives_shadow: bool,
) -> vec4<f32> {
    let light = &clustered_lights.data[light_id];
    let to_light = (*light).position_radius.xyz - world_position.xyz;
    let distance_square = dot(to_light, to_light);
    let l_dir = to_light * inverseSqrt(max(distance_square, 1e-8));
    var arrives = lighting::getDistanceAttenuation(distance_square, (*light).color_inverse_square_range.w);
    let shadowed = receives_shadow
        && ((*light).flags & mesh_view_types::POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u;
    if is_spot {
        var spot_dir = vec3<f32>((*light).light_custom_data.x, 0.0, (*light).light_custom_data.y);
        spot_dir.y = sqrt(max(0.0, 1.0 - spot_dir.x * spot_dir.x - spot_dir.z * spot_dir.z));
        if ((*light).flags & mesh_view_types::POINT_LIGHT_FLAGS_SPOT_LIGHT_Y_NEGATIVE) != 0u {
            spot_dir.y = -spot_dir.y;
        }
        let cone = clamp(
            dot(-spot_dir, l_dir) * (*light).light_custom_data.z + (*light).light_custom_data.w,
            0.0,
            1.0,
        );
        arrives *= cone * cone;
        if shadowed && arrives > 0.0 {
            arrives *= shadows::fetch_spot_shadow(
                light_id,
                world_position,
                world_normal,
                (*light).shadow_map_near_z,
                frag_coord,
            );
        }
    } else if shadowed && arrives > 0.0 {
        arrives *= shadows::fetch_point_shadow(light_id, world_position, world_normal, frag_coord);
    }
    return vec4<f32>(l_dir, arrives);
}

@if(!PREPASS_PIPELINE) @fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    @if(VISIBILITY_RANGE_DITHER) visibility_range_dither(in.position, in.visibility_range_dither);
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    // On a mesh with tangents Bevy leaves the back of a double-sided face
    // for its normal map to turn toward the viewer, and the base has no map:
    // a read of this shader's normal map turns the normal itself below, and
    // a surface without one is turned here.
    @if(VERTEX_TANGENTS) if (pbr_input.material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_DOUBLE_SIDED_BIT) != 0u && !is_front {
        pbr_input.N = -pbr_input.N;
    }
    // Restore base_color before `ashlar_read` because `in.color` carries
    // `[local_ao, sky_visibility, signed_curvature, cut_flag]`.
    @if(ASHLAR_COMPACT_VERTEX) pbr_input.material.base_color = pbr_bindings::material.base_color;
    @if(ASHLAR_COMPACT_VERTEX) let local_ao = in.color.x;
    @if(ASHLAR_COMPACT_VERTEX) let sky_vis = in.color.y;
    @if(ASHLAR_COMPACT_VERTEX) let signed_curv = in.color.z * 2.0 - 1.0;
    // Two occlusions from the bake. The sky gate shuts the sky's diffuse and
    // specular light out of enclosed rooms (`sky_vis < 0.02 -> 0.03`) and
    // leaves outdoor walls (`sky_vis >= 0.22`) alone. The short-range one
    // says the same thing screen-space occlusion does, a crease is dark, so
    // the darker of the two is taken, as Bevy does for its own occlusion
    // map; their product would darken every crease twice.
    @if(ASHLAR_COMPACT_VERTEX) let sky_gate = smoothstep(0.02, 0.22, sky_vis);
    @if(ASHLAR_COMPACT_VERTEX) let ao_soft = mix(0.42, 1.0, local_ao);
    // What the gate lets through of the sky. The interior bounce below
    // divides it back out of the diffuse occlusion, so a room's bounce is
    // shaped by the same occlusion (SSAO, the bake's AO, the maps') and not
    // shut out with the sky.
    @if(ASHLAR_COMPACT_VERTEX) let sky_through = mix(0.03, 1.0, sky_gate);
    @if(ASHLAR_COMPACT_VERTEX) pbr_input.diffuse_occlusion = min(pbr_input.diffuse_occlusion, vec3<f32>(ao_soft))
        * sky_through;
    @if(ASHLAR_COMPACT_VERTEX) pbr_input.specular_occlusion *= ao_soft * sky_gate * sky_gate;
    // An unpacked cooked mesh's `COLOR` is its surface word for a game's
    // shader, and Bevy has multiplied it into the base colour.
    @if(ASHLAR_SURFACE_COLOR) pbr_input.material.base_color = pbr_bindings::material.base_color;
    @if(!ASHLAR_COMPACT_VERTEX) let local_ao = 1.0;
    @if(!ASHLAR_COMPACT_VERTEX) let sky_vis = 1.0;
    @if(!ASHLAR_COMPACT_VERTEX) let sky_gate = 1.0;
    @if(!ASHLAR_COMPACT_VERTEX) let sky_through = 1.0;
    @if(!ASHLAR_COMPACT_VERTEX) let signed_curv = clamp(
        (length(dpdx(pbr_input.world_normal)) + length(dpdy(pbr_input.world_normal))) * 0.6,
        0.0,
        0.5,
    );
    let cam_dist = distance(view.world_position, in.world_position.xyz);
    let is_water = ashlar_anti_tiling.water_optics.w > 0.0;
    // A level water surface has nothing to say with its normal, so a cooked
    // ribbon leans it along the flow by `speed / 8 m/s`
    // (`ashlar_terrain::flow_normal`). The water is lit as level and its
    // detail runs by what the lean says. A normal past 45 degrees from up is
    // a shape's own.
    var water_flow = vec2<f32>(0.0);
    if is_water && pbr_input.world_normal.y > 0.7 {
        water_flow = pbr_input.world_normal.xz / pbr_input.world_normal.y * 8.0;
        pbr_input.world_normal = vec3<f32>(0.0, 1.0, 0.0);
        pbr_input.N = vec3<f32>(0.0, 1.0, 0.0);
    }
    @if(ASHLAR_TERRAIN_SPLAT) let is_splat = ashlar_anti_tiling.splat_control.x > 0.5 && !is_water;
    @if(!ASHLAR_TERRAIN_SPLAT) let is_splat = false;
    var splat_micro_detail = 0.0;
    var splat_sss_strength = ashlar_anti_tiling.surface_polish.w;
    var surface_height = 0.5;
    var splat_puddle_perm = 1.0;
    var splat_turf_weight = 0.0;
    var splat_weights = vec4<f32>(1.0, 0.0, 0.0, 0.0);
    // The albedo map's own texel, before the base colour, the weathering and
    // the weather touch it: a pane's smudges are read from it alone.
    var map_albedo = vec3<f32>(1.0);
    @if(ASHLAR_COMPACT_VERTEX && ASHLAR_SPLAT_WEIGHTS && VERTEX_UVS_B) let sw_rock = clamp(in.color.w, 0.0, 1.0);
    @if(ASHLAR_COMPACT_VERTEX && ASHLAR_SPLAT_WEIGHTS && VERTEX_UVS_B) let sw_scree = clamp(in.uv_b.x, 0.0, 1.0);
    @if(ASHLAR_COMPACT_VERTEX && ASHLAR_SPLAT_WEIGHTS && VERTEX_UVS_B) let sw_road = clamp(in.uv_b.y, 0.0, 1.0);
    @if(ASHLAR_COMPACT_VERTEX && ASHLAR_SPLAT_WEIGHTS && VERTEX_UVS_B) splat_weights = vec4<f32>(
        clamp(1.0 - sw_rock - sw_scree - sw_road, 0.0, 1.0),
        sw_rock,
        sw_scree,
        sw_road,
    );
    @if(!ASHLAR_COMPACT_VERTEX) if is_splat {
        pbr_input.material.base_color = pbr_bindings::material.base_color;
        @if(VERTEX_COLORS && !ASHLAR_SURFACE_COLOR) let sw_clamped = clamp(in.color, vec4<f32>(0.0), vec4<f32>(1.0));
        @if(VERTEX_COLORS && !ASHLAR_SURFACE_COLOR) let sw_sum = sw_clamped.x + sw_clamped.y + sw_clamped.z + sw_clamped.w;
        @if(VERTEX_COLORS && !ASHLAR_SURFACE_COLOR) if sw_sum > 1e-5 {
            splat_weights = sw_clamped / sw_sum;
        }
    }
    let wp_dx = dpdx(in.world_position.xyz);
    let wp_dy = dpdy(in.world_position.xyz);
    @if(VERTEX_UVS_A) let raw_uv_dx = dpdx(in.uv);
    @if(VERTEX_UVS_A) let raw_uv_dy = dpdy(in.uv);
    @if(VERTEX_UVS_A && ASHLAR_TERRAIN_SPLAT) if is_splat {
        @if(VERTEX_TANGENTS) let tbn = calculate_tbn_mikktspace(pbr_input.world_normal, in.world_tangent);
        @if(VERTEX_TANGENTS) let t_len = length(tbn[0]);
        @if(VERTEX_TANGENTS) let b_len = length(tbn[1]);
        @if(VERTEX_TANGENTS) let n_len = length(tbn[2]);
        @if(VERTEX_TANGENTS) let has_tbn = t_len > 1e-5 && b_len > 1e-5 && n_len > 1e-5;
        @if(VERTEX_TANGENTS) let t_dir = select(vec3<f32>(1.0, 0.0, 0.0), tbn[0] / max(t_len, 1e-5), has_tbn);
        @if(VERTEX_TANGENTS) let b_dir = select(vec3<f32>(0.0, 0.0, 1.0), tbn[1] / max(b_len, 1e-5), has_tbn);
        @if(VERTEX_TANGENTS) let n_dir = select(pbr_input.world_normal, tbn[2] / max(n_len, 1e-5), has_tbn);
        @if(!VERTEX_TANGENTS) let has_tbn = false;
        @if(!VERTEX_TANGENTS) let t_dir = vec3<f32>(1.0, 0.0, 0.0);
        @if(!VERTEX_TANGENTS) let b_dir = vec3<f32>(0.0, 0.0, 1.0);
        @if(!VERTEX_TANGENTS) let n_dir = pbr_input.world_normal;
        let double_sided = (pbr_input.material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_DOUBLE_SIDED_BIT) != 0u;
        let view_to_frag = -pbr_input.V;
        let raw_steep = abs(dot(view_to_frag, n_dir));
        let graze_fade = smoothstep(0.08, 0.30, raw_steep);
        let pom_dist_fade = smoothstep(12.5, 2.8, cam_dist) * graze_fade;
        let h_dims = vec2<f32>(textureDimensions(ashlar_splat_height_texture, 0));
        let max_h_lod = f32(textureNumLevels(ashlar_splat_height_texture) - 1u);
        let verge_breakup = (ashlar_value_noise(in.world_position.xyz * 1.45 + vec3<f32>(5.3, 1.9, 11.7)) - 0.5) * 0.12;

        // Parallax marches the heaviest layer alone, and fades out as the
        // next catches up, so the relief does not change hands at a line.
        // Every layer with weight is still read; only the march is limited.
        var first = 0;
        for (var k = 1; k < 4; k++) {
            if splat_weights[k] > splat_weights[first] {
                first = k;
            }
        }
        var runner_up = 0.0;
        for (var k = 0; k < 4; k++) {
            if k != first {
                runner_up = max(runner_up, splat_weights[k]);
            }
        }
        let dominance = smoothstep(0.0, 0.25, splat_weights[first] - runner_up);

        var layer_albedo: array<vec3<f32>, 4>;
        var layer_rough: array<f32, 4>;
        var layer_metal: array<f32, 4>;
        var layer_ao: array<f32, 4>;
        var layer_h: array<f32, 4>;
        var layer_wn: array<vec3<f32>, 4>;
        var scores = vec4<f32>(-10.0);
        var max_score = -10.0;

        for (var k = 0; k < 4; k++) {
            layer_albedo[k] = vec3<f32>(0.0);
            layer_rough[k] = 0.5;
            layer_metal[k] = 0.0;
            layer_ao[k] = 1.0;
            layer_h[k] = 0.5;
            layer_wn[k] = pbr_input.world_normal;

            let wk = splat_weights[k];
            if wk <= ASHLAR_SPLAT_WEIGHT_CUT {
                continue;
            }
            let uv_cfg = ashlar_anti_tiling.splat_uv[k];
            let tint_cfg = ashlar_anti_tiling.splat_tint[k];
            let props = ashlar_anti_tiling.splat_props[k];
            let flags = u32(round(props.x));

            var l_uv = in.uv * uv_cfg.xy + uv_cfg.zw;
            let l_dx = raw_uv_dx * uv_cfg.xy;
            let l_dy = raw_uv_dy * uv_cfg.xy;
            var l_pom_cavity = 1.0;

            // How far rock (`k == 1`) is given over to its side projections: nothing on
            // a slope a UV can cover, all of it on a scarp. Known before any read, so
            // that a full cliff does not pay for a UV read and march it then throws away.
            let gn_len = length(pbr_input.world_normal);
            let gn = select(vec3<f32>(0.0, 1.0, 0.0), pbr_input.world_normal / max(gn_len, 1e-5), gn_len > 1e-5);
            let an = abs(gn);
            var cliff_t = 0.0;
            if k == 1 && ashlar_anti_tiling.splat_control.z > 0.5 {
                cliff_t = smoothstep(0.76, 0.38, an.y);
            }
            let reads_uv = cliff_t < 0.999;

            let marches = ASHLAR_PARALLAX && k == first && dominance > 0.0;
            if marches && reads_uv && has_tbn && props.z > 0.0 && (flags & 8u) != 0u && pom_dist_fade > 0.002 && wk > 0.06 {
                let eff_depth = props.z * pom_dist_fade * smoothstep(0.06, 0.34, wk) * dominance;
                if eff_depth > 0.0004 {
                    let steepness = max(raw_steep, 0.28);
                    let meters_offset = vec2<f32>(
                        dot(view_to_frag, t_dir),
                        -dot(view_to_frag, b_dir),
                    ) * (eff_depth / steepness);
                    let delta_uv = meters_offset * uv_cfg.xy;
                    let gx = l_dx * h_dims;
                    let gy = l_dy * h_dims;
                    let pom_lod = clamp(
                        0.5 * log2(max(max(dot(gx, gx), dot(gy, gy)), 1e-8)) + view.mip_bias,
                        0.0,
                        max_h_lod,
                    );
                    let hit = ashlar_splat_pom_raymarch(k, flags, l_uv, delta_uv, raw_steep, pom_lod);
                    l_uv = hit.uv;
                    l_pom_cavity = 1.0 - hit.cavity_depth * clamp(eff_depth * 14.0, 0.0, 0.36);
                }
            }

            var read: AshlarSplatRead;
            read.base_color = vec3<f32>(1.0);
            read.normal = vec3<f32>(0.0, 0.0, 1.0);
            read.orm = vec3<f32>(1.0);
            read.height = 0.5;
            if reads_uv {
                read = ashlar_read_splat_uv(k, flags, l_uv, l_dx, l_dy);
            }
            var wn = pbr_input.world_normal;
            if reads_uv && has_tbn && (flags & 2u) != 0u {
                var nt = read.normal;
                if double_sided && !is_front {
                    nt = -nt;
                }
                @if(VERTEX_TANGENTS) wn = normalize(tbn * nt);
            }

            // Steep-slope world triplanar projection for rock (`k == 1`) so cliffs
            // never stretch heightfield UVs down vertical scarps.
            if cliff_t > 0.01 {
                let wp = in.world_position.xyz;
                let sgn_x = select(-1.0, 1.0, gn.x >= 0.0);
                let sgn_z = select(-1.0, 1.0, gn.z >= 0.0);
                let uv_zy = vec2<f32>(-sgn_x * wp.z, -wp.y) * uv_cfg.xy + uv_cfg.zw;
                let dx_zy = vec2<f32>(-sgn_x * wp_dx.z, -wp_dx.y) * uv_cfg.xy;
                let dy_zy = vec2<f32>(-sgn_x * wp_dy.z, -wp_dy.y) * uv_cfg.xy;
                let uv_xy = vec2<f32>(sgn_z * wp.x, -wp.y) * uv_cfg.xy + uv_cfg.zw;
                let dx_xy = vec2<f32>(sgn_z * wp_dx.x, -wp_dx.y) * uv_cfg.xy;
                let dy_xy = vec2<f32>(sgn_z * wp_dy.x, -wp_dy.y) * uv_cfg.xy;

                let wx = pow(an.x, 4.0);
                let wz = pow(an.z, 4.0);
                let w_lat_sum = max(wx + wz, 1e-5);
                let lat_x = wx / w_lat_sum;
                let lat_z = wz / w_lat_sum;

                var side_col = vec3<f32>(0.0);
                var side_orm = vec3<f32>(0.0);
                var side_h = 0.0;
                var side_wn = vec3<f32>(0.0);

                if lat_x > 0.02 {
                    let rx = ashlar_read_splat_uv(1, flags, uv_zy, dx_zy, dy_zy);
                    side_col += lat_x * rx.base_color;
                    side_orm += lat_x * rx.orm;
                    side_h += lat_x * rx.height;
                    let wn_x = normalize(vec3<f32>(gn.x, gn.y + rx.normal.y, gn.z - sgn_x * rx.normal.x));
                    side_wn += lat_x * wn_x;
                }
                if lat_z > 0.02 {
                    let rz = ashlar_read_splat_uv(1, flags, uv_xy, dx_xy, dy_xy);
                    side_col += lat_z * rz.base_color;
                    side_orm += lat_z * rz.orm;
                    side_h += lat_z * rz.height;
                    let wn_z = normalize(vec3<f32>(gn.x + sgn_z * rz.normal.x, gn.y + rz.normal.y, gn.z));
                    side_wn += lat_z * wn_z;
                }
                // All of it where the UV read was skipped, so none of the
                // skipped read's neutral values come through.
                let side_t = select(1.0, cliff_t, reads_uv);
                read.base_color = mix(read.base_color, side_col, side_t);
                read.orm = mix(read.orm, side_orm, side_t);
                read.height = mix(read.height, side_h, side_t);
                wn = normalize(mix(wn, normalize(side_wn), side_t));
            }

            // The relief's cavity is occlusion, and occlusion is what indirect light is
            // multiplied by. It stays out of the albedo, which direct light reads too.
            layer_albedo[k] = tint_cfg.rgb * read.base_color;
            layer_rough[k] = tint_cfg.w * read.orm.y;
            layer_metal[k] = props.y * read.orm.z;
            layer_ao[k] = read.orm.x * l_pom_cavity;
            layer_h[k] = read.height;
            layer_wn[k] = wn;

            let presence = smoothstep(0.0, 0.16, wk);
            let natural_jitter = select(verge_breakup, -verge_breakup * 0.5, k == 3);
            let score = wk + (read.height - 0.5 + natural_jitter) * (0.85 * presence);
            scores[k] = score;
            max_score = max(max_score, score);
        }

        let sharpness = clamp(ashlar_anti_tiling.splat_control.y, 0.05, 0.98);
        let blend_window = mix(0.52, 0.08, sharpness);
        var raw_b = vec4<f32>(0.0);
        for (var k = 0; k < 4; k++) {
            let wk = splat_weights[k];
            if wk > ASHLAR_SPLAT_WEIGHT_CUT {
                let gate = smoothstep(ASHLAR_SPLAT_WEIGHT_CUT, ASHLAR_SPLAT_WEIGHT_FULL, wk);
                let above = max(scores[k] - (max_score - blend_window), 0.0) / blend_window;
                raw_b[k] = pow(above, 1.35) * gate;
            }
        }
        let b_sum = raw_b.x + raw_b.y + raw_b.z + raw_b.w;
        let blend_w = select(splat_weights, raw_b / b_sum, b_sum > 1e-5);

        var out_albedo = vec3<f32>(0.0);
        var out_rough = 0.0;
        var out_metal = 0.0;
        var out_ao = 0.0;
        var out_h = 0.0;
        var out_wn = vec3<f32>(0.0);
        for (var k = 0; k < 4; k++) {
            let bw = blend_w[k];
            out_albedo += bw * layer_albedo[k];
            out_rough += bw * layer_rough[k];
            out_metal += bw * layer_metal[k];
            out_ao += bw * layer_ao[k];
            out_h += bw * layer_h[k];
            out_wn += bw * layer_wn[k];
            splat_micro_detail += bw * ashlar_anti_tiling.splat_props[k].w;
        }
        surface_height = out_h;
        splat_sss_strength = dot(blend_w, ashlar_anti_tiling.splat_sss);
        // Porous turf/sand/snow (`blend_w.x`) absorbs rainwater into soil and stays matte;
        // compacted road/lane cobbles (`blend_w.w`) hold standing rainwater puddles.
        splat_turf_weight = blend_w.x;
        splat_puddle_perm = blend_w.w;
        let dominant = max(max(blend_w.x, blend_w.y), max(blend_w.z, blend_w.w));
        let seam_mix = clamp(1.0 - dominant, 0.0, 0.5);
        let transition_ao = 1.0 - seam_mix * 0.28;

        // The seam between layers is occlusion too, and goes where the cavity went.
        pbr_input.material.base_color = vec4<f32>(
            pbr_input.material.base_color.rgb * out_albedo,
            pbr_input.material.base_color.a,
        );
        pbr_input.diffuse_occlusion *= out_ao * transition_ao;
        pbr_input.material.perceptual_roughness = out_rough;
        pbr_input.material.metallic = out_metal;
        if length(out_wn) > 1e-5 {
            pbr_input.N = normalize(out_wn);
        }
    }
    // A wall, floor or prop: its own four maps, through the lattice.
    @if(VERTEX_UVS_A && !ASHLAR_TERRAIN_SPLAT) {
        let base_uv = (pbr_input.material.uv_transform * vec3<f32>(in.uv, 1.0)).xy;
        let uv_dx = dpdx(base_uv);
        let uv_dy = dpdy(base_uv);
        var sample_uv = base_uv;
        var pom_cavity = 1.0;
        let parallax_depth = ashlar_parallax_depth();
        @if(VERTEX_TANGENTS) let tbn = calculate_tbn_mikktspace(pbr_input.world_normal, in.world_tangent);
        @if(VERTEX_TANGENTS) if parallax_depth > 0.0 && !is_water && cam_dist < 13.5 {
            let pom_fade = smoothstep(13.5, 3.0, cam_dist);
            let t_len = length(tbn[0]);
            let b_len = length(tbn[1]);
            let n_len = length(tbn[2]);
            if t_len > 1e-5 && b_len > 1e-5 && n_len > 1e-5 {
                let t_dir = tbn[0] / t_len;
                let b_dir = tbn[1] / b_len;
                let n_dir = tbn[2] / n_len;
                let view_to_frag = -pbr_input.V;
                let raw_steep = abs(dot(view_to_frag, n_dir));
                let graze_fade = smoothstep(0.08, 0.30, raw_steep);
                let eff_depth = parallax_depth * pom_fade * graze_fade;
                if eff_depth > 0.0004 {
                    let steepness = max(raw_steep, 0.28);
                    let meters_offset = vec2<f32>(
                        dot(view_to_frag, t_dir),
                        -dot(view_to_frag, b_dir),
                    ) * (eff_depth / steepness);
                    let total_delta_uv = (pbr_input.material.uv_transform * vec3<f32>(meters_offset, 0.0)).xy;
                    let h_dims = vec2<f32>(textureDimensions(ashlar_height_texture, 0));
                    let gx = uv_dx * h_dims;
                    let gy = uv_dy * h_dims;
                    let max_lod = f32(textureNumLevels(ashlar_height_texture) - 1u);
                    let pom_lod = clamp(
                        0.5 * log2(max(max(dot(gx, gx), dot(gy, gy)), 1e-8)) + view.mip_bias,
                        0.0,
                        max_lod,
                    );
                    let pom = ashlar_pom_raymarch(base_uv, total_delta_uv, raw_steep, pom_lod);
                    sample_uv = pom.uv;
                    pom_cavity = 1.0 - pom.cavity_depth * clamp(eff_depth * 14.0, 0.0, 0.36);
                }
            }
        }
        let read = ashlar_read(sample_uv, uv_dx, uv_dy);
        if parallax_depth > 0.0 && ashlar_anti_tiling.weather_wetness.z > 0.005 {
            surface_height = ashlar_sample_height(sample_uv, 1.0);
        } else {
            let lum = dot(read.base_color.rgb, vec3<f32>(0.299, 0.587, 0.114));
            surface_height = clamp(0.5 + (lum - 0.5) * 0.24 - (1.0 - read.orm.x) * 0.52, 0.0, 1.0);
        }
        // The relief's cavity is occlusion, and occlusion is what indirect
        // light is multiplied by. It stays out of the albedo, which direct
        // light reads too.
        pbr_input.material.base_color *= read.base_color;
        map_albedo = read.base_color.rgb;
        pbr_input.diffuse_occlusion *= read.orm.x * pom_cavity;
        pbr_input.material.perceptual_roughness *= read.orm.y;
        pbr_input.material.metallic *= read.orm.z;
        @if(VERTEX_TANGENTS) if ashlar_anti_tiling.maps.y > 0.5 {
            let double_sided = (pbr_input.material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_DOUBLE_SIDED_BIT) != 0u;
            var nt = read.normal;
            if double_sided && !is_front {
                nt = -nt;
            }
            pbr_input.N = normalize(tbn * nt);
        }
    }
    // The game's shade colour, outside the UV guard so a mesh without UVs takes it too.
    pbr_input.diffuse_occlusion *= ashlar_anti_tiling.shade.xyz;
    @if(VERTEX_OUTPUT_INSTANCE_INDEX) let origin_pos = get_world_from_local(in.instance_index)[3].xyz;
    @if(VERTEX_OUTPUT_INSTANCE_INDEX) let tag_info = ashlar_unpack_tag(
        get_tag(in.instance_index),
        origin_pos.y,
    );
    @if(VERTEX_OUTPUT_INSTANCE_INDEX) let painted = ashlar_gradient_from_info(in.world_position.y, tag_info);
    @if(!VERTEX_OUTPUT_INSTANCE_INDEX) let origin_pos = vec3<f32>(0.0);
    @if(!VERTEX_OUTPUT_INSTANCE_INDEX) var tag_info: AshlarTagInfo;
    @if(!VERTEX_OUTPUT_INSTANCE_INDEX) tag_info.base_y = 0.0;
    @if(!VERTEX_OUTPUT_INSTANCE_INDEX) tag_info.has_gradient = true;
    @if(!VERTEX_OUTPUT_INSTANCE_INDEX) tag_info.tint = vec3<f32>(1.0);
    @if(!VERTEX_OUTPUT_INSTANCE_INDEX) tag_info.wetness = 0.0;
    @if(!VERTEX_OUTPUT_INSTANCE_INDEX) tag_info.wear = 0.0;
    @if(!VERTEX_OUTPUT_INSTANCE_INDEX) tag_info.seed = 0u;
    @if(!VERTEX_OUTPUT_INSTANCE_INDEX) let painted = vec3<f32>(1.0);
    let variation = ashlar_variation(in.world_position.xyz + vec3<f32>(f32(tag_info.seed) * 19.3, 0.0, f32(tag_info.seed) * 31.7));

    // Per-instance curvature edge-wear & cavity grime + wetness modulation.
    let convex_edge = max(signed_curv, 0.0);
    let cavity = max(-signed_curv, 0.0) + (1.0 - local_ao) * 0.5;
    let wear_albedo = 1.0 + tag_info.wear * (convex_edge * 0.28 - cavity * 0.32);
    let dielectric = 1.0 - pbr_input.material.metallic;
    let wet_darken = mix(1.0, 0.58, tag_info.wetness * dielectric);

    // A scatter plant carries a tint of its own where the instance index
    // names its tile, not it.
    @if(ASHLAR_COMPACT_VERTEX) let plant_tint = ashlar_plant_tint(in.color.w);
    @if(!ASHLAR_COMPACT_VERTEX) let plant_tint = vec3<f32>(1.0);
    var smart_color = pbr_input.material.base_color.rgb * variation.x * painted * tag_info.tint * plant_tint * wear_albedo * wet_darken;
    var smart_rough = pbr_input.material.perceptual_roughness * variation.y + tag_info.wear * convex_edge * 0.14;
    var smart_metal = pbr_input.material.metallic;
    var moss_amount = 0.0;

    let sp = ashlar_anti_tiling.smart;
    let tint_var = ashlar_anti_tiling.smart_extra.x;
    if tint_var > 0.0 {
        let inst_cell = vec2<i32>(
            i32(floor(origin_pos.x * 2.0)) + i32(tag_info.seed) * 37,
            i32(floor(origin_pos.z * 2.0)) + i32(tag_info.seed) * 91,
        );
        let h_val = ashlar_hash(inst_cell) * 2.0 - 1.0;
        let h_warm = ashlar_hash(inst_cell + vec2<i32>(613, 1999)) * 2.0 - 1.0;
        let shift = vec3<f32>(
            1.0 + tint_var * (h_val * 0.14 + h_warm * 0.06),
            1.0 + tint_var * (h_val * 0.14),
            1.0 + tint_var * (h_val * 0.14 - h_warm * 0.06),
        );
        smart_color *= max(shift, vec3<f32>(0.2));
    }
    if any(sp > vec4<f32>(0.0)) {
        let wp = in.world_position.xyz;
        let n_fine = ashlar_value_noise(wp * 1.85 + vec3<f32>(11.3, 5.7, 23.1)) * 0.65
            + ashlar_value_noise(wp * 5.2 + vec3<f32>(3.1, 17.9, 9.4)) * 0.35;
        let n_patch = ashlar_value_noise(wp * 0.55 + vec3<f32>(41.0, 13.0, 29.0)) * 0.65
            + n_fine * 0.35;

        // 1. Convex edge abrasion (`edge_wear`).
        if sp.x > 0.0 {
            let edge_mask = clamp(
                smoothstep(0.04, 0.44, convex_edge) * smoothstep(0.26, 0.78, n_fine),
                0.0,
                1.0,
            ) * sp.x;
            if smart_metal > 0.35 {
                smart_color = mix(smart_color, max(smart_color * 1.35, vec3<f32>(0.55)), edge_mask * 0.65);
                smart_rough -= 0.18 * edge_mask;
                smart_metal = clamp(smart_metal + 0.35 * edge_mask, 0.0, 1.0);
            } else {
                let worn_stone = max(smart_color * 1.32, vec3<f32>(0.38, 0.36, 0.33));
                smart_color = mix(smart_color, worn_stone, edge_mask * 0.72);
                smart_rough += 0.08 * edge_mask;
            }
        }

        // 2. Concave & short-range AO grime (`cavity_grime`).
        if sp.y > 0.0 {
            let deep_ao = smoothstep(0.24, 0.72, 1.0 - local_ao);
            let grime_raw = clamp(max(-signed_curv, 0.0) * 1.25 + deep_ao * 1.15, 0.0, 1.0);
            let grime_mask = clamp(grime_raw * (0.55 + 0.75 * n_fine), 0.0, 1.0) * sp.y;
            smart_color *= mix(vec3<f32>(1.0), vec3<f32>(0.32, 0.29, 0.25), grime_mask);
            smart_rough += 0.20 * grime_mask;
            smart_metal *= 1.0 - 0.45 * grime_mask;
        }

        // 3. Outdoor upward-facing moss / lichen (`moss`), gated by `sky_vis` & `N.y`.
        if sp.z > 0.0 {
            let up_face = smoothstep(0.18, 0.72, pbr_input.N.y);
            let outdoor = smoothstep(0.22, 0.68, sky_vis);
            let growth = smoothstep(0.40, 0.76, n_patch + (1.0 - local_ao) * 0.18);
            let moss_mask = clamp(up_face * outdoor * growth, 0.0, 1.0) * sp.z;
            moss_amount = moss_mask;
            let moss_rgb = vec3<f32>(0.10, 0.16, 0.06) * mix(0.78, 1.22, n_fine);
            smart_color = mix(smart_color, moss_rgb, moss_mask * 0.85);
            smart_rough = mix(smart_rough, 0.92, moss_mask * 0.85);
            smart_metal *= 1.0 - moss_mask;
        }

        // 4. Capillary ground-contact damp (`rising_damp`).
        if sp.w > 0.0 && tag_info.has_gradient {
            let damp_top = (0.65 + 1.35 * sp.w) * (0.65 + 0.70 * n_patch);
            let h_above = wp.y - tag_info.base_y;
            let damp_mask = clamp(
                (1.0 - smoothstep(0.0, damp_top, max(h_above, 0.0))) * step(-0.25, h_above),
                0.0,
                1.0,
            ) * sp.w;
            smart_color *= mix(vec3<f32>(1.0), vec3<f32>(0.46, 0.44, 0.40), damp_mask * dielectric);
            smart_rough = mix(smart_rough, 0.26, damp_mask * 0.55 * dielectric);
        }
    }

    // A window's emissive takes its glazing's colour, or none, by the cell
    // its UV falls in; see `WindowLights`.
    @if(VERTEX_UVS_A) if ashlar_anti_tiling.window_grid.x > 0.0 {
        let window_uv = (pbr_input.material.uv_transform * vec3<f32>(in.uv, 1.0)).xy;
        let cell = floor(window_uv * ashlar_anti_tiling.window_grid.xy);
        let glazing = ashlar_window_glazing(cell);
        let seen = ashlar_window_seen(in.world_position.xyz, window_uv, pbr_input);
        pbr_input.material.emissive = vec4<f32>(
            pbr_input.material.emissive.rgb * ashlar_anti_tiling.window_glazing[glazing].xyz * seen,
            pbr_input.material.emissive.a,
        );
        // Glass the reveal hides is the jamb's side: matte, not a mirror.
        pbr_input.material.metallic *= seen;
        pbr_input.material.perceptual_roughness =
            mix(0.9, pbr_input.material.perceptual_roughness, seen);
    }

    if ashlar_anti_tiling.interior_room.z > 0.0 {
        let im = ashlar_interior_mapping(
            in.world_position.xyz,
            pbr_input.world_normal,
            pbr_input.N,
            origin_pos,
            tag_info,
        );
        let trans = 1.0 - im.fresnel;
        // The virtual room's walls go in as albedo, so the scene's lights
        // light them as if they were the facade; `mapped_room_light` takes
        // that down by day. Its lamps are emission, and follow `window_glow`.
        let room_light = max(ashlar_anti_tiling.interior_windows.x, 0.0);
        let room_glow = max(ashlar_anti_tiling.interior_light.w, 0.0);
        smart_color = smart_color * im.fresnel + im.diffuse * (trans * room_light);
        pbr_input.material.emissive = vec4<f32>(
            pbr_input.material.emissive.rgb + im.emissive * (trans * room_glow),
            pbr_input.material.emissive.a,
        );
    }

    // Close-up sub-centimetre surface grain normal perturbation (`micro_detail`),
    // fading out smoothly beyond 15 m to eliminate distant specular aliasing.
    let micro_strength = max(ashlar_anti_tiling.smart_extra.y, splat_micro_detail);
    if micro_strength > 0.0 {
        let micro_fade = smoothstep(15.5, 2.2, cam_dist) * micro_strength;
        if micro_fade > 0.004 {
            let p_m = in.world_position.xyz * 28.0;
            let h0 = ashlar_micro_grain(p_m);
            let grad = vec3<f32>(
                ashlar_micro_grain(p_m + vec3<f32>(0.08, 0.0, 0.0)) - h0,
                ashlar_micro_grain(p_m + vec3<f32>(0.0, 0.08, 0.0)) - h0,
                ashlar_micro_grain(p_m + vec3<f32>(0.0, 0.0, 0.08)) - h0,
            ) / 0.08;
            let surf_grad = grad - pbr_input.N * dot(grad, pbr_input.N);
            pbr_input.N = normalize(pbr_input.N - surf_grad * (micro_fade * 0.28));
            smart_color *= 1.0 + (h0 - 0.5) * (micro_fade * 0.14);
        }
    }

    // Botanical canopy warm chlorophyll scatter (`foliage_translucency`), lifting
    // sunlit outer-crown foliage while preserving deep inner-crown AO contrast.
    let translucency = ashlar_anti_tiling.smart_extra.z;
    if translucency > 0.0 {
        let canopy_open = smoothstep(0.28, 0.90, sky_vis) * smoothstep(0.25, 0.85, local_ao);
        let warm_scatter = vec3<f32>(1.14, 1.18, 0.88);
        smart_color *= mix(vec3<f32>(1.0), warm_scatter, canopy_open * translucency * 0.65);
    }

    // Geometric macro normal (respecting double-sided backfaces) for weather slope,
    // puddle drainage, and Marmoset horizon specular occlusion.
    let double_sided_mat = (pbr_input.material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_DOUBLE_SIDED_BIT) != 0u;
    let gn_len = length(pbr_input.world_normal);
    var geom_n = select(
        vec3<f32>(0.0, 1.0, 0.0),
        pbr_input.world_normal / max(gn_len, 1e-5),
        gn_len > 1e-5,
    );
    // With tangents Bevy leaves the back face's normal to the normal map to
    // turn, and there is no map on the base for it to turn; without them it
    // has turned the normal already.
    @if(VERTEX_TANGENTS) if double_sided_mat && !is_front {
        geom_n = -geom_n;
    }

    // Porous blade/moss canopies self-shadow grazing rays rather than reflecting
    // like a flat `F0 = 0.04` dielectric sheet, keeping grassy hillsides velvety matte.
    let fibrous_matte = clamp(max(splat_turf_weight, moss_amount * 0.85), 0.0, 1.0);

    // Dynamic weather wetness, standing cavity/relief puddles & concentric raindrop ripples.
    let weather = ashlar_anti_tiling.weather_wetness;
    let t_rain = globals.time * weather.w + 1.17;
    let rain_dist_fade = smoothstep(26.0, 2.5, cam_dist);
    let rain_shelter = smoothstep(0.20, 0.68, sky_vis);
    var puddle_flat = 0.0;
    if !is_water && (weather.x > 0.0 || weather.y > 0.0 || weather.z > 0.0) {
        let wp = in.world_position.xyz;
        let scene_wet = weather.x * rain_shelter;
        let porous = smoothstep(0.22, 0.85, smart_rough) * dielectric;
        if scene_wet > 0.002 {
            // Porous dielectrics darken & enrich chroma via internal water-film refraction;
            // fibrous turf/moss stays matte (`0.84`), leaves stay soft (`0.54`), stone/brick turns glossy (`0.13`).
            let wet_tint = pow(max(smart_color, vec3<f32>(1e-4)), vec3<f32>(1.14)) * 0.50;
            let base_wet_rough = select(0.13, 0.54, translucency > 0.0);
            let min_wet_rough = mix(base_wet_rough, 0.84, fibrous_matte);
            let rough_pull = (0.35 + 0.50 * porous) * (1.0 - fibrous_matte * 0.82);
            smart_color = mix(smart_color, wet_tint, scene_wet * porous * (0.85 - fibrous_matte * 0.25));
            smart_rough = mix(smart_rough, max(min_wet_rough, smart_rough * 0.35), scene_wet * rough_pull);
            // The film on level ground is near a mirror seen at a grazing angle and
            // unchanged seen from above: a wet road streaks a lamp's light toward
            // the eye and stays dull underfoot. Above the puddles' own floor.
            let film_ground = smoothstep(0.955, 0.994, geom_n.y) * (1.0 - fibrous_matte);
            let film_graze = pow(1.0 - saturate(dot(pbr_input.N, pbr_input.V)), 3.0);
            smart_rough = mix(smart_rough, min(smart_rough, 0.10), scene_wet * film_ground * film_graze * 0.85);
        }

        // Subtle vertical masonry/timber rain runoff streaks on exposed outdoor walls.
        let wall_exposure = (1.0 - smoothstep(0.55, 0.86, abs(geom_n.y))) * rain_shelter * weather.y;
        if wall_exposure > 0.01 {
            let streak_p = vec3<f32>(wp.x * 5.4, wp.y * 0.82 + t_rain * 0.62, wp.z * 5.4);
            let streak = smoothstep(0.56, 0.84, ashlar_value_noise(streak_p)) * wall_exposure;
            smart_color *= 1.0 - 0.16 * streak * dielectric;
            smart_rough = mix(smart_rough, 0.075, streak * 0.80);
        }

        // Upward-facing standing puddles filling mortar joints & low road/courtyard basins first,
        // draining off slopes (`> ~14 deg`), convex coping arrises, and porous meadow turf.
        let puddle_allow = ashlar_anti_tiling.surface_polish.z * splat_puddle_perm;
        let flat_ground = smoothstep(0.955, 0.994, geom_n.y);
        let edge_drain = 1.0 - smoothstep(0.06, 0.28, convex_edge);
        let eff_puddle_cov = weather.z * rain_shelter * puddle_allow * flat_ground * edge_drain;
        if eff_puddle_cov > 0.005 {
            let basin = ashlar_value_noise(vec3<f32>(wp.xz * 0.52, 3.7)) * 0.64
                + ashlar_value_noise(vec3<f32>(wp.xz * 1.25 + vec2<f32>(11.3, 7.1), 9.1)) * 0.36;
            let relief_h = clamp(
                0.50 + (surface_height - 0.50) * 0.38 - (1.0 - local_ao) * 0.12 - max(-signed_curv, 0.0) * 0.12,
                0.0,
                1.0,
            );
            let water_level = mix(0.10, 0.72, eff_puddle_cov) + (basin - 0.50) * 0.74;
            let puddle_depth = clamp((water_level - relief_h) * 4.6, 0.0, 1.0);
            let meniscus = smoothstep(0.0, 0.18, puddle_depth);
            puddle_flat = smoothstep(0.08, 0.52, puddle_depth);

            smart_color = mix(
                smart_color,
                smart_color * vec3<f32>(0.52, 0.57, 0.62),
                puddle_flat * 0.68,
            );
            smart_rough = mix(smart_rough, 0.08, meniscus * 0.70);
            smart_rough = mix(smart_rough, 0.032, puddle_flat);
            smart_metal *= 1.0 - puddle_flat * 0.85;
            // Physical liquid water normal-incidence Fresnel `F0 = 0.02` (`0.16 * 0.35^2 = 0.0196`).
            pbr_input.material.reflectance = mix(pbr_input.material.reflectance, vec3<f32>(0.36), puddle_flat);

            var puddle_n = vec3<f32>(0.0, 1.0, 0.0);
            if weather.y > 0.005 && rain_dist_fade > 0.005 {
                let rip = ashlar_rain_ripples(wp.xz, t_rain, weather.y) * (0.42 * rain_dist_fade);
                puddle_n = normalize(vec3<f32>(-rip.x, 1.0, -rip.y));
            }
            pbr_input.N = normalize(mix(pbr_input.N, puddle_n, puddle_flat));
        }
    }

    // Physical water optics, trochoidal ripples, riverbed caustics & shoreline foam.
    var water_shore_feather = 1.0;
    if is_water {
        let clarity = max(ashlar_anti_tiling.water_optics.w, 0.05);
        let flow_speed = length(water_flow);
        let flowing = flow_speed > 0.02;
        var flow = ashlar_anti_tiling.water_waves.xy;
        if flowing {
            flow = water_flow / flow_speed;
        }
        let cross_f = vec2<f32>(-flow.y, flow.x);
        // Running water carries its detail with it, so the detail's own
        // motion is slowed and the flow moves it.
        let t_water = globals.time * ashlar_anti_tiling.smart_extra.w * select(1.0, 0.4, flowing) + 2.35;
        // The detail is read twice, each at a place carried upstream by the
        // flow for half a period either way, half a period apart. One read is
        // at full weight while the other jumps back, so the jump is not seen,
        // and the moment of the jump differs from place to place.
        let flow_period = 3.2;
        let flow_phase = globals.time / flow_period
            + ashlar_value_noise(vec3<f32>(in.world_position.xz * 0.13, 0.0)) * 2.0;
        let phase_a = fract(flow_phase);
        let phase_b = fract(flow_phase + 0.5);
        let flow_w = select(1.0, 1.0 - abs(2.0 * phase_a - 1.0), flowing);
        let flow_xz_a = in.world_position.xz - water_flow * ((phase_a - 0.5) * flow_period);
        let flow_xz_b = in.world_position.xz - water_flow * ((phase_b - 0.5) * flow_period);
        @if(ASHLAR_COMPACT_VERTEX) let depth_frac = clamp(in.color.z, 0.0, 1.0);
        @if(!ASHLAR_COMPACT_VERTEX) let depth_frac = 0.65;
        let obstacle_prox = clamp((0.86 - local_ao) * 2.2, 0.0, 1.0);

        let ndotv_flat = max(abs(dot(pbr_input.V, pbr_input.world_normal)), 0.18);
        var vert_depth_m = depth_frac * clarity * 1.35;
        var optical_path = vert_depth_m / ndotv_flat;
        var has_scene_depth = false;
        // Under a depth prepass the water reads how far the floor below it
        // stands; without one it keeps the vertex's depth fraction.
        @if(DEPTH_PREPASS) let bg_ndc_depth = prepass_utils::prepass_depth(in.position, 0u);
        @if(DEPTH_PREPASS) if bg_ndc_depth > 1e-5 {
            let bg_view_z = depth_ndc_to_view_z(bg_ndc_depth);
            let water_view_z = depth_ndc_to_view_z(in.position.z);
            let view_dz = max(water_view_z - bg_view_z, 0.0);
            let ray_scale = cam_dist / max(-water_view_z, 1e-3);
            let slant_m = view_dz * ray_scale;
            optical_path = slant_m;
            vert_depth_m = slant_m * max(abs(pbr_input.V.y), 0.16);
            has_scene_depth = true;
        }

        let eff_depth_frac = select(
            depth_frac,
            clamp(vert_depth_m / max(clarity * 1.35, 0.1), 0.0, 1.0),
            has_scene_depth,
        );
        let wave_amp = ashlar_anti_tiling.water_waves.z
            * (0.32 + 0.68 * smoothstep(0.0, 0.22, eff_depth_frac))
            * (1.0 + 0.35 * obstacle_prox);
        let fine_fade = smoothstep(42.0, 8.0, cam_dist);
        let sky_open = smoothstep(0.12, 0.85, sky_vis);
        var waves = ashlar_water_waves(flow_xz_a, flow, t_water, wave_amp, fine_fade);
        if flowing {
            waves = mix(
                ashlar_water_waves(flow_xz_b, flow, t_water, wave_amp, fine_fade),
                waves,
                flow_w,
            );
        }
        var rip_slope = vec2<f32>(0.0);
        if weather.y > 0.005 && rain_dist_fade > 0.005 && sky_open > 0.15 {
            rip_slope = ashlar_rain_ripples(in.world_position.xz, t_rain, weather.y * sky_open)
                * (0.22 * rain_dist_fade);
        }
        let swell = ashlar_swell_slope(in.world_position.xz, globals.time) * ashlar_swell_damp(depth_frac);
        // The long directional waves are a third of what they were: four
        // sines fanned about one direction read as stripes. The ripples
        // carry the surface's detail, each read at the flow's two places.
        let ripple_foot = max(length(wp_dx.xz), length(wp_dy.xz));
        let ripple_t = globals.time * ashlar_anti_tiling.smart_extra.w;
        var ripples = ashlar_water_ripples(flow_xz_a, ripple_t, ripple_foot);
        if flowing {
            ripples = mix(ashlar_water_ripples(flow_xz_b, ripple_t, ripple_foot), ripples, flow_w);
        }
        let ripple_gain = wave_amp / max(ashlar_anti_tiling.water_waves.z, 0.05)
            * (0.6 + 1.6 * ashlar_anti_tiling.water_waves.z)
            * (1.0 + 2.5 * max(ashlar_anti_tiling.wind.z, 0.0));
        waves = vec4<f32>(waves.xy * 0.33 + ripples.xy * ripple_gain, waves.zw);
        let ripple_lost = ripples.z * ripple_gain * ripple_gain;
        let wave_n = normalize(vec3<f32>(
            -(waves.x + rip_slope.x + swell.x),
            1.0,
            -(waves.y + rip_slope.y + swell.y),
        ));
        pbr_input.N = normalize(vec3<f32>(
            pbr_input.world_normal.x + wave_n.x,
            max(pbr_input.world_normal.y, 0.25) * wave_n.y,
            pbr_input.world_normal.z + wave_n.z,
        ));

        let ndotv = max(abs(dot(pbr_input.V, pbr_input.N)), 0.18);
        if !has_scene_depth {
            optical_path = vert_depth_m / ndotv;
        }
        let transmittance = exp(-optical_path / clarity);
        let shallow_caustic_fade = smoothstep(0.02, 0.14, vert_depth_m) * (1.0 - smoothstep(clarity * 0.85, clarity * 2.4, vert_depth_m));
        let caustic_glow = vec3<f32>(0.16, 0.25, 0.20) * waves.w * transmittance * sky_open * (0.45 + 0.55 * shallow_caustic_fade);
        var water_rgb = mix(
            ashlar_anti_tiling.water_optics.xyz,
            smart_color + caustic_glow,
            transmittance,
        );

        // Still water's foam drifts along the material's own flow; a
        // river's is carried by the vertex's.
        let foam_drift = select(t_water * 0.55, 0.0, flowing);
        let flow_uv = vec2<f32>(dot(flow_xz_a, flow) - foam_drift, dot(flow_xz_a, cross_f));
        var foam_tex = ashlar_value_noise(vec3<f32>(flow_uv * 3.8, t_water * 0.24)) * 0.56
            + ashlar_value_noise(vec3<f32>(flow_uv * 9.8 + vec2<f32>(17.3, 9.1), -t_water * 0.34)) * 0.44;
        if flowing {
            let flow_uv_b = vec2<f32>(dot(flow_xz_b, flow), dot(flow_xz_b, cross_f));
            foam_tex = mix(
                ashlar_value_noise(vec3<f32>(flow_uv_b * 3.8, t_water * 0.24)) * 0.56
                    + ashlar_value_noise(vec3<f32>(flow_uv_b * 9.8 + vec2<f32>(17.3, 9.1), -t_water * 0.34)) * 0.44,
                foam_tex,
                flow_w,
            );
        }
        water_shore_feather = select(
            smoothstep(0.0, 0.055, depth_frac),
            smoothstep(0.0, 0.085, optical_path) * smoothstep(0.0, 0.032, vert_depth_m),
            has_scene_depth,
        );
        let bank_foam = select(
            (1.0 - smoothstep(0.015, 0.11, depth_frac))
                * smoothstep(0.55, 0.85, foam_tex)
                * smoothstep(0.0, 0.025, depth_frac),
            smoothstep(0.005, 0.04, vert_depth_m)
                * (1.0 - smoothstep(0.03, 0.09, vert_depth_m))
                * smoothstep(0.46, 0.80, foam_tex + 0.12 * sin(t_water * 2.2 - vert_depth_m * 26.0)),
            has_scene_depth,
        );
        let wake_foam = obstacle_prox * smoothstep(0.42, 0.78, foam_tex + obstacle_prox * 0.18);
        // Lines of foam and bubbles drawn out along the current, which is how
        // running water shows which way it runs: noise that is long down the
        // flow and narrow across it, carried by it, and more of it the
        // faster the water. Each of the flow's two places has its own.
        var streak_foam = 0.0;
        if flowing {
            let lines_a = ashlar_value_noise(vec3<f32>(dot(flow_xz_a, cross_f) * 2.6, dot(flow_xz_a, flow) * 0.22, 3.1));
            let lines_b = ashlar_value_noise(vec3<f32>(dot(flow_xz_b, cross_f) * 2.6, dot(flow_xz_b, flow) * 0.22, 9.4));
            let lines = mix(lines_b, lines_a, flow_w);
            streak_foam = smoothstep(0.60, 0.78, lines)
                * smoothstep(0.35, 1.6, flow_speed)
                * smoothstep(0.30, 0.75, foam_tex);
        }
        let crest_foam = smoothstep(0.78, 0.97, waves.z)
            * smoothstep(0.48, 0.82, foam_tex)
            * ashlar_anti_tiling.water_waves.z;
        var foam = clamp(
            (bank_foam * 0.82 + wake_foam * 0.90 + crest_foam * 0.45 + streak_foam * 0.55)
                * ashlar_anti_tiling.water_waves.w,
            0.0,
            0.88,
        );
        // A sheer fall's sheet (`ashlar_terrain`): its vertices say how much
        // water it has in the wind weight's bits, and how far down it is
        // where level water has its depth. It is strands of white that
        // thicken as it falls, with what is behind it seen between them,
        // read in the river's own coordinates and carried down at
        // `ashlar_terrain::SHEET_PACE`.
        var sheet_cover = -1.0;
        @if(ASHLAR_COMPACT_VERTEX && VERTEX_UVS_A && !ASHLAR_SPLAT_WEIGHTS) {
            let pour = in.color.w;
            if pour > 0.0 {
                let fallen = clamp(in.color.z, 0.0, 1.0);
                let down = in.uv.y - 3.0 * globals.time;
                let streak = ashlar_value_noise(vec3<f32>(in.uv.x * 2.4, down * 0.42, 1.7));
                let strand = ashlar_value_noise(vec3<f32>(in.uv.x * 6.5, down * 0.3, 5.3));
                let water = pour * (1.25 - 0.4 * fallen);
                sheet_cover = smoothstep(0.92 - water, 1.06 - water, strand * 0.6 + streak * 0.4 + 0.2)
                    * smoothstep(0.06, 0.28, pour)
                    * (1.0 - smoothstep(0.84, 1.0, fallen + (strand - 0.5) * 0.5));
                let start = mix(0.7, 0.1, smoothstep(0.04, 0.62, fallen));
                foam = sheet_cover * smoothstep(start, start + 0.3, streak + 0.15) * 0.95;
                water_shore_feather = sheet_cover;
            }
        }

        smart_color = mix(water_rgb, vec3<f32>(0.76, 0.82, 0.86), foam);
        // The ripples a pixel cannot show widen its highlight, so far water
        // glitters where it would have striped.
        let still_rough = clamp(pbr_input.material.perceptual_roughness, 0.045, 0.28);
        smart_rough = mix(
            clamp(sqrt(still_rough * still_rough + ripple_lost * 5.0), 0.045, 0.62),
            0.74,
            foam,
        );
        smart_metal = 0.0;

        let omc = clamp(1.0 - clamp(dot(pbr_input.V, pbr_input.N), 0.0, 1.0), 0.0, 1.0);
        let omc2 = omc * omc;
        let fresnel = 0.022 + 0.978 * omc2 * omc2 * omc;
        let raw_alpha = clamp(
            mix(0.30, 0.94, 1.0 - transmittance) + fresnel * 0.72 + foam * 0.78,
            0.26,
            0.98,
        );
        let min_shore_alpha = select(0.04, 0.0, has_scene_depth);
        pbr_input.material.base_color.a = mix(min_shore_alpha, raw_alpha, water_shore_feather);
        // Water that refracts (`WaterProfile::refraction`) is not blended
        // over the frame: Bevy's specular transmission reads the frame
        // behind it, bent by this fragment's normal through the water's
        // depth and absorbed along the way, so the bed is seen through the
        // ripples and wobbles with them. How clear the fragment is falls with
        // the path through the water and with foam, and at the shore, where
        // there is no depth, it is all clear: the wet edge. What is not seen
        // through is the water's own colour, lit.
        if pbr_input.material.specular_transmission > 0.0 {
            // A sheet is a hand of water: clear where it has none, and
            // tinted a little where it has.
            let clear = select(
                mix(1.0, transmittance, water_shore_feather),
                1.0 - 0.3 * sheet_cover,
                sheet_cover >= 0.0,
            );
            // Bevy tints what comes through by the base colour and lights
            // the share that does not come through as a surface of that
            // same colour. Clear water needs a base near white, so the bed
            // keeps its own colour, and a near-white base that is lit at all
            // is a film of milk over the river. So the two are kept apart:
            // where the base is pale all of the light comes through and
            // none is left to light it, and only water deep enough to have
            // its own scatter colour for a base holds any back, and is lit
            // as the green-brown it is. How much comes through is the
            // water's depth alone; the profile's `refraction` says how far
            // it bends, which is the thickness below.
            let passes = mix(0.5, 1.0, smoothstep(0.0, 0.55, clear));
            pbr_input.material.specular_transmission = passes * (1.0 - foam);
            pbr_input.material.thickness = select(
                min(optical_path, clarity * 2.0) * 0.6,
                0.05,
                sheet_cover >= 0.0,
            );
            let scatter = min(ashlar_anti_tiling.water_optics.xyz * 1.15, vec3<f32>(1.0));
            smart_color = mix(
                mix(scatter, vec3<f32>(0.90, 0.97, 0.95), smoothstep(0.35, 1.0, clear)),
                vec3<f32>(0.76, 0.82, 0.86),
                foam,
            );
            pbr_input.material.base_color.a = 1.0;
        }
        // Keep open river water un-darkened by short-range obstacle AO while dimming
        // sky specular reflections naturally underneath enclosed bridge vaults.
        pbr_input.diffuse_occlusion = vec3<f32>(mix(0.35, 1.0, sky_open));
        pbr_input.specular_occlusion = mix(0.08, 1.0, sky_open * sky_open);
    }

    let sheen_rgb = clamp(ashlar_anti_tiling.lobe_sheen.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let sheen_rough = clamp(ashlar_anti_tiling.lobe_sheen.w, ASHLAR_SHEEN_MIN_ROUGHNESS, 1.0);
    let has_sheen = !is_water && max(sheen_rgb.x, max(sheen_rgb.y, sheen_rgb.z)) > 0.002;
    let is_stained_glass = ashlar_anti_tiling.lobe_glass.x > 0.5 && !is_water;

    // Under a coat the base is darker and more saturated, the way a varnished
    // board is against a bare one. A look, not a derivation: it is the base
    // colour raised to a power a little over one, so it only ever darkens.
    // The coat itself is Bevy's clearcoat.
    let coat_strength = clamp(pbr_input.material.clearcoat, 0.0, 1.0);
    if coat_strength > 0.002 && !is_water && !is_stained_glass {
        let sub_dielectric = clamp(1.0 - smart_metal, 0.0, 1.0);
        let enriched = pow(max(smart_color, vec3<f32>(1e-4)), vec3<f32>(1.18)) * 0.88;
        smart_color = mix(smart_color, enriched, coat_strength * 0.55 * sub_dielectric);
    }

    if !is_water && fibrous_matte > 0.005 {
        let matte_keep = fibrous_matte * (1.0 - puddle_flat);
        smart_rough = max(smart_rough, mix(0.0, 0.82, matte_keep));
        pbr_input.material.reflectance = mix(
            pbr_input.material.reflectance,
            vec3<f32>(0.16),
            matte_keep,
        );
        pbr_input.specular_occlusion *= mix(1.0, 0.24, matte_keep);
    }
    // A leaf is what its material says it is, by a flag of its own. Whether a
    // surface holds puddles says nothing about it: a window, a banner and a
    // fence hold none either, and are not matte.
    let is_thin_leaf = (u32(round(ashlar_anti_tiling.flags.x)) & ASHLAR_FLAG_THIN_LEAF) != 0u;
    if !is_water && is_thin_leaf {
        smart_rough = max(smart_rough, 0.64);
        pbr_input.material.reflectance = mix(
            pbr_input.material.reflectance,
            vec3<f32>(0.22),
            0.85,
        );
        pbr_input.specular_occlusion *= 0.45;
    }
    if has_sheen {
        // Cloth has no polished face to mirror anything: its dielectric
        // highlight is pulled most of the way down, and what it shows at
        // grazing angles is the sheen below.
        pbr_input.material.reflectance = mix(
            pbr_input.material.reflectance,
            vec3<f32>(0.18),
            0.78,
        );
        pbr_input.specular_occlusion *= 0.28;
    }

    // Stained glass. The lead cames are metal in the graph and stay solid;
    // the shards between them are dielectric and are glass, by `glass_pane`.
    // A shard passes light through Bevy's two transmissions, both set on the
    // material and here cut to the pane: specular transmission shows what is
    // behind it, refracted and tinted, and diffuse transmission is the haze
    // of the glass, lit from behind by every light. What tints both is the
    // pane's transmittance, by Beer and Lambert: the texel's colour is what
    // one optical thickness lets through, and the path through the pane is
    // the thickness over the cosine of the refracted ray.
    //
    // Bevy's read of the frame has a fault this cannot route round. On a
    // camera that tonemaps in the mesh shader, which is one without `Hdr`,
    // it undoes the tonemapping of each texel it reads by a ratio of two
    // lengths, and a black texel divides zero by zero: the fragment is lost
    // with everything that lit it, and a pane before black is black
    // (`bevy_core_pipeline`'s `approximate_inverse_tone_mapping`). An HDR
    // camera does not take that path.
    let glass_pane = select(
        0.0,
        clamp(1.0 - clamp(smart_metal, 0.0, 1.0) * 1.65, 0.0, 1.0),
        is_stained_glass,
    );
    if is_stained_glass {
        let glass_ior = max(pbr_input.material.ior, 1.0);
        let ndotv_glass = clamp(abs(dot(pbr_input.N, pbr_input.V)), 0.0, 1.0);
        let cos_refracted = sqrt(max(
            1.0 - (1.0 - ndotv_glass * ndotv_glass) / (glass_ior * glass_ior),
            0.08,
        ));
        let optical_path = clamp(ashlar_anti_tiling.lobe_glass.y, 0.05, 4.0) / cos_refracted;
        let transmittance = pow(
            clamp(smart_color, vec3<f32>(1e-4), vec3<f32>(1.0)),
            vec3<f32>(optical_path),
        );
        smart_color = mix(smart_color, transmittance, glass_pane);
        pbr_input.material.specular_transmission *= glass_pane;
        pbr_input.material.diffuse_transmission *= glass_pane;
    }

    // The coat lies on the surface the mesh has, not on the relief under it:
    // varnish and glaze level themselves.
    @if(STANDARD_MATERIAL_CLEARCOAT) pbr_input.clearcoat_N = geom_n;
    @if(STANDARD_MATERIAL_CLEARCOAT) if is_water {
        pbr_input.material.clearcoat = 0.0;
    }

    // Bevy's anisotropy, which it only fills in itself from an anisotropy
    // map: the direction the highlight stretches along is the mesh's tangent
    // turned by the material's rotation, in the plane of the shading normal.
    @if(STANDARD_MATERIAL_ANISOTROPY) {
        let up_ref = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(pbr_input.N.y) > 0.9);
        let fallback_t = normalize(cross(up_ref, pbr_input.N));
        @if(VERTEX_TANGENTS) let tbn_a = calculate_tbn_mikktspace(geom_n, in.world_tangent);
        @if(VERTEX_TANGENTS) let raw_t = tbn_a[0] - pbr_input.N * dot(tbn_a[0], pbr_input.N);
        @if(VERTEX_TANGENTS) let rt_len = length(raw_t);
        @if(VERTEX_TANGENTS) let base_t = select(fallback_t, raw_t / max(rt_len, 1e-5), rt_len > 1e-5);
        @if(!VERTEX_TANGENTS) let base_t = fallback_t;
        let base_b = normalize(cross(pbr_input.N, base_t));
        let aniso_turn = pbr_bindings::material.anisotropy_rotation;
        let aniso_t = normalize(base_t * aniso_turn.x + base_b * aniso_turn.y);
        pbr_input.anisotropy_strength = select(
            clamp(pbr_bindings::material.anisotropy_strength, 0.0, 1.0),
            0.0,
            is_water,
        );
        pbr_input.anisotropy_T = aniso_t;
        pbr_input.anisotropy_B = normalize(cross(pbr_input.N, aniso_t));
    }

    // Glazing: a pane drawn blended over what is behind it, with
    // premultiplied alpha. Its own colour covers `glazing.w` of the view, more
    // where a smudge darkens the albedo map. The smudge is read from the map's
    // texel alone, so a darker base colour, grime or rain does not cloud the
    // whole pane. The colour is premultiplied here, so Bevy's
    // diffuse light scales with the cover. The specular lobe and the
    // environment's reflection are not scaled by the base colour, so the
    // reflection is added on top at full strength whatever the cover. A
    // runtime branch on the uniform, not a shader def: every glazed pane
    // shares the wall's pipelines.
    let glazing = ashlar_anti_tiling.glazing;
    let is_glazing = glazing.w > 0.0 && !is_water;
    var surface_alpha = pbr_input.material.base_color.a;
    if is_glazing {
        let smudge = 1.0 - clamp(dot(map_albedo, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
        surface_alpha = clamp(glazing.w * (1.0 + 0.6 * smudge), 0.0, ASHLAR_GLAZING_MAX_COVER);
        smart_color = smart_color * clamp(glazing.rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * surface_alpha;
        smart_metal = 0.0;
    }
    pbr_input.material.base_color = vec4<f32>(
        max(smart_color, vec3<f32>(0.0)),
        surface_alpha,
    );
    pbr_input.material.metallic = clamp(smart_metal, 0.0, 1.0);
    let min_rough = select(0.089, 0.045, is_water || is_stained_glass || is_glazing || puddle_flat > 0.25);
    var final_rough = clamp(
        mix(smart_rough, 0.11, tag_info.wetness * 0.78 * dielectric * select(1.0, 0.0, is_water)),
        min_rough,
        1.0,
    );

    // Screen-space normal-variance Specular Anti-Aliasing (Kaplanyan & Antonov),
    // converting sub-pixel normal curvature into roughness variance to suppress shimmer
    // while leaving flat mirror puddles (`dpdx(N) == 0`) razor-sharp.
    let dn_dx = dpdx(pbr_input.N);
    let dn_dy = dpdy(pbr_input.N);
    let n_var = clamp((dot(dn_dx, dn_dx) + dot(dn_dy, dn_dy)) * 0.20, 0.0, 0.16);
    if n_var > 1e-5 {
        let alpha_lin = final_rough * final_rough;
        let alpha_aa = sqrt(clamp(alpha_lin * alpha_lin + n_var, 0.0, 1.0));
        final_rough = clamp(sqrt(alpha_aa), min_rough, 1.0);
    }
    pbr_input.material.perceptual_roughness = final_rough;

    // Marmoset / Schüssler Horizon Specular Occlusion + steep normal-tilt cavity self-AO:
    // extinguishes impossible sub-horizon environment reflections in deep rock/mortar crevices.
    let eff_horizon = ashlar_anti_tiling.surface_polish.y * (1.0 - puddle_flat * 0.92) * select(1.0, 0.0, is_water);
    if eff_horizon > 0.0 {
        let r_dir = reflect(-pbr_input.V, pbr_input.N);
        let horizon = clamp(1.0 + eff_horizon * dot(r_dir, geom_n), 0.0, 1.0);
        pbr_input.specular_occlusion *= horizon * horizon;
        let n_tilt = 1.0 - clamp(dot(pbr_input.N, geom_n), 0.0, 1.0);
        pbr_input.diffuse_occlusion *= 1.0 - clamp(n_tilt * n_tilt * 0.40 * eff_horizon, 0.0, 0.34);
    }

    // Bevy lights with the mesh's normal in three places: the bias of each
    // shadow lookup, the coat, and where the far side of a transmitting
    // sheet is taken to be, a thickness behind the face. On the back of a
    // double-sided face that normal has to point at the viewer, or the far
    // side is looked for on the near one and the sheet shadows the light it
    // should pass.
    pbr_input.world_normal = geom_n;
    pbr_input.material.base_color = alpha_discard(pbr_input.material.flags, pbr_input.material.alpha_cutoff, pbr_input.material.base_color);
    var out: FragmentOutput;
    let is_lit_mat = (pbr_input.material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT) == 0u;
    if is_lit_mat {
        out.color = apply_pbr_lighting(pbr_input);
    } else {
        out.color = pbr_input.material.base_color;
    }

    // The interior bounce (`AshlarInteriorLight::bounce`): light that has
    // gone round a room the sky gate shuts out, on the diffuse albedo, in
    // proportion to how shut the surface is, under the same occlusion the
    // sky would have had. Bevy's ambient light and SSAO act through that
    // occlusion, and the gate takes both out of a room; this is what they
    // would have given back. Not on water, glass or a terrain, which the sky
    // reaches. Before the sheen, so cloth is dimmed under it as under any
    // light. Zero bounce, the default, adds zero; so does an open sky.
    let interior_bounce = max(ashlar_anti_tiling.interior_light.xyz, vec3<f32>(0.0));
    if is_lit_mat && !is_water && !is_glazing && !is_stained_glass && !is_splat
            && sky_gate < 1.0 && any(interior_bounce > vec3<f32>(0.0)) {
        let room_occlusion = pbr_input.diffuse_occlusion / sky_through;
        let bounce_albedo = pbr_input.material.base_color.rgb
            * (1.0 - pbr_input.material.metallic);
        out.color = vec4<f32>(
            out.color.rgb + bounce_albedo * interior_bounce * room_occlusion
                * ((1.0 - sky_gate) * view.exposure),
            out.color.a,
        );
    }

    // Sheen. Bevy has no cloth lobe, so this one is drawn here, on top of its
    // lighting: for each directional light and each point and spot light of
    // the fragment's cluster, under that light's own shadow, and for the
    // environment (the ambient light, and the view's environment map where
    // it has one) at the lobe's albedo. A rect light adds none.
    // What is under the sheen is dimmed by the share of light the sheen
    // sends back, so cloth in a uniformly lit room is never brighter than
    // the room: the sheen's tint is held to one, its albedo to one, and the
    // lobe is scaled down where it alone would pass that. The dimming is of
    // everything under the fibres, whichever light it came from and what the
    // surface emits too: so under a rect light alone cloth is dimmed and
    // given nothing back.
    if is_lit_mat && has_sheen {
        let ndotv_sheen = clamp(dot(pbr_input.N, pbr_input.V), 0.0, 1.0);
        let albedo_bound = ashlar_sheen_albedo_bound(ndotv_sheen, sheen_rough);
        let sheen_albedo = min(albedo_bound, 1.0);
        let lobe_scale = sheen_albedo / albedo_bound;
        let view_z_sheen = dot(
            vec4<f32>(
                view.view_from_world[0].z,
                view.view_from_world[1].z,
                view.view_from_world[2].z,
                view.view_from_world[3].z,
            ),
            pbr_input.world_position,
        );
        let recv_shadow_sheen = (pbr_input.flags & mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT) != 0u;
        var sheen_light = vec3<f32>(0.0);
        let n_dir_sheen = lights.n_directional_lights;
        for (var li = 0u; li < n_dir_sheen; li = li + 1u) {
            let dlight = &lights.directional_lights[li];
            let l_dir = (*dlight).direction_to_light;
            let ndotl = clamp(dot(pbr_input.N, l_dir), 0.0, 1.0);
            if ndotl <= 0.0 {
                continue;
            }
            var d_shadow = 1.0;
            if recv_shadow_sheen && ((*dlight).flags & mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
                d_shadow = shadows::fetch_directional_shadow(
                    li,
                    pbr_input.world_position,
                    pbr_input.world_normal,
                    view_z_sheen,
                    pbr_input.frag_coord.xy,
                );
            }
            let h_vec = normalize(pbr_input.V + l_dir);
            let ndoth = clamp(dot(pbr_input.N, h_vec), 0.0, 1.0);
            sheen_light += (*dlight).color.rgb
                * (ashlar_sheen_lobe(ndotl, ndotv_sheen, ndoth, sheen_rough) * lobe_scale * ndotl * d_shadow);
        }
        // The point lights of the fragment's cluster, then its spot lights:
        // the two runs Bevy's own loops make, in one.
        let sheen_cluster = clustering::view_fragment_cluster_index(
            pbr_input.frag_coord.xy,
            view_z_sheen,
            pbr_input.is_orthographic,
        );
        var sheen_ranges = clustering::unpack_clusterable_object_index_ranges(sheen_cluster);
        for (var ci = sheen_ranges.first_point_light_index_offset;
                ci < sheen_ranges.first_reflection_probe_index_offset;
                ci = ci + 1u) {
            let light_id = clustering::get_clusterable_object_id(ci);
            let local = ashlar_local_light(
                light_id,
                ci >= sheen_ranges.first_spot_light_index_offset,
                pbr_input.world_position,
                pbr_input.world_normal,
                pbr_input.frag_coord.xy,
                recv_shadow_sheen,
            );
            let ndotl = clamp(dot(pbr_input.N, local.xyz), 0.0, 1.0);
            if ndotl <= 0.0 || local.w <= 0.0 {
                continue;
            }
            let h_vec = normalize(pbr_input.V + local.xyz);
            let ndoth = clamp(dot(pbr_input.N, h_vec), 0.0, 1.0);
            sheen_light += clustered_lights.data[light_id].color_inverse_square_range.rgb
                * (ashlar_sheen_lobe(ndotl, ndotv_sheen, ndoth, sheen_rough) * lobe_scale * ndotl * local.w);
        }
        // What the environment gives a white, matte surface facing the shading
        // normal, which is the mean radiance the broad lobe gathers: Bevy's
        // ambient light as Bevy draws it, and the environment map read
        // through Bevy's own function, so light probes and the view's
        // rotation and intensity are its.
        var sheen_environment = ambient::ambient_light(
            pbr_input.world_position,
            pbr_input.N,
            pbr_input.V,
            ndotv_sheen,
            vec3<f32>(1.0),
            vec3<f32>(0.0),
            1.0,
            vec3<f32>(1.0),
        );
        @if(ENVIRONMENT_MAP) var probe: lighting::LightingInput;
        @if(ENVIRONMENT_MAP) probe.layers[lighting::LAYER_BASE].NdotV = 1.0;
        @if(ENVIRONMENT_MAP) probe.layers[lighting::LAYER_BASE].N = pbr_input.N;
        @if(ENVIRONMENT_MAP) probe.layers[lighting::LAYER_BASE].R = pbr_input.N;
        @if(ENVIRONMENT_MAP) probe.layers[lighting::LAYER_BASE].perceptual_roughness = 1.0;
        @if(ENVIRONMENT_MAP) probe.layers[lighting::LAYER_BASE].roughness = 1.0;
        @if(ENVIRONMENT_MAP) probe.P = pbr_input.world_position.xyz;
        @if(ENVIRONMENT_MAP) probe.V = pbr_input.V;
        @if(ENVIRONMENT_MAP) probe.diffuse_color = vec3<f32>(1.0);
        @if(ENVIRONMENT_MAP) probe.metallic = 0.0;
        @if(ENVIRONMENT_MAP) probe.F0_dielectric = vec3<f32>(0.0);
        @if(ENVIRONMENT_MAP) probe.F0_metallic = vec3<f32>(0.0);
        @if(ENVIRONMENT_MAP) probe.F_ab = vec2<f32>(0.0);
        @if(ENVIRONMENT_MAP && STANDARD_MATERIAL_CLEARCOAT) probe.clearcoat_strength = 0.0;
        @if(ENVIRONMENT_MAP && STANDARD_MATERIAL_CLEARCOAT) probe.layers[lighting::LAYER_CLEARCOAT].NdotV = 1.0;
        @if(ENVIRONMENT_MAP && STANDARD_MATERIAL_CLEARCOAT) probe.layers[lighting::LAYER_CLEARCOAT].N = pbr_input.N;
        @if(ENVIRONMENT_MAP && STANDARD_MATERIAL_CLEARCOAT) probe.layers[lighting::LAYER_CLEARCOAT].R = pbr_input.N;
        @if(ENVIRONMENT_MAP && STANDARD_MATERIAL_CLEARCOAT) probe.layers[lighting::LAYER_CLEARCOAT].perceptual_roughness = 1.0;
        @if(ENVIRONMENT_MAP && STANDARD_MATERIAL_CLEARCOAT) probe.layers[lighting::LAYER_CLEARCOAT].roughness = 1.0;
        @if(ENVIRONMENT_MAP) sheen_environment += environment_map::environment_map_light(&probe, &sheen_ranges, false).diffuse;
        sheen_light += sheen_environment * pbr_input.diffuse_occlusion * sheen_albedo;
        let sheen_cover = max(sheen_rgb.x, max(sheen_rgb.y, sheen_rgb.z)) * sheen_albedo;
        out.color = vec4<f32>(
            out.color.rgb * (1.0 - sheen_cover) + sheen_rgb * sheen_light * view.exposure,
            out.color.a,
        );
    }

    // Wrap scatter, which stands in for subsurface scattering. Light that
    // enters wax, snow, a leaf or a blade of grass leaves it a little way
    // off, so the lit side is dimmer than Lambert's and the terminator is
    // not a line. For each directional light the diffuse term is moved from
    // Lambert's cosine toward a cosine wrapped past the terminator and
    // normalised to return the same light over the sphere; what is added in
    // the wrap is tinted, with the tint held to one, and what is taken from
    // the lit side is not, so the surface returns no more than it did. A
    // point or a spot light is not scattered, nor is the environment.
    //
    // A thin leaf takes none of it. Light that enters a sheet comes out of
    // its other face, which is Bevy's diffuse transmission and is already
    // taken out of the lit side; a wrap on top would dim a sunlit leaf twice.
    //
    // What is taken from the lit side is cut by the shadow Bevy lit the
    // surface under, the same lookup and the same contact shadow, so no more
    // is taken than Bevy put there. What is added past the terminator is cut
    // by the shadow a little nearer the light (`ASHLAR_SCATTER_REACH`), since
    // the surface there shadows itself.
    //
    // Under a light that casts no shadow the wrap reaches faces turned up to
    // `wrap` away from it, on a wall as on a ball, so it is shut out of rooms
    // the bake says see no sky, where a directional light has no business.
    if is_lit_mat && ashlar_anti_tiling.surface_polish.w > 0.0 && !is_water && !is_thin_leaf {
        let scatter = clamp(
            select(ashlar_anti_tiling.surface_polish.w, splat_sss_strength, is_splat)
                * (1.0 - puddle_flat * 0.75)
                * smoothstep(0.05, 0.48, sky_vis),
            0.0,
            1.0,
        );
        if scatter > 0.002 {
            let raw_tint = max(ashlar_anti_tiling.subsurface.rgb, vec3<f32>(0.0));
            let tint = raw_tint / max(max(raw_tint.x, max(raw_tint.y, raw_tint.z)), 1.0);
            let wrap = clamp(ashlar_anti_tiling.subsurface.w, 0.0, 1.0);
            let wrap_norm = 1.0 / ((1.0 + wrap) * (1.0 + wrap));
            // What Bevy lit as diffuse: the base colour less what is metal
            // and what is transmitted.
            let diffuse_albedo = pbr_input.material.base_color.rgb
                * ((1.0 - pbr_input.material.metallic)
                    * (1.0 - pbr_input.material.specular_transmission)
                    * (1.0 - pbr_input.material.diffuse_transmission));
            let view_z = dot(
                vec4<f32>(
                    view.view_from_world[0].z,
                    view.view_from_world[1].z,
                    view.view_from_world[2].z,
                    view.view_from_world[3].z,
                ),
                pbr_input.world_position,
            );
            let recv_shadow = (pbr_input.flags & mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT) != 0u;
            var moved = vec3<f32>(0.0);
            let n_dir_lights = lights.n_directional_lights;
            for (var li = 0u; li < n_dir_lights; li = li + 1u) {
                let dlight = &lights.directional_lights[li];
                let l_dir = (*dlight).direction_to_light;
                let ndotl = dot(pbr_input.N, l_dir);
                let delta = max(ndotl + wrap, 0.0) * wrap_norm - max(ndotl, 0.0);
                if abs(delta) < 1e-4 {
                    continue;
                }
                var d_shadow = 1.0;
                if recv_shadow && ((*dlight).flags & mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
                    let reach = select(0.0, ASHLAR_SCATTER_REACH, delta > 0.0);
                    let probe_pos = vec4<f32>(
                        pbr_input.world_position.xyz + l_dir * reach,
                        pbr_input.world_position.w,
                    );
                    d_shadow = shadows::fetch_directional_shadow(
                        li,
                        probe_pos,
                        pbr_input.world_normal,
                        view_z,
                        pbr_input.frag_coord.xy,
                    );
                }
                @if(CONTACT_SHADOWS && DEPTH_PREPASS) if delta < 0.0 && recv_shadow && d_shadow > 0.0
                        && contact_shadows_settings.linear_steps > 0u
                        && ((*dlight).flags & mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_CONTACT_SHADOWS_ENABLED_BIT) != 0u {
                    d_shadow *= calculate_contact_shadow(
                        pbr_input.world_position.xyz,
                        pbr_input.frag_coord.xy,
                        l_dir,
                        contact_shadows_settings.linear_steps,
                    );
                }
                moved += (*dlight).color.rgb * (d_shadow * delta) * select(vec3<f32>(1.0), tint, delta > 0.0);
            }
            out.color = vec4<f32>(
                max(
                    out.color.rgb + diffuse_albedo * moved * (scatter * 0.31830987 * view.exposure),
                    vec3<f32>(0.0),
                ),
                out.color.a,
            );
        }
    }

    if is_water {
        // Preserve bright sun, moon and lantern specular glints over clear shallow water
        // where `base_color.a` is low, so alpha blending never dims specular highlights.
        let spec_excess = max(out.color.rgb - smart_color * 1.4, vec3<f32>(0.0));
        let glint = dot(spec_excess, vec3<f32>(0.2126, 0.7152, 0.0722));
        out.color.a = clamp(max(out.color.a, glint * 0.65 * water_shore_feather), 0.0, 1.0);
    }
    if is_glazing {
        // A lit room behind a pane seen from afar: radiance that fades in
        // past `glazing_glow.w`, added whole and not scaled by the cover as
        // Bevy scales a material's emissive by its alpha. It is what the far
        // pane's virtual room gives off, so the handover changes the picture
        // and not the brightness.
        let glow_t = smoothstep(
            ashlar_anti_tiling.glazing_glow.w,
            ashlar_anti_tiling.glazing_glow.w + ASHLAR_GLAZING_GLOW_FADE,
            cam_dist,
        );
        // `window_glow` scales it with the hour: none by day, when a room
        // seen through clear glass is lit by its own lights and no more.
        let glow_gain = max(ashlar_anti_tiling.interior_light.w, 0.0);
        out.color = vec4<f32>(
            out.color.rgb
                + max(ashlar_anti_tiling.glazing_glow.rgb, vec3<f32>(0.0)) * (glow_t * glow_gain),
            out.color.a,
        );
        // Bevy's fog mixes the colour toward the fog's at full strength, and
        // a premultiplied pane's colour is only its own share of the pixel:
        // the fog of the clear part is the fog of what is behind it, drawn
        // already. Fog is affine in the colour, so fogging black gives what
        // it adds, and the clear part's share of that is taken back. Done
        // here, before Bevy's processing tonemaps on a camera without `Hdr`,
        // with the material's fog turned off for that call.
        @if(DISTANCE_FOG) let fog_bit = pbr_types::STANDARD_MATERIAL_FLAGS_FOG_ENABLED_BIT;
        @if(DISTANCE_FOG) if (pbr_input.material.flags & fog_bit) != 0u {
            let fogged = apply_fog(
                fog,
                vec4<f32>(out.color.rgb, 1.0),
                pbr_input.world_position.xyz,
                view.world_position.xyz,
                pbr_input.frag_coord.xy,
            );
            let fog_only = apply_fog(
                fog,
                vec4<f32>(0.0, 0.0, 0.0, 1.0),
                pbr_input.world_position.xyz,
                view.world_position.xyz,
                pbr_input.frag_coord.xy,
            );
            out.color = vec4<f32>(
                max(fogged.rgb - fog_only.rgb * (1.0 - out.color.a), vec3<f32>(0.0)),
                out.color.a,
            );
            pbr_input.material.flags = pbr_input.material.flags & ~fog_bit;
        }
    }
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}

