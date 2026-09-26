//! How an impostor's frames are laid out, shared by the baker and the renderer.
//!
//! An impostor is a square grid of pictures of one prop, each taken from a
//! different direction (ADR 0007). `ashlar-impostor` takes the pictures and
//! `ashlar-bevy` draws them, and neither links the other: a game draws baked
//! atlases with no rasteriser in its tree. What the two must agree on is this
//! module, which is why it sits in the crate both of them already depend on.
//!
//! # From a direction to a frame
//!
//! A direction is the unit vector from the prop's bounding-sphere centre
//! towards the camera, in the prop's own frame, Y up. It becomes a point of
//! the unit square in two steps.
//!
//! **Hemispherical** (the default for a prop standing on the ground): the
//! direction is clamped to the upper hemisphere, divided by its L1 norm so it
//! lies on the octahedron `|x| + |y| + |z| = 1`, and its `(x, z)` is then the
//! diamond `|x| + |z| <= 1`. Rotating that diamond by forty-five degrees fills
//! the square:
//!
//! ```text
//! p = (x, z) / (|x| + |y| + |z|)
//! g = (p.x + p.z, p.x - p.z)            in [-1, 1]^2
//! grid = (g + 1) / 2                    in [0, 1]^2
//! ```
//!
//! and back: `p = ((g.x + g.y) / 2, (g.x - g.y) / 2)`, `y = 1 - |p.x| - |p.z|`,
//! normalised. The zenith is the middle of the square and the horizon its
//! whole border, so the frames crowd towards the horizon, which is where a
//! camera walking past a tree sees it from.
//!
//! **Full octahedral** (for a prop seen from below, a floating rock): the
//! same division, with the lower half folded over the diamond's edges, `p =
//! ((1 - |p.z|) sign p.x, (1 - |p.x|) sign p.z)` where `y < 0`, and `grid =
//! (p + 1) / 2` with no rotation. Sign of zero is one.
//!
//! A frame is the **centre** of its cell: frame `(column, row)` of `frames`
//! looks from the direction at `grid = ((column + 0.5) / frames, (row + 0.5) /
//! frames)`. No frame lies on the horizon exactly, and no two frames of a full
//! octahedral grid are the same direction seen twice across a fold.
//!
//! # Between frames
//!
//! A direction between frames is drawn from three of them. Its grid point in
//! frame units, `grid * frames - 0.5`, is clamped into the square of frame
//! centres, falls in one cell of that lattice, and the cell's diagonal from
//! lower left to upper right picks one of its two triangles. The three corners
//! are the frames and the barycentric coordinates their weights:
//! [`ImpostorLayout::blend`] is the reference, and the shader in
//! `ashlar-bevy` is the same arithmetic in WGSL.
//!
//! # A frame's picture
//!
//! Each frame is an orthographic view of the bounding sphere, `2 * radius`
//! across, with the basis [`frame_basis`] gives: `right` across the picture,
//! `up` up it, the direction itself out of it towards the camera. Image rows
//! run down, so a point `q` relative to the centre lands at
//! `(dot(q, right) / (2 * radius) + 0.5, 0.5 - dot(q, up) / (2 * radius))`
//! in the frame's own `0..1` square.

use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::{ValidationError, require};

/// How close to straight up or down a frame's direction may be before its
/// basis stops being built on world up.
///
/// A frame looking straight down has no "up" in the world to line its
/// picture's rows with, so past this its up is built on `-Z` instead. The
/// shader compares against the same number, so the baker and the renderer
/// agree on every frame's orientation.
pub const POLE: f64 = 0.999;

/// The fewest frames along a side of a grid: a view between frames is blended
/// from the three frames of the grid cell it falls in, and a grid of one frame
/// has no cell. [`ImpostorLayout::check`] holds a layout to it, and
/// `ashlar-impostor` re-exports it as the least a bake takes.
pub const MIN_FRAMES: u32 = 2;

