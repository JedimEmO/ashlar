//! Anti-tiling: a baked material that does not show its repeat.
//!
//! A baked texture set repeats every tile, two to four metres for most wall
//! graphs, and a long facade shows the same stain fifty times in a row. A
//! [`MaterialDefinition`](ashlar::MaterialDefinition) that sets
//! [`anti_tiling`](ashlar::MaterialDefinition::anti_tiling) is drawn instead as
//! an [`AntiTilingMaterial`]: Bevy's [`StandardMaterial`] with the base colour,
//! normal and ORM maps moved onto an extension whose fragment reads them
//! through a random lattice, and a slow world-space variation over the albedo.
//! A definition without it is a plain `StandardMaterial` exactly as before, so
//! nothing changes for a library that does not ask.
//!
//! # How it reads
//!
//! **Stochastic.** The surface, in texture repeats, is cut into a triangular
//! lattice of [`AntiTiling::cells_per_repeat`](ashlar::AntiTiling) cells a
//! repeat (Heitz and Neyret's layout). Each lattice vertex reads the maps at
//! an offset of its own, a hash of the vertex, and optionally turned by a
//! random quarter turn; a fragment blends the three reads of the triangle it
//! lies in by its barycentric weights, cubed so the blend zones stay narrow.
//! The colour is renormalised about the map's mean, its last mip, so the blend
//! keeps the contrast three averaged reads would lose (Quilez's
//! variance-preserving average). A turned read turns its normal back.
//!
//! **Macro variation.** Two octaves of value noise in world space, at
//! [`AntiTiling::macro_metres`](ashlar::AntiTiling) and a third of it,
//! multiply the albedo by up to `1 +- macro_strength`, and the roughness the
//! other way by half that, so a whole facade is not one flat tone. It is
//! anchored to the render world: a game that moves its origin moves the
//! pattern with it.
//!
//! **Height gradient.** Opt-in, off by default. A wall is darker, and a little
//! warmer, in the first metre or two above the ground (splash, dirt, damp) and
//! lighter toward its cornice, the cheapest cue that a facade was painted by
//! hand. The height is measured from the *building's* base, not the piece's
//! origin, because a piece sits at its element's placement, a storey up or at
//! the centre of a merged group: `tag_bases` writes the base's world height
//! into each piece's [`MeshTag`] (the bits of an `f32`, `0` meaning untagged,
//! which the shader reads as the piece's own origin). It is a few ALU in the
//! fragment and no read; the dials are
//! [`AntiTilingUniform::gradient`] and [`AntiTilingUniform::warm`], set by the
//! game from its look data.
//!
//! **Window lights.** A definition's
//! [`window_lights`](ashlar::MaterialDefinition::window_lights) multiplies the
//! emissive by a glazing's colour picked window by window: the UV cell a
//! fragment falls in is a window, and an integer hash of its row and its class
//! picks the glazing, the same hash
//! [`WindowLights::glazing`](ashlar::WindowLights::glazing) runs on the CPU.
//! Seen at an angle, the strip of each window that the pattern's
//! [`depth`](ashlar::WindowLights::depth),
//! [`fins`](ashlar::WindowLights::fins) and
//! [`blade`](ashlar::WindowLights::blade) would hide loses its light and its
//! reflection: the emissive map is read a second time where the line of sight
//! meets the glass. Six rows of the uniform, one more read of a map already
//! bound and a few integer operations, on these surfaces only.
//!
//! The macro variation and the repeat-breaking are the terrain's in the game
//! this was written for, ported onto a standard material.
//!
//! # What it costs, and what it keeps
//!
//! Nine texture reads a fragment where a standard material makes three, plus
//! one of the last mip, and the hashes. A definition that turns `stochastic`
//! off keeps three reads and pays for the macro variation alone. A game that
//! cannot afford the lattice or parallax anywhere, on a phone say, compiles
//! both out of every surface with [`SurfaceQuality`].
//!
//! A terrain reads every layer that has weight at a fragment, and marches
//! parallax on the heaviest alone. The relief fades out as the next layer
//! catches up, so no line shows where the heaviest changes hands.
//!
//! Everything else is the standard material's: constants, `uv_transform`, the
//! emissive map and its exposure, alpha, double-sidedness, fog, lights and
//! shadows received. The **prepass** makes the same reads of the base colour's
//! alpha, so a mask cuts out the same texels in the depth, normal and shadow
//! passes; the normal a prepass writes is the vertex normal, not the map's.
//! An opaque surface's depth and shadow passes have no fragment stage at all,
//! as a standard material's do not.
//! The material is always **forward**: its maps are not where Bevy's deferred
//! prepass would look for them, so a deferred camera draws it in its forward
//! pass beside the deferred geometry. The normal map is read as three
//! channels; one whose blue reads exactly zero is a two-channel map (BC5, which
//! is what the content step writes for a block-compressed bake), and its z is
//! rebuilt from the red and green as Bevy's own read does.
//!
//! # Lobes, and whose they are
//!
//! A definition's [`clearcoat`](ashlar::MaterialDefinition::clearcoat) and
//! [`anisotropy`](ashlar::MaterialDefinition::anisotropy) are written onto the
//! base as [`StandardMaterial::clearcoat`] and
//! [`StandardMaterial::anisotropy_strength`], so Bevy lights them: every
//! light, its shadow and the environment map, and no texture bound for either.
//! [`stained_glass`](ashlar::MaterialDefinition::stained_glass) is Bevy's
//! [`specular_transmission`](StandardMaterial::specular_transmission), which
//! shows what is behind the pane refracted and tinted, with the pane's haze as
//! [`diffuse_transmission`](StandardMaterial::diffuse_transmission); a leaf's
//! `diffuse_transmission` is the same field. A piece whose material transmits
//! diffusely is given a
//! [`TransmittedShadowReceiver`](bevy::light::TransmittedShadowReceiver), so
//! the light that comes through it is shadowed like the light that falls on
//! it.
//!
//! A stained pane is drawn in Bevy's transmissive pass, which copies the
//! frame once when a pane is in view and reads it through the camera's
//! [`ScreenSpaceTransmission`](bevy::pbr::ScreenSpaceTransmission); the
//! material is opaque to Bevy and blends nothing. Give the camera
//! [`Hdr`](bevy::camera::Hdr): on a camera that tonemaps in the mesh shader
//! Bevy 0.19 undoes the tonemapping of what it reads through the pane by a
//! ratio that is zero over zero for a black texel, and a pane before black is
//! drawn black, as specks wherever the frame behind it holds a zero. The
//! plugin says so once in the log when it sees a pane and such a camera.
//!
//! # Water's normal
//!
//! A water surface whose normal is within 45 degrees of straight up is lit as
//! level, and the lean of its normal is read as the way it runs, 8 m/s for a
//! lean of one in one. `ashlar-terrain` cooks every river and lake so
//! (`flow_normal`), which is why the surface shader reads it whether or not
//! the `water` feature's `WaterPlugin` draws the water. A game's own water
//! mesh should have its level faces point straight up, or they run.
//!
//! # Glazing
//!
//! A window pane in a building with rooms should show the room. Stained
//! glass cannot be that pane: it reads a copy of the frame, which costs a
//! full-frame copy whenever a window is in view, and it needs `Hdr`, which the
//! cheap pane does not. So a definition's
//! [`glazing`](ashlar::MaterialDefinition::glazing) is drawn the cheap way:
//! blended, with premultiplied alpha, over whatever was drawn behind it.
//!
//! The pane's own lit colour covers
//! [`opacity`](ashlar::GlazingProfile::opacity) of the view, a little more
//! where a smudge darkens its map. Its reflection is Bevy's specular lobe and
//! environment light, which the premultiplied colour does not scale, so the
//! sky's reflection stays whole however clear the pane is. It is a one-sided
//! dielectric with Bevy's reflectance set from the profile's F0, and the
//! plugin spawns it without a shadow, so the sun reaches the floor behind it.
//! Bevy draws nothing blended in its prepasses.
//!
//! Past [`glow_from`](ashlar::GlazingProfile::glow_from) the pane adds its
//! [`glow`](ashlar::GlazingProfile::glow), faded in over 20 m: what a lit
//! room gives off seen from far away. The interior-mapped pane a building
//! swaps in at its next level gives off about as much, so the handover
//! changes the picture and not the brightness. Fog is mixed into a blended
//! pane's colour by its own share of the pixel only, since what shows through
//! it was fogged when it was drawn.
//!
//! Panes are sorted back to front by their piece's origin, and the panes of
//! one wall share it. Seen through each other in the wrong order, two layers
//! of opacity `a` and `b` are off by about `a b`: under two percent at the
//! opacities the library ships. Nothing here refracts or blurs, and coloured
//! shadows through glass are not drawn.
//!
//! # Lobes Bevy does not have
//!
//! Two things Bevy does not have are drawn by the shader after Bevy's
//! lighting, and each is one approximation that returns no more light than it
//! takes.
//!
//! [`sheen`](ashlar::MaterialDefinition::sheen) is the Charlie cloth lobe,
//! for directional, point and spot lights under their own shadows and for the
//! environment. Everything under the sheen is dimmed by the sheen's albedo,
//! whichever light put it there and what the surface emits as well; a rect
//! light is the one light that is dimmed and given no sheen back.
//!
//! [`subsurface`](ashlar::MaterialDefinition::subsurface) is a *wrap scatter*:
//! part of the diffuse light of each directional light moved from the lit
//! side past the terminator. It is not transport through the material, a
//! point or spot light is not scattered, and its `power` is not read. A
//! definition that also sets
//! [`diffuse_transmission`](ashlar::MaterialDefinition::diffuse_transmission),
//! a leaf, takes no wrap at all: the light a sheet scatters comes out of its
//! other face, which is Bevy's diffuse transmission, and a wrap on top of it
//! dimmed a sunlit leaf twice.
//!
//! # Two materials, and the browser floor
//!
//! A browser's WebGPU device lets a fragment stage sample a fixed number of
//! textures, and the count runs over every bind group of a pipeline, not over
//! one. The view takes three, five with an environment map, and one more for
//! each of screen-space occlusion, a prepass and tonemapping in the mesh
//! shader; `StandardMaterial` declares six whether an extended material binds
//! them or not. The slice's camera comes to eight, so a surface there samples
//! eighteen of the 24 [`BROWSER_LIMITS`](crate::browser::BROWSER_LIMITS)
//! allows, and the phone camera sixteen of WebGPU's guaranteed sixteen. That
//! leaves an extension four.
//!
//! So there are two, and each binds four. [`AntiTilingExtension`] binds the
//! four 2D maps of a wall, floor or prop. [`TerrainSplatExtension`] binds the
//! four 2D arrays of a [`TerrainSplat`](ashlar::TerrainSplat), a layer of each
//! array for each of its four layers, and no 2D map. One shader draws both,
//! compiled with `ASHLAR_TERRAIN_SPLAT` for the second, and the def is set by
//! the material's type, so the bindings the shader declares are the ones the
//! type's layout has. `tests/webgpu_limits.rs` holds the sum.
//!
//! A terrain is still *made* as an [`AntiTilingMaterial`], by the same calls
//! as every other surface: [`assign_splat_layer_images`] and
//! [`configure_terrain_splat_files`] put its arrays on the extension's
//! `splat_*` fields, which that material does not bind. The plugin draws such
//! a material as its [`TerrainSplatMaterial`] twin: a piece that is given one
//! has its [`MeshMaterial3d`] swapped for the twin's before the frame it is
//! first drawn in, and keeps the handle it was given in a
//! [`TerrainSplatSource`]. The twin follows its source, so a game that edits
//! the [`AntiTilingMaterial`] asset (its shade, its emissive) edits what is
//! drawn. A system that looks for terrain pieces by component looks for
//! `MeshMaterial3d<TerrainSplatMaterial>`.
//!
//! # Where it lives in a game
//!
//! The material is not in `Assets<StandardMaterial>`. A piece that wears one
//! carries a [`MeshMaterial3d`] of [`AntiTilingMaterial`], and its standard
//! half is [`ExtendedMaterial::base`]: a system that dims emissive materials
//! at dawn, say, queries `Assets<AntiTilingMaterial>` beside
//! `Assets<StandardMaterial>` and edits `base`. [`MaterialHandle`](crate::MaterialHandle)
//! is the handle the building and prop paths hand back for either.

use std::time::Duration;

// Bevy 0.20's prelude brings in a `ContextExt` with a `with_context` of its own.
// Importing anyhow's trait under that name shadows it, so `with_context` is anyhow's.
use anyhow::{Context as ContextExt, Result};
use bevy::{
    asset::{RenderAssetUsages, uuid::Uuid},
    camera::primitives::Aabb,
    image::{
        ImageAddressMode, ImageFilterMode, ImageLoaderSettings, ImageSampler,
        ImageSamplerDescriptor,
    },
    mesh::{Mesh3d, MeshTag},
    pbr::{ExtendedMaterial, MaterialExtension},
    platform::collections::HashMap,
    prelude::*,
    render::{
        render_asset::RenderAssets,
        render_resource::{
            AsBindGroup, AsBindGroupShaderType, AstcBlock, Extent3d, ShaderType, TextureDataOrder,
            TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
        },
        texture::GpuImage,
    },
    shader::{Shader, ShaderRef},
};

/// The id the anti-tiling shader is registered under: a random constant, like
/// the impostor's, so it collides with nothing else.
const ANTI_TILING_SHADER: Uuid = Uuid::from_u128(0x3b8e_f2a4_71c9_4d05_9e6b_c1a2_5f70_d4e3);

/// A weak handle to the shader. The plugin's insert owns the asset.
fn shader_handle() -> Handle<Shader> {
    Handle::Uuid(ANTI_TILING_SHADER, std::marker::PhantomData)
}

/// The shader's text, both passes in one module.
pub const WGSL: &str = include_str!("anti_tiling.wesl");

/// How much of the macro variation's albedo strength goes to roughness, the
/// other way: a patch darker by a tenth is rougher by a twentieth, which reads
/// as grime rather than as a second pattern.
const ROUGHNESS_SHARE: f32 = 0.5;

/// The bit of [`AntiTilingUniform::flags`]`.x` that says the surface is a thin
/// leaf: a sheet that passes diffuse light through, shaded matte, with its
/// roughness lifted and its reflectance pulled down.
///
/// A flag of its own, set from a definition's
/// [`diffuse_transmission`](ashlar::MaterialDefinition::diffuse_transmission)
/// and nothing else. It used to be read off the puddle response, which is
/// zero for every double-sided, masked or interior-mapped material, and so
/// made a matte leaf of every window, banner and fence.
pub const SURFACE_FLAG_THIN_LEAF: u32 = 1;

/// How far behind a leaf Bevy takes the light that comes through it to
/// arrive, in metres: the [`StandardMaterial::thickness`] of a definition with
/// [`diffuse_transmission`](ashlar::MaterialDefinition::diffuse_transmission).
///
/// Not the leaf's own thickness. It is where the shadow on the transmitted
/// light is looked up, and a leaf card stands for a spray of leaves a hand
/// deep, so the light is taken from just behind the spray.
pub const LEAF_REACH_METRES: f32 = 0.08;

/// The thickness Bevy refracts a stained-glass pane through, in metres: four
/// millimetres, in the three to six a leaded pane is cut from.
///
/// It bends the view through the pane by a pixel or two and no more. How
/// dark the glass is comes from
/// [`StainedGlassProfile::thickness`](ashlar::StainedGlassProfile::thickness),
/// which is an optical depth and not a length.
pub const STAINED_GLASS_METRES: f32 = 0.004;

/// The fit the shader's `ashlar_sheen_albedo_bound` evaluates:
/// `exp(a + b / r - v * (c + d / r))` for a sheen roughness `r` and the cosine
/// `v` between the normal and the view.
///
/// It is nowhere under the directional albedo of the sheen lobe for a
/// roughness from [`SHEEN_MIN_ROUGHNESS`] to one, which is what lets the
/// shader dim the surface under the sheen by it and stay within the light
/// that arrived. A unit test integrates the lobe and holds the fit to that.
pub const SHEEN_ALBEDO_FIT: [f32; 4] = [-0.647, 0.307, 0.065, 1.366];

/// The finest sheen the shader draws. A profile under it is drawn at it: the
/// lobe narrows to a rim a pixel wide below this, and the albedo fit was not
/// made there.
pub const SHEEN_MIN_ROUGHNESS: f32 = 0.2;

/// The uniform block the shader reads, as rows of `vec4`.
#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub struct AntiTilingUniform {
    /// One where reads go through the lattice, one where they may turn, the
    /// lattice cells a repeat, and one where the normal map's green is in the
    /// bake's convention and is flipped to OpenGL's.
    pub lattice: Vec4,
    /// The macro variation's wavelength in metres, its albedo strength, its
    /// roughness strength, and the close-up parallax occlusion relief depth in
    /// metres (`0.0` when no height map is bound).
    pub variation: Vec4,
    /// One for each of the base colour, normal and ORM maps that is bound, and
    /// one where the occlusion is the ORM map's red.
    pub maps: Vec4,
    /// A colour for the shade in `xyz`: a linear multiplier on the indirect
    /// diffuse, one (the default) leaving it alone. A game that tints its
    /// shade writes it from the material's owner each time the tint moves;
    /// the shader multiplies the occlusion by it, one multiply, no read.
    pub shade: Vec4,
    /// The vertical gradient, painted from a building's base (see
    /// [`BUILDING_BASE`](crate::anti_tiling) and the module documentation):
    /// `x` the metres of ground grime at the foot, `y` how much darker the
    /// foot is than the wall (0 to 1), `z` the metres above the grime over
    /// which the wall lifts toward the cornice, `w` how much lighter the
    /// cornice is (0 to 1). Zero in `y` and `w` (the default) draws no gradient.
    pub gradient: Vec4,
    /// The colour lean of the grime in `xyz`, a multiplier on the albedo at
    /// the foot (a warm brown is above one in red, under one in blue); one
    /// leans nothing. `w` is unused.
    pub warm: Vec4,
    /// Vertex wind flow for organic foliage and swayable props (`xy` unit wind
    /// direction, `z` amplitude in metres, `w` sway frequency in Hz). Vertices
    /// whose 6-bit baked wind weight is zero are untouched.
    pub wind: Vec4,
    /// Geometry-aware [`SmartProfile`](ashlar::SmartProfile) dials:
    /// `[edge_wear, cavity_grime, moss, rising_damp]`.
    pub smart: Vec4,
    /// Extra [`SmartProfile`](ashlar::SmartProfile), foliage and water dials:
    /// `[tint_variation, micro_detail, foliage_translucency, water_wave_speed]`.
    pub smart_extra: Vec4,
    /// Virtual room cell for [`InteriorMapping`](ashlar::InteriorMapping):
    /// `[width, height, depth, night_lit_fraction]`. `depth <= 0` disables it.
    pub interior_room: Vec4,
    /// Emitted luminaire RGB and glass reflectance for
    /// [`InteriorMapping`](ashlar::InteriorMapping):
    /// `[emissive_r, emissive_g, emissive_b, glass_reflectance]`.
    pub interior_emission: Vec4,
    /// Physical water Beer-Lambert optics for [`WaterProfile`](ashlar::WaterProfile):
    /// `[deep_r, deep_g, deep_b, clarity_metres]`. `clarity <= 0` disables it.
    pub water_optics: Vec4,
    /// Physical water flow, wave steepness and foam strength:
    /// `[flow_x, flow_z, wave_amplitude, foam_strength]`.
    pub water_waves: Vec4,
    /// The water's travelling waves, [`WaterWaves::terms`](ashlar::WaterWaves::terms):
    /// each `[k_x, k_z, omega, amplitude]`. All zero for still water.
    pub water_swell: [Vec4; 4],
    /// `x`: how much the square of the wind's strength raises the waves,
    /// [`WaterWaves::wind_gain`](ashlar::WaterWaves). The rest is spare.
    pub water_swell_gain: Vec4,
    /// Four-layer height-modulated terrain splat control:
    /// `[enabled, height_sharpness, triplanar_rock, lattice_cells]`.
    pub splat_control: Vec4,
    /// Per-layer linear RGB base-colour tint (`xyz`) and perceptual roughness (`w`).
    pub splat_tint: [Vec4; 4],
    /// Per-layer UV scale and offset: `[1 / tile_u, 1 / tile_v, offset_u, offset_v]`.
    pub splat_uv: [Vec4; 4],
    /// Per-layer packed flags (`x`: `has_base | (has_normal << 1) | (has_orm << 2) |
    /// (has_height << 3) | (flip_normal_y << 4) | (square_turns << 5)`), metallic (`y`),
    /// close-up parallax depth in metres (`z`), and micro-detail grain strength (`w`).
    pub splat_props: [Vec4; 4],
    /// The wrap scatter of a [`SubsurfaceProfile`](ashlar::SubsurfaceProfile):
    /// the tint of the light it moves past the terminator in `xyz` (the
    /// shader scales a tint with a channel above one down to one), and how far
    /// it wraps in `w`, the profile's `distortion`.
    pub subsurface: Vec4,
    /// Micro-surface shader polish:
    /// `[unused, horizon_occlusion, puddle_response, wrap_scatter_strength]`.
    pub surface_polish: Vec4,
    /// Per-layer wrap scatter strengths for 4-layer [`TerrainSplat`](ashlar::TerrainSplat).
    pub splat_sss: Vec4,
    /// Dynamic weather wetness, rainfall, standing puddles and ripple speed:
    /// `[wetness, rain_intensity, puddle_coverage, ripple_speed]`.
    pub weather_wetness: Vec4,
    /// Cloth sheen tint (`xyz`, held to one in the shader) and roughness
    /// (`w`, drawn no finer than [`SHEEN_MIN_ROUGHNESS`]).
    pub lobe_sheen: Vec4,
    /// Stained glass: `x` is one where the surface is a pane, which is what
    /// cuts the base's transmission to the glass between the lead cames, and
    /// `y` is the pane's optical thickness
    /// ([`StainedGlassProfile::thickness`](ashlar::StainedGlassProfile::thickness)).
    /// `z` is the share of an [`InteriorMapping`](ashlar::InteriorMapping)'s
    /// virtual rooms with blinds, which belong to the glass too. `w` is
    /// unused; the transmission and the refractive index are on the base
    /// material.
    pub lobe_glass: Vec4,
    /// Switches, where the rows above are dials: `x` is a set of bits held as
    /// a whole number ([`SURFACE_FLAG_THIN_LEAF`]). `y` and `z` are unused:
    /// the shader asks the base colour and height maps for their level counts
    /// with `textureNumLevels`. `w` is one where the bound normal map is ASTC, which a content step
    /// writes with x in red, green and blue and y in alpha; it too is written
    /// from the bound image, so the shader reads y from alpha only for a map
    /// that stores it there.
    pub flags: Vec4,
    /// A [`WindowLights`](ashlar::WindowLights) pattern: `x` and `y` the
    /// windows a texture repeat holds across and up (zero for none), `z` the
    /// classes a row's windows are dealt into, `w` the hash's seed. Each a
    /// whole number a float holds exactly.
    pub window_grid: Vec4,
    /// The pattern's thresholds
    /// ([`WindowLights::thresholds`](ashlar::WindowLights::thresholds)), whole
    /// numbers up to `2^24`, which a float holds exactly.
    pub window_cuts: Vec4,
    /// Each glazing's colour in `xyz`, multiplied into the emissive of a
    /// window that wears it. `w`, in order: the pattern's
    /// [`depth`](ashlar::WindowLights::depth), its two
    /// [`fins`](ashlar::WindowLights::fins) measures and its
    /// [`blade`](ashlar::WindowLights::blade), in metres.
    pub window_glazing: [Vec4; 4],
    /// A see-through pane ([`GlazingProfile`](ashlar::GlazingProfile)): the
    /// tint it passes in `xyz` and the share of the view its own colour
    /// covers in `w`. Zero in `w` is no glazing, and the shader takes the
    /// branch only above it.
    pub glazing: Vec4,
    /// The pane's glow from afar: linear radiance in `xyz`, and in `w` the
    /// metres from the camera where it starts to fade in, over 20 m.
    pub glazing_glow: Vec4,
    /// [`AshlarInteriorLight`] as the shader reads it: the bounce in `xyz`,
    /// linear RGB in cd/m², and `window_glow` in `w`. The default,
    /// `(0, 0, 0, 1)`, adds no bounce and leaves every glow as authored.
    /// [`AntiTilingPlugin`] writes it from the resource; what a game stores
    /// here by hand is overwritten when the resource changes.
    pub interior_light: Vec4,
    /// `mapped_room_light` of [`AshlarInteriorLight`] in `x`; `yzw` unused.
    /// The default, one, lights an interior-mapped pane's virtual room as
    /// authored.
    pub interior_windows: Vec4,
}

