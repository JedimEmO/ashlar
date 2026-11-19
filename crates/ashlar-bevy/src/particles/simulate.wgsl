// One step of `ashlar_bevy::particles`: births and integration, one thread a slot.
//
// A dispatch is one step. Its workgroups are blocks of 64 slots of one emitter,
// listed from `this_step.blocks` in the block table, and each block carries its
// emitter's births in this step: `spawn` of them, written from `cursor` round
// the ring and numbered from `birth`. A thread whose slot is in that window
// bears a particle; one whose slot is alive moves it; a dead slot stays dead.
//
// `sim.rs` is the same step on the CPU, the reference this is tested against.
// Every random number is `pcg3d` of the emitter's seed, the birth number and a
// salt: integer arithmetic, so both sides draw the same numbers.

struct Particle {
    position: vec3<f32>,
    age: f32,
    velocity: vec3<f32>,
    life: f32,
    seed: u32,
    size: f32,
    spin: f32,
    emitter: u32,
}

struct Emitter {
    position: vec3<f32>,
    seed: u32,
    rotation: vec4<f32>,
    direction: vec3<f32>,
    spread: f32,
    extent: vec3<f32>,
    wind: f32,
    acceleration: vec3<f32>,
    drag: f32,
    speed: vec2<f32>,
    lifetime: vec2<f32>,
    turbulence: vec2<f32>,
    size: vec2<f32>,
    colours: vec4<u32>,
    ambient: vec3<f32>,
    emissive: f32,
    fade: vec2<f32>,
    size_jitter: f32,
    birth_base: u32,
    sun: f32,
    lamps: f32,
    soft: f32,
    flags: u32,
    first: u32,
    ring: u32,
    cursor: u32,
    spawn: u32,
}

struct Step {
    dt: f32,
    step: u32,
    wind: vec3<f32>,
    blocks: u32,
}

struct Block {
    emitter: u32,
    first_local: u32,
    cursor: u32,
    spawn: u32,
    birth: u32,
}

@group(0) @binding(0) var<storage, read_write> particles: array<Particle>;
@group(0) @binding(1) var<storage, read> emitters: array<Emitter>;
@group(0) @binding(2) var<storage, read> blocks: array<Block>;
@group(0) @binding(3) var<uniform> this_step: Step;

const TAU: f32 = 6.283185307179586;

const SHAPE_SPHERE: u32 = 1u;
const SHAPE_BOX: u32 = 2u;
const SHAPE_DISC: u32 = 3u;

const SALT_LIFE: u32 = 1u;
const SALT_SPEED: u32 = 2u;
const SALT_CONE: u32 = 3u;
const SALT_TURN: u32 = 4u;
const SALT_SHAPE_A: u32 = 5u;
const SALT_SHAPE_B: u32 = 6u;
const SALT_SHAPE_C: u32 = 7u;
const SALT_SIZE: u32 = 8u;
const SALT_SPIN: u32 = 9u;
const SALT_SEED: u32 = 10u;
const SALT_NOISE: u32 = 11u;

// Jarzynski and Olano's `pcg3d`, as `film.wgsl` has it; the first lane.
fn hash(p: vec3<u32>) -> u32 {
    var v = p * 1664525u + vec3<u32>(1013904223u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v = v ^ (v >> vec3<u32>(16u));
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return v.x;
}

fn unit(h: u32) -> f32 {
    return f32(h >> 8u) / 16777216.0;
}

fn rotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    let u = q.xyz;
    let t = cross(u, v) + q.w * v;
    return v + 2.0 * cross(u, t);
}

fn lattice(c: vec3<i32>, salt: u32) -> f32 {
    let h = hash(vec3<u32>(bitcast<u32>(c.x), bitcast<u32>(c.y), bitcast<u32>(c.z) ^ (salt * 0x9e3779b9u)));
    return unit(h) * 2.0 - 1.0;
}

fn value_noise(q: vec3<f32>, salt: u32) -> f32 {
    let cell = floor(q);
    let g = q - cell;
    let f = g * g * (vec3<f32>(3.0) - 2.0 * g);
    let c = vec3<i32>(cell);
    let c000 = lattice(c, salt);
    let c100 = lattice(c + vec3<i32>(1, 0, 0), salt);
    let c010 = lattice(c + vec3<i32>(0, 1, 0), salt);
    let c110 = lattice(c + vec3<i32>(1, 1, 0), salt);
    let c001 = lattice(c + vec3<i32>(0, 0, 1), salt);
    let c101 = lattice(c + vec3<i32>(1, 0, 1), salt);
    let c011 = lattice(c + vec3<i32>(0, 1, 1), salt);
    let c111 = lattice(c + vec3<i32>(1, 1, 1), salt);
    let x00 = c000 + (c100 - c000) * f.x;
    let x10 = c010 + (c110 - c010) * f.x;
    let x01 = c001 + (c101 - c001) * f.x;
    let x11 = c011 + (c111 - c011) * f.x;
    let y0 = x00 + (x10 - x00) * f.y;
    let y1 = x01 + (x11 - x01) * f.y;
    return y0 + (y1 - y0) * f.z;
}

