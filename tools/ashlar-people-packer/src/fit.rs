//! Inspect the skin and the garment at the same instant of a cooked motion.
//! Contacts are candidates for inspection. There is no camera, secondary
//! movement, foot locking or simulation here, so visibility is a render test.

use std::{collections::HashMap, fs, path::PathBuf};

use anyhow::{Context, Result, ensure};
use ashlar_people::cooked::{CookedBody, CookedDrawn, CookedGarment, CookedMesh, Shown};
use ashlar_people_anim::{MotionBank, Pose, Rig};
use glam::{Mat4, Vec3};
use serde::Serialize;

#[derive(clap::Args)]
pub(super) struct Ask {
    /// The .body containing the skeleton and clips.
    #[arg(long)]
    body: PathBuf,
    /// A fitted .garment from the same body.
    #[arg(long)]
    garment: PathBuf,
    /// Name suffix of the outer panel, e.g. _upper or _skirt.
    #[arg(long)]
    part: String,
    /// Also check against a layer beneath the garment, e.g. trousers.
    #[arg(long)]
    under: Option<PathBuf>,
    /// Clip name, or clip:seconds to check a single instant. Repeat for several.
    #[arg(long)]
    clip: Vec<String>,
    /// How many instants to sample per clip, excluding a repeated end pose.
    #[arg(long, default_value_t = 12)]
    samples: u16,
}

#[derive(Serialize)]
struct Frame<'a> {
    clip: &'a str,
    seconds: f32,
    /// Largest opening between coincident vertices of the panel in bind pose.
    seam_mm: f32,
    /// Visible and hidden panel area together relative to the bind pose.
    area_ratio: f64,
    /// Worst absolute principal strain per triangle, averaged by rest area.
    /// Unlike area alone, stretching one way and shrinking the other cannot cancel.
    mean_strain: f64,
    /// Number of outer triangles crossed by the inner surface.
    crossing: usize,
    skin: usize,
    cloth: usize,
    stitched_pairs: usize,
    /// Approximate locations on the pattern, in bind space, in metres.
    centres: Vec<[f32; 3]>,
}

type Tri = [Vec3; 3];

fn triangle(vertices: &[Vec3], ids: &[u32]) -> Tri {
    std::array::from_fn(|i| vertices[ids[i] as usize])
}

fn skin(
    mesh: &CookedMesh,
    matrices: &[Mat4],
    clip: Option<&ashlar_people_anim::CompressedClip>,
    seconds: f32,
    lap: &ashlar_people_anim::HemLift,
) -> Vec<Vec3> {
    let shapes: Vec<_> = mesh
        .morphs
        .iter()
        .filter_map(|target| {
            Some((
                target,
                lap.weight(&target.name)
                    .or_else(|| clip?.shape(&target.name, seconds))?,
            ))
        })
        .filter(|(_, weight)| weight.abs() > 1e-6)
        .collect();
    mesh.positions
        .iter()
        .zip(&mesh.joint_indices)
        .zip(&mesh.joint_weights)
        .enumerate()
        .map(|(index, ((&p, ids), w))| {
            let mut point = Vec3::from(p);
            for (target, weight) in &shapes {
                point += Vec3::from(target.positions[index]) * *weight;
            }
            (0..4)
                .map(|i| matrices[usize::from(ids[i])].transform_point3(point) * w[i])
                .sum()
        })
        .collect()
}

// A proper segment crossing excludes a tangent and a common endpoint.
// Try the edges of both triangles. A small panel can lie inside a larger one.
fn pierces(outer: Tri, [origin, b, c]: Tri) -> bool {
    let ab = b - origin;
    let ac = c - origin;
    let normal = ab.cross(ac);
    let distances = outer.map(|p| (p - origin).dot(normal));
    for i in 0..3 {
        let j = (i + 1) % 3;
        if distances[i] * distances[j] >= 0. {
            continue;
        }
        let t = distances[i] / (distances[i] - distances[j]);
        let point = outer[i].lerp(outer[j], t);
        if [origin, b, c]
            .into_iter()
            .zip([b, c, origin])
            .all(|(p, q)| (q - p).cross(point - p).dot(normal) >= 0.)
        {
            return true;
        }
    }
    false
}

