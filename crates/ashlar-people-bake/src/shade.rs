//! The shade a head of hair made elsewhere lays on the skin it grows from.
//!
//! The library's own hair stands over a shell on the scalp, drawn in the hair's shade.
//! Hair made elsewhere comes as its cards alone. Where they part, and where they thin out
//! at a temple, the skin shows between them as bright as a forehead, and a parting reads
//! as a white line. Skin that hair lies close over is in the hair's shade, the deeper the
//! more hair lies over it. The cook says so in the skin's vertex colours, which its
//! material's colour is multiplied by.

use std::collections::HashMap;

use ashlar_people::BakedMesh;
use glam::Vec3;

/// How far from skin hair still shades it, metres.
const REACH: f32 = 0.012;
/// How much of its colour skin keeps where hair covers all of it. Little: a scalp in the
/// sun is many times brighter than the hair over it, and a parting is a line of it.
const LEFT: f32 = 0.12;
/// How much hair covers skin whole, in discs as wide as the reach, each part of the hair
/// weighed by how near it is. One sheet of hair lying 5 mm over the skin comes to a
/// third of a disc. A scalp has sheet over sheet and comes to three discs and more, the
/// skin along a hairline to a half and less, so a face is shaded lightly at its edge and
/// a scalp deeply.
const WHOLE: f32 = 3.0;
/// How far apart the points are that a card is taken at, metres.
const GRAIN: f32 = 0.003;
/// How far under the skin a point of hair may lie and still be over it, metres: the root
/// of a card is sunk into the scalp.
const SUNK: f32 = 0.004;

/// A head of hair made elsewhere, as what it shades.
///
/// Hair shades skin from the crown down to the jaw, where it grows and where it lies on
/// the head it grows from. Below that it hangs over shoulders that move under it, and a
/// shade cooked into them would stay behind when the hair swung away.
#[derive(Default)]
pub struct Hair {
    triangles: Vec<[Vec3; 3]>,
}

impl Hair {
    /// Takes the `triangles` of `mesh`, each the place of a triangle in its indices, as
    /// cards of the hair.
    pub fn add(&mut self, mesh: &BakedMesh, triangles: impl Iterator<Item = usize>) {
        for triangle in triangles {
            let corners = mesh
                .indices
                .get(triangle * 3..triangle * 3 + 3)
                .and_then(|corners| {
                    Some([
                        *mesh.positions.get(corners[0] as usize)?,
                        *mesh.positions.get(corners[1] as usize)?,
                        *mesh.positions.get(corners[2] as usize)?,
                    ])
                });
            if let Some(corners) = corners {
                self.triangles.push(corners);
            }
        }
    }

    /// Takes all of `mesh` as cards of the hair.
    pub fn add_all(&mut self, mesh: &BakedMesh) {
        self.add(mesh, 0..mesh.indices.len() / 3);
    }

    /// What the hair shades, `None` for no hair.
    pub fn shading(&self) -> Option<Shading> {
        let corners = || self.triangles.iter().flatten().copied();
        let top = corners().map(|at| at.y).reduce(f32::max)?;
        let middle = crate::mass::middle_of_the_head(&corners().collect::<Vec<_>>())?;
        // The jaw is as far under the middle of the head as the crown is over it.
        let jaw = middle.y - (top - middle.y);
        let mut cells: HashMap<[i32; 3], Vec<(Vec3, f32)>> = HashMap::new();
        for [a, b, c] in &self.triangles {
            if a.y.max(b.y).max(c.y) < jaw - REACH {
                continue;
            }
            let area = (*b - *a).cross(*c - *a).length() * 0.5;
            let longest = (*b - *a)
                .length()
                .max((*c - *b).length())
                .max((*a - *c).length());
            if area <= 0.0 {
                continue;
            }
            let (rows, each) = rows(longest, area);
            let mut put = |u: f32, v: f32| {
                let at = *a + (*b - *a) * u + (*c - *a) * v;
                cells.entry(cell(at)).or_default().push((at, each));
            };
            // A triangle cut into `rows` squared like it: those that stand as it does,
            // and those between them that stand on their points.
            for row in 0..rows {
                for column in 0..rows - row {
                    let (u, v) = (f32::from(row), f32::from(column));
                    let rows = f32::from(rows);
                    put((u + 1.0 / 3.0) / rows, (v + 1.0 / 3.0) / rows);
                    if row + column + 1 < rows as u16 {
                        put((u + 2.0 / 3.0) / rows, (v + 2.0 / 3.0) / rows);
                    }
                }
            }
        }
        Some(Shading { cells, jaw })
    }
}

