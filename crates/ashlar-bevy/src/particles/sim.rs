//! The GPU's layout, and the CPU mirror of one step of `simulate.wgsl`.
//!
//! Every struct here is declared again in the WGSL, field for field, and a
//! test reads the shader's text to hold the order. [`step`] is the same step
//! the compute shader takes, written once more in Rust: it is the reference
//! the GPU is tested against, and the place to read what a step does without
//! reading WGSL.
//!
//! The two agree within a tolerance, not bit for bit. A WGSL compiler may fuse
//! a multiply and an add, and the cone a particle is born in uses `sin` and
//! `cos`, which a GPU computes to its own precision. The random numbers do
//! not drift: they are [`hash`], integer arithmetic both sides do exactly.

use bevy::{
    math::{Quat, UVec4, Vec2, Vec3, Vec4},
    render::render_resource::ShaderType,
};

use super::{AshlarEffect, ParticleBlend, ParticleSprite, SpawnShape};

/// The compute shader's text.
pub const SIMULATE_WGSL: &str = include_str!("simulate.wgsl");

/// Particles one workgroup simulates: one block of an emitter's slots.
pub const BLOCK_SIZE: u32 = 64;

/// One particle, 48 bytes, as `simulate.wgsl` declares it.
#[derive(ShaderType, Clone, Copy, Debug, Default, PartialEq)]
pub struct Particle {
    /// World position, metres.
    pub position: Vec3,
    /// Seconds since birth.
    pub age: f32,
    /// World velocity, metres a second.
    pub velocity: Vec3,
    /// Seconds it lives; 0 is a dead slot.
    pub life: f32,
    /// Its own hash, for the sprite's noise.
    pub seed: u32,
    /// Its size as a share of the effect's, from the size jitter.
    pub size: f32,
    /// Its sprite's turn, radians.
    pub spin: f32,
    /// The first slot of the emitter that bore it.
    pub emitter: u32,
}

/// One emitter on the GPU, 192 bytes. The order is `simulate.wgsl`'s and
/// `draw.wesl`'s, and a test holds both.
///
/// `cursor`, `spawn` and `birth_base` are one step's: the planner gives each
/// step its own in the block table, and [`step`] reads them from here.
#[derive(ShaderType, Clone, Copy, Debug, Default, PartialEq)]
pub struct EmitterGpu {
    /// Where the emitter stands, world.
    pub position: Vec3,
    /// The emitter's seed.
    pub seed: u32,
    /// The emitter's turn, a quaternion `xyzw`.
    pub rotation: Vec4,
    /// Initial direction in the emitter's frame.
    pub direction: Vec3,
    /// The half-angle of the cone, radians.
    pub spread: f32,
    /// The spawn shape's extent: a radius in `x`, or a box's half size.
    pub extent: Vec3,
    /// How much of `AshlarParticleWind` the particles ease toward.
    pub wind: f32,
    /// World m/s².
    pub acceleration: Vec3,
    /// 1/s.
    pub drag: f32,
    /// m/s, least and most.
    pub speed: Vec2,
    /// Seconds, least and most.
    pub lifetime: Vec2,
    /// Turbulence strength and scale.
    pub turbulence: Vec2,
    /// Diameter at birth and death.
    pub size: Vec2,
    /// Birth then death colour, as eight halves, two to a word.
    pub colours: UVec4,
    /// The constant fill a lit particle gets, linear.
    pub ambient: Vec3,
    /// Light it gives off itself, cd/m² per unit of colour.
    pub emissive: f32,
    /// Shares of life it fades in and out over.
    pub fade: Vec2,
    /// A ± share each particle's size is jittered by.
    pub size_jitter: f32,
    /// The birth number of this step's first birth, low 32 bits.
    pub birth_base: u32,
    /// The key light's weight.
    pub sun: f32,
    /// The clustered lamps' weight.
    pub lamps: f32,
    /// Metres over which it fades into what stands behind it.
    pub soft: f32,
    /// Sprite, blend, lighting and spawn shape: see the `FLAG_` constants.
    pub flags: u32,
    /// The first slot of its ring in the pool.
    pub first: u32,
    /// How many slots the ring holds.
    pub ring: u32,
    /// Where this step writes its first birth, counted from `first`.
    pub cursor: u32,
    /// How many this step bears.
    pub spawn: u32,
}