struct Bounds {
    low: Vec3,
    high: Vec3,
}

impl Bounds {
    fn of(points: &[Tri]) -> Self {
        let mut low = Vec3::splat(f32::INFINITY);
        let mut high = -low;
        for &p in points.iter().flatten() {
            low = low.min(p);
            high = high.max(p);
        }
        Self { low, high }
    }
    fn overlaps(&self, other: &Self) -> bool {
        self.low.cmple(other.high).all() && other.low.cmple(self.high).all()
    }
}

struct Tree<'a> {
    bounds: Bounds,
    faces: &'a [Tri],
    halves: Option<Box<[Tree<'a>; 2]>>,
}

impl<'a> Tree<'a> {
    fn build(faces: &'a mut [Tri]) -> Self {
        let bounds = Bounds::of(faces);
        if faces.len() <= 12 {
            return Self {
                bounds,
                faces,
                halves: None,
            };
        }
        let extent = bounds.high - bounds.low;
        let axis = if extent.x >= extent.y.max(extent.z) {
            0
        } else {
            usize::from(extent.z > extent.y) + 1
        };
        let mid = faces.len() / 2;
        let coord = |tri: &Tri| tri[0][axis] + tri[1][axis] + tri[2][axis];
        faces.select_nth_unstable_by(mid, |p, q| coord(p).total_cmp(&coord(q)));
        let (a, b) = faces.split_at_mut(mid);
        Self {
            bounds,
            faces: &[],
            halves: Some(Box::new([Self::build(a), Self::build(b)])),
        }
    }

    fn crosses(&self, face: Tri, bounds: &Bounds) -> bool {
        if !self.bounds.overlaps(bounds) {
            return false;
        }
        match &self.halves {
            Some(halves) => halves.iter().any(|half| half.crosses(face, bounds)),
            None => self
                .faces
                .iter()
                .any(|&other| pierces(face, other) || pierces(other, face)),
        }
    }
}

struct Fit<'a> {
    rig: Rig,
    body: &'a CookedBody,
    panel: &'a CookedMesh,
    beneath: Vec<&'a CookedMesh>,
    layers: usize,
    stitches: Vec<(usize, usize)>,
}

fn skinned(mesh: &CookedMesh) -> bool {
    !mesh.positions.is_empty()
        && mesh.positions.len() == mesh.joint_weights.len()
        && mesh.positions.len() == mesh.joint_indices.len()
}

