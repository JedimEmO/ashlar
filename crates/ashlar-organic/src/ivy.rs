//! Ivy grown over a host surface: a seeded walker that climbs a building's
//! exterior faces, keeps out of its openings and rooms, and cooks into a
//! [`Prop`] in the host's frame.
//!
//! The host is a set of outward-wound triangles and the boxes the ivy may not
//! enter, built from a [`MeshedBuilding`](ashlar::MeshedBuilding) with
//! [`IvyHost::from_meshed`] or from raw triangles with [`IvyHost::new`].
//! Stems stand [`STEM_GAP`] off every face near them, both faces of an inner
//! corner included, and leaf cards [`LEAF_STANDOFF`] off the surface, so
//! nothing touches the host and nothing fights its depth.
//!
//! ```
//! use ashlar::glam::DVec3;
//! use ashlar_organic::{IvyHost, IvySpec, grow_ivy};
//!
//! // A wall 4 m wide and 4 m tall, facing -Z, as two triangles.
//! let wall = vec![
//!     [DVec3::new(0.0, 0.0, 0.0), DVec3::new(0.0, 4.0, 0.0), DVec3::new(4.0, 4.0, 0.0)],
//!     [DVec3::new(0.0, 0.0, 0.0), DVec3::new(4.0, 4.0, 0.0), DVec3::new(4.0, 0.0, 0.0)],
//! ];
//! let host = IvyHost::new(wall, Vec::new());
//! let mut spec = IvySpec::climbing("env:ivy", 7, vec![[2.0, 0.05, -0.1]]);
//! spec.max_height = 3.0;
//! let ivy = grow_ivy(&spec, &host)?;
//! assert_eq!(ivy.levels.len(), 3);
//! # Ok::<(), ashlar::ValidationError>(())
//! ```
//!
//! The walker is not a botanical model. It steps along the surface, finds the
//! surface again by ray, and turns inner and outer corners by ray; it does
//! not hang or trail. Branching follows sky visibility, which is ray traced
//! against the host, and so does the leaves' occlusion.

mod grow;
mod host;
mod mesh;

use ashlar::ValidationError;
use ashlar::prop::Prop;
use serde::{Deserialize, Serialize};

pub use grow::{GrowthStats, IvyNode, IvyStem, IvyStems, grow_stems};
pub use host::{IvyHost, KeepOut};

/// How far a stem's surface stands off the host, in metres: the tube's
/// centreline is `radius + STEM_GAP` from the surface it climbs.
pub const STEM_GAP: f64 = 0.006;
/// How far a leaf card's base stands off the host, in metres.
pub const LEAF_STANDOFF: f64 = 0.03;
/// The least clearance any leaf vertex keeps from the host; a card that would
/// come closer is dropped.
pub const LEAF_CLEARANCE: f64 = 0.02;
/// The largest wind weight a leaf vertex carries. At `AshlarWind::default()`
/// (0.168 m) this sways a leaf at most about 10 mm, under its stand-off.
pub const MAX_LEAF_WIND: f32 = 0.12;
/// Spacing of stem nodes along the surface, in metres.
pub const IVY_STEP: f64 = 0.08;

/// A recipe for ivy grown over a host. Plain data, like
/// [`RockSpec`](crate::RockSpec).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IvySpec {
    /// Namespaced asset id.
    pub id: String,
    /// Seed for every choice the walker makes.
    pub seed: u64,
    /// Where stems start, in the host's frame. Each is moved onto the nearest
    /// host face within 1 m (26 lattice directions); a root with none, or
    /// whose nearest face is seen from behind because the root is inside a
    /// solid, is skipped, and a spec none of whose roots reaches the host is
    /// refused.
    /// 1 to 32 roots.
    pub roots: Vec<[f64; 3]>,
    /// Longest main stem from one root, metres, `0.2..=40`.
    pub reach: f64,
    /// No node stands higher than this above the lowest root, metres, `0.2..=60`.
    pub max_height: f64,
    /// Stem metres over every root and branch together, `(0, 200]`.
    /// Growth stops when it is spent. At [`IVY_STEP`] this caps nodes at 2,500.
    pub max_stem_metres: f64,
    /// Side branches per metre of stem at full sky, `0..=4`.
    pub branching: f64,
    /// Leaf cards per metre of stem, `0..=20`.
    pub leaf_density: f64,
    /// Leaf card length in metres, `0.05..=0.6`; width is 0.8 of it.
    pub leaf_size: f64,
    /// Material key for the stems.
    pub stem_material: String,
    /// Material key for the leaf cards (a cut-out, two-sided card).
    pub leaf_material: String,
    /// `[lod0_until, lod1_until]` in metres, increasing and positive.
    pub lod_distances: [f32; 2],
}