/// The sprite in the low two bits of [`EmitterGpu::flags`].
pub const FLAG_SPRITE_MASK: u32 = 0b11;
/// Set for [`ParticleBlend::Alpha`].
pub const FLAG_ALPHA: u32 = 1 << 2;
/// Set when the effect is lit.
pub const FLAG_LIT: u32 = 1 << 3;
/// The spawn shape in bits 4 and 5.
pub const FLAG_SHAPE_SHIFT: u32 = 4;

/// The spawn shape's number in the flags, as `simulate.wgsl` reads it.
const SHAPE_POINT: u32 = 0;
const SHAPE_SPHERE: u32 = 1;
const SHAPE_BOX: u32 = 2;
const SHAPE_DISC: u32 = 3;

impl EmitterGpu {
    /// `effect` at `position` turned by `rotation`, its slots `first` and
    /// `ring`, with no births yet.
    #[must_use]
    pub fn new(
        effect: &AshlarEffect,
        position: Vec3,
        rotation: Quat,
        seed: u32,
        first: u32,
        ring: u32,
    ) -> Self {
        let (shape, extent) = match effect.shape {
            SpawnShape::Point => (SHAPE_POINT, Vec3::ZERO),
            SpawnShape::Sphere { radius } => (SHAPE_SPHERE, Vec3::new(radius, 0.0, 0.0)),
            SpawnShape::Box { half } => (SHAPE_BOX, half),
            SpawnShape::Disc { radius } => (SHAPE_DISC, Vec3::new(radius, 0.0, 0.0)),
        };
        let sprite = match effect.sprite {
            ParticleSprite::Soft => 0,
            ParticleSprite::Puff => 1,
            ParticleSprite::Flame => 2,
            ParticleSprite::Streak => 3,
        };
        let mut flags = sprite | (shape << FLAG_SHAPE_SHIFT);
        if effect.blend == ParticleBlend::Alpha {
            flags |= FLAG_ALPHA;
        }
        if !effect.light.is_unlit() {
            flags |= FLAG_LIT;
        }
        let [birth, death] = effect.colour;
        Self {
            position,
            seed,
            rotation: Vec4::from(rotation),
            direction: effect.direction.normalize_or(Vec3::Y),
            spread: effect.spread,
            extent,
            wind: effect.wind,
            acceleration: effect.acceleration,
            drag: effect.drag,
            speed: Vec2::from(effect.speed),
            lifetime: Vec2::from(effect.lifetime),
            turbulence: Vec2::from(effect.turbulence),
            size: Vec2::from(effect.size),
            colours: UVec4::new(
                pack_halves(birth.red, birth.green),
                pack_halves(birth.blue, birth.alpha),
                pack_halves(death.red, death.green),
                pack_halves(death.blue, death.alpha),
            ),
            ambient: Vec3::new(
                effect.light.ambient.red,
                effect.light.ambient.green,
                effect.light.ambient.blue,
            ),
            emissive: effect.emissive,
            fade: Vec2::from(effect.fade),
            size_jitter: effect.size_jitter,
            birth_base: 0,
            sun: effect.light.sun,
            lamps: effect.light.lamps,
            soft: effect.soft,
            flags,
            first,
            ring,
            cursor: 0,
            spawn: 0,
        }
    }
}

/// Two floats as two halves in one word, `a` low, as WGSL's
/// `unpack2x16float` reads it.
fn pack_halves(a: f32, b: f32) -> u32 {
    u32::from(half::f16::from_f32(a).to_bits())
        | (u32::from(half::f16::from_f32(b).to_bits()) << 16)
}

