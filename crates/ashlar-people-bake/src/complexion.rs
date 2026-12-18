//! Transfer fine skin detail to a measured face. Rasterise the neutral head
//! through its own UVs so an expression or an identity slider carries the same
//! marks with it. Keep the source's pores, colour variations and small normals.
mod beard;
mod finish;
use ashlar_people::{BodyPack, CharacterSpec, FaceFrame};
use ashlar_people_skin::RgbaImage;
use finish::Finish;
use glam::{Vec2, Vec3, vec2, vec3};

#[derive(Clone, Copy)]
pub(super) enum Channel {
    Colour,
    Normal,
    Roughness,
}

#[derive(Clone, Copy)]
struct Skin {
    finish: Option<Finish>,
    beard: Option<beard::Beard>,
    years: f32,
    freckles: f32,
    seed: u32,
    phase: f32,
}

#[derive(Default, Clone, Copy)]
struct Sample {
    tint: Vec3,
    height: f32,
    roughness: f32,
}

#[derive(Clone, Copy)]
struct Mark {
    pixel: usize,
    sample: Sample,
    slope: Vec2,
}

pub(super) struct Layer {
    size: (u32, u32),
    marks: Vec<Mark>,
}

fn fade(low: f32, high: f32, at: f32) -> f32 {
    let t = ((at - low) / (high - low)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn bell(v: f32) -> f32 {
    let a = (1. - v * v).max(0.);
    a * a
}

fn patch(p: Vec2, at: Vec2, size: Vec2) -> f32 {
    let d = (p - at) / size;
    let a = (1. - d.length_squared()).max(0.);
    a * a
}

// Deterministic points in cells. Their radii stay inside the cell so they
// remain continuous at a boundary, including across a UV split.
fn mix(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

fn spots(p: Vec2, pitch: f32, density: f32, seed: u32) -> f32 {
    if density <= 0. {
        return 0.;
    }
    let cell = p / pitch;
    let i = cell.floor();
    let bits = mix((i.x as i32 as u32).wrapping_mul(0x9e37_79b9)
        ^ (i.y as i32 as u32).wrapping_mul(0x517c_c1b7)
        ^ seed);
    let unit = |shift: u32| ((bits >> shift) & 255) as f32 / 255.;
    if unit(0) >= density {
        return 0.;
    }
    let centre = vec2(unit(8), unit(16)) * 0.35 + Vec2::splat(0.325);
    let radius = 0.125 + unit(24) * 0.195;
    bell((cell - i - centre).length() / radius) * (0.55 + unit(8) * 0.45)
}

impl Skin {
    fn of(spec: &CharacterSpec) -> Self {
        let seed = mix((spec.seed as u32) ^ (spec.seed >> 32) as u32);
        let finish = Finish::of(spec);
        Self {
            finish: (finish != Finish::default()).then_some(finish),
            beard: beard::Beard::of(spec, seed),
            years: fade(27., 78., spec.phenotype.age),
            freckles: spec.appearance.freckles.clamp(0., 1.),
            seed,
            phase: seed as f32 * (std::f32::consts::TAU / u32::MAX as f32),
        }
    }

    fn sample(self, point: Vec3) -> Option<Sample> {
        let skin = self.bare(point);
        let Some(beard) = self.beard.and_then(|b| b.sample(point)) else {
            return skin;
        };
        let face = skin.unwrap_or_default();
        Some(Sample {
            tint: face.tint + beard.tint + face.tint * beard.tint,
            height: face.height + beard.height,
            roughness: face.roughness + beard.roughness,
        })
    }

    fn bare(self, point: Vec3) -> Option<Sample> {
        let xy = point.truncate();
        let x = xy.x.abs();
        let y = xy.y;
        let edge = fade(-10., 6., point.z)
            * (1. - fade(53., 68., x))
            * fade(-115., -96., y)
            * (1. - fade(47., 62., y));
        if edge <= 0. {
            return None;
        }
        let age = self.years;
        let side = vec2(x, y);
        let cheek = patch(side, vec2(37., -30.), vec2(36., 26.));
        let lower_lid = patch(side, vec2(32., -12.), vec2(23., 11.));
        let temple = patch(side, vec2(50., 6.), vec2(15., 37.));
        let forehead = patch(xy, vec2(0., 34.), vec2(56., 29.));
        let lip = patch(side, vec2(0., -69.), vec2(23., 12.));
        let wiggle = (xy.x * 0.55 + xy.y * 0.34 + self.phase).sin();
        let grain =
            (xy.x * 1.27 - xy.y * 2.1).sin() * (xy.x * 0.43 + xy.y * 1.62 + self.phase).cos();
        let mut crease = 0.;
        let mut shade = 0.;
        if age > 0. {
            if y > 18. {
                let curl = (xy.x * 0.13 + self.phase).sin() * 0.57 - x * x * 0.0038 + wiggle * 0.23;
                for (height, width, depth) in [(28., 35., 0.54), (35., 43., 0.72), (43., 32., 0.44)]
                {
                    let dist = y - height - curl;
                    let length = bell(xy.x / width);
                    crease += length * bell(dist / 0.92) * depth;
                    shade += length * bell(dist / 2.1) * depth;
                }
            }
            // Furrows at the inner brows, then the lower rim of the orbit.
            let frown = x - 4.3 - (y - 18.) * 0.14 - 0.3 * wiggle;
            crease += bell(frown / 1.2) * bell((y - 19.) / 11.) * 0.64;
            let orbit = y + 12.6 - (x - 30.).powi(2) * 0.019 + wiggle * 0.18;
            let lid = bell((x - 30.) / 19.);
            crease += lid * (bell(orbit / 1.25) + 0.43 * bell((orbit + 3.) / 0.83));
            shade += lid * bell(orbit / 3.);
            // A broken fan from the outer canthus, never across the eye.
            if x > 40. {
                let along = x - 43.;
                let cover = bell((along - 6.) / 10.) * fade(0., 4., along);
                for slope in [-0.75, -0.33, 0.03, 0.46] {
                    let dist = y + 1.9 - along * slope + wiggle * 0.23;
                    crease += cover * bell(dist / 0.88) * 0.85;
                    shade += cover * bell(dist / 1.85) * 0.62;
                }
            }
            // The fold wraps out and down from the wing of the nose.
            let turn = (-y - 43.).clamp(0., 38.);
            let fold = x - (15.3 + turn * (0.66 - 0.0095 * turn)) - 0.32 * wiggle;
            let length = bell((y + 58.) / 23.);
            crease += length * bell(fold / 1.7);
            shade += length * bell((fold + 0.5) / 4.2);
            let cheek_line = bell((y + 43. - (x - 44.) * 0.51) / 1.1) * bell((x - 47.) / 13.);
            crease += cheek_line * 0.37;
            let lip_line = bell((y + 57.) / 8.5)
                * bell((x - 10.) / 10.)
                * bell(((x - 0.16 * (y + 60.)) * 1.18).sin() / 0.65);
            crease += 0.48 * lip_line;
            let corner = x - 23. + (y + 72.) * 0.27;
            crease += 0.82 * bell(corner / 1.32) * bell((y + 79.) / 13.);
            shade += bell(corner / 3.1) * bell((y + 79.) / 13.);
        }
        let lines = age * crease * (1.08 + 0.22 * grain);
        let darkness = age * 1.27 * shade;
        let bridge = patch(side, vec2(0., -24.), vec2(32., 19.));
        let field = (cheek + bridge).min(1.);
        let freckles = field * spots(xy, 3.4, self.freckles, self.seed);
        let lentigines =
            (temple + cheek + forehead) * age * spots(xy, 8.6, 0.42, self.seed ^ 0x0d35);
        let stain = freckles * 0.36 + lentigines * 0.31;
        let red = cheek * (0.14 + 0.08 * wiggle + 0.16 * age);
        let cool = lower_lid * (0.08 + 0.92 * age);
        let sockets = patch(side, vec2(31., 2.), vec2(28., 23.));
        let cheek_shadow = patch(side, vec2(46., -55.), vec2(30., 34.));
        let marbling = spots(xy, 17., 0.84, self.seed ^ 0x42d7)
            + 0.67 * spots(xy, 11., 0.77, self.seed ^ 0xa757);
        let variation =
            (marbling - 0.19) * (0.2 + age) * (0.25 + cheek + lower_lid + temple + forehead);
        let tint = vec3(0.025, -0.065, -0.05) * red
            - vec3(0.11, 0.15, 0.115) * cool
            - vec3(0.84, 1., 1.1) * stain
            - vec3(0.04, 0.104, 0.12) * variation
            - vec3(0.095, 0.115, 0.11) * (age * sockets)
            - vec3(0.06, 0.08, 0.08) * (age * cheek_shadow)
            - vec3(0.115, 0.139, 0.145) * lines
            - vec3(0.09, 0.11, 0.11) * darkness
            + vec3(-0.12, 0.20, 0.23) * (lip * age)
            + vec3(-0.04, -0.02, 0.006) * ((cheek + forehead) * age);
        let surface = self
            .finish
            .map(|f| f.at(point, grain, variation))
            .unwrap_or_default();
        Some(Sample {
            tint: (tint + surface.tint) * edge,
            height: (-0.155 * lines + surface.height) * edge,
            roughness: edge * (0.048 * age + 0.055 * darkness + 0.03 * lines + surface.roughness),
        })
    }
}

impl Layer {
    pub(super) const fn size(&self) -> (u32, u32) {
        self.size
    }
    pub(super) fn new(
        pack: &BodyPack,
        index: usize,
        frame: FaceFrame,
        spec: &CharacterSpec,
        size: (u32, u32),
    ) -> Self {
        let mut layer = Self {
            size,
            marks: Vec::new(),
        };
        let skin = Skin::of(spec);
        let mesh = &pack.mesh;
        let scale = vec2(size.0 as f32, size.1 as f32);
        // The underside of the chin and the backs of the cheeks still
        // carry hair. Culling at the front of the face leaves saw teeth.
        let (chin, cheek) = if skin.beard.is_some() {
            (-125., -62.)
        } else {
            (-115., -10.)
        };
        for (i, quad) in mesh.quads.iter().enumerate() {
            if mesh.face_materials.get(i).copied().map(usize::from) != Some(index) {
                continue;
            }
            let points = quad.map(|v| frame.point(mesh.positions[v as usize]));
            if points.iter().all(|p| p.y < chin)
                || points.iter().all(|p| p.y > 62.)
                || points.iter().all(|p| p.z < cheek)
            {
                continue;
            }
            let uv = if let Some(face) = mesh.face_uvs.get(i) {
                face.map(|v| mesh.uv_pool[v as usize] * scale)
            } else {
                quad.map(|v| mesh.uvs[v as usize] * scale)
            };
            for corners in [[0, 1, 2], [0, 2, 3]] {
                layer.triangle(skin, corners.map(|j| points[j]), corners.map(|j| uv[j]));
            }
        }
        // A texel right on a diagonal belongs to only one triangle.
        layer.marks.sort_unstable_by_key(|m| m.pixel);
        layer.marks.dedup_by_key(|m| m.pixel);
        layer
    }

    fn triangle(&mut self, skin: Skin, [p0, p1, p2]: [Vec3; 3], [uv0, uv1, uv2]: [Vec2; 3]) {
        let det = (uv1 - uv0).perp_dot(uv2 - uv0);
        if det.abs() < 1e-6 {
            return;
        }
        let min = uv0.min(uv1).min(uv2).floor().max(Vec2::ZERO);
        let max = uv0
            .max(uv1)
            .max(uv2)
            .ceil()
            .min(vec2(self.size.0 as f32, self.size.1 as f32));
        let du = ((p1 - p0) * (uv2.y - uv0.y) - (p2 - p0) * (uv1.y - uv0.y)) / det;
        let dv = ((p2 - p0) * (uv1.x - uv0.x) - (p1 - p0) * (uv2.x - uv0.x)) / det;
        for y in min.y as u32..max.y as u32 {
            for x in min.x as u32..max.x as u32 {
                let at = vec2(x as f32 + 0.5, y as f32 + 0.5) - uv0;
                let along = at.perp_dot(uv2 - uv0) / det;
                let across = (uv1 - uv0).perp_dot(at) / det;
                if along < 0. || across < 0. || along + across > 1. {
                    continue;
                }
                let point = p0 + (p1 - p0) * along + (p2 - p0) * across;
                let Some(sample) = skin.sample(point) else {
                    continue;
                };
                let slope = if sample.height.abs() > 0.0001 {
                    let derivative = |direction: Vec3| {
                        let step = direction.normalize_or_zero() * 0.18;
                        let z = |d| skin.sample(point + d).map_or(0., |v| v.height);
                        (z(-step) - z(step)) / 0.36
                    };
                    vec2(derivative(du), derivative(dv))
                } else {
                    Vec2::ZERO
                };
                self.marks.push(Mark {
                    pixel: (y * self.size.0 + x) as usize,
                    sample,
                    slope,
                });
            }
        }
    }

    pub(super) fn apply(&self, image: &mut RgbaImage, channel: Channel) {
        if self.size != (image.width, image.height) {
            return;
        }
        for &Mark {
            pixel,
            sample,
            slope,
        } in &self.marks
        {
            let texel = &mut image.data[4 * pixel..4 * pixel + 3];
            let byte = |n: f32| n.round().clamp(0., 255.) as u8;
            match channel {
                Channel::Colour => {
                    for (value, offset) in texel.iter_mut().zip(sample.tint.to_array()) {
                        *value = byte(f32::from(*value) * (1. + offset));
                    }
                }
                Channel::Roughness => {
                    texel[1] = byte(f32::from(texel[1]) + 255. * sample.roughness);
                }
                Channel::Normal if slope != Vec2::ZERO => {
                    let at = |i: usize| f32::from(texel[i]) / 127.5 - 1.;
                    let normal = vec3(at(0) + slope.x, at(1) + slope.y, at(2)).normalize_or_zero();
                    for (value, n) in texel.iter_mut().zip(normal.to_array()) {
                        *value = byte((n + 1.) * 127.5);
                    }
                }
                Channel::Normal => {}
            }
        }
    }
}

/// A common layout has the head alone on one square of a double-width
/// atlas. Each head gets its own skin maps. Only keep the occupied square
/// when every triangle fits, with a gutter for bilinear filtering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tile {
    Left,
    Right,
}

impl Tile {
    pub(super) fn for_head(pack: &BodyPack, index: usize, uvs: &mut [Vec2]) -> Option<Self> {
        let material = pack.materials.get(index)?;
        material.complexion?;
        if material.emissive_map.is_some() || material.occlusion_map.is_some() {
            return None;
        }
        let mut width = u32::MAX;
        for slot in material.maps().into_iter().flatten() {
            let image = pack.images.get(slot as usize)?;
            if image.width != image.height.checked_mul(2)? {
                return None;
            }
            width = width.min(image.width);
        }
        Self::fit(uvs, width)
    }

    fn fit(uvs: &mut [Vec2], width: u32) -> Option<Self> {
        if width < 16 || uvs.is_empty() {
            return None;
        }
        let margin = 2. / width as f32;
        let right = uvs[0].x >= 0.5;
        let start = if right { 0.5 } else { 0. };
        let range = (start + margin)..=(start + 0.5 - margin);
        if !uvs.iter().all(|uv| range.contains(&uv.x)) {
            return None;
        }
        for uv in uvs {
            uv.x = (uv.x - start) * 2.;
        }
        Some(if right { Self::Right } else { Self::Left })
    }

    pub(super) fn crop(self, image: &mut RgbaImage) {
        let half = image.width as usize * 2;
        let skip = if self == Self::Left { 0 } else { half };
        for row in 0..image.height as usize {
            let src = 2 * half * row + skip;
            image.data.copy_within(src..src + half, row * half);
        }
        image.width /= 2;
        image.data.truncate(image.height as usize * half);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(age: f32) -> Layer {
        // The same skin patch in two UV islands. One is in reverse order.
        let mut pack = ashlar_people::build_synthetic_pack();
        let frame = FaceFrame {
            eyes: [0., 1.56, 0.],
            span: 0.06,
            nose: 0.036,
            mouth: 0.069,
            chin: 0.115,
        };
        let mesh = &mut pack.mesh;
        mesh.positions = vec![
            vec3(-0.03, 1.58, 0.019),
            vec3(0.03, 1.58, 0.019),
            vec3(0.03, 1.61, 0.019),
            vec3(-0.03, 1.61, 0.019),
        ];
        mesh.quads = vec![[0, 1, 2, 3], [0, 1, 2, 3]];
        mesh.face_materials = vec![0, 0];
        mesh.uv_pool = vec![
            vec2(0., 0.),
            vec2(0.5, 0.),
            vec2(0.5, 1.),
            vec2(0., 1.),
            vec2(1., 0.),
            vec2(1., 1.),
        ];
        mesh.face_uvs = vec![[0, 1, 2, 3], [4, 1, 2, 5]];
        let mut spec = CharacterSpec::default();
        spec.phenotype.age = age;
        Layer::new(&pack, 0, frame, &spec, (240, 60))
    }

    fn paint(layer: &Layer, channel: Channel, colour: [u8; 4]) -> Vec<u8> {
        let (width, height) = layer.size();
        let mut img = RgbaImage {
            width,
            height,
            is_srgb: matches!(channel, Channel::Colour),
            data: colour.repeat((width * height) as usize),
        };
        layer.apply(&mut img, channel);
        img.data
    }

    #[test]
    fn a_beard_wraps_behind_the_cheek_and_only_when_requested() {
        let mut pack = ashlar_people::build_synthetic_pack();
        let frame = FaceFrame {
            eyes: [0., 1.56, 0.],
            span: 0.06,
            nose: 0.036,
            mouth: 0.069,
            chin: 0.115,
        };
        let mesh = &mut pack.mesh;
        // This entire patch is behind the eye plane.
        mesh.positions = vec![
            vec3(0.052, 1.49, -0.018),
            vec3(0.058, 1.49, -0.032),
            vec3(0.058, 1.50, -0.032),
            vec3(0.052, 1.50, -0.018),
        ];
        mesh.quads = vec![[0, 1, 2, 3]];
        mesh.face_materials = vec![0];
        mesh.uv_pool = vec![Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y];
        mesh.face_uvs = vec![[0, 1, 2, 3]];
        let mut spec = CharacterSpec::default();
        let bake = |s: &CharacterSpec| Layer::new(&pack, 0, frame, s, (32, 32));
        assert_eq!(bake(&spec).marks.len(), 0);
        spec.appearance.beard = ashlar_people::BeardStyle::ShortBeard;
        let trimmed = bake(&spec);
        assert_eq!(trimmed.marks.len(), 32 * 32);
        let colour = |layer: &Layer| paint(layer, Channel::Colour, [180, 155, 140, 73]);
        let first = colour(&trimmed);
        assert_eq!(first, colour(&bake(&spec)));
        assert!(first.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 73));
        spec.seed += 1;
        assert_ne!(first, colour(&bake(&spec)));
        spec.seed -= 1;
        spec.appearance.hair_color = [0.8; 3];
        assert_ne!(first, colour(&bake(&spec)));
    }

    #[test]
    fn facial_coverage_reaches_both_uv_islands_once() {
        let layer = face(75.);
        assert_eq!(layer.marks.len(), 240 * 60);
        let colour = paint(&layer, Channel::Colour, [212, 155, 122, 73]);
        for row in colour.as_chunks::<960>().0 {
            for (left, right) in row
                .as_chunks::<4>()
                .0
                .iter()
                .zip(row.as_chunks::<4>().0.iter().rev())
            {
                assert!(left.iter().zip(right).all(|(a, b)| a.abs_diff(*b) <= 1));
                assert_eq!(left[3], 73);
            }
        }
    }

    #[test]
    fn age_relief_preserves_alpha_metal_and_occlusion() {
        let young = face(25.);
        let older = face(75.);
        let flat = [128, 128, 255, 128];
        assert_eq!(paint(&young, Channel::Normal, flat), flat.repeat(240 * 60));
        let relief = paint(&older, Channel::Normal, flat);
        assert!(
            relief
                .as_chunks::<4>()
                .0
                .iter()
                .any(|normal| normal[1].abs_diff(128) > 4)
        );
        assert!(
            relief
                .as_chunks::<4>()
                .0
                .iter()
                .all(|normal| normal[3] == 128)
        );
        let data = paint(&older, Channel::Roughness, [225, 126, 0, 33]);
        assert!(
            data.as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[0] == 225 && pixel[1] >= 126 && pixel[2] == 0 && pixel[3] == 33)
        );
        assert!(data.as_chunks::<4>().0.iter().any(|pixel| pixel[1] > 135));
        let tint = [180, 141, 133, 255];
        assert_ne!(
            paint(&young, Channel::Colour, tint),
            paint(&older, Channel::Colour, tint)
        );
        assert_eq!(
            paint(&face(75.), Channel::Colour, tint),
            paint(&older, Channel::Colour, tint)
        );
    }

    #[test]
    fn no_face_detail_below_the_chin_or_on_the_back_of_the_head() {
        let skin = Skin::of(&CharacterSpec::default());
        assert!(skin.sample(vec3(0., -115., 15.)).is_none());
        assert!(skin.sample(vec3(0., 10., -55.)).is_none());
    }

    #[test]
    fn atlas_cuts_only_when_all_corners_fit_and_keeps_each_row() {
        for (shift, tile) in [(0., Tile::Left), (0.5, Tile::Right)] {
            let mut uvs = [vec2(shift + 0.125, 0.), vec2(shift + 0.375, 1.)];
            assert_eq!(Tile::fit(&mut uvs, 1024), Some(tile));
            assert_eq!(uvs, [vec2(0.25, 0.), vec2(0.75, 1.)]);
            let mut image = RgbaImage {
                width: 4,
                height: 2,
                data: (0..32).collect(),
                is_srgb: true,
            };
            tile.crop(&mut image);
            assert_eq!(image.width, 2);
            let start = if tile == Tile::Right { 8 } else { 0 };
            assert_eq!(
                image.data,
                (start..start + 8)
                    .chain(start + 16..start + 24)
                    .collect::<Vec<u8>>()
            );
        }
        for end in [0.5, 0.4999, 0.9, 1.2] {
            let input = [vec2(0.1, 0.), vec2(end, 1.)];
            let mut uvs = input;
            assert_eq!(Tile::fit(&mut uvs, 1024), None);
            assert_eq!(uvs, input);
        }
    }
}