impl IvySpec {
    /// Ivy climbing from `roots`: `reach` 7.0, `max_height` 8.0,
    /// `max_stem_metres` 36.0, `branching` 0.9, `leaf_density` 10.0,
    /// `leaf_size` 0.20, stems in `library:tree-bark`, leaves in
    /// `foliage:broadleaf-sprig`, `lod_distances` `[25.0, 70.0]`.
    #[must_use]
    pub fn climbing(id: impl Into<String>, seed: u64, roots: Vec<[f64; 3]>) -> Self {
        Self {
            id: id.into(),
            seed,
            roots,
            reach: 7.0,
            max_height: 8.0,
            max_stem_metres: 36.0,
            branching: 0.9,
            leaf_density: 10.0,
            leaf_size: 0.20,
            stem_material: "library:tree-bark".into(),
            leaf_material: "foliage:broadleaf-sprig".into(),
            lod_distances: [25.0, 70.0],
        }
    }

    /// Every field against its documented range, by path.
    pub(crate) fn check(&self) -> Result<(), ValidationError> {
        let fail = |path: &str, reason: &str| {
            Err(ValidationError {
                path: path.into(),
                reason: reason.into(),
            })
        };
        let in_range = |v: f64, lo: f64, hi: f64| v.is_finite() && (lo..=hi).contains(&v);
        for (path, value) in [
            ("id", &self.id),
            ("stem_material", &self.stem_material),
            ("leaf_material", &self.leaf_material),
        ] {
            if value.trim().is_empty() {
                return fail(path, "name must not be blank");
            }
        }
        if self.roots.is_empty() || self.roots.len() > 32 {
            return fail("roots", "ivy takes 1 to 32 roots");
        }
        if let Some(at) = self
            .roots
            .iter()
            .position(|root| root.iter().any(|v| !v.is_finite()))
        {
            return fail(&format!("roots[{at}]"), "a root must be a finite point");
        }
        if !in_range(self.reach, 0.2, 40.0) {
            return fail("reach", "reach must be finite and in 0.2..=40 m");
        }
        if !in_range(self.max_height, 0.2, 60.0) {
            return fail("max_height", "max height must be finite and in 0.2..=60 m");
        }
        if !in_range(self.max_stem_metres, 0.0, 200.0) || self.max_stem_metres <= 0.0 {
            return fail(
                "max_stem_metres",
                "stem metres must be finite, over 0 and at most 200",
            );
        }
        if !in_range(self.branching, 0.0, 4.0) {
            return fail(
                "branching",
                "branching must be finite and in 0..=4 per metre",
            );
        }
        if !in_range(self.leaf_density, 0.0, 20.0) {
            return fail(
                "leaf_density",
                "leaf density must be finite and in 0..=20 cards per metre",
            );
        }
        if !in_range(self.leaf_size, 0.05, 0.6) {
            return fail("leaf_size", "leaf size must be finite and in 0.05..=0.6 m");
        }
        let [near, mid] = self.lod_distances;
        if !(near.is_finite() && mid.is_finite() && near > 0.0 && mid > near) {
            return fail(
                "lod_distances",
                "lod distances must be finite, positive and increasing",
            );
        }
        Ok(())
    }
}

/// Grow ivy over `host` and cook it into a prop in the host's frame (place it
/// at `Pose::default()` in the building it was grown on).
///
/// Levels: `until` `lod_distances[0]`, `lod_distances[1]`, `None`; the last
/// casts no shadow. Each level is piece 0 the stems (`stem_material`) and
/// piece 1 the leaves (`leaf_material`), the leaf piece left out of a level
/// with no cards. Meshes carry `ashlar:ao_sky`, `ashlar:curvature` and
/// `ashlar:wind_weight`. No collider.
///
/// Growth runs on the calling thread and draws every choice from the seed, so
/// the same spec and host give the same bytes on one machine.
///
/// # Errors
///
/// A spec field outside its range, by path (`roots`, `reach`, ...); a blank
/// id or material key; `roots` when no root lies within 1 m of the host;
/// `roots` "no stem grew" when every root's first step fails.
pub fn grow_ivy(spec: &IvySpec, host: &IvyHost) -> Result<Prop, ValidationError> {
    let stems = grow_stems(spec, host)?;
    mesh::cook(spec, host, &stems)
}
