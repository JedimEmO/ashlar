//! Painted frames: an oil-paint filter, a sketchy outline and tilt shift.
//!
//! Three full-screen passes, each turned on by a component on the camera and
//! absent by default:
//!
//! - [`AshlarOilPaint`] is an oil-paint filter: Kuwahara's, and in its
//!   anisotropic form Kyprianidis et al.'s. It flattens the frame into
//!   strokes of one colour that keep their edges. It comes in two kinds,
//!   [`AshlarPaintMode`]: the classic filter of eight boxes in one pass, and
//!   the anisotropic filter, whose strokes follow the image, in four passes.
//!   With the depth prepass the anisotropic strokes can narrow toward the
//!   camera, so a face close by keeps its features.
//! - [`AshlarOutline`] draws a sketchy, tinted line where the luminance
//!   steps, with a threshold a noise moves. On a camera with Bevy's depth
//!   and normal prepasses it also draws where the depth or the normal steps,
//!   so a silhouette of one colour against another of the same is drawn.
//! - [`AshlarTiltShift`] keeps a band of the frame sharp and blurs the rest,
//!   as a miniature looks photographed close.
//!
//! The filters are ported from the owner's `cozy-trains` project, its
//! `bevy_camera_filters` crate, written for Bevy 0.17's render graph. The
//! shaders keep that crate's maths and its parameters' meaning and
//! defaults. What changed is in the docs of each component.
//!
//! # How a surface marks itself
//!
//! A surface tells the frame passes what it is in the alpha of Bevy's normal
//! prepass. That texture is `Rgb10a2Unorm`, so its alpha holds four values,
//! and nothing in Bevy reads it:
//!
//! | alpha | meaning |
//! |---|---|
//! | 1 | an ordinary surface. Bevy's own prepass writes it, and so do ashlar's materials. |
//! | [`FACE_MARK`], 2/3 | a face: [`AshlarOilPaint::face_scale`] narrows the paint on it. |
//! | 1/3 and 0 | free for a game's own use. ashlar's sky and space domes write 0. |
//!
//! `ashlar-people-bevy` marks a person's skin and eyes with [`FACE_MARK`].
//! A game's own material marks itself by writing it from a
//! `prepass_fragment_shader` of its own, beside the normal. Only a value
//! within a sixth of 2/3 is read as a face, so a game that writes 0 or 1/3
//! for a purpose of its own is never taken for one.
//!
//! # Order
//!
//! The passes run in the post-process set after Bevy's tonemapper, as the
//! owner's did, so they read the display-referred frame, 0 to 1, whether or
//! not the camera is `Hdr`. Bevy's bloom, depth of field, auto exposure and
//! the temporal resolve that [`AshlarLens`](crate::film::AshlarLens) turns on
//! all run before the tonemapper, so the paint is laid over a frame that
//! already glows. In order:
//!
//! 1. the oil paint;
//! 2. the outline, so it is drawn over the paint and is not smeared by it;
//! 3. tilt shift, which softens paint and line alike;
//!
//! and then Bevy's FXAA, SMAA and sharpening, and last
//! [`AshlarFilm`], so its grain is on the paint and
//! not filtered away.
//!
//! # Cost
//!
//! Every tap is a texture read at full resolution.
//!
//! - Classic oil paint of radius `r` reads its eight boxes, about
//!   `8 (r + 1)^2` taps a pixel: about 200 at radius 4 and 650 at radius 8.
//! - Anisotropic oil paint reads `(2r + 3)^2` taps a pixel in its last pass,
//!   each weighed into eight sectors, plus 9 taps for the tensor and 14 for
//!   its blur: about 120 taps at radius 4 and 360 at radius 8. Its three
//!   intermediate textures are `Rgba16Float` at the frame's size.
//!   With [`AshlarPaintTaps::Spokes`] it reads only along the eight
//!   sectors' own strips, 130 to 180 taps at radius 8, with the same radius
//!   and the same strokes. At 2560 by 1600 on an RTX 4090 the last pass took
//!   4.1 ms reading the kernel and 0.8 ms reading the spokes. It is how a
//!   browser affords the paint.
//! - The outline reads 9 taps, and 10 more of depth and normals with the
//!   prepasses. Tilt shift reads up to 97 in the blurred part of the frame
//!   and 1 in the band.
//!
//! At 1280 by 800 a radius of 8 is a heavy pass on a desktop GPU and too
//! much for a phone. Each pass binds at most five textures and one uniform,
//! within WebGPU's floor, and the shaders read textures only at mip 0, so
//! nothing depends on uniform control flow.
//!
//! [`AshlarFilmPlugin`](crate::film::AshlarFilmPlugin) adds
//! [`AshlarPaintPlugin`]; with no camera carrying the components nothing is
//! drawn.
//!
//! ```
//! use ashlar_bevy::paint::{AshlarOilPaint, AshlarOutline};
//! use bevy::prelude::*;
//!
//! let camera = (
//!     Camera3d::default(),
//!     AshlarOilPaint::ANISOTROPIC.with_radius(6),
//!     AshlarOutline::SUBTLE,
//! );
//! # let _ = camera;
//! ```

use std::collections::HashMap;

use bevy::{
    anti_alias::{contrast_adaptive_sharpening::cas, fxaa::fxaa, smaa::smaa},
    asset::uuid::Uuid,
    core_pipeline::{
        Core3d, Core3dSystems, FullscreenShader, fullscreen_material::fullscreen_material_system,
        prepass::ViewPrepassTextures, tonemapping::tonemapping,
    },
    prelude::*,
    render::{
        Render, RenderApp, RenderStartup, RenderSystems,
        diagnostic::RecordDiagnostics,
        extract_component::{
            ComponentUniforms, DynamicUniformIndex, ExtractComponent, ExtractComponentPlugin,
            UniformComponentPlugin,
        },
        render_resource::{
            BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer,
            BufferInitDescriptor, BufferUsages, CachedRenderPipelineId, ColorTargetState,
            ColorWrites, DynamicUniformBuffer, Extent3d, FilterMode, FragmentState, Operations,
            PipelineCache, RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline,
            RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor, ShaderStages,
            ShaderType, TextureDescriptor, TextureDimension, TextureFormat, TextureSampleType,
            TextureUsages, TextureView,
            binding_types::{sampler, texture_2d, texture_depth_2d, uniform_buffer},
            encase,
        },
        renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery},
        texture::{CachedTexture, TextureCache},
        view::{ExtractedView, Msaa, ViewTarget},
    },
    shader::Shader,
};