impl<'a> Fit<'a> {
    fn new(
        body: &'a CookedBody,
        outer: &'a CookedGarment,
        inner: Option<&'a CookedGarment>,
        suffix: &str,
    ) -> Result<Self> {
        let rig = Rig::from_cooked(&body.bones).context("body has no humanoid rig")?;
        let mut covered = outer.covers;
        ensure!(body.fit() == outer.fits, "garment does not fit this body");
        let mut beneath = Vec::new();
        if let Some(inner) = inner {
            ensure!(
                body.fit() == inner.fits,
                "underlayer does not fit this body"
            );
            beneath.extend(inner.drawn.meshes.iter().filter(|m| skinned(m)));
            covered = covered.union(inner.covers);
        }
        let layers = beneath.len();
        let CookedDrawn { parts, meshes, .. } = &body.drawn;
        for part in parts {
            if matches!(part.shown, Shown::Uncovered(mask) if covered.0 & mask.0 == mask.0)
                || matches!(part.shown, Shown::Hair(_))
            {
                continue;
            }
            let mesh = &meshes[part.mesh as usize];
            if skinned(mesh) {
                beneath.push(mesh);
            }
        }
        ensure!(
            !beneath.is_empty(),
            "no skinned surfaces beneath this garment"
        );
        let mut candidates = outer
            .drawn
            .parts
            .iter()
            .filter(|p| p.name.ends_with(suffix));
        let part = candidates
            .next()
            .with_context(|| format!("no panel ending in {suffix:?}"))?;
        ensure!(candidates.next().is_none(), "ambiguous panel suffix");
        let panel = &outer.drawn.meshes[part.mesh as usize];
        ensure!(skinned(panel), "the chosen panel has no skin weights");
        let mut same = HashMap::new();
        let mut stitches = Vec::new();
        for (i, p) in panel.positions.iter().enumerate() {
            let key = (Vec3::from(*p) * 100_000.).round().as_ivec3();
            if let Some(&j) = same.get(&key) {
                stitches.push((i, j));
            } else {
                same.insert(key, i);
            }
        }
        Ok(Self {
            rig,
            body,
            panel,
            beneath,
            layers,
            stitches,
        })
    }
    fn check<'c>(
        &self,
        name: &'c str,
        seconds: f32,
        pose: &Pose,
        clip: Option<&ashlar_people_anim::CompressedClip>,
    ) -> Frame<'c> {
        // Pose::world is a change from the bind frame. Reconstruct the
        // posed frame before applying the inverse bind transform.
        let transforms: Vec<_> = self
            .body
            .inverse_bindposes
            .iter()
            .enumerate()
            .map(|(i, bind)| {
                Mat4::from_rotation_translation(
                    pose.world(&self.rig, i) * self.rig.bind_world_rotation(i),
                    pose.position(&self.rig, i),
                ) * Mat4::from_cols_array(bind)
            })
            .collect();
        let lap = ashlar_people_anim::HemLift::of(&self.rig, pose);
        let mut layers = Vec::new();
        let mut body = Vec::new();
        for (i, mesh) in self.beneath.iter().enumerate() {
            let inner = if i < self.layers {
                &mut layers
            } else {
                &mut body
            };
            let points = skin(mesh, &transforms, clip, seconds, &lap);
            inner.extend(
                mesh.indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|ids| triangle(&points, ids)),
            );
        }
        let skin_tree = Tree::build(&mut body);
        let layer_tree = Tree::build(&mut layers);
        let panel = skin(self.panel, &transforms, clip, seconds, &lap);
        let seam_mm = self
            .stitches
            .iter()
            .map(|&(i, j)| panel[i].distance(panel[j]) * 1000.)
            .fold(0., f32::max);
        let mut change = Deformation::default();
        let mut centres = Vec::new();
        let mut flesh = 0;
        let mut cloth = 0;
        for ids in self.panel.indices.as_chunks::<3>().0 {
            let face = triangle(&panel, ids);
            let rest = ids.map(|i| Vec3::from(self.panel.positions[i as usize]));
            change.measure(rest, face);
            let area = Bounds::of(&[face]);
            let hits_skin = skin_tree.crosses(face, &area);
            let hits_cloth = layer_tree.crosses(face, &area);
            flesh += usize::from(hits_skin);
            cloth += usize::from(hits_cloth);
            if hits_skin || hits_cloth {
                let centre: Vec3 = ids
                    .iter()
                    .map(|&i| Vec3::from(self.panel.positions[i as usize]))
                    .sum();
                centres.push((centre / 3.).to_array());
            }
        }
        Frame {
            clip: name,
            seconds,
            seam_mm,
            area_ratio: change.area / change.rest.max(f64::EPSILON),
            mean_strain: change.strain / change.rest.max(f64::EPSILON),
            skin: flesh,
            cloth,
            stitched_pairs: self.stitches.len(),
            crossing: centres.len(),
            centres,
        }
    }
}

// A triangle's two edges span its material coordinates. Compare their
// Gram matrices before and after the pose. The two roots of that
// generalised eigenproblem are the squared principal stretches.
#[derive(Default)]
struct Deformation {
    rest: f64,
    area: f64,
    strain: f64,
}

