//! Particles simulated on the GPU: fire, smoke, embers and the dust that hangs
//! in a sunbeam.
//!
//! An [`AshlarEmitter`] is an entity. Its `GlobalTransform` places the spawn
//! shape, and its [`AshlarEffect`] says what it makes: plain data, so a game
//! keeps its own presets. The particles live in one pool on the GPU, and each
//! emitter owns a ring of slots in it while it is within its `sim_distance` of
//! a camera.
//!
//! Nothing is read back. The main world counts each emitter's births a step
//! with [`sim::births`] and keeps where its ring is up to, and the GPU writes
//! birth `k` of a step into slot `cursor + k` of the ring. A ring is sized so a
//! birth only ever lands on a slot that is dead or about to die, which is what
//! lets the simulation run with no atomics and no free list. Every random
//! number is a hash of the emitter's seed and the particle's birth number, so
//! an emitter that took the same steps made the same particles.
//!
//! The steps are [`AshlarClock`]'s. A frame's steps are one compute dispatch
//! each, over every emitter at once; an emitter that just came into range
//! first simulates `prewarm` seconds in extra dispatches, spread over frames
//! within [`AshlarParticleBudget::prewarm_steps_per_frame`], and is drawn once
//! it is warm. [`AshlarClock::settle`] clears every emitter and steps them all
//! together, which is how a still gets the same particles on every run.
//!
//! The draw is one item per emitter in Bevy's transparent phase, culled and
//! sorted at the middle of its drift ([`AshlarEffect::reach`]) with the panes
//! and the water. A particle is a quad the vertex stage
//! builds from the pool, lit in the fragment stage at its centre by the key
//! light through its cascades and by the clustered lamps through their
//! shadows, and faded into whatever stands behind it with the depth prepass.
//! Sprites are drawn procedurally: no texture is bound.
//!
//! What it does not do: particles do not collide, cast no shadows and are not
//! sorted one by one; an `Alpha` emitter draws its ring oldest first or newest
//! first by which side of it the camera stands. They draw on cameras with
//! `Hdr` only, because a camera without it tonemaps in the surface shader and
//! an untonemapped particle beside it would glare. They write no depth and no
//! motion vectors.
//!
//! On a camera with a temporal filter (Bevy's `TemporalJitter`, which TAA
//! brings) the draw moves out of the transparent phase into a phase of its
//! own, drawn after the resolve and before bloom and the tonemapper, with the
//! unjittered projection. A filter that blends a pixel's history at 1.5 % a
//! frame would otherwise erase a drifting mote and leave a trail behind an
//! ember, and a particle has no motion vector to save it. The price is the
//! order: such a particle is laid over the haze and over a pane in front of
//! it, where in the transparent phase the pane and the haze were laid over
//! the particle. It still fades into the depth prepass, which is jittered by
//! half a pixel at most, too little to show on a soft sprite.
//!
//! [`AshlarPlugin`](crate::baked::AshlarPlugin) adds [`AshlarParticlesPlugin`].
//! With no emitter, nothing is simulated or drawn.

pub mod render;
pub mod sim;

use std::collections::{BTreeMap, HashMap, HashSet};

use bevy::{
    camera::{
        primitives::{Frustum, Sphere},
        visibility::VisibilitySystems,
    },
    prelude::*,
    render::{
        RenderApp,
        extract_resource::{ExtractResource, ExtractResourcePlugin},
    },
    transform::TransformSystems,
};

use crate::clock::{AshlarClock, AshlarClockPlugin, SimulationReady};
use sim::{BLOCK_SIZE, BlockGpu, EmitterGpu, StepGpu};

/// The most particles one emitter may hold.
pub const MAX_EMITTER_CAPACITY: u32 = 4_096;

/// How much of the GPU the particles may take. Insert it before
/// `AshlarPlugin`, as `SurfaceQuality`; the plugin allocates the pool once,
/// from the value it finds on the first frame.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct AshlarParticleBudget {
    /// Particles on the GPU, every emitter together.
    pub pool: u32,
    /// Emitters simulated at once; past it the farthest give back their slots.
    pub emitters: u32,
    /// Particles born in one step, every emitter together.
    pub spawns_per_step: u32,
    /// Emitter-steps of prewarm a frame may run, for emitters that come into range.
    pub prewarm_steps_per_frame: u32,
}

impl AshlarParticleBudget {
    /// A desktop or the browser's full tier: 1.5 MiB of particles.
    pub const FULL: Self = Self {
        pool: 32_768,
        emitters: 256,
        spawns_per_step: 2_048,
        prewarm_steps_per_frame: 2_400,
    };
    /// A phone: an eighth of the pool.
    pub const HANDHELD: Self = Self {
        pool: 4_096,
        emitters: 64,
        spawns_per_step: 512,
        prewarm_steps_per_frame: 600,
    };
}

impl Default for AshlarParticleBudget {
    /// [`AshlarParticleBudget::FULL`].
    fn default() -> Self {
        Self::FULL
    }
}

/// The wind particles drift in, metres per second, world frame. A game writes it.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct AshlarParticleWind(pub Vec3);

/// A source of particles. Its `GlobalTransform` places the spawn shape; its
/// `InheritedVisibility` and distance decide whether it is drawn.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
#[require(Transform, Visibility)]
pub struct AshlarEmitter {
    /// What it makes.
    pub effect: AshlarEffect,
    /// Every random number of every particle comes from this and the particle's birth number.
    pub seed: u32,
    /// Multiplies the effect's rate: a look or the weather turns it; 0 stops births and lets the living run out.
    ///
    /// The ring is sized for the effect's own rate, so above 1 it can run
    /// full, and a birth then takes the oldest living particle's slot. Raise
    /// the effect's rate, or its capacity, for a lasting increase.
    pub rate: f32,
    /// Not drawn past this many metres from every camera, fading out over the last fifth.
    pub draw_distance: f32,
    /// Not simulated past this: it gives back its slots and prewarms when it comes back.
    pub sim_distance: f32,
}

impl AshlarEmitter {
    /// Rate 1, drawn to 60 m, simulated to 80 m.
    #[must_use]
    pub const fn new(effect: AshlarEffect, seed: u32) -> Self {
        Self {
            effect,
            seed,
            rate: 1.0,
            draw_distance: 60.0,
            sim_distance: 80.0,
        }
    }

    /// The same emitter with its rate multiplied by `rate`.
    #[must_use]
    pub const fn with_rate(self, rate: f32) -> Self {
        Self { rate, ..self }
    }

    /// The same emitter drawn to `draw` metres and simulated to `sim`.
    #[must_use]
    pub const fn with_distances(self, draw: f32, sim: f32) -> Self {
        Self {
            draw_distance: draw,
            sim_distance: sim,
            ..self
        }
    }
}