fn turbulence(position: vec3<f32>, age: f32, scale: f32) -> vec3<f32> {
    let q = position / max(scale, 1.0e-3) + vec3<f32>(0.31, 0.17, -0.23) * age;
    return vec3<f32>(
        value_noise(q, SALT_NOISE),
        value_noise(q, SALT_NOISE + 1u),
        value_noise(q, SALT_NOISE + 2u),
    );
}

fn random(e: Emitter, birth: u32, salt: u32) -> f32 {
    return unit(hash(vec3<u32>(e.seed, birth, salt)));
}

fn born(e: Emitter, birth: u32) -> Particle {
    let life = e.lifetime.x + (e.lifetime.y - e.lifetime.x) * random(e, birth, SALT_LIFE);
    let speed = e.speed.x + (e.speed.y - e.speed.x) * random(e, birth, SALT_SPEED);
    let cos_t = 1.0 - random(e, birth, SALT_CONE) * (1.0 - cos(e.spread));
    let sin_t = sqrt(max(1.0 - cos_t * cos_t, 0.0));
    let phi = random(e, birth, SALT_TURN) * TAU;
    var up = vec3<f32>(0.0, 1.0, 0.0);
    if abs(e.direction.y) >= 0.999 {
        up = vec3<f32>(1.0, 0.0, 0.0);
    }
    let t = normalize(cross(up, e.direction));
    let b = cross(e.direction, t);
    let local_direction = t * (sin_t * cos(phi)) + b * (sin_t * sin(phi)) + e.direction * cos_t;

    let shape = (e.flags >> 4u) & 3u;
    let a = random(e, birth, SALT_SHAPE_A);
    let bb = random(e, birth, SALT_SHAPE_B);
    let c = random(e, birth, SALT_SHAPE_C);
    var local_position = vec3<f32>(0.0);
    if shape == SHAPE_SPHERE {
        let z = a * 2.0 - 1.0;
        let ring = sqrt(max(1.0 - z * z, 0.0));
        let turn = bb * TAU;
        local_position = vec3<f32>(ring * cos(turn), z, ring * sin(turn)) * (e.extent.x * pow(c, 1.0 / 3.0));
    } else if shape == SHAPE_BOX {
        local_position = vec3<f32>(a * 2.0 - 1.0, bb * 2.0 - 1.0, c * 2.0 - 1.0) * e.extent;
    } else if shape == SHAPE_DISC {
        let radius = e.extent.x * sqrt(a);
        let turn = bb * TAU;
        local_position = vec3<f32>(radius * cos(turn), 0.0, radius * sin(turn));
    }

    var p: Particle;
    p.position = e.position + rotate(e.rotation, local_position);
    p.age = 0.0;
    p.velocity = rotate(e.rotation, local_direction) * speed;
    p.life = max(life, 1.0e-4);
    p.seed = hash(vec3<u32>(e.seed, birth, SALT_SEED));
    p.size = 1.0 + e.size_jitter * (random(e, birth, SALT_SIZE) * 2.0 - 1.0);
    p.spin = random(e, birth, SALT_SPIN) * TAU;
    p.emitter = e.first;
    return p;
}

@compute @workgroup_size(64)
fn simulate(
    @builtin(workgroup_id) group: vec3<u32>,
    @builtin(local_invocation_index) lane: u32,
) {
    let block = blocks[this_step.blocks + group.x];
    let e = emitters[block.emitter];
    let slot_local = block.first_local + lane;
    if slot_local >= e.ring {
        return;
    }
    let index = e.first + slot_local;
    let k = (slot_local + e.ring - block.cursor % e.ring) % e.ring;
    if k < block.spawn {
        particles[index] = born(e, block.birth + k);
        return;
    }
    var p = particles[index];
    if p.life <= 0.0 {
        return;
    }
    let dt = this_step.dt;
    let stir = turbulence(p.position, p.age, e.turbulence.y) * e.turbulence.x;
    let ease = (e.wind * this_step.wind - p.velocity) * e.drag;
    p.velocity += (e.acceleration + stir + ease) * dt;
    p.position += p.velocity * dt;
    p.age += dt;
    if p.age >= p.life {
        p.life = 0.0;
    }
    particles[index] = p;
}
