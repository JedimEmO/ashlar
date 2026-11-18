//! Offline fracture: how an element breaks, and the shards it breaks into.
//!
//! A [`Fracture`] on an [`Element`](crate::Element) says the element can be
//! broken, into how many pieces and with which slot on the faces the break
//! exposes. Nothing breaks at run time. The content step cuts the element into
//! Voronoi shards once, and a game swaps the intact pieces for the cooked
//! shards when it is hit, with no boolean on the game's side.
//!
//! This module is the description of those shards, and needs no kernel:
//! [`cells`] places the Voronoi sites and the planes between them, and
//! [`shard_geometry`] turns one cell into a subtraction the kernel meshes as it
//! meshes any element. Each half-space outside a cell is one large box cutter,
//! so the faces a break exposes are cutter faces and wear the fracture's slot,
//! and a window already cut in the element keeps its own.
//!
//! ```
//! use ashlar::{Fracture, Geometry, glam::DVec3};
//! use ashlar::fracture::{cells, shard_geometry};
//!
//! let bounds = [DVec3::ZERO, DVec3::new(3.0, 1.2, 0.5)];
//! let fracture = Fracture::new(23, 12, "rubble_core");
//! let cells = cells(bounds, &fracture);
//! assert_eq!(cells.len(), 12);
//! let shard = shard_geometry(&Geometry::cuboid([3.0, 1.2, 0.5]), bounds, &cells[0], "rubble_core");
//! shard.check()?;
//! # Ok::<(), ashlar::ValidationError>(())
//! ```
use glam::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

use crate::{ConvexSolid, ElementMesh, Geometry, Pose, Shape, TriangleMesh};

/// The fewest shards a fracture may ask for.
pub const MIN_CELLS: u32 = 2;
/// The most shards a fracture may ask for.
pub const MAX_CELLS: u32 = 32;

/// How an element breaks: into at most `cells` Voronoi shards seeded by
/// `seed`, the faces the break exposes wearing `slot`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fracture {
    /// Seeds the sites; one seed always gives the same shards.
    pub seed: u64,
    /// How many Voronoi cells to cut, `2..=32`. A cell that misses the element
    /// is no shard, so there may be fewer.
    pub cells: u32,
    /// The slot the faces a break exposes wear. Bound like any other slot.
    pub slot: String,
}

impl Fracture {
    /// Break into `cells` shards seeded by `seed`, the broken faces wearing
    /// `slot`.
    pub fn new(seed: u64, cells: u32, slot: impl Into<String>) -> Self {
        Self {
            seed,
            cells,
            slot: slot.into(),
        }
    }
}

/// One half-space bounding a cell: inside where `normal · x <= offset`.
/// `normal` is unit and points out of the cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FracturePlane {
    /// Unit, out of the cell.
    pub normal: DVec3,
    /// The plane's signed distance from the origin along `normal`.
    pub offset: f64,
}

impl FracturePlane {
    /// How far `point` lies outside the half-space; negative inside.
    #[must_use]
    pub fn distance(&self, point: DVec3) -> f64 {
        self.normal.dot(point) - self.offset
    }
}

/// One Voronoi cell: its site, and the planes that bound it inside the
/// element's bounds.
#[derive(Clone, Debug, PartialEq)]
pub struct FractureCell {
    /// The cell's site, in part space.
    pub site: DVec3,
    /// The bisectors between this site and every other whose plane can cut
    /// inside the bounds.
    pub planes: Vec<FracturePlane>,
}

impl FractureCell {
    /// Whether `point` is inside every plane, boundary included.
    #[must_use]
    pub fn contains(&self, point: DVec3) -> bool {
        self.planes.iter().all(|plane| plane.distance(point) <= 0.0)
    }
}

/// `SplitMix64`: one seed, a stream of well-mixed words, nothing else.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)`, from the top 53 bits.
    #[expect(
        clippy::cast_precision_loss,
        reason = "53 bits fit an f64 mantissa exactly"
    )]
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 * (1.0 / (1_u64 << 53) as f64)
    }
}

/// How close two sites of `fracture` over `bounds` may stand:
/// `0.6 * (volume / cells)^(1/3)`.
#[must_use]
pub fn site_spacing(bounds: [DVec3; 2], fracture: &Fracture) -> f64 {
    let extent = (bounds[1] - bounds[0]).max(DVec3::ZERO);
    let volume = extent.x * extent.y * extent.z;
    0.6 * (volume / f64::from(fracture.cells.max(1))).cbrt()
}

