//! The rasteriser: one orthographic picture per frame, on the CPU.
//!
//! A frame is drawn in two passes over a supersampled grid. The first finds,
//! for every sample, the nearest triangle that covers it and survives its
//! piece's cut-out; the second shades each covered sample once and box filters
//! the samples of a texel into it. Shading after visibility is what keeps the
//! texture reads to one per visible sample however many triangles overlap.
//!
//! The grid is walked in strips of rows so that a large frame holds a strip's
//! samples and not the whole frame's: a 2048-texel frame at sixteen samples a
//! texel would be a gigabyte of samples per thread.
//!
//! Coverage is inclusive on every edge: a sample exactly on an edge two
//! triangles share belongs to both, and the depth test gives it to the one
//! drawn first, which is the same one every run. That closes every crack a
//! strict test would open and costs nothing a picture can show.

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU32, Ordering};

use ashlar::impostor::{ImpostorLayout, frame_basis};
use ashlar::{TriangleMesh, VertexData};
use ashlar_material::bake::linear_to_srgb;
use glam::{DVec2, DVec3};

use crate::{
    BackNormal, ImpostorAtlas, ImpostorPiece, PADDING, PieceMaterial, Rgba8, SUPERSAMPLE,
    VertexGrade,
};

/// Texel rows per strip. Thirty-two rows of a 256-texel frame at sixteen
/// samples a texel is half a million samples, a few megabytes a thread.
const STRIP_ROWS: usize = 32;

/// A map decoded once into linear floats, ready for bilinear reads.
struct Sampler {
    width: usize,
    height: usize,
    texels: Vec<[f32; 4]>,
}

impl Sampler {
    /// Base colour: sRGB colour decoded to linear, alpha as it is.
    fn colour(map: &Rgba8, decode: &[f32; 256]) -> Self {
        Self::of(map, |texel| {
            [
                decode[usize::from(texel[0])],
                decode[usize::from(texel[1])],
                decode[usize::from(texel[2])],
                f32::from(texel[3]) / 255.0,
            ]
        })
    }

    /// A normal map: each channel from `0..1` back to `-1..1`.
    fn normal(map: &Rgba8) -> Self {
        Self::of(map, |texel| {
            let lane = |byte: u8| f32::from(byte) / 255.0 * 2.0 - 1.0;
            [lane(texel[0]), lane(texel[1]), lane(texel[2]), 0.0]
        })
    }

    fn of(map: &Rgba8, decode: impl Fn(&[u8; 4]) -> [f32; 4]) -> Self {
        Self {
            width: map.width as usize,
            height: map.height as usize,
            texels: map.texels.as_chunks::<4>().0.iter().map(decode).collect(),
        }
    }

    /// A bilinear read at `uv` in repeats, wrapping, with texel centres at
    /// half-texel offsets as a GPU's sampler has them.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "texel coordinates of a map no larger than a texture, wrapped into range"
    )]
    fn sample(&self, uv: DVec2) -> [f32; 4] {
        let across = uv.x.rem_euclid(1.0) * self.width as f64 - 0.5;
        let down = uv.y.rem_euclid(1.0) * self.height as f64 - 0.5;
        let (x0, y0) = (across.floor(), down.floor());
        let (fx, fy) = ((across - x0) as f32, (down - y0) as f32);
        let wrap = |value: f64, size: usize| (value as i64).rem_euclid(size as i64) as usize;
        let (ax, bx) = (wrap(x0, self.width), wrap(x0 + 1.0, self.width));
        let (ay, by) = (wrap(y0, self.height), wrap(y0 + 1.0, self.height));
        let at = |x: usize, y: usize| self.texels[y * self.width + x];
        let (top_left, top_right) = (at(ax, ay), at(bx, ay));
        let (bottom_left, bottom_right) = (at(ax, by), at(bx, by));
        std::array::from_fn(|lane| {
            let top = top_left[lane] + (top_right[lane] - top_left[lane]) * fx;
            let bottom = bottom_left[lane] + (bottom_right[lane] - bottom_left[lane]) * fx;
            top + (bottom - top) * fy
        })
    }
}

