//! Hair grown as a wearable part. The shell gives it mass. The ribbons on
//! top carry individual locks and break the silhouette at the hairline.
mod coils;
mod crown;
mod drape;
mod loose;
mod short;
mod waves;

use std::f32::consts::{PI, TAU};

use anyhow::{Context, Result, ensure};
use ashlar_people::{PackAlpha, PackImage, PackMaterial};
use glam::{Vec3, vec2, vec3};
use serde::{Deserialize, Serialize};

use super::{Brought, Materials, Primitive};

/// A measured scalp in the same upright bind space as the imported skin.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Groom {
    /// Bone the roots follow.
    pub bone: String,
    /// Optional fallback joint for draping over the back. The plait and
    /// waves settle against this bone while the roots follow the head.
    #[serde(default)]
    pub drape: Option<String>,
    /// Centre of the skull ellipsoid, in metres.
    pub centre: [f32; 3],
    /// Half width, crown height and half depth from that centre, in metres.
    pub radii: [f32; 3],
    /// How the hair is dressed.
    pub style: GroomStyle,
    /// The name for dyes and secondary movement.
    pub material: String,
    /// Seed for the individual locks.
    #[serde(default)]
    pub seed: u32,
}

/// How a head of hair is dressed.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum GroomStyle {
    /// Swept from the temples into a coiled knot at the back of the crown.
    Knot,
    /// Three interleaved locks tied off between the shoulder blades.
    Plait,
    /// A side part and a loose wave cut at the jaw.
    Bob,
    /// A tapered nape with layers swept forward from a whorl at the crown.
    Crop,
    /// Three braided locks wrapped over the crown with loose wisps at the temples.
    Crown,
    /// Dense short curls with a soft, rounded crown.
    Coils,
    /// Long, loose waves with the sides swept back behind the ears.
    Waves,
}

fn noise(i: u32) -> f32 {
    let x = (i ^ 0x8253_b9c3).wrapping_mul(0x91e1_0da5);
    let x = (x ^ (x >> 16)).wrapping_mul(0xacd5_7b45);
    (x ^ (x >> 15)) as f32 / u32::MAX as f32
}

fn fade(low: f32, high: f32, v: f32) -> f32 {
    let u = ((v - low) / (high - low)).clamp(0., 1.);
    u * u * (3. - 2. * u)
}

// Three widths cut from one strip: the dense scalp, a lock and a
// handful of loose hairs. U goes across the grain throughout.
fn fibres(name: &str) -> [PackImage; 3] {
    let (columns, rows) = (1024, 512);
    let mut rgba = Vec::with_capacity(columns * rows * 4);
    let mut normals = Vec::with_capacity(columns * rows * 4);
    let mut gloss = Vec::with_capacity(columns * rows * 4);
    let byte = |x: f32| (x.clamp(0., 1.) * 255.).round() as u8;
    for row in 0..rows {
        let v = (row as f32 + 0.5) / rows as f32;
        for column in 0..columns {
            let (start, band, kind) = if column < 512 {
                (0, 512, 0)
            } else if column < 768 {
                (512, 256, 1)
            } else {
                (768, 256, 2)
            };
            let u = (column as f32 - start as f32 + 0.5) / band as f32;
            let across =
                column as f32 + (v * 7. + u * 8.).sin() * 1.9 + (v * 14. - u * 5.).cos() * 0.94;
            let fiber = |step: f32| {
                let at = across / step;
                let id = (at.floor() + 16.) as u32;
                let t = at.rem_euclid(1.);
                noise(id) * (1. - t) + noise(id + 1) * t
            };
            let line = fiber(1.65);
            let clump = fiber(8.);
            // The root is shaded by other locks. Let dark and light streaks
            // follow the same bent grain as the strand ridges in the normal.
            let lock = fiber(41.);
            let shade = 0.63 + 0.37 * fade(0., 0.39 + 0.19 * lock, v);
            let light = (0.205 + 0.526 * line + 0.388 * clump + 0.20 * lock) * shade;
            let across_slope =
                0.48 * (fiber(3.25) - 0.5) + 0.41 * (fiber(16.) - 0.5) + 0.14 * (lock - 0.5);
            let along_slope = 0.066 * (v * 18. + 6. * clump).sin();
            let n = vec3(across_slope, along_slope, 1.).normalize() * 0.5 + Vec3::splat(0.5);
            normals.extend_from_slice(&[byte(n.x), byte(n.y), byte(n.z), 255]);
            let rough = 0.94 - 0.12 * lock - 0.105 * clump - 0.09 * line;
            gloss.extend_from_slice(&[255, byte(rough), 0, 255]);
            let edge = u.min(1. - u);
            let alpha = match kind {
                0 => 1.,
                1 => {
                    fade(0., 0.24, edge)
                        * (0.112 + 0.88 * line)
                        * fade(0., 0.14 + 0.13 * clump, v)
                        * fade(0., 0.16 + 0.17 * (1. - clump), 1. - v)
                }
                _ => {
                    fade(0., 0.14, edge)
                        * fade(0.33, 0.81, 0.69 * line + 0.31 * fiber(13.))
                        * fade(0., 0.2, v)
                        * fade(0., 0.26, 1. - v)
                }
            };
            let sun = 0.15 * (lock - 0.5) + 0.13 * (shade - 1.);
            rgba.extend_from_slice(&[
                byte(light),
                byte(light * (1. + sun * 0.46)),
                byte(light * (1. + sun)),
                byte(alpha),
            ]);
        }
    }
    let image = |name, rgba, srgb| PackImage {
        name,
        width: columns as u32,
        height: rows as u32,
        srgb,
        repeat_u: false,
        repeat_v: false,
        rgba,
    };
    [
        image(name.to_string(), rgba, true),
        image(format!("{name}/normal"), normals, false),
        image(format!("{name}/roughness"), gloss, false),
    ]
}

