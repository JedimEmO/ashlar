//! Grass tufts: a clump of blades as real geometry, for ground cover.
//!
//! A tuft is one plant of a scattered field. Its blades root inside a small
//! circle and lean outward from the clump's centre, the ones at the rim more
//! than the ones in the middle. Each blade is a tapered ribbon along a
//! quadratic Bézier, as a strand layer's blade is: the root, a control point
//! half the blade's length along its lean, and a tip half a length further
//! along a steeper lean.
//!
//! A blade has two sheets, one facing each way, and the material that draws it
//! is one-sided. A double-sided material turns the normal of a back face over,
//! and a blade's normals are bent toward straight up so a field shades as one
//! soft surface; turned over, they would point into the ground and half the
//! blades would be dark.
//!
//! The coarser levels keep a prefix of the blades and draw each wider by
//! `1 / sqrt(share kept)`, the rule a thinned strand layer follows, so the
//! tuft covers about the same ground with fewer triangles.
//!
//! ```
//! use ashlar_organic::{GrassSpec, generate_grass};
//!
//! let tuft = generate_grass(&GrassSpec::meadow("env:meadow-tuft", 7))?;
//! assert_eq!(tuft.levels.len(), 3);
//! assert!(tuft.colliders.is_empty());
//! # Ok::<(), ashlar::ValidationError>(())
//! ```

use ashlar::prop::{Prop, PropLevel, PropPiece};
use ashlar::{FaceSource, TriangleMesh, ValidationError, VertexData, glam::DVec3};
use serde::{Deserialize, Serialize};

use crate::noise::hash3;

/// How much of a blade's shading normal is its own face. The rest is straight
/// up.
const FACE_SHARE: f64 = 0.4;

/// How far a blade's normals are splayed across its width by default, as a
/// share of the across direction: the camber a strand layer's blade has.
const CAMBER: f64 = 0.3;

const fn default_camber() -> f64 {
    CAMBER
}

/// Half the width of the strip of texture one blade reads, in repeats.
const BLADE_STRIP: f64 = 0.02;

/// How far from the middle of the texture a blade's strip may sit, in repeats.
/// A tuft's blades stay in this band, so sliding the band along `u` changes
/// the whole tuft's tint.
const TUFT_BAND: f64 = 0.05;

/// The recipe of one grass tuft [`Prop`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GrassSpec {
    /// Namespaced asset id (for example `"env:meadow-tuft"`).
    pub id: String,
    /// Seeds every blade's place, height, lean and strip of texture.
    pub seed: u64,
    /// Blades at the nearest level of detail, from 4 to 64.
    pub blades: u32,
    /// Height of the tallest blade above `Y = 0`, in metres.
    pub height: f64,
    /// How much shorter the shortest blade is, as a share of `height` in `0.0..=0.9`.
    pub height_variation: f64,
    /// Radius of the circle the blades root in, in metres.
    pub clump_radius: f64,
    /// Width of a blade at its widest, at the nearest level, in metres.
    pub blade_width: f64,
    /// Lean from upright of a blade rooted at the rim, in radians. A blade
    /// nearer the centre leans less.
    pub lean: f64,
    /// How much further the tip leans than the root, in radians.
    pub bend: f64,
    /// How far below `Y = 0` the roots start, in metres, so a tuft on a slope
    /// or a bump does not show its base.
    pub root_depth: f64,
    /// Wind weight at the tip of the tallest blade, in `0.0..=1.0`. The
    /// surface shader moves a vertex of weight one about 0.17 m in the default
    /// wind, whatever the plant's size, so a short blade wants a low weight.
    pub sway: f32,
    /// Material key in [`ashlar::MaterialLibrary`] for the blades. It should
    /// be one-sided: see the module's text.
    pub material: String,
    /// Distance thresholds `[lod0_until, lod1_until]` in metres.
    pub lod_distances: [f32; 2],
    /// How far a blade's shading normals are splayed across its width, from 0
    /// to 3. At 0 a blade shades as a flat ribbon. The default, 0.3, is a
    /// slight camber, which reads from a few metres off. From 1 the two edges
    /// of a blade take the light differently enough that a blade seen close
    /// looks folded along its middle, at no cost in triangles.
    #[serde(default = "default_camber")]
    pub camber: f64,
}