use crate::film::AshlarFilm;

/// Pass 1 of the anisotropic oil paint: the structure tensor.
pub const STRUCTURE_WESL: &str = include_str!("paint/structure.wesl");
/// Passes 2 and 3: the tensor's blur.
pub const BLUR_WESL: &str = include_str!("paint/blur.wesl");
/// Pass 4: the oriented filter.
pub const ORIENTED_WESL: &str = include_str!("paint/oriented.wesl");
/// The classic oil paint, one pass.
pub const SECTORS_WESL: &str = include_str!("paint/sectors.wesl");
/// The outline.
pub const OUTLINE_WESL: &str = include_str!("paint/outline.wesl");
/// Tilt shift.
pub const TILT_SHIFT_WESL: &str = include_str!("paint/tilt_shift.wesl");

/// Each shader's id, path and text. The ids are random constants, as the
/// film's is.
const SHADERS: [(Uuid, &str, &str); 6] = [
    (
        Uuid::from_u128(0x7a31_9c0e_54d2_4f81_b6a3_1e8c_2d47_f905),
        "ashlar/paint/structure.wesl",
        STRUCTURE_WESL,
    ),
    (
        Uuid::from_u128(0x2c84_e7b1_06f9_4a3d_8e52_c1a9_7f30_6b14),
        "ashlar/paint/blur.wesl",
        BLUR_WESL,
    ),
    (
        Uuid::from_u128(0x91e5_3a7c_d208_4b6f_a4c1_58e3_0b9d_27a6),
        "ashlar/paint/oriented.wesl",
        ORIENTED_WESL,
    ),
    (
        Uuid::from_u128(0x4f0b_8d26_e3a1_47c9_9b75_2a6e_c4d8_1f30),
        "ashlar/paint/sectors.wesl",
        SECTORS_WESL,
    ),
    (
        Uuid::from_u128(0xd6a2_51f8_7c3e_4e90_8a1b_3f5c_92e7_04bd),
        "ashlar/paint/outline.wesl",
        OUTLINE_WESL,
    ),
    (
        Uuid::from_u128(0x38c7_f2a0_9e64_4d15_b2f8_6d1a_e5c3_7092),
        "ashlar/paint/tilt_shift.wesl",
        TILT_SHIFT_WESL,
    ),
];

/// The weak handle to shader `index` of [`SHADERS`]. The plugin's insert
/// owns the asset.
fn shader(index: usize) -> Handle<Shader> {
    Handle::Uuid(SHADERS[index].0, std::marker::PhantomData)
}

/// The standard deviation of the structure tensor's blur, pixels. The
/// owner's filter fixes it at 1.
const TENSOR_SIGMA: f32 = 1.0;

/// The alpha a surface writes into Bevy's normal prepass to mark itself as a
/// face, 2/3; see the [module](self). Keep in step with `FACE_MARK` in
/// `oriented.wesl` and in `ashlar-people-bevy`'s `face_prepass.wesl`.
pub const FACE_MARK: f32 = 2.0 / 3.0;

/// Which Kuwahara filter [`AshlarOilPaint`] draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AshlarPaintMode {
    /// Eight boxes round the pixel, or four with
    /// [`AshlarOilPaint::sectors`] below 8, each weighted by a Gaussian of
    /// [`AshlarOilPaint::sigma`]; the flattest box's mean is the colour. One
    /// pass. A diagonal edge can come out stepped.
    #[default]
    Classic,
    /// An ellipse turned along the image's own direction and stretched by how
    /// directional it is, cut into eight sectors with polynomial weights; the
    /// sectors' means are blended by how flat each is. Four passes. Strokes
    /// follow edges and curves.
    Anisotropic,
}

/// Which texels the anisotropic [`AshlarOilPaint`] reads under its kernel.
///
/// The filter weighs each texel into eight sectors, and a sector's weight
/// falls to nothing a little way off its centre line: at `sqrt(zeta / eta)`
/// of the radius, where `eta` is `(zeta + 1) / 0.58^2`. With a zeta of 0.05
/// that is an eighth of the radius, so at radius 8 a sector is a strip two
/// texels wide and the kernel is eight spokes with nothing between them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AshlarPaintTaps {
    /// Every texel in the square round the kernel, `(2r + 3)^2` of them, each
    /// tried against all eight sectors: the owner's filter as written, and
    /// right for any zeta.
    #[default]
    Kernel,
    /// Only along each sector's own strip: two lanes, one either side of
    /// its centre line, a texel a step, read between texels through a
    /// bilinear sampler. That is 130 to 180 texels at radius 8 in place of
    /// 361, each weighed once and not tried against eight sectors, and about
    /// a fifth of the pass's time. The radius is the same, so the strokes are
    /// the same size, and a still of one beside the other is hard to tell
    /// apart.
    ///
    /// For a small zeta, about 0.1 and under, where a sector is no wider
    /// than the two lanes. With a wide zeta it reads the middle of each
    /// sector and misses its sides. It leaves out
    /// [`AshlarOilPaint::hardness`], which weighs a sector by how much of
    /// the kernel it covers: the spokes all cover the same.
    Spokes,
}