impl Default for AntiTilingUniform {
    fn default() -> Self {
        Self {
            lattice: Vec4::ZERO,
            variation: Vec4::ZERO,
            maps: Vec4::ZERO,
            shade: Vec4::ONE,
            gradient: Vec4::new(1.5, 0.0, 6.0, 0.0),
            warm: Vec4::ONE,
            wind: Vec4::new(0.943_858_3, 0.330_350_4, 0.0, 0.85),
            smart: Vec4::ZERO,
            smart_extra: Vec4::ZERO,
            interior_room: Vec4::ZERO,
            interior_emission: Vec4::ZERO,
            water_optics: Vec4::ZERO,
            water_waves: Vec4::ZERO,
            water_swell: [Vec4::ZERO; 4],
            water_swell_gain: Vec4::ZERO,
            splat_control: Vec4::ZERO,
            splat_tint: [Vec4::ONE; 4],
            splat_uv: [Vec4::new(1.0, 1.0, 0.0, 0.0); 4],
            splat_props: [Vec4::ZERO; 4],
            subsurface: Vec4::ZERO,
            surface_polish: Vec4::new(0.0, 0.0, 1.0, 0.0),
            splat_sss: Vec4::ZERO,
            weather_wetness: Vec4::new(0.0, 0.0, 0.0, 1.0),
            lobe_sheen: Vec4::new(0.0, 0.0, 0.0, 0.45),
            lobe_glass: Vec4::new(0.0, 0.65, 0.0, 0.0),
            flags: Vec4::ZERO,
            window_grid: Vec4::ZERO,
            window_cuts: Vec4::ZERO,
            window_glazing: [Vec4::ZERO; 4],
            glazing: Vec4::ZERO,
            glazing_glow: Vec4::ZERO,
            interior_light: Vec4::new(0.0, 0.0, 0.0, 1.0),
            interior_windows: Vec4::new(1.0, 0.0, 0.0, 0.0),
        }
    }
}

/// Async load state of one texture slot inside a [`PendingSplatLayer`].
#[derive(Clone, Debug)]
pub enum PendingSplatSlot {
    /// Slot names no file (`Surface::Plain` or omitted map).
    Absent,
    /// Waiting on `AssetServer` to finish loading `Handle<Image>`.
    Loading(Handle<Image>),
    /// Captured main-world `Image` copy ready for 4-layer `D2Array` stacking.
    Ready(Box<Image>),
}

/// Source texture slots for one terrain splat layer on the `Surface::Files` path.
#[derive(Clone, Debug)]
pub struct PendingSplatLayer {
    /// sRGB base-colour slot.
    pub base_color: PendingSplatSlot,
    /// Linear tangent-space normal slot.
    pub normal: PendingSplatSlot,
    /// Linear packed ORM slot.
    pub orm: PendingSplatSlot,
    /// Linear 16-bit height slot.
    pub height: PendingSplatSlot,
}

/// Four terrain splat layers awaiting assembly into `2d_array` GPU textures.
#[derive(Clone, Debug)]
pub struct PendingSplatLayers {
    /// Layers in `[turf, rock, scree, road]` order.
    pub layers: [PendingSplatLayer; 4],
}

/// Borrowed per-layer [`Image`] slices for synchronous 4-layer `2d_array` assembly.
#[derive(Clone, Copy, Debug, Default)]
pub struct SplatLayerImages<'a> {
    /// Optional sRGB base-colour map.
    pub base_color: Option<&'a Image>,
    /// Optional linear normal map.
    pub normal: Option<&'a Image>,
    /// Optional linear packed ORM map.
    pub orm: Option<&'a Image>,
    /// Optional linear height map.
    pub height: Option<&'a Image>,
}

/// The anti-tiling half of an [`AntiTilingMaterial`]: the four maps the
/// fragment reads through the lattice, and how.
///
/// Four textures and no more; see the module documentation for the budget
/// that number comes from. The `splat_*` fields are not bound here. They are
/// where a terrain's arrays are kept until the plugin draws the material as a
/// [`TerrainSplatMaterial`], which is the type that binds them.
#[derive(Asset, AsBindGroup, Clone, Debug, TypePath)]
#[uniform(100, AntiTilingUniform)]
pub struct AntiTilingExtension {
    /// The settings; see [`AntiTilingUniform`]. The shader reads them with the
    /// bound normal map's layout filled in; see [`AntiTilingUniform::flags`].
    pub uniform: AntiTilingUniform,
    /// The sRGB base colour map, with its own sampler.
    #[texture(101)]
    #[sampler(102)]
    pub base_color: Option<Handle<Image>>,
    /// The linear tangent-space normal map.
    #[texture(103)]
    #[sampler(104)]
    pub normal: Option<Handle<Image>>,
    /// The linear occlusion, roughness and metallic map.
    #[texture(105)]
    #[sampler(106)]
    pub orm: Option<Handle<Image>>,
    /// The linear 16-bit height map (`0` = recessed joint, `1` = proud face)
    /// read by close-up parallax occlusion mapping when
    /// [`MaterialDefinition::parallax_depth`](ashlar::MaterialDefinition::parallax_depth)
    /// is positive.
    #[texture(107)]
    #[sampler(108)]
    pub height: Option<Handle<Image>>,
    /// Four-layer sRGB base-colour `2d_array` for [`TerrainSplat`](ashlar::TerrainSplat).
    /// Kept, not bound: [`TerrainSplatExtension::base_color`] is its binding.
    pub splat_base_color: Option<Handle<Image>>,
    /// Four-layer linear normal `2d_array` for [`TerrainSplat`](ashlar::TerrainSplat).
    /// Kept, not bound: [`TerrainSplatExtension::normal`] is its binding.
    pub splat_normal: Option<Handle<Image>>,
    /// Four-layer linear packed ORM `2d_array` for [`TerrainSplat`](ashlar::TerrainSplat).
    /// Kept, not bound: [`TerrainSplatExtension::orm`] is its binding.
    pub splat_orm: Option<Handle<Image>>,
    /// Four-layer linear height `2d_array` for [`TerrainSplat`](ashlar::TerrainSplat).
    /// Kept, not bound: [`TerrainSplatExtension::height`] is its binding.
    pub splat_height: Option<Handle<Image>>,
    /// Source file handles awaiting `D2Array` stacking on the `Surface::Files` path.
    pub pending_splat: Option<PendingSplatLayers>,
}

/// A standard material whose maps are read without showing their repeat. See
/// the [module documentation](self).
pub type AntiTilingMaterial = ExtendedMaterial<StandardMaterial, AntiTilingExtension>;

/// The surface material every cooked `.ashlar` v2 piece is given, so that
/// architecture, interior, prop, organic and terrain meshes are made by one
/// call and share one 32-byte vertex layout. A terrain is then drawn as its
/// [`TerrainSplatMaterial`] twin; see the module documentation.
pub type AshlarSurfaceMaterial = AntiTilingMaterial;

/// The terrain half of a [`TerrainSplatMaterial`]: the four layer arrays of a
/// [`TerrainSplat`](ashlar::TerrainSplat), and the same settings a wall has.
///
/// Its own type because a material's bind group layout belongs to its type,
/// and a layout with these four arrays beside [`AntiTilingExtension`]'s four
/// maps is more textures than a browser's fragment stage may sample. The arrays
/// share one sampler: they are stacked with the same one.
#[derive(Asset, AsBindGroup, Clone, Debug, TypePath)]
#[uniform(100, AntiTilingUniform)]
pub struct TerrainSplatExtension {
    /// The settings; see [`AntiTilingUniform`]. The shader reads them with the
    /// bound normal array's layout filled in; see [`AntiTilingUniform::flags`].
    pub uniform: AntiTilingUniform,
    /// Four-layer sRGB base-colour `2d_array`, with the sampler all four
    /// arrays are read through.
    #[texture(109, dimension = "2d_array")]
    #[sampler(110)]
    pub base_color: Option<Handle<Image>>,
    /// Four-layer linear tangent-space normal `2d_array`.
    #[texture(111, dimension = "2d_array")]
    pub normal: Option<Handle<Image>>,
    /// Four-layer linear occlusion, roughness and metallic `2d_array`.
    #[texture(112, dimension = "2d_array")]
    pub orm: Option<Handle<Image>>,
    /// Four-layer linear height `2d_array`.
    #[texture(113, dimension = "2d_array")]
    pub height: Option<Handle<Image>>,
}

/// A standard material that blends four terrain layers by height. See the
/// [module documentation](self).
pub type TerrainSplatMaterial = ExtendedMaterial<StandardMaterial, TerrainSplatExtension>;

/// One where `image` is bound and ASTC, whose normal maps keep y in alpha;
/// see [`AntiTilingUniform::flags`].
fn astc_normal(images: &RenderAssets<GpuImage>, image: Option<&Handle<Image>>) -> f32 {
    let astc = image
        .and_then(|image| images.get(image))
        .is_some_and(|gpu| matches!(gpu.texture_descriptor.format, TextureFormat::Astc { .. }));
    if astc { 1.0 } else { 0.0 }
}

impl AsBindGroupShaderType<AntiTilingUniform> for AntiTilingExtension {
    fn as_bind_group_shader_type(&self, images: &RenderAssets<GpuImage>) -> AntiTilingUniform {
        let mut uniform = self.uniform;
        uniform.flags.w = astc_normal(images, self.normal.as_ref());
        uniform
    }
}

impl AsBindGroupShaderType<AntiTilingUniform> for TerrainSplatExtension {
    fn as_bind_group_shader_type(&self, images: &RenderAssets<GpuImage>) -> AntiTilingUniform {
        let mut uniform = self.uniform;
        uniform.flags.w = astc_normal(images, self.normal.as_ref());
        uniform
    }
}

/// Whether `material` is one the plugin draws as a [`TerrainSplatMaterial`]:
/// one configured for a [`TerrainSplat`](ashlar::TerrainSplat) that is not
/// water, which keeps its own maps and is drawn as itself.
#[must_use]
pub fn is_terrain_splat(material: &AntiTilingMaterial) -> bool {
    let uniform = &material.extension.uniform;
    uniform.splat_control.x > 0.5 && uniform.water_optics.w <= 0.0
}

/// The [`TerrainSplatMaterial`] that draws `source`: its standard half, its
/// settings and its four layer arrays, and none of its 2D maps.
#[must_use]
pub fn terrain_splat_material(source: &AntiTilingMaterial) -> TerrainSplatMaterial {
    TerrainSplatMaterial {
        base: source.base.clone(),
        extension: TerrainSplatExtension {
            uniform: source.extension.uniform,
            base_color: source.extension.splat_base_color.clone(),
            normal: source.extension.splat_normal.clone(),
            orm: source.extension.splat_orm.clone(),
            height: source.extension.splat_height.clone(),
        },
    }
}

fn shader_def_present(defs: &[bevy::shader::ShaderDefVal], wanted: &str) -> bool {
    defs.iter().any(|def| {
        let name = match def {
            bevy::shader::ShaderDefVal::Bool(name, _)
            | bevy::shader::ShaderDefVal::Int(name, _)
            | bevy::shader::ShaderDefVal::UInt(name, _) => name,
        };
        name == wanted
    })
}

fn push_shader_def(defs: &mut Vec<bevy::shader::ShaderDefVal>, name: &'static str) {
    if !shader_def_present(defs, name) {
        defs.push(name.into());
    }
}

impl MaterialExtension for AntiTilingExtension {
    fn fragment_shader() -> ShaderRef {
        shader_handle().into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        shader_handle().into()
    }

    fn specialize(
        _pipeline: &bevy::pbr::MaterialExtensionPipeline,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        layout: &bevy::mesh::MeshVertexBufferLayoutRef,
        key: bevy::pbr::MaterialExtensionKey<Self>,
    ) -> Result<(), bevy::render::render_resource::SpecializedMeshPipelineError> {
        specialize_surface(descriptor, layout, key.mesh_key, false)
    }
}

impl MaterialExtension for TerrainSplatExtension {
    fn fragment_shader() -> ShaderRef {
        shader_handle().into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        shader_handle().into()
    }

    fn specialize(
        _pipeline: &bevy::pbr::MaterialExtensionPipeline,
        descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
        layout: &bevy::mesh::MeshVertexBufferLayoutRef,
        key: bevy::pbr::MaterialExtensionKey<Self>,
    ) -> Result<(), bevy::render::render_resource::SpecializedMeshPipelineError> {
        specialize_surface(descriptor, layout, key.mesh_key, true)
    }
}

/// Whether `key` is a shadow map's: a depth-only prepass with a projection.
///
/// A cooked piece casts with both faces there. Its walls are separate slabs
/// that meet without shared edges, and with back faces culled a line of
/// shadow texels along such a joint opens and shuts as the sun moves; in the
/// slice that line is three blobs of light down the wall opposite a window.
/// The far face of a slab closes it. A camera's own prepass carries no
/// projection in its key, so it keeps the material's culling: a single-sided
/// piece seen from behind must not write depth its main pass then leaves
/// unpainted. Glazing and water cast no shadow, so they are not drawn here.
///
/// Public so that a game's own material can make the same choice in its
/// `specialize`.
#[must_use]
pub fn is_shadow_view(key: bevy::pbr::MeshPipelineKey) -> bool {
    use bevy::pbr::MeshPipelineKey;
    key.contains(MeshPipelineKey::DEPTH_PREPASS)
        && !key.intersects(
            MeshPipelineKey::NORMAL_PREPASS
                | MeshPipelineKey::MOTION_VECTOR_PREPASS
                | MeshPipelineKey::DEFERRED_PREPASS,
        )
        && key.intersection(MeshPipelineKey::VIEW_PROJECTION_RESERVED_BITS)
            != MeshPipelineKey::VIEW_PROJECTION_NONSTANDARD
}

/// What both extensions ask of a pipeline, `terrain` being which of them asks.
///
/// `ASHLAR_TERRAIN_SPLAT` follows the material's type and nothing else,
/// because it picks which textures the shader declares and those have to be
/// the ones the type's bind group layout holds. Whether the mesh carries
/// splat weights is a second question with a def of its own,
/// `ASHLAR_SPLAT_WEIGHTS`: a terrain material on a mesh without them draws
/// its first layer alone, and a wall's material on a mesh that has them
/// leaves them unread.
///
/// A shadow view draws both faces; see [`is_shadow_view`].
fn specialize_surface(
    descriptor: &mut bevy::render::render_resource::RenderPipelineDescriptor,
    layout: &bevy::mesh::MeshVertexBufferLayoutRef,
    key: bevy::pbr::MeshPipelineKey,
    terrain: bool,
) -> Result<(), bevy::render::render_resource::SpecializedMeshPipelineError> {
    if is_shadow_view(key) {
        descriptor.primitive.cull_mode = None;
    }
    if terrain {
        push_shader_def(&mut descriptor.vertex.shader_defs, "ASHLAR_TERRAIN_SPLAT");
        if let Some(fragment) = descriptor.fragment.as_mut() {
            push_shader_def(&mut fragment.shader_defs, "ASHLAR_TERRAIN_SPLAT");
        }
    }
    if !layout.0.contains(crate::ATTRIBUTE_ASHLAR_FRAME) {
        // An unpacked cooked mesh (`CookedVertex::Standard`) keeps its surface
        // word; a `COLOR` beside it is that word or its occlusion for a game's
        // shader, and not an albedo tint or splat weights for this one.
        if layout.0.contains(crate::ATTRIBUTE_ASHLAR_SURFACE)
            && layout.0.contains(Mesh::ATTRIBUTE_COLOR)
            && let Some(fragment) = descriptor.fragment.as_mut()
        {
            push_shader_def(&mut fragment.shader_defs, "ASHLAR_SURFACE_COLOR");
        }
        return Ok(());
    }
    let has_splat = terrain && layout.0.contains(crate::ATTRIBUTE_ASHLAR_SPLAT);
    descriptor.vertex.shader = shader_handle();
    descriptor.vertex.buffers = if has_splat {
        vec![layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            Mesh::ATTRIBUTE_UV_0.at_shader_location(1),
            crate::ATTRIBUTE_ASHLAR_FRAME.at_shader_location(8),
            crate::ATTRIBUTE_ASHLAR_SURFACE.at_shader_location(9),
            crate::ATTRIBUTE_ASHLAR_SPLAT.at_shader_location(10),
        ])?]
    } else {
        vec![layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            Mesh::ATTRIBUTE_UV_0.at_shader_location(1),
            crate::ATTRIBUTE_ASHLAR_FRAME.at_shader_location(8),
            crate::ATTRIBUTE_ASHLAR_SURFACE.at_shader_location(9),
        ])?]
    };

    let prepass = shader_def_present(&descriptor.vertex.shader_defs, "PREPASS_PIPELINE");
    push_shader_def(&mut descriptor.vertex.shader_defs, "ASHLAR_COMPACT_VERTEX");
    if let Some(fragment) = descriptor.fragment.as_mut() {
        push_shader_def(&mut fragment.shader_defs, "ASHLAR_COMPACT_VERTEX");
    }
    if has_splat {
        push_shader_def(&mut descriptor.vertex.shader_defs, "ASHLAR_SPLAT_WEIGHTS");
        if let Some(fragment) = descriptor.fragment.as_mut() {
            push_shader_def(&mut fragment.shader_defs, "ASHLAR_SPLAT_WEIGHTS");
        }
    }
    if prepass {
        if shader_def_present(
            &descriptor.vertex.shader_defs,
            "NORMAL_PREPASS_OR_DEFERRED_PREPASS",
        ) {
            push_shader_def(&mut descriptor.vertex.shader_defs, "VERTEX_NORMALS");
            if let Some(fragment) = descriptor.fragment.as_mut() {
                push_shader_def(&mut fragment.shader_defs, "VERTEX_NORMALS");
            }
        }
    } else {
        for def in [
            "VERTEX_POSITIONS",
            "VERTEX_NORMALS",
            "VERTEX_TANGENTS",
            "VERTEX_UVS_A",
            "VERTEX_COLORS",
            "VERTEX_OUTPUT_INSTANCE_INDEX",
        ] {
            push_shader_def(&mut descriptor.vertex.shader_defs, def);
            if let Some(fragment) = descriptor.fragment.as_mut() {
                push_shader_def(&mut fragment.shader_defs, def);
            }
        }
        if has_splat {
            push_shader_def(&mut descriptor.vertex.shader_defs, "VERTEX_UVS_B");
            if let Some(fragment) = descriptor.fragment.as_mut() {
                push_shader_def(&mut fragment.shader_defs, "VERTEX_UVS_B");
            }
        }
    }
    Ok(())
}

/// Wrap `material` as a unified [`AshlarSurfaceMaterial`], applying stochastic
/// lattice + macro variation when `settings` is `Some` and a single-sample
/// passthrough when `settings` is `None`.
#[must_use]
pub fn ashlar_surface(
    mut material: StandardMaterial,
    settings: Option<&ashlar::AntiTiling>,
) -> AntiTilingMaterial {
    if let Some(settings) = settings {
        return anti_tile(material, settings);
    }
    let base_color = material.base_color_texture.take();
    let normal = material.normal_map_texture.take();
    let orm = material.metallic_roughness_texture.take();
    let packed = orm.is_some() && material.occlusion_texture == orm;
    if packed {
        material.occlusion_texture = None;
    }
    let flag = |on: bool| if on { 1.0 } else { 0.0 };
    let uniform = AntiTilingUniform {
        lattice: Vec4::new(0.0, 0.0, 1.0, flag(material.flip_normal_map_y)),
        variation: Vec4::ZERO,
        maps: Vec4::new(
            flag(base_color.is_some()),
            flag(normal.is_some()),
            flag(orm.is_some()),
            flag(packed),
        ),
        ..AntiTilingUniform::default()
    };
    material.opaque_render_method = bevy::material::OpaqueRendererMethod::Forward;
    AntiTilingMaterial {
        base: material,
        extension: AntiTilingExtension {
            uniform,
            base_color,
            normal,
            orm,
            height: None,
            splat_base_color: None,
            splat_normal: None,
            splat_orm: None,
            splat_height: None,
            pending_splat: None,
        },
    }
}

/// The wrap scatter a definition asks for, if it asks for any.
///
/// Its `subsurface` profile, unless it is a leaf. A leaf's
/// `diffuse_transmission` is light through the sheet, which Bevy draws: it
/// makes no scatter of its own, and a profile beside it is not drawn either.
/// What a sheet scatters leaves by its other face and is already taken out of
/// the lit one, so a wrap as well takes it twice: at the strengths the leaf
/// library carries, a sixth of a sunlit leaf. The shader holds the same rule
/// by the leaf's flag, for a game that writes the uniform itself.
fn effective_subsurface(
    definition: &ashlar::MaterialDefinition,
) -> Option<ashlar::SubsurfaceProfile> {
    definition
        .subsurface
        .filter(|sss| sss.strength > 0.0 && definition.diffuse_transmission <= 0.0)
}

