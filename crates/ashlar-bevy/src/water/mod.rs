//! Water drawn by a material of its own.
//!
//! [`AshlarPlugin`](crate::baked::AshlarPlugin) draws a piece whose
//! definition has a [`WaterProfile`](ashlar::WaterProfile) through the
//! surface shader, as a rippled, tinted sheet. [`WaterPlugin`] gives every
//! such piece a [`WaterMaterial`] in its place: the bed seen through the
//! surface and bent by its ripples, colour that deepens with the path through
//! the water, detail and foam carried by a cooked flow field, and the sky
//! mirrored by Fresnel's share.
//!
//! ```no_run
//! use ashlar_bevy::{baked::AshlarPlugin, water::WaterPlugin};
//! use bevy::prelude::*;
//!
//! App::new()
//!     .add_plugins((DefaultPlugins, AshlarPlugin::default(), WaterPlugin))
//!     .run();
//! ```
//!
//! # What the camera gives it
//!
//! - [`ScreenSpaceTransmission`](bevy::pbr::ScreenSpaceTransmission): the
//!   copy of the frame the water reads the bed from. Without it the water is
//!   blended over the frame and nothing refracts.
//! - A depth prepass: how far under the surface the bed lies at each pixel.
//!   Without it the depth is the cooked vertex's, which is coarse.
//! - `Hdr`. A camera that tonemaps in the shader reads a frame that was
//!   tonemapped already, and the bed comes out too dark.
//!
//! # What it reads
//!
//! Each chunk of a streamed world that a river or a lake crosses has a
//! `.ashwater` file, named by its
//! [`ChunkManifest::water_asset`](ashlar::world::ChunkManifest::water_asset):
//! an [`ashlar::water::WaterField`]. The plugin loads it and binds it as a
//! texture. Water with no field, a prop's pond or a world cooked before the
//! field existed, runs the way its vertices lean
//! (`ashlar_terrain::flow_normal`) and gathers no foam at rocks.
//!
//! The detail, one tiling texture of ripples, foam and caustics, is worked
//! out when the first water is drawn ([`ashlar::water::detail_texels`]).
//! Nothing is read back: [`ashlar::WaterWaves::height`] and
//! [`WaterField::sample`](ashlar::water::WaterField::sample) answer the
//! swell and the current on the CPU, and [`water_surface_at`] how high the
//! surface stands, from the water pieces' own meshes.
//!
//! A cooked mesh in Bevy's own layout
//! ([`CookedVertex::Standard`](crate::CookedVertex::Standard)) is drawn too,
//! with one depth for the whole surface where the camera has no depth
//! prepass.

mod motion;
mod surface;

use std::collections::HashMap;

use ashlar::water::{EXTENSION, WaterField};
use bevy::asset::uuid::Uuid;
use bevy::{
    asset::{AssetId, AssetLoader, LoadContext, RenderAssetUsages, io::Reader},
    ecs::message::{MessageCursor, Messages},
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    mesh::MeshVertexBufferLayoutRef,
    pbr::{Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin},
    prelude::*,
    render::render_resource::{
        AsBindGroup, Extent3d, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
        TextureDimension, TextureFormat,
    },
    shader::{Shader, ShaderRef},
};

use crate::{
    anti_tiling::{AntiTilingMaterial, AshlarWetness, AshlarWind},
    baked::{AshlarBuilding, AshlarPiece, MaterialLibraryAsset, boxed, in_source},
    world::{AshlarWorld, AshlarWorldChunk, WorldManifestAsset},
};

pub use motion::{AshlarWaterMotion, MOTION_WESL, WaterMotionMaterial, WaterMotionUniform};
pub use surface::{WaterSurfaces, water_surface_at};

/// The shader's asset id.
const WATER_SHADER: Uuid = Uuid::from_u128(0x6f1d_0c52_9a47_4b3e_8d21_7e5a_c4b9_03f6);

fn shader_handle() -> Handle<Shader> {
    Handle::Uuid(WATER_SHADER, std::marker::PhantomData)
}

/// The shader's text, both stages in one module.
pub const WESL: &str = include_str!("water.wesl");

/// Gives every water piece a [`WaterMaterial`] and loads the water fields of
/// streamed worlds.
///
/// It is not part of [`AshlarPlugin`](crate::baked::AshlarPlugin): an app
/// that does not add it draws water through the surface shader, loads no
/// `.ashwater` file and runs none of this module's systems.
#[derive(Clone, Copy, Debug, Default)]
pub struct WaterPlugin;

impl Plugin for WaterPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            MaterialPlugin::<WaterMaterial>::default(),
            MaterialPlugin::<WaterMotionMaterial>::default(),
        ))
        .init_asset::<WaterFieldAsset>()
        .register_asset_loader(WaterFieldLoader)
        .init_resource::<WaterSettings>()
        .init_resource::<WaterRings>()
        .init_resource::<Dressed>()
        .init_resource::<WaterSurfaces>()
        .add_systems(
            Update,
            (
                dress_water,
                bind_water_fields,
                drive_water,
                motion::show_water_motion,
            )
                .chain()
                .after(crate::baked::spawn_buildings),
        )
        // After propagation, so a piece dressed this frame is placed where
        // it stands.
        .add_systems(
            PostUpdate,
            surface::track_water_surfaces.after(bevy::transform::TransformSystems::Propagate),
        );
    }

    fn finish(&self, app: &mut App) {
        let Some(mut shaders) = app.world_mut().get_resource_mut::<Assets<Shader>>() else {
            return;
        };
        let id = shader_handle().id();
        if !shaders.contains(id) {
            let _ = shaders.insert(id, Shader::from_wesl(WESL, "ashlar/water.wesl"));
        }
        let id = motion::shader_handle().id();
        if !shaders.contains(id) {
            let _ = shaders.insert(
                id,
                Shader::from_wesl(MOTION_WESL, "ashlar/water_motion.wesl"),
            );
        }
    }
}