/// How many rows a triangle `longest` along its longest side is cut into, and the area
/// each piece of it stands for.
fn rows(longest: f32, area: f32) -> (u16, f32) {
    // A card is seldom over a few centimetres between two of its corners; the cap keeps
    // one that is from being taken at a million points.
    let rows = (longest / GRAIN).ceil().clamp(1.0, 200.0);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 1..=200 above"
    )]
    let count = rows as u16;
    (count, area / (rows * rows))
}

/// The cell of the grid `at` lies in. Cells are [`REACH`] across, so what is in reach of
/// a point is in its cell or one beside it.
fn cell(at: Vec3) -> [i32; 3] {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a character is metres across, and a cell 12 mm"
    )]
    let of = |v: f32| (v / REACH).floor() as i32;
    [of(at.x), of(at.y), of(at.z)]
}

/// What a head of hair shades: its cards as points, each with the area it stands for, in
/// a grid, and the height of the jaw, under which it shades nothing.
pub struct Shading {
    cells: HashMap<[i32; 3], Vec<(Vec3, f32)>>,
    jaw: f32,
}

impl Shading {
    /// How much of the sky close over skin at `at`, facing `out`, the hair fills: 0 for
    /// none of it, 1 for all.
    fn cover(&self, at: Vec3, out: Vec3) -> f32 {
        if at.y < self.jaw {
            return 0.0;
        }
        let [x, y, z] = cell(at);
        let mut covered = 0.0;
        for cell in (-1..=1)
            .flat_map(|i| (-1..=1).flat_map(move |j| (-1..=1).map(move |k| [x + i, y + j, z + k])))
        {
            for (hair, area) in self.cells.get(&cell).into_iter().flatten() {
                let to = *hair - at;
                let near = 1.0 - to.length_squared() / (REACH * REACH);
                if near > 0.0 && to.dot(out) > -SUNK {
                    covered += area * near;
                }
            }
        }
        (covered / (std::f32::consts::PI * REACH * REACH * WHOLE)).min(1.0)
    }

    /// The colours of `mesh` with the hair's shade on them, `None` where the hair shades
    /// none of it. A mesh with no colours of its own is white where it is not shaded.
    pub fn shade(&self, mesh: &BakedMesh) -> Option<Vec<[f32; 4]>> {
        let mut colours: Vec<[f32; 4]> = if mesh.colors.len() == mesh.positions.len() {
            mesh.colors.clone()
        } else {
            vec![[1.0; 4]; mesh.positions.len()]
        };
        let mut shaded = false;
        for ((at, out), colour) in mesh.positions.iter().zip(&mesh.normals).zip(&mut colours) {
            let cover = self.cover(*at, *out);
            if cover > 0.0 {
                shaded = true;
                let keeps = 1.0 - (1.0 - LEFT) * cover;
                for channel in &mut colour[..3] {
                    *channel *= keeps;
                }
            }
        }
        shaded.then_some(colours)
    }
}

#[cfg(test)]
mod tests {
    use ashlar_people::MaterialBinding;
    use glam::{Vec2, Vec4};

    use super::*;