/// A definition's anisotropy as Bevy takes it: a strength from zero to one
/// and the angle of the direction the highlight stretches along.
///
/// A profile's strength runs from minus one to one, negative stretching the
/// highlight across the tangent where positive stretches it along. That is
/// the same highlight a quarter turn round.
fn bevy_anisotropy(profile: ashlar::AnisotropyProfile) -> (f32, f32) {
    let quarter = if profile.strength < 0.0 {
        std::f32::consts::FRAC_PI_2
    } else {
        0.0
    };
    (profile.strength.abs().min(1.0), profile.rotation + quarter)
}

/// How a stained-glass profile divides the light a pane lets through between
/// Bevy's two transmissions: `(specular, diffuse)`, as the fields of those
/// names on [`StandardMaterial`] take them.
///
/// Of the light that enters, `transmission` passes. `glow / (1 + glow)` of
/// that is scattered in the glass and lights the pane itself from behind, the
/// haze of hand-made glass, and the rest shows what is behind the pane. Bevy
/// takes the diffuse share as a fraction of what specular transmission
/// leaves, so it is rescaled; the three shares (seen through, haze, reflected
/// diffusely) sum to one.
fn stained_glass_transmission(profile: &ashlar::StainedGlassProfile) -> (f32, f32) {
    let transmission = profile.transmission.clamp(0.0, 1.0);
    let glow = profile.glow.max(0.0);
    let haze = glow / (1.0 + glow);
    let specular = transmission * (1.0 - haze);
    let diffuse = if specular < 1.0 {
        (transmission * haze / (1.0 - specular)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (specular, diffuse)
}

/// A whole number below `2^24` as the float that holds it exactly.
#[expect(
    clippy::cast_precision_loss,
    reason = "every caller passes a value below 2^24, which f32 holds exactly"
)]
fn exact(value: u32) -> f32 {
    debug_assert!(value <= ashlar::WindowLights::ONE);
    value as f32
}

/// The `window_grid` row of the uniform for `lights`; see
/// [`AntiTilingUniform::window_grid`].
fn window_grid(lights: &ashlar::WindowLights) -> Vec4 {
    Vec4::new(
        exact(lights.cells[0]),
        exact(lights.cells[1]),
        exact(lights.classes),
        exact(lights.seed),
    )
}

/// Wrap `material` as a unified [`AshlarSurfaceMaterial`] configured from the
/// full [`MaterialDefinition`](ashlar::MaterialDefinition) (`anti_tiling`,
/// `smart` weathering + micro-detail profile, foliage translucency, subsurface
/// scattering, horizon occlusion, 3D `interior_mapping`, and physical `water`).
#[must_use]
pub fn ashlar_surface_for(
    material: StandardMaterial,
    definition: &ashlar::MaterialDefinition,
) -> AntiTilingMaterial {
    ashlar_surface_with_height(material, definition, None)
}

/// Wrap `material` as a unified [`AshlarSurfaceMaterial`] configured from the
/// full [`MaterialDefinition`](ashlar::MaterialDefinition) and an optional
/// linear height map for close-up parallax occlusion mapping.
///
/// The definition's clearcoat, anisotropy, stained glass and diffuse
/// transmission are written onto the base, where Bevy lights them; its sheen
/// and subsurface go to the extension's uniform. See the module documentation
/// for which lobe is whose. Water takes none of them.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "populates unified surface uniform across every declarative material profile"
)]
pub fn ashlar_surface_with_height(
    material: StandardMaterial,
    definition: &ashlar::MaterialDefinition,
    height: Option<Handle<Image>>,
) -> AntiTilingMaterial {
    let mut built = ashlar_surface(material, definition.anti_tiling.as_ref());
    if definition.parallax_depth > 0.0
        && let Some(height) = height
    {
        built.extension.uniform.variation.w = definition.parallax_depth;
        built.extension.height = Some(height);
    }
    if definition.diffuse_transmission > 0.0 {
        built.base.diffuse_transmission = definition.diffuse_transmission;
        built.base.thickness = LEAF_REACH_METRES;
        built.extension.uniform.smart_extra.z = definition.diffuse_transmission;
        #[expect(
            clippy::cast_precision_loss,
            reason = "a handful of low bits, which f32 holds exactly"
        )]
        let leaf = SURFACE_FLAG_THIN_LEAF as f32;
        built.extension.uniform.flags.x = leaf;
    }
    if let Some(sss) = effective_subsurface(definition) {
        built.extension.uniform.subsurface =
            Vec4::new(sss.color[0], sss.color[1], sss.color[2], sss.distortion);
        built.extension.uniform.surface_polish.w = sss.strength;
    }
    if let Some(smart) = &definition.smart {
        built.extension.uniform.smart = Vec4::new(
            smart.edge_wear,
            smart.cavity_grime,
            smart.moss,
            smart.rising_damp,
        );
        built.extension.uniform.smart_extra.x = smart.tint_variation;
        built.extension.uniform.smart_extra.y = smart.micro_detail;
    }
    if let Some(interior) = &definition.interior_mapping {
        built.extension.uniform.interior_room = Vec4::new(
            interior.room_size[0],
            interior.room_size[1],
            interior.room_size[2],
            interior.night_lit_fraction,
        );
        built.extension.uniform.interior_emission = Vec4::new(
            interior.emission[0],
            interior.emission[1],
            interior.emission[2],
            interior.glass_reflectance,
        );
        built.extension.uniform.lobe_glass.z = interior.blinds;
    }
    if let Some(lights) = &definition.window_lights {
        built.extension.uniform.window_grid = window_grid(lights);
        built.extension.uniform.window_cuts = Vec4::from_array(lights.thresholds().map(exact));
        let reach = [lights.depth, lights.fins[0], lights.fins[1], lights.blade];
        for ((row, [r, g, b]), w) in built
            .extension
            .uniform
            .window_glazing
            .iter_mut()
            .zip(lights.glazings)
            .zip(reach)
        {
            *row = Vec4::new(r, g, b, w);
        }
    }
    if let Some(water) = &definition.water {
        built.base.alpha_mode = AlphaMode::Blend;
        built.base.metallic = 0.0;
        built.base.reflectance = 0.38;
        built.base.perceptual_roughness = definition.roughness.clamp(0.045, 0.28);
        let raw_flow = Vec2::from_array(water.flow_direction);
        let flow = raw_flow.try_normalize().unwrap_or(Vec2::new(0.8, 0.6));
        built.extension.uniform.water_optics = Vec4::new(
            water.deep_color[0],
            water.deep_color[1],
            water.deep_color[2],
            water.clarity,
        );
        built.extension.uniform.water_waves =
            Vec4::new(flow.x, flow.y, water.wave_amplitude, water.foam_strength);
        built.extension.uniform.smart_extra.w = water.wave_speed;
        if water.refraction > 0.0 {
            // Bevy's specular transmission: drawn after the opaque scene, not
            // in the prepass, reading the camera's copy of the frame. The
            // shader sets the share and the thickness a fragment at a time.
            built.base.alpha_mode = AlphaMode::Opaque;
            built.base.specular_transmission = water.refraction.clamp(0.0, 1.0);
            built.base.ior = 1.33;
            built.base.attenuation_distance = water.clarity.max(0.05);
            // What a metre or two of water leaves of white light: its deep
            // colour's hue, light.
            let deep = Vec3::from_array(water.deep_color);
            let hue = deep / deep.max_element().max(1e-4);
            let tint = hue.lerp(Vec3::ONE, 0.35);
            built.base.attenuation_color = Color::linear_rgb(tint.x, tint.y, tint.z);
        }
        built.extension.uniform.water_swell = water.swell.terms().map(Vec4::from_array);
        built.extension.uniform.water_swell_gain.x = water.swell.wind_gain;
    }
    let is_water = definition.water.is_some();
    if let Some(clearcoat) = definition.clearcoat.as_ref().filter(|_| !is_water) {
        built.base.clearcoat = clearcoat.strength;
        built.base.clearcoat_perceptual_roughness = clearcoat.roughness;
    }
    if let Some(anisotropy) = definition.anisotropy.filter(|_| !is_water) {
        (
            built.base.anisotropy_strength,
            built.base.anisotropy_rotation,
        ) = bevy_anisotropy(anisotropy);
    }
    if let Some(sheen) = definition.sheen.as_ref().filter(|_| !is_water) {
        built.extension.uniform.lobe_sheen = Vec4::new(
            sheen.color[0],
            sheen.color[1],
            sheen.color[2],
            sheen.roughness,
        );
    }
    if let Some(stained_glass) = definition
        .stained_glass
        .as_ref()
        .filter(|glass| !is_water && glass.transmission > 0.0)
    {
        (
            built.base.specular_transmission,
            built.base.diffuse_transmission,
        ) = stained_glass_transmission(stained_glass);
        built.base.ior = stained_glass.ior;
        built.base.thickness = STAINED_GLASS_METRES;
        // Bevy draws what reads the frame behind it in a pass of its own,
        // after everything opaque, and only a material that does not blend
        // goes there. The pane is see-through by transmission, not by alpha.
        if !matches!(
            built.base.alpha_mode,
            AlphaMode::Opaque | AlphaMode::Mask(_) | AlphaMode::AlphaToCoverage
        ) {
            built.base.alpha_mode = AlphaMode::Opaque;
        }
        built.extension.uniform.lobe_glass.x = 1.0;
        built.extension.uniform.lobe_glass.y = stained_glass.thickness;
    }
    if let Some(glazing) = &definition.glazing {
        apply_glazing(&mut built, glazing);
    }
    let has_relief = built.extension.normal.is_some()
        || built.extension.height.is_some()
        || definition.terrain_splat.is_some()
        || definition
            .smart
            .as_ref()
            .is_some_and(|s| s.micro_detail > 0.0);
    let default_horizon =
        if definition.water.is_some() || definition.stained_glass.is_some() || !has_relief {
            0.0
        } else {
            1.05
        };
    built.extension.uniform.surface_polish.y =
        definition.horizon_occlusion.unwrap_or(default_horizon);
    let allow_puddles = definition.water.is_none()
        && definition.stained_glass.is_none()
        && definition.sheen.is_none()
        && definition.interior_mapping.is_none()
        && definition.glazing.is_none()
        && !definition.double_sided
        && matches!(definition.alpha, ashlar::Alpha::Opaque);
    built.extension.uniform.surface_polish.z = if allow_puddles { 1.0 } else { 0.0 };
    built
}

/// Bevy's [`StandardMaterial::reflectance`] for a reflectance at normal
/// incidence: Bevy takes `F0 = 0.16 reflectance²`, so this is `sqrt(F0 / 0.16)`,
/// and glass's 0.04 is Bevy's 0.5.
fn bevy_reflectance(f0: f32) -> f32 {
    (f0.max(0.0) / 0.16).sqrt()
}

/// Make `built` a see-through pane: blended with premultiplied alpha, so its
/// own lit colour covers [`GlazingProfile::opacity`](ashlar::GlazingProfile)
/// of what is behind it and its reflection is added on top at full strength.
///
/// A pane is a closed box, each face drawn from its own side, so it stays one
/// sided. It is a dielectric whatever its maps say. Bevy draws nothing blended
/// in its depth or normal prepass, so what is behind the pane is what screen
/// space occlusion and water read there; the piece's shadow is
/// [`baked`](crate::baked)'s to leave out.
fn apply_glazing(built: &mut AntiTilingMaterial, glazing: &ashlar::GlazingProfile) {
    built.base.alpha_mode = AlphaMode::Premultiplied;
    built.base.double_sided = false;
    built.base.cull_mode = StandardMaterial::default().cull_mode;
    built.base.metallic = 0.0;
    built.base.reflectance = bevy_reflectance(glazing.reflectance);
    let [r, g, b] = glazing.tint;
    built.extension.uniform.glazing = Vec4::new(r, g, b, glazing.opacity);
    let [r, g, b] = glazing.glow;
    built.extension.uniform.glazing_glow = Vec4::new(r, g, b, glazing.glow_from);
}

/// `material` drawn with `settings`: its base colour, normal and ORM maps
/// moved onto the extension, and everything else left on the base.
///
/// The occlusion map moves with the ORM map when the two are the same image,
/// which is what [`create_material`](crate::create_material) makes of a
/// packed map; a separate occlusion map stays on the base and is read plainly.
/// Quarter turns are only taken where the repeat is square, because a turned
/// read of an oblong tile is a stretched one. The base is made forward; see
/// the module documentation.
pub fn anti_tile(
    mut material: StandardMaterial,
    settings: &ashlar::AntiTiling,
) -> AntiTilingMaterial {
    let base_color = material.base_color_texture.take();
    let normal = material.normal_map_texture.take();
    let orm = material.metallic_roughness_texture.take();
    let packed = orm.is_some() && material.occlusion_texture == orm;
    if packed {
        material.occlusion_texture = None;
    }
    let scale = material.uv_transform.matrix2;
    let square = scale.x_axis.y.abs() < 1e-6
        && scale.y_axis.x.abs() < 1e-6
        && (scale.x_axis.x - scale.y_axis.y).abs() <= 1e-6 * scale.x_axis.x.abs();
    let flag = |on: bool| if on { 1.0 } else { 0.0 };
    let uniform = AntiTilingUniform {
        lattice: Vec4::new(
            flag(settings.stochastic),
            flag(settings.stochastic && settings.rotate && square),
            settings.cells_per_repeat,
            flag(material.flip_normal_map_y),
        ),
        variation: Vec4::new(
            settings.macro_metres,
            settings.macro_strength,
            settings.macro_strength * ROUGHNESS_SHARE,
            0.0,
        ),
        maps: Vec4::new(
            flag(base_color.is_some()),
            flag(normal.is_some()),
            flag(orm.is_some()),
            flag(packed),
        ),
        shade: Vec4::ONE,
        gradient: AntiTilingUniform::default().gradient,
        warm: Vec4::ONE,
        wind: AntiTilingUniform::default().wind,
        ..AntiTilingUniform::default()
    };
    material.opaque_render_method = bevy::material::OpaqueRendererMethod::Forward;
    AntiTilingMaterial {
        base: material,
        extension: AntiTilingExtension {
            uniform,
            base_color,
            normal,
            orm,
            height: None,
            splat_base_color: None,
            splat_normal: None,
            splat_orm: None,
            splat_height: None,
            pending_splat: None,
        },
    }
}

/// Populate the uniform rows of `material` for a 4-layer [`ashlar::TerrainSplat`].
///
/// `presence[k]` reports `[has_base_color, has_normal, has_orm, has_height]` for
/// layer `k`.
pub fn apply_splat_uniforms(
    material: &mut AntiTilingMaterial,
    definition: &ashlar::MaterialDefinition,
    layers: [&ashlar::MaterialDefinition; 4],
    presence: [[bool; 4]; 4],
) {
    let Some(splat) = &definition.terrain_splat else {
        return;
    };
    let lattice_cells = definition.anti_tiling.as_ref().map_or(2.0, |at| {
        if at.stochastic {
            at.cells_per_repeat
        } else {
            0.0
        }
    });
    if definition.anti_tiling.is_none() {
        material.extension.uniform.variation.x = 24.0;
        material.extension.uniform.variation.y = 0.11;
        material.extension.uniform.variation.z = 0.055;
    }
    material.extension.uniform.splat_control = Vec4::new(
        1.0,
        splat.height_sharpness.clamp(0.0, 1.0),
        if splat.triplanar_rock { 1.0 } else { 0.0 },
        lattice_cells,
    );
    for (k, layer) in layers.into_iter().enumerate() {
        let lin = Color::srgb_from_array(layer.base_color).to_linear();
        material.extension.uniform.splat_tint[k] =
            Vec4::new(lin.red, lin.green, lin.blue, layer.roughness);
        material.extension.uniform.splat_uv[k] = Vec4::new(
            1.0 / layer.tile_metres[0],
            1.0 / layer.tile_metres[1],
            layer.uv_offset[0],
            layer.uv_offset[1],
        );
        let [has_base, has_normal, has_orm, has_height] = presence[k];
        let flip_y = matches!(
            &layer.surface,
            ashlar::Surface::Graph(_)
                | ashlar::Surface::Files {
                    baked_from: Some(_),
                    ..
                }
        );
        let square = (layer.tile_metres[0] - layer.tile_metres[1]).abs()
            <= 1e-5 * layer.tile_metres[0].abs();
        let rotate = layer
            .anti_tiling
            .as_ref()
            .is_some_and(|at| at.stochastic && at.rotate && square);
        let bits = u32::from(has_base)
            | (u32::from(has_normal) << 1)
            | (u32::from(has_orm) << 2)
            | (u32::from(has_height) << 3)
            | (u32::from(flip_y) << 4)
            | (u32::from(rotate) << 5);
        #[allow(
            clippy::cast_precision_loss,
            reason = "6-bit integer flag 0..=63 is exact in f32"
        )]
        let bits_f32 = bits as f32;
        let pom_depth = if has_height {
            layer.parallax_depth.max(0.0)
        } else {
            0.0
        };
        let micro = layer.smart.as_ref().map_or(0.0, |s| s.micro_detail);
        material.extension.uniform.splat_props[k] =
            Vec4::new(bits_f32, layer.metallic, pom_depth, micro);
    }

    let mut splat_sss = [0.0_f32; 4];
    let mut best_sss: Option<ashlar::SubsurfaceProfile> = None;
    for (k, layer) in layers.into_iter().enumerate() {
        if let Some(sss) = effective_subsurface(layer) {
            splat_sss[k] = sss.strength;
            if best_sss.is_none_or(|prev| sss.strength > prev.strength) {
                best_sss = Some(sss);
            }
        }
    }
    if let Some(explicit) = effective_subsurface(definition) {
        material.extension.uniform.subsurface = Vec4::new(
            explicit.color[0],
            explicit.color[1],
            explicit.color[2],
            explicit.distortion,
        );
        material.extension.uniform.surface_polish.w = explicit.strength;
        material.extension.uniform.splat_sss = Vec4::splat(explicit.strength);
    } else if let Some(sss) = best_sss {
        material.extension.uniform.subsurface =
            Vec4::new(sss.color[0], sss.color[1], sss.color[2], sss.distortion);
        material.extension.uniform.surface_polish.w = sss.strength;
        material.extension.uniform.splat_sss = Vec4::from_array(splat_sss);
    }
    if definition.horizon_occlusion.is_none() {
        let max_layer_h = layers
            .into_iter()
            .filter_map(|l| l.horizon_occlusion)
            .fold(1.10_f32, f32::max);
        material.extension.uniform.surface_polish.y = max_layer_h;
    }
}

/// The height array of a terrain none of whose layers has a height map: its
/// format, and the mid-height texel it is filled with.
///
/// Eight bits, not the sixteen a baked height map has, because nothing reads
/// this array and the smaller format is the cheaper one to create.
const HEIGHT_FALLBACK: (TextureFormat, [u8; 1]) = (TextureFormat::R8Unorm, [128]);

fn uncompressed_texel_bytes(format: TextureFormat) -> Option<usize> {
    match format {
        TextureFormat::R8Unorm => Some(1),
        // `R16Float` is a 16-bit height map narrowed on a device without
        // 16-bit normalised textures; see `browser`.
        TextureFormat::R16Unorm | TextureFormat::R16Float => Some(2),
        TextureFormat::Rgba8Unorm | TextureFormat::Rgba8UnormSrgb => Some(4),
        TextureFormat::Rgba16Float => Some(8),
        _ => None,
    }
}

fn mip_byte_len(format: TextureFormat, width: u32, height: u32) -> Option<usize> {
    if let Some(bpp) = uncompressed_texel_bytes(format) {
        return Some(width as usize * height as usize * bpp);
    }
    let block_bytes = match format {
        TextureFormat::Bc4RUnorm => 8,
        TextureFormat::Bc5RgUnorm
        | TextureFormat::Bc6hRgbUfloat
        | TextureFormat::Bc7RgbaUnorm
        | TextureFormat::Bc7RgbaUnormSrgb
        | TextureFormat::Astc {
            block: AstcBlock::B4x4,
            ..
        } => 16,
        _ => return None,
    };
    let bx = (width as usize).div_ceil(4).max(1);
    let by = (height as usize).div_ceil(4).max(1);
    Some(bx * by * block_bytes)
}

fn finish_splat_array(
    width: u32,
    height: u32,
    mip_level_count: u32,
    format: TextureFormat,
    data: Vec<u8>,
) -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 4,
        },
        TextureDimension::D2,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = mip_level_count;
    image.data_order = TextureDataOrder::LayerMajor;
    image.data = Some(data);
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..default()
    });
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        min_filter: ImageFilterMode::Linear,
        mag_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: crate::ANISOTROPY,
        ..default()
    });
    image
}

