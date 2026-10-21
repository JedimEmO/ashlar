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
// PREPASS_PIPELINE, and there the fragment cuts out and writes the normal
// with the same reads, so a mask, a normal prepass and a shadow all agree
// with the colour pass.

#import bevy_pbr::mesh_view_bindings::view
#import bevy_pbr::mesh_functions::{get_world_from_local, get_tag}
#ifdef PREPASS_PIPELINE
#import bevy_pbr::{
    prepass_io::{VertexOutput, FragmentOutput},
    pbr_bindings,
    pbr_functions,
    pbr_types,
}
#ifdef MOTION_VECTOR_PREPASS
#import bevy_pbr::pbr_prepass_functions::calculate_motion_vector
#endif
#else
#import bevy_pbr::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, apply_pbr_lighting, calculate_tbn_mikktspace, main_pass_post_lighting_processing},
    pbr_types,
}
#endif
#ifdef VISIBILITY_RANGE_DITHER
#import bevy_pbr::pbr_functions::visibility_range_dither
#endif

struct AshlarAntiTiling {
    // x: stochastic reads on, y: quarter turns on, z: lattice cells per
    // repeat, w: the normal map's green points down a rising image row.
    lattice: vec4<f32>,
    // x: macro wavelength in metres, y: albedo strength, z: roughness
    // strength, w: unused.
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
};

