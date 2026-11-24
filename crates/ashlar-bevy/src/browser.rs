//! What a browser's WebGPU device must offer, and what it cannot have.
//!
//! The browser builds draw the desktop frame, so the question a browser asks
//! is not which effects to drop but whether its adapter is big enough. WebGPU
//! guarantees 16 sampled and 4 storage textures per shader stage. The full
//! frame needs more: a wall beside an environment map, screen-space occlusion
//! and a depth and normal prepass samples 18 textures in its fragment stage,
//! Bevy's occlusion wants 5 storage textures and its environment-map filter 6.
//!
//! [`BROWSER_LIMITS`] is that floor, WebGPU's guaranteed limits with those two
//! raised, and [`HANDHELD_LIMITS`] is the phone frame's, the guaranteed limits
//! unchanged. Each also needs a few optional features, [`FLOOR_FEATURES`] and
//! [`HANDHELD_FEATURES`], which Bevy's bloom and occlusion cannot draw
//! without. `tests/webgpu_limits.rs` holds every
//! pipeline the plugin builds to them on wgpu's noop device, and
//! `web/webgpu-check.mjs` refuses a browser whose adapter offers less before
//! the module is fetched.
//!
//! [`held_to_browser`] opens a native adapter as a browser would see it, so a
//! game can catch on its own machine what a browser refuses:
//!
//! ```no_run
//! use ashlar_bevy::browser::{BROWSER_LIMITS, held_to_browser};
//! use bevy::{prelude::*, render::RenderPlugin};
//!
//! App::new().add_plugins(DefaultPlugins.set(RenderPlugin {
//!     render_creation: held_to_browser(BROWSER_LIMITS).into(),
//!     ..default()
//! }));
//! ```
//!
//! One format a browser cannot name at all: wgpu's WebGPU backend has no
//! mapping for `R16Unorm`, which the raw copy of a content step's maps stores
//! height in. On a device without
//! [`TEXTURE_FORMAT_16BIT_NORM`](WgpuFeatures::TEXTURE_FORMAT_16BIT_NORM) the
//! plugin narrows such an image to `R16Float` as it arrives. A half float
//! resolves 2^-11 near one, far finer than a parallax step.
//!
//! And one pass a phone's device cannot run: Bevy's environment-map filter
//! wants 6 storage textures. [`prefiltered_environment_light`] builds the same
//! light on the CPU, for the handheld frame.
use bevy::{
    asset::{AssetEvent, RenderAssetUsages},
    light::EnvironmentMapLight,
    prelude::*,
    render::{
        render_resource::{
            Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
        },
        renderer::RenderDevice,
        settings::{WgpuFeatures, WgpuLimits, WgpuSettings},
    },
};

/// What a browser's WebGPU adapter must offer for ashlar's full frame:
/// WebGPU's guaranteed limits with two raised, because Bevy's SSAO needs 5
/// storage textures, its environment-map filter 6, and the surface 18 sampled
/// textures beside an environment map, SSAO and two prepasses.
pub const BROWSER_LIMITS: WgpuLimits = WgpuLimits {
    max_sampled_textures_per_shader_stage: 24,
    max_storage_textures_per_shader_stage: 8,
    ..WgpuLimits::defaults()
};

/// What the handheld frame must fit: WebGPU's guaranteed limits, unchanged,
/// so every WebGPU adapter that also has [`HANDHELD_FEATURES`] draws it.
pub const HANDHELD_LIMITS: WgpuLimits = WgpuLimits::defaults();

/// The optional features the full frame needs beside [`BROWSER_LIMITS`].
///
/// Two of Bevy 0.19's passes cannot do without one, whatever the device. Bloom
/// draws into an `Rg11b10Ufloat` texture, which wants
/// `RG11B10UFLOAT_RENDERABLE`, and the slice blooms in every look by night and
/// in two of three by day. Screen-space occlusion samples its `R32Float` depth
/// through a filtering binding, which wants `FLOAT32_FILTERABLE`. Without
/// either, a texture or bind group is a validation error, and Bevy's default
/// error handler quits.
///
/// `web/webgpu-check.mjs` refuses an adapter without these, and
/// `tests/webgpu_limits.rs` holds that they are exactly what is needed: the
/// frame draws on a device with only these, and not without any one of them.
pub const FLOOR_FEATURES: WgpuFeatures =
    WgpuFeatures::RG11B10UFLOAT_RENDERABLE.union(WgpuFeatures::FLOAT32_FILTERABLE);

