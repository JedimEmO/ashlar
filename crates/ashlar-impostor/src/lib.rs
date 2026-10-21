//! Impostors: a prop baked into pictures of itself, for drawing far away.
//!
//! A forest's far level cannot be geometry. [`bake`] takes the triangles of a
//! prop's nearest level and the maps they wear, and answers an
//! [`ImpostorAtlas`]: a square grid of frames, each an orthographic picture of
//! the prop from one direction of the hemisphere above it (or of the whole
//! sphere), as two RGBA8 maps. `ashlar-bevy`'s `ImpostorMaterial` draws one
//! camera-facing quad per instance from the three frames nearest the view.
//! ADR 0007 has the decision; [`ashlar::impostor`] has the mapping from a
//! direction to a frame, which is shared with the renderer.
//!
//! # What a frame holds
//!
//! - **Albedo**, sRGB, straight alpha. Alpha is coverage: sixteen samples a
//!   texel ([`SUPERSAMPLE`] squared), each either inside a triangle that
//!   survived its piece's cut-out or not, so an edge is anti-aliased and a
//!   leaf's cut-out is the leaf's own.
//! - **Normal and depth**, linear. `RGB` is the unit shading normal in the
//!   prop's own frame (not the frame's), mapped from `-1..1` to `0..1`, with
//!   every normal map already applied. `A` is where the surface is along the
//!   frame's direction: `0` at the bounding sphere's near side, `0.5` on the
//!   plane through its centre, `1` at its far side. A renderer turns it back
//!   into metres with `radius * (1 - 2 * a)` towards the frame's camera, which
//!   is what its parallax step uses.
//!
//! Colour is spread a few texels ([`PADDING`]) past every silhouette into the
//! transparent texels around it, and the rest of the empty frame carries the
//! frame's mean colour, so bilinear filtering at an edge and the mip chain
//! below it never pull the picture towards black. [`ImpostorAtlas::mips`]
//! builds that chain with the alpha coverage of every frame held level by
//! level, which is what keeps a cut-out from thinning away with distance.
//!
//! # What it samples
//!
//! Each [`ImpostorPiece`] is a [`TriangleMesh`] (positions, normals and UVs in
//! metres) and a [`PieceMaterial`]: a base colour map, an optional normal map,
//! the metres one repeat of them covers, a colour multiplier, a cut-out and
//! whether the piece has two sides. That is what a baked material presents,
//! and [`PieceMaterial::from_texture_set`] takes one straight from
//! `ashlar-material`.
//!
//! # Determinism
//!
//! The bake runs frames on as many threads as [`ImpostorRequest::threads`]
//! allows, and every frame is computed on its own from the same inputs in the
//! same order, so the bytes do not depend on how many threads ran or which
//! finished first. A test bakes twice with different thread counts and
//! compares.
//!
//! ```
//! use ashlar::{TriangleMesh, glam::DVec3};
//! use ashlar_impostor::{ImpostorPiece, ImpostorRequest, PieceMaterial, bake};
//!
//! // One upright square, two metres on a side, facing +Z.
//! let square = TriangleMesh {
//!     positions: vec![
//!         DVec3::new(-1.0, 0.0, 0.0),
//!         DVec3::new(1.0, 0.0, 0.0),
//!         DVec3::new(1.0, 2.0, 0.0),
//!         DVec3::new(-1.0, 2.0, 0.0),
//!     ],
//!     normals: vec![DVec3::Z; 4],
//!     uvs: vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]],
//!     indices: vec![0, 1, 2, 0, 2, 3],
//!     ..TriangleMesh::default()
//! };
//! let green = PieceMaterial {
//!     double_sided: true,
//!     ..PieceMaterial::solid([0.1, 0.5, 0.1, 1.0])
//! };
//! let atlas = bake(&ImpostorRequest {
//!     pieces: &[ImpostorPiece { mesh: &square, material: &green }],
//!     frames: 4,
//!     frame_px: 32,
//!     hemispherical: true,
//!     threads: None,
//!     grade: None,
//! })?;
//! assert_eq!(atlas.size(), 128);
//! assert_eq!(atlas.albedo.len(), 128 * 128 * 4);
//! assert!((atlas.layout.radius - 2.0_f32.sqrt()).abs() < 1e-6);
//! # Ok::<(), ashlar_impostor::ImpostorError>(())
//! ```