fn material(name: &str, materials: &mut Materials<'_>) -> Result<u16> {
    if let Some(known) = materials.list.iter().position(|m| m.name == name) {
        ensure!(
            materials
                .images
                .iter()
                .any(|image| image.name == format!("groom/{name}")),
            "hair material {name} already belongs to an imported mesh"
        );
        return Ok(u16::try_from(known)?);
    }
    let slot = u32::try_from(materials.images.len())?;
    let index = u16::try_from(materials.list.len())?;
    materials.images.extend(fibres(&format!("groom/{name}")));
    materials.list.push(PackMaterial {
        name: name.into(),
        skin: false,
        complexion: None,
        iris: None,
        hair: true,
        base_color: [0.104, 0.040, 0.021, 1.],
        metallic: 0.,
        roughness: 0.575,
        emissive: [0.; 3],
        alpha: PackAlpha::Mask(0.325),
        double_sided: true,
        base_color_map: Some(slot),
        normal_map: Some(slot + 1),
        metallic_roughness_map: Some(slot + 2),
        occlusion_map: None,
        emissive_map: None,
        uv_transform: [1., 0., 0., 1., 0., 0.],
    });
    Ok(index)
}

struct Cut {
    mesh: Primitive,
    centre: Vec3,
    radii: Vec3,
    phase: f32,
    bone: u16,
}

const GATHER: Vec3 = vec3(0., 0.6, -0.8);
const UP: Vec3 = vec3(0., 0.8, 0.6);

fn ray(azimuth: f32, arc: f32) -> Vec3 {
    let tangent = Vec3::X * azimuth.sin() + UP * azimuth.cos();
    GATHER * arc.cos() + tangent * arc.sin()
}

// A short peak, temples, a dip in front of each ear and the nape.
fn edge(azimuth: f32) -> f32 {
    let mut lo = 0.;
    let mut hi = PI - 0.03;
    for _ in 0..14 {
        let arc = f32::midpoint(lo, hi);
        let p = ray(azimuth, arc);
        let turn = p.x.atan2(p.z).abs();
        let line = 0.45 + 0.044 * fade(0., 0.3, turn)
            - 0.14 * fade(0.3, 0.78, turn)
            - 0.55 * fade(0.76, 1.24, turn)
            + 0.19 * fade(1.21, 1.49, turn)
            - 0.77 * fade(1.61, 2.43, turn)
            - 0.095 * fade(2.43, PI, turn);
        if p.y > line {
            lo = arc;
        } else {
            hi = arc;
        }
    }
    f32::midpoint(hi, lo)
}

impl Cut {
    fn shell(&self, az: f32, start: f32, t: f32, extra: f32) -> Vec3 {
        let sweep = 0.22 * (t * PI).sin() + 0.16 * t;
        let radial = ray(az + sweep, start * (1. - t) + 0.005);
        let ridge = (az * 13. + 0.63 * (az * 5. + self.phase).sin() + self.phase).cos();
        let lift = 0.0004
            + extra
            + fade(0., 0.19, t) * (0.008 + ridge * 0.0027 + (az * 6. + self.phase).sin() * 0.0019);
        let mut point = self.centre + radial * self.radii + radial * lift;
        if radial.y < 0. {
            point.y += radial.y * 0.025;
        }
        point
    }

