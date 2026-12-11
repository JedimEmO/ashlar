//! Impostors: a prop drawn far away as one quad wearing pictures of itself.
//!
//! `ashlar-impostor` bakes a prop into a hemi-octahedral atlas: a square grid
//! of frames, each an orthographic picture from one direction, with a normal
//! and a depth per texel (ADR 0007). This module draws one. It is the game
//! half and it is featureless: what it reads is two images and an
//! [`ImpostorLayout`], and nothing about how they were baked, so a game draws
//! baked impostors with no rasteriser in its tree.
//!
//! # How one is drawn
//!
//! **The quad faces the camera.** [`impostor_quad`] is four vertices whose
//! UVs name the corners, and the vertex stage places them on the plane through
//! the instance's bounding-sphere centre facing the camera, `2 * radius *
//! scale` across and a little wider up close, where a perspective camera sees
//! more of a sphere than its radius. The mesh's own positions are never drawn:
//! they span the bounding sphere's box, which is what Bevy's frustum culling
//! and `VisibilityRange` read.
//!
//! **Three frames, chosen per instance.** The direction from the centre to the
//! camera, in the instance's own frame, is mapped onto the grid, and the three
//! frames of the grid triangle it lands in are blended by their barycentric
//! weights: [`ImpostorLayout::blend`] is the same arithmetic in Rust. It is per
//! instance rather than per fragment so that every fragment of one impostor
//! reads the same three frames and the texture derivatives never jump.
//!
//! **Each frame is read where the fragment's own ray meets it.** A fragment's
//! view ray is intersected with each frame's plane through the centre, and the
//! frame's depth there moves the intersection to where the surface is (two
//! fixed-point parallax steps), so the three pictures line up on the prop
//! rather than on the quad. Colour is blended weighted by each frame's alpha, alpha by the
//! weights alone, and the result is cut out at [`ImpostorUniform`]'s cutoff.
//!
//! **Lit by the same sun.** The blended normal is rotated into the world and
//! handed to Bevy's own `apply_pbr_lighting` through the base
//! [`StandardMaterial`], so roughness, fog, diffuse transmission, shadows
//! received and every light are the standard material's; the atlas supplies
//! the base colour and the normal and nothing else.
//!
//! # What it does not do
//!
//! - **Cast shadows.** A billboard turned to face a light is a different
//!   picture from the one the camera sees, and its shadow swims as the camera
//!   moves, so [`ImpostorExtension`] declares no shadow pass at all and an
//!   impostor needs no `NotShadowCaster`. A prop's shadow at distance is the
//!   game's to draw: a cheap proxy shape, or nothing past the shadow cascades.
//! - **Write depth per texel.** The quad's depth is the centre plane's, so an
//!   impostor intersects the ground and its neighbours as a flat card through
//!   its middle. Writing the baked depth would cost every impostor pixel its
//!   early depth test.
//! - **Deferred shading.** The material is always forward; a deferred camera
//!   draws it in its forward pass beside the deferred geometry.
//!
//! # The prepass
//!
//! A depth, normal or motion-vector prepass (TAA wants the last two) draws the
//! same billboard with the same cut-out, writes the impostor's normal and
//! reports the instance's own movement as motion. A billboard also turns as
//! the camera moves, and that turn is not reported; at the distances an
//! impostor is drawn from it is a fraction of a texel.

use ashlar::impostor::ImpostorLayout;
use bevy::{
    asset::{RenderAssetUsages, uuid::Uuid},
    image::{
        ImageAddressMode, ImageFilterMode, ImageLoaderSettings, ImageSampler,
        ImageSamplerDescriptor,
    },
    material::OpaqueRendererMethod,
    mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology},
    pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline},
    prelude::*,
    render::render_resource::{
        AsBindGroup, Extent3d, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
        TextureDataOrder, TextureDimension, TextureFormat,
    },
    shader::{Shader, ShaderRef},
};

/// The alpha an impostor is cut at unless its material says otherwise.
///
/// A half, which is the alpha `ashlar-impostor`'s mip chain holds each frame's
/// coverage at; cutting anywhere else draws a prop that thins or thickens with
/// distance.
pub const IMPOSTOR_CUTOFF: f32 = 0.5;

/// The id the impostor shader is registered under.
///
/// A random constant, like the strand wind's and the compiled graphs', so it
/// collides with nothing Bevy or another crate registers.
const IMPOSTOR_SHADER: Uuid = Uuid::from_u128(0x6a1d_52c3_0e9f_4b27_a4d1_91e0_3c7b_5f28);