/// What an emitter makes. Plain data; a game keeps its presets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AshlarEffect {
    /// Births a second.
    pub rate: f32,
    /// Seconds, least and most.
    pub lifetime: [f32; 2],
    /// The ring's size; 0 is the rated size [`ring`](Self::ring) works out,
    /// so no living particle is overwritten.
    pub capacity: u32,
    /// Seconds simulated before it is first drawn.
    pub prewarm: f32,
    /// Where a particle is born, in the emitter's frame.
    pub shape: SpawnShape,
    /// Initial direction in the emitter's frame, a unit vector.
    pub direction: Vec3,
    /// The half-angle of the cone round `direction`, radians.
    pub spread: f32,
    /// m/s, least and most.
    pub speed: [f32; 2],
    /// World m/s²: gravity down, buoyancy up.
    pub acceleration: Vec3,
    /// 1/s: how fast velocity eases toward `wind × AshlarParticleWind`.
    pub drag: f32,
    /// How much of `AshlarParticleWind` the velocity eases toward: 1 is all of it.
    pub wind: f32,
    /// Value-noise turbulence: its strength, in m/s gained a second, and its
    /// scale in metres.
    pub turbulence: [f32; 2],
    /// Diameter in metres at birth and at death.
    pub size: [f32; 2],
    /// A ± share each particle's size is jittered by, from its own hash.
    pub size_jitter: f32,
    /// Linear colour and opacity at birth and death.
    pub colour: [LinearRgba; 2],
    /// Light it gives off itself, in cd/m² per unit of colour; unlit glow on top of what it is lit by.
    pub emissive: f32,
    /// Shares of life over which it fades in and out.
    pub fade: [f32; 2],
    /// The shape drawn.
    pub sprite: ParticleSprite,
    /// How it is laid over what is behind it.
    pub blend: ParticleBlend,
    /// How it is lit.
    pub light: ParticleLight,
    /// Metres over which it fades into what stands behind it; 0 is a hard edge.
    pub soft: f32,
    /// Metres round the emitter its particles stay within in still air. The
    /// draw is culled and sorted by [`reach`](Self::reach), which carries
    /// this along the drift.
    pub bounds: f32,
}

impl AshlarEffect {
    /// A small white glow rising from a point: something to start from.
    pub const DEFAULT: Self = Self {
        rate: 10.0,
        lifetime: [1.0, 2.0],
        capacity: 0,
        prewarm: 0.0,
        shape: SpawnShape::Point,
        direction: Vec3::Y,
        spread: 0.3,
        speed: [0.2, 0.5],
        acceleration: Vec3::ZERO,
        drag: 0.0,
        wind: 0.0,
        turbulence: [0.0, 1.0],
        size: [0.05, 0.05],
        size_jitter: 0.0,
        colour: [LinearRgba::WHITE, LinearRgba::WHITE],
        emissive: 1.0,
        fade: [0.1, 0.3],
        sprite: ParticleSprite::Soft,
        blend: ParticleBlend::Add,
        light: ParticleLight::UNLIT,
        soft: 0.0,
        bounds: 1.0,
    };

    /// `capacity`, or the rated ring size when it is 0: `ceil(rate × (1.1 ×
    /// lifetime[1] + 2 steps)) + 1`. The two steps and the one slot cover the
    /// births a step rounds up, so a short-lived flame's ring holds too.
    #[must_use]
    pub fn ring(&self) -> u32 {
        if self.capacity > 0 {
            return self.capacity;
        }
        let rated = (self.rate.max(0.0)
            * (1.1 * self.lifetime[1].max(0.0) + 2.0 * AshlarClock::STEP_SECONDS))
            .ceil();
        if !rated.is_finite() || rated >= 1.0e9 {
            return u32::MAX;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a non-negative whole number below 1e9"
        )]
        let rated = rated as u32;
        rated + 1
    }

    /// Refuses a ring over `MAX_EMITTER_CAPACITY`, a lifetime not above 0 or
    /// out of order, a NaN, a negative size or rate, a soft edge or bounds below 0.
    pub fn validate(&self) -> Result<(), AshlarEffectError> {
        let numbers: [(&'static str, &[f32]); 13] = [
            ("rate", &[self.rate]),
            ("lifetime", &self.lifetime),
            ("prewarm", &[self.prewarm]),
            ("direction", &self.direction.to_array()),
            ("spread", &[self.spread]),
            ("speed", &self.speed),
            ("acceleration", &self.acceleration.to_array()),
            ("drag", &[self.drag, self.wind]),
            ("turbulence", &self.turbulence),
            ("size", &[self.size[0], self.size[1], self.size_jitter]),
            (
                "colour",
                &[
                    self.colour[0].red,
                    self.colour[0].green,
                    self.colour[0].blue,
                    self.colour[0].alpha,
                    self.colour[1].red,
                    self.colour[1].green,
                    self.colour[1].blue,
                    self.colour[1].alpha,
                ],
            ),
            ("emissive", &[self.emissive, self.fade[0], self.fade[1]]),
            (
                "light",
                &[
                    self.light.sun,
                    self.light.lamps,
                    self.light.ambient.red,
                    self.light.ambient.green,
                    self.light.ambient.blue,
                    self.soft,
                    self.bounds,
                ],
            ),
        ];
        for (name, values) in numbers {
            if values.iter().any(|value| !value.is_finite()) {
                return Err(AshlarEffectError::NotFinite(name));
            }
        }
        if !(self.lifetime[0] > 0.0 && self.lifetime[1] >= self.lifetime[0]) {
            return Err(AshlarEffectError::BadLifetime(self.lifetime));
        }
        for (name, value) in [
            ("rate", self.rate),
            ("size", self.size[0].min(self.size[1])),
            ("soft", self.soft),
            ("bounds", self.bounds),
            ("prewarm", self.prewarm),
            ("drag", self.drag),
            ("speed", self.speed[0].min(self.speed[1])),
            ("emissive", self.emissive),
        ] {
            if value < 0.0 {
                return Err(AshlarEffectError::Negative(name));
            }
        }
        let ring = self.ring();
        if ring > MAX_EMITTER_CAPACITY {
            return Err(AshlarEffectError::RingTooLarge(ring));
        }
        Ok(())
    }

    /// The velocity its particles have on average, roughly: the cone's
    /// middle at the middle speed, what the acceleration adds over half a
    /// life, and the wind it eases toward. What an `Alpha` emitter's draw
    /// order is decided by.
    #[must_use]
    pub fn mean_velocity(&self, rotation: Quat, wind: Vec3) -> Vec3 {
        let speed = f32::midpoint(self.speed[0], self.speed[1]);
        let life = f32::midpoint(self.lifetime[0], self.lifetime[1]);
        rotation * self.direction.normalize_or(Vec3::Y) * speed
            + self.acceleration * (0.5 * life)
            + wind * self.wind
    }

    /// The sphere its particles stay within, from an emitter at `position`:
    /// the drift is [`mean_velocity`](Self::mean_velocity) over the longest
    /// life, and the sphere is centred half way along it, `bounds` plus half
    /// the drift across. A plume a gale lays 30 m downwind is drawn while its
    /// far end is in view, with the stack out of it, and sorts at its middle.
    #[must_use]
    pub fn reach(&self, position: Vec3, rotation: Quat, wind: Vec3) -> Sphere {
        let half = self.mean_velocity(rotation, wind) * (0.5 * self.lifetime[1].max(0.0));
        Sphere {
            center: (position + half).into(),
            radius: self.bounds + half.length(),
        }
    }
}