/// The oil-paint filter on a camera: a Kuwahara filter after Kyprianidis et
/// al., ported from the owner's `cozy-trains` project.
///
/// The fields are that project's `KuwaharaSettings`, with the same meaning
/// and the same defaults, and its `KuwaharaAnisotropic` marker is
/// [`AshlarPaintMode::Anisotropic`]. See the [module](self) for the order of
/// the passes and their cost.
#[derive(Component, ExtractComponent, Clone, Copy, Debug, PartialEq)]
#[extract_app(RenderApp)]
pub struct AshlarOilPaint {
    /// Which filter.
    pub mode: AshlarPaintMode,
    /// The kernel's radius, pixels. The anisotropic filter stretches its
    /// ellipse up to twice this along an edge and reads one pixel past it.
    pub radius: u32,
    /// The classic filter's boxes: 4 (quadrants) or 8.
    pub sectors: u32,
    /// The classic filter's Gaussian weight, standard deviation in pixels; 0
    /// weighs every tap of a box alike.
    pub sigma: f32,
    /// How much of the filtered colour is kept, 0 to 1.
    pub intensity: f32,
    /// How strongly the anisotropic filter prefers its flattest sectors.
    /// Higher gives harder stroke edges; 2 to 16.
    pub sharpness: f32,
    /// How much the anisotropic filter weighs a sector by how much of the
    /// kernel it covers; 4 to 16.
    pub hardness: f32,
    /// The anisotropic sectors' overlap. Lower gives sharper transitions
    /// between strokes; 0.05 to 0.5.
    pub zeta: f32,
    /// Within this many metres of the camera the anisotropic filter's radius
    /// narrows in proportion to the distance, to
    /// [`near_scale`](Self::near_scale) of itself at the camera, so a face at
    /// talking distance keeps its eyes. 0 turns it off. It needs Bevy's
    /// `DepthPrepass` and `NormalPrepass` on the camera and one sample a
    /// pixel; without them the radius is the same everywhere. New in ashlar;
    /// the owner's filter has no such field. It narrows the world as well as
    /// faces; [`face_scale`](Self::face_scale) narrows faces alone.
    pub near: f32,
    /// The share of the radius kept at the camera, 0 to 1.
    pub near_scale: f32,
    /// The share of the radius kept on pixels that mark themselves as a face,
    /// 0 to 1, for the anisotropic filter. 1, the default, treats a face as
    /// any other surface. A surface marks itself with [`FACE_MARK`] in the
    /// normal prepass; see the [module](self). The share fades in over a few
    /// pixels round the mark, so a head has no seam. It needs Bevy's
    /// `DepthPrepass` and `NormalPrepass` on the camera and one sample a
    /// pixel; without them the radius is the same everywhere. New in ashlar.
    pub face_scale: f32,
    /// Which texels the anisotropic filter reads under its kernel; every
    /// one by default. See [`AshlarPaintTaps`]. New in ashlar.
    pub taps: AshlarPaintTaps,
}

impl AshlarOilPaint {
    /// The owner's defaults: the classic filter, radius 4, eight boxes, a
    /// Gaussian of 1.5 pixels.
    pub const DEFAULT: Self = Self {
        mode: AshlarPaintMode::Classic,
        radius: 4,
        sectors: 8,
        sigma: 1.5,
        intensity: 1.0,
        sharpness: 8.0,
        hardness: 8.0,
        zeta: 0.1,
        near: 0.0,
        near_scale: 1.0,
        face_scale: 1.0,
        taps: AshlarPaintTaps::Kernel,
    };

    /// The anisotropic filter with the owner's defaults.
    pub const ANISOTROPIC: Self = Self {
        mode: AshlarPaintMode::Anisotropic,
        ..Self::DEFAULT
    };

    /// The settings of the owner's own demo camera: radius 8, sharpness 16
    /// and zeta 0.05 on the classic filter, which is the filter that camera
    /// drew, since it carried no anisotropic marker.
    pub const BROAD: Self = Self {
        radius: 8,
        sharpness: 16.0,
        zeta: 0.05,
        ..Self::DEFAULT
    };

    /// The same paint with another kind of filter.
    #[must_use]
    pub const fn with_mode(self, mode: AshlarPaintMode) -> Self {
        Self { mode, ..self }
    }

    /// The same paint with another radius, pixels.
    #[must_use]
    pub const fn with_radius(self, radius: u32) -> Self {
        Self { radius, ..self }
    }

    /// The same paint narrowing within `near` metres of the camera to
    /// `near_scale` of its radius; see [`near`](Self::near).
    #[must_use]
    pub const fn with_near(self, near: f32, near_scale: f32) -> Self {
        Self {
            near,
            near_scale,
            ..self
        }
    }

    /// The same paint keeping `face_scale` of its radius on faces; see
    /// [`face_scale`](Self::face_scale).
    #[must_use]
    pub const fn with_face(self, face_scale: f32) -> Self {
        Self { face_scale, ..self }
    }

    /// The same paint reading other texels under its kernel; see
    /// [`AshlarPaintTaps`].
    #[must_use]
    pub const fn with_taps(self, taps: AshlarPaintTaps) -> Self {
        Self { taps, ..self }
    }

    /// Whether the radius changes across the frame, by distance or on faces,
    /// so the filter reads the prepasses.
    fn reads_prepass(&self) -> bool {
        self.mode == AshlarPaintMode::Anisotropic
            && ((self.near > 0.0 && self.near_scale < 1.0) || self.face_scale < 1.0)
    }

    /// The uniform the shaders read, for a camera whose near plane is
    /// `camera_near` metres.
    fn uniform(&self, camera_near: f32) -> PaintUniform {
        PaintUniform {
            radius: self.radius.max(1),
            sectors: self.sectors,
            sigma: self.sigma,
            intensity: self.intensity,
            sharpness: self.sharpness,
            hardness: self.hardness,
            zeta: self.zeta,
            near: self.near,
            near_scale: self.near_scale.clamp(0.0, 1.0),
            camera_near,
            face_scale: self.face_scale.clamp(0.0, 1.0),
            taps: match self.taps {
                AshlarPaintTaps::Kernel => 0,
                AshlarPaintTaps::Spokes => 1,
            },
        }
    }
}