/// A weak handle to the shader. The plugin's insert owns the asset.
fn shader_handle() -> Handle<Shader> {
    Handle::Uuid(IMPOSTOR_SHADER, std::marker::PhantomData)
}

/// The uniform block the shader reads, as three `vec4` rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub struct ImpostorUniform {
    /// Frames across, its reciprocal, texels across a frame, and one where
    /// the grid is hemispherical or zero where it covers the sphere.
    pub grid: Vec4,
    /// The bounding sphere's centre in the prop's frame, and its radius.
    pub sphere: Vec4,
    /// The alpha cutoff, the parallax step's strength (one for the baked
    /// depth, zero to read every frame at its centre plane), and two unused.
    pub shading: Vec4,
}

impl ImpostorUniform {
    /// The rows for `layout`, cut at [`IMPOSTOR_CUTOFF`] with parallax on.
    #[allow(
        clippy::cast_precision_loss,
        reason = "frame counts and sizes are small whole numbers"
    )]
    pub fn new(layout: &ImpostorLayout) -> Self {
        let frames = layout.frames.max(2) as f32;
        Self {
            grid: Vec4::new(
                frames,
                frames.recip(),
                layout.frame_px.max(1) as f32,
                if layout.hemispherical { 1.0 } else { 0.0 },
            ),
            sphere: Vec3::from_array(layout.centre).extend(layout.radius),
            shading: Vec4::new(IMPOSTOR_CUTOFF, 1.0, 0.0, 0.0),
        }
    }
}

/// The impostor half of an [`ImpostorMaterial`]: the atlas and its layout.
#[derive(Asset, AsBindGroup, Clone, Debug, TypePath)]
pub struct ImpostorExtension {
    /// The layout and the shading settings.
    #[uniform(100)]
    pub uniform: ImpostorUniform,
    /// The albedo atlas: sRGB colour, straight alpha.
    #[texture(101)]
    #[sampler(102)]
    pub albedo: Handle<Image>,
    /// The normal and depth atlas, linear, read with the albedo's sampler.
    #[texture(103)]
    pub normal_depth: Handle<Image>,
}

/// A baked impostor's material: a [`StandardMaterial`] for the lighting, with
/// a vertex stage that turns a quad to the camera and a fragment that reads the
/// atlas.
///
/// The base material's colour tints the atlas and its roughness, metallic,
/// reflectance, diffuse transmission and fog settings apply as they would to
/// the prop. Its alpha mode is the cut-out and its textures are not read.
pub type ImpostorMaterial = ExtendedMaterial<StandardMaterial, ImpostorExtension>;

impl MaterialExtension for ImpostorExtension {
    fn vertex_shader() -> ShaderRef {
        shader_handle().into()
    }

    fn fragment_shader() -> ShaderRef {
        shader_handle().into()
    }

    fn prepass_vertex_shader() -> ShaderRef {
        shader_handle().into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        shader_handle().into()
    }

    /// No shadow pass: see the module documentation.
    fn enable_shadows() -> bool {
        false
    }

    /// The vertex stage reads the corner from the UVs and ignores the rest of
    /// the mesh, and both passes read the two attributes at the same
    /// locations, so the layout is the same two attributes in either.
    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.vertex.buffers = vec![layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            Mesh::ATTRIBUTE_UV_0.at_shader_location(1),
        ])?];
        Ok(())
    }
}

/// An impostor material over two atlas images, with the base settings a
/// far-away prop wants.
///
/// Rough and dielectric, because a prop far enough away to be an impostor has
/// no highlight worth the name; cut out at [`IMPOSTOR_CUTOFF`]; unculled,
/// because the quad always faces the camera and its winding is whatever the
/// billboard made it; forward, always. Change the base fields after for a
/// tint, leaves' diffuse transmission, or a different cutoff (set both
/// `base.alpha_mode` and `extension.uniform.shading.x`).
pub fn impostor_material(
    layout: &ImpostorLayout,
    albedo: Handle<Image>,
    normal_depth: Handle<Image>,
) -> ImpostorMaterial {
    ImpostorMaterial {
        base: StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 0.9,
            metallic: 0.0,
            reflectance: 0.3,
            alpha_mode: AlphaMode::Mask(IMPOSTOR_CUTOFF),
            cull_mode: None,
            opaque_render_method: OpaqueRendererMethod::Forward,
            ..default()
        },
        extension: ImpostorExtension {
            uniform: ImpostorUniform::new(layout),
            albedo,
            normal_depth,
        },
    }
}