impl Default for AshlarEffect {
    /// [`AshlarEffect::DEFAULT`].
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Where in the emitter's frame a particle is born.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpawnShape {
    /// At the emitter's origin.
    Point,
    /// Anywhere in a ball.
    Sphere {
        /// Metres.
        radius: f32,
    },
    /// Anywhere in a box of these half sizes.
    Box {
        /// Half the box's size on each axis, metres.
        half: Vec3,
    },
    /// Anywhere on a disc in the emitter's XZ plane.
    Disc {
        /// Metres.
        radius: f32,
    },
}

/// The shape drawn, procedurally: no texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleSprite {
    /// A Gaussian disc: motes, embers.
    Soft,
    /// A disc broken by value noise of its seed: smoke.
    Puff,
    /// A teardrop stretched along its velocity, two and a half times as long
    /// as it is wide: flame.
    Flame,
    /// A thin streak along its velocity, eight times as long as it is wide:
    /// sparks.
    Streak,
}

/// How a particle is laid over what is behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleBlend {
    /// Adds light: fire, embers, motes. Order does not matter.
    Add,
    /// Premultiplied alpha over what is behind: smoke. Drawn far emitters first,
    /// and within an emitter oldest or newest first by which side the camera is on.
    Alpha,
}

/// How a particle is lit: isotropically, at its centre, in the fragment stage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleLight {
    /// The key light, through its cascades, times this.
    pub sun: f32,
    /// The clustered point and spot lights, through their shadows where they have them.
    pub lamps: f32,
    /// A constant fill, linear, cd/m².
    pub ambient: LinearRgba,
}

impl ParticleLight {
    /// No light at all: the particle shows only its `emissive`.
    pub const UNLIT: Self = Self {
        sun: 0.0,
        lamps: 0.0,
        ambient: LinearRgba::NONE,
    };

    /// Whether nothing lights it.
    #[must_use]
    pub fn is_unlit(&self) -> bool {
        self.sun <= 0.0
            && self.lamps <= 0.0
            && self.ambient.red <= 0.0
            && self.ambient.green <= 0.0
            && self.ambient.blue <= 0.0
    }
}

/// Where an emitter's slots are, read-only, for a HUD or a test.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct AshlarEmitterSlots {
    /// The first slot of its ring in the pool.
    pub first: u32,
    /// How many slots the ring holds.
    pub ring: u32,
    /// Births since it was allocated.
    pub born: u64,
    /// Steps it has been simulated since it was allocated.
    pub steps: u64,
}

/// Why an effect was refused.
#[derive(Clone, Debug, PartialEq)]
pub enum AshlarEffectError {
    /// Its ring is larger than [`MAX_EMITTER_CAPACITY`].
    RingTooLarge(u32),
    /// Its least lifetime is not above zero, or its most is below its least.
    BadLifetime([f32; 2]),
    /// The named field holds a NaN or an infinity.
    NotFinite(&'static str),
    /// The named field is below zero.
    Negative(&'static str),
}

impl std::fmt::Display for AshlarEffectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RingTooLarge(ring) => write!(
                f,
                "the effect needs {ring} slots, more than the {MAX_EMITTER_CAPACITY} one emitter may hold"
            ),
            Self::BadLifetime([least, most]) => write!(
                f,
                "the lifetime runs from {least} s to {most} s; it must be above zero and in order"
            ),
            Self::NotFinite(field) => write!(f, "`{field}` is not a finite number"),
            Self::Negative(field) => write!(f, "`{field}` is below zero"),
        }
    }
}

impl std::error::Error for AshlarEffectError {}

/// The allocator and planner in the main world, the compute pass and the
/// draw in the render world. Added by `AshlarPlugin`.
#[derive(Clone, Copy, Debug, Default)]
pub struct AshlarParticlesPlugin;

/// Marks an app the particle plugin was already added to.
#[derive(Resource, Default)]
struct ParticlesAdded;

impl Plugin for AshlarParticlesPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<ParticlesAdded>() {
            return;
        }
        app.init_resource::<ParticlesAdded>()
            .init_resource::<AshlarParticleWind>()
            .init_resource::<ParticleFrame>()
            .add_plugins(AshlarClockPlugin)
            .add_systems(
                PostUpdate,
                plan_particles
                    .after(TransformSystems::Propagate)
                    .after(VisibilitySystems::VisibilityPropagate),
            );
        if app.get_sub_app(RenderApp).is_some() {
            let ready = SimulationReady::default();
            app.insert_resource(ready.clone())
                .add_plugins(ExtractResourcePlugin::<ParticleFrame>::default());
            render::build(app, ready);
        }
    }

    fn is_unique(&self) -> bool {
        false
    }

    /// The shaders are inserted in `finish`, for the film's reason: an app
    /// with no `Assets<Shader>` has no renderer to need them.
    fn finish(&self, app: &mut App) {
        if !app.world().contains_resource::<AshlarParticleBudget>() {
            app.init_resource::<AshlarParticleBudget>();
        }
        render::finish(app);
    }
}

/// One emitter as the planner sees it this frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EmitterInput {
    pub entity: Entity,
    pub emitter: AshlarEmitter,
    pub position: Vec3,
    pub rotation: Quat,
    pub visible: bool,
}

/// One camera as the planner sees it this frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CameraInput {
    pub entity: Entity,
    pub position: Vec3,
    pub frustum: Option<Frustum>,
}

/// One dispatch of the simulation: a step's uniform and how many blocks it runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Dispatch {
    pub step: StepGpu,
    pub blocks: u32,
}