mod mips;
mod raster;

use std::num::NonZeroUsize;

use ashlar::TriangleMesh;
pub use ashlar::impostor::ImpostorLayout;
use ashlar_material::bake::TextureSet;
use glam::DVec3;

pub use mips::{ImpostorFiles, ImpostorMaps, SMALLEST_FRAME};

/// Samples per texel along each axis. Sixteen samples a texel, which is
/// enough that a thin twig a quarter of a texel wide still reads as a quarter
/// of a texel of coverage rather than as all or nothing.
pub const SUPERSAMPLE: u32 = 4;

/// Texels of colour spread past each silhouette.
///
/// Four, which is what bilinear filtering at level 0 and the first two levels
/// of the chain below it can reach from a silhouette texel. Past that the
/// frame's mean colour fills the rest.
pub const PADDING: u32 = 4;

/// The alpha a renderer cuts an impostor at, and the one the mip chain holds
/// coverage at.
pub const CUTOFF: f32 = 0.5;

/// The fewest frames across a grid may have: the fewest that leaves a cell to
/// blend in. The layout's own constant, so a bake and a prop file's check
/// cannot disagree about it.
pub use ashlar::impostor::MIN_FRAMES;

/// The most frames across. Sixty-four is four thousand pictures, well past
/// the point where a neighbouring frame is a different picture at all.
pub const MAX_FRAMES: u32 = 64;

/// The smallest frame, in texels across.
pub const MIN_FRAME_PX: u32 = 16;

/// The largest frame, in texels across.
pub const MAX_FRAME_PX: u32 = 2048;

/// The largest atlas, in texels across: what every desktop GPU accepts as a
/// 2D texture. WebGL2 guarantees less, and a grid meant for a browser keeps
/// `frames * frame_px` at 4096 or under.
pub const MAX_ATLAS: u32 = 16384;

/// An RGBA8 picture a piece samples, row-major from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rgba8 {
    /// Texels across.
    pub width: u32,
    /// Texels down.
    pub height: u32,
    /// Four bytes a texel, `width * height` texels.
    pub texels: Vec<u8>,
}

impl Rgba8 {
    /// One texel of one colour, which is how a piece with no map is sampled.
    pub fn solid(rgba: [u8; 4]) -> Self {
        Self {
            width: 1,
            height: 1,
            texels: rgba.to_vec(),
        }
    }
}

/// What one piece of a prop looks like, as the rasteriser samples it.
///
/// Texture coordinates are the mesh's own UVs, which are metres; a map repeats
/// every [`Self::tile_metres`], and its rows run with increasing `v`, as every
/// `ashlar-material` bake does.
#[derive(Clone, Debug, PartialEq)]
pub struct PieceMaterial {
    /// Base colour and alpha, sRGB colour with linear alpha.
    pub base_color: Rgba8,
    /// A tangent-space normal map, linear, or none.
    ///
    /// The convention is `ashlar-material`'s: `R` tilts the normal towards
    /// `+U`, `G` towards `+V` (down the image, since rows run with `v`), `B`
    /// out of the surface, each mapped from `-1..1` to `0..1`. The tangent
    /// frame is the triangle's own UV gradient, so a mirrored UV mapping is
    /// read the right way round. An OpenGL-convention map, green up the image,
    /// has its green channel inverted before it is handed over.
    pub normal: Option<Rgba8>,
    /// Metres of mesh UV one repeat of the maps covers, along `u` and `v`.
    pub tile_metres: [f64; 2],
    /// Added to the texture coordinate after the repeat, in repeats: a
    /// definition's `uv_offset`, which Bevy applies the same way.
    pub uv_offset: [f64; 2],
    /// Linear RGBA multiplied into every base colour sample, alpha included.
    pub color: [f32; 4],
    /// Samples whose alpha is under this are cut out, or nothing is when
    /// `None` and the piece is opaque whatever its alpha says.
    pub alpha_cutoff: Option<f32>,
    /// Whether the back of a triangle is drawn. A leaf card has two sides; a
    /// closed trunk has one, and its back faces are hidden anyway.
    pub double_sided: bool,
    /// What a back face drawn because of [`Self::double_sided`] is lit with.
    pub back_normal: BackNormal,
}

