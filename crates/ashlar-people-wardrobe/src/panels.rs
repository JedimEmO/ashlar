use ashlar_people::{
    BakedMesh, MaterialBinding, MaterialParam, compute_mikktspace_tangents, compute_smooth_normals,
};
use glam::{Vec2, Vec3};

/// A vertex on a fitted pattern piece.
#[derive(Clone, Copy)]
pub struct PanelVertex {
    /// Position in character bind space, in metres.
    pub p: Vec3,
    /// Indices into the fitted skeleton.
    pub joints: [u16; 4],
    /// Skin weights for the four joint indices.
    pub weights: [f32; 4],
}

impl PanelVertex {
    /// Bind a point to one joint.
    pub fn rigid(p: Vec3, joint: u16) -> Self {
        Self {
            p,
            joints: [joint, 0, 0, 0],
            weights: [1., 0., 0., 0.],
        }
    }
}

/// Collects cloth panels or plate sections that share one material.
#[derive(Default)]
pub struct PanelMesh {
    pub(crate) points: Vec<PanelVertex>,
    uv: Vec<Vec2>,
    indices: Vec<u32>,
}

impl PanelMesh {
    /// Append a vertex and return its index.
    pub fn vertex(&mut self, pt: PanelVertex, uv: Vec2) -> u32 {
        let idx = self.points.len() as u32;
        self.points.push(pt);
        self.uv.push(uv);
        idx
    }

    /// Join three ordered vertex indices.
    pub fn triangle(&mut self, ids: [u32; 3]) {
        self.indices.extend(ids);
    }

    /// Join four ordered vertex indices with two triangles.
    pub fn quad(&mut self, [a, b, c, d]: [u32; 4], flip: bool) {
        self.indices.extend(if flip {
            [a, d, c, a, c, b]
        } else {
            [a, b, c, a, c, d]
        });
    }

    /// Sample a rectangular patch on the unit square. The upper row has texture V equal to one.
    pub fn grid(
        &mut self,
        cols: usize,
        rows: usize,
        flip: bool,
        mut sample: impl FnMut(f32, f32) -> PanelVertex,
    ) {
        self.patch(cols, rows, flip, |u, v| {
            (sample(u, v), Vec2::new(u, 1.0 - v))
        });
    }

    /// Sample a patch with authored UVs. Set `flip` to reverse its winding.
    pub fn patch(
        &mut self,
        cols: usize,
        rows: usize,
        flip: bool,
        mut sample: impl FnMut(f32, f32) -> (PanelVertex, Vec2),
    ) {
        if cols == 0 || rows == 0 {
            return;
        }
        let stride = cols as u32 + 1;
        for r in 0..=rows {
            for c in 0..=cols {
                let u = c as f32 / cols as f32;
                let v = r as f32 / rows as f32;
                let (pt, uv) = sample(u, v);
                let id = self.vertex(pt, uv);
                if r > 0 && c > 0 {
                    self.quad([id - stride - 1, id - stride, id, id - 1], flip);
                }
            }
        }
    }

    /// Lay the grain along the rows of a fitted panel. A constant tile size
    /// keeps the gauge of the yarn across the bodice, sleeve and lower panels.
    /// Follow the length of each row, averaging warp lengths across it so a
    /// wrinkle cannot bend just one thread out of line.
    pub(crate) fn weave(&mut self, first: usize, cols: usize, rows: usize, tile: f32) {
        let stride = cols + 1;
        let mut along = 0.;
        for row in 0..=rows {
            let begin = first + row * stride;
            let line = &self.points[begin..begin + stride];
            if row > 0 {
                along += line
                    .iter()
                    .zip(&self.points[begin - stride..begin])
                    .map(|(a, b)| a.p.distance(b.p))
                    .sum::<f32>()
                    / stride as f32;
            }
            let mut across = 0.;
            let uv = &mut self.uv[begin..begin + stride];
            for col in 0..stride {
                if col > 0 {
                    across += line[col].p.distance(line[col - 1].p);
                }
                uv[col] = Vec2::new(across, -along) / tile;
            }
            for coord in uv {
                coord.x -= 0.5 * across / tile;
            }
        }
    }

    /// Keep a printed motif the same size across the fitted chest and
    /// both sides of the centre seam. The cut concentrates columns at the
    /// shoulder, which otherwise squeezes the pattern into vertical streaks.
    pub(crate) fn print_from_seam(
        &mut self,
        first: usize,
        cols: usize,
        rows: usize,
        side: f32,
        tile: f32,
    ) {
        let stride = cols + 1;
        for row in 0..=rows {
            let offset = first + row * stride;
            let mut run = 0.;
            for col in 0..stride {
                let i = offset + col;
                if col > 0 {
                    let segment = self.points[i].p - self.points[i - 1].p;
                    run += Vec2::new(segment.x, segment.z).length();
                }
                self.uv[i].x = side * run / tile;
                self.uv[i].y = (self.points[first].p.y - self.points[i].p.y) / tile;
            }
        }
    }

    /// Bake a two-sided mesh with smooth normals and tangent space for a normal map.
    pub fn finish(self, name: String, material: MaterialBinding) -> BakedMesh {
        self.bake(name, material, false)
    }

    /// Smooth the lighting across coincident edges of separately UV-mapped fabric panels.
    pub fn finish_sewn(self, name: String, material: MaterialBinding) -> BakedMesh {
        self.bake(name, material, true)
    }

    fn bake(self, name: String, material: MaterialBinding, sewn: bool) -> BakedMesh {
        let positions: Vec<_> = self.points.iter().map(|p| p.p).collect();
        let mut normals = compute_smooth_normals(&positions, &self.indices);
        if sewn {
            let seam_key = |p: Vec3| (p * 1_000_000.).round().as_ivec3();
            let mut shared = std::collections::HashMap::new();
            for (&p, &n) in positions.iter().zip(&normals) {
                *shared.entry(seam_key(p)).or_insert(Vec3::ZERO) += n;
            }
            for (&p, n) in positions.iter().zip(&mut normals) {
                *n = shared[&seam_key(p)].normalize_or(*n);
            }
        }
        let tangents = compute_mikktspace_tangents(&positions, &normals, &self.uv, &self.indices);
        BakedMesh {
            name,
            positions,
            normals,
            tangents,
            uvs: self.uv,
            indices: self.indices,
            joint_indices: self.points.iter().map(|p| p.joints).collect(),
            joint_weights: self.points.iter().map(|p| p.weights).collect(),
            morph_targets: vec![],
            material: material.with_param("double_sided", MaterialParam::Bool(true)),
            colors: Vec::new(),
        }
    }
}