/// One emitter to draw, and the cameras that see it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DrawEmitter {
    pub entity: Entity,
    /// Its index in the emitter table.
    pub slot: u32,
    pub first: u32,
    pub ring: u32,
    /// Its oldest slot, counted from `first`.
    pub oldest: u32,
    /// The emitter, which side of it the camera stands deciding the ring's order.
    pub centre: Vec3,
    /// The middle of its [`AshlarEffect::reach`], where it is sorted.
    pub middle: Vec3,
    pub blend: ParticleBlend,
    pub lit: bool,
    pub mean_velocity: Vec3,
    /// Each camera that sees it, with the share its draw distance leaves.
    pub cameras: Vec<(Entity, f32)>,
}

/// What the render world does with the particles this frame. Planned in the
/// main world and extracted whole.
#[derive(Resource, ExtractResource, Clone, Debug, Default, PartialEq)]
#[extract_app(RenderApp)]
pub(crate) struct ParticleFrame {
    /// Counts up each planned frame, so a frame is simulated once.
    pub generation: u64,
    /// The budget the pool was sized by.
    pub budget: Option<AshlarParticleBudget>,
    /// The emitter table, one entry a slot, `budget.emitters` long.
    pub table: Vec<EmitterGpu>,
    /// Slot ranges to clear before the dispatches: `(first, count)`.
    pub clears: Vec<(u32, u32)>,
    pub dispatches: Vec<Dispatch>,
    pub blocks: Vec<BlockGpu>,
    pub draws: Vec<DrawEmitter>,
}

/// First-fit ranges of a pool of slots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SlotAllocator {
    /// Free ranges, `start → length`, never touching one another.
    free: BTreeMap<u32, u32>,
}

impl SlotAllocator {
    pub(crate) fn new(size: u32) -> Self {
        let mut free = BTreeMap::new();
        if size > 0 {
            free.insert(0, size);
        }
        Self { free }
    }

    /// The first free range of `length` slots, taken.
    pub(crate) fn allocate(&mut self, length: u32) -> Option<u32> {
        if length == 0 {
            return None;
        }
        let (&start, &free) = self.free.iter().find(|(_, free)| **free >= length)?;
        self.free.remove(&start);
        if free > length {
            self.free.insert(start + length, free - length);
        }
        Some(start)
    }

    /// Gives `length` slots from `start` back, joined to the free ranges beside them.
    pub(crate) fn release(&mut self, start: u32, length: u32) {
        let mut start = start;
        let mut length = length;
        if let Some((&before, &before_length)) = self.free.range(..start).next_back()
            && before + before_length == start
        {
            self.free.remove(&before);
            start = before;
            length += before_length;
        }
        if let Some(&after_length) = self.free.get(&(start + length)) {
            self.free.remove(&(start + length));
            length += after_length;
        }
        self.free.insert(start, length);
    }

    /// Free slots, every range together.
    #[cfg(test)]
    pub(crate) fn free(&self) -> u32 {
        self.free.values().sum()
    }
}

/// One emitter holding slots.
#[derive(Clone, Copy, Debug)]
struct Live {
    slot: u32,
    first: u32,
    ring: u32,
    cursor: u32,
    born: u64,
    steps: u64,
    carry: f32,
    prewarm_left: u32,
    effect: AshlarEffect,
    seed: u32,
    distance: f32,
}

/// The main world's half: who holds which slots, and what each frame runs.
#[derive(Resource, Debug)]
pub(crate) struct Planner {
    budget: AshlarParticleBudget,
    slots: SlotAllocator,
    table: Vec<Option<Entity>>,
    live: HashMap<Entity, Live>,
    refused: HashSet<Entity>,
    generation: u64,
}

impl Planner {
    pub(crate) fn new(budget: AshlarParticleBudget) -> Self {
        Self {
            budget,
            slots: SlotAllocator::new(budget.pool),
            table: vec![None; budget.emitters as usize],
            live: HashMap::new(),
            refused: HashSet::new(),
            generation: 0,
        }
    }

    /// The slots `entity` holds, if it holds any.
    pub(crate) fn slots_of(&self, entity: Entity) -> Option<AshlarEmitterSlots> {
        self.live.get(&entity).map(|live| AshlarEmitterSlots {
            first: live.first,
            ring: live.ring,
            born: live.born,
            steps: live.steps,
        })
    }

    fn release(&mut self, entity: Entity) {
        if let Some(live) = self.live.remove(&entity) {
            self.slots.release(live.first, live.ring);
            if let Some(slot) = self.table.get_mut(live.slot as usize) {
                *slot = None;
            }
        }
    }