/// The normal a double-sided piece's back face is lit with.
///
/// Two answers because Bevy itself gives two, and a picture of a prop should
/// be lit the way the prop is. Bevy's double-sided `StandardMaterial` turns a
/// back face's normal round when the mesh has a normal map, or has no
/// tangents; a mesh with tangents and no normal map, which is how
/// `ashlar_bevy::mesh` uploads a leaf card, is lit with the normal as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BackNormal {
    /// Turned round, so the side the camera sees is lit as a surface facing
    /// it. Right for a flat card whose normals are its face's.
    #[default]
    Flip,
    /// Kept as the mesh has it. Right for foliage whose normals point out of
    /// the crown rather than out of the card, where either side of a leaf is
    /// lit as the crown is.
    Keep,
}

impl PieceMaterial {
    /// An opaque, one-sided piece of one linear colour and no maps.
    pub fn solid(color: [f32; 4]) -> Self {
        Self {
            base_color: Rgba8::solid([255; 4]),
            normal: None,
            tile_metres: [1.0, 1.0],
            uv_offset: [0.0, 0.0],
            color,
            alpha_cutoff: None,
            double_sided: false,
            back_normal: BackNormal::Flip,
        }
    }

    /// The base colour and normal maps of a baked texture set's level 0,
    /// repeating every `tile_metres`.
    ///
    /// Opaque, one-sided and white; a caller that wants a cut-out, two sides
    /// or a tint sets those fields after. A set's normal map is already in the
    /// convention [`Self::normal`] reads.
    pub fn from_texture_set(set: &TextureSet, tile_metres: [f64; 2]) -> Self {
        let level = |bytes: Option<&Vec<u8>>| Rgba8 {
            width: set.resolution,
            height: set.resolution,
            texels: bytes.cloned().unwrap_or_default(),
        };
        Self {
            base_color: level(set.base_color.mips.first()),
            normal: Some(level(set.normal.mips.first())),
            tile_metres,
            uv_offset: [0.0, 0.0],
            color: [1.0; 4],
            alpha_cutoff: None,
            double_sided: false,
            back_normal: BackNormal::Flip,
        }
    }
}

/// One piece of a prop: triangles and what they wear.
#[derive(Clone, Copy, Debug)]
pub struct ImpostorPiece<'a> {
    /// The triangles, in the prop's own frame and metres.
    pub mesh: &'a TriangleMesh,
    /// What they look like.
    pub material: &'a PieceMaterial,
}

/// What to bake.
#[derive(Clone, Copy, Debug)]
pub struct ImpostorRequest<'a> {
    /// Every piece of the prop, all in one frame.
    pub pieces: &'a [ImpostorPiece<'a>],
    /// Frames across and down the grid, from [`MIN_FRAMES`] to [`MAX_FRAMES`].
    /// Twelve is a hundred and forty-four views, about eight degrees apart at
    /// the horizon.
    pub frames: u32,
    /// Texels across one frame: a power of two from [`MIN_FRAME_PX`] to
    /// [`MAX_FRAME_PX`]. A power of two so that every level of the mip chain
    /// splits the frames evenly.
    pub frame_px: u32,
    /// Frames over the upper hemisphere only, for a prop standing on the
    /// ground; over the whole sphere otherwise.
    pub hemispherical: bool,
    /// How many threads to bake frames on, or one per core when `None`.
    pub threads: Option<NonZeroUsize>,
    /// A shade the game's own generator put in a vertex attribute, baked
    /// into the albedo so a far picture agrees with the near mesh that wears
    /// the same term at run time.
    pub grade: Option<VertexGrade<'a>>,
}