/// Stack four optional 2D [`Image`]s into one 4-layer `D2Array` [`Image`] with
/// repeating anisotropic trilinear sampling.
///
/// Layers whose map is `None` inherit a padding slice matching the active
/// layers' format and mip chain (never sampled on the GPU because `splat_props`
/// marks that layer's map absent), or a `4 × 4` neutral fallback when all four
/// layers are `None`.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "handles exact-match KTX2 mips, power-of-two mip-tail alignment, uncompressed resampling, and fallback padding in one place"
)]
pub fn stack_splat_array_image(
    layers: [Option<&Image>; 4],
    fallback_format: TextureFormat,
    fallback_pixel: &[u8],
) -> Image {
    // A height map that loaded on an earlier frame may already be narrowed to
    // `R16Float` while one that arrived this frame is still `R16Unorm`. They
    // stack as one format, the narrowed one, or the odd layer would be padded.
    let mixed = [TextureFormat::R16Unorm, TextureFormat::R16Float].map(|format| {
        layers
            .iter()
            .flatten()
            .any(|img| img.texture_descriptor.format == format)
    });
    let narrowed: [Option<Image>; 4] = if mixed == [true, true] {
        layers.map(|slot| {
            slot.filter(|img| img.texture_descriptor.format == TextureFormat::R16Unorm)
                .map(|img| {
                    let mut copy = img.clone();
                    crate::browser::narrow(&mut copy);
                    copy
                })
        })
    } else {
        [None, None, None, None]
    };
    let layers: [Option<&Image>; 4] =
        std::array::from_fn(|index| narrowed[index].as_ref().or(layers[index]));

    let first_some =
        layers.iter().flatten().copied().find(|img| {
            img.texture_descriptor.size.depth_or_array_layers == 1 && img.data.is_some()
        });
    let Some(first) = first_some else {
        let mut data = Vec::with_capacity(4 * 16 * fallback_pixel.len());
        for _ in 0..(4 * 16) {
            data.extend_from_slice(fallback_pixel);
        }
        return finish_splat_array(4, 4, 1, fallback_format, data);
    };

    let fw = first.width();
    let fh = first.height();
    let ffmt = first.texture_descriptor.format;
    let fmips = first.texture_descriptor.mip_level_count;
    let first_bytes = first.data.as_deref().unwrap_or(&[]);

    // Fast path 1: all present layers share identical dimensions, format and mip chain.
    let all_match = layers.iter().flatten().all(|img| {
        img.width() == fw
            && img.height() == fh
            && img.texture_descriptor.format == ffmt
            && img.texture_descriptor.mip_level_count == fmips
            && img.texture_descriptor.size.depth_or_array_layers == 1
            && img
                .data
                .as_ref()
                .is_some_and(|d| d.len() == first_bytes.len())
    });
    if all_match && !first_bytes.is_empty() {
        let mut data = Vec::with_capacity(first_bytes.len() * 4);
        for slot in layers {
            let bytes = slot
                .and_then(|img| img.data.as_deref())
                .unwrap_or(first_bytes);
            data.extend_from_slice(bytes);
        }
        return finish_splat_array(fw, fh, fmips, ffmt, data);
    }

    // Fast path 2: power-of-two mip-chain tail alignment when layers share format
    // (e.g. one 1024x1024 layer and three 512x512 layers).
    let same_format = layers
        .iter()
        .flatten()
        .all(|img| img.texture_descriptor.format == ffmt && img.data.is_some());
    if same_format {
        let target_w = layers
            .iter()
            .flatten()
            .map(|img| img.width())
            .min()
            .unwrap_or(fw);
        let target_h = layers
            .iter()
            .flatten()
            .map(|img| img.height())
            .min()
            .unwrap_or(fh);
        let target_mips = layers
            .iter()
            .flatten()
            .map(|img| img.texture_descriptor.mip_level_count)
            .min()
            .unwrap_or(fmips);
        let mut tails: [Option<&[u8]>; 4] = [None; 4];
        let mut tail_ok = true;
        for (idx, slot) in layers.into_iter().enumerate() {
            let Some(img) = slot else {
                continue;
            };
            let skip = img
                .texture_descriptor
                .mip_level_count
                .saturating_sub(target_mips);
            if skip >= 16
                || (img.width() >> skip).max(1) != target_w
                || (img.height() >> skip).max(1) != target_h
            {
                tail_ok = false;
                break;
            }
            let mut offset = 0usize;
            for lvl in 0..skip {
                if let Some(len) = mip_byte_len(
                    ffmt,
                    (img.width() >> lvl).max(1),
                    (img.height() >> lvl).max(1),
                ) {
                    offset += len;
                } else {
                    tail_ok = false;
                    break;
                }
            }
            let mut wanted = 0usize;
            for lvl in 0..target_mips {
                if let Some(len) =
                    mip_byte_len(ffmt, (target_w >> lvl).max(1), (target_h >> lvl).max(1))
                {
                    wanted += len;
                } else {
                    tail_ok = false;
                    break;
                }
            }
            if let Some(bytes) = img
                .data
                .as_deref()
                .and_then(|b| b.get(offset..offset + wanted))
            {
                tails[idx] = Some(bytes);
            } else {
                tail_ok = false;
                break;
            }
        }
        if tail_ok && let Some(ref_tail) = tails.into_iter().flatten().next() {
            let mut data = Vec::with_capacity(ref_tail.len() * 4);
            for tail in tails {
                data.extend_from_slice(tail.unwrap_or(ref_tail));
            }
            return finish_splat_array(target_w, target_h, target_mips, ffmt, data);
        }
    }

    // Fallback path 3: uncompressed single-mip nearest-neighbour resample to `first`'s mip 0.
    if let Some(bpp) = uncompressed_texel_bytes(ffmt) {
        let slice_bytes = fw as usize * fh as usize * bpp;
        let mut data = Vec::with_capacity(slice_bytes * 4);
        let pad_pixel = if fallback_pixel.len() == bpp {
            fallback_pixel
        } else {
            first_bytes.get(..bpp).unwrap_or(&[])
        };
        for slot in layers {
            if let Some(img) = slot
                && img.texture_descriptor.format == ffmt
                && let Some(src) = img.data.as_deref()
                && src.len() >= img.width() as usize * img.height() as usize * bpp
            {
                let sw = img.width() as usize;
                let sh = img.height() as usize;
                if sw == fw as usize && sh == fh as usize {
                    data.extend_from_slice(&src[..slice_bytes]);
                } else {
                    for y in 0..fh as usize {
                        let sy = (y * sh / fh as usize).min(sh.saturating_sub(1));
                        for x in 0..fw as usize {
                            let sx = (x * sw / fw as usize).min(sw.saturating_sub(1));
                            let at = (sy * sw + sx) * bpp;
                            data.extend_from_slice(&src[at..at + bpp]);
                        }
                    }
                }
            } else {
                for _ in 0..(fw as usize * fh as usize) {
                    data.extend_from_slice(pad_pixel);
                }
            }
        }
        return finish_splat_array(fw, fh, 1, ffmt, data);
    }

    let mut data = Vec::with_capacity(4 * 16 * fallback_pixel.len());
    for _ in 0..(4 * 16) {
        data.extend_from_slice(fallback_pixel);
    }
    finish_splat_array(4, 4, 1, fallback_format, data)
}

/// Assemble and upload all four `D2Array` textures (`base_color`, `normal`, `orm`,
/// `height`) onto `material` from synchronous [`SplatLayerImages`], populating
/// [`AntiTilingUniform`]'s splat rows at the same time.
pub fn assign_splat_layer_images(
    material: &mut AntiTilingMaterial,
    definition: &ashlar::MaterialDefinition,
    layers: [&ashlar::MaterialDefinition; 4],
    layer_images: [SplatLayerImages<'_>; 4],
    images: &mut Assets<Image>,
) {
    let presence = layer_images.map(|li| {
        [
            li.base_color.is_some(),
            li.normal.is_some(),
            li.orm.is_some(),
            li.height.is_some(),
        ]
    });
    apply_splat_uniforms(material, definition, layers, presence);
    let base_arr = stack_splat_array_image(
        layer_images.map(|li| li.base_color),
        TextureFormat::Rgba8UnormSrgb,
        &[255, 255, 255, 255],
    );
    let norm_arr = stack_splat_array_image(
        layer_images.map(|li| li.normal),
        TextureFormat::Rgba8Unorm,
        &[128, 128, 255, 255],
    );
    let orm_arr = stack_splat_array_image(
        layer_images.map(|li| li.orm),
        TextureFormat::Rgba8Unorm,
        &[255, 255, 255, 255],
    );
    let height_arr = stack_splat_array_image(
        layer_images.map(|li| li.height),
        HEIGHT_FALLBACK.0,
        &HEIGHT_FALLBACK.1,
    );
    material.extension.splat_base_color = Some(images.add(base_arr));
    material.extension.splat_normal = Some(images.add(norm_arr));
    material.extension.splat_orm = Some(images.add(orm_arr));
    material.extension.splat_height = Some(images.add(height_arr));
    material.extension.pending_splat = None;
}

pub(crate) fn load_splat_file_slot(
    key: Option<&str>,
    srgb: bool,
    server: &AssetServer,
) -> PendingSplatSlot {
    let Some(path) = key else {
        return PendingSplatSlot::Absent;
    };
    let handle = server
        .load_builder()
        .with_settings(move |settings: &mut ImageLoaderSettings| {
            settings.is_srgb = srgb;
            settings.asset_usage = RenderAssetUsages::default();
            settings.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
                address_mode_u: ImageAddressMode::Repeat,
                address_mode_v: ImageAddressMode::Repeat,
                min_filter: ImageFilterMode::Linear,
                mag_filter: ImageFilterMode::Linear,
                mipmap_filter: ImageFilterMode::Linear,
                anisotropy_clamp: crate::ANISOTROPY,
                ..default()
            });
        })
        .load(path.to_owned());
    PendingSplatSlot::Loading(handle)
}

/// Configure `material` for a [`ashlar::TerrainSplat`] definition on the
/// featureless `Surface::Files` / `Surface::Plain` path, queuing source layer
/// textures in [`AntiTilingExtension::pending_splat`] for assembly by
/// [`AntiTilingPlugin`] once loaded.
///
/// # Errors
///
/// Returns an error if any referenced splat layer is missing from `library`.
pub fn configure_terrain_splat_files(
    material: &mut AntiTilingMaterial,
    definition: &ashlar::MaterialDefinition,
    library: &ashlar::MaterialLibrary,
    server: &AssetServer,
) -> Result<()> {
    let Some(splat) = &definition.terrain_splat else {
        return Ok(());
    };
    let mut layer_defs: [Option<&ashlar::MaterialDefinition>; 4] = [None; 4];
    let mut presence = [[false; 4]; 4];
    let mut pending_vec = Vec::with_capacity(4);

    for (k, key) in splat.layers.iter().enumerate() {
        let layer_def = library
            .materials
            .get(key)
            .with_context(|| format!("terrain_splat layer {key:?} not in MaterialLibrary"))?;
        layer_defs[k] = Some(layer_def);
        let pending = match &layer_def.surface {
            ashlar::Surface::Files {
                base_color,
                normal,
                orm,
                height,
                ..
            } => {
                presence[k] = [
                    base_color.is_some(),
                    normal.is_some(),
                    orm.is_some(),
                    height.is_some(),
                ];
                PendingSplatLayer {
                    base_color: load_splat_file_slot(base_color.as_deref(), true, server),
                    normal: load_splat_file_slot(normal.as_deref(), false, server),
                    orm: load_splat_file_slot(orm.as_deref(), false, server),
                    height: load_splat_file_slot(height.as_deref(), false, server),
                }
            }
            _ => PendingSplatLayer {
                base_color: PendingSplatSlot::Absent,
                normal: PendingSplatSlot::Absent,
                orm: PendingSplatSlot::Absent,
                height: PendingSplatSlot::Absent,
            },
        };
        pending_vec.push(pending);
    }

    let resolved_defs = [
        layer_defs[0].expect("checked 0"),
        layer_defs[1].expect("checked 1"),
        layer_defs[2].expect("checked 2"),
        layer_defs[3].expect("checked 3"),
    ];
    apply_splat_uniforms(material, definition, resolved_defs, presence);
    let [l0, l1, l2, l3]: [PendingSplatLayer; 4] =
        pending_vec.try_into().expect("four layers pushed");
    material.extension.pending_splat = Some(PendingSplatLayers {
        layers: [l0, l1, l2, l3],
    });
    Ok(())
}

/// How long a splat layer's image may stay unassembled before the assembly
/// warns that the terrain is drawing without it.
const SPLAT_WAIT_WARNING: Duration = Duration::from_secs(5);

/// What the assembly remembers about one image it is still waiting on.
#[derive(Clone, Copy, Debug)]
struct SplatWait {
    /// When the assembly first saw the image missing.
    since: Duration,
    /// Whether the image was asked to load again.
    reloaded: bool,
    /// Whether the wait was reported.
    warned: bool,
}

impl PendingSplatSlot {
    fn poll(
        &mut self,
        images: &Assets<Image>,
        server: Option<&AssetServer>,
        waits: &mut HashMap<AssetId<Image>, SplatWait>,
        now: Duration,
    ) -> Option<bool> {
        match self {
            Self::Absent | Self::Ready(_) => Some(true),
            Self::Loading(handle) => {
                let image = images.get(&*handle);
                if let Some(img) = image
                    && img.data.is_some()
                {
                    waits.remove(&handle.id());
                    *self = Self::Ready(Box::new(img.clone()));
                    return Some(true);
                }
                if let Some(server) = server
                    && matches!(
                        server.get_load_state(handle.id()),
                        Some(bevy::asset::LoadState::Failed(_))
                    )
                {
                    waits.remove(&handle.id());
                    *self = Self::Absent;
                    return None;
                }
                let wait = waits.entry(handle.id()).or_insert(SplatWait {
                    since: now,
                    reloaded: false,
                    warned: false,
                });
                // An image already in the main world without its pixels was
                // loaded under this path by something that kept only the GPU
                // copy; a stack needs the bytes, so ask for them once.
                if image.is_some()
                    && !wait.reloaded
                    && let Some(server) = server
                    && let Some(path) = handle.path()
                {
                    server.reload(path.clone());
                    wait.reloaded = true;
                }
                if !wait.warned && now.saturating_sub(wait.since) >= SPLAT_WAIT_WARNING {
                    wait.warned = true;
                    tracing::warn!(
                        "terrain splat layer {} has been waiting {:.0} s for its pixels; \
                         the terrain draws without it until it arrives",
                        handle
                            .path()
                            .map_or_else(|| format!("{:?}", handle.id()), ToString::to_string),
                        SPLAT_WAIT_WARNING.as_secs_f32(),
                    );
                }
                Some(false)
            }
        }
    }

    fn image(&self) -> Option<&Image> {
        match self {
            Self::Ready(img) => Some(img),
            Self::Absent | Self::Loading(_) => None,
        }
    }
}

#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn assemble_pending_splat_arrays(
    server: Option<Res<AssetServer>>,
    time: Option<Res<Time<Real>>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<AntiTilingMaterial>>,
    mut waits: Local<HashMap<AssetId<Image>, SplatWait>>,
) {
    let mut ready_ids = Vec::new();
    for (id, material) in materials.iter() {
        if material.extension.pending_splat.is_some() {
            ready_ids.push(id);
        }
    }
    if ready_ids.is_empty() {
        return;
    }
    let srv = server.as_deref();
    let now = time.map_or(Duration::ZERO, |time| time.elapsed());
    for id in ready_ids {
        let (all_done, stacked) = {
            let Some(mut material) = materials.get_mut(id) else {
                continue;
            };
            let Some(pending) = material.extension.pending_splat.as_mut() else {
                continue;
            };
            let mut ready = true;
            for layer in &mut pending.layers {
                for slot in [
                    &mut layer.base_color,
                    &mut layer.normal,
                    &mut layer.orm,
                    &mut layer.height,
                ] {
                    match slot.poll(&images, srv, &mut waits, now) {
                        Some(true) | None => {}
                        Some(false) => ready = false,
                    }
                }
            }
            if ready {
                let refs = pending.layers.each_ref().map(|l| SplatLayerImages {
                    base_color: l.base_color.image(),
                    normal: l.normal.image(),
                    orm: l.orm.image(),
                    height: l.height.image(),
                });
                let base_arr = stack_splat_array_image(
                    refs.map(|r| r.base_color),
                    TextureFormat::Rgba8UnormSrgb,
                    &[255, 255, 255, 255],
                );
                let norm_arr = stack_splat_array_image(
                    refs.map(|r| r.normal),
                    TextureFormat::Rgba8Unorm,
                    &[128, 128, 255, 255],
                );
                let orm_arr = stack_splat_array_image(
                    refs.map(|r| r.orm),
                    TextureFormat::Rgba8Unorm,
                    &[255, 255, 255, 255],
                );
                let height_arr = stack_splat_array_image(
                    refs.map(|r| r.height),
                    HEIGHT_FALLBACK.0,
                    &HEIGHT_FALLBACK.1,
                );
                (true, Some((base_arr, norm_arr, orm_arr, height_arr)))
            } else {
                (false, None)
            }
        };
        if all_done && let Some((base_arr, norm_arr, orm_arr, height_arr)) = stacked {
            let base_handle = images.add(base_arr);
            let normal_handle = images.add(norm_arr);
            let orm_handle = images.add(orm_arr);
            let height_handle = images.add(height_arr);
            if let Some(mut material) = materials.get_mut(id) {
                material.extension.splat_base_color = Some(base_handle);
                material.extension.splat_normal = Some(normal_handle);
                material.extension.splat_orm = Some(orm_handle);
                material.extension.splat_height = Some(height_handle);
                material.extension.pending_splat = None;
            }
        }
    }
}

/// The tag of a piece that wears no gradient: the shader reads it as one
/// everywhere. See [`NoHeightGradient`].
pub const NO_GRADIENT_TAG: u32 = u32::MAX;

/// On a building or prop root whose pieces are not measured from its own
/// height, so `tag_bases` leaves them without a gradient: a merged far-field
/// mesh in world heights (a city's skyline) has no single base, and a gradient
/// measured from the root's would be wrong all over it.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct NoHeightGradient;

/// Per-instance visual variation overrides placed on an
/// [`AshlarBuilding`](crate::baked::AshlarBuilding) root entity, packed into
/// each child piece's [`MeshTag`] so thousands of building instances can vary
/// tint, wetness, wear and random seed with zero material or mesh duplication.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct AshlarInstanceOverrides {
    /// Multiplicative linear RGB albedo tint (`[1.0, 1.0, 1.0]` = neutral).
    pub tint: [f32; 3],
    /// Additional edge-wear and cavity-grime delta in `[-0.4, 1.0]` (`0.0` = authored).
    pub wear: f32,
    /// Surface wetness in `[0.0, 1.0]` (darkens porous albedo and lowers roughness).
    pub wetness: f32,
    /// Deterministic instance seed (`0..=7` packed into `MeshTag`, combined in
    /// the shader with the building's world-space origin hash).
    pub seed: u8,
}

impl Default for AshlarInstanceOverrides {
    fn default() -> Self {
        Self {
            tint: [1.0, 1.0, 1.0],
            wear: 0.0,
            wetness: 0.0,
            seed: 0,
        }
    }
}

/// Pack a piece's building base height (`0.125 m` steps across `[-127.875, 383.625] m`)
/// and optional [`AshlarInstanceOverrides`] into a 32-bit [`MeshTag`].
///
/// The height code stays within `1..=4093`: `0xffe` is [`SWAY_TAG_CODE`] and
/// `0xfff` says there is no gradient.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped bitfields in 0..=4095 / 0..=15 / 0..=7"
)]
pub fn pack_instance_tag(
    base_y: Option<f32>,
    has_gradient: bool,
    overrides: Option<&AshlarInstanceOverrides>,
) -> u32 {
    if !has_gradient && overrides.is_none() {
        return NO_GRADIENT_TAG;
    }
    let y_code: u32 = if !has_gradient {
        0x0fff
    } else if let Some(y) = base_y {
        ((y * 8.0).round() + 1024.0).clamp(1.0, 4093.0) as u32
    } else {
        0
    };
    let Some(ov) = overrides else {
        return y_code;
    };
    let tint_neutral = (ov.tint[0] - 1.0).abs() < 1e-3
        && (ov.tint[1] - 1.0).abs() < 1e-3
        && (ov.tint[2] - 1.0).abs() < 1e-3;
    let tint_bits: u32 = if tint_neutral {
        0
    } else {
        let q = |c: f32| (((c - 0.65) * 10.0).round().clamp(0.0, 6.0) as u32) + 1;
        q(ov.tint[0]) | (q(ov.tint[1]) << 3) | (q(ov.tint[2]) << 6)
    };
    let wet_bits = (ov.wetness.clamp(0.0, 1.0) * 15.0).round() as u32;
    let wear_bits = if ov.wear.abs() < 1e-3 {
        0
    } else {
        ((ov.wear.clamp(-0.4, 1.0) + 0.5) * 10.0)
            .round()
            .clamp(1.0, 15.0) as u32
    };
    let seed_bits = u32::from(ov.seed & 7);
    y_code | (tint_bits << 12) | (wet_bits << 21) | (wear_bits << 25) | (seed_bits << 29)
}

/// The `MeshTag` that says a piece's building stands at world height `y` with
/// neutral instance overrides (`0` remains reserved as untagged).
#[must_use]
pub fn base_tag(y: f32) -> u32 {
    pack_instance_tag(Some(y), true, None)
}

/// The height code of a [`MeshTag`] that says the piece sways in the wind and
/// has no height gradient.
///
/// The surface shader reads it in the vertex stage and turns the piece about
/// its mesh origin, which is its joint's pivot, around the mesh's +X, by an
/// angle the vertex's wind weight scales. No height is ever packed to it.
pub const SWAY_TAG_CODE: u32 = 0xffe;

/// The [`MeshTag`] of a swaying piece: the sway code and the root's
/// overrides, with no height.
#[must_use]
pub fn sway_tag(overrides: Option<&AshlarInstanceOverrides>) -> u32 {
    (pack_instance_tag(Some(0.0), true, overrides) & !0xfff) | SWAY_TAG_CODE
}

/// On a piece of a swing joint, which the surface shader sways in the wind.
/// The plugin tags it with [`sway_tag`] in place of a base height.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AshlarSway;

/// Marks a root whose base has been measured from every piece's bounds, so
/// [`tag_bases`] only looks at it again when it moves.
#[derive(Component)]
struct BaseMeasured;

/// The lowest world height of a box under a transform: the centre's height
/// less the most the box's half extents can reach down through the
/// transform's rows.
fn lowest_y(global: &GlobalTransform, aabb: &Aabb) -> f32 {
    let affine = global.affine();
    let m = affine.matrix3;
    let centre = affine.transform_point3a(aabb.center).y;
    let reach = m.x_axis.y.abs() * aabb.half_extents.x
        + m.y_axis.y.abs() * aabb.half_extents.y
        + m.z_axis.y.abs() * aabb.half_extents.z;
    centre - reach
}