    /// Plans one frame: who holds slots, and the dispatches and draws.
    #[expect(
        clippy::too_many_lines,
        reason = "one frame's plan: admit, reset, step, prewarm, draw"
    )]
    pub(crate) fn plan(
        &mut self,
        emitters: &[EmitterInput],
        cameras: &[CameraInput],
        clock: &AshlarClock,
        wind: Vec3,
    ) -> ParticleFrame {
        self.generation += 1;
        let mut frame = ParticleFrame {
            generation: self.generation,
            budget: Some(self.budget),
            ..ParticleFrame::default()
        };

        // Who is in range, nearest first, ties by seed and then by entity.
        let mut candidates: Vec<(f32, &EmitterInput)> = Vec::new();
        for input in emitters {
            if let Err(error) = input.emitter.effect.validate() {
                if self.refused.insert(input.entity) {
                    tracing::warn!("particle emitter {} refused: {error}", input.entity);
                }
                continue;
            }
            self.refused.remove(&input.entity);
            let distance = cameras
                .iter()
                .map(|camera| camera.position.distance(input.position))
                .fold(f32::INFINITY, f32::min);
            if distance <= input.emitter.sim_distance {
                candidates.push((distance, input));
            }
        }
        candidates.sort_by(|(da, a), (db, b)| {
            da.total_cmp(db)
                .then(a.emitter.seed.cmp(&b.emitter.seed))
                .then(a.entity.index().cmp(&b.entity.index()))
        });
        candidates.truncate(self.budget.emitters as usize);

        // Give back the slots of those out of range, despawned, over budget,
        // or whose ring changed size.
        let kept: HashMap<Entity, (f32, &EmitterInput)> = candidates
            .iter()
            .map(|(distance, input)| (input.entity, (*distance, *input)))
            .collect();
        let stale: Vec<Entity> = self
            .live
            .iter()
            .filter(|(entity, live)| {
                kept.get(entity)
                    .is_none_or(|(_, input)| input.emitter.effect.ring() != live.ring)
            })
            .map(|(entity, _)| *entity)
            .collect();
        for entity in stale {
            self.release(entity);
        }

        // Admit the rest, nearest first, taking slots from farther ones when
        // the pool is full.
        let settled = clock.settled_this_frame();
        let dt = AshlarClock::STEP_SECONDS;
        for (distance, input) in &candidates {
            let entity = input.entity;
            if let Some(live) = self.live.get_mut(&entity) {
                live.distance = *distance;
                live.effect = input.emitter.effect;
                live.seed = input.emitter.seed;
                continue;
            }
            let ring = input.emitter.effect.ring();
            let mut first = self.slots.allocate(ring);
            while first.is_none() {
                let farther = self
                    .live
                    .iter()
                    .filter(|(_, live)| live.distance > *distance)
                    // Admission's order reversed: the farthest yields, a tie
                    // to the higher seed, then the higher index, never to
                    // the map's order.
                    .max_by(|(ea, a), (eb, b)| {
                        a.distance
                            .total_cmp(&b.distance)
                            .then(a.seed.cmp(&b.seed))
                            .then(ea.index().cmp(&eb.index()))
                    })
                    .map(|(entity, _)| *entity);
                let Some(farther) = farther else { break };
                self.release(farther);
                first = self.slots.allocate(ring);
            }
            let Some(first) = first else { continue };
            let Some(slot) = self.table.iter().position(Option::is_none) else {
                self.slots.release(first, ring);
                continue;
            };
            self.table[slot] = Some(entity);
            frame.clears.push((first, ring));
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a non-negative step count of a few seconds"
            )]
            let prewarm_left = if settled {
                0
            } else {
                (input.emitter.effect.prewarm / dt).ceil().max(0.0) as u32
            };
            #[expect(
                clippy::cast_possible_truncation,
                reason = "the table is `budget.emitters` long, a u32"
            )]
            let slot = slot as u32;
            self.live.insert(
                entity,
                Live {
                    slot,
                    first,
                    ring,
                    cursor: 0,
                    born: 0,
                    steps: 0,
                    carry: 0.0,
                    prewarm_left,
                    effect: input.emitter.effect,
                    seed: input.emitter.seed,
                    distance: *distance,
                },
            );
        }

        // A settle clears every emitter and steps them all together.
        if settled {
            for live in self.live.values_mut() {
                if !frame.clears.contains(&(live.first, live.ring)) {
                    frame.clears.push((live.first, live.ring));
                }
                live.cursor = 0;
                live.born = 0;
                live.steps = 0;
                live.carry = 0.0;
                live.prewarm_left = 0;
            }
        }

        // The table: every emitter where it stands now.
        if !self.live.is_empty() {
            frame.table = vec![EmitterGpu::default(); self.table.len()];
        }
        let rates: HashMap<Entity, f32> = candidates
            .iter()
            .map(|(_, input)| (input.entity, input.emitter.rate))
            .collect();
        for (_, input) in &candidates {
            if let Some(live) = self.live.get(&input.entity) {
                frame.table[live.slot as usize] = EmitterGpu::new(
                    &live.effect,
                    input.position,
                    input.rotation,
                    live.seed,
                    live.first,
                    live.ring,
                );
            }
        }

        // The steps, in a stable order so the plan does not depend on the
        // order the entities were spawned in.
        let mut order: Vec<Entity> = self.live.keys().copied().collect();
        order.sort_by_key(|entity| {
            let live = &self.live[entity];
            (live.slot, entity.index())
        });
        let plan_step = |entities: &[Entity],
                         live: &mut HashMap<Entity, Live>,
                         frame: &mut ParticleFrame,
                         step: u64| {
            let start = frame.blocks.len();
            let mut spawned = 0_u32;
            for entity in entities {
                let Some(held) = live.get_mut(entity) else {
                    continue;
                };
                let rate = rates.get(entity).copied().unwrap_or(1.0);
                let (count, carry) = sim::births(&held.effect, rate, held.carry, dt);
                let count = count.min(self.budget.spawns_per_step.saturating_sub(spawned));
                spawned += count;
                held.carry = carry;
                let mut local = 0;
                while local < held.ring {
                    frame.blocks.push(BlockGpu {
                        emitter: held.slot,
                        first_local: local,
                        cursor: held.cursor,
                        spawn: count,
                        birth: low_bits(held.born),
                    });
                    local += BLOCK_SIZE;
                }
                held.cursor = (held.cursor + count) % held.ring.max(1);
                held.born += u64::from(count);
                held.steps += 1;
            }
            let blocks = frame.blocks.len() - start;
            if blocks > 0 {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "block counts of a pool of at most a few hundred thousand slots"
                )]
                frame.dispatches.push(Dispatch {
                    step: StepGpu {
                        dt,
                        step: low_bits(step),
                        wind,
                        blocks: start as u32,
                    },
                    blocks: blocks as u32,
                });
            }
        };

        let warm: Vec<Entity> = order
            .iter()
            .copied()
            .filter(|entity| self.live[entity].prewarm_left == 0)
            .collect();
        let steps = clock.steps_this_frame();
        let first_step = clock.steps().saturating_sub(u64::from(steps));
        for s in 0..steps {
            plan_step(&warm, &mut self.live, &mut frame, first_step + u64::from(s));
        }

        // Prewarm, nearest first, within the frame's budget of emitter-steps.
        let mut warming: Vec<Entity> = order
            .iter()
            .copied()
            .filter(|entity| self.live[entity].prewarm_left > 0)
            .collect();
        warming.sort_by(|a, b| {
            self.live[a]
                .distance
                .total_cmp(&self.live[b].distance)
                .then(a.index().cmp(&b.index()))
        });
        let mut allowance = self.budget.prewarm_steps_per_frame;
        let mut takes: Vec<(Entity, u32)> = Vec::new();
        for entity in warming {
            let take = self.live[&entity].prewarm_left.min(allowance);
            if take == 0 {
                break;
            }
            allowance -= take;
            takes.push((entity, take));
        }
        let most = takes.iter().map(|(_, take)| *take).max().unwrap_or(0);
        for j in 0..most {
            let these: Vec<Entity> = takes
                .iter()
                .filter(|(_, take)| *take > j)
                .map(|(entity, _)| *entity)
                .collect();
            plan_step(&these, &mut self.live, &mut frame, clock.steps());
        }
        for (entity, take) in takes {
            if let Some(live) = self.live.get_mut(&entity) {
                live.prewarm_left -= take;
            }
        }

        // The draws: warm, visible, and within a camera's draw distance.
        for (_, input) in &candidates {
            let Some(live) = self.live.get(&input.entity) else {
                continue;
            };
            if live.prewarm_left > 0 || !input.visible {
                continue;
            }
            let draw = input.emitter.draw_distance;
            // Round the drift, not the emitter: a plume leaning in a gale
            // runs far past `bounds`.
            let sphere = live.effect.reach(input.position, input.rotation, wind);
            let seen: Vec<(Entity, f32)> = cameras
                .iter()
                .filter_map(|camera| {
                    let distance = camera.position.distance(input.position);
                    let share = ((draw - distance) / (0.2 * draw).max(1.0e-3)).clamp(0.0, 1.0);
                    let inside = camera
                        .frustum
                        .is_none_or(|frustum| frustum.intersects_sphere(&sphere, true));
                    (share > 0.0 && inside).then_some((camera.entity, share))
                })
                .collect();
            if seen.is_empty() {
                continue;
            }
            frame.draws.push(DrawEmitter {
                entity: input.entity,
                slot: live.slot,
                first: live.first,
                ring: live.ring,
                oldest: live.cursor,
                centre: input.position,
                middle: sphere.center.into(),
                blend: live.effect.blend,
                lit: !live.effect.light.is_unlit(),
                mean_velocity: live.effect.mean_velocity(input.rotation, wind),
                cameras: seen,
            });
        }
        frame
    }
}