/// An albedo factor read from a mesh's four-float vertex attribute.
///
/// The attribute's third lane is a curvature in `-1..1` and its fourth a
/// depth in `0..1` (zero on the outer surface, one deep inside), the layout of
/// a plant's `shade` attribute. The factor per colour lane is
/// `(core * depth + (1 - depth)) * (1 + lift * curvature)`: a dark core inside
/// and lighter clumps outside. A piece without the attribute, with it in
/// another width, or with no alpha cutoff (bark and rock draw opaque and are
/// not graded) is left as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VertexGrade<'a> {
    /// The attribute's name on the meshes.
    pub attribute: &'a str,
    /// The albedo multiplier at depth one, per colour lane.
    pub core: [f32; 3],
    /// The share of curvature added to the multiplier, outside and in.
    pub lift: f32,
}

impl VertexGrade<'_> {
    /// The multiplier at a depth and a curvature, as the shader repeats it.
    #[must_use]
    pub fn factor(&self, depth: f32, curvature: f32) -> [f32; 3] {
        let depth = depth.clamp(0.0, 1.0);
        let clump = (1.0 + self.lift * curvature.clamp(-1.0, 1.0)).max(0.0);
        self.core.map(|core| (core * depth + (1.0 - depth)) * clump)
    }
}

/// A baked impostor: the layout and its two maps at level 0.
#[derive(Clone, Debug, PartialEq)]
pub struct ImpostorAtlas {
    /// Where the frames are and what they cover.
    pub layout: ImpostorLayout,
    /// RGBA8, sRGB colour and linear straight alpha, [`Self::size`] squared.
    pub albedo: Vec<u8>,
    /// RGBA8, linear: the prop-frame normal in `RGB` and depth in `A`.
    pub normal_depth: Vec<u8>,
}

impl ImpostorAtlas {
    /// Texels across and down each map at level 0.
    pub const fn size(&self) -> u32 {
        self.layout.size()
    }

    /// The share of the atlas's texels whose alpha is at or above `cutoff`:
    /// what a renderer cutting at `cutoff` would draw of it.
    pub fn coverage(&self, cutoff: f32) -> f32 {
        mips::coverage_of(&self.albedo, cutoff)
    }
}

/// Why a bake was refused.
///
/// Non-exhaustive: a reason added later must not break a caller's match.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum ImpostorError {
    /// The grid is too small to blend in or too large to be useful.
    #[error("an impostor grid is {MIN_FRAMES} to {MAX_FRAMES} frames across, not {0}")]
    Frames(u32),
    /// A frame's size is not a power of two in range.
    #[error(
        "a frame is a power of two from {MIN_FRAME_PX} to {MAX_FRAME_PX} texels across, not {0}"
    )]
    FramePx(u32),
    /// The atlas would be larger than a texture can be.
    #[error("the atlas would be {0} texels across, more than {MAX_ATLAS}")]
    Atlas(u32),
    /// There is nothing to take a picture of.
    #[error("nothing to bake: no piece has a triangle with any extent")]
    Empty,
    /// One piece is malformed; the reason names what.
    #[error("piece {piece}: {reason}")]
    Piece {
        /// The piece's index in the request.
        piece: usize,
        /// What is wrong with it.
        reason: String,
    },
}

/// Bake a prop into an impostor atlas.
///
/// The bounding sphere is centred on the box around every vertex the pieces
/// index, with the radius reaching the farthest of them; every frame is that
/// sphere's picture, so the whole prop is in every frame and a renderer can
/// size one quad for all of them.
pub fn bake(request: &ImpostorRequest<'_>) -> Result<ImpostorAtlas, ImpostorError> {
    check(request)?;
    let (centre, radius) = bounding_sphere(request.pieces).ok_or(ImpostorError::Empty)?;
    // Single precision is what the renderer reads the sphere at; rounding the
    // radius up keeps every vertex inside the sphere the renderer sizes.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a prop's extent in metres is far inside f32's range"
    )]
    let layout = ImpostorLayout {
        frames: request.frames,
        frame_px: request.frame_px,
        radius: (radius as f32).next_up(),
        centre: centre.as_vec3().to_array(),
        hemispherical: request.hemispherical,
    };
    let scene = raster::Scene::new(
        request.pieces,
        centre,
        f64::from(layout.radius),
        request.grade,
    );
    Ok(raster::bake(&scene, layout, request.threads))
}