/// What is known about one triangle before any frame looks at it.
struct Triangle {
    corners: [usize; 3],
    /// The unit outward normal of the winding.
    face: DVec3,
    /// `dP/du` and `dP/dv`, where the UVs give them; the normal map's frame.
    tangents: Option<[DVec3; 2]>,
}

/// One piece, with its positions relative to the sphere's centre.
struct Piece<'a> {
    mesh: &'a TriangleMesh,
    material: &'a PieceMaterial,
    positions: Vec<DVec3>,
    triangles: Vec<Triangle>,
    base: Sampler,
    normal: Option<Sampler>,
    /// The first global triangle id of this piece.
    first: u32,
}

/// Every piece of a prop, prepared once and shared by every frame.
pub(crate) struct Scene<'a> {
    pieces: Vec<Piece<'a>>,
    radius: f64,
    grade: Option<VertexGrade<'a>>,
}

impl<'a> Scene<'a> {
    pub(crate) fn new(
        pieces: &[ImpostorPiece<'a>],
        centre: DVec3,
        radius: f64,
        grade: Option<VertexGrade<'a>>,
    ) -> Self {
        let decode: [f32; 256] = std::array::from_fn(|code| {
            #[allow(clippy::cast_possible_truncation, reason = "code is a byte")]
            srgb_to_linear(f32::from(code as u8) / 255.0)
        });
        let mut first = 0_u32;
        let pieces = pieces
            .iter()
            .map(|piece| {
                let mesh = piece.mesh;
                let triangles: Vec<Triangle> = mesh
                    .indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|corners| triangle(mesh, *corners))
                    .collect();
                let prepared = Piece {
                    mesh,
                    material: piece.material,
                    positions: mesh.positions.iter().map(|p| *p - centre).collect(),
                    base: Sampler::colour(&piece.material.base_color, &decode),
                    normal: piece.material.normal.as_ref().map(Sampler::normal),
                    first,
                    triangles,
                };
                let count = u32::try_from(prepared.triangles.len()).unwrap_or(u32::MAX);
                first = first.saturating_add(count);
                prepared
            })
            .collect();
        Self {
            pieces,
            radius,
            grade,
        }
    }

    /// The piece a global triangle id is in, and its index within it.
    fn locate(&self, id: u32) -> (&Piece<'a>, usize) {
        let at = self.pieces.partition_point(|piece| piece.first <= id) - 1;
        let piece = &self.pieces[at];
        (piece, (id - piece.first) as usize)
    }
}

fn triangle(mesh: &TriangleMesh, corners: [u32; 3]) -> Triangle {
    let corners = corners.map(|index| index as usize);
    let [a, b, c] = corners.map(|index| mesh.positions[index]);
    let face = (b - a).cross(c - a).normalize_or_zero();
    let [ua, ub, uc] = corners.map(|index| DVec2::from_array(mesh.uvs[index]));
    let (e1, e2) = (b - a, c - a);
    let (d1, d2) = (ub - ua, uc - ua);
    let det = d1.x * d2.y - d2.x * d1.y;
    let tangents = (det.abs() > 1e-18).then(|| {
        let r = 1.0 / det;
        [(e1 * d2.y - e2 * d1.y) * r, (e2 * d1.x - e1 * d2.x) * r]
    });
    Triangle {
        corners,
        face,
        tangents,
    }
}

/// One frame's resolved texels, linear, before encoding.
struct Frame {
    /// Linear colour and coverage.
    albedo: Vec<[f32; 4]>,
    /// The prop-frame normal and normalised depth.
    normal_depth: Vec<[f32; 4]>,
}