/// The low 32 bits of a count, as the GPU's numbers carry it.
#[expect(clippy::cast_possible_truncation, reason = "the low 32 bits, wanted")]
fn low_bits(count: u64) -> u32 {
    count as u32
}

/// Gathers the emitters and cameras, plans the frame, and writes each
/// emitter's [`AshlarEmitterSlots`].
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
#[allow(clippy::too_many_arguments, reason = "one system's inputs")]
fn plan_particles(
    mut commands: Commands,
    mut planner: Option<ResMut<Planner>>,
    budget: Option<Res<AshlarParticleBudget>>,
    clock: Option<Res<AshlarClock>>,
    wind: Option<Res<AshlarParticleWind>>,
    ready: Option<Res<SimulationReady>>,
    mut frame: ResMut<ParticleFrame>,
    emitters: Query<(
        Entity,
        &AshlarEmitter,
        &GlobalTransform,
        Option<&InheritedVisibility>,
        Option<&AshlarEmitterSlots>,
    )>,
    cameras: Query<(Entity, &GlobalTransform, Option<&Frustum>, &Camera)>,
    mut gone: RemovedComponents<AshlarEmitter>,
) {
    let Some(planner) = planner.as_deref_mut() else {
        let budget = budget.map_or(AshlarParticleBudget::FULL, |budget| *budget);
        commands.insert_resource(Planner::new(budget));
        return;
    };
    for entity in gone.read() {
        planner.release(entity);
        if let Ok(mut held) = commands.get_entity(entity) {
            held.remove::<AshlarEmitterSlots>();
        }
    }
    if ready.is_some_and(|ready| !ready.is_ready()) {
        // Nothing runs until the compute pipeline has compiled.
        return;
    }
    let clock = clock.map_or_else(AshlarClock::default, |clock| *clock);
    let wind = wind.map_or(Vec3::ZERO, |wind| wind.0);
    let inputs: Vec<EmitterInput> = emitters
        .iter()
        .map(|(entity, emitter, transform, visibility, _)| {
            let (_, rotation, position) = transform.to_scale_rotation_translation();
            EmitterInput {
                entity,
                emitter: *emitter,
                position,
                rotation,
                visible: visibility.is_none_or(|visibility| visibility.get()),
            }
        })
        .collect();
    let cameras: Vec<CameraInput> = cameras
        .iter()
        .filter(|(.., camera)| camera.is_active)
        .map(|(entity, transform, frustum, _)| CameraInput {
            entity,
            position: transform.translation(),
            frustum: frustum.copied(),
        })
        .collect();
    *frame = planner.plan(&inputs, &cameras, &clock, wind);
    for (entity, _, _, _, held) in &emitters {
        let now = planner.slots_of(entity);
        if now.as_ref() != held {
            match now {
                Some(slots) => {
                    commands.entity(entity).insert(slots);
                }
                None => {
                    commands.entity(entity).remove::<AshlarEmitterSlots>();
                }
            }
        }
    }
}

/// The starting presets of the design, one per spawn shape and sprite, for
/// the tests.
#[cfg(test)]
#[expect(clippy::too_many_lines, reason = "one table of presets")]
pub(crate) fn presets_for_tests() -> Vec<(&'static str, AshlarEffect)> {
    let fire = LinearRgba::new(1.0, 0.45, 0.12, 1.0);
    vec![
        (
            "hearth flame",
            AshlarEffect {
                rate: 70.0,
                lifetime: [0.35, 0.7],
                shape: SpawnShape::Sphere { radius: 0.08 },
                spread: 0.35,
                speed: [0.4, 0.6],
                acceleration: Vec3::new(0.0, 1.5, 0.0),
                turbulence: [0.3, 0.1],
                size: [0.10, 0.04],
                colour: [fire, LinearRgba::new(0.4, 0.05, 0.0, 1.0)],
                emissive: 4.0,
                sprite: ParticleSprite::Flame,
                ..AshlarEffect::DEFAULT
            },
        ),
        (
            "embers",
            AshlarEffect {
                rate: 5.0,
                lifetime: [1.5, 3.0],
                spread: 0.6,
                speed: [0.6, 1.0],
                acceleration: Vec3::new(0.0, -0.5, 0.0),
                turbulence: [0.5, 0.3],
                size: [0.008, 0.008],
                ..AshlarEffect::DEFAULT
            },
        ),
        (
            "candle",
            AshlarEffect {
                rate: 30.0,
                lifetime: [0.12, 0.18],
                spread: 0.0,
                speed: [0.15, 0.15],
                size: [0.012, 0.012],
                sprite: ParticleSprite::Flame,
                ..AshlarEffect::DEFAULT
            },
        ),
        (
            "smoke",
            AshlarEffect {
                rate: 6.0,
                lifetime: [6.0, 10.0],
                shape: SpawnShape::Disc { radius: 0.2 },
                spread: 0.2,
                speed: [0.7, 0.9],
                acceleration: Vec3::new(0.0, 0.5, 0.0),
                drag: 0.4,
                wind: 1.0,
                turbulence: [0.4, 1.5],
                size: [0.35, 2.2],
                colour: [
                    LinearRgba::new(0.3, 0.28, 0.25, 0.35),
                    LinearRgba::new(0.3, 0.28, 0.25, 0.0),
                ],
                sprite: ParticleSprite::Puff,
                blend: ParticleBlend::Alpha,
                light: ParticleLight {
                    sun: 1.0,
                    lamps: 1.0,
                    ambient: LinearRgba::new(0.2, 0.2, 0.25, 1.0),
                },
                soft: 0.5,
                bounds: 12.0,
                ..AshlarEffect::DEFAULT
            },
        ),
        (
            "motes",
            AshlarEffect {
                rate: 60.0,
                lifetime: [20.0, 40.0],
                capacity: 0,
                shape: SpawnShape::Box {
                    half: Vec3::new(1.5, 1.2, 1.5),
                },
                spread: std::f32::consts::PI,
                speed: [0.0, 0.02],
                drag: 0.5,
                turbulence: [0.03, 0.5],
                size: [0.003, 0.003],
                size_jitter: 0.3,
                light: ParticleLight {
                    sun: 1.0,
                    lamps: 1.0,
                    ambient: LinearRgba::NONE,
                },
                emissive: 0.0,
                bounds: 2.5,
                ..AshlarEffect::DEFAULT
            },
        ),
        (
            // Short and fast: whole births a step make the margin the ring
            // needs larger than a tenth of a life.
            "short sparks",
            AshlarEffect {
                rate: 90.0,
                lifetime: [0.1, 0.1],
                spread: 0.5,
                speed: [1.0, 2.0],
                sprite: ParticleSprite::Streak,
                size: [0.004, 0.002],
                ..AshlarEffect::DEFAULT
            },
        ),
        (
            "sparks",
            AshlarEffect {
                rate: 20.0,
                lifetime: [0.4, 0.8],
                shape: SpawnShape::Point,
                spread: 0.5,
                speed: [1.0, 2.0],
                acceleration: Vec3::new(0.0, -9.8, 0.0),
                sprite: ParticleSprite::Streak,
                size: [0.004, 0.002],
                ..AshlarEffect::DEFAULT
            },
        ),
    ]
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "fixtures a failure of which is the test failing"
)]
mod tests {
    use super::*;