/// Where an impostor's frames are and what they cover.
///
/// Plain data, written by `ashlar-impostor` beside the two maps it bakes and
/// read by `ashlar-bevy`'s `ImpostorMaterial`. `radius` and `centre` are
/// single precision because a shader is what reads them.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImpostorLayout {
    /// Frames across and down the atlas.
    pub frames: u32,
    /// Texels across and down one frame, at level 0.
    pub frame_px: u32,
    /// The prop's bounding-sphere radius, in the prop's own metres.
    pub radius: f32,
    /// The bounding sphere's centre, in the prop's own frame.
    pub centre: [f32; 3],
    /// Frames cover the upper hemisphere only when true; the whole sphere
    /// otherwise. See the module documentation for both mappings.
    pub hemispherical: bool,
}

impl ImpostorLayout {
    /// What a renderer needs of a layout, reported by path under `path`: at
    /// least two frames across, since a view between frames is blended inside
    /// a cell of the grid; a frame of at least one texel; a finite, positive
    /// radius; a finite centre.
    ///
    /// # Errors
    ///
    /// The first of those that does not hold.
    pub fn check(&self, path: &str) -> Result<(), ValidationError> {
        require(
            self.frames >= MIN_FRAMES,
            &format!("{path}.frames"),
            "an impostor blends between at least two frames across",
        )?;
        require(
            self.frame_px > 0,
            &format!("{path}.frame_px"),
            "a frame of no texels",
        )?;
        require(
            self.radius.is_finite() && self.radius > 0.0,
            &format!("{path}.radius"),
            "must be a positive number of metres",
        )?;
        require(
            self.centre.iter().all(|v| v.is_finite()),
            &format!("{path}.centre"),
            "a non-finite centre",
        )
    }

    /// Texels across and down the whole atlas at level 0.
    pub const fn size(&self) -> u32 {
        self.frames * self.frame_px
    }

    /// The unit direction frame `(column, row)` was taken from, pointing from
    /// the centre towards its camera.
    pub fn frame_direction(&self, column: u32, row: u32) -> DVec3 {
        let frames = f64::from(self.frames.max(1));
        let grid = [
            (f64::from(column) + 0.5) / frames,
            (f64::from(row) + 0.5) / frames,
        ];
        self.direction_of(grid)
    }

    /// Where on the unit square a direction falls, under this layout's
    /// mapping. A hemispherical layout clamps a direction below the horizon
    /// onto it.
    pub fn grid_of(&self, direction: DVec3) -> [f64; 2] {
        let g = if self.hemispherical {
            hemi_octahedral(direction)
        } else {
            octahedral(direction)
        };
        [f64::midpoint(g[0], 1.0), f64::midpoint(g[1], 1.0)]
    }

    /// The direction a point of the unit square stands for; the inverse of
    /// [`Self::grid_of`] on the hemisphere or sphere the layout covers.
    pub fn direction_of(&self, grid: [f64; 2]) -> DVec3 {
        let g = [grid[0] * 2.0 - 1.0, grid[1] * 2.0 - 1.0];
        if self.hemispherical {
            from_hemi_octahedral(g)
        } else {
            from_octahedral(g)
        }
    }

    /// The three frames a view from `direction` is drawn from, each with its
    /// weight. The weights are non-negative and sum to one.
    ///
    /// The reference for the shader's own selection: the grid point in frame
    /// units is clamped into the lattice of frame centres, and the triangle of
    /// its cell on the near side of the diagonal is the answer.
    ///
    /// # Panics
    ///
    /// On a layout of fewer than [`MIN_FRAMES`] across, which has no cell.
    pub fn blend(&self, direction: DVec3) -> [([u32; 2], f64); 3] {
        assert!(
            self.frames >= MIN_FRAMES,
            "an impostor blends between at least two frames across"
        );
        let frames = f64::from(self.frames);
        let last = frames - 1.0;
        let grid = self.grid_of(direction);
        let at = |axis: usize| (grid[axis] * frames - 0.5).clamp(0.0, last);
        let continuous = [at(0), at(1)];
        let base = [
            continuous[0].floor().min(last - 1.0),
            continuous[1].floor().min(last - 1.0),
        ];
        let fx = continuous[0] - base[0];
        let fy = continuous[1] - base[1];
        // A frame index is a small non-negative whole number here, so the
        // cast is exact.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "base is a floored, clamped frame index in 0..frames"
        )]
        let cell = [base[0] as u32, base[1] as u32];
        let right = [cell[0] + 1, cell[1]];
        let down = [cell[0], cell[1] + 1];
        if fx + fy < 1.0 {
            [(cell, 1.0 - fx - fy), (right, fx), (down, fy)]
        } else {
            let corner = [cell[0] + 1, cell[1] + 1];
            [(corner, fx + fy - 1.0), (right, 1.0 - fy), (down, 1.0 - fx)]
        }
    }
}