/// What a game chooses for its water.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct WaterSettings {
    /// Texels along a side of the detail texture, a power of two. 256 is a
    /// ripple of a centimetre at arm's length; a handheld takes 128.
    pub detail_side: u32,
    /// How many times over the detail texture is filtered at a grazing
    /// angle, 1 to 16. Water is nearly always seen at one.
    pub anisotropy: u16,
    /// How many strides a mirrored ray is walked through the frame to find
    /// what it meets: the far bank, a reed, a hull. Zero, the default, walks
    /// none and mirrors the sky alone, dimmed toward the horizon where a
    /// bank would stand. Twelve reaches about forty metres. It reads the
    /// camera's depth prepass once a stride and needs
    /// [`ScreenSpaceTransmission`](bevy::pbr::ScreenSpaceTransmission) on
    /// the camera; without both it does nothing.
    pub scene_reflections: u8,
}

impl Default for WaterSettings {
    fn default() -> Self {
        Self {
            detail_side: 256,
            anisotropy: 8,
            scene_reflections: 0,
        }
    }
}

/// Rings on the water where things entered it, and the wakes of things that
/// move through it: a footfall, a stone thrown in, a wader, a drifting log.
/// A game calls [`Self::drop_in`] for a ring and [`Self::wake`] for a stride
/// of a wake; every water material draws the eight most recent of both, each
/// for under four seconds. Nothing is read back and the water does not know
/// what made them.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct WaterRings {
    rings: [Vec4; 8],
    next: usize,
}

impl WaterRings {
    /// Start a ring at world `[x, z]`. `seconds` is the shader's clock,
    /// `Time::elapsed_secs_wrapped`, and `strength` is 1 for a footfall.
    pub fn drop_in(&mut self, at: Vec2, seconds: f32, strength: f32) {
        self.rings[self.next] = Vec4::new(at.x, at.y, seconds, strength.max(0.0));
        self.next = (self.next + 1) % self.rings.len();
    }

    /// How long a stride of a wake is, seconds: how often a game calls
    /// [`Self::wake`] for a thing while it moves.
    pub const WAKE_STRIDE: f32 = 0.5;

    /// The fastest a wake's maker is taken to go, metres a second.
    pub const WAKE_TOP_SPEED: f32 = 4.0;

    /// Start a stride of a wake: something at world `[x, z]` that moves at
    /// `velocity`, metres a second. The water draws a bow wave spreading from
    /// each side of the line it travels over the next [`Self::WAKE_STRIDE`]
    /// seconds, so a game calls this once a stride for as long as the thing
    /// moves, and the strides join into a V behind it that bends where it
    /// turned. `strength` is 1 for a wader at a walk, 2 at most.
    ///
    /// Something that barely moves has no bow wave. Under 0.05 m/s this is
    /// [`Self::drop_in`].
    pub fn wake(&mut self, at: Vec2, velocity: Vec2, seconds: f32, strength: f32) {
        let speed = velocity.length();
        if speed < 0.05 {
            self.drop_in(at, seconds, strength);
            return;
        }
        self.rings[self.next] = Vec4::new(
            at.x,
            at.y,
            seconds,
            wake_code(velocity.to_angle(), speed, strength),
        );
        self.next = (self.next + 1) % self.rings.len();
    }

    /// The rings as the uniform holds them. A ring's fourth is its strength.
    /// A wake's is negative and holds its heading, speed and strength in one
    /// number, as `water.wesl`'s `water_ring_slope` reads them.
    #[must_use]
    pub const fn rings(&self) -> [Vec4; 8] {
        self.rings
    }

    /// Seconds a ring or a stride of a wake is drawn for, as `water.wesl`'s
    /// `water_ring_slope` has it.
    pub const SECONDS: f32 = 4.0;

    /// The rings that are drawn at `seconds` on the shader's clock, and
    /// nothing in the place of each one that is over. The clock wraps, so a
    /// ring left in its place would be drawn again an hour after it began.
    #[must_use]
    pub fn live(&self, seconds: f32) -> [Vec4; 8] {
        self.rings.map(|ring| {
            if (0.0..Self::SECONDS).contains(&(seconds - ring.z)) {
                ring
            } else {
                Vec4::ZERO
            }
        })
    }
}

/// A wake's heading, speed and strength as one negative number a 32-bit
/// float holds exactly: the heading in 1024 steps of a turn, the speed in 64
/// of [`WaterRings::WAKE_TOP_SPEED`], the strength in 64 of 2.
fn wake_code(heading: f32, speed: f32, strength: f32) -> f32 {
    let step = |share: f32, steps: f32| (share.clamp(0.0, 1.0) * steps).round();
    let turn = step(
        heading.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU,
        1024.0,
    ) % 1024.0;
    let pace = step(speed / WaterRings::WAKE_TOP_SPEED, 63.0).max(1.0);
    let force = step(strength / 2.0, 63.0);
    -(1.0 + turn + 1024.0 * (pace + 64.0 * force))
}