/// Refuse what cannot be baked, before a thread is spawned.
fn check(request: &ImpostorRequest<'_>) -> Result<(), ImpostorError> {
    if !(MIN_FRAMES..=MAX_FRAMES).contains(&request.frames) {
        return Err(ImpostorError::Frames(request.frames));
    }
    if !request.frame_px.is_power_of_two()
        || !(MIN_FRAME_PX..=MAX_FRAME_PX).contains(&request.frame_px)
    {
        return Err(ImpostorError::FramePx(request.frame_px));
    }
    let size = request.frames * request.frame_px;
    if size > MAX_ATLAS {
        return Err(ImpostorError::Atlas(size));
    }
    for (piece, part) in request.pieces.iter().enumerate() {
        check_piece(part).map_err(|reason| ImpostorError::Piece { piece, reason })?;
    }
    Ok(())
}

fn check_piece(piece: &ImpostorPiece<'_>) -> Result<(), String> {
    let mesh = piece.mesh;
    let vertices = mesh.positions.len();
    if mesh.normals.len() != vertices || mesh.uvs.len() != vertices {
        return Err(format!(
            "{vertices} positions, {} normals and {} UVs; a vertex has one of each",
            mesh.normals.len(),
            mesh.uvs.len()
        ));
    }
    if !mesh.indices.len().is_multiple_of(3) {
        return Err(format!(
            "{} indices is not a whole number of triangles",
            mesh.indices.len()
        ));
    }
    if let Some(index) = mesh
        .indices
        .iter()
        .find(|index| **index as usize >= vertices)
    {
        return Err(format!(
            "index {index} is past the last of {vertices} vertices"
        ));
    }
    if mesh.positions.iter().any(|p| !p.is_finite()) {
        return Err("a position is not finite".to_owned());
    }
    let material = piece.material;
    check_map("base colour", &material.base_color)?;
    if let Some(normal) = &material.normal {
        check_map("normal", normal)?;
    }
    if material
        .tile_metres
        .iter()
        .any(|t| !t.is_finite() || *t <= 0.0)
    {
        return Err(format!(
            "tile_metres {:?} is not a positive size",
            material.tile_metres
        ));
    }
    if let Some(cutoff) = material.alpha_cutoff
        && !(0.0..=1.0).contains(&cutoff)
    {
        return Err(format!("alpha cutoff {cutoff} is outside 0..=1"));
    }
    Ok(())
}

fn check_map(name: &str, map: &Rgba8) -> Result<(), String> {
    let expected = map.width as usize * map.height as usize * 4;
    if map.width == 0 || map.height == 0 || map.texels.len() != expected {
        return Err(format!(
            "the {name} map is {}x{} and holds {} bytes, not {expected}",
            map.width,
            map.height,
            map.texels.len()
        ));
    }
    Ok(())
}

/// The centre of the box around every indexed vertex, and the distance from
/// it to the farthest of them. `None` when that is no sphere at all.
fn bounding_sphere(pieces: &[ImpostorPiece<'_>]) -> Option<(DVec3, f64)> {
    let indexed = || {
        pieces.iter().flat_map(|piece| {
            piece
                .mesh
                .indices
                .iter()
                .map(|index| piece.mesh.positions[*index as usize])
        })
    };
    let (min, max) = indexed().fold(
        (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
        |(min, max), p| (min.min(p), max.max(p)),
    );
    if !min.is_finite() {
        return None;
    }
    // Rounded to single precision here rather than when the layout is
    // written, so the radius is measured from the centre the renderer reads.
    let centre = ((min + max) * 0.5).as_vec3().as_dvec3();
    let radius = indexed().fold(0.0_f64, |far, p| far.max(p.distance(centre)));
    (radius > 0.0).then_some((centre, radius))
}

#[cfg(test)]
mod tests;