/// Bake every frame and assemble the atlas.
pub(crate) fn bake(
    scene: &Scene<'_>,
    layout: ImpostorLayout,
    threads: Option<NonZeroUsize>,
) -> ImpostorAtlas {
    let frames = layout.frames;
    let count = frames * frames;
    let workers = threads
        .map_or_else(
            || std::thread::available_parallelism().map_or(1, NonZeroUsize::get),
            NonZeroUsize::get,
        )
        .clamp(1, count as usize);
    // Frames are handed out from a counter, so a worker that drew a cheap
    // frame takes the next one; each frame is computed from the same inputs
    // whoever takes it, which is what keeps the bytes independent of this.
    let next = AtomicU32::new(0);
    let work = || {
        let mut done = Vec::new();
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            if index >= count {
                break done;
            }
            done.push((index, frame(scene, &layout, index % frames, index / frames)));
        }
    };
    let mut results: Vec<(u32, Frame)> = if workers == 1 {
        work()
    } else {
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
            handles
                .into_iter()
                .flat_map(|handle| {
                    handle
                        .join()
                        .unwrap_or_else(|payload| std::panic::resume_unwind(payload))
                })
                .collect()
        })
    };
    results.sort_by_key(|(index, _)| *index);

    let size = layout.size() as usize;
    let px = layout.frame_px as usize;
    let mut albedo = vec![0_u8; size * size * 4];
    let mut normal_depth = vec![0_u8; size * size * 4];
    for (index, frame) in results {
        let (column, row) = ((index % frames) as usize, (index / frames) as usize);
        for y in 0..px {
            for x in 0..px {
                let texel = y * px + x;
                let at = ((row * px + y) * size + column * px + x) * 4;
                let colour = frame.albedo[texel];
                albedo[at..at + 4].copy_from_slice(&[
                    byte(linear_to_srgb(colour[0])),
                    byte(linear_to_srgb(colour[1])),
                    byte(linear_to_srgb(colour[2])),
                    byte(colour[3]),
                ]);
                let nd = frame.normal_depth[texel];
                normal_depth[at..at + 4].copy_from_slice(&[
                    byte(nd[0].mul_add(0.5, 0.5)),
                    byte(nd[1].mul_add(0.5, 0.5)),
                    byte(nd[2].mul_add(0.5, 0.5)),
                    byte(nd[3]),
                ]);
            }
        }
    }
    ImpostorAtlas {
        layout,
        albedo,
        normal_depth,
    }
}

/// One frame: rasterise, shade, resolve, pad.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "sample counts and frame sizes are bounded by MAX_FRAME_PX * SUPERSAMPLE"
)]
fn frame(scene: &Scene<'_>, layout: &ImpostorLayout, column: u32, row: u32) -> Frame {
    let direction = layout.frame_direction(column, row);
    let [right, up] = frame_basis(direction);
    let px = layout.frame_px as usize;
    let ss = SUPERSAMPLE as usize;
    let samples = px * ss;
    let half = samples as f64 * 0.5;
    let scale = samples as f64 / (2.0 * scene.radius);

    // Every vertex in sample space once per frame: x right, y down the
    // picture, z towards the camera.
    let projected: Vec<Vec<[f64; 3]>> = scene
        .pieces
        .iter()
        .map(|piece| {
            piece
                .positions
                .iter()
                .map(|p| {
                    [
                        p.dot(right).mul_add(scale, half),
                        half - p.dot(up) * scale,
                        p.dot(direction),
                    ]
                })
                .collect()
        })
        .collect();

    let mut albedo = vec![[0.0_f32; 4]; px * px];
    let mut normal_depth = vec![[0.0_f32; 4]; px * px];
    let strip_samples = STRIP_ROWS * ss;
    let mut depth = vec![f32::NEG_INFINITY; samples * strip_samples];
    let mut hit = vec![0_u32; samples * strip_samples];
    let mut bary = vec![[0.0_f32; 2]; samples * strip_samples];
    for strip in (0..px).step_by(STRIP_ROWS) {
        let rows = STRIP_ROWS.min(px - strip);
        let top = strip * ss;
        let bottom = top + rows * ss;
        depth.fill(f32::NEG_INFINITY);
        hit.fill(0);
        let mut target = Target {
            width: samples,
            top,
            bottom,
            depth: &mut depth,
            hit: &mut hit,
            bary: &mut bary,
        };
        for (piece, screen) in scene.pieces.iter().zip(&projected) {
            for (index, triangle) in piece.triangles.iter().enumerate() {
                let id = piece.first + index as u32;
                draw(piece, triangle, screen, direction, id, &mut target);
            }
        }
        resolve(
            scene,
            direction,
            &target,
            strip,
            rows,
            px,
            &mut albedo,
            &mut normal_depth,
        );
    }
    pad(px, direction, &mut albedo, &mut normal_depth);
    Frame {
        albedo,
        normal_depth,
    }
}