impl Default for AshlarOilPaint {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The oil paint's uniform: the owner's layout, its padding now the near
/// distance, then the near scale, the camera's near plane, the face scale and
/// which taps are read. 48 bytes.
#[derive(Clone, Copy, Debug, ShaderType)]
struct PaintUniform {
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
    face_scale: f32,
    taps: u32,
}

/// The tensor blur's uniform: a direction and a standard deviation.
#[derive(Clone, Copy, Debug, ShaderType)]
struct PaintBlur {
    direction: Vec2,
    sigma: f32,
    pad: f32,
}

/// A sketchy outline on a camera, ported from the owner's `cozy-trains`
/// Sobel filter: a line where the luminance steps, its threshold moved by a
/// noise, tinted and multiplied into the frame.
///
/// The first six fields are the owner's `SobelSettings`, with the same
/// meaning and defaults. The rest are new: on a camera with Bevy's
/// `DepthPrepass` and `NormalPrepass` and one sample a pixel, the line is
/// also drawn where the depth or the normal steps. Without them, or with
/// MSAA on, only the luminance is read.
#[derive(Component, ExtractComponent, Clone, Copy, Debug, PartialEq, ShaderType)]
#[extract_app(RenderApp)]
pub struct AshlarOutline {
    /// The gradient a line starts at, 0 to 1; lower draws more.
    pub threshold: f32,
    /// How fine the noise that moves the threshold is; 20 to 100.
    pub noise_scale: f32,
    /// How far the noise moves the threshold, 0 to 1.
    pub noise_strength: f32,
    /// How heavy a line is. With the prepasses it is also how many pixels
    /// apart the depth and normals are compared.
    pub thickness: f32,
    /// The colour the line multiplies the frame by.
    pub tint: Vec3,
    /// How much of the line is drawn, 0 to 1.
    pub intensity: f32,
    /// How much of a depth edge is drawn, 0 to 1.
    pub depth: f32,
    /// The depth step that starts a line, as a share of the distance.
    pub depth_step: f32,
    /// How much of a normal edge is drawn, 0 to 1.
    pub normal: f32,
    /// The normal turn that starts a line, as one less the cosine.
    pub normal_step: f32,
    /// The camera's near plane, metres, to read distance from depth. The
    /// plugin writes it from the camera's projection.
    pub near: f32,
}

impl AshlarOutline {
    /// The owner's defaults, a dark brownish-grey line, with depth and
    /// normal edges as heavy as the luminance's.
    pub const DEFAULT: Self = Self {
        threshold: 0.1,
        noise_scale: 50.0,
        noise_strength: 0.3,
        thickness: 1.0,
        tint: Vec3::new(0.15, 0.12, 0.1),
        intensity: 0.7,
        depth: 1.0,
        depth_step: 0.04,
        normal: 0.6,
        normal_step: 0.35,
        near: 0.1,
    };

    /// The owner's light outline.
    pub const SUBTLE: Self = Self {
        threshold: 0.15,
        noise_strength: 0.2,
        thickness: 0.8,
        intensity: 0.4,
        ..Self::DEFAULT
    };

    /// The owner's bold outline.
    pub const BOLD: Self = Self {
        threshold: 0.05,
        noise_strength: 0.4,
        thickness: 1.5,
        intensity: 0.9,
        ..Self::DEFAULT
    };

    /// The same outline at another strength, 0 to 1.
    #[must_use]
    pub const fn with_intensity(self, intensity: f32) -> Self {
        Self { intensity, ..self }
    }
}

impl Default for AshlarOutline {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Tilt shift on a camera, ported from the owner's `cozy-trains` filter: a
/// band of the frame stays sharp and the rest is blurred more the further
/// it is from the band. The fields are the owner's `TiltShiftSettings`.
#[derive(Component, ExtractComponent, Clone, Copy, Debug, PartialEq, ShaderType)]
#[extract_app(RenderApp)]
pub struct AshlarTiltShift {
    /// Where the band's middle is, 0 at the top of the frame and 1 at the
    /// bottom.
    pub focus_center: f32,
    /// How wide the band is, as a share of the frame.
    pub band_width: f32,
    /// The blur's standard deviation at the frame's edge, pixels; 2 to 16.
    pub blur_strength: f32,
    /// How fast the blur grows past the band; 1 is linear.
    pub falloff: f32,
    /// The band's turn, radians; 0 is level.
    pub rotation: f32,
    /// Padding, so the block is a multiple of 16 bytes. Unread.
    pub pad: Vec3,
}

impl AshlarTiltShift {
    /// The owner's defaults: the middle third sharp, a blur of 8 at the edge.
    pub const DEFAULT: Self = Self {
        focus_center: 0.5,
        band_width: 0.3,
        blur_strength: 8.0,
        falloff: 1.5,
        rotation: 0.0,
        pad: Vec3::ZERO,
    };

    /// The owner's wide band: subtle.
    pub const WIDE: Self = Self {
        band_width: 0.5,
        blur_strength: 6.0,
        falloff: 1.0,
        ..Self::DEFAULT
    };

    /// The owner's narrow band: a strong miniature.
    pub const NARROW: Self = Self {
        band_width: 0.15,
        blur_strength: 12.0,
        falloff: 2.0,
        ..Self::DEFAULT
    };

    /// The same tilt shift with its band at `focus_center`.
    #[must_use]
    pub const fn centered_at(self, focus_center: f32) -> Self {
        Self {
            focus_center,
            ..self
        }
    }
}

impl Default for AshlarTiltShift {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Registers the three passes. [`AshlarFilmPlugin`](crate::film::AshlarFilmPlugin)
/// adds it; adding it again is harmless.
#[derive(Clone, Copy, Debug, Default)]
pub struct AshlarPaintPlugin;

impl Plugin for AshlarPaintPlugin {
    fn build(&self, app: &mut App) {
        if app.is_plugin_added::<ExtractComponentPlugin<AshlarOilPaint>>() {
            return;
        }
        app.add_plugins((
            ExtractComponentPlugin::<AshlarOilPaint>::default(),
            ExtractComponentPlugin::<AshlarOutline>::default(),
            UniformComponentPlugin::<AshlarOutline>::default(),
            ExtractComponentPlugin::<AshlarTiltShift>::default(),
            UniformComponentPlugin::<AshlarTiltShift>::default(),
        ))
        .add_systems(PostUpdate, outline_near);
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<PaintUniforms>()
            .add_systems(RenderStartup, init_paint)
            .add_systems(
                Render,
                (
                    prepare_paint.in_set(RenderSystems::PrepareResources),
                    queue_paint_pipelines.in_set(RenderSystems::Prepare),
                ),
            )
            .add_systems(
                Core3d,
                (draw_oil_paint, draw_outline, draw_tilt_shift)
                    .chain()
                    .in_set(Core3dSystems::PostProcess)
                    .after(tonemapping)
                    .before(fxaa)
                    .before(smaa)
                    .before(cas)
                    .before(fullscreen_material_system::<AshlarFilm>),
            );
    }