/// The cells of `fracture` over `bounds`, in part space, minimum then maximum.
///
/// The sites come from `SplitMix64` seeded with `fracture.seed`, three draws a
/// site, uniform in `bounds` shrunk by a tenth of its extent on every side. A
/// site closer than [`site_spacing`] to an earlier one is drawn again, up to 64
/// times, and the last draw is kept. The planes are the bisectors of the site
/// and every other site, less those farther from the site than its farthest
/// corner of `bounds`, which cannot cut inside the bounds.
///
/// Every point of `bounds` is inside the cell of its nearest site, so the cells
/// partition the bounds. The same input gives the same output, bit for bit, on
/// one machine.
#[must_use]
pub fn cells(bounds: [DVec3; 2], fracture: &Fracture) -> Vec<FractureCell> {
    let [min, max] = bounds;
    let extent = max - min;
    let low = min + extent * 0.1;
    let span = extent * 0.8;
    let spacing = site_spacing(bounds, fracture);
    let mut random = SplitMix64(fracture.seed);
    let mut sites: Vec<DVec3> = Vec::with_capacity(fracture.cells as usize);
    for _ in 0..fracture.cells {
        let mut site = DVec3::ZERO;
        for _ in 0..=64 {
            let [x, y, z] = [random.unit(), random.unit(), random.unit()];
            site = low + span * DVec3::new(x, y, z);
            if sites
                .iter()
                .all(|earlier| earlier.distance(site) >= spacing)
            {
                break;
            }
        }
        sites.push(site);
    }
    let corners: Vec<DVec3> = (0..8)
        .map(|corner| {
            DVec3::new(
                if corner & 1 == 0 { min.x } else { max.x },
                if corner & 2 == 0 { min.y } else { max.y },
                if corner & 4 == 0 { min.z } else { max.z },
            )
        })
        .collect();
    sites
        .iter()
        .enumerate()
        .map(|(index, &site)| {
            let reach = corners
                .iter()
                .map(|corner| corner.distance(site))
                .fold(0.0, f64::max);
            let planes = sites
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != index)
                .filter_map(|(_, &other)| {
                    let towards = other - site;
                    let normal = towards.try_normalize()?;
                    (towards.length() * 0.5 <= reach).then(|| FracturePlane {
                        normal,
                        offset: normal.dot((site + other) * 0.5),
                    })
                })
                .collect();
            FractureCell { site, planes }
        })
        .collect()
}

/// The geometry of one shard: `geometry` less the outside of each of `cell`'s
/// planes.
///
/// Each outside is a `Geometry::cuboid([4d, 4d, 2d])`, with `d` the diagonal of
/// `bounds` plus a metre, turned so its +Z runs along the plane's normal, its
/// z = 0 face on the plane, centred on the plane's point nearest the site, and
/// marked [`cut_material(slot)`](Geometry::cut_material). The result is one
/// [`Shape::Difference`] with `geometry` as its solid, so the element's own
/// cutters keep their indices and the fracture's come after them, in plane
/// order.
pub fn shard_geometry(
    geometry: &Geometry,
    bounds: [DVec3; 2],
    cell: &FractureCell,
    slot: &str,
) -> Geometry {
    let d = (bounds[1] - bounds[0]).length() + 1.0;
    let cutters = cell
        .planes
        .iter()
        .map(|plane| {
            let rotation = DQuat::from_rotation_arc(DVec3::Z, plane.normal);
            let foot = cell.site - plane.normal * plane.distance(cell.site);
            let corner = foot + rotation * DVec3::new(-2.0 * d, -2.0 * d, 0.0);
            Geometry::cuboid([4.0 * d, 4.0 * d, 2.0 * d])
                .placed(Pose {
                    translation: corner,
                    rotation,
                })
                .cut_material(slot)
        })
        .collect();
    Geometry {
        shape: Shape::Difference {
            solid: Box::new(geometry.clone()),
            cutters,
        },
        pose: Pose::default(),
        cut_slot: None,
        portal: None,
    }
}

/// The volume in cubic metres and the centroid of a closed, outward-wound
/// mesh, by the divergence theorem. An open mesh gives a number, not a volume.
/// A mesh with no volume has its vertices' mean as its centroid.
#[must_use]
pub fn volume_and_centroid(mesh: &TriangleMesh) -> (f64, DVec3) {
    let mut volume = 0.0;
    let mut moment = DVec3::ZERO;
    for [a, b, c] in mesh.triangles() {
        let six = a.dot(b.cross(c));
        volume += six;
        moment += six * (a + b + c);
    }
    volume /= 6.0;
    if volume.abs() > 1e-15 {
        (volume, moment / (24.0 * volume))
    } else {
        #[expect(clippy::cast_precision_loss, reason = "a vertex count far below 2^52")]
        let count = mesh.positions.len().max(1) as f64;
        (
            volume,
            mesh.positions.iter().copied().sum::<DVec3>() / count,
        )
    }
}

/// One shard of an element, as the content step meshed it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shard {
    /// One batch per slot, side and cut flag, as an element's batches are, in
    /// part space.
    pub meshes: Vec<ElementMesh>,
    /// The convex hull of the shard's surface, in part space.
    pub hull: ConvexSolid,
    /// In part space.
    pub centroid: DVec3,
    /// Cubic metres.
    pub volume: f64,
}

/// Every shard of one fracturable element.
#[derive(Clone, Debug, PartialEq)]
pub struct ElementFracture {
    /// The element's id within its part.
    pub element: String,
    /// Its shards, in cell order, less the cells that missed it.
    pub shards: Vec<Shard>,
}