/// The mesh every instance of one impostor draws.
///
/// Two triangles whose UVs are the quad's corners, `(0, 0)` at the top left,
/// which is all the vertex stage reads. The positions are four corners of the
/// bounding sphere's box, chosen so the mesh's bounding box *is* that box:
/// Bevy culls and measures visibility ranges from the mesh's bounds, and the
/// billboard it becomes is somewhere inside them whatever the camera does.
pub fn impostor_quad(layout: &ImpostorLayout) -> Mesh {
    let c = Vec3::from_array(layout.centre);
    let r = layout.radius;
    let positions = vec![
        (c + Vec3::new(-r, r, -r)).to_array(),
        (c + Vec3::new(r, r, r)).to_array(),
        (c + Vec3::new(r, -r, -r)).to_array(),
        (c + Vec3::new(-r, -r, r)).to_array(),
    ];
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    // Unread; present because Bevy's normal prepass warns about a mesh
    // without them.
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0_f32, 0.0, 1.0]; 4])
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_UV_0,
        vec![[0.0_f32, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
    )
    .with_inserted_indices(Indices::U16(vec![0, 3, 2, 0, 2, 1]))
}

/// The two images of an impostor atlas, made in memory.
#[derive(Debug)]
pub struct ImpostorImages {
    /// The albedo, `Rgba8UnormSrgb`.
    pub albedo: Image,
    /// The normal and depth, `Rgba8Unorm`.
    pub normal_depth: Image,
}

/// Images from the levels of both maps, largest first, as
/// `ashlar_impostor::ImpostorAtlas::mips` answers them: `size` is level 0's
/// width and height, and each level is four bytes a texel.
///
/// For a tool or a test that baked in memory. A game loads the KTX2 files the
/// content step wrote, with [`load_impostor_images`].
pub fn impostor_images(size: u32, albedo: &[Vec<u8>], normal_depth: &[Vec<u8>]) -> ImpostorImages {
    ImpostorImages {
        albedo: chained(albedo, size, TextureFormat::Rgba8UnormSrgb),
        normal_depth: chained(normal_depth, size, TextureFormat::Rgba8Unorm),
    }
}

/// Load an impostor's two KTX2 files with the colour spaces and the sampler
/// the material expects: sRGB albedo, linear normal and depth, clamped and
/// trilinear.
pub fn load_impostor_images(
    server: &AssetServer,
    albedo: impl Into<String>,
    normal_depth: impl Into<String>,
) -> (Handle<Image>, Handle<Image>) {
    let load = |path: String, srgb: bool| {
        server
            .load_builder()
            .with_settings(move |settings: &mut ImageLoaderSettings| {
                settings.is_srgb = srgb;
                // Only the GPU samples an atlas; a main-world copy would sit
                // in memory for good (wasm linear memory never shrinks).
                settings.asset_usage = RenderAssetUsages::RENDER_WORLD;
                settings.sampler = ImageSampler::Descriptor(sampler());
            })
            .load(path)
    };
    (load(albedo.into(), true), load(normal_depth.into(), false))
}

/// Clamped rather than repeating, because a frame's neighbour is a different
/// picture; trilinear, because the chain is what an impostor mostly draws.
fn sampler() -> ImageSamplerDescriptor {
    ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        min_filter: ImageFilterMode::Linear,
        mag_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    }
}

/// One mip chain as an image.
fn chained(mips: &[Vec<u8>], size: u32, format: TextureFormat) -> Image {
    let mut image = Image::new_uninit(
        Extent3d {
            width: size.max(1),
            height: size.max(1),
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = u32::try_from(mips.len()).unwrap_or(1).max(1);
    image.data_order = TextureDataOrder::MipMajor;
    image.data = Some(mips.concat());
    image.sampler = ImageSampler::Descriptor(sampler());
    image
}

/// Teaches an app to draw [`ImpostorMaterial`]: the material plugin and the
/// shader.
///
/// [`AshlarPlugin`](crate::baked::AshlarPlugin) adds it, because a prop's last
/// level may be an impostor; a game that draws impostors without that plugin
/// adds this one. Adding it twice, in either order, is harmless: it is not a
/// unique plugin, and the material plugin under it is added once.
pub struct ImpostorPlugin;

impl Plugin for ImpostorPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<MaterialPlugin<ImpostorMaterial>>() {
            app.add_plugins(MaterialPlugin::<ImpostorMaterial>::default());
        }
    }

    fn is_unique(&self) -> bool {
        false
    }

    /// The shader is inserted here rather than in [`Self::build`] for the
    /// strand wind's reason: `Assets<Shader>` is another plugin's, and
    /// `finish` runs after every `build`. An app with no shader assets has no
    /// renderer either, a headless server or test, and draws nothing to need
    /// one for.
    fn finish(&self, app: &mut App) {
        let Some(mut shaders) = app.world_mut().get_resource_mut::<Assets<Shader>>() else {
            return;
        };
        shaders
            .insert(
                shader_handle().id(),
                Shader::from_wesl(wgsl(), "ashlar/impostor.wesl"),
            )
            .unwrap_or_else(|error| panic!("registering the impostor shader: {error}"));
    }
}