/// Tags the pieces of each spawned building and prop with the world height of
/// its base, for the shader's gradient, and only those that draw an
/// [`AntiTilingMaterial`], its terrain twin or a game's own material
/// ([`AshlarCustomSurface`](crate::AshlarCustomSurface)), whose shader may
/// read the tag: a plain `StandardMaterial` prop that moves every frame has no
/// use for the gradient (a held weapon) and is left alone.
///
/// The base is the lowest point of any piece's bounds, not the root's own
/// height: a baked building's frame is not always its ground (a terraced
/// block's pieces can stand tens of metres over its root), and a piece's own
/// origin is its element's placement, a storey up or the middle of a merged
/// group. A root is measured once its pieces all carry bounds (a cooked file
/// records them, an old one has them computed a frame later), and again when
/// it moves.
///
/// The pieces of joint and shard entities ([`AshlarNode`](crate::joints::AshlarNode))
/// are tagged as the root's own are. A joint's pieces count toward the base,
/// a shard's do not, since a shard spawned on the ground would otherwise move
/// the base of a whole building. A swing's pieces ([`AshlarSway`]) take
/// [`sway_tag`] instead.
///
/// An interior piece of a room ([`Side::Interior`](ashlar::Side) and
/// [`ZoneId::Room`](ashlar::ZoneId)) whose room the root's
/// [`AshlarSpaces`](crate::baked::AshlarSpaces) holds is measured from that
/// room's floor instead, the world height of the room's pose. Its gradient and
/// its rising damp then start at the floor it stands on, upstairs as well as
/// down; measured from the building's foot, a room on the first floor was
/// three metres above any damp. It still counts toward the building's lowest
/// point, which every other piece takes.
///
/// A loose thing's root ([`AshlarThing`](crate::things::AshlarThing)) in a
/// room its parent building's spaces declare takes that room's floor for every
/// piece, with its own overrides, so a loose cup and a merged plate on one
/// table weather alike. Outdoors, or in a room the building does not declare,
/// it is measured from its own pieces as any root is.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
#[expect(
    clippy::type_complexity,
    reason = "the root's change ticks and markers on one query"
)]
fn tag_bases(
    mut commands: Commands,
    roots: Query<
        (
            Entity,
            Ref<GlobalTransform>,
            Ref<Children>,
            Option<Ref<AshlarInstanceOverrides>>,
            Option<Ref<crate::baked::AshlarSpaces>>,
            Has<NoHeightGradient>,
            Has<BaseMeasured>,
            Option<(Ref<crate::things::AshlarThing>, &ChildOf)>,
        ),
        (
            With<crate::baked::AshlarBuilding>,
            With<crate::baked::AshlarSpawned>,
        ),
    >,
    // The building a loose thing stands in, for its room's floor.
    homes: Query<(&GlobalTransform, &crate::baked::AshlarSpaces)>,
    meshes: Query<(&GlobalTransform, Option<&Aabb>), With<Mesh3d>>,
    pieces: Query<
        (
            Option<&MeshTag>,
            Has<AshlarSway>,
            Option<&crate::baked::AshlarPiece>,
        ),
        Or<(
            With<MeshMaterial3d<AntiTilingMaterial>>,
            With<MeshMaterial3d<TerrainSplatMaterial>>,
            With<crate::AshlarCustomSurface>,
        )>,
    >,
    nodes: Query<(&Children, Has<crate::fracture::AshlarShard>), With<crate::joints::AshlarNode>>,
) {
    for (root, global, children, overrides, spaces, flat, measured, thing) in &roots {
        let ov_changed = overrides.as_ref().is_some_and(DetectChanges::is_changed);
        let spaces_changed = spaces.as_ref().is_some_and(DetectChanges::is_changed);
        let thing_changed = thing.as_ref().is_some_and(|(thing, _)| thing.is_changed());
        if measured
            && !global.is_changed()
            && !children.is_changed()
            && !ov_changed
            && !spaces_changed
            && !thing_changed
        {
            continue;
        }
        // A loose thing in a room stands on that room's floor, in the
        // building that holds the room.
        let floor = thing.as_ref().and_then(|(thing, parent)| {
            let room = thing.room.as_deref()?;
            let (home, spaces) = homes.get(parent.parent()).ok()?;
            let room = spaces.rooms.iter().find(|declared| declared.id == room)?;
            Some(home.transform_point(room.pose.translation.as_vec3()).y)
        });
        // The root's own pieces, then those of its joints and shards, each
        // with whether it counts toward the base.
        let walked: Vec<(Entity, bool)> =
            children
                .iter()
                .flat_map(|child| {
                    let under = nodes.get(child).ok();
                    std::iter::once((child, true)).chain(under.into_iter().flat_map(
                        |(pieces, shard)| pieces.iter().map(move |piece| (piece, !shard)),
                    ))
                })
                .collect();
        let mut all_bounded = true;
        let mut lowest: Option<f32> = None;
        for &(child, counts) in &walked {
            if !counts {
                continue;
            }
            if let Ok((at, aabb)) = meshes.get(child) {
                let y = if let Some(aabb) = aabb {
                    lowest_y(at, aabb)
                } else {
                    all_bounded = false;
                    at.translation().y
                };
                lowest = Some(lowest.map_or(y, |low| low.min(y)));
            }
        }
        let base = floor.or(lowest).unwrap_or_else(|| global.translation().y);
        let tag = pack_instance_tag(Some(base), !flat, overrides.as_deref());
        let swaying = sway_tag(overrides.as_deref());
        // Each room's floor, as the tag of a piece that stands on it.
        let floors: HashMap<&str, u32> = spaces
            .as_deref()
            .map(|spaces| {
                spaces
                    .rooms
                    .iter()
                    .map(|room| {
                        let corner = room.pose.translation.as_vec3();
                        let floor = global.transform_point(corner).y;
                        let tag = pack_instance_tag(Some(floor), !flat, overrides.as_deref());
                        (room.id.as_str(), tag)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let room_tag = |piece: Option<&crate::baked::AshlarPiece>| {
            let piece = piece.filter(|piece| piece.side == ashlar::Side::Interior)?;
            match &piece.zone {
                ashlar::ZoneId::Room(id) => floors.get(id.as_str()).copied(),
                ashlar::ZoneId::Exterior => None,
            }
        };
        for &(child, _) in &walked {
            if let Ok((have, sways, piece)) = pieces.get(child) {
                let tag = if sways {
                    swaying
                } else {
                    room_tag(piece).unwrap_or(tag)
                };
                if have.is_none_or(|t| t.value != tag) {
                    commands.entity(child).insert(MeshTag::new(tag));
                }
            }
        }
        if all_bounded && !measured {
            commands.entity(root).insert(BaseMeasured);
        }
    }
}

/// Canopy, shrub, fern and reed wind weather for [`AntiTilingMaterial`] meshes
/// carrying 6-bit baked `wind_weight` attributes.
///
/// When present, [`AshlarWind`] drives [`AntiTilingUniform::wind`] directly.
/// When absent and the `strands` feature is enabled,
/// `StrandWind` automatically drives canopy and reed
/// sway in lockstep (`strength * 14.0`, zero when `StrandWind::still()` is active).
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct AshlarWind {
    /// World XZ wind direction (normalised when uploaded; zero vector disables wind).
    pub direction: Vec2,
    /// Peak tip sway amplitude in metres for a full-weight (`1.0`) canopy or reed tip.
    pub strength: f32,
    /// Primary branch and stem sway frequency in Hz.
    pub sway_hertz: f32,
}

impl Default for AshlarWind {
    fn default() -> Self {
        Self {
            direction: Vec2::new(1.0, 0.35),
            strength: 0.168,
            sway_hertz: 0.85,
        }
    }
}

impl AshlarWind {
    /// Zero-displacement wind for deterministic reference captures.
    #[must_use]
    pub fn still() -> Self {
        Self {
            strength: 0.0,
            ..Self::default()
        }
    }

    pub(crate) fn uniform_vec4(self) -> Vec4 {
        let dir = self.direction.try_normalize().unwrap_or(Vec2::ZERO);
        let strength = if dir == Vec2::ZERO {
            0.0
        } else {
            self.strength.max(0.0)
        };
        let fallback = Vec2::new(0.943_858_3, 0.330_350_4);
        let encoded_dir = if dir == Vec2::ZERO { fallback } else { dir };
        Vec4::new(
            encoded_dir.x,
            encoded_dir.y,
            strength,
            self.sway_hertz.max(0.05),
        )
    }
}

#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn drive_surface_wind(
    ashlar_wind: Option<Res<AshlarWind>>,
    #[cfg(feature = "strands")] strand_wind: Option<Res<crate::wind::StrandWind>>,
    mut events: MessageReader<AssetEvent<AntiTilingMaterial>>,
    mut materials: ResMut<Assets<AntiTilingMaterial>>,
) {
    let (target, changed) = if let Some(wind) = ashlar_wind {
        (wind.uniform_vec4(), wind.is_changed())
    } else {
        #[cfg(feature = "strands")]
        {
            if let Some(strand) = strand_wind {
                let mapped = AshlarWind {
                    direction: strand.direction,
                    strength: strand.strength.max(0.0) * 14.0,
                    sway_hertz: (strand.gust_hertz * 0.425).clamp(0.2, 2.5),
                };
                (mapped.uniform_vec4(), strand.is_changed())
            } else {
                (AntiTilingUniform::default().wind, false)
            }
        }
        #[cfg(not(feature = "strands"))]
        {
            (AntiTilingUniform::default().wind, false)
        }
    };

    if changed {
        events.clear();
        for (_, material) in materials.iter_mut() {
            if material.extension.uniform.wind != target {
                material.extension.uniform.wind = target;
            }
        }
        return;
    }

    for event in events.read() {
        if let AssetEvent::Added { id } = event
            && let Some(mut material) = materials.get_mut(*id)
            && material.extension.uniform.wind != target
        {
            material.extension.uniform.wind = target;
        }
    }
}

/// Dynamic scene-wide wetness, standing cavity/relief puddles, and concentric
/// raindrop ripples for [`AntiTilingMaterial`] surfaces and
/// [`WaterProfile`](ashlar::WaterProfile) bodies.
///
/// Defaults to [`AshlarWetness::dry`] so scenes remain completely dry unless
/// weather is configured. Baked `sky_visibility` automatically shelters indoor
/// rooms, porches, eaves and under-bridge vaults from outdoor rain and puddles.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct AshlarWetness {
    /// Overall porous surface dampness in `[0.0, 1.0]` (darkens rough dielectrics
    /// and adds a thin specular water film on exposed outdoor surfaces).
    pub wetness: f32,
    /// Active rainfall intensity in `[0.0, 1.0]` (drives expanding concentric
    /// raindrop ripples on puddles and rivers plus subtle vertical runoff streaks).
    pub rain_intensity: f32,
    /// Standing water puddle coverage on upward-facing outdoor surfaces in `[0.0, 1.0]`,
    /// filling mortar joints and low terrain splat relief before submerging proud stones.
    pub puddle_coverage: f32,
    /// Playback speed multiplier for raindrop ripples and wall runoff (`1.0` = real time).
    pub ripple_speed: f32,
}

impl Default for AshlarWetness {
    fn default() -> Self {
        Self::dry()
    }
}

impl AshlarWetness {
    /// Completely dry clear-weather default.
    #[must_use]
    pub const fn dry() -> Self {
        Self {
            wetness: 0.0,
            rain_intensity: 0.0,
            puddle_coverage: 0.0,
            ripple_speed: 1.0,
        }
    }

    /// Post-shower damp stone and mirror-still courtyard puddles with no active rainfall.
    #[must_use]
    pub const fn post_rain() -> Self {
        Self {
            wetness: 0.80,
            rain_intensity: 0.0,
            puddle_coverage: 0.68,
            ripple_speed: 1.0,
        }
    }

    /// Active rainstorm with soaked masonry, deep puddles and concentric raindrop ripples.
    #[must_use]
    pub const fn rainstorm() -> Self {
        Self {
            wetness: 0.92,
            rain_intensity: 0.88,
            puddle_coverage: 0.80,
            ripple_speed: 1.0,
        }
    }

    pub(crate) fn uniform_vec4(self) -> Vec4 {
        Vec4::new(
            self.wetness.clamp(0.0, 1.0),
            self.rain_intensity.clamp(0.0, 1.0),
            self.puddle_coverage.clamp(0.0, 1.0),
            self.ripple_speed.max(0.0),
        )
    }
}

#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn drive_surface_wetness(
    ashlar_wetness: Option<Res<AshlarWetness>>,
    mut events: MessageReader<AssetEvent<AntiTilingMaterial>>,
    mut materials: ResMut<Assets<AntiTilingMaterial>>,
) {
    let (target, changed) = if let Some(wetness) = ashlar_wetness {
        (wetness.uniform_vec4(), wetness.is_changed())
    } else {
        (AntiTilingUniform::default().weather_wetness, false)
    };

    if changed {
        events.clear();
        for (_, material) in materials.iter_mut() {
            if material.extension.uniform.weather_wetness != target {
                material.extension.uniform.weather_wetness = target;
            }
        }
        return;
    }

    for event in events.read() {
        if let AssetEvent::Added { id } = event
            && let Some(mut material) = materials.get_mut(*id)
            && material.extension.uniform.weather_wetness != target
        {
            material.extension.uniform.weather_wetness = target;
        }
    }
}

/// How lit interiors look: light that has bounced round a room where the sky
/// cannot reach, and how much windows glow from afar. A game writes it for
/// its hour; the default changes nothing.
///
/// The surface shader shuts the sky's light out of a room by the baked sky
/// visibility of each vertex, and Bevy's [`GlobalAmbientLight`] and its
/// screen-space occlusion go out with it, since both act through the same
/// diffuse occlusion. A room lit by one lamp then has nothing soft in it: no
/// light gathers in a corner and no crease is darker than the wall. The
/// bounce puts that term back where the sky is shut out, and only there.
///
/// [`AntiTilingPlugin`] writes it into every [`AntiTilingMaterial`] when it
/// changes, and into a material that arrives later. With no resource the
/// materials keep the default, which is what they are built with.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct AshlarInteriorLight {
    /// Linear RGB, cd/m² (the units of `GlobalAmbientLight::brightness`
    /// times its colour), added to every cooked surface in proportion to how
    /// shut off from the sky it is (`1 - sky gate`), times its albedo and its
    /// occlusion (the bake's short-range AO and, where the camera has it,
    /// SSAO). Zero adds nothing.
    pub bounce: [f32; 3],
    /// Multiplies every glazing's far glow and every interior-mapped pane's
    /// emission: 1 as authored, 0 for none (by day).
    pub window_glow: f32,
    /// Multiplies the scene light an interior-mapped pane's virtual room
    /// receives: 1 as authored, lower by day, when the real room behind clear
    /// glass is lit only by its own lights.
    pub mapped_room_light: f32,
}

impl Default for AshlarInteriorLight {
    fn default() -> Self {
        Self {
            bounce: [0.0; 3],
            window_glow: 1.0,
            mapped_room_light: 1.0,
        }
    }
}

impl AshlarInteriorLight {
    /// The two uniform rows, `interior_light` and `interior_windows`, with
    /// nothing negative in them.
    fn uniform_rows(self) -> (Vec4, Vec4) {
        let [r, g, b] = self.bounce.map(|lane| lane.max(0.0));
        (
            Vec4::new(r, g, b, self.window_glow.max(0.0)),
            Vec4::new(self.mapped_room_light.max(0.0), 0.0, 0.0, 0.0),
        )
    }
}

/// Writes [`AshlarInteriorLight`] into every [`AntiTilingMaterial`] when it
/// changes, and into each one that arrives; the terrain twins follow their
/// sources. With no resource nothing is written.
///
/// Only a material whose rows differ is touched, because a touched material
/// is prepared again on the GPU. A game that writes the same value again, as
/// a system that sets the resource every frame does, costs a look at each
/// material and no upload. A new value is every material prepared once, so a
/// game that moves it with the hour moves it in steps.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn drive_surface_interior_light(
    interior: Option<Res<AshlarInteriorLight>>,
    mut events: MessageReader<AssetEvent<AntiTilingMaterial>>,
    mut materials: ResMut<Assets<AntiTilingMaterial>>,
) {
    let Some(interior) = interior else {
        events.clear();
        return;
    };
    let (light, windows) = interior.uniform_rows();
    let stale = |uniform: &AntiTilingUniform| {
        uniform.interior_light != light || uniform.interior_windows != windows
    };
    if interior.is_changed() {
        events.clear();
        // `iter_mut` would mark every material modified, changed or not.
        let behind: Vec<AssetId<AntiTilingMaterial>> = materials
            .iter()
            .filter(|(_, material)| stale(&material.extension.uniform))
            .map(|(id, _)| id)
            .collect();
        for id in behind {
            if let Some(mut material) = materials.get_mut(id) {
                material.extension.uniform.interior_light = light;
                material.extension.uniform.interior_windows = windows;
            }
        }
        return;
    }
    for event in events.read() {
        if let AssetEvent::Added { id } = event
            && let Some(mut material) = materials.get_mut(*id)
            && stale(&material.extension.uniform)
        {
            material.extension.uniform.interior_light = light;
            material.extension.uniform.interior_windows = windows;
        }
    }
}

/// On a piece drawn through a [`TerrainSplatMaterial`]: the
/// [`AntiTilingMaterial`] it was given, which is still the asset a game edits
/// and the one the twin is kept equal to.
///
/// The handle is strong, so the source lives as long as a piece wears its
/// twin.
#[derive(Component, Clone, Debug)]
pub struct TerrainSplatSource(pub Handle<AntiTilingMaterial>);

/// The twin that draws each terrain [`AntiTilingMaterial`], by the source's id.
///
/// The handles are strong: a twin lives as long as its source does, and is
/// dropped from here when the source is removed or loses its last handle.
#[derive(Resource, Default)]
struct TerrainTwins(HashMap<AssetId<AntiTilingMaterial>, Handle<TerrainSplatMaterial>>);

/// Gives every piece whose [`AntiTilingMaterial`] transmits diffuse light a
/// [`TransmittedShadowReceiver`](bevy::light::TransmittedShadowReceiver).
///
/// Bevy lights the far side of a leaf, or of a hazed pane of stained glass,
/// with every light, and shadows that light only on a mesh that carries the
/// component: without it a leaf deep in a crown, or a window with a wall
/// between it and the sun, is lit from behind as if nothing stood there. The
/// cost is one more shadow lookup a light on those pieces alone.
///
/// A piece is tagged when its material component arrives or changes, and when
/// the asset behind it arrives or is edited into transmitting. The component
/// is never taken away again: a game may have put it there itself, and on a
/// material that does not transmit Bevy does not read it.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
#[expect(
    clippy::type_complexity,
    reason = "the change filter and the disabled allowance on one query"
)]
fn receive_transmitted_shadows(
    mut commands: Commands,
    mut events: MessageReader<AssetEvent<AntiTilingMaterial>>,
    surfaces: Res<Assets<AntiTilingMaterial>>,
    changed: Query<
        (Entity, &MeshMaterial3d<AntiTilingMaterial>),
        (
            Changed<MeshMaterial3d<AntiTilingMaterial>>,
            Without<bevy::light::TransmittedShadowReceiver>,
            Allow<bevy::ecs::entity_disabling::Disabled>,
        ),
    >,
    wearing: Query<
        (Entity, &MeshMaterial3d<AntiTilingMaterial>),
        (
            Without<bevy::light::TransmittedShadowReceiver>,
            Allow<bevy::ecs::entity_disabling::Disabled>,
        ),
    >,
) {
    let transmits = |id: AssetId<AntiTilingMaterial>| {
        surfaces
            .get(id)
            .is_some_and(|surface| surface.base.diffuse_transmission > 0.0)
    };
    let mut edited = Vec::new();
    for event in events.read() {
        if let AssetEvent::Added { id } | AssetEvent::Modified { id } = *event
            && transmits(id)
            && !edited.contains(&id)
        {
            edited.push(id);
        }
    }
    let mut tagged = Vec::new();
    for (entity, material) in &changed {
        if transmits(material.id()) {
            tagged.push(entity);
        }
    }
    if !edited.is_empty() {
        for (entity, material) in &wearing {
            if edited.contains(&material.id()) && !tagged.contains(&entity) {
                tagged.push(entity);
            }
        }
    }
    for entity in tagged {
        commands
            .entity(entity)
            .insert(bevy::light::TransmittedShadowReceiver);
    }
}

/// What [`warn_of_panes_before_tonemapping`] has seen so far.
#[derive(Default)]
struct PaneWatch {
    /// A material that transmits specularly, a stained pane, has arrived.
    pane: bool,
    /// The warning has been logged, and is not logged again.
    warned: bool,
    /// The warning that a camera does not ask for the frame behind a pane has been logged.
    warned_of_no_frame: bool,
}

/// Whether a stained pane is about to be drawn where Bevy loses it: there is
/// a pane, and a 3D camera that is not [`Hdr`](bevy::camera::Hdr).
const fn pane_meets_tonemapping_camera(pane: bool, cameras_without_hdr: usize) -> bool {
    pane && cameras_without_hdr > 0
}

/// Logs once that a stained pane is drawn on a camera without
/// [`Hdr`](bevy::camera::Hdr).
///
/// Such a camera tonemaps in the mesh shader, and Bevy then undoes the
/// tonemapping of each texel it reads through a pane by `length(in) /
/// length(out)`, zero over zero for a black one
/// (`approximate_inverse_tone_mapping` in `bevy_core_pipeline`). The fragment
/// is lost with everything that lit it, so the pane shows black specks
/// wherever the frame behind it holds a zero. The material cannot route round
/// it, since the read is inside Bevy's lighting; the camera can, with `Hdr`.
///
/// A pane is noticed when its material arrives or is edited; after that the
/// system costs one empty-query check a frame until it has warned.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn warn_of_panes_before_tonemapping(
    mut watch: Local<PaneWatch>,
    mut events: MessageReader<AssetEvent<AntiTilingMaterial>>,
    surfaces: Res<Assets<AntiTilingMaterial>>,
    cameras: Query<(), (With<Camera3d>, Without<bevy::camera::Hdr>)>,
    opaque_cameras: Query<(), (With<Camera3d>, Without<bevy::pbr::ScreenSpaceTransmission>)>,
) {
    if watch.warned {
        events.clear();
        return;
    }
    for event in events.read() {
        if let AssetEvent::Added { id } | AssetEvent::Modified { id } = *event
            && surfaces
                .get(id)
                .is_some_and(|surface| surface.base.specular_transmission > 0.0)
        {
            watch.pane = true;
        }
    }
    if watch.pane && !watch.warned_of_no_frame && !opaque_cameras.is_empty() {
        watch.warned_of_no_frame = true;
        tracing::warn!(
            "ashlar: a stained-glass surface is drawn on a camera without \
             `ScreenSpaceTransmission`. Since Bevy 0.20 a camera asks for the frame behind a \
             pane, and without it the pane is drawn with nothing seen through it; add \
             `bevy::pbr::ScreenSpaceTransmission` to the camera."
        );
    }
    if pane_meets_tonemapping_camera(watch.pane, cameras.iter().count()) {
        watch.warned = true;
        tracing::warn!(
            "ashlar: a stained-glass surface is drawn on a camera without `Hdr`. Bevy \
             draws such a pane black wherever the frame behind it is black; add \
             `bevy::camera::Hdr` to the camera."
        );
    }
}