impl GrassSpec {
    /// A meadow tuft: 16 blades to 0.36 m, leaning well out of a wide clump.
    #[must_use]
    pub fn meadow(id: impl Into<String>, seed: u64) -> Self {
        Self {
            id: id.into(),
            seed,
            blades: 16,
            height: 0.36,
            height_variation: 0.40,
            clump_radius: 0.16,
            blade_width: 0.028,
            lean: 0.45,
            bend: 0.55,
            root_depth: 0.05,
            sway: 0.50,
            material: "foliage:grass-blade".into(),
            lod_distances: [10.0, 26.0],
            camber: CAMBER,
        }
    }

    /// A short lawn tuft: 14 blades to 0.11 m, close and nearly upright.
    #[must_use]
    pub fn lawn(id: impl Into<String>, seed: u64) -> Self {
        Self {
            id: id.into(),
            seed,
            blades: 14,
            height: 0.11,
            height_variation: 0.30,
            clump_radius: 0.15,
            blade_width: 0.018,
            lean: 0.40,
            bend: 0.30,
            root_depth: 0.03,
            sway: 0.16,
            material: "foliage:grass-blade".into(),
            lod_distances: [8.0, 20.0],
            camber: CAMBER,
        }
    }

    /// A tall dry tuft: 10 narrow blades to 0.55 m that arch over at the tip.
    #[must_use]
    pub fn dry_tall(id: impl Into<String>, seed: u64) -> Self {
        Self {
            id: id.into(),
            seed,
            blades: 10,
            height: 0.55,
            height_variation: 0.40,
            clump_radius: 0.08,
            blade_width: 0.020,
            lean: 0.35,
            bend: 0.70,
            root_depth: 0.05,
            sway: 0.75,
            material: "foliage:dry-grass-blade".into(),
            lod_distances: [12.0, 30.0],
            camber: CAMBER,
        }
    }

    /// Override the blades' material key.
    #[must_use]
    pub fn with_material(mut self, material: impl Into<String>) -> Self {
        self.material = material.into();
        self
    }
}

/// One blade of a tuft, as every level draws it.
struct Blade {
    root: DVec3,
    /// The horizontal direction the blade leans toward.
    outward: DVec3,
    /// Its length along the curve's control polygon, in metres.
    length: f64,
    /// Lean from upright at the root and at the tip, in radians.
    lean: [f64; 2],
    /// Its height as a share of the spec's.
    stature: f64,
    /// The middle of its strip of texture.
    strip: f64,
    /// How open the blade's root is to the sky, by where it stands in the clump.
    open: f64,
}

impl Blade {
    /// The point and the unit tangent at `t` along the blade.
    fn at(&self, t: f64) -> (DVec3, DVec3) {
        let dir = |lean: f64| DVec3::Y * lean.cos() + self.outward * lean.sin();
        let half = self.length * 0.5;
        let p1 = self.root + dir(self.lean[0]) * half;
        let p2 = p1 + dir(self.lean[1]) * half;
        let s = 1.0 - t;
        let point = self.root * (s * s) + p1 * (2.0 * s * t) + p2 * (t * t);
        let tangent = ((p1 - self.root) * s + (p2 - p1) * t)
            .try_normalize()
            .unwrap_or(DVec3::Y);
        (point, tangent)
    }
}

/// The blades of `spec` in the order the levels keep a prefix of.
fn blades(spec: &GrassSpec) -> Vec<Blade> {
    // The golden angle, so any prefix of the blades is spread round the clump.
    const GOLDEN: f64 = 2.399_963_229_728_653;
    (0..spec.blades)
        .map(|index| {
            let i = i64::from(index);
            let rnd = |salt: i64| hash3(i, salt, 17, spec.seed);
            let azimuth = f64::from(index) * GOLDEN + (rnd(1) - 0.5) * 0.9;
            let rim = ((f64::from(index) + 0.5) / f64::from(spec.blades)).sqrt();
            let radius = spec.clump_radius * rim;
            let place = DVec3::new(azimuth.cos(), 0.0, azimuth.sin());
            // A blade leans out from the centre, turned a little off the radius.
            let turn = azimuth + (rnd(2) - 0.5) * 1.1;
            let outward = DVec3::new(turn.cos(), 0.0, turn.sin());
            let lean = spec.lean * (0.3 + 0.7 * rim) * (0.7 + 0.6 * rnd(3));
            let tip = lean + spec.bend * (0.55 + 0.9 * rnd(4));
            let stature = 1.0 - spec.height_variation * rnd(5);
            // The curve's height is half its length along each lean.
            let rise = (lean.cos() + tip.cos()).max(0.2) * 0.5;
            let length = (spec.height * stature + spec.root_depth) / rise;
            Blade {
                root: place * radius - DVec3::Y * spec.root_depth,
                outward,
                length,
                lean: [lean, tip],
                stature,
                strip: 0.5 + (rnd(6) - 0.5) * 2.0 * TUFT_BAND,
                open: 0.55 + 0.45 * rim,
            }
        })
        .collect()
}