/// The shader's text: both passes, both stages, one module.
///
/// `PREPASS_PIPELINE`, which Bevy defines for the prepass and not for the
/// main pass, picks the imports and the fragment entry point; the vertex
/// stage and everything the two fragments share is one text, so the prepass
/// cuts out exactly what the main pass draws.
pub fn wgsl() -> String {
    format!("{IMPORTS}{COMMON}{VERTEX}{FRAGMENT}")
}

const IMPORTS: &str = "\
import bevy_pbr::{
    render::mesh_functions,
    render::mesh_view_bindings::view,
    render::view_transformations::position_world_to_clip,
};
@if(PREPASS_PIPELINE) import bevy_pbr::prepass::io as prepass_io;
@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS) import bevy_pbr::render::pbr_prepass_functions::calculate_motion_vector;
@if(!PREPASS_PIPELINE) import bevy_pbr::{
    render::forward_io::{VertexOutput, FragmentOutput},
    render::pbr_fragment::pbr_input_from_standard_material,
    render::pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    render::pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT,
};
@if(VISIBILITY_RANGE_DITHER) import bevy_pbr::render::pbr_functions::visibility_range_dither;
";

/// The bindings, the mapping and the three-frame read, shared by every stage.
///
/// The mapping functions are `ashlar::impostor`'s, line for line; a test in
/// this crate holds the constants and the shapes of the two against each
/// other.
const COMMON: &str = "\
struct AshlarImpostor {
    grid: vec4<f32>,
    sphere: vec4<f32>,
    shading: vec4<f32>,
};
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> ashlar_impostor: AshlarImpostor;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var ashlar_impostor_albedo: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var ashlar_impostor_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var ashlar_impostor_normal_depth: texture_2d<f32>;

const ASHLAR_IMPOSTOR_POLE: f32 = 0.999;
const ASHLAR_IMPOSTOR_STEPS: u32 = 2u;

struct AshlarImpostorInstance {
    centre: vec3<f32>,
    scale: f32,
    rotation: mat3x3<f32>,
};

struct AshlarImpostorBasis {
    right: vec3<f32>,
    up: vec3<f32>,
};

struct AshlarImpostorSample {
    albedo: vec4<f32>,
    normal: vec3<f32>,
};

struct AshlarImpostorVarying {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec4<f32>,
    @location(1) @interpolate(flat) sphere: vec4<f32>,
    @location(2) @interpolate(flat) axis_x: vec3<f32>,
    @location(3) @interpolate(flat) axis_y: vec3<f32>,
    @location(4) @interpolate(flat) axis_z: vec3<f32>,
    @location(5) @interpolate(flat) instance: u32,
    @if(VISIBILITY_RANGE_DITHER) @location(6) @interpolate(flat) dither: i32,
    @if(MOTION_VECTOR_PREPASS) @location(7) previous: vec4<f32>,
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) @location(8) unclipped: f32,
    // A scatter plant's own tint, packed: `ashlar_plant_tint`. An entity's
    // impostor has none.
    @location(9) @interpolate(flat) tint: f32,
};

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

fn ashlar_impostor_orthographic() -> bool {
    return view.clip_from_view[3].w == 1.0;
}

// The unit direction from a world point towards the camera.
fn ashlar_impostor_toward(point: vec3<f32>) -> vec3<f32> {
    if ashlar_impostor_orthographic() {
        return normalize(view.world_from_view[2].xyz);
    }
    return normalize(view.world_position - point);
}

fn ashlar_impostor_sign(value: vec2<f32>) -> vec2<f32> {
    return select(vec2(1.0), vec2(-1.0), value < vec2(0.0));
}

// A direction in the prop's frame as a point of the unit square.
fn ashlar_impostor_encode(direction: vec3<f32>) -> vec2<f32> {
    if ashlar_impostor.grid.w > 0.5 {
        let d = vec3(direction.x, max(direction.y, 0.0), direction.z);
        let norm = abs(d.x) + abs(d.y) + abs(d.z);
        let p = select(vec2(0.0), d.xz / norm, norm > 0.0);
        return (vec2(p.x + p.y, p.x - p.y) + 1.0) * 0.5;
    }
    let norm = abs(direction.x) + abs(direction.y) + abs(direction.z);
    var p = select(vec2(0.0), direction.xz / norm, norm > 0.0);
    if direction.y < 0.0 {
        p = (1.0 - abs(p.yx)) * ashlar_impostor_sign(p);
    }
    return (p + 1.0) * 0.5;
}