/// The water at world `[x, z]` from the fields that are loaded: which way
/// it runs, how white it is and how far its edge. `None` on dry ground and
/// where no loaded chunk has water. [`water_surface_at`] says how high it
/// stands.
#[must_use]
pub fn water_at(
    fields: &Assets<WaterFieldAsset>,
    at: [f64; 2],
) -> Option<ashlar::water::WaterFlow> {
    fields.iter().find_map(|(_, WaterFieldAsset(field))| {
        let inside = (0..2).all(|axis| {
            let cells = f64::from(if axis == 0 { field.cols } else { field.rows }) - 1.0;
            (field.origin[axis]..=field.origin[axis] + cells * field.cell).contains(&at[axis])
        });
        let flow = inside.then(|| field.sample(at))?;
        (flow.edge > 0.0).then_some(flow)
    })
}

/// On a piece [`WaterPlugin`] has given a [`WaterMaterial`].
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AshlarWater;

/// A chunk's water field, as loaded from `.ashwater`.
#[derive(Asset, TypePath, Clone, Debug)]
pub struct WaterFieldAsset(pub WaterField);

/// Loads a [`WaterFieldAsset`] with [`WaterField::decode`].
#[derive(Default, TypePath)]
pub struct WaterFieldLoader;

impl AssetLoader for WaterFieldLoader {
    type Asset = WaterFieldAsset;
    type Settings = ();
    type Error = BevyError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        (): &(),
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let path = load_context.path().to_string();
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let field = WaterField::decode(&bytes)
            .map_err(|error| boxed(anyhow::anyhow!("reading water field {path}: {error}")))?;
        Ok(WaterFieldAsset(field))
    }

    fn extensions(&self) -> &[&str] {
        &[EXTENSION]
    }
}

/// The uniform of a [`WaterMaterial`], `AshlarWater` in the shader.
#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub struct WaterUniform {
    /// `[absorption r, g, b per metre, scatter density per metre]`:
    /// [`WaterProfile::absorption`](ashlar::WaterProfile::absorption).
    pub absorb: Vec4,
    /// `[scatter r, g, b, foam strength]`:
    /// [`WaterProfile::scatter`](ashlar::WaterProfile::scatter).
    pub scatter: Vec4,
    /// `[drift x, drift z, ripple steepness, ripple speed]`. The drift is
    /// the unit way still water's ripples travel.
    pub shape: Vec4,
    /// `[refraction, body depth in metres, still roughness, scene reflection
    /// steps]`. The body depth is what a vertex's depth fraction is a
    /// fraction of, where the camera has no depth prepass. The steps are
    /// [`WaterSettings::scene_reflections`].
    pub optics: Vec4,
    /// `[wind x, wind z, wind strength in metres, rain]`, from
    /// [`AshlarWind`] and [`AshlarWetness`].
    pub wind: Vec4,
    /// `[field origin x, origin z, texels a metre, 1 when a field is bound]`.
    pub field: Vec4,
    /// `[field cols, rows, spare, spare]`.
    pub field_size: Vec4,
    /// [`WaterWaves::terms`](ashlar::WaterWaves::terms), each
    /// `[k_x, k_z, omega, amplitude]`.
    pub swell: [Vec4; 4],
    /// `[wind gain, the wind's sway in hertz, far roughness, broken
    /// fronts]`. The hertz is [`AshlarWind::sway_hertz`], which sets the pace
    /// of the gusts that cross the water as it does of those that bend the
    /// trees. The last two are [`Self::with_far_roughness`] and
    /// [`Self::with_broken_fronts`].
    pub swell_gain: Vec4,
    /// [`WaterRings`]: each `[x, z, the second it began, strength]`.
    pub rings: [Vec4; 8],
}

impl WaterUniform {
    /// The uniform of `profile` on a surface of `roughness`, with no field
    /// bound and no wind.
    #[must_use]
    pub fn of(profile: &ashlar::WaterProfile, roughness: f32) -> Self {
        let [ar, ag, ab] = profile.absorption();
        let [sr, sg, sb] = profile.scatter();
        let drift = Vec2::from_array(profile.flow_direction)
            .try_normalize()
            .unwrap_or(Vec2::X);
        Self {
            absorb: Vec4::new(ar, ag, ab, 0.8 / profile.clarity.max(0.05)),
            scatter: Vec4::new(sr, sg, sb, profile.foam_strength),
            shape: Vec4::new(drift.x, drift.y, profile.wave_amplitude, profile.wave_speed),
            optics: Vec4::new(
                // A profile that asks for none still refracts a little: a
                // surface that bends nothing reads as glass.
                profile.refraction.clamp(0.0, 1.0).max(0.35),
                profile.clarity * 1.35,
                roughness.clamp(0.045, 0.3),
                0.0,
            ),
            wind: Vec4::new(1.0, 0.0, 0.0, 0.0),
            field: Vec4::ZERO,
            field_size: Vec4::ONE,
            swell: profile.swell.terms().map(Vec4::from_array),
            swell_gain: Vec4::new(profile.swell.wind_gain, 0.0, 0.0, 1.0),
            rings: [Vec4::ZERO; 8],
        }
    }