    fn is_unique(&self) -> bool {
        false
    }

    /// The shaders are inserted in `finish`, as the film's is: an app with no
    /// `Assets<Shader>` has no renderer to need them.
    fn finish(&self, app: &mut App) {
        let Some(mut shaders) = app.world_mut().get_resource_mut::<Assets<Shader>>() else {
            return;
        };
        for (index, (_, path, text)) in SHADERS.iter().enumerate() {
            let id = shader(index).id();
            if shaders.contains(id) {
                continue;
            }
            shaders
                .insert(id, Shader::from_wesl(*text, *path))
                .unwrap_or_else(|error| panic!("registering {path}: {error}"));
        }
    }
}

/// Keeps each outline's near plane the camera's own, so depth reads as
/// metres.
fn outline_near(mut cameras: Query<(&mut AshlarOutline, &Projection), Changed<Projection>>) {
    for (mut outline, projection) in &mut cameras {
        if let Projection::Perspective(perspective) = projection
            && (outline.near - perspective.near).abs() > f32::EPSILON
        {
            outline.near = perspective.near;
        }
    }
}

/// Which pass a pipeline draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Pass {
    Structure,
    Blur,
    Oriented,
    OrientedPrepass,
    Sectors,
    Outline,
    OutlinePrepass,
    TiltShift,
}

/// The layouts, the sampler, the tensor blur's two uniforms and the
/// pipelines queued so far, by pass and target format.
#[derive(Resource)]
struct PaintPipelines {
    fullscreen: FullscreenShader,
    sampler: Sampler,
    /// The oriented filter's sampler when it reads along its spokes, between
    /// texels.
    bilinear: Sampler,
    screen: BindGroupLayoutDescriptor,
    blur: BindGroupLayoutDescriptor,
    oriented: BindGroupLayoutDescriptor,
    oriented_prepass: BindGroupLayoutDescriptor,
    sectors: BindGroupLayoutDescriptor,
    outline: BindGroupLayoutDescriptor,
    outline_prepass: BindGroupLayoutDescriptor,
    tilt_shift: BindGroupLayoutDescriptor,
    across: Buffer,
    down: Buffer,
    queued: HashMap<(Pass, TextureFormat), CachedRenderPipelineId>,
}

/// The oil paint's uniforms, written each frame for the views that carry it.
#[derive(Resource, Default)]
struct PaintUniforms(DynamicUniformBuffer<PaintUniform>);

/// A view's offset into [`PaintUniforms`].
#[derive(Component)]
struct PaintUniformOffset(u32);

/// A view's three intermediate textures for the anisotropic filter.
#[derive(Component)]
struct PaintTextures {
    tensor: CachedTexture,
    across: CachedTexture,
    down: CachedTexture,
}

fn blur_buffer(device: &RenderDevice, direction: Vec2) -> Buffer {
    let mut bytes = encase::UniformBuffer::new(Vec::new());
    bytes
        .write(&PaintBlur {
            direction,
            sigma: TENSOR_SIGMA,
            pad: 0.0,
        })
        .unwrap_or_else(|error| panic!("writing the tensor blur's uniform: {error}"));
    device.create_buffer_with_data(&BufferInitDescriptor {
        label: Some("ashlar_paint_blur"),
        contents: bytes.as_ref(),
        usage: BufferUsages::UNIFORM,
    })
}

fn init_paint(
    mut commands: Commands,
    device: Res<RenderDevice>,
    fullscreen: Res<FullscreenShader>,
) {
    let colour = || texture_2d(TextureSampleType::Float { filterable: true });
    let filtering = || sampler(SamplerBindingType::Filtering);
    let fragment = ShaderStages::FRAGMENT;
    commands.insert_resource(PaintPipelines {
        fullscreen: fullscreen.clone(),
        sampler: device.create_sampler(&SamplerDescriptor::default()),
        bilinear: device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..default()
        }),
        screen: BindGroupLayoutDescriptor::new(
            "ashlar_paint_screen",
            &BindGroupLayoutEntries::sequential(fragment, (colour(), filtering())),
        ),
        blur: BindGroupLayoutDescriptor::new(
            "ashlar_paint_blur",
            &BindGroupLayoutEntries::sequential(
                fragment,
                (colour(), filtering(), uniform_buffer::<PaintBlur>(false)),
            ),
        ),
        oriented: BindGroupLayoutDescriptor::new(
            "ashlar_paint_oriented",
            &BindGroupLayoutEntries::sequential(
                fragment,
                (
                    colour(),
                    colour(),
                    filtering(),
                    uniform_buffer::<PaintUniform>(true),
                ),
            ),
        ),
        oriented_prepass: BindGroupLayoutDescriptor::new(
            "ashlar_paint_oriented_prepass",
            &BindGroupLayoutEntries::sequential(
                fragment,
                (
                    colour(),
                    colour(),
                    filtering(),
                    uniform_buffer::<PaintUniform>(true),
                    texture_depth_2d(),
                    texture_2d(TextureSampleType::Float { filterable: false }),
                ),
            ),
        ),
        sectors: BindGroupLayoutDescriptor::new(
            "ashlar_paint_sectors",
            &BindGroupLayoutEntries::sequential(
                fragment,
                (colour(), filtering(), uniform_buffer::<PaintUniform>(true)),
            ),
        ),
        outline: BindGroupLayoutDescriptor::new(
            "ashlar_paint_outline",
            &BindGroupLayoutEntries::sequential(
                fragment,
                (colour(), filtering(), uniform_buffer::<AshlarOutline>(true)),
            ),
        ),
        outline_prepass: BindGroupLayoutDescriptor::new(
            "ashlar_paint_outline_prepass",
            &BindGroupLayoutEntries::sequential(
                fragment,
                (
                    colour(),
                    filtering(),
                    uniform_buffer::<AshlarOutline>(true),
                    texture_depth_2d(),
                    texture_2d(TextureSampleType::Float { filterable: false }),
                ),
            ),
        ),
        tilt_shift: BindGroupLayoutDescriptor::new(
            "ashlar_paint_tilt_shift",
            &BindGroupLayoutEntries::sequential(
                fragment,
                (
                    colour(),
                    filtering(),
                    uniform_buffer::<AshlarTiltShift>(true),
                ),
            ),
        ),
        across: blur_buffer(&device, Vec2::X),
        down: blur_buffer(&device, Vec2::Y),
        queued: HashMap::new(),
    });
}