/// The samples of one strip, and what is visible at each.
struct Target<'b> {
    width: usize,
    /// The first sample row of the strip, and one past its last.
    top: usize,
    bottom: usize,
    depth: &'b mut [f32],
    /// The global triangle id plus one, zero where nothing is.
    hit: &'b mut [u32],
    /// The barycentric weights of the second and third corners.
    bary: &'b mut [[f32; 2]],
}

/// Rasterise one triangle into the strip.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "sample coordinates are clamped into the strip before the casts"
)]
fn draw(
    piece: &Piece<'_>,
    triangle: &Triangle,
    screen: &[[f64; 3]],
    direction: DVec3,
    id: u32,
    target: &mut Target<'_>,
) {
    let front = triangle.face.dot(direction) > 0.0;
    if triangle.face == DVec3::ZERO || (!front && !piece.material.double_sided) {
        return;
    }
    let [a, b, c] = triangle.corners.map(|index| screen[index]);
    let area = edge(a, b, [c[0], c[1]]);
    if area.abs() < 1e-12 {
        return;
    }
    let min_x = a[0].min(b[0]).min(c[0]);
    let max_x = a[0].max(b[0]).max(c[0]);
    let min_y = a[1].min(b[1]).min(c[1]);
    let max_y = a[1].max(b[1]).max(c[1]);
    // Sample centres are at half offsets: the first column whose centre is
    // not left of the triangle, and the last whose centre is not right of it.
    let x0 = (min_x - 0.5).ceil().max(0.0);
    let x1 = (max_x - 0.5).floor().min(target.width as f64 - 1.0);
    let y0 = (min_y - 0.5).ceil().max(target.top as f64);
    let y1 = (max_y - 0.5).floor().min(target.bottom as f64 - 1.0);
    if x0 > x1 || y0 > y1 {
        return;
    }
    let inverse = 1.0 / area;
    let material = piece.material;
    let cutoff = material.alpha_cutoff;
    let uvs = triangle
        .corners
        .map(|index| DVec2::from_array(piece.mesh.uvs[index]));
    let tile = DVec2::from_array(material.tile_metres);
    let offset = DVec2::from_array(material.uv_offset);
    for y in y0 as usize..=y1 as usize {
        let sy = y as f64 + 0.5;
        for x in x0 as usize..=x1 as usize {
            let point = [x as f64 + 0.5, sy];
            let w0 = edge(b, c, point) * inverse;
            let w1 = edge(c, a, point) * inverse;
            let w2 = edge(a, b, point) * inverse;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let z = (w0 * a[2] + w1 * b[2] + w2 * c[2]) as f32;
            let at = (y - target.top) * target.width + x;
            if z <= target.depth[at] {
                continue;
            }
            if let Some(cutoff) = cutoff {
                let uv = (uvs[0] * w0 + uvs[1] * w1 + uvs[2] * w2) / tile + offset;
                if piece.base.sample(uv)[3] * material.color[3] < cutoff {
                    continue;
                }
            }
            target.depth[at] = z;
            target.hit[at] = id + 1;
            target.bary[at] = [w1 as f32, w2 as f32];
        }
    }
}