/// One step's uniform: seconds, the step number's low 32 bits, the wind, and
/// where this dispatch's blocks start in the block table.
#[derive(ShaderType, Clone, Copy, Debug, Default, PartialEq)]
pub struct StepGpu {
    /// Seconds a step takes.
    pub dt: f32,
    /// The clock's step, low 32 bits.
    pub step: u32,
    /// `AshlarParticleWind`, world m/s.
    pub wind: Vec3,
    /// The index of this dispatch's first block in the block table.
    pub blocks: u32,
}

/// One workgroup's work: 64 consecutive slots of one emitter, and that
/// emitter's births in the step the workgroup belongs to.
#[derive(ShaderType, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlockGpu {
    /// The emitter's index in the emitter table.
    pub emitter: u32,
    /// The block's first slot, counted from the emitter's first.
    pub first_local: u32,
    /// Where this step's first birth goes, counted from the emitter's first.
    pub cursor: u32,
    /// How many are born this step.
    pub spawn: u32,
    /// The first birth's number, low 32 bits.
    pub birth: u32,
}

/// The births of one emitter in one step, from its carried fraction:
/// `floor(carry + rate × rate_scale × dt)`, at most `ring`.
///
/// Returns the births and the fraction to carry into the next step.
#[must_use]
pub fn births(effect: &AshlarEffect, rate_scale: f32, carry: f32, dt: f32) -> (u32, f32) {
    let rate = (effect.rate * rate_scale.max(0.0)).max(0.0);
    let total = carry.max(0.0) + rate * dt;
    if !total.is_finite() {
        return (0, 0.0);
    }
    let whole = total.floor();
    let ring = effect.ring();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a non-negative whole number, compared with the ring before use"
    )]
    let count = whole.min(f32::from(u16::MAX)) as u32;
    if count > ring {
        (ring, 0.0)
    } else {
        (count, total - whole)
    }
}

/// The hash every random number comes from, bit for bit the WGSL's
/// (`pcg3d`, as `film.wesl`'s): no sine anywhere, so the CPU and the GPU
/// draw the same numbers.
#[must_use]
pub fn hash(seed: u32, birth: u32, salt: u32) -> u32 {
    let mut v = [seed, birth, salt].map(|x| x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223));
    v[0] = v[0].wrapping_add(v[1].wrapping_mul(v[2]));
    v[1] = v[1].wrapping_add(v[2].wrapping_mul(v[0]));
    v[2] = v[2].wrapping_add(v[0].wrapping_mul(v[1]));
    v = v.map(|x| x ^ (x >> 16));
    v[0] = v[0].wrapping_add(v[1].wrapping_mul(v[2]));
    v[1] = v[1].wrapping_add(v[2].wrapping_mul(v[0]));
    v[2] = v[2].wrapping_add(v[0].wrapping_mul(v[1]));
    v[0]
}

/// A hash as a number in `[0, 1)`, from its top 24 bits.
#[expect(
    clippy::cast_precision_loss,
    reason = "24 bits, which f32 holds exactly"
)]
fn unit(h: u32) -> f32 {
    (h >> 8) as f32 / 16_777_216.0
}

/// The salts of a birth's random numbers, as `simulate.wgsl` names them.
mod salt {
    pub const LIFE: u32 = 1;
    pub const SPEED: u32 = 2;
    pub const CONE: u32 = 3;
    pub const TURN: u32 = 4;
    pub const SHAPE_A: u32 = 5;
    pub const SHAPE_B: u32 = 6;
    pub const SHAPE_C: u32 = 7;
    pub const SIZE: u32 = 8;
    pub const SPIN: u32 = 9;
    pub const SEED: u32 = 10;
    pub const NOISE: u32 = 11;
}

/// `v` turned by the quaternion `q`.
fn rotate(q: Vec4, v: Vec3) -> Vec3 {
    let u = q.truncate();
    let t = u.cross(v) + q.w * v;
    v + 2.0 * u.cross(t)
}

/// Two unit vectors at right angles to `d` and to each other.
fn basis(d: Vec3) -> (Vec3, Vec3) {
    let up = if d.y.abs() < 0.999 { Vec3::Y } else { Vec3::X };
    let t = up.cross(d).normalize();
    (t, d.cross(t))
}