    #[test]
    fn the_allocator_gives_disjoint_ranges_and_reuses_freed_ones() {
        let mut slots = SlotAllocator::new(100);
        let a = slots.allocate(30).unwrap();
        let b = slots.allocate(30).unwrap();
        let c = slots.allocate(30).unwrap();
        assert_eq!((a, b, c), (0, 30, 60));
        assert_eq!(slots.allocate(30), None, "ten slots are left");
        slots.release(b, 30);
        assert_eq!(
            slots.allocate(20),
            Some(30),
            "first fit takes the freed range"
        );
        slots.release(a, 30);
        slots.release(30, 20);
        assert_eq!(
            slots.allocate(50),
            Some(0),
            "two freed ranges side by side are one"
        );
        slots.release(0, 50);
        slots.release(c, 30);
        assert_eq!(slots.free(), 100);
        assert_eq!(slots.allocate(100), Some(0), "everything joined again");
        assert_eq!(slots.allocate(0), None);
    }

    fn input(world: &mut World, seed: u32, x: f32, effect: AshlarEffect) -> EmitterInput {
        EmitterInput {
            entity: world.spawn_empty().id(),
            emitter: AshlarEmitter::new(effect, seed),
            position: Vec3::new(x, 0.0, 0.0),
            rotation: Quat::IDENTITY,
            visible: true,
        }
    }

    #[test]
    fn over_budget_the_farthest_emitters_give_back_their_slots() {
        let mut world = World::new();
        let camera = CameraInput {
            entity: world.spawn_empty().id(),
            position: Vec3::ZERO,
            frustum: None,
        };
        let effect = AshlarEffect {
            capacity: 100,
            ..AshlarEffect::DEFAULT
        };
        let budget = AshlarParticleBudget {
            pool: 1_000,
            emitters: 3,
            spawns_per_step: 1_000,
            prewarm_steps_per_frame: 1_000,
        };
        // Two at 5 m, broken by seed; one at 2 m; one at 9 m.
        let tie_high = input(&mut world, 9, 5.0, effect);
        let near = input(&mut world, 4, 2.0, effect);
        let tie_low = input(&mut world, 1, -5.0, effect);
        let far = input(&mut world, 0, 9.0, effect);
        let mut planner = Planner::new(budget);
        let clock = AshlarClock::default();
        planner.plan(&[far, tie_high, near], &[camera], &clock, Vec3::ZERO);
        assert!(
            planner.slots_of(far.entity).is_some(),
            "three fit the budget"
        );
        planner.plan(
            &[far, tie_high, near, tie_low],
            &[camera],
            &clock,
            Vec3::ZERO,
        );
        assert!(planner.slots_of(near.entity).is_some());
        assert!(
            planner.slots_of(tie_low.entity).is_some(),
            "the lower seed wins a tie"
        );
        assert!(planner.slots_of(tie_high.entity).is_some());
        assert!(
            planner.slots_of(far.entity).is_none(),
            "the farthest gives back its slots"
        );
        // The same with the emitters given in another order.
        let mut again = Planner::new(budget);
        again.plan(
            &[tie_low, near, far, tie_high],
            &[camera],
            &clock,
            Vec3::ZERO,
        );
        assert!(again.slots_of(far.entity).is_none());

        // Pool-bound: three of 400 do not fit in 1000, so the farthest yields.
        let big = AshlarEffect {
            capacity: 400,
            ..AshlarEffect::DEFAULT
        };
        let mut pool_bound = Planner::new(budget);
        let a = input(&mut world, 1, 8.0, big);
        let b = input(&mut world, 2, 6.0, big);
        pool_bound.plan(&[a, b], &[camera], &clock, Vec3::ZERO);
        let c = input(&mut world, 3, 1.0, big);
        pool_bound.plan(&[a, b, c], &[camera], &clock, Vec3::ZERO);
        assert!(pool_bound.slots_of(c.entity).is_some());
        assert!(pool_bound.slots_of(b.entity).is_some());
        assert!(pool_bound.slots_of(a.entity).is_none());
    }

    #[test]
    fn on_a_distance_tie_the_higher_seed_yields_whatever_the_map_order() {
        let mut world = World::new();
        let camera = CameraInput {
            entity: world.spawn_empty().id(),
            position: Vec3::ZERO,
            frustum: None,
        };
        let big = AshlarEffect {
            capacity: 400,
            ..AshlarEffect::DEFAULT
        };
        let budget = AshlarParticleBudget {
            pool: 1_000,
            emitters: 3,
            spawns_per_step: 1_000,
            prewarm_steps_per_frame: 1_000,
        };
        let clock = AshlarClock::default();
        let low = input(&mut world, 1, 6.0, big);
        let high = input(&mut world, 2, -6.0, big);
        let near = input(&mut world, 3, 1.0, big);
        // Each planner's map has its own hasher, so its own order: enough of
        // them that a choice by map order would show.
        for _ in 0..64 {
            let mut planner = Planner::new(budget);
            planner.plan(&[low, high], &[camera], &clock, Vec3::ZERO);
            planner.plan(&[low, high, near], &[camera], &clock, Vec3::ZERO);
            assert!(planner.slots_of(near.entity).is_some());
            assert!(
                planner.slots_of(low.entity).is_some(),
                "the lower seed keeps its slots"
            );
            assert!(
                planner.slots_of(high.entity).is_none(),
                "the higher seed yields"
            );
        }
    }