    /// The most roughness the ripples a pixel cannot show bring to the
    /// surface, far off where a pixel spans many of them.
    ///
    /// At 0, which [`Self::of`] leaves, they add to the still roughness up to
    /// a roughness of 0.6, and a low sun's highlight on water a few hundred
    /// metres off spreads to a sheet. Above 0 they add as slopes add, the
    /// spreads squared, and bring at most `roughness`: about 0.3 keeps the
    /// sun on far water as a broad path of glitter.
    #[must_use]
    pub fn with_far_roughness(mut self, roughness: f32) -> Self {
        self.swell_gain.z = roughness.clamp(0.0, 1.0);
        self
    }

    /// How broken a gust's front is as it crosses the water, from 0 to 1.
    ///
    /// The plants' gust comes in straight fronts across the wind, ten and
    /// seventeen metres apart, and at 0 the water's ripples rise in those
    /// bands: steps down a river, and on the far sea a moire. At 1, which
    /// [`Self::of`] gives, the front wanders and the gust raises the ripples
    /// in drifting patches, faded to its average where a pixel spans a patch.
    #[must_use]
    pub fn with_broken_fronts(mut self, broken: f32) -> Self {
        self.swell_gain.w = broken.clamp(0.0, 1.0);
        self
    }
}

/// The material a water piece is drawn in under [`WaterPlugin`].
#[derive(Asset, AsBindGroup, TypePath, Clone, Debug)]
pub struct WaterMaterial {
    /// The profile's optics, the wind and where the field lies.
    #[uniform(0)]
    pub uniform: WaterUniform,
    /// The tiling detail: [`ashlar::water::detail_texels`].
    #[texture(1)]
    #[sampler(2)]
    pub detail: Handle<Image>,
    /// The chunk's [`WaterField`], or one dry texel.
    #[texture(3)]
    #[sampler(4)]
    pub field: Handle<Image>,
}

impl Material for WaterMaterial {
    fn vertex_shader() -> ShaderRef {
        shader_handle().into()
    }

    fn fragment_shader() -> ShaderRef {
        shader_handle().into()
    }

    /// Blended, for a camera with no copy of the frame. One that has the
    /// copy draws the water after the opaque scene and covers what it read.
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }

    fn reads_view_transmission_texture(&self) -> bool {
        true
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let compact = layout.0.contains(crate::ATTRIBUTE_ASHLAR_FRAME)
            && layout.0.contains(crate::ATTRIBUTE_ASHLAR_SURFACE);
        descriptor.vertex.buffers = if compact {
            descriptor
                .vertex
                .shader_defs
                .push("WATER_COMPACT_VERTEX".into());
            vec![layout.0.get_layout(&[
                Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
                Mesh::ATTRIBUTE_UV_0.at_shader_location(1),
                crate::ATTRIBUTE_ASHLAR_FRAME.at_shader_location(8),
                crate::ATTRIBUTE_ASHLAR_SURFACE.at_shader_location(9),
            ])?]
        } else {
            vec![layout.0.get_layout(&[
                Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
                Mesh::ATTRIBUTE_NORMAL.at_shader_location(1),
            ])?]
        };
        Ok(())
    }
}

/// The detail texture with its mips, and the one dry texel a material with
/// no field binds.
struct Textures {
    detail: Handle<Image>,
    dry: Handle<Image>,
}

/// Which water a material is for: a library's binding, on a chunk or on a
/// thing that is on none.
type DressedKey = (AssetId<MaterialLibraryAsset>, String, Option<Entity>);

/// One material this module made.
struct DressedWater {
    material: Handle<WaterMaterial>,
    /// What writes the water's motion vectors, with the same field.
    motion: Handle<WaterMotionMaterial>,
    /// The chunk's field, until it is bound.
    pending: Option<Handle<WaterFieldAsset>>,
    /// The chunk's field once bound, held so the asset stays loaded for
    /// [`water_at`] as long as the chunk's water is drawn.
    held: Option<Handle<WaterFieldAsset>>,
}

/// Every [`WaterMaterial`] in use, by what it is for.
#[derive(Resource, Default)]
struct Dressed {
    textures: Option<Textures>,
    waters: HashMap<DressedKey, DressedWater>,
}

/// The detail texture: the square and every mip under it, repeated.
fn detail_image(settings: WaterSettings) -> Image {
    let side = settings.detail_side.clamp(16, 1024).next_power_of_two();
    let mut level = ashlar::water::detail_texels(side);
    let mut image = Image::new(
        Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        level.iter().flatten().copied().collect(),
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    // The mips follow the square in the same buffer, largest first.
    let mut data = image.data.take().unwrap_or_default();
    let mut at = side;
    let mut mips = 1;
    while at > 1 {
        level = ashlar::water::halve_texels(&level, at);
        at /= 2;
        data.extend(level.iter().flatten());
        mips += 1;
    }
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = mips;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: settings.anisotropy.clamp(1, 16),
        ..default()
    });
    image
}

/// A field as a texture: its texels as they are, read between.
fn field_image(cols: u32, rows: u32, texels: &[[u8; 4]]) -> Image {
    let mut image = Image::new(
        Extent3d {
            width: cols,
            height: rows,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        texels.iter().flatten().copied().collect(),
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..default()
    });
    image
}