/// The optional features the handheld frame needs beside
/// [`HANDHELD_LIMITS`]: bloom's, as [`FLOOR_FEATURES`] explains, because the
/// web demo blooms by night on a phone too. It has no occlusion pass, so no
/// filtered float depth.
pub const HANDHELD_FEATURES: WgpuFeatures = WgpuFeatures::RG11B10UFLOAT_RENDERABLE;

/// The optional features wgpu 29's WebGPU backend can ever report
/// (`FEATURES_MAPPING`, `wgpu/src/backend/webgpu.rs`): WebGPU's mask without
/// `IMMEDIATES` and `PRIMITIVE_INDEX`, which that backend never maps.
#[must_use]
pub fn browser_features() -> WgpuFeatures {
    // In the order of `FEATURES_MAPPING`, `wgpu-29.0.4/src/backend/webgpu.rs:714`.
    WgpuFeatures::DEPTH_CLIP_CONTROL
        | WgpuFeatures::DEPTH32FLOAT_STENCIL8
        | WgpuFeatures::TEXTURE_COMPRESSION_BC
        | WgpuFeatures::TEXTURE_COMPRESSION_BC_SLICED_3D
        | WgpuFeatures::TEXTURE_COMPRESSION_ETC2
        | WgpuFeatures::TEXTURE_COMPRESSION_ASTC
        | WgpuFeatures::TEXTURE_COMPRESSION_ASTC_SLICED_3D
        | WgpuFeatures::TIMESTAMP_QUERY
        | WgpuFeatures::INDIRECT_FIRST_INSTANCE
        | WgpuFeatures::SHADER_F16
        | WgpuFeatures::RG11B10UFLOAT_RENDERABLE
        | WgpuFeatures::BGRA8UNORM_STORAGE
        | WgpuFeatures::FLOAT32_FILTERABLE
        | WgpuFeatures::FLOAT32_BLENDABLE
        | WgpuFeatures::DUAL_SOURCE_BLENDING
        | WgpuFeatures::CLIP_DISTANCES
}

/// Renderer settings that hold a native adapter to a browser's: `limits` as
/// the upper bound (`constrained_limits`), and every feature a browser cannot
/// have disabled. A game uses it to catch natively what a browser refuses.
///
/// Bevy still asks the adapter for its own features and limits, as it does in
/// a browser, and then takes away what these settings forbid. One feature a
/// browser never grants stays: `TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES`.
/// Bevy 0.19 picks some formats from what the *adapter* says it can do, such
/// as the `R16Float` storage texture of its occlusion pass, and a native
/// adapter says more than a browser's. Without the feature the device would
/// refuse what Bevy built from that answer. So these settings do not catch a
/// format a browser cannot store or filter; `tests/webgpu_limits.rs` does, on a
/// device that has exactly a browser's features.
#[must_use]
pub fn held_to_browser(limits: WgpuLimits) -> WgpuSettings {
    let kept = browser_features() | WgpuFeatures::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES;
    WgpuSettings {
        constrained_limits: Some(limits),
        disabled_features: Some(WgpuFeatures::all().difference(kept)),
        ..default()
    }
}

/// Rewrites each arriving `R16Unorm` image as `R16Float` on a device that has
/// no 16-bit normalised textures; see the [module documentation](self).
///
/// It runs after the asset events of the frame are sent, so the extraction of
/// the same frame prepares the narrowed image. The write is untracked: the
/// image has not been uploaded yet, and a `Modified` event would upload it a
/// second time. The mip levels and the view are left as they are.
pub(crate) fn narrow_unorm16_images(
    device: Res<RenderDevice>,
    mut events: MessageReader<AssetEvent<Image>>,
    mut images: ResMut<Assets<Image>>,
) {
    if device
        .features()
        .contains(WgpuFeatures::TEXTURE_FORMAT_16BIT_NORM)
    {
        events.clear();
        return;
    }
    for event in events.read() {
        let (AssetEvent::Added { id } | AssetEvent::LoadedWithDependencies { id }) = *event else {
            continue;
        };
        if let Some(image) = images.get_mut_untracked(id) {
            narrow(image);
        }
    }
}