    // Adjacent strips meet at identical positions. The packer welds the
    // geometry while retaining separate UVs for each patch.
    fn patch(
        &mut self,
        cols: u32,
        rows: u32,
        uv: (f32, f32),
        surface: impl Fn(&Self, f32, f32) -> Vec3,
    ) {
        let base = self.mesh.positions.len() as u32;
        for row in 0..=rows {
            let t = row as f32 / rows as f32;
            for col in 0..=cols {
                let u = col as f32 / cols as f32;
                let point = surface(self, u, t);
                self.mesh.positions.push(point);
                self.mesh
                    .uvs
                    .push(vec2(uv.0 + (uv.1 - uv.0) * u, 0.004 + 0.992 * t));
                self.mesh
                    .influences
                    .push([(self.bone, 1.), (0, 0.), (0, 0.), (0, 0.)]);
                if col == 0 || row == 0 {
                    continue;
                }
                let at = base + row * (cols + 1) + col;
                self.mesh.triangles.extend([
                    [at - cols - 2, at - cols - 1, at],
                    [at - cols - 2, at, at - 1],
                ]);
            }
        }
    }

    /// An absent normal means flat shading in the glTF importer and would
    /// split every triangle. Share the smooth normal across each UV seam.
    /// Angle weighting keeps a few broad panels from flattening narrow
    /// neighbours. Add a little of the scalp's normal to ribbon normals so
    /// both sides of a flyaway catch the same light.
    fn finish(&mut self) {
        use std::collections::HashMap;
        let positions = &self.mesh.positions;
        let keys: Vec<_> = positions
            .iter()
            .map(|&p| super::quantised(p, 100_000.))
            .collect();
        let mut smooth = HashMap::with_capacity(positions.len());
        for &tri in &self.mesh.triangles {
            let ids = tri.map(|i| i as usize);
            let [a, b, c] = ids.map(|i| positions[i]);
            let Some(face) = (b - a).cross(c - a).try_normalize() else {
                continue;
            };
            for i in 0..3 {
                let vertex = positions[ids[i]];
                let left = positions[ids[(i + 1) % 3]] - vertex;
                let right = positions[ids[(i + 2) % 3]] - vertex;
                let angle = left.cross(right).length().atan2(left.dot(right));
                *smooth.entry(keys[ids[i]]).or_insert(Vec3::ZERO) += face * angle;
            }
        }
        let normals = positions
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let out = ((*p - self.centre) / self.radii / self.radii).normalize_or(Vec3::Y);
                let normal = smooth
                    .get(&keys[i])
                    .copied()
                    .unwrap_or_default()
                    .normalize_or(out);
                if self.mesh.uvs[i].x > 0.5 {
                    // A ribbon can fold over. The shading still faces away
                    // from the head, including the back of a fine lock.
                    let facing = if normal.dot(out) < 0. {
                        -normal
                    } else {
                        normal
                    };
                    (facing + out * 0.81).normalize_or(out)
                } else {
                    normal
                }
            })
            .collect();
        self.mesh.normals = Some(normals);
    }

    fn roots(&mut self, seed: u32) {
        for panel in 0..12 {
            self.patch(20, 23, (0.005, 0.495), |cut, u, t| {
                let phi = (panel as f32 + u) * TAU / 12.;
                cut.shell(phi, edge(phi) - 0.018 + 0.009 * (phi * 57.).sin(), t, 0.)
            });
        }
        for i in 0_u32..111 {
            let jitter = |offset: u32| noise(seed.wrapping_add(i * 83 + offset));
            let phi = (i as f32 + jitter(0) * 0.88) * TAU / 111.;

            let width = 0.028 + jitter(1) * 0.047;
            let lift = 0.0011 + jitter(2) * 0.0025;
            let twist = (jitter(3) - 0.5) * 0.06;
            self.patch(3, 22, (0.504, 0.746), |cut, u, t| {
                let across = u * 2. - 1.;
                let strand = phi + width * across + twist * (PI * t).sin();
                let height = lift * (1. - 0.8 * across * across) * fade(0., 0.09, t);
                cut.shell(strand, edge(strand) + 0.012, t, height)
            });
        }
    }

    fn fringe(&mut self, seed: u32) {
        // Fine, short locks begin unevenly before the dense hairline. Their
        // ends turn into the mass before the first visible break in the curls.
        for i in 0_u32..184 {
            let random = |n: u32| noise(seed.wrapping_add(i * 53 + n));
            let phi = (i as f32 + random(0)) * TAU / 184.;
            let length = edge(phi) + 0.034 + 0.058 * random(1);
            let bias = (random(2) - 0.5) * 0.09;
            let lift = 0.0007 + 0.0019 * random(3);
            let end = 0.108 + 0.167 * random(4);
            let first = self.mesh.uvs.len();
            self.patch(2, 10, (0.755, 0.996), |cut, u, t| {
                let width = 0.027 * (0.31 + fade(0., 0.5, t));
                let turn = phi + (u - 0.5) * width + t * bias;
                let height = lift * ((t * PI).sin() - 0.19) - 0.003 * fade(0.5, 1., t);
                cut.shell(turn, length, t * end, height)
            });
            // Keep the colour at the hairline close to the roots under
            // it. These fine hairs only travel partway to the knot.
            for uv in &mut self.mesh.uvs[first..] {
                uv.y = 0.061 + (end + 0.042) * uv.y;
            }
        }
        // Flyaways float above the swept locks and then rejoin them.
        for i in 0_u32..61 {
            let random = |n: u32| noise(seed.wrapping_add(i * 59 + n));
            let phi = TAU * random(9);
            let arc = edge(phi);
            let from = 0.03 + 0.36 * random(3);
            let to = 0.3 + 0.24 * random(7);
            self.patch(1, 15, (0.765, 0.985), |cut, u, t| {
                let wave = (PI * t).sin();
                let turn = phi + wave * (random(1) - 0.5) * 0.16 + (u - 0.5) * 0.013;
                cut.shell(
                    turn,
                    arc,
                    from + to * t,
                    0.0012 + wave * (0.002 + random(2) * 0.005),
                )
            });
        }
    }

    fn tendrils(&mut self, seed: u32) {
        for sign in [-1., 1.] {
            let centre = self.centre;
            let radii = self.radii;
            let scale = radii.y / 0.089;
            let curl = |t: f32, bias: f32| {
                let turn = 6.7 * t + sign * 0.31 + bias;
                let fall = fade(0., 0.32, t);
                let x = 0.59 + 0.345 * fade(0., 0.53, t) + 0.054 * turn.sin() * fall;
                let z = 0.41 + fall * (0.25 + 0.071 * turn.cos()) - 0.105 * fade(0.57, 1.0, t);
                centre + radii * vec3(sign * x, 0.73 - t, z)
            };
            let length = if sign > 0. { 1.28 } else { 1.11 };
            self.lock(
                24,
                Vec3::Z,
                |t| curl(t * length, 0.),
                |t| scale * (0.00015 + 0.0036 * (1. - fade(0.27, 1., t))),
            );
            self.lock(
                24,
                Vec3::Z,
                |t| curl(t * length * 0.82, 0.72),
                |t| scale * (0.00013 + 0.0019 * (1. - fade(0.26, 1., t))),
            );
            for i in 0_u32..9 {
                let random = |n: u32| noise(seed.wrapping_add(i * 79 + n));
                let length = if sign > 0. { 1.23 } else { 0.97 };
                let reach = length * (0.82 + random(0) * 0.32);
                let fall = 0.04 * random(1);
                let root = 0.56 + 0.12 * random(5);
                let skew = random(3) - 0.5;
                let span = if i < 3 { 0.10 } else { 0.072 };
                let strand = if i < 3 {
                    (0.505, 0.745)
                } else {
                    (0.755, 0.995)
                };
                self.patch(3, 22, strand, |cut, u, t| {
                    let bend = t * reach;
                    let across = (u - 0.5) * span * (1. - 0.97 * t);
                    let az = bend * 6.5 + sign * 0.38 + skew * 0.57;
                    let curl = az.sin() * 0.048 * fade(0., 0.32, bend);
                    let width = root
                        + (0.937 - root) * fade(0., 0.55, bend)
                        + curl
                        + across
                        + 0.07 * skew * fade(0.5, 1., t);
                    let up = 0.69 - bend + fall;
                    let depth = 0.36
                        + 0.22 * fade(0., 0.32, bend)
                        + 0.065 * az.cos()
                        + 0.04 * skew
                        + -0.09 * fade(0.47, 0.92, bend)
                        - across * (1.34 - 0.46 * t);
                    cut.centre + cut.radii * vec3(sign * width, up, depth)
                });
            }
        }
    }

    /// A lock with an oval section, transported along a curved path.
    fn lock(
        &mut self,
        rows: u32,
        base: Vec3,
        path: impl Fn(f32) -> Vec3,
        width: impl Fn(f32) -> f32,
    ) {
        let mut axis = base;
        let mut sections = Vec::new();
        for i in 0..=rows {
            let at = i as f32 / rows as f32;
            let tangent =
                (path((at + 0.001).min(1.)) - path((at - 0.001).max(0.))).normalize_or_zero();
            axis = (axis - tangent * tangent.dot(axis)).normalize_or_zero();
            sections.push((path(at), axis, tangent.cross(axis)));
        }
        self.patch(9, rows, (0.016, 0.42), |_, u, t| {
            let (centre, x, y) = sections[(t * rows as f32).round() as usize];
            let angle = u * TAU;
            centre + width(t) * (x * angle.cos() + y * angle.sin() * 0.86)
        });
    }

    fn plait(&mut self, seed: u32) {
        let base = self.centre + GATHER * self.radii;
        let scale = self.radii.y / 0.089;
        let arc = |t: f32| (t / 0.237).min(1.) * PI * 0.5;
        let centre = |t: f32| {
            base + scale
                * vec3(
                    0.018 * (5.2 * t).sin() * t,
                    0.055 * (arc(t).cos() - 1.) - 0.345 * (t - 0.237).max(0.),
                    -0.013 - 0.055 * arc(t).sin() - 0.007 * fade(0.38, 0.88, t),
                )
        };
        let taper = |t: f32| 1.0 - 0.39 * t - 0.47 * fade(0.87, 1., t);
        let depth = |t: f32| vec3(0., arc(t).cos(), -arc(t).sin());
        // One lock wound across the root binds the three together.
        self.lock(
            72,
            Vec3::Z,
            |t| {
                let angle = t * TAU * 3.2;
                let at = 0.051 * t;
                centre(at)
                    + scale * (Vec3::X * (0.025 * angle.cos()) + depth(at) * (0.019 * angle.sin()))
            },
            |_| 0.0043 * scale,
        );
        // Each lock crosses in front of its neighbour, then behind the next.
        // A figure of eight in section gives the overlapping chevrons.
        for i in 0..3 {
            let start = TAU * i as f32 / 3.;
            let path = |t: f32| {
                let angle = start + TAU * (2.8 * t + 0.85 * t * t);
                centre(t)
                    + scale
                        * taper(t)
                        * (Vec3::X * (0.018 * angle.sin())
                            + depth(t) * (0.009 * (2. * angle).sin()))
            };
            self.lock(144, Vec3::X, path, |t| scale * 0.0129 * taper(t));
            for j in 0..13 {
                let a = TAU * noise(seed.wrapping_add(59 * i + 73 * j));
                let extra = noise(seed.wrapping_add(311 * i + 17 * j));
                self.patch(1, 115, (0.76, 0.99), |_, u, t| {
                    let line = a + 2.3 * t + u * 0.28;
                    let loose = (PI * t * 6. + a).sin() * 0.0034 * extra;
                    path(t)
                        + scale
                            * (0.0139 + loose)
                            * taper(t)
                            * (Vec3::X * line.sin() + depth(t) * line.cos())
                });
            }
        }
        let tie = centre(0.983);
        self.lock(
            38,
            Vec3::Y,
            |t| {
                let a = t * TAU * 2.5;
                tie + scale * vec3(0.0072 * a.cos(), 0.006 * (t - 0.5), 0.0072 * a.sin())
            },
            |_| scale * 0.0022,
        );
        for i in 0..35 {
            let angle = TAU * noise(seed.wrapping_add(41 * i));
            let offset = vec3(angle.sin(), 0., angle.cos());
            let length = 0.042 + 0.032 * noise(seed.wrapping_add(11 * i));
            self.patch(3, 13, (0.506, 0.745), |_, u, t| {
                tie + scale
                    * (vec3(0.009 * t, -length * t, -0.004 * t * t)
                        + offset * (0.002 + 0.012 * t)
                        + offset.cross(Vec3::Y) * ((u - 0.5) * 0.012 * (1. - 0.9 * t)))
            });
        }
    }

    fn knot(&mut self) {
        let anchor = self.centre + GATHER * self.radii + GATHER * 0.026;
        // Fold the ends into a compact core under the outer loops. The
        // winding changes pitch as it crosses the roll.
        let phase = self.phase;
        self.patch(42, 15, (0.01, 0.49), |_, u, t| {
            let angle = u * TAU + phase + t * TAU;
            let along = (t - 0.5) * PI;
            let radial = UP * angle.cos() + Vec3::X * angle.sin();
            anchor + GATHER * (0.029 * along.sin()) + radial * (0.0365 * along.cos())
        });
        // Wind the gathered tail in overlapping folds. Tuck both ends
        // below the core, keeping the loops round at the silhouette.
        let spiral = |start: f32, t: f32| {
            let turn = PI * t;
            let angle = start + t * TAU * 0.88 + 0.37 * turn.sin();
            let radial = UP * angle.sin() + Vec3::X * angle.cos();
            let ridge = (start * 4. + turn * 1.8).sin();
            let radius = 0.006 + (0.028 + 0.002 * ridge) * turn.sin();
            let point = anchor + radial * radius + GATHER * (0.024 * turn.cos() + 0.0018 * ridge);
            (point, radial * turn.sin() + GATHER * turn.cos())
        };
        for i in 0..10 {
            let start = TAU * i as f32 / 10. + phase;
            self.lock(
                36,
                GATHER,
                |t| spiral(start, t).0,
                |t| 0.007 + 0.006 * (t * PI).sin(),
            );
        }
        for i in 0..49 {
            let offset = noise(i + 813);
            let start = TAU * (i as f32 + offset) / 49. + phase;
            self.patch(2, 24, (0.505, 0.745), |_, u, v| {
                let a = start + (u - 0.5) * 0.41;
                let (p, normal) = spiral(a, v);
                let lift = 0.011 + 0.005 * offset + 0.0018 * (v * 9. + a * 7.).sin();
                p + normal * ((PI * v).sin() * 1.5).min(1.) * lift
            });
        }
    }
}