/// The width of a blade at `t`, as a share of its widest: a short shoulder
/// above the root, then a taper to a point.
fn profile(t: f64) -> f64 {
    let shoulder = 0.7 + 0.3 * (t / 0.3).min(1.0);
    shoulder * (1.0 - t).powf(0.75)
}

/// The mesh of the first `kept` blades, each of `segments` segments and
/// `widen` times the spec's width.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a tuft's vertex counts and shader attributes fit u32 and f32"
)]
fn tuft_mesh(spec: &GrassSpec, blades: &[Blade], segments: u32, widen: f64) -> TriangleMesh {
    let mut mesh = TriangleMesh::default();
    let mut ao_sky = Vec::new();
    let mut curvature = Vec::new();
    let mut wind = Vec::new();
    let half_width = spec.blade_width * widen * 0.5;
    let ground = spec.root_depth / (spec.height + spec.root_depth);

    for blade in blades {
        let across = DVec3::Y.cross(blade.outward).normalize();
        // The sheet that faces up and in, then the one that faces down and out.
        for side in [1.0, -1.0] {
            let first = mesh.positions.len() as u32;
            // The way the sheet faces at each ring, which its triangles are
            // wound to. Its shading normals are not that: they are bent up.
            let mut faces = Vec::new();
            for ring in 0..=segments {
                let t = f64::from(ring) / f64::from(segments);
                let (point, tangent) = blade.at(t);
                // Perpendicular to the curve in the lean's plane, on this
                // sheet's side.
                let face = across.cross(tangent).normalize() * side;
                faces.push(face);
                // Above the ground from here on: nothing below it sways or is lit.
                let above = ((t - ground) / (1.0 - ground)).clamp(0.0, 1.0);
                let edges: &[f64] = if ring == segments {
                    &[0.0]
                } else {
                    &[-1.0, 1.0]
                };
                for &edge in edges {
                    let offset = across * (edge * half_width * profile(t));
                    let normal = (face * FACE_SHARE
                        + DVec3::Y * (1.0 - FACE_SHARE)
                        + across * (edge * spec.camber * FACE_SHARE))
                        .normalize();
                    mesh.positions.push(point + offset);
                    mesh.normals.push(normal);
                    mesh.uvs.push([blade.strip + edge * BLADE_STRIP, above]);
                    let ao = (0.18 + 0.82 * above.powf(0.7)) * (0.75 + 0.25 * blade.open);
                    let sky = 0.5 + 0.5 * above.sqrt() * blade.open;
                    ao_sky.push([ao as f32, sky as f32]);
                    curvature.push(0.5);
                    wind.push(spec.sway * (blade.stature * above.powf(1.5)) as f32);
                }
            }
            let mut triangle = |face: DVec3, a: u32, b: u32, c: u32| {
                let [pa, pb, pc] = [a, b, c].map(|v| mesh.positions[v as usize]);
                if (pb - pa).cross(pc - pa).dot(face) >= 0.0 {
                    mesh.indices.extend_from_slice(&[a, b, c]);
                } else {
                    mesh.indices.extend_from_slice(&[a, c, b]);
                }
                mesh.sources.push(FaceSource::BODY);
            };
            for ring in 0..segments {
                let low = first + ring * 2;
                if ring + 1 == segments {
                    triangle(faces[ring as usize], low, low + 1, low + 2);
                } else {
                    triangle(faces[ring as usize], low, low + 1, low + 3);
                    triangle(faces[ring as usize], low, low + 3, low + 2);
                }
            }
        }
    }

    mesh.attributes
        .insert("ashlar:ao_sky".into(), VertexData::F32x2(ao_sky));
    mesh.attributes
        .insert("ashlar:curvature".into(), VertexData::F32(curvature));
    mesh.attributes
        .insert("ashlar:wind_weight".into(), VertexData::F32(wind));
    mesh
}