/// The libraries that changed on disk or that nothing holds any more, since
/// `cursor` last read `messages`.
fn stale_libraries(
    messages: &Messages<AssetEvent<MaterialLibraryAsset>>,
    cursor: &mut MessageCursor<AssetEvent<MaterialLibraryAsset>>,
) -> Vec<AssetId<MaterialLibraryAsset>> {
    cursor
        .read(messages)
        .filter_map(|event| match *event {
            AssetEvent::Modified { id }
            | AssetEvent::Unused { id }
            | AssetEvent::Removed { id } => Some(id),
            _ => None,
        })
        .collect()
}

/// Gives each new water piece its [`WaterMaterial`]: one for each binding of
/// a library on each chunk, so a chunk's pieces share its field.
///
/// A library that changed on disk lets go of its materials, so the pieces
/// `AshlarPlugin` spawns again for it are dressed by its new profiles.
#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system's parameters are its dependencies"
)]
fn dress_water(
    mut commands: Commands,
    server: Res<AssetServer>,
    settings: Res<WaterSettings>,
    libraries: Option<Res<Assets<MaterialLibraryAsset>>>,
    manifests: Option<Res<Assets<WorldManifestAsset>>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<WaterMaterial>>,
    mut motions: ResMut<Assets<WaterMotionMaterial>>,
    mut dressed: ResMut<Dressed>,
    // Read through a cursor of its own, since an app with no library asset
    // has no messages of it either.
    (library_events, mut cursor): (
        Option<Res<Messages<AssetEvent<MaterialLibraryAsset>>>>,
        Local<MessageCursor<AssetEvent<MaterialLibraryAsset>>>,
    ),
    pieces: Query<
        (
            Entity,
            &AshlarPiece,
            &Mesh3d,
            Option<&bevy::camera::visibility::VisibilityRange>,
        ),
        (Added<AshlarPiece>, With<MeshMaterial3d<AntiTilingMaterial>>),
    >,
    parents: Query<&ChildOf>,
    buildings: Query<&AshlarBuilding>,
    chunks: Query<&AshlarWorldChunk>,
    worlds: Query<&AshlarWorld>,
) {
    // An app with no library asset has no cooked piece to dress.
    let Some(libraries) = libraries else {
        return;
    };
    // A chunk that has gone takes its materials with it, and so does a
    // library that changed or that nothing holds.
    let stale =
        library_events.map_or_else(Vec::new, |messages| stale_libraries(&messages, &mut cursor));
    if !dressed.waters.is_empty() {
        dressed.waters.retain(|(library, _, chunk), _| {
            chunk.is_none_or(|chunk| chunks.contains(chunk)) && !stale.contains(library)
        });
    }
    for (piece, AshlarPiece { binding, .. }, mesh, range) in &pieces {
        let mut library = None;
        let mut chunk = None;
        let mut world = None;
        for ancestor in parents.iter_ancestors(piece) {
            if library.is_none()
                && let Ok(building) = buildings.get(ancestor)
            {
                library = Some(building.materials.id());
            }
            if chunk.is_none()
                && let Ok(found) = chunks.get(ancestor)
            {
                chunk = Some((ancestor, found.coords));
            }
            if let Ok(found) = worlds.get(ancestor) {
                world = Some(found);
                break;
            }
        }
        let Some(library) = library else {
            continue;
        };
        let Some(MaterialLibraryAsset(definitions)) = libraries.get(library) else {
            continue;
        };
        let Ok(definition) = crate::definition(definitions, binding) else {
            continue;
        };
        let Some(profile) = definition.water.as_ref() else {
            continue;
        };
        let textures = dressed.textures.get_or_insert_with(|| Textures {
            detail: images.add(detail_image(*settings)),
            dry: images.add(field_image(1, 1, &[[128, 128, 0, 255]])),
        });
        let (detail, dry) = (textures.detail.clone(), textures.dry.clone());
        let key = (
            library,
            binding.to_string(),
            chunk.map(|(entity, _)| entity),
        );
        let water = dressed.waters.entry(key).or_insert_with(|| {
            // The chunk's field, if its world names one.
            let pending = chunk.zip(world).and_then(|((_, coords), world)| {
                let WorldManifestAsset(manifest) = manifests.as_ref()?.get(&world.manifest)?;
                let entry = manifest.chunks.iter().find(|c| c.coords == coords)?;
                let path = entry.water_asset.as_ref()?;
                let source = server
                    .get_path(world.manifest.id())
                    .map(|path| path.source().clone_owned());
                Some(match &source {
                    Some(source) if !path.contains("://") => server.load(in_source(path, source)),
                    _ => server.load(path.clone()),
                })
            });
            DressedWater {
                material: materials.add(WaterMaterial {
                    uniform: WaterUniform::of(profile, definition.roughness),
                    detail,
                    field: dry.clone(),
                }),
                motion: motions.add(WaterMotionMaterial {
                    uniform: WaterMotionUniform::default(),
                    field: dry,
                }),
                pending,
                held: None,
            }
        });
        commands
            .entity(piece)
            .remove::<MeshMaterial3d<AntiTilingMaterial>>()
            .insert((MeshMaterial3d(water.material.clone()), AshlarWater));
        // The same mesh once more, for its motion vectors alone.
        let mut child = commands.spawn((
            Name::new("water motion"),
            AshlarWaterMotion,
            mesh.clone(),
            MeshMaterial3d(water.motion.clone()),
            bevy::light::NotShadowCaster,
            ChildOf(piece),
        ));
        if let Some(range) = range {
            child.insert(range.clone());
        }
    }
}