// A point of the unit square as the direction it stands for.
fn ashlar_impostor_decode(grid: vec2<f32>) -> vec3<f32> {
    let g = grid * 2.0 - 1.0;
    if ashlar_impostor.grid.w > 0.5 {
        let p = vec2((g.x + g.y) * 0.5, (g.x - g.y) * 0.5);
        let y = max(1.0 - abs(p.x) - abs(p.y), 0.0);
        return normalize(vec3(p.x, y, p.y));
    }
    let y = 1.0 - abs(g.x) - abs(g.y);
    var xz = g;
    if y < 0.0 {
        xz = (1.0 - abs(g.yx)) * ashlar_impostor_sign(g);
    }
    return normalize(vec3(xz.x, y, xz.y));
}

fn ashlar_impostor_basis(direction: vec3<f32>) -> AshlarImpostorBasis {
    let reference = select(
        vec3(0.0, 1.0, 0.0),
        vec3(0.0, 0.0, -1.0),
        abs(direction.y) > ASHLAR_IMPOSTOR_POLE,
    );
    let right = normalize(cross(reference, direction));
    return AshlarImpostorBasis(right, cross(direction, right));
}

fn ashlar_impostor_instance(world_from_local: mat4x4<f32>) -> AshlarImpostorInstance {
    let x = world_from_local[0].xyz;
    let y = world_from_local[1].xyz;
    let z = world_from_local[2].xyz;
    let scale = max(length(x), max(length(y), length(z)));
    let centre = (world_from_local * vec4(ashlar_impostor.sphere.xyz, 1.0)).xyz;
    return AshlarImpostorInstance(
        centre,
        scale,
        mat3x3(normalize(x), normalize(y), normalize(z)),
    );
}

// One corner of the billboard, in world space. `corner` is -1..1 on both
// axes, y up.
fn ashlar_impostor_corner(instance: AshlarImpostorInstance, corner: vec2<f32>) -> vec3<f32> {
    let radius = ashlar_impostor.sphere.w * instance.scale;
    let toward = ashlar_impostor_toward(instance.centre);
    var right = cross(view.world_from_view[1].xyz, toward);
    if length(right) < 1e-4 {
        right = view.world_from_view[0].xyz;
    }
    right = normalize(right);
    let up = cross(toward, right);
    // A perspective camera sees a sphere's silhouette wider than its radius
    // on the plane through its centre; grow the quad to fit it.
    var grow = 1.0;
    if !ashlar_impostor_orthographic() {
        let distance = length(view.world_position - instance.centre);
        let square = distance * distance;
        grow = min(distance / sqrt(max(square - radius * radius, 0.01 * square)), 4.0);
    }
    return instance.centre + (right * corner.x + up * corner.y) * (radius * grow);
}

fn ashlar_impostor_frame_uv(point: vec3<f32>, basis: AshlarImpostorBasis) -> vec2<f32> {
    let across = 2.0 * ashlar_impostor.sphere.w;
    return vec2(dot(point, basis.right) / across + 0.5, 0.5 - dot(point, basis.up) / across);
}

// A frame's own 0..1 square into the atlas, kept half a texel inside the
// frame so bilinear filtering never reads its neighbour.
fn ashlar_impostor_atlas_uv(frame: vec2<f32>, uv: vec2<f32>) -> vec2<f32> {
    let margin = 0.5 / ashlar_impostor.grid.z;
    return (frame + clamp(uv, vec2(margin), vec2(1.0 - margin))) * ashlar_impostor.grid.y;
}