impl PaintPipelines {
    /// The pipeline for `pass` drawing into `format`, queued the first time.
    fn queue(
        &mut self,
        cache: &PipelineCache,
        pass: Pass,
        format: TextureFormat,
    ) -> CachedRenderPipelineId {
        if let Some(id) = self.queued.get(&(pass, format)) {
            return *id;
        }
        let (label, layout, index, entry) = match pass {
            Pass::Structure => ("ashlar_paint_structure", &self.screen, 0, "fragment"),
            Pass::Blur => ("ashlar_paint_blur", &self.blur, 1, "fragment"),
            Pass::Oriented => ("ashlar_paint_oriented", &self.oriented, 2, "fragment"),
            Pass::OrientedPrepass => (
                "ashlar_paint_oriented_prepass",
                &self.oriented_prepass,
                2,
                "fragment_prepass",
            ),
            Pass::Sectors => ("ashlar_paint_sectors", &self.sectors, 3, "fragment"),
            Pass::Outline => ("ashlar_paint_outline", &self.outline, 4, "fragment"),
            Pass::OutlinePrepass => (
                "ashlar_paint_outline_prepass",
                &self.outline_prepass,
                4,
                "fragment_prepass",
            ),
            Pass::TiltShift => ("ashlar_paint_tilt_shift", &self.tilt_shift, 5, "fragment"),
        };
        let id = cache.queue_render_pipeline(RenderPipelineDescriptor {
            label: Some(label.into()),
            layout: vec![layout.clone()],
            vertex: self.fullscreen.to_vertex_state(),
            fragment: Some(FragmentState {
                shader: shader(index),
                entry_point: Some(entry.into()),
                targets: vec![Some(ColorTargetState {
                    format,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
                ..default()
            }),
            ..default()
        });
        self.queued.insert((pass, format), id);
        id
    }

    /// The pipeline for `pass` into `format`, once it has compiled.
    fn get<'a>(
        &self,
        cache: &'a PipelineCache,
        pass: Pass,
        format: TextureFormat,
    ) -> Option<&'a RenderPipeline> {
        cache.get_render_pipeline(*self.queued.get(&(pass, format))?)
    }
}

/// The tensor's format: three signed squares of gradients.
const TENSOR_FORMAT: TextureFormat = TextureFormat::Rgba16Float;

/// Writes the oil paint's uniforms and takes the anisotropic filter's
/// textures from the cache, for each view that carries the paint.
fn prepare_paint(
    mut commands: Commands,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut uniforms: ResMut<PaintUniforms>,
    mut textures: ResMut<TextureCache>,
    views: Query<(Entity, &AshlarOilPaint, &ViewTarget, &ExtractedView)>,
) {
    uniforms.0.clear();
    for (entity, paint, target, view) in &views {
        // An infinite reverse-Z perspective keeps the near plane here.
        let camera_near = view.clip_from_view.w_axis.z;
        let offset = uniforms.0.push(&paint.uniform(camera_near));
        let mut view = commands.entity(entity);
        view.insert(PaintUniformOffset(offset));
        if paint.mode != AshlarPaintMode::Anisotropic {
            view.remove::<PaintTextures>();
            continue;
        }
        let size = target.main_texture().size();
        let mut texture = |label: &'static str| {
            textures.get(
                &device,
                TextureDescriptor {
                    label: Some(label),
                    size: Extent3d {
                        width: size.width,
                        height: size.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format: TENSOR_FORMAT,
                    usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
            )
        };
        view.insert(PaintTextures {
            tensor: texture("ashlar_paint_tensor"),
            across: texture("ashlar_paint_tensor_across"),
            down: texture("ashlar_paint_tensor_down"),
        });
    }
    uniforms.0.write_buffer(&device, &queue);
}

/// Queues the pipelines each painted view needs for its target format.
fn queue_paint_pipelines(
    cache: Res<PipelineCache>,
    pipelines: Option<ResMut<PaintPipelines>>,
    views: Query<(
        &ExtractedView,
        Option<&AshlarOilPaint>,
        Has<AshlarOutline>,
        Has<AshlarTiltShift>,
    )>,
) {
    let Some(mut pipelines) = pipelines else {
        return;
    };
    for (view, paint, outline, tilt) in &views {
        let format = view.target_format;
        match paint.map(|paint| paint.mode) {
            Some(AshlarPaintMode::Anisotropic) => {
                pipelines.queue(&cache, Pass::Structure, TENSOR_FORMAT);
                pipelines.queue(&cache, Pass::Blur, TENSOR_FORMAT);
                pipelines.queue(&cache, Pass::Oriented, format);
                pipelines.queue(&cache, Pass::OrientedPrepass, format);
            }
            Some(AshlarPaintMode::Classic) => {
                pipelines.queue(&cache, Pass::Sectors, format);
            }
            None => {}
        }
        if outline {
            pipelines.queue(&cache, Pass::Outline, format);
            pipelines.queue(&cache, Pass::OutlinePrepass, format);
        }
        if tilt {
            pipelines.queue(&cache, Pass::TiltShift, format);
        }
    }
}

/// One full-screen triangle into `target`.
fn draw(
    ctx: &mut RenderContext,
    label: &'static str,
    target: &TextureView,
    pipeline: &RenderPipeline,
    bind_group: &BindGroup,
    offsets: &[u32],
) {
    // Each pass is timed under its label, as Bevy's own passes are.
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let mut pass = ctx
        .command_encoder()
        .begin_render_pass(&RenderPassDescriptor {
            label: Some(label),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: Operations::default(),
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    let span = diagnostics.pass_span(&mut pass, label);
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bind_group, offsets);
    pass.draw(0..3, 0..1);
    span.end(&mut pass);
}

/// The oil paint: one pass, or four for the anisotropic filter.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn draw_oil_paint(
    view: ViewQuery<(
        &ViewTarget,
        &ExtractedView,
        &AshlarOilPaint,
        &PaintUniformOffset,
        Option<&PaintTextures>,
        (Option<&ViewPrepassTextures>, Option<&Msaa>),
    )>,
    pipelines: Option<Res<PaintPipelines>>,
    cache: Res<PipelineCache>,
    uniforms: Res<PaintUniforms>,
    device: Res<RenderDevice>,
    mut ctx: RenderContext,
) {
    let (target, extracted, paint, offset, textures, (prepass, msaa)) = view.into_inner();
    let single = msaa.is_none_or(|msaa| msaa.samples() == 1);
    let prepass = prepass
        .filter(|_| single && paint.reads_prepass())
        .and_then(|p| Some((p.depth_only_view()?, p.normal_view()?)));
    let (Some(pipelines), Some(binding)) = (pipelines, uniforms.0.binding()) else {
        return;
    };
    let format = extracted.target_format;
    let layout = |descriptor: &BindGroupLayoutDescriptor| cache.get_bind_group_layout(descriptor);
    match (paint.mode, textures) {
        (AshlarPaintMode::Anisotropic, Some(textures)) => {
            draw_anisotropic(
                &mut ctx,
                (target, format),
                (&pipelines, &cache, device.as_ref()),
                (textures, prepass),
                (binding, offset.0, paint.taps == AshlarPaintTaps::Spokes),
            );
        }
        (AshlarPaintMode::Classic, _) => {
            let Some(sectors) = pipelines.get(&cache, Pass::Sectors, format) else {
                return;
            };
            let post = target.post_process_write();
            let group = device.create_bind_group(
                "ashlar_paint_sectors",
                &layout(&pipelines.sectors),
                &BindGroupEntries::sequential((post.source, &pipelines.sampler, binding)),
            );
            draw(
                &mut ctx,
                "ashlar_paint_sectors",
                post.destination,
                sectors,
                &group,
                &[offset.0],
            );
        }
        (AshlarPaintMode::Anisotropic, None) => {}
    }
}

/// The anisotropic filter's four passes: the tensor, its blur across and
/// down, and the oriented filter.
fn draw_anisotropic(
    ctx: &mut RenderContext,
    (target, format): (&ViewTarget, TextureFormat),
    (pipelines, cache, device): (&PaintPipelines, &PipelineCache, &RenderDevice),
    (textures, prepass): (&PaintTextures, Option<(&TextureView, &TextureView)>),
    (binding, offset, spokes): (
        bevy::render::render_resource::BindingResource<'_>,
        u32,
        bool,
    ),
) {
    let oriented_pass = if prepass.is_some() {
        Pass::OrientedPrepass
    } else {
        Pass::Oriented
    };
    let layout = |descriptor: &BindGroupLayoutDescriptor| cache.get_bind_group_layout(descriptor);
    let (Some(structure), Some(blur), Some(oriented)) = (
        pipelines.get(cache, Pass::Structure, TENSOR_FORMAT),
        pipelines.get(cache, Pass::Blur, TENSOR_FORMAT),
        pipelines.get(cache, oriented_pass, format),
    ) else {
        return;
    };
    let post = target.post_process_write();
    let tensor = device.create_bind_group(
        "ashlar_paint_structure",
        &layout(&pipelines.screen),
        &BindGroupEntries::sequential((post.source, &pipelines.sampler)),
    );
    draw(
        ctx,
        "ashlar_paint_structure",
        &textures.tensor.default_view,
        structure,
        &tensor,
        &[],
    );
    let across = device.create_bind_group(
        "ashlar_paint_blur_across",
        &layout(&pipelines.blur),
        &BindGroupEntries::sequential((
            &textures.tensor.default_view,
            &pipelines.sampler,
            pipelines.across.as_entire_binding(),
        )),
    );
    draw(
        ctx,
        "ashlar_paint_blur_across",
        &textures.across.default_view,
        blur,
        &across,
        &[],
    );
    let down = device.create_bind_group(
        "ashlar_paint_blur_down",
        &layout(&pipelines.blur),
        &BindGroupEntries::sequential((
            &textures.across.default_view,
            &pipelines.sampler,
            pipelines.down.as_entire_binding(),
        )),
    );
    draw(
        ctx,
        "ashlar_paint_blur_down",
        &textures.down.default_view,
        blur,
        &down,
        &[],
    );
    // The kernel's taps land on texel centres and are read as they are; a
    // spoke's land between texels and are read as the mean of four.
    let sampler = if spokes {
        &pipelines.bilinear
    } else {
        &pipelines.sampler
    };
    let filter = match prepass {
        Some((depth, normal)) => device.create_bind_group(
            "ashlar_paint_oriented",
            &layout(&pipelines.oriented_prepass),
            &BindGroupEntries::sequential((
                post.source,
                &textures.down.default_view,
                sampler,
                binding,
                depth,
                normal,
            )),
        ),
        None => device.create_bind_group(
            "ashlar_paint_oriented",
            &layout(&pipelines.oriented),
            &BindGroupEntries::sequential((
                post.source,
                &textures.down.default_view,
                sampler,
                binding,
            )),
        ),
    };
    draw(
        ctx,
        "ashlar_paint_oriented",
        post.destination,
        oriented,
        &filter,
        &[offset],
    );
}

/// The outline, with the prepasses' edges where the view has them.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn draw_outline(
    // `With` the component itself: Bevy leaves a view's uniform index behind when the
    // component goes, and fills the uniform with whatever its staging held.
    view: ViewQuery<
        (
            &ViewTarget,
            &ExtractedView,
            &DynamicUniformIndex<AshlarOutline>,
            Option<&ViewPrepassTextures>,
            Option<&Msaa>,
        ),
        With<AshlarOutline>,
    >,
    pipelines: Option<Res<PaintPipelines>>,
    cache: Res<PipelineCache>,
    uniforms: Res<ComponentUniforms<AshlarOutline>>,
    device: Res<RenderDevice>,
    mut ctx: RenderContext,
) {
    let (target, extracted, index, prepass, msaa) = view.into_inner();
    let (Some(pipelines), Some(binding)) = (pipelines, uniforms.uniforms().binding()) else {
        return;
    };
    let format = extracted.target_format;
    let single = msaa.is_none_or(|msaa| msaa.samples() == 1);
    let prepass = prepass
        .filter(|_| single)
        .and_then(|p| Some((p.depth_only_view()?, p.normal_view()?)));
    let (pass, layout) = if prepass.is_some() {
        (Pass::OutlinePrepass, &pipelines.outline_prepass)
    } else {
        (Pass::Outline, &pipelines.outline)
    };
    let Some(pipeline) = pipelines.get(&cache, pass, format) else {
        return;
    };
    let post = target.post_process_write();
    let layout = cache.get_bind_group_layout(layout);
    let group = match prepass {
        Some((depth, normal)) => device.create_bind_group(
            "ashlar_paint_outline",
            &layout,
            &BindGroupEntries::sequential((
                post.source,
                &pipelines.sampler,
                binding,
                depth,
                normal,
            )),
        ),
        None => device.create_bind_group(
            "ashlar_paint_outline",
            &layout,
            &BindGroupEntries::sequential((post.source, &pipelines.sampler, binding)),
        ),
    };
    draw(
        &mut ctx,
        "ashlar_paint_outline",
        post.destination,
        pipeline,
        &group,
        &[index.index()],
    );
}

/// Tilt shift.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn draw_tilt_shift(
    // `With` the component itself, for the outline's reason.
    view: ViewQuery<
        (
            &ViewTarget,
            &ExtractedView,
            &DynamicUniformIndex<AshlarTiltShift>,
        ),
        With<AshlarTiltShift>,
    >,
    pipelines: Option<Res<PaintPipelines>>,
    cache: Res<PipelineCache>,
    uniforms: Res<ComponentUniforms<AshlarTiltShift>>,
    device: Res<RenderDevice>,
    mut ctx: RenderContext,
) {
    let (target, extracted, index) = view.into_inner();
    let (Some(pipelines), Some(binding)) = (pipelines, uniforms.uniforms().binding()) else {
        return;
    };
    let Some(pipeline) = pipelines.get(&cache, Pass::TiltShift, extracted.target_format) else {
        return;
    };
    let post = target.post_process_write();
    let group = device.create_bind_group(
        "ashlar_paint_tilt_shift",
        &cache.get_bind_group_layout(&pipelines.tilt_shift),
        &BindGroupEntries::sequential((post.source, &pipelines.sampler, binding)),
    );
    draw(
        &mut ctx,
        "ashlar_paint_tilt_shift",
        post.destination,
        pipeline,
        &group,
        &[index.index()],
    );
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    reason = "presets carried as exactly the numbers written"
)]
mod tests {
    use super::*;

