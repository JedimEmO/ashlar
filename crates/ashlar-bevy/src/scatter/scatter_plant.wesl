// What the two vertex stages of `ashlar_bevy::scatter` share: the uniforms of a
// draw, how a plant stands on its ground, and how much of a plant a draw
// shows.
//
// `scatter.wesl` draws a cooked piece for every plant of a tile, and
// `scatter_impostor.wesl` an impostor's quad. Both ask this module the same
// three questions of a plant, so a plant thins, ends and changes rung by one
// rule whatever it is drawn as.
//
// A layer's thinning and reach are worked out for each plant from the distance
// between the plant's base and the camera. A plant carries its rank among the
// plants of its tile, so the plants drawn at a share are the same ones
// wherever they are in the tile's buffer, and no tile's outline shows.
//
// The rung is worked out the same way. A draw is of one rung of the species'
// ladder and knows where that rung starts and ends. A plant measures its own
// distance, a little long or short by its seed, and is shown by the draw
// whose rung that distance falls in and by no other. A tile across a boundary
// is drawn once for each side, and every plant comes out of exactly one of
// the draws. Where the pipeline has Bevy's visibility-range dither, a plant
// near its boundary is shown by both draws in complementary pixels, so it
// dissolves from one rung into the next.

import bevy_pbr::render::mesh_view_bindings::view;

// What one draw of one tile adds to the mesh uniform: where the piece stands
// in its prop, how its layer is thinned, and which rung of the ladder the
// draw is.
struct ScatterDraw {
    translation: vec3<f32>,
    rotation: vec4<f32>,
    // x: metres within which every plant is drawn; y: metres from which the
    // share is z; w: the width of a share's edge, as a part of the share.
    thinning: vec4<f32>,
    // x: metres from which plants go; y: metres past which none is drawn;
    // z: how far a plant's seed slides its texture along u, in repeats;
    // w: how far a plant leans from straight up to its ground's normal.
    reach: vec4<f32>,
    // x: metres from which a plant is drawn at this rung; y: metres to which;
    // z: how much a plant's own measure of its distance varies, as a part of
    // the distance; w: the stretch a plant dissolves across, as a part of a
    // boundary's distance.
    levels: vec4<f32>,
    // x: how heavy the piece is in the wind, 0 for leaves and for wood that
    // carries them, up to 1 for wood that stands free of them; y: how far the
    // layer's plants go for the wind they are given, 1 for most; z: how far a
    // plant's tint strays, 0 to 1; w: spare.
    sway: vec4<f32>,
}

@group(2) @binding(10) var<uniform> scatter_draw: ScatterDraw;

// Where the camera that thins shadows stands. A shadow map's own view is a
// light's.
struct ScatterEye {
    eye: vec3<f32>,
}

@group(2) @binding(11) var<uniform> scatter_eye: ScatterEye;

// One plant of a tile, as its instance holds it.
struct ScatterPlant {
    // Its place in the tile, metres.
    at: vec3<f32>,
    // Its turn about its own up as a fraction of a full turn.
    turn: f32,
    // Its seed in 0..1.
    seed: f32,
    scale: f32,
    // The way its top points, in the tile's frame: straight up, or leaning
    // to the ground's normal.
    up: vec3<f32>,
    // Its place in rank order among the plants of its tile, in 0..1.
    rank: f32,
}

// How a draw shows a plant.
struct ScatterPresence {
    // Its size as a part of its own: one inside its layer's share and the
    // draw's rung, nothing outside either, and between on the share's edge.
    size: f32,
    // How much wider than itself it is drawn, which makes up for the plants
    // thinning took.
    wider: f32,
    // Bevy's dither level: 0 draws every pixel, 1 to 15 fewer as the plant
    // leaves this rung, -15 to -1 more as it enters.
    dither: i32,
}

// `tiles::SEED_SPREAD`.
const SCATTER_SEED_SPREAD: f32 = 251.0;

// `tiles::RANK_STEPS`.
const SCATTER_RANK_STEPS: f32 = 16384.0;

// The way a plant's top points, from the two signed bytes of the ground's
// normal (`ashlar::scatter::encode_normal`) and how far its layer follows the
// slope.
fn scatter_up(packed: vec2<f32>) -> vec3<f32> {
    let p = vec2<f32>(packed.x + packed.y, packed.x - packed.y) * 0.5;
    let y = max(1.0 - abs(p.x) - abs(p.y), 0.0);
    let normal = normalize(vec3<f32>(p.x, y, p.y));
    let follow = clamp(scatter_draw.reach.w, 0.0, 1.0);
    return normalize(mix(vec3<f32>(0.0, 1.0, 0.0), normal, follow));
}

// A plant from its instance. `ground` is four signed bytes: the two of the
// ground's normal, and the high and the low seven bits of the plant's rank.
fn scatter_plant(
    at: vec3<f32>,
    turn_seed: vec2<f32>,
    scale: f32,
    ground: vec4<f32>,
) -> ScatterPlant {
    let step = round(ground.z * 127.0) * 128.0 + round(ground.w * 127.0);
    let rank = (step + 0.5) / SCATTER_RANK_STEPS;
    return ScatterPlant(at, turn_seed.x, turn_seed.y, scale, scatter_up(ground.xy), rank);
}