/// Hermite weights, as `simulate.wgsl` writes them.
fn fade_weight(f: Vec3) -> Vec3 {
    f * f * (Vec3::splat(3.0) - 2.0 * f)
}

/// A lattice point's value in `[-1, 1]`.
#[expect(
    clippy::cast_sign_loss,
    reason = "a lattice coordinate's bits, as WGSL's bitcast reads them"
)]
fn lattice(x: i32, y: i32, z: i32, salt: u32) -> f32 {
    unit(hash(
        x as u32,
        y as u32,
        (z as u32) ^ salt.wrapping_mul(0x9e37_79b9),
    )) * 2.0
        - 1.0
}

/// Trilinear value noise of an integer lattice, in `[-1, 1]`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a lattice cell of a position in metres over a scale, far inside i32"
)]
fn value_noise(q: Vec3, salt: u32) -> f32 {
    let cell = q.floor();
    let weight = fade_weight(q - cell);
    let (cx, cy, cz) = (cell.x as i32, cell.y as i32, cell.z as i32);
    let corner = |dx: i32, dy: i32, dz: i32| lattice(cx + dx, cy + dy, cz + dz, salt);
    let x00 = corner(0, 0, 0) + (corner(1, 0, 0) - corner(0, 0, 0)) * weight.x;
    let x10 = corner(0, 1, 0) + (corner(1, 1, 0) - corner(0, 1, 0)) * weight.x;
    let x01 = corner(0, 0, 1) + (corner(1, 0, 1) - corner(0, 0, 1)) * weight.x;
    let x11 = corner(0, 1, 1) + (corner(1, 1, 1) - corner(0, 1, 1)) * weight.x;
    let y0 = x00 + (x10 - x00) * weight.y;
    let y1 = x01 + (x11 - x01) * weight.y;
    y0 + (y1 - y0) * weight.z
}

/// The turbulence a particle at `position` and `age` feels, before its
/// strength: three value-noise fields, one an axis, drifting with the
/// particle's own age so two particles at one place do not move as one.
fn turbulence(position: Vec3, age: f32, scale: f32) -> Vec3 {
    let q = position / scale.max(1.0e-3) + Vec3::new(0.31, 0.17, -0.23) * age;
    Vec3::new(
        value_noise(q, salt::NOISE),
        value_noise(q, salt::NOISE + 1),
        value_noise(q, salt::NOISE + 2),
    )
}

/// The particle born `birth`th of `emitter`.
fn born(emitter: &EmitterGpu, birth: u32) -> Particle {
    let random = |salt: u32| unit(hash(emitter.seed, birth, salt));
    let life = emitter.lifetime.x + (emitter.lifetime.y - emitter.lifetime.x) * random(salt::LIFE);
    let speed = emitter.speed.x + (emitter.speed.y - emitter.speed.x) * random(salt::SPEED);
    let cos_t = 1.0 - random(salt::CONE) * (1.0 - emitter.spread.cos());
    let sin_t = (1.0 - cos_t * cos_t).max(0.0).sqrt();
    let phi = random(salt::TURN) * std::f32::consts::TAU;
    let (tangent, bitangent) = basis(emitter.direction);
    let local_direction =
        tangent * (sin_t * phi.cos()) + bitangent * (sin_t * phi.sin()) + emitter.direction * cos_t;
    let shape = (emitter.flags >> FLAG_SHAPE_SHIFT) & 0b11;
    let (first, second, third) = (
        random(salt::SHAPE_A),
        random(salt::SHAPE_B),
        random(salt::SHAPE_C),
    );
    let local_position = match shape {
        SHAPE_SPHERE => {
            let height = first * 2.0 - 1.0;
            let ring = (1.0 - height * height).max(0.0).sqrt();
            let turn = second * std::f32::consts::TAU;
            Vec3::new(ring * turn.cos(), height, ring * turn.sin())
                * (emitter.extent.x * third.powf(1.0 / 3.0))
        }
        SHAPE_BOX => {
            Vec3::new(first * 2.0 - 1.0, second * 2.0 - 1.0, third * 2.0 - 1.0) * emitter.extent
        }
        SHAPE_DISC => {
            let radius = emitter.extent.x * first.sqrt();
            let turn = second * std::f32::consts::TAU;
            Vec3::new(radius * turn.cos(), 0.0, radius * turn.sin())
        }
        _ => Vec3::ZERO,
    };
    Particle {
        position: emitter.position + rotate(emitter.rotation, local_position),
        age: 0.0,
        velocity: rotate(emitter.rotation, local_direction) * speed,
        life: life.max(1.0e-4),
        seed: hash(emitter.seed, birth, salt::SEED),
        size: 1.0 + emitter.size_jitter * (random(salt::SIZE) * 2.0 - 1.0),
        spin: random(salt::SPIN) * std::f32::consts::TAU,
        emitter: emitter.first,
    }
}