/// How many blades each level keeps: all, half, and three or four, but never
/// more far off than at mid range.
fn kept(blades: u32) -> [u32; 3] {
    let mid = blades.div_ceil(2);
    [blades, mid, (blades / 4).clamp(3, 4).min(mid)]
}

/// Generate a grass tuft [`Prop`]: one piece a level, three levels, no
/// collider.
///
/// Level 0 draws every blade with three segments, level 1 half of them with
/// two, and level 2 three or four as single triangles; each coarser level's
/// blades are wider by `1 / sqrt(share kept)`. A blade of `n` segments is
/// `2 * (2 n - 1)` triangles, for its two sheets. Only level 0 casts shadows.
///
/// Every vertex carries `ashlar:wind_weight`, zero at the ground and
/// [`GrassSpec::sway`] at the tallest tip, `ashlar:ao_sky`, dark at the base
/// and darker in the middle of the clump, and a normal that is mostly
/// straight up. `u` picks the blade's strip of the texture and `v` runs from
/// the ground to the tip.
///
/// # Errors
///
/// Returns [`ValidationError`] if a dimension is out of range or the asset or
/// material identifier fails validation.
pub fn generate_grass(spec: &GrassSpec) -> Result<Prop, ValidationError> {
    let fail = |reason: &str| ValidationError {
        path: "grass".into(),
        reason: reason.into(),
    };
    let positive = |value: f64| value.is_finite() && value > 0.0;
    if !(spec.camber.is_finite() && (0.0..=3.0).contains(&spec.camber)) {
        return Err(fail("camber must be from 0 to 3"));
    }
    if !(4..=64).contains(&spec.blades) {
        return Err(fail("blades must be from 4 to 64"));
    }
    if !positive(spec.height) || !positive(spec.clump_radius) || !positive(spec.blade_width) {
        return Err(fail(
            "height, clump_radius and blade_width must be finite and positive",
        ));
    }
    if !(0.0..=0.9).contains(&spec.height_variation) {
        return Err(fail("height_variation must be in 0.0..=0.9"));
    }
    if !(spec.lean.is_finite() && spec.bend.is_finite())
        || spec.lean < 0.0
        || spec.bend < 0.0
        || spec.lean * 1.3 + spec.bend * 1.45 > 1.5
    {
        return Err(fail(
            "lean and bend must not be negative, and 1.3 * lean + 1.45 * bend at most 1.5 so no tip hangs",
        ));
    }
    if !spec.root_depth.is_finite() || spec.root_depth < 0.0 {
        return Err(fail("root_depth must be finite and not negative"));
    }
    if !(0.0..=1.0).contains(&spec.sway) {
        return Err(fail("sway must be in 0.0..=1.0"));
    }

    let all = blades(spec);
    let [near, mid, far] = kept(spec.blades);
    let level = |until: Option<f32>, shadows: bool, count: u32, segments: u32| {
        let widen = (f64::from(spec.blades) / f64::from(count)).sqrt();
        PropLevel {
            until,
            cast_shadows: shadows,
            pieces: vec![PropPiece {
                mesh: tuft_mesh(spec, &all[..count as usize], segments, widen),
                material: spec.material.clone(),
            }],
            impostor: None,
        }
    };
    let prop = Prop::new(
        spec.id.clone(),
        vec![
            level(Some(spec.lod_distances[0]), true, near, 3),
            level(Some(spec.lod_distances[1]), false, mid, 2),
            level(None, false, far, 1),
        ],
        Vec::new(),
    );
    prop.check()?;
    Ok(prop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ashlar::CookedBuilding;

    fn presets() -> [GrassSpec; 3] {
        [
            GrassSpec::meadow("test:meadow", 3),
            GrassSpec::lawn("test:lawn", 5),
            GrassSpec::dry_tall("test:dry", 7),
        ]
    }

    #[test]
    fn a_tuft_has_three_levels_of_fewer_wider_blades() {
        for spec in presets() {
            let prop = generate_grass(&spec).expect("a tuft");
            let triangles = prop.triangles();
            let [near, mid, far] = kept(spec.blades);
            assert_eq!(
                triangles,
                vec![near as usize * 10, mid as usize * 6, far as usize * 2],
                "{}",
                spec.id
            );
            assert_eq!(prop.colliders.len(), 0);
            // The widest ring of each level is wider than the one before it.
            let widths: Vec<f64> = prop
                .levels
                .iter()
                .map(|level| {
                    let mesh = &level.pieces[0].mesh;
                    mesh.positions[0].distance(mesh.positions[1])
                })
                .collect();
            assert!(widths[0] < widths[1] && widths[1] < widths[2], "{widths:?}");
        }
    }

    #[test]
    fn a_blade_is_rooted_below_the_ground_and_sways_only_above_it() {
        for spec in presets() {
            let prop = generate_grass(&spec).expect("a tuft");
            let [low, high] = prop.bounds;
            assert!((low.y + spec.root_depth).abs() < 1e-9, "{}", spec.id);
            assert!(
                high.y > spec.height * 0.9 && high.y < spec.height * 1.02,
                "{} stands {:.3} m against {:.3} m",
                spec.id,
                high.y,
                spec.height
            );
            let mesh = &prop.levels[0].pieces[0].mesh;
            let Some(VertexData::F32(wind)) = mesh.attributes.get("ashlar:wind_weight") else {
                panic!("no wind weight");
            };
            let Some(VertexData::F32x2(ao_sky)) = mesh.attributes.get("ashlar:ao_sky") else {
                panic!("no occlusion");
            };
            let mut most = 0.0_f32;
            for (index, position) in mesh.positions.iter().enumerate() {
                if position.y <= 0.0 {
                    assert!(wind[index] < 1e-6, "a root sways");
                    assert!(ao_sky[index][0] < 0.25, "a root is lit");
                }
                most = most.max(wind[index]);
                // Mostly up, on both sheets.
                assert!(mesh.normals[index].y > 0.6, "{:?}", mesh.normals[index]);
            }
            assert!(most <= spec.sway && most > spec.sway * 0.85);
        }
    }

    #[test]
    fn a_blade_has_two_sheets_wound_opposite_ways() {
        let prop = generate_grass(&GrassSpec::meadow("test:meadow", 3)).expect("a tuft");
        for level in &prop.levels {
            let mesh = &level.pieces[0].mesh;
            // The sheets of a blade cover the same triangles facing opposite
            // ways, so the area-weighted faces of a level cancel.
            let (mut sum, mut area) = (DVec3::ZERO, 0.0);
            for corner in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = corner.map(|index| mesh.positions[index as usize]);
                let face = (b - a).cross(c - a);
                sum += face;
                area += face.length();
            }
            assert!(
                area > 0.0 && sum.length() < area * 1e-9,
                "{sum:?} of {area}"
            );
        }
    }

    #[test]
    fn a_tuft_cooks_and_generates_the_same_bytes_twice() {
        let cook = |prop: &Prop| {
            prop.write_cooked(&|input| Ok(vec![[1.0, 0.0, 0.0, 1.0]; input.positions.len()]))
                .expect("cook a tuft")
        };
        for spec in presets() {
            let first = cook(&generate_grass(&spec).expect("a tuft"));
            let second = cook(&generate_grass(&spec).expect("a tuft"));
            assert_eq!(first, second, "{}", spec.id);
            let cooked = CookedBuilding::read(&first).expect("read a cooked tuft");
            assert_eq!(cooked.levels.len(), 3);
            assert_eq!(cooked.root_colliders.len(), 0);
        }
    }

    #[test]
    fn a_spec_out_of_range_is_refused() {
        let mut spec = GrassSpec::meadow("test:meadow", 3);
        spec.blades = 2;
        assert!(generate_grass(&spec).is_err());
        let mut spec = GrassSpec::meadow("test:meadow", 3);
        spec.bend = 1.4;
        assert!(generate_grass(&spec).is_err());
        let mut spec = GrassSpec::meadow("test:meadow", 3);
        spec.sway = 1.5;
        assert!(generate_grass(&spec).is_err());
    }
}