impl Deformation {
    fn measure(&mut self, before: Tri, after: Tri) {
        let gram = |[origin, x, y]: Tri| {
            let first = (x - origin).as_dvec3();
            let second = (y - origin).as_dvec3();
            (
                first.length_squared(),
                first.dot(second),
                second.length_squared(),
                first.cross(second).length(),
            )
        };
        let (xx, xy, yy, rest) = gram(before);
        if rest < 1e-13 {
            return;
        }
        let (uu, uv, vv, area) = gram(after);
        let trace = (xx * vv + yy * uu - 2. * xy * uv) / (rest * rest);
        let det = area / rest;
        let delta = (trace * trace - 4. * det * det).max(0.).sqrt();
        let high = f64::midpoint(trace, delta).max(0.).sqrt();
        let low = f64::midpoint(trace, -delta).max(0.).sqrt();
        self.rest += rest;
        self.area += area;
        self.strain += rest * (high - 1.).max(1. - low);
    }
}

pub(super) fn scan(ask: &Ask) -> Result<()> {
    ensure!(
        (1..=512).contains(&ask.samples),
        "use between 1 and 512 samples"
    );
    let body = CookedBody::from_bytes(&fs::read(&ask.body)?)?;
    let read = |path: &PathBuf| -> Result<_> { Ok(CookedGarment::from_bytes(&fs::read(path)?)?) };
    let garment = read(&ask.garment)?;
    let under = ask.under.as_ref().map(read).transpose()?;
    let fit = Fit::new(&body, &garment, under.as_ref(), &ask.part)?;
    let clips = MotionBank::from_cooked_clips(&body.clips);
    let mut pose = Pose::bind(&fit.rig);
    let show = |sample: Frame<'_>| -> Result<()> {
        println!("{}", serde_json::to_string(&sample)?);
        Ok(())
    };
    show(fit.check("bind", 0., &pose, None))?;
    for requested in &ask.clip {
        let (name, at) = requested
            .rsplit_once(':')
            .map_or((requested.as_str(), None), |(name, t)| (name, Some(t)));
        let clip = clips
            .get(name)
            .with_context(|| format!("no clip {name:?}"))?;
        let mut sample = |time: f32| -> Result<()> {
            ensure!(
                time.is_finite() && time >= 0. && time <= clip.duration,
                "{name} lasts {} s",
                clip.duration
            );
            clip.sample_into(time, &mut pose);
            fit.rig.apply_twist_bones(&mut pose);
            show(fit.check(name, time, &pose, Some(clip)))
        };
        if let Some(time) = at {
            sample(time.parse()?)?;
        } else {
            let end = ask.samples.saturating_sub(u16::from(!clip.looped)).max(1);
            for i in 0..ask.samples {
                sample(clip.duration * (f32::from(i) / f32::from(end)))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strain_distinguishes_rotation_from_a_stretch_that_preserves_area() {
        let face = [Vec3::ZERO, Vec3::X, Vec3::Y];
        let mut change = Deformation::default();
        change.measure(face, [Vec3::ZERO, Vec3::Y, Vec3::Z]);
        assert!(change.strain.abs() < 1e-8);
        change.measure(face, [Vec3::ZERO, Vec3::X * 2., Vec3::Y * 0.5]);
        assert!((change.area - change.rest).abs() < 1e-8);
        assert!((change.strain / change.rest - 0.5).abs() < 1e-8);
    }

    #[test]
    fn seams_that_touch_are_not_crossings() {
        let plane = [Vec3::ZERO, Vec3::X, Vec3::Y];
        let mut faces = vec![plane; 20];
        let tree = Tree::build(&mut faces);
        let hits = |face| tree.crosses(face, &Bounds::of(&[face]));
        assert!(!hits(plane));
        assert!(!hits([Vec3::ZERO, Vec3::X, Vec3::Z]));
        let p = Vec3::new(0.3, 0.3, 0.);
        assert!(hits([p - Vec3::Z, p + Vec3::Z, p + Vec3::Y]));
        let q = Vec3::new(0.6, 0.6, 0.);
        assert!(!hits([q - Vec3::Z, q + Vec3::Z, q + Vec3::Y]));
    }
}