// One frame's contribution: colour premultiplied by its coverage, coverage,
// and the prop-frame normal weighted the same, all times `weight`.
fn ashlar_impostor_frame(
    frame: vec2<f32>,
    weight: f32,
    point: vec3<f32>,
    ray: vec3<f32>,
) -> AshlarImpostorSample {
    let direction = ashlar_impostor_decode((frame + 0.5) * ashlar_impostor.grid.y);
    let basis = ashlar_impostor_basis(direction);
    let denominator = min(dot(ray, direction), -0.05);
    let along = dot(point, direction);
    // Where the ray crosses the frame's plane through the centre, and the
    // gradients every read of this frame uses, so the parallax steps below
    // cannot jump the mip level at a silhouette.
    let flat = ashlar_impostor_frame_uv(point - ray * (along / denominator), basis);
    let flat_uv = ashlar_impostor_atlas_uv(frame, flat);
    let dx = dpdx(flat_uv);
    let dy = dpdy(flat_uv);
    // Towards where the ray meets the surface this frame saw: read the depth
    // where the ray is, move along the ray to that depth, and again.
    var uv = flat;
    for (var step = 0u; step < ASHLAR_IMPOSTOR_STEPS; step++) {
        let depth = textureSampleGrad(ashlar_impostor_normal_depth, ashlar_impostor_sampler, ashlar_impostor_atlas_uv(frame, uv), dx, dy).a;
        let height = ashlar_impostor.sphere.w * (1.0 - 2.0 * depth) * ashlar_impostor.shading.y;
        uv = ashlar_impostor_frame_uv(point + ray * ((height - along) / denominator), basis);
    }
    let atlas = ashlar_impostor_atlas_uv(frame, uv);
    let albedo = textureSampleGrad(ashlar_impostor_albedo, ashlar_impostor_sampler, atlas, dx, dy);
    let normal = textureSampleGrad(ashlar_impostor_normal_depth, ashlar_impostor_sampler, atlas, dx, dy).xyz * 2.0 - 1.0;
    let inside = all(uv >= vec2(0.0)) && all(uv <= vec2(1.0));
    let coverage = select(0.0, albedo.a, inside) * weight;
    return AshlarImpostorSample(vec4(albedo.rgb * coverage, coverage), normal * coverage);
}

// The three frames nearest the view of this instance, blended, with the
// normal in world space.
fn ashlar_impostor_read(world: vec3<f32>, instance: AshlarImpostorInstance) -> AshlarImpostorSample {
    let inverse = transpose(instance.rotation);
    let toward = inverse * ashlar_impostor_toward(instance.centre);
    var ray = normalize(world - view.world_position);
    if ashlar_impostor_orthographic() {
        ray = -normalize(view.world_from_view[2].xyz);
    }
    ray = inverse * ray;
    let point = inverse * (world - instance.centre) / instance.scale;

    let frames = ashlar_impostor.grid.x;
    let continuous = clamp(
        ashlar_impostor_encode(toward) * frames - 0.5,
        vec2(0.0),
        vec2(frames - 1.0),
    );
    let base = min(floor(continuous), vec2(frames - 2.0));
    let f = continuous - base;
    let lower = f.x + f.y < 1.0;
    let first = select(base + 1.0, base, lower);
    let first_weight = select(f.x + f.y - 1.0, 1.0 - f.x - f.y, lower);
    let beside = select(1.0 - f.y, f.x, lower);
    let below = select(1.0 - f.x, f.y, lower);

    let a = ashlar_impostor_frame(first, first_weight, point, ray);
    let b = ashlar_impostor_frame(base + vec2(1.0, 0.0), beside, point, ray);
    let c = ashlar_impostor_frame(base + vec2(0.0, 1.0), below, point, ray);
    let coverage = a.albedo.a + b.albedo.a + c.albedo.a;
    let colour = (a.albedo.rgb + b.albedo.rgb + c.albedo.rgb) / max(coverage, 1e-5);
    let local = a.normal + b.normal + c.normal;
    var normal = ashlar_impostor_toward(instance.centre);
    if dot(local, local) > 1e-10 {
        normal = instance.rotation * normalize(local);
    }
    return AshlarImpostorSample(vec4(colour, coverage), normal);
}

fn ashlar_impostor_unpack(in: AshlarImpostorVarying) -> AshlarImpostorInstance {
    return AshlarImpostorInstance(
        in.sphere.xyz,
        in.sphere.w,
        mat3x3(in.axis_x, in.axis_y, in.axis_z),
    );
}

";

/// The vertex stage, the same in both passes.
const VERTEX: &str = "\
struct AshlarImpostorVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
};

@vertex
fn vertex(vertex: AshlarImpostorVertex) -> AshlarImpostorVarying {
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    let instance = ashlar_impostor_instance(world_from_local);
    let corner = vec2(vertex.uv.x * 2.0 - 1.0, 1.0 - vertex.uv.y * 2.0);
    let world = ashlar_impostor_corner(instance, corner);

    var out: AshlarImpostorVarying;
    out.clip = position_world_to_clip(world);
    out.world = vec4(world, 1.0);
    out.sphere = vec4(instance.centre, instance.scale);
    out.axis_x = instance.rotation[0];
    out.axis_y = instance.rotation[1];
    out.axis_z = instance.rotation[2];
    out.instance = vertex.instance_index;
    out.tint = -1.0;
    @if(VISIBILITY_RANGE_DITHER) out.dither = mesh_functions::get_visibility_range_dither_level(
        vertex.instance_index,
        world_from_local[3],
    );
    // The instance's own movement; the billboard's turn with the camera is
    // not reported.
    @if(MOTION_VECTOR_PREPASS) let previous = ashlar_impostor_instance(
        mesh_functions::get_previous_world_from_local(vertex.instance_index),
    );
    @if(MOTION_VECTOR_PREPASS) out.previous = vec4(world + previous.centre - instance.centre, 1.0);
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) out.unclipped = out.clip.z;
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) out.clip.z = min(out.clip.z, 1.0);
    return out;
}