    /// A camera at `eye` looking at `target`, 50° high and as wide.
    fn looking(world: &mut World, eye: Vec3, target: Vec3) -> CameraInput {
        let view = Transform::from_translation(eye)
            .looking_at(target, Vec3::Y)
            .to_matrix()
            .inverse();
        let clip =
            bevy::math::proj::perspective_infinite_reverse(50_f32.to_radians(), 1.0, 0.1) * view;
        let backward = (eye - target).normalize();
        CameraInput {
            entity: world.spawn_empty().id(),
            position: eye,
            frustum: Some(Frustum(
                bevy::shape::ViewFrustum::from_clip_from_world_custom_far(
                    &clip, &eye, &backward, 200.0,
                ),
            )),
        }
    }

    #[test]
    fn a_plume_leaning_in_a_gale_is_drawn_while_only_its_far_end_is_in_view() {
        let mut world = World::new();
        // The slice's chimney smoke: 5 to 8 s, 12 m round the stack.
        let smoke = AshlarEffect {
            lifetime: [5.0, 8.0],
            speed: [0.8, 1.2],
            prewarm: 0.0,
            ..presets_for_tests()
                .into_iter()
                .find(|(name, _)| *name == "smoke")
                .map(|(_, effect)| effect)
                .unwrap()
        };
        assert!((smoke.bounds - 12.0).abs() < 1e-6);
        let stack = input(&mut world, 1, 0.0, smoke);
        // A full storm's wind lays a puff about 34 m downwind and 9 m up by
        // the end of its life. The camera sees that end, and the stack is
        // more than `bounds` outside its view.
        let end = Vec3::new(34.0, 9.0, 0.0);
        let camera = looking(
            &mut world,
            Vec3::new(34.0, 4.0, 18.0),
            Vec3::new(34.0, 8.0, 0.0),
        );
        let frustum = camera.frustum.unwrap();
        let point = |at: Vec3, radius: f32| Sphere {
            center: at.into(),
            radius,
        };
        assert!(
            frustum.intersects_sphere(&point(end, 0.5), true),
            "the plume's end is in view"
        );
        assert!(
            !frustum.intersects_sphere(&point(Vec3::ZERO, smoke.bounds), true),
            "the stack's own sphere is not"
        );

        let gale = Vec3::new(6.0, 0.0, 0.0);
        let mut planner = Planner::new(AshlarParticleBudget::default());
        let clock = AshlarClock::default();
        let frame = planner.plan(&[stack], &[camera], &clock, gale);
        let [draw] = frame.draws.as_slice() else {
            panic!(
                "the plume's end is in view, so it is drawn: {:?}",
                frame.draws
            );
        };
        assert_eq!(
            draw.centre,
            Vec3::ZERO,
            "the ring's order still turns on the stack"
        );
        assert!(
            draw.middle.x > 15.0,
            "sorted down the plume, at {}",
            draw.middle
        );

        // The same wind the other way lays it out of view: still culled.
        let frame = planner.plan(&[stack], &[camera], &clock, -gale);
        assert!(
            frame.draws.is_empty(),
            "a plume blown away from the view is culled"
        );
    }

    #[test]
    fn an_invalid_effect_is_refused_with_its_reason() {
        assert_eq!(AshlarEffect::DEFAULT.validate(), Ok(()));
        let cases = [
            (
                AshlarEffect {
                    capacity: MAX_EMITTER_CAPACITY + 1,
                    ..AshlarEffect::DEFAULT
                },
                AshlarEffectError::RingTooLarge(MAX_EMITTER_CAPACITY + 1),
            ),
            (
                AshlarEffect {
                    lifetime: [0.0, 1.0],
                    ..AshlarEffect::DEFAULT
                },
                AshlarEffectError::BadLifetime([0.0, 1.0]),
            ),
            (
                AshlarEffect {
                    lifetime: [2.0, 1.0],
                    ..AshlarEffect::DEFAULT
                },
                AshlarEffectError::BadLifetime([2.0, 1.0]),
            ),
            (
                AshlarEffect {
                    rate: f32::NAN,
                    ..AshlarEffect::DEFAULT
                },
                AshlarEffectError::NotFinite("rate"),
            ),
            (
                AshlarEffect {
                    size: [-0.1, 0.1],
                    ..AshlarEffect::DEFAULT
                },
                AshlarEffectError::Negative("size"),
            ),
            (
                AshlarEffect {
                    rate: -1.0,
                    ..AshlarEffect::DEFAULT
                },
                AshlarEffectError::Negative("rate"),
            ),
            (
                AshlarEffect {
                    soft: -1.0,
                    ..AshlarEffect::DEFAULT
                },
                AshlarEffectError::Negative("soft"),
            ),
            (
                AshlarEffect {
                    bounds: -1.0,
                    ..AshlarEffect::DEFAULT
                },
                AshlarEffectError::Negative("bounds"),
            ),
            (
                AshlarEffect {
                    rate: 10_000.0,
                    ..AshlarEffect::DEFAULT
                },
                AshlarEffectError::RingTooLarge(
                    AshlarEffect {
                        rate: 10_000.0,
                        ..AshlarEffect::DEFAULT
                    }
                    .ring(),
                ),
            ),
        ];
        for (effect, wanted) in cases {
            assert_eq!(effect.validate(), Err(wanted.clone()));
            assert!(wanted.to_string().len() > 8, "{wanted:?} says why");
        }

        // The planner skips a refused emitter and keeps planning the rest.
        let mut world = World::new();
        let camera = CameraInput {
            entity: world.spawn_empty().id(),
            position: Vec3::ZERO,
            frustum: None,
        };
        let bad = input(
            &mut world,
            1,
            1.0,
            AshlarEffect {
                lifetime: [0.0, 0.0],
                ..AshlarEffect::DEFAULT
            },
        );
        let good = input(&mut world, 2, 1.0, AshlarEffect::DEFAULT);
        let mut planner = Planner::new(AshlarParticleBudget::FULL);
        planner.plan(&[bad, good], &[camera], &AshlarClock::default(), Vec3::ZERO);
        assert!(planner.slots_of(bad.entity).is_none());
        assert!(planner.slots_of(good.entity).is_some());
    }

    #[test]
    fn every_preset_validates() {
        for (name, effect) in presets_for_tests() {
            assert_eq!(effect.validate(), Ok(()), "{name}");
        }
    }
}