/// The right and up axes of the picture taken from `direction`.
///
/// Built on world up, and on `-Z` within [`POLE`] of straight up or down,
/// where world up is nearly the direction itself. The three vectors are an
/// orthonormal right-handed frame: `right x up = direction`.
pub fn frame_basis(direction: DVec3) -> [DVec3; 2] {
    let reference = if direction.y.abs() > POLE {
        DVec3::NEG_Z
    } else {
        DVec3::Y
    };
    let right = reference.cross(direction).normalize();
    let up = direction.cross(right);
    [right, up]
}

/// A direction on the upper hemisphere as a point of `[-1, 1]^2`, by the
/// rotated hemi-octahedral mapping the module documentation writes out.
///
/// A direction below the horizon is clamped onto it first, and a zero vector
/// is read as straight up.
pub fn hemi_octahedral(direction: DVec3) -> [f64; 2] {
    let clamped = DVec3::new(direction.x, direction.y.max(0.0), direction.z);
    let norm = clamped.x.abs() + clamped.y.abs() + clamped.z.abs();
    if norm <= 0.0 {
        return [0.0, 0.0];
    }
    let px = clamped.x / norm;
    let pz = clamped.z / norm;
    [px + pz, px - pz]
}

/// The inverse of [`hemi_octahedral`]: a unit direction with `y >= 0`.
pub fn from_hemi_octahedral(g: [f64; 2]) -> DVec3 {
    let px = f64::midpoint(g[0], g[1]);
    let pz = (g[0] - g[1]) * 0.5;
    let y = (1.0 - px.abs() - pz.abs()).max(0.0);
    DVec3::new(px, y, pz).normalize()
}

/// A direction anywhere on the sphere as a point of `[-1, 1]^2`, by the
/// octahedral mapping with the lower half folded over the diamond's edges.
///
/// A zero vector is read as straight up.
pub fn octahedral(direction: DVec3) -> [f64; 2] {
    let norm = direction.x.abs() + direction.y.abs() + direction.z.abs();
    if norm <= 0.0 {
        return [0.0, 0.0];
    }
    let px = direction.x / norm;
    let pz = direction.z / norm;
    if direction.y >= 0.0 {
        [px, pz]
    } else {
        [(1.0 - pz.abs()) * sign(px), (1.0 - px.abs()) * sign(pz)]
    }
}

/// The inverse of [`octahedral`]: a unit direction.
pub fn from_octahedral(g: [f64; 2]) -> DVec3 {
    let y = 1.0 - g[0].abs() - g[1].abs();
    let (x, z) = if y >= 0.0 {
        (g[0], g[1])
    } else {
        (
            (1.0 - g[1].abs()) * sign(g[0]),
            (1.0 - g[0].abs()) * sign(g[1]),
        )
    };
    DVec3::new(x, y, z).normalize()
}