/// Twice the signed area of `a, b, p`; positive when `p` is to one side of
/// `a -> b` and negative on the other, so the three of a point inside a
/// triangle share the sign of the triangle's own.
fn edge(a: [f64; 3], b: [f64; 3], p: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

/// Shade every covered sample of the strip and box filter each texel's
/// samples into it.
#[allow(
    clippy::too_many_arguments,
    clippy::cast_precision_loss,
    reason = "one strip's worth of state, passed rather than bundled for one caller"
)]
fn resolve(
    scene: &Scene<'_>,
    direction: DVec3,
    target: &Target<'_>,
    strip: usize,
    rows: usize,
    px: usize,
    albedo: &mut [[f32; 4]],
    normal_depth: &mut [[f32; 4]],
) {
    let ss = SUPERSAMPLE as usize;
    let per_texel = (ss * ss) as f32;
    let radius = scene.radius;
    for row in 0..rows {
        for x in 0..px {
            let mut colour = [0.0_f32; 3];
            let mut normal = DVec3::ZERO;
            let mut depth = 0.0_f64;
            let mut covered = 0_u32;
            for sy in 0..ss {
                for sx in 0..ss {
                    let at = (row * ss + sy) * target.width + x * ss + sx;
                    let id = target.hit[at];
                    if id == 0 {
                        continue;
                    }
                    let (piece, index) = scene.locate(id - 1);
                    let (rgb, n) =
                        shade(piece, &piece.triangles[index], target.bary[at], direction);
                    let rgb = grade_of(
                        scene.grade.as_ref(),
                        piece,
                        &piece.triangles[index],
                        target.bary[at],
                        rgb,
                    );
                    for (sum, lane) in colour.iter_mut().zip(rgb) {
                        *sum += lane;
                    }
                    normal += n;
                    depth += f64::from(target.depth[at]);
                    covered += 1;
                }
            }
            let texel = (strip + row) * px + x;
            if covered == 0 {
                continue;
            }
            let share = covered as f32;
            let unit = normal.normalize_or(direction);
            #[allow(
                clippy::cast_possible_truncation,
                reason = "a unit vector and a 0..1 depth"
            )]
            {
                albedo[texel] = [
                    colour[0] / share,
                    colour[1] / share,
                    colour[2] / share,
                    share / per_texel,
                ];
                let mean = depth / f64::from(covered);
                normal_depth[texel] = [
                    unit.x as f32,
                    unit.y as f32,
                    unit.z as f32,
                    (0.5 - mean / (2.0 * radius)).clamp(0.0, 1.0) as f32,
                ];
            }
        }
    }
}

/// `rgb` times the vertex grade at a sample, when the request has one, the
/// piece carries its attribute and the piece is a cut-out.
fn grade_of(
    grade: Option<&VertexGrade<'_>>,
    piece: &Piece<'_>,
    triangle: &Triangle,
    bary: [f32; 2],
    rgb: [f32; 3],
) -> [f32; 3] {
    let Some(grade) = grade else {
        return rgb;
    };
    // Only a cut-out piece (leaves) wears the crown's grouping: bark and rock
    // are opaque and the near shader leaves them as they are, so the far
    // picture must too.
    if piece.material.alpha_cutoff.is_none() {
        return rgb;
    }
    let Some(VertexData::F32x4(values)) = piece.mesh.attributes.get(grade.attribute) else {
        return rgb;
    };
    let [i0, i1, i2] = triangle.corners;
    let (w1, w2) = (bary[0], bary[1]);
    let w0 = 1.0 - w1 - w2;
    let lane = |at: usize| values[i0][at] * w0 + values[i1][at] * w1 + values[i2][at] * w2;
    let factor = grade.factor(lane(3), lane(2));
    [rgb[0] * factor[0], rgb[1] * factor[1], rgb[2] * factor[2]]
}

/// The linear colour and the prop-frame shading normal of one visible sample.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a colour is read at single precision"
)]
fn shade(
    piece: &Piece<'_>,
    triangle: &Triangle,
    bary: [f32; 2],
    direction: DVec3,
) -> ([f32; 3], DVec3) {
    let (w1, w2) = (f64::from(bary[0]), f64::from(bary[1]));
    let w0 = 1.0 - w1 - w2;
    let [i0, i1, i2] = triangle.corners;
    let mesh = piece.mesh;
    let material = piece.material;
    let uv = (DVec2::from_array(mesh.uvs[i0]) * w0
        + DVec2::from_array(mesh.uvs[i1]) * w1
        + DVec2::from_array(mesh.uvs[i2]) * w2)
        / DVec2::from_array(material.tile_metres)
        + DVec2::from_array(material.uv_offset);
    let base = piece.base.sample(uv);
    let rgb = [
        base[0] * material.color[0],
        base[1] * material.color[1],
        base[2] * material.color[2],
    ];
    let vertex = (mesh.normals[i0] * w0 + mesh.normals[i1] * w1 + mesh.normals[i2] * w2)
        .normalize_or(triangle.face);
    let mut normal = vertex;
    if let (Some(map), Some([du, dv])) = (&piece.normal, triangle.tangents) {
        let tangent = (du - vertex * vertex.dot(du)).normalize_or_zero();
        let along_v = dv - vertex * vertex.dot(dv) - tangent * tangent.dot(dv);
        let bitangent = along_v.normalize_or_zero();
        if tangent != DVec3::ZERO && bitangent != DVec3::ZERO {
            let texel = map.sample(uv);
            normal = (tangent * f64::from(texel[0])
                + bitangent * f64::from(texel[1])
                + vertex * f64::from(texel[2]))
            .normalize_or(vertex);
        }
    }
    // A back face drawn because its piece has two sides: see `BackNormal`.
    if triangle.face.dot(direction) <= 0.0 && material.back_normal == BackNormal::Flip {
        normal = -normal;
    }
    (rgb, normal)
}