    /// A sheet `wide` by `deep` about `middle`, level, facing up, of squares `grain`
    /// across.
    fn sheet(middle: Vec3, wide: f32, deep: f32, grain: f32) -> BakedMesh {
        let mut mesh = BakedMesh {
            name: "sheet".to_owned(),
            positions: Vec::new(),
            normals: Vec::new(),
            tangents: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
            joint_indices: Vec::new(),
            joint_weights: Vec::new(),
            morph_targets: Vec::new(),
            material: MaterialBinding::new("sheet", ashlar_people::PbrFallback::default()),
            colors: Vec::new(),
        };
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a few dozen squares"
        )]
        let (across, along) = (
            (wide / grain).ceil().max(1.0) as u32,
            (deep / grain).ceil().max(1.0) as u32,
        );
        for row in 0..=along {
            for column in 0..=across {
                #[expect(clippy::cast_precision_loss, reason = "a few dozen squares")]
                let (u, v) = (column as f32 / across as f32, row as f32 / along as f32);
                mesh.positions
                    .push(middle + Vec3::new((u - 0.5) * wide, 0.0, (v - 0.5) * deep));
                mesh.normals.push(Vec3::Y);
                mesh.tangents.push(Vec4::new(1.0, 0.0, 0.0, 1.0));
                mesh.uvs.push(Vec2::new(u, v));
            }
        }
        for row in 0..along {
            for column in 0..across {
                let at = row * (across + 1) + column;
                let below = at + across + 1;
                mesh.indices
                    .extend([at, below, at + 1, at + 1, below, below + 1]);
            }
        }
        mesh
    }

    /// The crown of a head of hair, twelve sheets 0.2 m square, half a millimetre apart
    /// from 1.7 m up, so the jaw is taken to be at 1.5 m, with `more` of it besides.
    fn hair(more: &[BakedMesh]) -> Shading {
        let mut hair = Hair::default();
        for layer in 0..12_u8 {
            let height = 1.7 + f32::from(layer) * 0.0005;
            hair.add_all(&sheet(Vec3::new(0.0, height, 0.0), 0.2, 0.2, 0.05));
        }
        for mesh in more {
            hair.add_all(mesh);
        }
        hair.shading().expect("hair")
    }

    fn kept(colours: &[[f32; 4]], mesh: &BakedMesh, near: Vec3) -> f32 {
        let nearest = mesh
            .positions
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.distance(near).total_cmp(&b.distance(near)))
            .expect("a vertex")
            .0;
        colours[nearest][0]
    }

    #[test]
    fn skin_close_under_hair_is_in_its_shade_and_skin_clear_of_it_is_not() {
        // Skin half a millimetre under the crown, and reaching 0.1 m out from under it.
        let skin = sheet(Vec3::new(0.1, 1.6995, 0.0), 0.4, 0.1, 0.004);
        let colours = hair(&[]).shade(&skin).expect("skin under the hair");
        assert_eq!(colours.len(), skin.positions.len());
        let under = kept(&colours, &skin, Vec3::new(0.0, 1.6995, 0.0));
        assert!((under - LEFT).abs() < 0.02, "under all of it: {under}");
        // Along its edge the shade thins out over the reach.
        let at_the_edge = kept(&colours, &skin, Vec3::new(0.1, 1.6995, 0.0));
        assert!(
            at_the_edge > LEFT + 0.05 && at_the_edge < 0.6,
            "half under: {at_the_edge}"
        );
        let past_it = kept(&colours, &skin, Vec3::new(0.108, 1.6995, 0.0));
        assert!(
            past_it > at_the_edge + 0.2 && past_it < 1.0,
            "8 mm out from under it: {past_it}"
        );
        let clear = kept(&colours, &skin, Vec3::new(0.2, 1.6995, 0.0));
        assert!((clear - 1.0).abs() < 1e-6, "clear of it: {clear}");
        // The shade is a colour: what the skin is seen through is left as it was.
        assert!(colours.iter().all(|colour| (colour[3] - 1.0).abs() < 1e-6));
        assert!(colours.iter().all(|colour| colour[0] >= LEFT - 1e-4));
    }

    #[test]
    fn a_strand_shades_less_than_a_head_of_hair_does() {
        // A strand 3 mm wide lying 5 mm over skin clear of the crown.
        let strand = sheet(Vec3::new(0.3, 1.7, 0.0), 0.003, 0.1, 0.003);
        let skin = sheet(Vec3::new(0.3, 1.695, 0.0), 0.1, 0.05, 0.004);
        let colours = hair(&[strand]).shade(&skin).expect("skin under the strand");
        let under = kept(&colours, &skin, Vec3::new(0.3, 1.695, 0.0));
        assert!(under > 0.9 && under < 0.995, "under a strand: {under}");
    }

    #[test]
    fn hair_under_the_skin_and_hair_below_the_jaw_shade_nothing() {
        // Skin over the crown, facing away from it: the hair is inside the head.
        let over = sheet(Vec3::new(0.0, 1.71, 0.0), 0.1, 0.1, 0.004);
        assert_eq!(hair(&[]).shade(&over), None);
        // A lock that hangs to the shoulder, and the shoulder 5 mm under its end.
        let lock = sheet(Vec3::new(0.0, 1.4, 0.0), 0.05, 0.05, 0.01);
        let shoulder = sheet(Vec3::new(0.0, 1.395, 0.0), 0.1, 0.1, 0.004);
        assert_eq!(hair(&[lock]).shade(&shoulder), None);
        assert!(Hair::default().shading().is_none());
    }

    #[test]
    fn the_skins_own_colours_are_kept_under_the_shade() {
        let mut skin = sheet(Vec3::new(0.0, 1.6995, 0.0), 0.05, 0.05, 0.004);
        skin.colors = vec![[0.5, 1.0, 0.25, 0.5]; skin.positions.len()];
        let colours = hair(&[]).shade(&skin).expect("skin under the hair");
        let [red, green, blue, through] = colours[0];
        assert!((red - 0.5 * LEFT).abs() < 0.01 && (green - LEFT).abs() < 0.02);
        assert!((blue - 0.25 * LEFT).abs() < 0.01);
        assert!((through - 0.5).abs() < 1e-6);
    }
}