/// `image` as `R16Float` if it is `R16Unorm`, each texel the half float
/// nearest its value; any other image unchanged.
pub(crate) fn narrow(image: &mut Image) {
    if image.texture_descriptor.format != TextureFormat::R16Unorm {
        return;
    }
    if let Some(data) = image.data.as_mut() {
        for texel in data.as_chunks_mut::<2>().0 {
            *texel = narrowed(u16::from_le_bytes(*texel)).to_le_bytes();
        }
    }
    image.texture_descriptor.format = TextureFormat::R16Float;
    // A view that names the format has to name the new one, or the view and
    // the texture disagree.
    if let Some(view) = image.texture_view_descriptor.as_mut()
        && view.format == Some(TextureFormat::R16Unorm)
    {
        view.format = Some(TextureFormat::R16Float);
    }
}

/// The half float nearest `value / 65535`.
fn narrowed(value: u16) -> half::f16 {
    half::f16::from_f32(f32::from(value) / f32::from(u16::MAX))
}

/// The edge of the coarse cube a rough specular mip is summed from.
const SPECULAR_SOURCE: u32 = 16;

/// The edge of the irradiance cube, and of the cube it is summed from.
const IRRADIANCE: (u32, u32) = (16, 8);

/// An environment light filtered on the CPU from `cubemap`, at `intensity`,
/// for a device that cannot run Bevy's compute filter.
///
/// `GeneratedEnvironmentMapLight` filters its cubemap in a compute pass that
/// writes 6 storage textures. On a device with fewer, such as one held to
/// [`HANDHELD_LIMITS`], Bevy turns the pass off with an `info!` and the camera
/// never gets its light, so every face away from the sun goes dark. This
/// builds the two maps that pass would, laid out as Bevy reads them: an
/// irradiance cube, the cosine-weighted mean of the sky about each direction,
/// and a specular cube whose mip `m` of `n` is the GGX lobe of perceptual
/// roughness `m / (n - 1)`.
///
/// It sums texels rather than sampling the lobe, and on a coarse copy of the
/// cubemap, which suits a smooth sky and not a sharp one. The first mip below
/// the top is a box filter of it, because that lobe is no wider than a texel.
/// For a 64-texel sky this is some four million lobe evaluations, once.
///
/// # Panics
///
/// When `cubemap` is not a six-layer `Rgba16Float` image with its pixels and a
/// square power-of-two edge.
#[must_use]
pub fn prefiltered_environment_light(
    images: &mut Assets<Image>,
    cubemap: &Image,
    intensity: f32,
) -> EnvironmentMapLight {
    let source = Cube::from_image(cubemap);
    let levels = source.side.ilog2() + 1;
    let coarse = |side: u32| {
        let mut cube = source.clone();
        while cube.side > side {
            cube = cube.halved();
        }
        cube
    };

    let mut specular = vec![source.clone()];
    if levels > 1 {
        specular.push(source.halved());
    }
    let rough = coarse(SPECULAR_SOURCE);
    for level in 2..levels {
        #[expect(clippy::cast_precision_loss, reason = "a mip index, below 16")]
        let alpha = (level as f32 / (levels - 1) as f32).powi(2);
        specular.push(rough.convolved(source.side >> level, |normal, light| {
            ggx_weight(normal, light, alpha)
        }));
    }
    let diffuse =
        coarse(IRRADIANCE.1).convolved(IRRADIANCE.0, |normal, light| normal.dot(light).max(0.0));

    EnvironmentMapLight {
        diffuse_map: images.add(cube_image(&[diffuse])),
        specular_map: images.add(cube_image(&specular)),
        intensity,
        ..default()
    }
}

/// The weight of light from `light` in the specular lobe about `normal`, seen
/// from `normal` itself: the GGX distribution of the half vector, the cosine
/// and Smith's masking. It is what the importance sampling of Bevy's filter
/// sums, written as a weight over directions.
fn ggx_weight(normal: Vec3, light: Vec3, alpha: f32) -> f32 {
    let cosine = normal.dot(light);
    if cosine <= 0.0 {
        return 0.0;
    }
    let half_cosine = normal.dot((normal + light).normalize());
    let alpha2 = alpha * alpha;
    let d = alpha2 / (half_cosine * half_cosine * (alpha2 - 1.0) + 1.0).powi(2);
    let masking = 2.0 * cosine / (cosine + (alpha2 + (1.0 - alpha2) * cosine * cosine).sqrt());
    d * cosine * masking
}