    /// Parses and validates `text` as WGSL with naga, as wgpu does before it
    /// hands a shader to a browser. The paint shaders import nothing, so
    /// each is whole WGSL.
    fn validate(path: &str, text: &str) {
        let module = naga::front::wgsl::parse_str(text)
            .unwrap_or_else(|error| panic!("{path}: {}", error.emit_to_string(text)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|error| panic!("{path}: {}", error.emit_to_string(text)));
    }

    #[test]
    fn every_paint_shader_is_valid_wgsl_with_no_capabilities() {
        for (_, path, text) in SHADERS {
            validate(path, text);
        }
    }

    #[test]
    fn the_uniforms_are_laid_out_as_the_shaders_read_them() {
        assert_eq!(PaintUniform::min_size().get(), 48);
        assert_eq!(PaintBlur::min_size().get(), 16);
        assert_eq!(AshlarOutline::min_size().get(), 64);
        assert_eq!(AshlarTiltShift::min_size().get(), 48);
        for (text, fields) in [
            (
                ORIENTED_WESL,
                &[
                    "radius: u32",
                    "sectors: u32",
                    "sigma: f32",
                    "intensity: f32",
                    "sharpness: f32",
                    "hardness: f32",
                    "zeta: f32",
                    "near: f32",
                    "near_scale: f32",
                    "camera_near: f32",
                    "face_scale: f32",
                    "taps: u32",
                ][..],
            ),
            (
                OUTLINE_WESL,
                &[
                    "threshold: f32",
                    "noise_scale: f32",
                    "noise_strength: f32",
                    "thickness: f32",
                    "tint: vec3<f32>",
                    "intensity: f32",
                    "depth: f32",
                    "depth_step: f32",
                    "normal: f32",
                    "normal_step: f32",
                    "near: f32",
                ][..],
            ),
            (
                TILT_SHIFT_WESL,
                &[
                    "focus_center: f32",
                    "band_width: f32",
                    "blur_strength: f32",
                    "falloff: f32",
                    "rotation: f32",
                ][..],
            ),
        ] {
            let mut from = 0;
            for field in fields {
                let at = text[from..]
                    .find(field)
                    .unwrap_or_else(|| panic!("no `{field}` after the one before"));
                from += at + field.len();
            }
        }
    }

    #[test]
    fn the_face_mark_is_two_thirds_in_the_shader_too() {
        assert!((FACE_MARK - 2.0 / 3.0).abs() < f32::EPSILON);
        assert!(ORIENTED_WESL.contains("const FACE_MARK: f32 = 2.0 / 3.0;"));
        assert_eq!(AshlarOilPaint::DEFAULT.face_scale, 1.0, "off by default");
        assert_eq!(
            AshlarOilPaint::DEFAULT.taps,
            AshlarPaintTaps::Kernel,
            "every texel by default"
        );
    }

    #[test]
    fn the_presets_are_the_owners_settings() {
        assert_eq!(AshlarOilPaint::default(), AshlarOilPaint::DEFAULT);
        assert_eq!(AshlarOilPaint::DEFAULT.radius, 4);
        assert_eq!(AshlarOilPaint::BROAD.radius, 8);
        assert_eq!(AshlarOilPaint::BROAD.mode, AshlarPaintMode::Classic);
        assert_eq!(
            AshlarOilPaint::ANISOTROPIC.mode,
            AshlarPaintMode::Anisotropic
        );
        assert_eq!(AshlarOutline::default().threshold, 0.1);
        assert_eq!(AshlarTiltShift::default().blur_strength, 8.0);
    }
}