impl Groom {
    pub(super) fn build(
        &self,
        part: usize,
        bones: &[String],
        skin: &[Primitive],
        materials: &mut Materials<'_>,
    ) -> Result<Brought> {
        ensure!(
            !self.material.trim().is_empty(),
            "groom needs a material name"
        );
        let radii = Vec3::from(self.radii);
        let centre = Vec3::from(self.centre);
        ensure!(
            radii.is_finite()
                && radii.min_element() > 0.02
                && radii.max_element() < 0.3
                && centre.is_finite(),
            "groom needs a finite centre and skull radii in metres"
        );
        let bone = u16::try_from(
            bones
                .iter()
                .position(|bone| bone == &self.bone)
                .with_context(|| format!("no bone named {} to carry the hair", self.bone))?,
        )?;
        let mesh = Primitive {
            positions: Vec::new(),
            normals: None,
            uvs: Vec::new(),
            colors: None,
            influences: Vec::new(),
            triangles: Vec::new(),
            morphs: Vec::new(),
            material: material(&self.material, materials)?,
            material_name: self.material.clone(),
        };
        let mut cut = Cut {
            mesh,
            centre,
            radii,
            phase: noise(self.seed) * TAU,
            bone,
        };
        if matches!(
            self.style,
            GroomStyle::Plait | GroomStyle::Knot | GroomStyle::Crown
        ) {
            cut.roots(self.seed);
            cut.fringe(self.seed);
            cut.tendrils(self.seed);
        }
        match self.style {
            GroomStyle::Crop => cut.crop(self.seed),
            GroomStyle::Crown => cut.crown(self.seed),
            GroomStyle::Waves => cut.waves(self.seed),
            GroomStyle::Coils => cut.coils(self.seed),
            GroomStyle::Bob => cut.bob(self.seed),
            GroomStyle::Knot => cut.knot(),
            GroomStyle::Plait => cut.plait(self.seed),
        }
        if let Some(name) = &self.drape {
            ensure!(
                matches!(self.style, GroomStyle::Plait | GroomStyle::Waves),
                "only a plait or long waves can drape"
            );
            let back = u16::try_from(
                bones
                    .iter()
                    .position(|known| known == name)
                    .with_context(|| format!("no bone named {name} to carry the ends"))?,
            )?;
            ensure!(
                back != bone,
                "the ends need a different bone from the roots"
            );
            cut.drape(skin, back);
        }
        cut.finish();
        Ok(Brought {
            part,
            from: [Some("groom".into()), None],
            bone,
            prims: vec![cut.mesh],
        })
    }
}