";

/// The two fragment stages, one per pass.
const FRAGMENT: &str = "\
@if(PREPASS_PIPELINE && PREPASS_FRAGMENT) @fragment
fn fragment(in: AshlarImpostorVarying) -> prepass_io::FragmentOutput {
    @if(VISIBILITY_RANGE_DITHER) visibility_range_dither(in.clip, in.dither);
    let seen = ashlar_impostor_read(in.world.xyz, ashlar_impostor_unpack(in));
    if seen.albedo.a < ashlar_impostor.shading.x {
        discard;
    }
    var out: prepass_io::FragmentOutput;
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) out.frag_depth = in.unclipped;
    @if(NORMAL_PREPASS) out.normal = vec4(seen.normal * 0.5 + vec3(0.5), 1.0);
    @if(MOTION_VECTOR_PREPASS) out.motion_vector = calculate_motion_vector(in.world, in.previous);
    return out;
}
@if(PREPASS_PIPELINE && !PREPASS_FRAGMENT) @fragment
fn fragment(in: AshlarImpostorVarying) {
    @if(VISIBILITY_RANGE_DITHER) visibility_range_dither(in.clip, in.dither);
    let seen = ashlar_impostor_read(in.world.xyz, ashlar_impostor_unpack(in));
    if seen.albedo.a < ashlar_impostor.shading.x {
        discard;
    }
}
@if(!PREPASS_PIPELINE) @fragment
fn fragment(in: AshlarImpostorVarying) -> FragmentOutput {
    @if(VISIBILITY_RANGE_DITHER) visibility_range_dither(in.clip, in.dither);
    let seen = ashlar_impostor_read(in.world.xyz, ashlar_impostor_unpack(in));
    if seen.albedo.a < ashlar_impostor.shading.x {
        discard;
    }
    // Bevy's own input from the base material, with the impostor's normal in
    // place of a vertex normal and its colour under the base's tint.
    var standard: VertexOutput;
    standard.position = in.clip;
    standard.world_position = in.world;
    standard.world_normal = seen.normal;
    @if(VERTEX_OUTPUT_INSTANCE_INDEX) standard.instance_index = in.instance;
    var pbr_input = pbr_input_from_standard_material(standard, true);
    pbr_input.material.base_color = vec4(pbr_input.material.base_color.rgb * seen.albedo.rgb * ashlar_plant_tint(in.tint), 1.0);
    var out: FragmentOutput;
    if (pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_UNLIT_BIT) == 0u {
        out.color = apply_pbr_lighting(pbr_input);
    } else {
        out.color = pbr_input.material.base_color;
    }
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
";

#[cfg(test)]
mod tests {
    #![allow(
        clippy::float_cmp,
        reason = "constants written out and copied through; a margin would pass a wrong one"
    )]
    use super::*;
    use bevy::camera::primitives::MeshAabb;

    fn layout() -> ImpostorLayout {
        ImpostorLayout {
            frames: 12,
            frame_px: 256,
            radius: 3.0,
            centre: [0.0, 2.5, 0.0],
            hemispherical: true,
        }
    }

    /// A scatter plant's tint is read back the same way on its mesh and on its
    /// impostor, so a tree keeps its colour as it changes rung: the two
    /// shaders have the same function body.
    #[test]
    fn a_plant_s_tint_is_read_alike_near_and_far() {
        fn body<'a>(source: &'a str, name: &str) -> &'a str {
            let start = source
                .find(&format!("fn {name}("))
                .unwrap_or_else(|| panic!("no `{name}`"));
            let from = start + source[start..].find('{').expect("a body");
            let to = from + source[from..].find("\n}").expect("an end");
            &source[from..to]
        }
        let text = wgsl();
        let far = body(&text, "ashlar_plant_tint");
        assert!(far.contains("(bits >> 6u) & 63u"), "{far}");
        assert_eq!(far, body(crate::anti_tiling::WGSL, "ashlar_plant_tint"));
        assert!(text.contains("ashlar_plant_tint(in.tint)"));
    }

    #[test]
    fn the_uniform_carries_the_layout_and_the_cutoff() {
        let uniform = ImpostorUniform::new(&layout());
        assert_eq!(uniform.grid, Vec4::new(12.0, 1.0 / 12.0, 256.0, 1.0));
        assert_eq!(uniform.sphere, Vec4::new(0.0, 2.5, 0.0, 3.0));
        assert_eq!(uniform.shading.x, IMPOSTOR_CUTOFF);
        let sphere = ImpostorLayout {
            hemispherical: false,
            ..layout()
        };
        assert_eq!(ImpostorUniform::new(&sphere).grid.w, 0.0);
    }

    #[test]
    fn the_quad_bounds_the_sphere_and_names_its_corners_by_uv() {
        let mesh = impostor_quad(&layout());
        let aabb = mesh.get_aabb().expect("positions");
        assert_eq!(Vec3::from(aabb.min()), Vec3::new(-3.0, -0.5, -3.0));
        assert_eq!(Vec3::from(aabb.max()), Vec3::new(3.0, 5.5, 3.0));
        assert_eq!(mesh.indices().map(Indices::len), Some(6));
        let Some(bevy::mesh::VertexAttributeValues::Float32x2(uvs)) =
            mesh.attribute(Mesh::ATTRIBUTE_UV_0)
        else {
            panic!("the quad has UVs");
        };
        assert_eq!(uvs, &vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
    }

    #[test]
    fn the_shader_mirrors_the_mapping_in_ashlar() {
        let text = wgsl();
        // The pole the basis switches at is the same number on both sides.
        assert!(text.contains(&format!(
            "const ASHLAR_IMPOSTOR_POLE: f32 = {};",
            ashlar::impostor::POLE
        )));
        // Frame centres, not frame corners.
        assert!(text.contains("ashlar_impostor_decode((frame + 0.5) * ashlar_impostor.grid.y)"));
        assert!(text.contains("ashlar_impostor_encode(toward) * frames - 0.5"));
        // Both passes and both stages are in the one module.
        assert!(text.contains("@if(PREPASS_PIPELINE)"));
        assert_eq!(text.matches("@fragment").count(), 3);
        assert_eq!(text.matches("@vertex").count(), 1);
    }

    #[test]
    fn the_plugin_builds_headless_and_the_material_and_quad_are_assets() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Shader>()
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .add_plugins(ImpostorPlugin);
        app.finish();
        app.cleanup();
        assert!(
            app.world()
                .resource::<Assets<Shader>>()
                .contains(shader_handle().id()),
            "the shader is registered under its id"
        );
        let layout = layout();
        let chain = [vec![0_u8; 3072 * 3072 * 4]];
        let pictures = impostor_images(layout.size(), &chain, &chain);
        let world = app.world_mut();
        let albedo = world.resource_mut::<Assets<Image>>().add(pictures.albedo);
        let normal_depth = world
            .resource_mut::<Assets<Image>>()
            .add(pictures.normal_depth);
        let material = world
            .resource_mut::<Assets<ImpostorMaterial>>()
            .add(impostor_material(&layout, albedo, normal_depth));
        let quad = world
            .resource_mut::<Assets<Mesh>>()
            .add(impostor_quad(&layout));
        world.spawn((Mesh3d(quad), MeshMaterial3d(material), Transform::default()));
        app.update();
        app.update();
        let materials = app.world().resource::<Assets<ImpostorMaterial>>();
        let (_, material) = materials.iter().next().expect("one material");
        assert_eq!(material.base.alpha_mode, AlphaMode::Mask(IMPOSTOR_CUTOFF));
        assert_eq!(
            material.base.opaque_render_method,
            OpaqueRendererMethod::Forward
        );
        assert!(!<ImpostorExtension as MaterialExtension>::enable_shadows());
    }

    #[test]
    fn images_carry_the_whole_chain() {
        let levels = |size: usize| {
            let mut chain = Vec::new();
            let mut side = size;
            while side >= 4 {
                chain.push(vec![128_u8; side * side * 4]);
                side /= 2;
            }
            chain
        };
        let chain = levels(48);
        let images = impostor_images(48, &chain, &chain);
        assert_eq!(images.albedo.texture_descriptor.mip_level_count, 4);
        assert_eq!(
            images.albedo.texture_descriptor.format,
            TextureFormat::Rgba8UnormSrgb
        );
        assert_eq!(
            images.normal_depth.texture_descriptor.format,
            TextureFormat::Rgba8Unorm
        );
    }
}