/// Draws every terrain [`AntiTilingMaterial`] as its [`TerrainSplatMaterial`]
/// twin, and keeps the twin equal to its source.
///
/// A piece is rerouted in the frame its material component arrives or
/// changes, before that frame is extracted, so it is never drawn through the
/// wall's pipeline first. A source that is edited has its twin rebuilt from
/// it. A source edited *into* a terrain, or out of being one, which is what a
/// tool reloading a definition does, has the pieces that wear it moved the
/// way the edit went. A routed piece handed a wall's material drops its twin,
/// so it is not drawn as both.
///
/// Every query allows [`Disabled`] pieces. A building's out-of-reach levels,
/// and a streamed cell's pieces, are disabled in `Update` of the frame they
/// spawn, and the change that would route them is stale by the time they are
/// enabled again; a disabled piece is routed with the rest so that it comes
/// back drawn as a terrain.
///
/// [`Disabled`]: bevy::ecs::entity_disabling::Disabled
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
#[expect(
    clippy::too_many_arguments,
    reason = "the two asset stores, the twins between them and the pieces on either side"
)]
#[expect(
    clippy::type_complexity,
    reason = "the change filter and the disabled allowance on one query"
)]
fn route_terrain_surfaces(
    mut commands: Commands,
    mut events: MessageReader<AssetEvent<AntiTilingMaterial>>,
    surfaces: Res<Assets<AntiTilingMaterial>>,
    mut terrains: ResMut<Assets<TerrainSplatMaterial>>,
    mut twins: ResMut<TerrainTwins>,
    changed: Query<
        (Entity, &MeshMaterial3d<AntiTilingMaterial>),
        (
            Changed<MeshMaterial3d<AntiTilingMaterial>>,
            Allow<bevy::ecs::entity_disabling::Disabled>,
        ),
    >,
    wearing: Query<
        (Entity, &MeshMaterial3d<AntiTilingMaterial>),
        Allow<bevy::ecs::entity_disabling::Disabled>,
    >,
    routed: Query<(Entity, &TerrainSplatSource), Allow<bevy::ecs::entity_disabling::Disabled>>,
) {
    let mut became_terrain = Vec::new();
    let mut stopped_being_terrain = Vec::new();
    for event in events.read() {
        match *event {
            // Added as well as modified: a piece may be given a handle before
            // the asset behind it arrives, and is then routed when it does.
            AssetEvent::Added { id } | AssetEvent::Modified { id } => {
                let source = surfaces.get(id).filter(|source| is_terrain_splat(source));
                match (source, twins.0.get(&id)) {
                    (Some(source), Some(twin)) => {
                        if let Some(mut twin) = terrains.get_mut(twin) {
                            *twin = terrain_splat_material(source);
                        }
                    }
                    (Some(_), None) => became_terrain.push(id),
                    (None, Some(_)) => {
                        twins.0.remove(&id);
                        stopped_being_terrain.push(id);
                    }
                    (None, None) => {}
                }
            }
            AssetEvent::Removed { id } | AssetEvent::Unused { id } => {
                twins.0.remove(&id);
            }
            AssetEvent::LoadedWithDependencies { .. } => {}
        }
    }

    // Returns whether the piece was routed.
    let mut route = |entity: Entity, handle: &Handle<AntiTilingMaterial>| {
        let Some(source) = surfaces
            .get(handle)
            .filter(|source| is_terrain_splat(source))
        else {
            return false;
        };
        let twin = twins
            .0
            .entry(handle.id())
            .or_insert_with(|| terrains.add(terrain_splat_material(source)))
            .clone();
        commands
            .entity(entity)
            .remove::<MeshMaterial3d<AntiTilingMaterial>>()
            .insert((MeshMaterial3d(twin), TerrainSplatSource(handle.clone())));
        true
    };
    // A piece that wore a twin and was handed a wall's material keeps only
    // the wall's.
    let mut handed_a_wall = Vec::new();
    for (entity, material) in &changed {
        if !route(entity, &material.0) && routed.contains(entity) {
            handed_a_wall.push(entity);
        }
    }
    if !became_terrain.is_empty() {
        for (entity, material) in &wearing {
            if became_terrain.contains(&material.id()) {
                route(entity, &material.0);
            }
        }
    }
    for entity in handed_a_wall {
        commands
            .entity(entity)
            .remove::<(MeshMaterial3d<TerrainSplatMaterial>, TerrainSplatSource)>();
    }
    if !stopped_being_terrain.is_empty() {
        for (entity, source) in &routed {
            if stopped_being_terrain.contains(&source.0.id()) {
                commands
                    .entity(entity)
                    .remove::<(MeshMaterial3d<TerrainSplatMaterial>, TerrainSplatSource)>()
                    .insert(MeshMaterial3d(source.0.clone()));
            }
        }
    }
}

/// Marks that the base-tagging system is installed, so adding the plugin
/// twice does not run it twice.
#[derive(Resource)]
struct BaseTagging;

/// Teaches an app to draw [`AntiTilingMaterial`] and its terrain twin,
/// [`TerrainSplatMaterial`]: the two material plugins, the shader they share
/// and the system that draws a terrain through the second. The shader is
/// compiled for the [`SurfaceQuality`] in the world, the full one when there
/// is none.
///
/// [`AshlarPlugin`](crate::baked::AshlarPlugin) adds it. A game that uploads
/// buildings itself through [`drawables`](crate::drawables) adds this one.
/// Adding it twice, in either order, is harmless: it is not a unique plugin,
/// and the material plugin under it is added once.
pub struct AntiTilingPlugin;

impl Plugin for AntiTilingPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<MaterialPlugin<AntiTilingMaterial>>() {
            app.add_plugins(MaterialPlugin::<AntiTilingMaterial>::default());
        }
        if !app.is_plugin_added::<MaterialPlugin<TerrainSplatMaterial>>() {
            app.add_plugins(MaterialPlugin::<TerrainSplatMaterial>::default());
        }
        if !app.world().contains_resource::<BaseTagging>() {
            app.insert_resource(BaseTagging)
                .init_resource::<TerrainTwins>()
                .add_systems(
                    Update,
                    (
                        // After the spawn, so a map that lands on the frame a
                        // building's materials are made is seen by both.
                        assemble_pending_splat_arrays.after(crate::baked::spawn_buildings),
                        drive_surface_wind,
                        drive_surface_wetness,
                        drive_surface_interior_light,
                    ),
                )
                .add_systems(
                    PostUpdate,
                    tag_bases.after(bevy::transform::TransformSystems::Propagate),
                )
                // After the frame's asset events, so the extraction that
                // follows prepares a narrowed height map and never sees the
                // format a browser cannot name. No device, no renderer to
                // narrow for.
                .add_systems(
                    PostUpdate,
                    crate::browser::narrow_unorm16_images
                        .after(bevy::asset::AssetEventSystems)
                        .run_if(resource_exists::<bevy::render::renderer::RenderDevice>),
                )
                // `Last`, so that a piece spawned anywhere in the frame, and
                // an asset edited anywhere in it, is seen before the frame is
                // extracted.
                .add_systems(
                    Last,
                    (
                        route_terrain_surfaces,
                        receive_transmitted_shadows,
                        warn_of_panes_before_tonemapping,
                        apply_surface_quality.run_if(resource_changed_or_removed::<SurfaceQuality>),
                    ),
                );
        }
    }

    fn is_unique(&self) -> bool {
        false
    }

    /// The shader is inserted in `finish`, for the impostor's reason:
    /// `Assets<Shader>` is another plugin's, and an app without it has no
    /// renderer to need one.
    fn finish(&self, app: &mut App) {
        let quality = app
            .world()
            .get_resource::<SurfaceQuality>()
            .copied()
            .unwrap_or_default();
        let Some(mut shaders) = app.world_mut().get_resource_mut::<Assets<Shader>>() else {
            return;
        };
        shaders
            .insert(shader_handle().id(), surface_shader(quality))
            .unwrap_or_else(|error| panic!("registering the anti-tiling shader: {error}"));
    }
}

/// How much per-pixel work the surface shader does, for every
/// [`AntiTilingMaterial`] and [`TerrainSplatMaterial`] in the app.
///
/// The stochastic lattice reads each map three times and once more for its
/// mean, and parallax marches the height map up to a dozen times, both on top
/// of the three reads a plain surface makes. On a phone that is fill rate the
/// frame does not have. A setting turned off here is compiled out of the
/// shader, so a surface takes its plain read whatever its material asks for:
/// no texture is bound for it, no uniform carries it, and a game that never
/// inserts the resource draws exactly the full shader.
///
/// Insert it before [`AntiTilingPlugin`] is built to compile the shader that
/// way from the first frame:
///
/// ```no_run
/// use ashlar_bevy::anti_tiling::SurfaceQuality;
/// use bevy::prelude::*;
///
/// App::new()
///     .insert_resource(SurfaceQuality::HANDHELD)
///     .add_plugins((DefaultPlugins, ashlar_bevy::baked::AshlarPlugin::default()));
/// ```
///
/// Changing it later recompiles every surface pipeline once, which is a
/// hitch of a frame or several, so it is a setting for a quality menu and not
/// for a frame-time governor. Removing the resource is the same as setting
/// [`SurfaceQuality::FULL`]. It applies to every view the app draws; the
/// shader has no per-camera switch, because one would cost a binding.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceQuality {
    /// Read the maps through the stochastic lattice where a material asks for
    /// it. Off, the repeat of a tile shows, as it does on a material without
    /// [`AntiTiling`](ashlar::AntiTiling); the macro variation stays.
    pub stochastic: bool,
    /// March the height map where a material has
    /// [`parallax_depth`](ashlar::MaterialDefinition::parallax_depth) and the
    /// camera is close. Off, the relief is the normal map's alone, and the
    /// puddle height that rides on parallax goes with it.
    pub parallax: bool,
}

impl SurfaceQuality {
    /// Everything a material asks for. The default.
    pub const FULL: Self = Self {
        stochastic: true,
        parallax: true,
    };

    /// No lattice and no parallax: a wall is three reads, a terrain layer
    /// four.
    pub const HANDHELD: Self = Self {
        stochastic: false,
        parallax: false,
    };

    /// The shader defs that compile this quality.
    fn shader_defs(self) -> Vec<bevy::shader::ShaderDefVal> {
        let mut defs = Vec::new();
        if !self.stochastic {
            defs.push("ASHLAR_NO_LATTICE".into());
        }
        if !self.parallax {
            defs.push("ASHLAR_NO_PARALLAX".into());
        }
        defs
    }
}

impl Default for SurfaceQuality {
    fn default() -> Self {
        Self::FULL
    }
}

/// The surface shader, compiled for `quality`.
fn surface_shader(quality: SurfaceQuality) -> Shader {
    let mut shader = Shader::from_wesl(WGSL, "ashlar/anti_tiling.wesl");
    shader.shader_defs = quality.shader_defs();
    shader
}

/// Recompile the surface shader when the game changes or removes its
/// [`SurfaceQuality`]; a removed one compiles the full shader.
///
/// The asset is only touched when its defs differ, because touching it at
/// all recompiles every pipeline it is in.
fn apply_surface_quality(
    quality: Option<Res<SurfaceQuality>>,
    shaders: Option<ResMut<Assets<Shader>>>,
) {
    let Some(mut shaders) = shaders else {
        return;
    };
    let quality = quality.map_or(SurfaceQuality::FULL, |quality| *quality);
    let wanted = quality.shader_defs();
    if shaders
        .get(shader_handle().id())
        .is_some_and(|shader| shader.shader_defs == wanted)
    {
        return;
    }
    shaders
        .insert(shader_handle().id(), surface_shader(quality))
        .unwrap_or_else(|error| panic!("recompiling the anti-tiling shader: {error}"));
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    reason = "flags and settings carried into the uniform as exactly the numbers written"
)]
mod tests {
    use super::*;

    fn textured() -> StandardMaterial {
        let map = |index: u128| {
            Some(Handle::<Image>::Uuid(
                Uuid::from_u128(index),
                std::marker::PhantomData,
            ))
        };
        let orm = map(3);
        StandardMaterial {
            base_color_texture: map(1),
            normal_map_texture: map(2),
            metallic_roughness_texture: orm.clone(),
            occlusion_texture: orm,
            emissive_texture: map(4),
            flip_normal_map_y: true,
            uv_transform: bevy::math::Affine2::from_scale(Vec2::splat(0.5)),
            ..default()
        }
    }

    #[test]
    fn the_three_maps_move_to_the_extension_and_the_rest_stays() {
        let material = anti_tile(textured(), &ashlar::AntiTiling::default());
        let base = &material.base;
        assert!(base.base_color_texture.is_none());
        assert!(base.normal_map_texture.is_none());
        assert!(base.metallic_roughness_texture.is_none());
        assert!(base.occlusion_texture.is_none(), "packed with the ORM map");
        assert!(base.emissive_texture.is_some(), "emissive is read plainly");
        let extension = &material.extension;
        assert!(extension.base_color.is_some() && extension.normal.is_some());
        assert!(extension.orm.is_some());
        assert_eq!(extension.uniform.maps, Vec4::ONE);
        // Stochastic, no turns by default, two cells, green flipped.
        assert_eq!(extension.uniform.lattice, Vec4::new(1.0, 0.0, 2.0, 1.0));
        assert_eq!(
            extension.uniform.variation,
            Vec4::new(24.0, 0.12, 0.06, 0.0)
        );
    }

    #[test]
    fn a_separate_occlusion_map_stays_and_turns_need_a_square_repeat() {
        let separate = StandardMaterial {
            occlusion_texture: Some(Handle::Uuid(Uuid::from_u128(9), std::marker::PhantomData)),
            ..textured()
        };
        let turning = ashlar::AntiTiling {
            rotate: true,
            ..ashlar::AntiTiling::default()
        };
        let material = anti_tile(separate, &turning);
        assert!(material.base.occlusion_texture.is_some());
        assert_eq!(material.extension.uniform.maps.w, 0.0);
        assert_eq!(material.extension.uniform.lattice.y, 1.0, "square: turns");

        let oblong = StandardMaterial {
            uv_transform: bevy::math::Affine2::from_scale(Vec2::new(0.5, 0.25)),
            ..textured()
        };
        let material = anti_tile(oblong, &turning);
        assert_eq!(material.extension.uniform.lattice.y, 0.0, "oblong: none");
    }

    #[test]
    fn a_plain_material_binds_no_maps() {
        let material = anti_tile(
            StandardMaterial::default(),
            &ashlar::AntiTiling::macro_only(),
        );
        assert_eq!(material.extension.uniform.maps, Vec4::ZERO);
        assert_eq!(material.extension.uniform.lattice.x, 0.0);
    }

    #[test]
    fn the_shader_has_both_passes_and_the_bindings_the_extensions_declare() {
        assert!(WGSL.contains("@if(PREPASS_PIPELINE"));
        assert_eq!(WGSL.matches("@fragment").count(), 3);
        // 100 is the uniform both share, 101 to 108 the wall's maps and
        // samplers, 109 to 113 the terrain's arrays and their sampler.
        for binding in 100..=113 {
            assert!(
                WGSL.contains(&format!("@binding({binding})")),
                "binding {binding}"
            );
        }
    }

    #[test]
    fn the_shader_asks_the_texture_for_its_level_count() {
        // The lattice's mean colour is the base map's last level, and parallax
        // clamps its level of detail to the height map's chain. Both are asked
        // of the bound texture, so no uniform row can disagree with it.
        for texture in [
            "ashlar_base_color_texture",
            "ashlar_height_texture",
            "ashlar_splat_base_texture",
            "ashlar_splat_height_texture",
        ] {
            assert!(
                WGSL.contains(&format!("textureNumLevels({texture})")),
                "{texture}"
            );
        }
        assert!(!WGSL.contains("flags.y"));
        assert!(!WGSL.contains("flags.z"));
    }

    #[test]
    fn a_surface_quality_compiles_out_what_it_turns_off() {
        assert_eq!(SurfaceQuality::default(), SurfaceQuality::FULL);
        assert_eq!(SurfaceQuality::FULL.shader_defs().len(), 0);
        let names = |quality: SurfaceQuality| -> Vec<String> {
            quality
                .shader_defs()
                .into_iter()
                .map(|def| match def {
                    bevy::shader::ShaderDefVal::Bool(name, _)
                    | bevy::shader::ShaderDefVal::Int(name, _)
                    | bevy::shader::ShaderDefVal::UInt(name, _) => name.into_owned(),
                })
                .collect()
        };
        assert_eq!(
            names(SurfaceQuality::HANDHELD),
            ["ASHLAR_NO_LATTICE", "ASHLAR_NO_PARALLAX"]
        );
        assert_eq!(
            names(SurfaceQuality {
                parallax: false,
                ..SurfaceQuality::FULL
            }),
            ["ASHLAR_NO_PARALLAX"]
        );
        for name in names(SurfaceQuality::HANDHELD) {
            assert!(
                WGSL.contains(&format!("@if({name})")),
                "the shader does not read {name}"
            );
        }
    }

    #[test]
    fn changing_the_surface_quality_recompiles_the_shader_once() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Shader>()
            .insert_resource(SurfaceQuality::FULL)
            .add_systems(
                Update,
                apply_surface_quality.run_if(resource_changed_or_removed::<SurfaceQuality>),
            );
        app.world_mut()
            .resource_mut::<Assets<Shader>>()
            .insert(shader_handle().id(), surface_shader(SurfaceQuality::FULL))
            .expect("inserts the shader");
        let modified = |app: &mut App| {
            app.world_mut()
                .resource_mut::<bevy::ecs::message::Messages<AssetEvent<Shader>>>()
                .drain()
                .filter(|event| matches!(event, AssetEvent::Modified { .. }))
                .count()
        };
        app.update();
        modified(&mut app);
        app.update();
        assert_eq!(modified(&mut app), 0, "the same quality touches nothing");

        *app.world_mut().resource_mut::<SurfaceQuality>() = SurfaceQuality::HANDHELD;
        app.update();
        let defs = &app
            .world()
            .resource::<Assets<Shader>>()
            .get(shader_handle().id())
            .expect("the shader")
            .shader_defs;
        assert_eq!(defs, &SurfaceQuality::HANDHELD.shader_defs());
        app.update();
        assert_eq!(modified(&mut app), 1, "one recompile for one change");