/// One cube of linear RGB texels, face by face, `side` texels on an edge.
#[derive(Clone)]
struct Cube {
    side: u32,
    texels: Vec<Vec3>,
}

impl Cube {
    /// The top mip of each face of `image`.
    fn from_image(image: &Image) -> Self {
        let descriptor = &image.texture_descriptor;
        let side = descriptor.size.width;
        assert!(
            descriptor.format == TextureFormat::Rgba16Float
                && descriptor.size.depth_or_array_layers == 6
                && descriptor.size.height == side
                && side.is_power_of_two(),
            "a prefiltered environment light wants a square power-of-two Rgba16Float cube"
        );
        let data = image.data.as_deref().expect("the cubemap has its pixels");
        let face_texels = (side * side) as usize;
        // Six faces, each its whole mip chain, one after the other.
        let face_bytes = data.len() / 6;
        let mut texels = Vec::with_capacity(face_texels * 6);
        for face in 0..6 {
            let top = &data[face * face_bytes..][..face_texels * 8];
            texels.extend(top.as_chunks::<8>().0.iter().map(|texel| {
                let channel =
                    |at: usize| half::f16::from_le_bytes([texel[at], texel[at + 1]]).to_f32();
                Vec3::new(channel(0), channel(2), channel(4))
            }));
        }
        Self { side, texels }
    }

    /// The cube at half the edge, each texel the mean of the four under it.
    fn halved(&self) -> Self {
        let side = (self.side / 2).max(1);
        let from = self.side as usize;
        let step = from / side as usize;
        let mut texels = Vec::with_capacity((side * side) as usize * 6);
        for face in 0..6 {
            let base = face * from * from;
            for y in 0..side as usize {
                for x in 0..side as usize {
                    let mut sum = Vec3::ZERO;
                    for dy in 0..step {
                        for dx in 0..step {
                            sum += self.texels[base + (y * step + dy) * from + x * step + dx];
                        }
                    }
                    #[expect(clippy::cast_precision_loss, reason = "one, two or four texels")]
                    texels.push(sum / (step * step) as f32);
                }
            }
        }
        Self { side, texels }
    }

    /// The direction through each texel and the solid angle it covers.
    fn directions(side: u32) -> Vec<(Vec3, f32)> {
        #[expect(clippy::cast_precision_loss, reason = "a cube edge, far below 2^24")]
        let edge = side as f32;
        let mut out = Vec::with_capacity((side * side) as usize * 6);
        for face in 0..6 {
            for y in 0..side {
                for x in 0..side {
                    #[expect(clippy::cast_precision_loss, reason = "a texel index")]
                    let (u, v) = (
                        (x as f32 + 0.5) / edge * 2.0 - 1.0,
                        (y as f32 + 0.5) / edge * 2.0 - 1.0,
                    );
                    // Bevy's `sample_cube_dir`, `bevy_pbr/src/render/utils.wgsl`.
                    let raw = match face {
                        0 => Vec3::new(1.0, -v, -u),
                        1 => Vec3::new(-1.0, -v, u),
                        2 => Vec3::new(u, 1.0, v),
                        3 => Vec3::new(u, -1.0, -v),
                        4 => Vec3::new(u, -v, 1.0),
                        _ => Vec3::new(-u, -v, -1.0),
                    };
                    let solid_angle = (2.0 / edge).powi(2) / (1.0 + u * u + v * v).powf(1.5);
                    out.push((raw.normalize(), solid_angle));
                }
            }
        }
        out
    }

    /// A cube `side` texels on an edge, each texel the mean of this one's
    /// texels under `weight` about its direction.
    fn convolved(&self, side: u32, weight: impl Fn(Vec3, Vec3) -> f32) -> Self {
        let samples: Vec<(Vec3, f32, Vec3)> = Self::directions(self.side)
            .into_iter()
            .zip(&self.texels)
            .map(|((direction, solid_angle), texel)| (direction, solid_angle, *texel))
            .collect();
        let texels = Self::directions(side.max(1))
            .into_iter()
            .map(|(normal, _)| {
                let (mut sum, mut total) = (Vec3::ZERO, 0.0);
                for (light, solid_angle, texel) in &samples {
                    let w = weight(normal, *light) * solid_angle;
                    sum += *texel * w;
                    total += w;
                }
                if total > 0.0 { sum / total } else { Vec3::ZERO }
            })
            .collect();
        Self {
            side: side.max(1),
            texels,
        }
    }
}