/// One step of a living particle.
fn integrate(particle: &mut Particle, emitter: &EmitterGpu, step: &StepGpu) {
    let stir =
        turbulence(particle.position, particle.age, emitter.turbulence.y) * emitter.turbulence.x;
    let ease = (emitter.wind * step.wind - particle.velocity) * emitter.drag;
    particle.velocity += (emitter.acceleration + stir + ease) * step.dt;
    particle.position += particle.velocity * step.dt;
    particle.age += step.dt;
    if particle.age >= particle.life {
        particle.life = 0.0;
    }
}

/// One step of `simulate.wgsl` for every slot of `emitter`, on the CPU: the
/// reference the GPU is tested against.
///
/// `particles` is the whole pool; the emitter's slots are `first..first +
/// ring` of it. A slot in this step's birth window (`spawn` slots from
/// `cursor`, round the ring) is born, numbered from `birth_base`, and not
/// moved this step. Any other slot that is alive is integrated, and dies
/// when its age reaches its life.
pub fn step(particles: &mut [Particle], emitter: &EmitterGpu, step: &StepGpu) {
    let ring = emitter.ring;
    if ring == 0 {
        return;
    }
    let first = emitter.first as usize;
    let Some(slots) = particles.get_mut(first..first + ring as usize) else {
        return;
    };
    for (local, particle) in (0..ring).zip(slots.iter_mut()) {
        let k = (local + ring - emitter.cursor % ring) % ring;
        if k < emitter.spawn {
            *particle = born(emitter, emitter.birth_base.wrapping_add(k));
        } else if particle.life > 0.0 {
            integrate(particle, emitter, step);
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    clippy::unwrap_used,
    reason = "numbers carried exactly as written, and fixtures a failure of which is the test failing"
)]
mod tests {
    use bevy::color::LinearRgba;

    use super::*;
    use crate::particles::{ParticleLight, presets_for_tests};

    #[test]
    fn the_rated_ring_never_overwrites_a_living_particle() {
        for (name, effect) in presets_for_tests() {
            let ring = effect.ring();
            let mut pool = vec![Particle::default(); ring as usize];
            let mut emitter = EmitterGpu::new(&effect, Vec3::ZERO, Quat::IDENTITY, 7, 0, ring);
            let mut carry = 0.0;
            let mut cursor = 0;
            let mut born_count: u32 = 0;
            let dt = 1.0 / 60.0;
            let step_gpu = StepGpu {
                dt,
                step: 0,
                wind: Vec3::new(1.0, 0.0, 0.0),
                blocks: 0,
            };
            let mut total = 0;
            for s in 0..600 {
                let (count, next) = births(&effect, 1.0, carry, dt);
                carry = next;
                for k in 0..count {
                    let slot = &pool[((cursor + k) % ring) as usize];
                    assert!(
                        slot.life == 0.0 || slot.age >= slot.life,
                        "{name}: step {s} birth {k} lands on a slot aged {} of {}",
                        slot.age,
                        slot.life
                    );
                }
                emitter.cursor = cursor;
                emitter.spawn = count;
                emitter.birth_base = born_count;
                step(
                    &mut pool,
                    &emitter,
                    &StepGpu {
                        step: s,
                        ..step_gpu
                    },
                );
                cursor = (cursor + count) % ring;
                born_count += count;
                total += count;
            }
            assert!(total > 0, "{name} bore nothing in ten seconds");
        }
    }

    /// What the planner gives one emitter over 240 steps, in frames of
    /// `per_frame` steps of the clock: `(cursor, spawn, birth)` a step, read
    /// off each step's first block, and where its slots end up.
    fn plan(
        effect: &AshlarEffect,
        per_frame: u32,
    ) -> (Vec<(u32, u32, u32)>, crate::particles::AshlarEmitterSlots) {
        use crate::{
            clock::AshlarClock,
            particles::{AshlarEmitter, AshlarParticleBudget, CameraInput, EmitterInput, Planner},
        };
        let mut world = bevy::ecs::world::World::new();
        let input = EmitterInput {
            entity: world.spawn_empty().id(),
            emitter: AshlarEmitter::new(
                AshlarEffect {
                    prewarm: 0.0,
                    ..*effect
                },
                7,
            ),
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            visible: true,
        };
        let camera = CameraInput {
            entity: world.spawn_empty().id(),
            position: Vec3::ZERO,
            frustum: None,
        };
        let mut planner = Planner::new(AshlarParticleBudget::default());
        let mut clock = AshlarClock::default();
        let mut out = Vec::new();
        for _ in 0..(240 / per_frame) {
            // A whole number of steps times a power of two: exact in f32.
            #[expect(clippy::cast_precision_loss, reason = "1 or 4")]
            clock.advance(per_frame as f32 * AshlarClock::STEP_SECONDS, true);
            assert_eq!(clock.steps_this_frame(), per_frame);
            let frame = planner.plan(&[input], &[camera], &clock, Vec3::ZERO);
            out.extend(
                frame
                    .blocks
                    .iter()
                    .filter(|block| block.first_local == 0)
                    .map(|block| (block.cursor, block.spawn, block.birth)),
            );
        }
        (out, planner.slots_of(input.entity).unwrap())
    }

    #[test]
    fn births_are_a_function_of_the_step_count() {
        for (name, effect) in presets_for_tests() {
            let (one, one_slots) = plan(&effect, 1);
            let (four, four_slots) = plan(&effect, 4);
            assert_eq!(one.len(), 240, "{name}: a block row a step");
            assert_eq!(one, four, "{name}: the same births a step");
            assert_eq!(one_slots, four_slots, "{name}");
            assert_eq!(one_slots.steps, 240, "{name}");
        }
        let effect = AshlarEffect {
            rate: 90.0,
            ..AshlarEffect::DEFAULT
        };
        let total: u32 = plan(&effect, 4).0.iter().map(|(_, spawn, _)| spawn).sum();
        assert!(
            (359..=360).contains(&total),
            "90 a second for four seconds is 360 births, not {total}"
        );
        assert_eq!(births(&effect, 0.0, 0.5, 1.0 / 60.0), (0, 0.5));
    }

    /// `effect` stepped 120 times from `seed`.
    fn run(effect: &AshlarEffect, seed: u32) -> Vec<Particle> {
        let ring = effect.ring();
        let mut pool = vec![Particle::default(); ring as usize];
        let mut emitter = EmitterGpu::new(effect, Vec3::ONE, Quat::IDENTITY, seed, 0, ring);
        let (mut carry, mut cursor, mut born_count) = (0.0, 0, 0_u32);
        for s in 0..120 {
            let (count, next) = births(effect, 1.0, carry, 1.0 / 60.0);
            carry = next;
            emitter.cursor = cursor;
            emitter.spawn = count;
            emitter.birth_base = born_count;
            let step_gpu = StepGpu {
                dt: 1.0 / 60.0,
                step: s,
                wind: Vec3::new(2.0, 0.0, 0.0),
                blocks: 0,
            };
            step(&mut pool, &emitter, &step_gpu);
            cursor = (cursor + count) % ring;
            born_count += count;
        }
        pool
    }

    #[test]
    fn the_same_seed_makes_the_same_particles_and_another_does_not() {
        for (name, effect) in presets_for_tests() {
            let a = run(&effect, 11);
            assert_eq!(a, run(&effect, 11), "{name}");
            assert_ne!(a, run(&effect, 12), "{name}");
        }
    }

    #[test]
    fn a_particle_dies_at_its_life() {
        let effect = AshlarEffect {
            lifetime: [0.5, 0.5],
            rate: 1.0,
            ..AshlarEffect::DEFAULT
        };
        let ring = effect.ring();
        let mut pool = vec![Particle::default(); ring as usize];
        let mut emitter = EmitterGpu::new(&effect, Vec3::ZERO, Quat::IDENTITY, 3, 0, ring);
        emitter.spawn = 1;
        let dt = 1.0 / 60.0;
        let one = StepGpu {
            dt,
            ..StepGpu::default()
        };
        step(&mut pool, &emitter, &one);
        assert_eq!(pool[0].life, 0.5);
        emitter.spawn = 0;
        // Twenty-nine steps take it to 29/60 s, short of its half second.
        for _ in 0..29 {
            step(&mut pool, &emitter, &one);
        }
        assert!(pool[0].life > 0.0, "alive at {} s", pool[0].age);
        step(&mut pool, &emitter, &one);
        assert_eq!(pool[0].life, 0.0, "dead at {} s", pool[0].age);
        let frozen = pool[0];
        step(&mut pool, &emitter, &one);
        assert_eq!(pool[0], frozen, "a dead slot is not moved");
    }

    #[test]
    fn smoke_drifts_downwind_and_rises() {
        let smoke = presets_for_tests()
            .into_iter()
            .find(|(name, _)| *name == "smoke")
            .unwrap()
            .1;
        let pool = run(&smoke, 5);
        let alive: Vec<&Particle> = pool.iter().filter(|p| p.life > 0.0).collect();
        assert!(alive.len() > 4);
        #[expect(clippy::cast_precision_loss, reason = "a handful of particles")]
        let mean = alive.iter().map(|p| p.position - Vec3::ONE).sum::<Vec3>() / alive.len() as f32;
        assert!(mean.x > 0.2, "smoke drifts downwind: {mean}");
        assert!(mean.y > 0.3, "smoke rises: {mean}");
    }

    #[test]
    fn the_hash_is_the_wgsl_hash() {
        // pcg3d by hand for (0, 0, 0): every lane starts at 1013904223.
        let a: u32 = 1_013_904_223;
        let x = a.wrapping_add(a.wrapping_mul(a));
        let y = a.wrapping_add(a.wrapping_mul(x));
        let z = a.wrapping_add(x.wrapping_mul(y));
        let (x, y, z) = (x ^ (x >> 16), y ^ (y >> 16), z ^ (z >> 16));
        let x = x.wrapping_add(y.wrapping_mul(z));
        assert_eq!(hash(0, 0, 0), x);
        // The same written out once more for (1, 2, 3), lane by lane.
        let lanes = [1_u32, 2, 3].map(|v| v.wrapping_mul(1_664_525).wrapping_add(1_013_904_223));
        assert_eq!(lanes, [1_015_568_748, 1_017_233_273, 1_018_897_798]);
        let x = lanes[0].wrapping_add(lanes[1].wrapping_mul(lanes[2]));
        let y = lanes[1].wrapping_add(lanes[2].wrapping_mul(x));
        let z = lanes[2].wrapping_add(x.wrapping_mul(y));
        let (x, y, z) = (x ^ (x >> 16), y ^ (y >> 16), z ^ (z >> 16));
        let x = x.wrapping_add(y.wrapping_mul(z));
        assert_eq!(hash(1, 2, 3), x);
        // And the shader's text is the same function.
        for line in [
            "var v = p * 1664525u + vec3<u32>(1013904223u);",
            "v.x += v.y * v.z;",
            "v.y += v.z * v.x;",
            "v.z += v.x * v.y;",
            "v = v ^ (v >> vec3<u32>(16u));",
        ] {
            assert!(SIMULATE_WGSL.contains(line), "simulate.wgsl lost `{line}`");
        }
        assert_ne!(hash(1, 2, 3), hash(1, 2, 4));
    }

    /// The fields of `name` in `wgsl`, in order, as `field: type` lines.
    fn struct_fields(wgsl: &str, name: &str) -> Vec<String> {
        let start = wgsl
            .find(&format!("struct {name} {{"))
            .unwrap_or_else(|| panic!("no struct {name}"));
        let body = &wgsl[start..];
        let end = body.find('}').unwrap();
        body[..end]
            .lines()
            .skip(1)
            .map(|line| line.trim().trim_end_matches(',').to_owned())
            .filter(|line| !line.is_empty() && !line.starts_with("//"))
            .collect()
    }

    #[test]
    fn the_gpu_structs_are_laid_out_as_the_wgsl_declares_them() {
        assert_eq!(Particle::min_size().get(), 48);
        assert_eq!(EmitterGpu::min_size().get(), 192);
        assert_eq!(StepGpu::min_size().get(), 32);
        assert_eq!(BlockGpu::min_size().get(), 20);
        let particle = [
            "position: vec3<f32>",
            "age: f32",
            "velocity: vec3<f32>",
            "life: f32",
            "seed: u32",
            "size: f32",
            "spin: f32",
            "emitter: u32",
        ];
        let emitter = [
            "position: vec3<f32>",
            "seed: u32",
            "rotation: vec4<f32>",
            "direction: vec3<f32>",
            "spread: f32",
            "extent: vec3<f32>",
            "wind: f32",
            "acceleration: vec3<f32>",
            "drag: f32",
            "speed: vec2<f32>",
            "lifetime: vec2<f32>",
            "turbulence: vec2<f32>",
            "size: vec2<f32>",
            "colours: vec4<u32>",
            "ambient: vec3<f32>",
            "emissive: f32",
            "fade: vec2<f32>",
            "size_jitter: f32",
            "birth_base: u32",
            "sun: f32",
            "lamps: f32",
            "soft: f32",
            "flags: u32",
            "first: u32",
            "ring: u32",
            "cursor: u32",
            "spawn: u32",
        ];
        let step_fields = ["dt: f32", "step: u32", "wind: vec3<f32>", "blocks: u32"];
        let block = [
            "emitter: u32",
            "first_local: u32",
            "cursor: u32",
            "spawn: u32",
            "birth: u32",
        ];
        for (shader, text) in [
            ("simulate.wgsl", SIMULATE_WGSL),
            ("draw.wesl", super::super::render::DRAW_WESL),
        ] {
            assert_eq!(struct_fields(text, "Particle"), particle, "{shader}");
            assert_eq!(struct_fields(text, "Emitter"), emitter, "{shader}");
        }
        assert_eq!(struct_fields(SIMULATE_WGSL, "Step"), step_fields);
        assert_eq!(struct_fields(SIMULATE_WGSL, "Block"), block);
    }

    #[test]
    fn colours_pack_as_unpack2x16float_reads_them() {
        let effect = AshlarEffect {
            colour: [
                LinearRgba::new(0.5, 0.25, 2.0, 1.0),
                LinearRgba::new(0.0, 1.0, 0.125, 0.0),
            ],
            light: ParticleLight::UNLIT,
            ..AshlarEffect::DEFAULT
        };
        let gpu = EmitterGpu::new(&effect, Vec3::ZERO, Quat::IDENTITY, 0, 0, 1);
        let half = |word: u32, high: bool| {
            let bits = if high { word >> 16 } else { word & 0xffff };
            #[expect(clippy::cast_possible_truncation, reason = "sixteen bits")]
            half::f16::from_bits(bits as u16).to_f32()
        };
        assert_eq!(half(gpu.colours.x, false), 0.5);
        assert_eq!(half(gpu.colours.x, true), 0.25);
        assert_eq!(half(gpu.colours.y, false), 2.0);
        assert_eq!(half(gpu.colours.y, true), 1.0);
        assert_eq!(half(gpu.colours.w, false), 0.125);
        assert_eq!(gpu.flags & FLAG_LIT, 0);
    }
}