        app.world_mut().remove_resource::<SurfaceQuality>();
        app.update();
        let defs = &app
            .world()
            .resource::<Assets<Shader>>()
            .get(shader_handle().id())
            .expect("the shader")
            .shader_defs;
        assert!(
            defs.is_empty(),
            "a removed quality compiles the full shader"
        );
        app.update();
        assert_eq!(modified(&mut app), 1, "one recompile for the removal");
    }

    fn terrain() -> AntiTilingMaterial {
        let mut material = ashlar_surface(StandardMaterial::default(), None);
        material.extension.uniform.splat_control.x = 1.0;
        material.extension.splat_base_color =
            Some(Handle::Uuid(Uuid::from_u128(21), std::marker::PhantomData));
        material
    }

    fn surface_app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Shader>()
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .add_plugins(AntiTilingPlugin);
        app.finish();
        app.cleanup();
        app
    }

    #[test]
    fn a_terrain_piece_is_drawn_as_its_twin_and_a_wall_as_itself() {
        let mut app = surface_app();
        let (wall, ground) = {
            let mut surfaces = app.world_mut().resource_mut::<Assets<AntiTilingMaterial>>();
            (
                surfaces.add(anti_tile(textured(), &ashlar::AntiTiling::default())),
                surfaces.add(terrain()),
            )
        };
        let wall_piece = app.world_mut().spawn(MeshMaterial3d(wall.clone())).id();
        let ground_pieces = [
            app.world_mut().spawn(MeshMaterial3d(ground.clone())).id(),
            app.world_mut().spawn(MeshMaterial3d(ground.clone())).id(),
        ];
        app.update();

        let world = app.world();
        assert!(
            world
                .entity(wall_piece)
                .contains::<MeshMaterial3d<AntiTilingMaterial>>()
        );
        assert!(
            !world
                .entity(wall_piece)
                .contains::<MeshMaterial3d<TerrainSplatMaterial>>()
        );
        let twins: Vec<_> = ground_pieces
            .iter()
            .map(|piece| {
                let piece = world.entity(*piece);
                assert!(
                    !piece.contains::<MeshMaterial3d<AntiTilingMaterial>>(),
                    "a terrain is not also drawn through the wall's pipeline"
                );
                assert_eq!(
                    piece
                        .get::<TerrainSplatSource>()
                        .map(|source| source.0.id()),
                    Some(ground.id())
                );
                piece
                    .get::<MeshMaterial3d<TerrainSplatMaterial>>()
                    .expect("a terrain piece wears the twin")
                    .0
                    .clone()
            })
            .collect();
        assert_eq!(twins[0], twins[1], "one source, one twin");
        let twin = world
            .resource::<Assets<TerrainSplatMaterial>>()
            .get(&twins[0])
            .expect("the twin is an asset");
        assert_eq!(twin.extension.uniform.splat_control.x, 1.0);
        assert!(twin.extension.base_color.is_some(), "the arrays moved over");
    }

    #[test]
    fn a_twin_follows_its_source_into_and_out_of_being_a_terrain() {
        let mut app = surface_app();
        let ground = app
            .world_mut()
            .resource_mut::<Assets<AntiTilingMaterial>>()
            .add(terrain());
        let piece = app.world_mut().spawn(MeshMaterial3d(ground.clone())).id();
        app.update();
        let twin = app
            .world()
            .get::<MeshMaterial3d<TerrainSplatMaterial>>(piece)
            .expect("routed")
            .0
            .clone();

        // An edit to the source, the way a game tints its shade, reaches the twin.
        app.world_mut()
            .resource_mut::<Assets<AntiTilingMaterial>>()
            .get_mut(&ground)
            .expect("the source")
            .extension
            .uniform
            .shade = Vec4::new(0.5, 0.6, 0.7, 1.0);
        app.update();
        app.update();
        assert_eq!(
            app.world()
                .resource::<Assets<TerrainSplatMaterial>>()
                .get(&twin)
                .expect("the twin")
                .extension
                .uniform
                .shade,
            Vec4::new(0.5, 0.6, 0.7, 1.0)
        );

        // Edited out of being a terrain, the piece is the wall's again.
        app.world_mut()
            .resource_mut::<Assets<AntiTilingMaterial>>()
            .get_mut(&ground)
            .expect("the source")
            .extension
            .uniform
            .splat_control
            .x = 0.0;
        app.update();
        app.update();
        let entity = app.world().entity(piece);
        assert!(!entity.contains::<MeshMaterial3d<TerrainSplatMaterial>>());
        assert!(!entity.contains::<TerrainSplatSource>());
        assert_eq!(
            entity
                .get::<MeshMaterial3d<AntiTilingMaterial>>()
                .map(|material| material.0.id()),
            Some(ground.id())
        );

        // And edited back into one, it is the twin's.
        app.world_mut()
            .resource_mut::<Assets<AntiTilingMaterial>>()
            .get_mut(&ground)
            .expect("the source")
            .extension
            .uniform
            .splat_control
            .x = 1.0;
        app.update();
        app.update();
        assert!(
            app.world()
                .entity(piece)
                .contains::<MeshMaterial3d<TerrainSplatMaterial>>()
        );
    }

    /// Stands in for `hold_levels` and the web demo's streaming: a piece out
    /// of reach is disabled in `Update` of the frame it spawns, before the
    /// router in `Last` sees it.
    #[derive(Component)]
    struct OutOfReach;

    fn hold_out_of_reach(mut commands: Commands, pieces: Query<Entity, Added<OutOfReach>>) {
        for piece in &pieces {
            commands
                .entity(piece)
                .insert(bevy::ecs::entity_disabling::Disabled);
        }
    }

    #[test]
    fn a_terrain_piece_disabled_the_frame_it_spawns_comes_back_as_its_twin() {
        let mut app = surface_app();
        app.add_systems(Update, hold_out_of_reach);
        let ground = app
            .world_mut()
            .resource_mut::<Assets<AntiTilingMaterial>>()
            .add(terrain());
        let far = app
            .world_mut()
            .spawn((MeshMaterial3d(ground.clone()), OutOfReach))
            .id();
        app.update();
        assert!(
            app.world()
                .entity(far)
                .contains::<bevy::ecs::entity_disabling::Disabled>(),
            "the stand-in held the piece"
        );

        app.world_mut()
            .entity_mut(far)
            .remove::<bevy::ecs::entity_disabling::Disabled>();
        app.update();
        let piece = app.world().entity(far);
        assert!(
            !piece.contains::<MeshMaterial3d<AntiTilingMaterial>>(),
            "a terrain is not drawn through the wall's pipeline once it is back"
        );
        assert!(piece.contains::<MeshMaterial3d<TerrainSplatMaterial>>());
        assert_eq!(
            piece
                .get::<TerrainSplatSource>()
                .map(|source| source.0.id()),
            Some(ground.id())
        );
    }

    #[test]
    fn a_disabled_piece_follows_its_source_into_and_out_of_being_a_terrain() {
        let mut app = surface_app();
        let ground = app
            .world_mut()
            .resource_mut::<Assets<AntiTilingMaterial>>()
            .add(terrain());
        let piece = app.world_mut().spawn(MeshMaterial3d(ground.clone())).id();
        app.update();
        app.world_mut()
            .entity_mut(piece)
            .insert(bevy::ecs::entity_disabling::Disabled);

        let set_terrain = |app: &mut App, on: f32| {
            app.world_mut()
                .resource_mut::<Assets<AntiTilingMaterial>>()
                .get_mut(&ground)
                .expect("the source")
                .extension
                .uniform
                .splat_control
                .x = on;
            app.update();
            app.update();
        };
        set_terrain(&mut app, 0.0);
        assert!(
            app.world()
                .entity(piece)
                .contains::<MeshMaterial3d<AntiTilingMaterial>>(),
            "a held piece is moved out with the edit"
        );
        set_terrain(&mut app, 1.0);
        assert!(
            app.world()
                .entity(piece)
                .contains::<MeshMaterial3d<TerrainSplatMaterial>>(),
            "and back in"
        );
    }

    #[test]
    fn a_routed_piece_given_a_walls_material_drops_its_twin() {
        let mut app = surface_app();
        let (ground, wall) = {
            let mut surfaces = app.world_mut().resource_mut::<Assets<AntiTilingMaterial>>();
            (
                surfaces.add(terrain()),
                surfaces.add(anti_tile(textured(), &ashlar::AntiTiling::default())),
            )
        };
        let piece = app.world_mut().spawn(MeshMaterial3d(ground)).id();
        app.update();
        app.world_mut()
            .entity_mut(piece)
            .insert(MeshMaterial3d(wall.clone()));
        app.update();
        let piece = app.world().entity(piece);
        assert_eq!(
            piece
                .get::<MeshMaterial3d<AntiTilingMaterial>>()
                .map(|material| material.0.id()),
            Some(wall.id())
        );
        assert!(
            !piece.contains::<MeshMaterial3d<TerrainSplatMaterial>>(),
            "a piece is not drawn twice, as the wall and as the old terrain"
        );
        assert!(!piece.contains::<TerrainSplatSource>());
    }

    #[test]
    fn water_over_a_splat_keeps_its_own_maps() {
        let mut material = terrain();
        assert!(is_terrain_splat(&material));
        material.extension.uniform.water_optics.w = 1.5;
        assert!(!is_terrain_splat(&material));
    }

    #[test]
    fn only_a_surface_that_passes_light_is_a_thin_leaf() {
        // A window: double-sided, masked and interior-mapped, which is every
        // reason a surface holds no puddles, and none of them makes it a leaf.
        let window = ashlar::MaterialDefinition {
            double_sided: true,
            alpha: ashlar::Alpha::Mask { cutoff: 0.5 },
            interior_mapping: Some(ashlar::InteriorMapping::default()),
            ..ashlar::MaterialDefinition::default()
        };
        let built = ashlar_surface_for(StandardMaterial::default(), &window);
        assert_eq!(built.extension.uniform.surface_polish.z, 0.0, "no puddles");
        assert_eq!(built.extension.uniform.flags.x, 0.0, "and not a leaf");

        let leaf = ashlar::MaterialDefinition {
            double_sided: true,
            alpha: ashlar::Alpha::Mask { cutoff: 0.5 },
            diffuse_transmission: 0.4,
            ..ashlar::MaterialDefinition::default()
        };
        let built = ashlar_surface_for(StandardMaterial::default(), &leaf);
        assert_eq!(built.extension.uniform.flags.x, 1.0);
        assert!(
            WGSL.contains("flags.x)) & ASHLAR_FLAG_THIN_LEAF"),
            "the shader reads the flag"
        );
        assert_eq!(
            WGSL.matches("surface_polish.z").count(),
            1,
            "the puddle response is read for puddles and nothing else"
        );
    }

    #[test]
    fn a_terrain_without_height_maps_stacks_a_height_array_any_device_has() {
        let stacked = stack_splat_array_image([None; 4], HEIGHT_FALLBACK.0, &HEIGHT_FALLBACK.1);
        assert_eq!(stacked.texture_descriptor.format, TextureFormat::R8Unorm);
        assert_eq!(stacked.texture_descriptor.size.depth_or_array_layers, 4);
        assert_eq!(stacked.data.as_deref().map(<[u8]>::len), Some(4 * 16));
    }

    #[test]
    fn the_plugin_builds_headless_and_registers_the_shader() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Shader>()
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .add_plugins((AntiTilingPlugin, AntiTilingPlugin));
        app.finish();
        app.cleanup();
        assert!(
            app.world()
                .resource::<Assets<Shader>>()
                .contains(shader_handle().id())
        );
        let material = app
            .world_mut()
            .resource_mut::<Assets<AntiTilingMaterial>>()
            .add(anti_tile(textured(), &ashlar::AntiTiling::default()));
        app.update();
        assert!(
            app.world()
                .resource::<Assets<AntiTilingMaterial>>()
                .contains(&material)
        );
    }

    #[test]
    fn water_micro_detail_and_translucency_populate_extension_uniforms() {
        let water_def = ashlar::MaterialDefinition {
            roughness: 0.06,
            water: Some(ashlar::WaterProfile {
                deep_color: [0.01, 0.04, 0.06],
                clarity: 1.9,
                wave_amplitude: 0.45,
                wave_speed: 1.25,
                flow_direction: [3.0, 4.0],
                foam_strength: 0.75,
                ..ashlar::WaterProfile::default()
            }),
            ..ashlar::MaterialDefinition::default()
        };
        let built_water = ashlar_surface_for(StandardMaterial::default(), &water_def);
        assert_eq!(built_water.base.alpha_mode, AlphaMode::Blend);
        assert_eq!(built_water.base.metallic, 0.0);
        assert_eq!(
            built_water.extension.uniform.water_optics,
            Vec4::new(0.01, 0.04, 0.06, 1.9)
        );
        assert!(
            (built_water.extension.uniform.water_waves.x - 0.6).abs() < 1e-5
                && (built_water.extension.uniform.water_waves.y - 0.8).abs() < 1e-5
        );
        assert_eq!(built_water.extension.uniform.water_waves.z, 0.45);
        assert_eq!(built_water.extension.uniform.water_waves.w, 0.75);
        assert_eq!(built_water.extension.uniform.smart_extra.w, 1.25);

        let leaf_def = ashlar::MaterialDefinition {
            diffuse_transmission: 0.42,
            smart: Some(ashlar::SmartProfile {
                tint_variation: 0.15,
                micro_detail: 0.36,
                ..ashlar::SmartProfile::default()
            }),
            ..ashlar::MaterialDefinition::default()
        };
        let built_leaf = ashlar_surface_for(StandardMaterial::default(), &leaf_def);
        assert_eq!(built_leaf.base.thickness, LEAF_REACH_METRES);
        assert_eq!(
            built_leaf.extension.uniform.smart_extra,
            Vec4::new(0.15, 0.36, 0.42, 0.0)
        );
    }

    #[test]
    fn parallax_height_binds_only_when_depth_and_map_are_present() {
        let height_handle = Handle::<Image>::Uuid(Uuid::from_u128(77), std::marker::PhantomData);
        let pom_def = ashlar::MaterialDefinition {
            parallax_depth: 0.024,
            anti_tiling: Some(ashlar::AntiTiling::default()),
            ..ashlar::MaterialDefinition::default()
        };
        let with_map = ashlar_surface_with_height(textured(), &pom_def, Some(height_handle));
        assert!(with_map.extension.height.is_some());
        assert_eq!(with_map.extension.uniform.variation.w, 0.024);

        let without_map = ashlar_surface_with_height(textured(), &pom_def, None);
        assert!(without_map.extension.height.is_none());
        assert_eq!(without_map.extension.uniform.variation.w, 0.0);
    }

    #[test]
    fn ashlar_wind_drives_existing_and_newly_added_materials() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Shader>()
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .insert_resource(AshlarWind {
                direction: Vec2::new(0.0, 1.0),
                strength: 0.32,
                sway_hertz: 1.1,
            })
            .add_plugins(AntiTilingPlugin);
        app.finish();
        app.cleanup();

        let mat = app
            .world_mut()
            .resource_mut::<Assets<AntiTilingMaterial>>()
            .add(anti_tile(textured(), &ashlar::AntiTiling::default()));
        app.update();

        let got = app
            .world()
            .resource::<Assets<AntiTilingMaterial>>()
            .get(&mat)
            .expect("material present")
            .extension
            .uniform
            .wind;
        assert_eq!(got, Vec4::new(0.0, 1.0, 0.32, 1.1));

        *app.world_mut().resource_mut::<AshlarWind>() = AshlarWind::still();
        app.update();
        let still = app
            .world()
            .resource::<Assets<AntiTilingMaterial>>()
            .get(&mat)
            .expect("material present")
            .extension
            .uniform
            .wind;
        assert_eq!(still.z, 0.0);
    }

    #[test]
    fn stack_splat_array_image_stacks_matching_and_plain_layers_into_d2_array() {
        let make_layer = |byte: u8| {
            Image::new(
                Extent3d {
                    width: 8,
                    height: 8,
                    depth_or_array_layers: 1,
                },
                TextureDimension::D2,
                vec![byte; 8 * 8 * 4],
                TextureFormat::Rgba8UnormSrgb,
                RenderAssetUsages::default(),
            )
        };
        let l0 = make_layer(40);
        let l2 = make_layer(160);
        let l3 = make_layer(220);
        let stacked = stack_splat_array_image(
            [Some(&l0), None, Some(&l2), Some(&l3)],
            TextureFormat::Rgba8UnormSrgb,
            &[255, 255, 255, 255],
        );
        assert_eq!(stacked.texture_descriptor.size.width, 8);
        assert_eq!(stacked.texture_descriptor.size.height, 8);
        assert_eq!(stacked.texture_descriptor.size.depth_or_array_layers, 4);
        assert_eq!(
            stacked
                .texture_view_descriptor
                .as_ref()
                .and_then(|d| d.dimension),
            Some(TextureViewDimension::D2Array)
        );
        let bytes = stacked.data.as_deref().expect("stacked bytes");
        assert_eq!(bytes.len(), 4 * 8 * 8 * 4);
        assert_eq!(bytes[0], 40);
        assert_eq!(bytes[2 * 8 * 8 * 4], 160);
        assert_eq!(bytes[3 * 8 * 8 * 4], 220);
    }

    /// A height map narrowed on an earlier frame beside one that is still
    /// `R16Unorm`: both stack as `R16Float`, each with its own texels, and
    /// neither is padded with the other's first texel.
    #[test]
    fn a_narrowed_height_layer_stacks_beside_one_still_unorm() {
        let layer = |format: TextureFormat, texels: [u16; 4]| {
            Image::new(
                Extent3d {
                    width: 2,
                    height: 2,
                    depth_or_array_layers: 1,
                },
                TextureDimension::D2,
                texels
                    .iter()
                    .flat_map(|texel| texel.to_le_bytes())
                    .collect(),
                format,
                RenderAssetUsages::default(),
            )
        };
        let half = |value: f32| half::f16::from_f32(value).to_bits();
        let narrowed = layer(
            TextureFormat::R16Float,
            [half(0.0), half(0.25), half(0.5), half(1.0)],
        );
        let unorm = layer(
            TextureFormat::R16Unorm,
            [u16::MAX, 0, u16::MAX / 2, u16::MAX],
        );
        let stacked = stack_splat_array_image(
            [Some(&narrowed), Some(&unorm), None, None],
            TextureFormat::R8Unorm,
            &[128],
        );
        assert_eq!(stacked.texture_descriptor.format, TextureFormat::R16Float);
        let texels: Vec<f32> = stacked
            .data
            .as_deref()
            .expect("stacked bytes")
            .as_chunks::<2>()
            .0
            .iter()
            .map(|texel| half::f16::from_le_bytes(*texel).to_f32())
            .collect();
        assert_eq!(texels.len(), 4 * 4);
        assert_eq!(texels[..4], [0.0, 0.25, 0.5, 1.0]);
        assert_eq!(texels[4], 1.0);
        assert_eq!(texels[5], 0.0);
        assert!((texels[6] - 0.5).abs() < 1.0 / 2048.0, "{}", texels[6]);
        assert_eq!(texels[7], 1.0);
    }

    #[test]
    fn subsurface_horizon_occlusion_and_wetness_populate_and_drive_uniforms() {
        let snow_def = ashlar::MaterialDefinition {
            subsurface: Some(ashlar::SubsurfaceProfile {
                color: [0.55, 0.85, 1.25],
                strength: 0.58,
                distortion: 0.42,
                power: 3.6,
            }),
            horizon_occlusion: Some(1.35),
            ..ashlar::MaterialDefinition::default()
        };
        let built = ashlar_surface_for(textured(), &snow_def);
        assert_eq!(
            built.extension.uniform.subsurface,
            Vec4::new(0.55, 0.85, 1.25, 0.42)
        );
        assert_eq!(
            built.extension.uniform.surface_polish,
            Vec4::new(0.0, 1.35, 1.0, 0.58),
            "the profile's power is the exponent of a lobe the shader does not draw"
        );

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Shader>()
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .insert_resource(AshlarWetness::rainstorm())
            .add_plugins(AntiTilingPlugin);
        app.finish();
        app.cleanup();

        let mat_handle = app
            .world_mut()
            .resource_mut::<Assets<AntiTilingMaterial>>()
            .add(built);
        app.update();

        let wet = app
            .world()
            .resource::<Assets<AntiTilingMaterial>>()
            .get(&mat_handle)
            .expect("material present")
            .extension
            .uniform
            .weather_wetness;
        assert_eq!(wet, Vec4::new(0.92, 0.88, 0.80, 1.0));
    }

    #[test]
    fn the_lobes_bevy_has_go_onto_the_base_and_the_rest_to_the_uniform() {
        let hero_def = ashlar::MaterialDefinition {
            clearcoat: Some(ashlar::ClearcoatProfile {
                strength: 0.88,
                roughness: 0.06,
            }),
            anisotropy: Some(ashlar::AnisotropyProfile {
                strength: 0.78,
                rotation: 1.57,
            }),
            sheen: Some(ashlar::SheenProfile {
                color: [0.42, 0.30, 0.14],
                roughness: 0.48,
            }),
            ..ashlar::MaterialDefinition::default()
        };
        let built = ashlar_surface_for(textured(), &hero_def);
        assert_eq!(built.base.clearcoat, 0.88);
        assert_eq!(built.base.clearcoat_perceptual_roughness, 0.06);
        assert_eq!(built.base.anisotropy_strength, 0.78);
        assert_eq!(built.base.anisotropy_rotation, 1.57);
        assert_eq!(
            built.extension.uniform.lobe_sheen,
            Vec4::new(0.42, 0.30, 0.14, 0.48)
        );
        assert_eq!(built.extension.uniform.surface_polish.z, 0.0);
        assert_eq!(built.base.specular_transmission, 0.0);
        assert_eq!(built.extension.uniform.lobe_glass.x, 0.0, "not a pane");

        let glass_def = ashlar::MaterialDefinition {
            stained_glass: Some(ashlar::StainedGlassProfile {
                transmission: 0.86,
                thickness: 0.72,
                ior: 1.52,
                glow: 0.50,
            }),
            ..ashlar::MaterialDefinition::default()
        };
        let glass = ashlar_surface_for(
            StandardMaterial {
                alpha_mode: AlphaMode::Blend,
                ..textured()
            },
            &glass_def,
        );
        // A third of what passes is haze (0.5 / 1.5), the rest is seen through.
        let seen_through = 0.86 * (1.0 - 0.5 / 1.5);
        assert!((glass.base.specular_transmission - seen_through).abs() < 1e-6);
        let haze = (1.0 - glass.base.specular_transmission) * glass.base.diffuse_transmission;
        assert!((haze - 0.86 * 0.5 / 1.5).abs() < 1e-6);
        assert_eq!(glass.base.ior, 1.52);
        assert_eq!(glass.base.thickness, STAINED_GLASS_METRES);
        assert_eq!(
            glass.extension.uniform.lobe_glass,
            Vec4::new(1.0, 0.72, 0.0, 0.0)
        );
        assert_eq!(
            glass.base.alpha_mode,
            AlphaMode::Opaque,
            "a pane is drawn in the pass that reads the frame behind it, which a blend is not"
        );
        assert_eq!(glass.extension.uniform.surface_polish.y, 0.0);
        assert_eq!(glass.extension.uniform.surface_polish.z, 0.0);
        assert_eq!(glass.extension.uniform.flags.x, 0.0, "and it is not a leaf");
    }

    #[test]
    fn a_negative_anisotropy_is_the_same_stretch_a_quarter_turn_round() {
        let (strength, rotation) = bevy_anisotropy(ashlar::AnisotropyProfile {
            strength: -0.7,
            rotation: 0.45,
        });
        assert_eq!(strength, 0.7);
        assert!((rotation - (0.45 + std::f32::consts::FRAC_PI_2)).abs() < 1e-6);
        assert_eq!(
            bevy_anisotropy(ashlar::AnisotropyProfile {
                strength: 0.7,
                rotation: 0.45,
            }),
            (0.7, 0.45)
        );
    }

    #[test]
    fn a_stained_pane_gives_away_no_more_light_than_enters_it() {
        for transmission in [0.0, 0.3, 0.84, 1.0] {
            for glow in [0.0, 0.38, 1.45, 4.0] {
                let (specular, diffuse) =
                    stained_glass_transmission(&ashlar::StainedGlassProfile {
                        transmission,
                        glow,
                        ..ashlar::StainedGlassProfile::default()
                    });
                assert!((0.0..=1.0).contains(&specular), "{transmission} {glow}");
                assert!((0.0..=1.0).contains(&diffuse), "{transmission} {glow}");
                // Bevy's split: seen through, then of the rest the haze, then
                // of the rest what is reflected diffusely.
                let passed = specular + (1.0 - specular) * diffuse;
                assert!(
                    (passed - transmission).abs() < 1e-5,
                    "{passed} passes a pane that transmits {transmission} at glow {glow}"
                );
            }
        }
        let (clear, haze) = stained_glass_transmission(&ashlar::StainedGlassProfile {
            transmission: 0.8,
            glow: 0.0,
            ..ashlar::StainedGlassProfile::default()
        });
        assert_eq!((clear, haze), (0.8, 0.0), "no glow is clear glass");
    }

    #[test]
    fn a_leaf_transmits_through_bevy_and_takes_no_wrap_scatter() {
        let leaf = ashlar::MaterialDefinition {
            double_sided: true,
            diffuse_transmission: 0.4,
            ..ashlar::MaterialDefinition::default()
        };
        let built = ashlar_surface_for(StandardMaterial::default(), &leaf);
        assert_eq!(built.base.diffuse_transmission, 0.4);
        assert_eq!(
            built.extension.uniform.surface_polish.w, 0.0,
            "light through a leaf is not drawn a second time as scatter"
        );
        // The leaf library's definitions carry a profile beside their
        // transmission. It is not drawn: the sheet's scatter is the light
        // Bevy passes through it.
        let profiled = ashlar::MaterialDefinition {
            subsurface: Some(ashlar::SubsurfaceProfile::default()),
            ..leaf
        };
        let built = ashlar_surface_for(StandardMaterial::default(), &profiled);
        assert_eq!(built.extension.uniform.surface_polish.w, 0.0);
        assert_eq!(built.extension.uniform.subsurface, Vec4::ZERO);
        assert!(
            WGSL.contains("surface_polish.w > 0.0 && !is_water && !is_thin_leaf"),
            "the shader holds the same rule by the leaf's flag"
        );
        // The same profile on a surface that is not a sheet is drawn.
        let solid = ashlar::MaterialDefinition {
            diffuse_transmission: 0.0,
            ..profiled
        };
        let built = ashlar_surface_for(StandardMaterial::default(), &solid);
        assert_eq!(built.extension.uniform.surface_polish.w, 0.45);
    }

    #[test]
    fn a_pane_is_warned_of_only_before_a_camera_that_tonemaps_in_the_mesh_shader() {
        assert!(pane_meets_tonemapping_camera(true, 1));
        assert!(
            !pane_meets_tonemapping_camera(true, 0),
            "every camera is HDR"
        );
        assert!(!pane_meets_tonemapping_camera(false, 3), "no pane");
    }

    #[test]
    fn water_takes_none_of_the_lobes() {
        let water = ashlar::MaterialDefinition {
            water: Some(ashlar::WaterProfile::default()),
            clearcoat: Some(ashlar::ClearcoatProfile::default()),
            anisotropy: Some(ashlar::AnisotropyProfile::default()),
            sheen: Some(ashlar::SheenProfile::default()),
            stained_glass: Some(ashlar::StainedGlassProfile::default()),
            ..ashlar::MaterialDefinition::default()
        };
        let built = ashlar_surface_for(StandardMaterial::default(), &water);
        assert_eq!(built.base.clearcoat, 0.0);
        assert_eq!(built.base.anisotropy_strength, 0.0);
        assert_eq!(built.base.specular_transmission, 0.0);
        assert_eq!(built.extension.uniform.lobe_sheen.truncate(), Vec3::ZERO);
        assert_eq!(built.extension.uniform.lobe_glass.x, 0.0);
        assert_eq!(built.base.alpha_mode, AlphaMode::Blend);
    }

    #[test]
    fn the_shader_hands_bevy_its_lobes_and_keeps_two() {
        for gone in [
            "lobe_coat_aniso",
            "ashlar_d_ggx",
            "ashlar_v_smith_ggx_aniso",
            "light_probes",
        ] {
            assert!(
                !WGSL.contains(gone),
                "`{gone}` is a lobe, or a stand-in for an environment, that Bevy draws"
            );
        }
        for kept in [
            "pbr_input.clearcoat_N = geom_n",
            "pbr_input.anisotropy_T = aniso_t",
            "pbr_input.material.specular_transmission *= glass_pane",
            "pbr_input.material.diffuse_transmission *= glass_pane",
            "fn ashlar_sheen_lobe(",
            "environment_map::environment_map_light(",
        ] {
            assert!(WGSL.contains(kept), "the shader has `{kept}`");
        }
        assert_eq!(
            WGSL.matches("fetch_directional_shadow(").count(),
            2,
            "one shadow lookup for the sheen and one for the wrap scatter"
        );
        for local in ["fetch_point_shadow(", "fetch_spot_shadow("] {
            assert_eq!(
                WGSL.matches(local).count(),
                1,
                "the sheen's lookup of a point or spot light's shadow, and no other"
            );
        }
        let [a, b, c, d] = SHEEN_ALBEDO_FIT;
        assert!(
            WGSL.contains(&format!(
                "const ASHLAR_SHEEN_FIT: vec4<f32> = vec4<f32>({a}, {b}, {c}, {d});"
            )),
            "the shader's fit is the one this file tests"
        );
        assert!(WGSL.contains(&format!(
            "const ASHLAR_SHEEN_MIN_ROUGHNESS: f32 = {SHEEN_MIN_ROUGHNESS};"
        )));
    }

    /// The shader's `ashlar_sheen_lobe`, in the same arithmetic.
    ///
    /// The three cosines are of the normal with the light, the view and the
    /// half vector between them.
    fn sheen_lobe(to_light: f64, to_view: f64, to_half: f64, roughness: f64) -> f64 {
        let inv_alpha = 1.0 / (roughness * roughness);
        let sine_squared = (1.0 - to_half * to_half).max(1e-5);
        let distribution =
            (2.0 + inv_alpha) * sine_squared.powf(0.5 * inv_alpha) / std::f64::consts::TAU;
        let visibility = 1.0 / (4.0 * (to_light + to_view - to_light * to_view)).max(1e-4);
        distribution * visibility
    }

    /// The share of the light from the view direction that the sheen lobe
    /// returns over the hemisphere, by the midpoint rule.
    fn sheen_albedo(to_view: f64, roughness: f64) -> f64 {
        const STEPS: u32 = 160;
        let view = [(1.0 - to_view * to_view).max(0.0).sqrt(), 0.0, to_view];
        let (d_theta, d_phi) = (
            std::f64::consts::FRAC_PI_2 / f64::from(STEPS),
            std::f64::consts::TAU / f64::from(2 * STEPS),
        );
        let mut sum = 0.0;
        for i in 0..STEPS {
            let theta = (f64::from(i) + 0.5) * d_theta;
            for j in 0..2 * STEPS {
                let phi = (f64::from(j) + 0.5) * d_phi;
                let light = [
                    theta.sin() * phi.cos(),
                    theta.sin() * phi.sin(),
                    theta.cos(),
                ];
                let half = [light[0] + view[0], light[1] + view[1], light[2] + view[2]];
                let length = (half[0] * half[0] + half[1] * half[1] + half[2] * half[2]).sqrt();
                let to_half = (half[2] / length).clamp(0.0, 1.0);
                sum += sheen_lobe(light[2], to_view, to_half, roughness) * light[2] * theta.sin();
            }
        }
        sum * d_theta * d_phi
    }

    #[test]
    fn the_sheen_fit_is_nowhere_under_the_lobes_albedo() {
        let [a, b, c, d] = SHEEN_ALBEDO_FIT.map(f64::from);
        let mut loosest = 0.0_f64;
        for r in 0..=16 {
            let roughness = f64::from(SHEEN_MIN_ROUGHNESS)
                + (1.0 - f64::from(SHEEN_MIN_ROUGHNESS)) * f64::from(r) / 16.0;
            for v in 0..=20 {
                let to_view = (f64::from(v) / 20.0).max(0.005);
                let bound = (a + b / roughness - to_view * (c + d / roughness)).exp();
                let albedo = sheen_albedo(to_view, roughness);
                assert!(
                    bound >= albedo,
                    "at roughness {roughness:.2} and cosine {to_view:.3} the lobe returns \
                     {albedo:.4} of the light and the fit says {bound:.4}"
                );
                loosest = loosest.max(bound.min(1.0) - albedo.min(1.0));
            }
        }
        // How much darker than it need be the surface under a sheen can be:
        // at worst a quarter, at a grazing view of the finest sheen.
        assert!(
            loosest < 0.25,
            "the fit is {loosest:.3} over the albedo somewhere"
        );
    }

    #[test]
    fn a_piece_that_transmits_light_receives_shadows_on_it() {
        use bevy::light::TransmittedShadowReceiver;
        let mut app = surface_app();
        let leaf_definition = ashlar::MaterialDefinition {
            double_sided: true,
            diffuse_transmission: 0.4,
            ..ashlar::MaterialDefinition::default()
        };
        let (wall, leaf) = {
            let mut surfaces = app.world_mut().resource_mut::<Assets<AntiTilingMaterial>>();
            (
                surfaces.add(anti_tile(textured(), &ashlar::AntiTiling::default())),
                surfaces.add(ashlar_surface_for(
                    StandardMaterial::default(),
                    &leaf_definition,
                )),
            )
        };
        let wall_piece = app.world_mut().spawn(MeshMaterial3d(wall.clone())).id();
        let leaf_piece = app.world_mut().spawn(MeshMaterial3d(leaf)).id();
        let late_piece = app.world_mut().spawn(MeshMaterial3d(wall.clone())).id();
        app.update();
        assert!(
            app.world()
                .entity(leaf_piece)
                .contains::<TransmittedShadowReceiver>()
        );
        assert!(
            !app.world()
                .entity(wall_piece)
                .contains::<TransmittedShadowReceiver>(),
            "a wall pays for no second shadow lookup"
        );

        // A material edited into transmitting tags the pieces that wear it.
        app.world_mut()
            .resource_mut::<Assets<AntiTilingMaterial>>()
            .get_mut(&wall)
            .expect("the wall's material")
            .base
            .diffuse_transmission = 0.3;
        app.update();
        app.update();
        for piece in [wall_piece, late_piece] {
            assert!(
                app.world()
                    .entity(piece)
                    .contains::<TransmittedShadowReceiver>()
            );
        }
    }

    /// The two interior rows of `material`.
    fn interior_rows(app: &App, material: &Handle<AntiTilingMaterial>) -> (Vec4, Vec4) {
        let uniform = app
            .world()
            .resource::<Assets<AntiTilingMaterial>>()
            .get(material)
            .expect("material present")
            .extension
            .uniform;
        (uniform.interior_light, uniform.interior_windows)
    }

    #[test]
    fn interior_light_defaults_change_nothing() {
        let neutral = (Vec4::new(0.0, 0.0, 0.0, 1.0), Vec4::new(1.0, 0.0, 0.0, 0.0));
        let uniform = AntiTilingUniform::default();
        assert_eq!((uniform.interior_light, uniform.interior_windows), neutral);
        assert_eq!(
            AshlarInteriorLight::default().uniform_rows(),
            neutral,
            "the resource's default is the uniform's"
        );
        let built = ashlar_surface_for(textured(), &ashlar::MaterialDefinition::default());
        assert_eq!(
            (
                built.extension.uniform.interior_light,
                built.extension.uniform.interior_windows
            ),
            neutral
        );

        // With no resource, the plugin writes nothing over them.
        let mut app = surface_app();
        let material = app
            .world_mut()
            .resource_mut::<Assets<AntiTilingMaterial>>()
            .add(built);
        app.update();
        app.update();
        assert_eq!(interior_rows(&app, &material), neutral);
    }

    #[test]
    fn the_interior_light_reaches_every_surface_material() {
        let mut app = surface_app();
        let (wall, ground) = {
            let mut surfaces = app.world_mut().resource_mut::<Assets<AntiTilingMaterial>>();
            (
                surfaces.add(anti_tile(textured(), &ashlar::AntiTiling::default())),
                surfaces.add(terrain()),
            )
        };
        app.update();
        let evening = AshlarInteriorLight {
            bounce: [16.0, 6.4, 1.5],
            window_glow: 1.0,
            mapped_room_light: 1.0,
        };
        app.insert_resource(evening);
        app.update();
        let lit = (
            Vec4::new(16.0, 6.4, 1.5, 1.0),
            Vec4::new(1.0, 0.0, 0.0, 0.0),
        );
        for material in [&wall, &ground] {
            assert_eq!(interior_rows(&app, material), lit);
        }

        // A change of hour reaches the materials already there...
        let noon = AshlarInteriorLight {
            bounce: [50.0, 35.4, 24.5],
            window_glow: 0.0,
            mapped_room_light: 0.2,
        };
        *app.world_mut().resource_mut::<AshlarInteriorLight>() = noon;
        app.update();
        let day = (
            Vec4::new(50.0, 35.4, 24.5, 0.0),
            Vec4::new(0.2, 0.0, 0.0, 0.0),
        );
        for material in [&wall, &ground] {
            assert_eq!(interior_rows(&app, material), day);
        }

        // The same hour written again prepares nothing again.
        app.update();
        app.world_mut()
            .resource_mut::<bevy::ecs::message::Messages<AssetEvent<AntiTilingMaterial>>>()
            .clear();
        *app.world_mut().resource_mut::<AshlarInteriorLight>() = noon;
        app.update();
        let touched = app
            .world_mut()
            .resource_mut::<bevy::ecs::message::Messages<AssetEvent<AntiTilingMaterial>>>()
            .drain()
            .filter(|event| matches!(event, AssetEvent::Modified { .. }))
            .count();
        assert_eq!(touched, 0, "an unchanged value touched {touched} materials");

        // ...and a material added afterwards takes it on arrival.
        let late = app
            .world_mut()
            .resource_mut::<Assets<AntiTilingMaterial>>()
            .add(ashlar_surface(StandardMaterial::default(), None));
        // The asset's `Added` is sent at the end of the frame it lands in,
        // and read in the next.
        app.update();
        app.update();
        assert_eq!(interior_rows(&app, &late), day);

        // A terrain's twin draws what its source holds.
        let piece = app.world_mut().spawn(MeshMaterial3d(ground.clone())).id();
        app.update();
        app.update();
        let twin = app
            .world()
            .get::<MeshMaterial3d<TerrainSplatMaterial>>(piece)
            .expect("routed")
            .0
            .clone();
        let twin = app
            .world()
            .resource::<Assets<TerrainSplatMaterial>>()
            .get(&twin)
            .expect("the twin")
            .extension
            .uniform;
        assert_eq!((twin.interior_light, twin.interior_windows), day);
    }

    /// The height a [`MeshTag`] says its piece is measured from.
    fn decoded_base(tag: u32) -> f32 {
        let code = tag & 0xfff;
        assert!(
            (1..=4093).contains(&code),
            "the tag {tag:#x} carries no height"
        );
        #[expect(
            clippy::cast_precision_loss,
            reason = "a twelve-bit code, which f32 holds exactly"
        )]
        let code = code as f32;
        (code - 1024.0) / 8.0
    }

    #[test]
    fn interior_pieces_take_their_room_s_floor_as_their_base() {
        use crate::baked::{AshlarBuilding, AshlarPiece, AshlarSpaces, AshlarSpawned};
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            bevy::transform::TransformPlugin,
        ))
        .init_asset::<Shader>()
        .init_asset::<Image>()
        .init_asset::<Mesh>()
        .init_asset::<StandardMaterial>()
        .init_asset::<crate::baked::BakedBuildingAsset>()
        .init_asset::<crate::baked::MaterialLibraryAsset>()
        .add_plugins(AntiTilingPlugin);
        app.finish();
        app.cleanup();
        let material = app
            .world_mut()
            .resource_mut::<Assets<AntiTilingMaterial>>()
            .add(anti_tile(textured(), &ashlar::AntiTiling::default()));
        let declared = |id: &str, y: f64| {
            let mut declared = ashlar::Room::new(id, [4.0, 2.8, 4.0]);
            declared.pose.translation = bevy::math::DVec3::new(0.0, y, 0.0);
            declared
        };
        let spaces = AshlarSpaces {
            rooms: vec![declared("hall", 0.0), declared("bedroom", 3.0)],
            portals: Vec::new(),
        };
        // The root stands two metres up: the room's floor is a height in the
        // building's frame and is taken into the world as the pieces are.
        let root = app
            .world_mut()
            .spawn((
                AshlarBuilding {
                    building: Handle::default(),
                    materials: Handle::default(),
                },
                AshlarSpawned,
                spaces,
                Transform::from_xyz(0.0, 2.0, 0.0),
            ))
            .id();
        let mut piece = |side: ashlar::Side, zone: ashlar::ZoneId, y: f32| {
            app.world_mut()
                .spawn((
                    Mesh3d(Handle::default()),
                    MeshMaterial3d(material.clone()),
                    Transform::from_xyz(0.0, y, 0.0),
                    Aabb::from_min_max(Vec3::ZERO, Vec3::new(4.0, 2.8, 0.2)),
                    AshlarPiece {
                        level: 0,
                        label: "piece".to_owned(),
                        storey: None,
                        side,
                        zone,
                        binding: ashlar::Binding::new("test:piece"),
                    },
                    ChildOf(root),
                ))
                .id()
        };
        let outside = piece(ashlar::Side::Exterior, ashlar::ZoneId::Exterior, 0.0);
        let upstairs = piece(
            ashlar::Side::Interior,
            ashlar::ZoneId::Room("bedroom".to_owned()),
            3.0,
        );
        let roomless = piece(ashlar::Side::Interior, ashlar::ZoneId::Exterior, 1.0);
        app.update();
        app.update();
        let base = |piece: Entity| {
            decoded_base(
                app.world()
                    .get::<MeshTag>(piece)
                    .unwrap_or_else(|| panic!("{piece} is tagged"))
                    .value,
            )
        };
        assert!(
            (base(outside) - 2.0).abs() < 1e-3,
            "the shell takes the building's foot: {}",
            base(outside)
        );
        assert!(
            (base(upstairs) - 5.0).abs() <= 0.125,
            "the bedroom's wall takes the bedroom's floor: {}",
            base(upstairs)
        );
        assert!(
            (base(roomless) - 2.0).abs() < 1e-3,
            "an interior piece in no room takes the building's foot: {}",
            base(roomless)
        );
    }

    /// The cull mode a cooked piece's pipeline gets under `key`, from a
    /// descriptor that starts with back faces culled as Bevy gives it.
    fn cull_under(key: bevy::pbr::MeshPipelineKey) -> Option<bevy::render::render_resource::Face> {
        use bevy::render::render_resource::{Face, RenderPipelineDescriptor};
        let mut mesh = Mesh::new(
            bevy::mesh::PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32; 3]; 3]);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32; 2]; 3]);
        mesh.insert_attribute(
            crate::ATTRIBUTE_ASHLAR_FRAME,
            bevy::mesh::VertexAttributeValues::Snorm16x4(vec![[0; 4]; 3]),
        );
        mesh.insert_attribute(
            crate::ATTRIBUTE_ASHLAR_SURFACE,
            bevy::mesh::VertexAttributeValues::Unorm8x4(vec![[0; 4]; 3]),
        );
        let mut layouts = bevy::mesh::MeshVertexBufferLayouts::default();
        let layout = mesh.get_mesh_vertex_buffer_layout(&mut layouts);
        let mut descriptor = RenderPipelineDescriptor::default();
        descriptor.primitive.cull_mode = Some(Face::Back);
        if key.contains(bevy::pbr::MeshPipelineKey::DEPTH_PREPASS) {
            descriptor
                .vertex
                .shader_defs
                .push("PREPASS_PIPELINE".into());
        }
        specialize_surface(&mut descriptor, &layout, key, false).expect("the layout fits");
        descriptor.primitive.cull_mode
    }

    #[test]
    fn a_shadow_view_draws_both_faces_and_a_camera_prepass_with_normals_does_not() {
        use bevy::pbr::MeshPipelineKey as Key;
        use bevy::render::render_resource::Face;
        let sun =
            Key::DEPTH_PREPASS | Key::VIEW_PROJECTION_ORTHOGRAPHIC | Key::UNCLIPPED_DEPTH_ORTHO;
        let spot = Key::DEPTH_PREPASS | Key::VIEW_PROJECTION_PERSPECTIVE;
        assert_eq!(cull_under(sun), None, "the sun's cascades take both faces");
        assert_eq!(cull_under(spot), None, "a spot's map takes both faces");
        assert_eq!(
            cull_under(sun | Key::MAY_DISCARD),
            None,
            "a masked caster takes both faces too"
        );
        let slice = Key::DEPTH_PREPASS | Key::NORMAL_PREPASS | Key::MOTION_VECTOR_PREPASS;
        assert_eq!(
            cull_under(slice),
            Some(Face::Back),
            "the slice's prepass culls"
        );
        assert_eq!(
            cull_under(Key::DEPTH_PREPASS | Key::NORMAL_PREPASS),
            Some(Face::Back)
        );
        assert_eq!(
            cull_under(Key::DEPTH_PREPASS),
            Some(Face::Back),
            "a camera's depth-only prepass has no projection in its key and keeps culling"
        );
        assert_eq!(
            cull_under(Key::NONE),
            Some(Face::Back),
            "the main pass culls"
        );
    }

    #[test]
    fn the_prepass_moves_by_the_previous_transform_and_the_previous_time() {
        let prepass = WGSL
            .split("@if(PREPASS_PIPELINE && ASHLAR_COMPACT_VERTEX) @vertex")
            .nth(1)
            .and_then(|rest| rest.split("@fragment").next())
            .expect("the compact prepass vertex");
        let motion = prepass
            .split_once("@if(MOTION_VECTOR_PREPASS)")
            .and_then(|(_, rest)| rest.split("@if(VERTEX_OUTPUT_INSTANCE_INDEX)").next())
            .expect("the motion vector block");
        assert!(
            motion.contains("mesh_functions::get_previous_world_from_local(vertex.instance_index)"),
            "the previous transform: {motion}"
        );
        assert!(
            motion.contains("ashlar_globals.time - ashlar_globals.delta_time"),
            "the previous clock: {motion}"
        );
        for path in ["ashlar_sway_angle(", "ashlar_vertex_wind(previous.xyz"] {
            assert!(motion.contains(path), "the previous position takes {path}");
        }
        assert!(motion.contains("out.previous_world_position = previous;"));
        assert!(
            !prepass.contains("previous_world_position = world"),
            "no cooked piece reports itself as still"
        );
    }

    /// The shader's waves are `ashlar::WaterWaves`': the uniform holds its
    /// terms, the WESL sums them as written here, and that sum is what the
    /// CPU answers at every sample. The source lines are held too, so the
    /// shader cannot change its formula and leave this test passing.
    #[test]
    fn the_shader_s_waves_are_the_cpu_s() {
        let waves = ashlar::WaterWaves::pond([1.0, 0.35]);
        let definition = ashlar::MaterialDefinition {
            water: Some(ashlar::WaterProfile {
                swell: waves,
                ..ashlar::WaterProfile::default()
            }),
            ..ashlar::MaterialDefinition::default()
        };
        let uniform = ashlar_surface_for(StandardMaterial::default(), &definition)
            .extension
            .uniform;
        assert_eq!(
            uniform.water_swell.map(|term| term.to_array()),
            waves.terms()
        );
        assert!((uniform.water_swell_gain.x - waves.wind_gain).abs() < f32::EPSILON);

        for line in [
            "let wind = max(ashlar_anti_tiling.wind.z, 0.0);",
            "return 1.0 + ashlar_anti_tiling.water_swell_gain.x * wind * wind;",
            "lift += term.w * sin(dot(term.xy, xz) - term.z * seconds);",
            "return lift * ashlar_swell_raise();",
            "slope += term.xy * (term.w * cos(dot(term.xy, xz) - term.z * seconds));",
            "return slope * ashlar_swell_raise();",
            "world.y += ashlar_swell_height(world.xz, globals.time) * ashlar_swell_damp(vertex.surface.z);",
        ] {
            assert!(WGSL.contains(line), "the shader no longer has: {line}");
        }
        // Those lines, in Rust, over the uniform.
        let raise = |wind: f32| {
            let wind = wind.max(0.0);
            1.0 + uniform.water_swell_gain.x * wind * wind
        };
        let height = |xz: Vec2, seconds: f32, wind: f32| {
            let mut lift = 0.0;
            for term in uniform.water_swell {
                lift += term.w * (term.xy().dot(xz) - term.z * seconds).sin();
            }
            lift * raise(wind)
        };
        let slope = |xz: Vec2, seconds: f32, wind: f32| {
            let mut slope = Vec2::ZERO;
            for term in uniform.water_swell {
                slope += term.xy() * (term.w * (term.xy().dot(xz) - term.z * seconds).cos());
            }
            slope * raise(wind)
        };
        for sample in 0..400_u16 {
            let k = f32::from(sample);
            let xz = Vec2::new(160.0 + (k * 0.37) % 40.0, 100.0 + (k * 0.91) % 40.0);
            let (seconds, wind) = (k * 0.173, (k % 7.0) * 0.08);
            let cpu = waves.height(xz.to_array(), seconds, wind);
            assert!(
                (height(xz, seconds, wind) - cpu).abs() < 1e-5,
                "sample {sample}"
            );
            let s = slope(xz, seconds, wind);
            let normal = Vec3::new(-s.x, 1.0, -s.y).normalize();
            let cpu = Vec3::from(waves.normal(xz.to_array(), seconds, wind));
            assert!((normal - cpu).length() < 1e-5, "sample {sample}");
        }
        // Still water lifts nothing.
        let still = ashlar_surface_for(
            StandardMaterial::default(),
            &ashlar::MaterialDefinition {
                water: Some(ashlar::WaterProfile::default()),
                ..ashlar::MaterialDefinition::default()
            },
        );
        assert_eq!(still.extension.uniform.water_swell, [Vec4::ZERO; 4]);
    }

    /// A sheer fall's sheet carries its water where a plant carries its wind
    /// weight. The surface shader, which draws water where there is no
    /// `WaterPlugin`, sways no water by it and lifts no sheet's lip: the lines
    /// that say so are held as text.
    #[test]
    fn the_surface_shader_sways_no_water() {
        for line in [
            "let plant_weight = select(wind_weight, 0.0, ashlar_anti_tiling.water_optics.w > 0.0);",
            "if ashlar_anti_tiling.water_optics.w > 0.0 && out.world_normal.y > 0.7 && wind_weight <= 0.0 {",
        ] {
            assert!(WGSL.contains(line), "the shader no longer has: {line}");
        }
        // Each vertex stage has the weight, and no call of the wind is handed
        // the raw bits.
        assert_eq!(WGSL.matches("let plant_weight = ").count(), 2);
        let calls: Vec<&str> = WGSL
            .lines()
            .filter(|line| line.trim_start().starts_with("ashlar_vertex_wind("))
            .collect();
        assert_eq!(calls.len(), 3, "{calls:?}");
        assert!(
            calls.iter().all(|call| call.contains(", plant_weight, ")),
            "{calls:?}"
        );
        // The fragment stage still reads the bits as the sheet's water.
        assert!(
            WGSL.contains("select(is_cut, wind_weight, ashlar_anti_tiling.water_optics.w > 0.0),")
        );
    }
}