/// Spread colour, normal and depth [`PADDING`] texels past every silhouette,
/// then give the rest of the empty frame its mean colour.
///
/// Each pass reads the previous pass's picture, never its own, so the result
/// does not depend on the order texels are visited in.
fn pad(px: usize, direction: DVec3, albedo: &mut [[f32; 4]], normal_depth: &mut [[f32; 4]]) {
    let mut filled: Vec<bool> = albedo.iter().map(|texel| texel[3] > 0.0).collect();
    for _ in 0..PADDING {
        let before = filled.clone();
        for y in 0..px {
            for x in 0..px {
                let at = y * px + x;
                if before[at] {
                    continue;
                }
                let mut colour = [0.0_f32; 3];
                let mut normal = [0.0_f32; 3];
                let mut depth = 0.0_f32;
                let mut count = 0_u16;
                for (nx, ny) in neighbours(x, y, px) {
                    let from = ny * px + nx;
                    if !before[from] {
                        continue;
                    }
                    for lane in 0..3 {
                        colour[lane] += albedo[from][lane];
                        normal[lane] += normal_depth[from][lane];
                    }
                    depth += normal_depth[from][3];
                    count += 1;
                }
                if count == 0 {
                    continue;
                }
                let share = f32::from(count);
                let unit = DVec3::from_array(normal.map(f64::from)).normalize_or(direction);
                #[allow(clippy::cast_possible_truncation, reason = "a unit vector")]
                {
                    albedo[at] = [colour[0] / share, colour[1] / share, colour[2] / share, 0.0];
                    normal_depth[at] = [unit.x as f32, unit.y as f32, unit.z as f32, depth / share];
                }
                filled[at] = true;
            }
        }
    }
    let mut mean = [0.0_f32; 3];
    let mut weight = 0.0_f32;
    for texel in albedo.iter().filter(|texel| texel[3] > 0.0) {
        for lane in 0..3 {
            mean[lane] += texel[lane] * texel[3];
        }
        weight += texel[3];
    }
    if weight > 0.0 {
        mean = mean.map(|lane| lane / weight);
    }
    #[allow(clippy::cast_possible_truncation, reason = "a unit vector")]
    let facing = [
        direction.x as f32,
        direction.y as f32,
        direction.z as f32,
        0.5,
    ];
    for (at, done) in filled.iter().enumerate() {
        if !done {
            albedo[at] = [mean[0], mean[1], mean[2], 0.0];
            normal_depth[at] = facing;
        }
    }
}

/// The up to eight texels around `(x, y)` inside a frame `px` across.
fn neighbours(x: usize, y: usize, px: usize) -> impl Iterator<Item = (usize, usize)> {
    let xs = x.saturating_sub(1)..=(x + 1).min(px - 1);
    xs.flat_map(move |nx| (y.saturating_sub(1)..=(y + 1).min(px - 1)).map(move |ny| (nx, ny)))
        .filter(move |(nx, ny)| (*nx, *ny) != (x, y))
}

/// The sRGB transfer function's inverse.
pub(crate) fn srgb_to_linear(value: f32) -> f32 {
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// A value in `0..=1` as a byte, rounded.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to 0..=255 before the cast"
)]
pub(crate) fn byte(value: f32) -> u8 {
    if value.is_nan() {
        return 0;
    }
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}