/// Binds each chunk's water field to its materials once the file has loaded.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "a field's origin and size narrow from f64 and u32 to the uniform's f32"
)]
fn bind_water_fields(
    fields: Res<Assets<WaterFieldAsset>>,
    server: Res<AssetServer>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<WaterMaterial>>,
    mut motions: ResMut<Assets<WaterMotionMaterial>>,
    mut dressed: ResMut<Dressed>,
    // A field is one texture however many materials read it.
    mut bound: Local<HashMap<AssetId<WaterFieldAsset>, Handle<Image>>>,
) {
    if dressed.waters.values().all(|water| water.pending.is_none()) {
        return;
    }
    bound.retain(|id, _| fields.contains(*id));
    for water in dressed.waters.values_mut() {
        let Some(handle) = water.pending.as_ref() else {
            continue;
        };
        if server.load_state(handle).is_failed() {
            water.pending = None;
            continue;
        }
        let Some(WaterFieldAsset(field)) = fields.get(handle) else {
            continue;
        };
        let image = bound
            .entry(handle.id())
            .or_insert_with(|| images.add(field_image(field.cols, field.rows, &field.texels)))
            .clone();
        let place = Vec4::new(
            field.origin[0] as f32,
            field.origin[1] as f32,
            (1.0 / field.cell) as f32,
            1.0,
        );
        let size = Vec4::new(field.cols as f32, field.rows as f32, 0.0, 0.0);
        if let Some(mut material) = materials.get_mut(&water.material) {
            material.field = image.clone();
            material.uniform.field = place;
            material.uniform.field_size = size;
        }
        if let Some(mut material) = motions.get_mut(&water.motion) {
            material.field = image;
            material.uniform.field = place;
            material.uniform.field_size = size;
        }
        water.held = water.pending.take();
    }
}