/// Sign with zero counted as positive, which is what the fold needs: a point
/// on an axis must land on one side of it, and the same side every time.
fn sign(value: f64) -> f64 {
    if value < 0.0 { -1.0 } else { 1.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(frames: u32, hemispherical: bool) -> ImpostorLayout {
        ImpostorLayout {
            frames,
            frame_px: 64,
            radius: 1.0,
            centre: [0.0; 3],
            hemispherical,
        }
    }

    /// Directions spread over the sphere, deterministically.
    fn directions() -> Vec<DVec3> {
        let mut out = Vec::new();
        for i in 0..24 {
            for j in 0..12 {
                let azimuth = f64::from(i) * std::f64::consts::TAU / 24.0;
                let elevation = (f64::from(j) + 0.5) / 12.0 * std::f64::consts::PI
                    - std::f64::consts::FRAC_PI_2;
                out.push(DVec3::new(
                    elevation.cos() * azimuth.cos(),
                    elevation.sin(),
                    elevation.cos() * azimuth.sin(),
                ));
            }
        }
        out
    }

    #[test]
    fn a_hemispherical_direction_round_trips_through_the_grid() {
        let layout = layout(12, true);
        for direction in directions().into_iter().filter(|d| d.y >= 0.0) {
            let grid = layout.grid_of(direction);
            assert!(grid.iter().all(|g| (0.0..=1.0).contains(g)), "{grid:?}");
            let back = layout.direction_of(grid);
            assert!(back.abs_diff_eq(direction, 1e-12), "{direction} -> {back}");
        }
    }

    #[test]
    fn a_direction_below_the_horizon_lands_on_the_border() {
        let layout = layout(12, true);
        let grid = layout.grid_of(DVec3::new(0.6, -0.8, 0.0));
        let g = [grid[0] * 2.0 - 1.0, grid[1] * 2.0 - 1.0];
        assert!((g[0].abs().max(g[1].abs()) - 1.0).abs() < 1e-12, "{g:?}");
        assert!(layout.direction_of(grid).abs_diff_eq(DVec3::X, 1e-12));
    }

    #[test]
    fn an_octahedral_direction_round_trips_over_the_whole_sphere() {
        let layout = layout(12, false);
        for direction in directions() {
            let back = layout.direction_of(layout.grid_of(direction));
            assert!(back.abs_diff_eq(direction, 1e-12), "{direction} -> {back}");
        }
    }

    #[test]
    fn the_zenith_is_the_middle_and_the_horizon_the_border() {
        let layout = layout(12, true);
        let middle = layout.grid_of(DVec3::Y);
        assert!((middle[0] - 0.5).abs() < 1e-15 && (middle[1] - 0.5).abs() < 1e-15);
        for direction in [DVec3::X, DVec3::Z, DVec3::NEG_X, DVec3::NEG_Z] {
            let grid = layout.grid_of(direction);
            assert!(
                grid.iter()
                    .any(|g| g.abs() < 1e-15 || (g - 1.0).abs() < 1e-15),
                "{direction} -> {grid:?}"
            );
        }
    }

    #[test]
    fn a_frame_seen_from_its_own_direction_is_that_frame_alone() {
        for hemispherical in [true, false] {
            let layout = layout(8, hemispherical);
            for row in 0..8 {
                for column in 0..8 {
                    let weights = layout.blend(layout.frame_direction(column, row));
                    let own = weights
                        .iter()
                        .find(|(frame, _)| *frame == [column, row])
                        .map_or(0.0, |(_, weight)| *weight);
                    assert!((own - 1.0).abs() < 1e-9, "{column},{row}: {weights:?}");
                }
            }
        }
    }

    #[test]
    fn blend_weights_are_a_partition_of_one_over_neighbouring_frames() {
        let layout = layout(12, true);
        for direction in directions() {
            let weights = layout.blend(direction);
            let sum: f64 = weights.iter().map(|(_, w)| w).sum();
            assert!((sum - 1.0).abs() < 1e-12, "{weights:?}");
            for (frame, weight) in weights {
                assert!(weight >= -1e-12, "{weights:?}");
                assert!(frame[0] < 12 && frame[1] < 12, "{frame:?}");
            }
        }
    }

    #[test]
    fn a_frame_basis_is_orthonormal_and_right_handed() {
        let layout = layout(9, false);
        for row in 0..9 {
            for column in 0..9 {
                let direction = layout.frame_direction(column, row);
                let [right, up] = frame_basis(direction);
                assert!((right.length() - 1.0).abs() < 1e-12);
                assert!((up.length() - 1.0).abs() < 1e-12);
                assert!(right.dot(up).abs() < 1e-12);
                assert!(right.cross(up).abs_diff_eq(direction, 1e-12));
            }
        }
        // Looking along -Z from +Z, right is +X and up is +Y, as a camera's.
        let [right, up] = frame_basis(DVec3::Z);
        assert!(right.abs_diff_eq(DVec3::X, 1e-12) && up.abs_diff_eq(DVec3::Y, 1e-12));
    }

    #[test]
    fn a_layout_reads_back_the_ron_it_writes() {
        let layout = ImpostorLayout {
            frames: 12,
            frame_px: 256,
            radius: 3.5,
            centre: [0.0, 2.25, -0.5],
            hemispherical: true,
        };
        let text = ron::to_string(&layout).expect("ron");
        assert_eq!(ron::from_str::<ImpostorLayout>(&text).expect("ron"), layout);
        assert_eq!(layout.size(), 3072);
    }
}