/// A cube image of `mips`, the first the largest, each half the last.
fn cube_image(mips: &[Cube]) -> Image {
    let side = mips[0].side;
    let mut data = Vec::new();
    // Bevy uploads layer by layer, each layer's whole mip chain in turn.
    for face in 0..6 {
        for mip in mips {
            let face_texels = (mip.side * mip.side) as usize;
            for texel in &mip.texels[face * face_texels..][..face_texels] {
                for channel in [texel.x, texel.y, texel.z, 1.0] {
                    data.extend_from_slice(&half::f16::from_f32(channel).to_le_bytes());
                }
            }
        }
    }
    let levels = u32::try_from(mips.len()).expect("a mip chain is short");
    let mut image = Image::new_uninit(
        Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::default(),
    );
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = levels;
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        mip_level_count: Some(levels),
        ..default()
    });
    image
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{
        asset::RenderAssetUsages,
        render::render_resource::{Extent3d, TextureDimension},
    };

    #[test]
    fn narrowing_keeps_the_ends_and_the_order() {
        assert_eq!(narrowed(0).to_f32(), 0.0);
        assert_eq!(narrowed(u16::MAX).to_f32(), 1.0);
        // A fixed stream of 4096 samples, sorted: the narrowed values never
        // run backwards, and each stays within a half float's step of the
        // value it came from.
        let mut state = 0x2545_f491_u32;
        let mut samples: Vec<u16> = (0..4096)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                let [_, _, low, high] = state.to_le_bytes();
                u16::from_le_bytes([low, high])
            })
            .collect();
        samples.sort_unstable();
        let mut last = 0.0;
        for sample in samples {
            let value = narrowed(sample).to_f32();
            assert!(value >= last, "{sample} narrowed to {value}, below {last}");
            let exact = f32::from(sample) / f32::from(u16::MAX);
            assert!((value - exact).abs() <= 1.0 / 2048.0, "{sample}: {value}");
            last = value;
        }
    }

    /// An app with `device` as its render device, the narrowing system and a
    /// one-texel image of each of `formats`; the formats after one frame.
    fn after_a_frame(features: WgpuFeatures, formats: &[TextureFormat]) -> Vec<TextureFormat> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::NOOP,
            backend_options: wgpu::BackendOptions {
                noop: wgpu::NoopBackendOptions {
                    enable: true,
                    ..default()
                },
                ..default()
            },
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = bevy::tasks::block_on(
            instance.request_adapter(&wgpu::RequestAdapterOptions::default()),
        )
        .expect("wgpu's noop backend offers an adapter");
        let (device, _queue) =
            bevy::tasks::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                required_features: features,
                required_limits: BROWSER_LIMITS,
                ..default()
            }))
            .expect("the noop adapter takes the browser floor");

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .insert_resource(RenderDevice::from(device))
            .add_systems(
                PostUpdate,
                narrow_unorm16_images.after(bevy::asset::AssetEventSystems),
            );
        // Handles and not ids: an image nothing holds is dropped in the frame.
        let handles: Vec<Handle<Image>> = formats
            .iter()
            .map(|format| {
                let size = format
                    .block_copy_size(None)
                    .expect("an uncompressed format");
                let bytes = vec![0xff; size as usize];
                let image = Image::new(
                    Extent3d::default(),
                    TextureDimension::D2,
                    bytes,
                    *format,
                    RenderAssetUsages::default(),
                );
                app.world_mut().resource_mut::<Assets<Image>>().add(image)
            })
            .collect();
        app.update();
        let images = app.world().resource::<Assets<Image>>();
        handles
            .iter()
            .map(|handle| {
                images
                    .get(handle)
                    .expect("the image stays")
                    .texture_descriptor
                    .format
            })
            .collect()
    }

    #[test]
    fn narrowing_leaves_other_formats_and_capable_devices_alone() {
        let formats = [TextureFormat::R16Unorm, TextureFormat::Rgba8Unorm];
        assert_eq!(
            after_a_frame(WgpuFeatures::TEXTURE_FORMAT_16BIT_NORM, &formats),
            formats,
            "a device with 16-bit normalised textures keeps them"
        );
        assert_eq!(
            after_a_frame(browser_features(), &formats),
            [TextureFormat::R16Float, TextureFormat::Rgba8Unorm],
            "a browser's device narrows the 16-bit map and nothing else"
        );
    }

    /// A 16-texel cube lit only from above: its `+Y` face is one, the rest
    /// nought.
    fn lit_from_above() -> Image {
        let mut data = Vec::new();
        for face in 0..6 {
            let value = if face == 2 { 1.0 } else { 0.0 };
            for _ in 0..16 * 16 {
                for channel in [value, value, value, 1.0] {
                    data.extend_from_slice(&half::f16::from_f32(channel).to_le_bytes());
                }
            }
        }
        Image::new(
            Extent3d {
                width: 16,
                height: 16,
                depth_or_array_layers: 6,
            },
            TextureDimension::D2,
            data,
            TextureFormat::Rgba16Float,
            RenderAssetUsages::default(),
        )
    }

    /// The red channel at the centre of `face` in `mip` of a cube image laid
    /// out as Bevy uploads it, layer by layer.
    fn centre(image: &Image, face: usize, mip: u32) -> f32 {
        let side = image.texture_descriptor.size.width;
        let levels = image.texture_descriptor.mip_level_count;
        let texels = |level: u32| ((side >> level).max(1) as usize).pow(2);
        let face_texels: usize = (0..levels).map(texels).sum();
        let before: usize = (0..mip).map(texels).sum();
        let edge = (side >> mip).max(1) as usize;
        let at = face * face_texels + before + (edge / 2) * edge + edge / 2;
        let data = image.data.as_deref().expect("pixels");
        half::f16::from_le_bytes([data[at * 8], data[at * 8 + 1]]).to_f32()
    }

    #[test]
    fn the_prefiltered_light_is_laid_out_as_bevy_reads_it() {
        let mut images = Assets::<Image>::default();
        let light = prefiltered_environment_light(&mut images, &lit_from_above(), 900.0);
        assert!((light.intensity - 900.0).abs() < f32::EPSILON);
        for (handle, side, levels) in [(&light.specular_map, 16, 5), (&light.diffuse_map, 16, 1)] {
            let image = images.get(handle).expect("the map is added");
            let descriptor = &image.texture_descriptor;
            assert_eq!(descriptor.format, TextureFormat::Rgba16Float);
            assert_eq!(
                (descriptor.size.width, descriptor.size.height),
                (side, side)
            );
            assert_eq!(descriptor.size.depth_or_array_layers, 6);
            assert_eq!(descriptor.mip_level_count, levels);
            let view = image.texture_view_descriptor.as_ref().expect("a view");
            assert_eq!(view.dimension, Some(TextureViewDimension::Cube));
            assert_eq!(view.mip_level_count, Some(levels));
            let texels: u32 = (0..levels).map(|level| (side >> level).pow(2)).sum();
            assert_eq!(
                image.data.as_ref().map(Vec::len),
                Some(texels as usize * 6 * 8)
            );
        }
    }

    /// Light from above reaches an upward face most, a sideways one less and
    /// a downward one not at all, and rougher mips spread it further.
    #[test]
    fn the_prefiltered_light_follows_the_sky() {
        let mut images = Assets::<Image>::default();
        let light = prefiltered_environment_light(&mut images, &lit_from_above(), 1.0);
        let diffuse = images.get(&light.diffuse_map).expect("diffuse");
        let (up, side, down) = (
            centre(diffuse, 2, 0),
            centre(diffuse, 0, 0),
            centre(diffuse, 3, 0),
        );
        assert!(
            up > side && side > 0.0 && down == 0.0,
            "up {up}, side {side}, down {down}"
        );
        // The face straight above holds 0.555 of the cosine-weighted
        // hemisphere about it, and the rest of that hemisphere is dark.
        assert!((0.5..0.61).contains(&up), "{up}");

        let specular = images.get(&light.specular_map).expect("specular");
        assert_eq!(centre(specular, 2, 0), 1.0, "the top mip is the sky itself");
        assert_eq!(centre(specular, 0, 0), 0.0);
        let sideways: Vec<f32> = (2..5).map(|mip| centre(specular, 0, mip)).collect();
        assert!(
            sideways.windows(2).all(|pair| pair[0] < pair[1]) && sideways[0] >= 0.0,
            "a sideways face gathers more of the sky as the lobe widens: {sideways:?}"
        );
        assert!(centre(specular, 2, 4) < 1.0 && centre(specular, 3, 4) < sideways[2]);
    }
}