/// Carries the wind, the rain, the rings and the reflection setting into every
/// [`WaterMaterial`]. A material is
/// written only when its values differ, because a write uploads it again.
fn drive_water(
    settings: Res<WaterSettings>,
    rings: Res<WaterRings>,
    time: Option<Res<Time>>,
    wind: Option<Res<AshlarWind>>,
    wetness: Option<Res<AshlarWetness>>,
    mut materials: ResMut<Assets<WaterMaterial>>,
) {
    let wind = wind.map_or_else(AshlarWind::default, |wind| *wind);
    let direction = wind.direction.try_normalize().unwrap_or(Vec2::X);
    let strength = if wind.direction == Vec2::ZERO {
        0.0
    } else {
        wind.strength.max(0.0)
    };
    let rain = wetness.map_or(0.0, |wetness| wetness.rain_intensity.clamp(0.0, 1.0));
    let target = Vec4::new(direction.x, direction.y, strength, rain);
    let hertz = wind.sway_hertz.max(0.05);
    let steps = f32::from(settings.scene_reflections.min(24));
    // A ring that is over is not uploaded: on a clock that wraps it would
    // begin again. An app with no clock uploads them as they are.
    let rings = time.map_or(rings.rings, |time| rings.live(time.elapsed_secs_wrapped()));
    let stale: Vec<_> = materials
        .iter()
        .filter(|(_, material)| {
            material.uniform.wind != target
                || material.uniform.swell_gain.y.to_bits() != hertz.to_bits()
                || material.uniform.optics.w.to_bits() != steps.to_bits()
                || material.uniform.rings != rings
        })
        .map(|(id, _)| id)
        .collect();
    for id in stale {
        if let Some(mut material) = materials.get_mut(id) {
            material.uniform.wind = target;
            material.uniform.swell_gain.y = hertz;
            material.uniform.optics.w = steps;
            material.uniform.rings = rings;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_uniform_is_the_profile_s_optics() {
        let profile = ashlar::WaterProfile {
            deep_color: [0.01, 0.05, 0.04],
            clarity: 2.0,
            swell: ashlar::WaterWaves::pond([1.0, 0.35]),
            ..ashlar::WaterProfile::default()
        };
        let uniform = WaterUniform::of(&profile, 0.06);
        // Red goes first and green last, as the deep colour says.
        assert!(uniform.absorb.x > uniform.absorb.z && uniform.absorb.z > uniform.absorb.y);
        assert_eq!(
            uniform.swell.map(|term| term.to_array()),
            profile.swell.terms()
        );
        assert!((uniform.swell_gain.x - profile.swell.wind_gain).abs() < f32::EPSILON);
        assert!(uniform.field.w < 0.5, "no field until one is bound");
    }

    /// Far water's roughness: the shader's lines held as text, and the rule
    /// they say worked out here. With no far roughness a low sun's highlight
    /// spreads to the old ceiling; with one, the lost ripples bring at most
    /// that much, and add to the still roughness as spreads do.
    #[test]
    fn far_roughness_caps_what_the_lost_ripples_bring() {
        for line in [
            "let lost_alpha = far * far * min(lost, 1.0) * min(lost, 1.0);",
            "let spread = sqrt(sqrt(still * still * still * still + lost_alpha * lost_alpha)) + blown;",
            "clamp(water.optics.z + 0.55 * lost + blown, 0.045, 0.6),",
            "clamp(spread, 0.045, 1.0),",
        ] {
            assert!(WESL.contains(line), "the shader no longer has `{line}`");
        }
        let rough = |still: f32, lost: f32, far: f32| {
            if far > 0.0 {
                let lost_alpha = far * far * lost.min(1.0) * lost.min(1.0);
                (still.max(0.0).powi(4) + lost_alpha * lost_alpha)
                    .sqrt()
                    .sqrt()
                    .clamp(0.045, 1.0)
            } else {
                (still + 0.55 * lost).clamp(0.045, 0.6)
            }
        };
        // Two and a half times the ripples, all of them lost: the old rule's
        // ceiling, and the far roughness asked for.
        assert!((rough(0.07, 2.5, 0.0) - 0.6).abs() < 1e-6);
        assert!((rough(0.07, 2.5, 0.3) - 0.3).abs() < 1e-3);
        // Near, where nothing is lost, the still roughness alone.
        assert!((rough(0.07, 0.0, 0.3) - 0.07).abs() < 1e-6);
        let uniform = WaterUniform::of(&ashlar::WaterProfile::default(), 0.06);
        assert_eq!(uniform.swell_gain.z, 0.0, "the old rule unless asked");
        assert_eq!(uniform.swell_gain.w, 1.0, "fronts broken unless asked");
        let asked = uniform.with_far_roughness(0.3).with_broken_fronts(0.0);
        assert_eq!((asked.swell_gain.z, asked.swell_gain.w), (0.3, 0.0));
    }

    /// The shader's waves are `ashlar::WaterWaves`': the lines that sum them
    /// are held as text, and evaluated here they answer what the CPU does.
    #[test]
    fn the_shader_s_waves_are_the_cpu_s() {
        for line in [
            "return 1.0 + water.swell_gain.x * wind * wind;",
            "lift += term.w * sin(dot(term.xy, xz) - term.z * seconds);",
            "slope += term.xy * (term.w * cos(dot(term.xy, xz) - term.z * seconds));",
        ] {
            assert!(WESL.contains(line), "the shader no longer has `{line}`");
        }
        let waves = ashlar::WaterWaves::pond([1.0, 0.35]);
        let uniform = WaterUniform::of(
            &ashlar::WaterProfile {
                swell: waves,
                ..ashlar::WaterProfile::default()
            },
            0.06,
        );
        for step in 0..200_u16 {
            let k = f32::from(step);
            let xz = Vec2::new(k * 0.37 - 20.0, 31.0 - k * 0.53);
            let (seconds, wind) = (k * 0.21, 0.05 + k * 0.001);
            let raise = 1.0 + uniform.swell_gain.x * wind * wind;
            let lift: f32 = uniform
                .swell
                .iter()
                .map(|term| term.w * (term.truncate().truncate().dot(xz) - term.z * seconds).sin())
                .sum();
            let cpu = waves.height(xz.to_array(), seconds, wind);
            assert!((lift * raise - cpu).abs() < 1e-4, "{lift} against {cpu}");
        }
    }

    /// A ring a game drops reaches every water material's uniform, with the
    /// rain, and a second drop takes the next place.
    #[test]
    fn a_ring_dropped_in_reaches_the_uniform() {
        use bevy::ecs::system::RunSystemOnce;

        let mut world = World::new();
        let mut materials = Assets::<WaterMaterial>::default();
        let id = materials
            .add(WaterMaterial {
                uniform: WaterUniform::of(&ashlar::WaterProfile::default(), 0.06),
                detail: Handle::default(),
                field: Handle::default(),
            })
            .id();
        world.insert_resource(materials);
        world.insert_resource(WaterSettings::default());
        world.insert_resource(AshlarWetness {
            rain_intensity: 0.7,
            ..AshlarWetness::dry()
        });
        let mut rings = WaterRings::default();
        rings.drop_in(Vec2::new(3.0, -4.0), 12.5, 1.0);
        rings.drop_in(Vec2::new(5.0, 6.0), 13.0, 0.5);
        world.insert_resource(rings);
        world.run_system_once(drive_water).expect("the system runs");
        let uniform = world
            .resource::<Assets<WaterMaterial>>()
            .get(id)
            .map(|material| material.uniform)
            .expect("the material is there");
        assert_eq!(uniform.rings[0], Vec4::new(3.0, -4.0, 12.5, 1.0));
        assert_eq!(uniform.rings[1], Vec4::new(5.0, 6.0, 13.0, 0.5));
        assert_eq!(uniform.rings[2], Vec4::ZERO);
        assert!((uniform.wind.w - 0.7).abs() < 1e-6);
    }

    /// A ring is uploaded for the four seconds it is drawn and not after, so
    /// the wrapped clock coming round to its second does not draw it again.
    #[test]
    fn a_ring_that_is_over_is_not_uploaded() {
        let mut rings = WaterRings::default();
        rings.drop_in(Vec2::new(3.0, -4.0), 10.0, 1.0);
        rings.wake(Vec2::new(1.0, 2.0), Vec2::new(-0.6, 1.1), 12.0, 1.0);
        let at = |seconds: f32| rings.live(seconds);
        assert_eq!(at(10.0)[0], rings.rings()[0], "the frame it was dropped");
        assert_eq!(at(13.9)[0], rings.rings()[0]);
        assert_eq!(at(14.0)[0], Vec4::ZERO, "over");
        assert_eq!(at(13.9)[1], rings.rings()[1], "a wake's stride too");
        assert_eq!(at(16.0)[1], Vec4::ZERO);
        // An hour on the clock has wrapped and stands before the ring began.
        assert_eq!(at(9.0)[0], Vec4::ZERO);
        assert!(WESL.contains("if ring.w == 0.0 || age <= 0.0 || age >= 4.0 {"));
    }

    /// A wake's stride takes a place as a ring does, and its code reads back
    /// as the shader reads it: heading, speed and strength.
    #[test]
    fn a_wake_s_code_reads_back() {
        let mut rings = WaterRings::default();
        rings.wake(Vec2::new(1.0, 2.0), Vec2::new(-0.6, 1.1), 7.0, 1.0);
        rings.wake(Vec2::new(3.0, 4.0), Vec2::new(0.01, 0.0), 8.0, 0.5);
        let [wake, still, ..] = rings.rings();
        assert_eq!(wake.truncate(), Vec3::new(1.0, 2.0, 7.0));
        assert!(wake.w < 0.0, "a wake is negative");
        assert_eq!(
            still,
            Vec4::new(3.0, 4.0, 8.0, 0.5),
            "a thing at rest rings"
        );
        // `water_ring_slope`'s arithmetic.
        let code = -wake.w - 1.0;
        let turn = code - 1024.0 * (code / 1024.0).floor();
        let rest = (code / 1024.0).floor();
        let pace = (rest - 64.0 * (rest / 64.0).floor()) / 63.0 * WaterRings::WAKE_TOP_SPEED;
        let force = (rest / 64.0).floor() / 63.0 * 2.0;
        let heading = turn / 1024.0 * std::f32::consts::TAU;
        let velocity = Vec2::new(-0.6, 1.1);
        assert!(Vec2::from_angle(heading).dot(velocity.normalize()) > 0.9999);
        assert!((pace - velocity.length()).abs() < 0.04, "{pace}");
        assert!((force - 1.0).abs() < 0.02, "{force}");
        for line in [
            "let turn = code - 1024.0 * floor(code / 1024.0);",
            "let pace = (rest - 64.0 * floor(rest / 64.0)) / 63.0 * WAKE_TOP_SPEED;",
            "const WAKE_TOP_SPEED: f32 = 4.0;",
            "const WAKE_STRIDE: f32 = 0.5;",
        ] {
            assert!(WESL.contains(line), "the shader no longer has `{line}`");
        }
    }

    /// The gust that raises the water's ripples is the gust that bends the
    /// plants: the two shaders have the same function body, and the water is
    /// handed the wind's hertz to read it by.
    #[test]
    fn the_water_s_gust_is_the_plants_gust() {
        use bevy::ecs::system::RunSystemOnce;

        fn body<'a>(source: &'a str, name: &str) -> &'a str {
            let start = source
                .find(&format!("fn {name}("))
                .unwrap_or_else(|| panic!("no `{name}`"));
            let from = start + source[start..].find('{').expect("a body");
            let to = from + source[from..].find("\n}").expect("an end");
            &source[from..to]
        }
        let water = body(WESL, "water_gust");
        assert!(water.contains("along * 0.095"), "{water}");
        assert_eq!(water, body(crate::anti_tiling::WGSL, "ashlar_gust"));
        assert!(WESL.contains(
            "water_catspaw(xz, water.wind.xy, max(water.swell_gain.y, 0.05), globals.time, footprint)"
        ));
        // Broken or not, the front the water reads is the plants' gust.
        let catspaw = body(WESL, "water_catspaw");
        assert!(catspaw.contains("water_gust(place + wander * (18.0 * broken), dir, hz, seconds)"));

        let mut world = World::new();
        let mut materials = Assets::<WaterMaterial>::default();
        let id = materials
            .add(WaterMaterial {
                uniform: WaterUniform::of(&ashlar::WaterProfile::default(), 0.06),
                detail: Handle::default(),
                field: Handle::default(),
            })
            .id();
        world.insert_resource(materials);
        world.insert_resource(WaterSettings::default());
        world.insert_resource(WaterRings::default());
        world.insert_resource(AshlarWind {
            sway_hertz: 1.1,
            ..AshlarWind::default()
        });
        world.run_system_once(drive_water).expect("the system runs");
        let written = world
            .resource::<Assets<WaterMaterial>>()
            .get(id)
            .map(|material| material.uniform)
            .expect("the material is there");
        assert!((written.swell_gain.y - 1.1).abs() < f32::EPSILON);
    }

    /// The motion shader carries the water's pattern as the water shader
    /// draws it: the constants the two share are the same text in both.
    #[test]
    fn the_motion_shader_has_the_water_s_constants() {
        for line in [
            "const FLOW_PERIOD: f32 = 2.4;",
            "const FLOW_RANGE: f32 = 6.0;",
            "const FLOW_LEAN_SPEED: f32 = 8.0;",
            "const SHEET_PACE: f32 = 3.0;",
            "const PHASE_GRAIN: f32 = 0.09;",
            "const PHASE_SPREAD: f32 = 1.5;",
        ] {
            assert!(WESL.contains(line), "water.wesl no longer has `{line}`");
            assert!(
                MOTION_WESL.contains(line),
                "motion.wesl no longer has `{line}`"
            );
        }
    }

    #[test]
    fn the_detail_has_a_mip_for_every_halving() {
        let image = detail_image(WaterSettings {
            detail_side: 64,
            anisotropy: 4,
            scene_reflections: 0,
        });
        assert_eq!(image.texture_descriptor.mip_level_count, 7);
        let texels: usize = (0..7).map(|mip| (64_usize >> mip).pow(2)).sum();
        assert_eq!(image.data.as_ref().map(Vec::len), Some(texels * 4));
    }
}