@group(#{MATERIAL_BIND_GROUP}) @binding(100) var<uniform> ashlar_anti_tiling: AshlarAntiTiling;
@group(#{MATERIAL_BIND_GROUP}) @binding(101) var ashlar_base_color_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(102) var ashlar_base_color_sampler: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(103) var ashlar_normal_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(104) var ashlar_normal_sampler: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(105) var ashlar_orm_texture: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(106) var ashlar_orm_sampler: sampler;

// An integer hash of a lattice point in [0, 1); stable however far from the
// origin, where a sine-based hash breaks down.
fn ashlar_hash(p: vec2<i32>) -> f32 {
    var h = bitcast<u32>(p.x) * 0x8da6b343u ^ bitcast<u32>(p.y) * 0xd8163841u;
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

// What the three maps say at one point, with each absent map's neutral value.
struct AshlarRead {
    base_color: vec4<f32>,
    // Tangent space, OpenGL's green up, unit length.
    normal: vec3<f32>,
    // Occlusion, roughness, metallic.
    orm: vec3<f32>,
};

// One plain read at `uv` with the given gradients: what a map says with no
// lattice, and each corner's read on it.
fn ashlar_read_once(uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>) -> AshlarRead {
    var read: AshlarRead;
    read.base_color = vec4<f32>(1.0);
    read.normal = vec3<f32>(0.0, 0.0, 1.0);
    read.orm = vec3<f32>(1.0);
    let maps = ashlar_anti_tiling.maps;
    if maps.x > 0.5 {
        read.base_color = textureSampleGrad(ashlar_base_color_texture, ashlar_base_color_sampler, uv, ddx, ddy);
    }
    if maps.y > 0.5 {
        let stored = textureSampleGrad(ashlar_normal_texture, ashlar_normal_sampler, uv, ddx, ddy).rgb;
        var n = stored * 2.0 - 1.0;
        // A two-channel map (BC5) reads blue as exactly zero, which a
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
fn ashlar_read(uv: vec2<f32>, uv_dx: vec2<f32>, uv_dy: vec2<f32>) -> AshlarRead {
    let bias = exp2(view.mip_bias);
    let ddx = uv_dx * bias;
    let ddy = uv_dy * bias;
    if ashlar_anti_tiling.lattice.x < 0.5 {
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
        // The normal's slope turns back with the read.
        let xy = ashlar_turn(reads[k].normal.xy, (4u - turn) % 4u);
        reads[k].normal = vec3<f32>(xy, reads[k].normal.z);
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
        let levels = textureNumLevels(ashlar_base_color_texture);
        if levels > 1u {
            let mean = textureSampleLevel(
                ashlar_base_color_texture,
                ashlar_base_color_sampler,
                vec2<f32>(0.5),
                f32(levels - 1u),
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

// The albedo multiplier of the height gradient at a fragment: the world
// height above its building's base. The base is the world height the piece
// was tagged with (`tag_bases`: the bits of an f32 in the mesh tag), or the
// piece's own origin where it carries none.
fn ashlar_gradient(world_y: f32, origin_y: f32, tag: u32) -> vec3<f32> {
    let g = ashlar_anti_tiling.gradient;
    if g.y <= 0.0 && g.w <= 0.0 {
        return vec3<f32>(1.0);
    }
    // A piece that wears none (a merged far-field mesh) is tagged all ones.
    if tag == 0xffffffffu {
        return vec3<f32>(1.0);
    }
    let base = select(origin_y, bitcast<f32>(tag), tag != 0u);
    let h = world_y - base;
    let grime_m = max(g.x, 1e-3);
    // One at the ground, nought at the top of the grime.
    let grime = 1.0 - smoothstep(0.0, grime_m, h);
    let cornice = smoothstep(grime_m, grime_m + max(g.z, 1e-3), h);
    let foot = (1.0 - g.y * grime) * mix(vec3<f32>(1.0), ashlar_anti_tiling.warm.xyz, grime);
    return foot * (1.0 + g.w * cornice);
}

#ifdef PREPASS_PIPELINE

// The cut-out of a mask, with the same reads the colour pass makes; opaque
// materials never reach here, because their prepass has no fragment stage
// unless it writes a normal or motion.
fn ashlar_discard(alpha: f32) {
#ifdef MAY_DISCARD
    let material = pbr_bindings::material;
    let mode = material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_RESERVED_BITS;
    if mode == pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_MASK && alpha < material.alpha_cutoff {
        discard;
    }
#endif
}

#ifdef PREPASS_FRAGMENT
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
#ifdef VISIBILITY_RANGE_DITHER
    visibility_range_dither(in.position, in.visibility_range_dither);
#endif
    let material = pbr_bindings::material;
#ifdef VERTEX_UVS_A
    let uv = (material.uv_transform * vec3<f32>(in.uv, 1.0)).xy;
    let read = ashlar_read(uv, dpdx(uv), dpdy(uv));
#else
    var read: AshlarRead;
    read.base_color = vec4<f32>(1.0);
    read.normal = vec3<f32>(0.0, 0.0, 1.0);
    read.orm = vec3<f32>(1.0);
#endif
    ashlar_discard(material.base_color.a * read.base_color.a);
    var out: FragmentOutput;
#ifdef UNCLIPPED_DEPTH_ORTHO_EMULATION
    out.frag_depth = in.unclipped_depth;
#endif
#ifdef NORMAL_PREPASS
    let double_sided = (material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_DOUBLE_SIDED_BIT) != 0u;
    var normal = pbr_functions::prepare_world_normal(in.world_normal, double_sided, is_front);
    if (material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT) == 0u {
#ifdef VERTEX_TANGENTS
        if ashlar_anti_tiling.maps.y > 0.5 {
            var nt = read.normal;
            if double_sided && !is_front {
                nt = -nt;
            }
            normal = normalize(pbr_functions::calculate_tbn_mikktspace(normal, in.world_tangent) * nt);
        }
#endif
    } else {
        normal = in.world_normal;
    }
    out.normal = vec4<f32>(normal * 0.5 + vec3<f32>(0.5), 1.0);
#endif
#ifdef MOTION_VECTOR_PREPASS
    out.motion_vector = calculate_motion_vector(in.world_position, in.previous_world_position);
#endif
    return out;
}
#else
@fragment
fn fragment(in: VertexOutput) {
#ifdef VERTEX_UVS_A
    let material = pbr_bindings::material;
    let uv = (material.uv_transform * vec3<f32>(in.uv, 1.0)).xy;
    ashlar_discard(material.base_color.a * ashlar_read(uv, dpdx(uv), dpdy(uv)).base_color.a);
#endif
}
#endif

#else

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
#ifdef VISIBILITY_RANGE_DITHER
    visibility_range_dither(in.position, in.visibility_range_dither);
#endif
    var pbr_input = pbr_input_from_standard_material(in, is_front);
#ifdef VERTEX_UVS_A
    let uv = (pbr_input.material.uv_transform * vec3<f32>(in.uv, 1.0)).xy;
    let read = ashlar_read(uv, dpdx(uv), dpdy(uv));
    pbr_input.material.base_color *= read.base_color;
    pbr_input.diffuse_occlusion *= read.orm.x;
    pbr_input.material.perceptual_roughness *= read.orm.y;
    pbr_input.material.metallic *= read.orm.z;
#ifdef VERTEX_TANGENTS
    if ashlar_anti_tiling.maps.y > 0.5 {
        let double_sided = (pbr_input.material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_DOUBLE_SIDED_BIT) != 0u;
        var nt = read.normal;
        if double_sided && !is_front {
            nt = -nt;
        }
        let tbn = calculate_tbn_mikktspace(pbr_input.world_normal, in.world_tangent);
        pbr_input.N = normalize(tbn * nt);
    }
#endif
#endif
    // The game's shade colour, outside the UV guard so a mesh without UVs takes it too.
    pbr_input.diffuse_occlusion *= ashlar_anti_tiling.shade.xyz;
    let variation = ashlar_variation(in.world_position.xyz);
#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    let painted = ashlar_gradient(
        in.world_position.y,
        get_world_from_local(in.instance_index)[3].y,
        get_tag(in.instance_index),
    );
#else
    let painted = vec3<f32>(1.0);
#endif
    pbr_input.material.base_color = vec4<f32>(
        pbr_input.material.base_color.rgb * variation.x * painted,
        pbr_input.material.base_color.a,
    );
    pbr_input.material.perceptual_roughness = clamp(
        pbr_input.material.perceptual_roughness * variation.y,
        0.089,
        1.0,
    );
    pbr_input.material.base_color = alpha_discard(pbr_input.material, pbr_input.material.base_color);
    var out: FragmentOutput;
    if (pbr_input.material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT) == 0u {
        out.color = apply_pbr_lighting(pbr_input);
    } else {
        out.color = pbr_input.material.base_color;
    }
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}

#endif