fn scatter_turn(v: vec3<f32>, turn: f32) -> vec3<f32> {
    let angle = turn * 6.2831855;
    let c = cos(angle);
    let s = sin(angle);
    return vec3<f32>(c * v.x + s * v.z, v.y, c * v.z - s * v.x);
}

// The shortest turn that takes straight up to `up`, applied to `v`.
fn scatter_lean(v: vec3<f32>, up: vec3<f32>) -> vec3<f32> {
    let a = 1.0 / (1.0 + max(up.y, 0.0));
    return vec3<f32>(
        v.x * (1.0 - up.x * up.x * a) - v.z * up.x * up.z * a + v.y * up.x,
        v.y * up.y - v.x * up.x - v.z * up.z,
        v.z * (1.0 - up.z * up.z * a) - v.x * up.x * up.z * a + v.y * up.z,
    );
}

// A direction of the plant's own frame, in the tile's frame: turned about the
// plant's up, and leant with it.
fn scatter_stand(v: vec3<f32>, plant: ScatterPlant) -> vec3<f32> {
    return scatter_lean(scatter_turn(v, plant.turn), plant.up);
}

// How far a plant is through the boundary at `boundary` metres, in sixteenths:
// 0 before the stretch it dissolves across, 16 after it.
fn scatter_through(own: f32, boundary: f32, stretch: f32) -> i32 {
    let width = boundary * stretch;
    if width <= 0.0 {
        return select(0, 16, own >= boundary);
    }
    let along = (own - (boundary - width * 0.5)) / width;
    return i32(round(clamp(along, 0.0, 1.0) * 16.0));
}

fn scatter_presence(world_from_tile: mat4x4<f32>, plant: ScatterPlant) -> ScatterPresence {
    let base = (world_from_tile * vec4<f32>(plant.at, 1.0)).xyz;
    var eye = scatter_eye.eye;
    @if(!SCATTER_SHADOW_PASS) eye = view.world_position;
    let far = distance(base, eye);

    let thinning = scatter_draw.thinning;
    var thin = 1.0;
    if far > thinning.x {
        thin = thinning.z;
        if far < thinning.y && thinning.y > thinning.x {
            thin = 1.0 + (thinning.z - 1.0) * (far - thinning.x) / (thinning.y - thinning.x);
        }
    }
    let reach = scatter_draw.reach;
    var left = 1.0;
    if far > reach.x {
        left = 0.0;
        if far < reach.y && reach.y > reach.x {
            left = 1.0 - (far - reach.x) / (reach.y - reach.x);
        }
    }

    let edge = max(thinning.w, 1e-4);
    var size = clamp((thin * left * (1.0 + edge) - plant.rank) / edge, 0.0, 1.0);
    let wider = select(min(inverseSqrt(max(thin, 0.0625)), 4.0), 1.0, thin >= 1.0);

    // The plant's own measure of its distance, and how far that is through
    // the start and the end of this draw's rung.
    let levels = scatter_draw.levels;
    let own = far * (1.0 + levels.z * (fract(plant.seed * SCATTER_SEED_SPREAD) - 0.5));
    var entered = 16;
    if levels.x > 0.0 {
        entered = scatter_through(own, levels.x, levels.w);
    }
    let left_for_next = scatter_through(own, levels.y, levels.w);
    var dither = 0;
    // With no dither a plant changes rung at once, half way through.
    @if(!VISIBILITY_RANGE_DITHER) if entered < 8 || left_for_next >= 8 {
        size = 0.0;
    }
    @if(VISIBILITY_RANGE_DITHER) if entered <= 0 || left_for_next >= 16 {
        size = 0.0;
    } else if entered < 16 {
        dither = entered - 16;
    } else {
        dither = left_for_next;
    }
    return ScatterPresence(size, wider, dither);
}

// A plant's own tint, packed for the fragment stage: its warmth and its value,
// each from a hash of its seed and scaled by how far the layer lets a tint
// stray, as six bits apiece in one number past 2. Under 1.5 the number the
// surface's fragment stage reads in that place is a cut flag, a sheet's pour
// or a splat weight; `ashlar_plant_tint` in `anti_tiling.wesl` and the
// impostor's shader read it back. With no spread the plant has none: -1.
fn scatter_tint_code(plant: ScatterPlant) -> f32 {
    let spread = clamp(scatter_draw.sway.z, 0.0, 1.0);
    if spread <= 0.0 {
        return -1.0;
    }
    var h = u32(plant.seed * 65535.0 + 0.5) * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    h = (h >> 22u) ^ h;
    // Two draws each, so most plants stray a little and few a lot.
    let warm = (f32(h & 255u) + f32((h >> 8u) & 255u)) / 255.0 - 1.0;
    let value = (f32((h >> 16u) & 255u) + f32((h >> 24u) & 255u)) / 255.0 - 1.0;
    let a = round(clamp(warm * spread, -1.0, 1.0) * 31.5 + 31.5);
    let b = round(clamp(value * spread, -1.0, 1.0) * 31.5 + 31.5);
    return 2.0 + a * 64.0 + b;
}
