//! Meshing a rock's signed distance field.
//!
//! The field is sampled on a lattice and cut by marching tetrahedra, which
//! gives a closed two-manifold for any field: every cube is split into the same
//! six tetrahedra about its main diagonal, so neighbouring cubes split their
//! shared face along the same diagonal. Only cubes the surface passes through
//! are visited, found by following the surface from seeds on a coarse lattice,
//! so a rock costs samples, and memory, in proportion to its area rather than
//! its volume. Each level of detail is that surface simplified by `meshopt` to
//! a triangle count and an error, then given normals from the field's gradient
//! and metre-true UVs from one of eighteen projections, chosen per region.

#![expect(
    clippy::many_single_char_names,
    reason = "lattice coordinates, triangle corners and UV axes"
)]

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{BuildHasherDefault, Hasher};

use ashlar::glam::DVec3;
use ashlar::{FaceSource, TriangleMesh};

/// A multiply-rotate hash for lattice and vertex indices: the keys are small
/// integers spread by the lattice, and a keyed hash costs more than the field
/// lookup it guards.
#[derive(Default)]
struct IndexHasher(u64);

impl Hasher for IndexHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }

    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }

    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
}

type IndexMap<K, V> = HashMap<K, V, BuildHasherDefault<IndexHasher>>;
type IndexSet<K> = HashSet<K, BuildHasherDefault<IndexHasher>>;

/// A closed surface: shared vertices and counter-clockwise triangles seen
/// from outside.
#[derive(Clone, Debug, Default)]
pub(super) struct Surface {
    pub positions: Vec<DVec3>,
    pub indices: Vec<u32>,
}

impl Surface {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
}

/// Every fourth lattice point along each axis seeds the surface walk. A solid
/// part smaller than four cells in every direction can be missed; the thinnest
/// part of a preset rock, the smallest scree slab, is about ten.
const SEED_STEP: usize = 4;

/// The lattice and the samples taken on it so far, held by lattice index so
/// only the points near the surface take memory.
struct Sampler<'a, F: Fn(DVec3) -> f64> {
    field: &'a F,
    origin: DVec3,
    cell: f64,
    dims: [usize; 3],
    values: IndexMap<usize, f64>,
}

impl<F: Fn(DVec3) -> f64> Sampler<'_, F> {
    fn index(&self, x: usize, y: usize, z: usize) -> usize {
        x + self.dims[0] * (y + self.dims[1] * z)
    }

    #[expect(clippy::cast_precision_loss, reason = "lattice indices are small")]
    fn position(&self, x: usize, y: usize, z: usize) -> DVec3 {
        self.origin + DVec3::new(x as f64, y as f64, z as f64) * self.cell
    }

    fn position_of(&self, index: usize) -> DVec3 {
        let x = index % self.dims[0];
        let y = (index / self.dims[0]) % self.dims[1];
        let z = index / (self.dims[0] * self.dims[1]);
        self.position(x, y, z)
    }

    /// The field at a lattice point. The lattice's outer layer always reads
    /// as outside, so the surface closes whatever the field does there. A
    /// value within a ten-thousandth of a cell of zero reads as that far
    /// outside: a vertex on a lattice point would be shared by every edge
    /// there, and the simplifier takes two vertices at one position for a
    /// seam and tears the surface open along it.
    fn get(&mut self, x: usize, y: usize, z: usize) -> f64 {
        let i = self.index(x, y, z);
        if let Some(&v) = self.values.get(&i) {
            return v;
        }
        let edge = x == 0
            || y == 0
            || z == 0
            || x + 1 == self.dims[0]
            || y + 1 == self.dims[1]
            || z + 1 == self.dims[2];
        let raw = (self.field)(self.position(x, y, z));
        let snap = 1e-4 * self.cell;
        let v = if edge || !raw.is_finite() {
            raw.abs().max(snap)
        } else if raw.abs() < snap {
            snap
        } else {
            raw
        };
        self.values.insert(i, v);
        v
    }
}

/// The cube corners in bit order: bit 0 is +X, bit 1 is +Y, bit 2 is +Z.
const CORNERS: [[usize; 3]; 8] = [
    [0, 0, 0],
    [1, 0, 0],
    [0, 1, 0],
    [1, 1, 0],
    [0, 0, 1],
    [1, 0, 1],
    [0, 1, 1],
    [1, 1, 1],
];

/// The six tetrahedra about the diagonal from corner 0 to corner 7.
const TETS: [[usize; 4]; 6] = [
    [0, 1, 3, 7],
    [0, 1, 5, 7],
    [0, 2, 3, 7],
    [0, 2, 6, 7],
    [0, 4, 5, 7],
    [0, 4, 6, 7],
];

/// Mesh the zero set of `field` inside `[min, max]` with lattice spacing
/// `cell`. The field is negative inside. A cell of padding is added on every
/// side, so a field that is negative at the bounds is closed there.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::too_many_lines,
    reason = "lattice sizes are small positive counts; one walk and one cut"
)]
pub(super) fn march<F: Fn(DVec3) -> f64>(field: &F, min: DVec3, max: DVec3, cell: f64) -> Surface {
    // Off a whole cell by an odd fraction, so no lattice plane lies on a
    // rock's flat floor or on any other plane a field is cut by.
    let origin = min - DVec3::new(2.31, 2.37, 2.43) * cell;
    let span = max - min + DVec3::splat(4.0 * cell);
    let dims = [
        (span.x / cell).ceil() as usize + 1,
        (span.y / cell).ceil() as usize + 1,
        (span.z / cell).ceil() as usize + 1,
    ];
    let mut s = Sampler {
        field,
        origin,
        cell,
        dims,
        values: IndexMap::default(),
    };
    let cubes = [dims[0] - 1, dims[1] - 1, dims[2] - 1];
    let cube_index = |c: [usize; 3]| c[0] + cubes[0] * (c[1] + cubes[1] * c[2]);
    let mut queued: IndexSet<usize> = IndexSet::default();
    let mut queue: VecDeque<[usize; 3]> = VecDeque::new();

    // Seeds: along every coarse lattice edge whose ends differ in sign, find
    // the fine segment where the sign changes and queue the cubes around it.
    let coarse = |n: usize| (0..n).step_by(SEED_STEP).collect::<Vec<_>>();
    let (cx, cy, cz) = (coarse(dims[0]), coarse(dims[1]), coarse(dims[2]));
    for &z in &cz {
        for &y in &cy {
            for &x in &cx {
                let here = s.get(x, y, z) < 0.0;
                for axis in 0..3 {
                    let mut end = [x, y, z];
                    end[axis] += SEED_STEP;
                    if end[axis] >= dims[axis] {
                        continue;
                    }
                    if (s.get(end[0], end[1], end[2]) < 0.0) == here {
                        continue;
                    }
                    let (mut lo, mut hi) = ([x, y, z][axis], end[axis]);
                    while hi - lo > 1 {
                        let mid = lo.midpoint(hi);
                        let mut p = [x, y, z];
                        p[axis] = mid;
                        if (s.get(p[0], p[1], p[2]) < 0.0) == here {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                    // The four cubes sharing the fine edge from `lo` to `lo + 1`.
                    let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
                    for da in [0, 1] {
                        for db in [0, 1] {
                            let mut c = [x, y, z];
                            c[axis] = lo;
                            if c[a] < da || c[b] < db {
                                continue;
                            }
                            c[a] -= da;
                            c[b] -= db;
                            if c[0] >= cubes[0] || c[1] >= cubes[1] || c[2] >= cubes[2] {
                                continue;
                            }
                            if queued.insert(cube_index(c)) {
                                queue.push_back(c);
                            }
                        }
                    }
                }
            }
        }
    }

    // Walk the surface: a cube whose face has corners of both signs shares
    // the surface with the cube across that face.
    let mut surface_cubes: Vec<[usize; 3]> = Vec::new();
    while let Some(c) = queue.pop_front() {
        let inside: [bool; 8] = CORNERS.map(|o| s.get(c[0] + o[0], c[1] + o[1], c[2] + o[2]) < 0.0);
        if inside.iter().all(|&v| v) || inside.iter().all(|&v| !v) {
            continue;
        }
        surface_cubes.push(c);
        for axis in 0..3 {
            for side in [0, 1] {
                let face: Vec<bool> = (0..8)
                    .filter(|&i| CORNERS[i][axis] == side)
                    .map(|i| inside[i])
                    .collect();
                if face.iter().all(|&v| v) || face.iter().all(|&v| !v) {
                    continue;
                }
                let mut n = c;
                if side == 0 {
                    if n[axis] == 0 {
                        continue;
                    }
                    n[axis] -= 1;
                } else {
                    n[axis] += 1;
                    if n[axis] >= cubes[axis] {
                        continue;
                    }
                }
                if queued.insert(cube_index(n)) {
                    queue.push_back(n);
                }
            }
        }
    }

    // Cut every surface cube's tetrahedra. Vertices on a lattice edge are
    // shared through the edge's two lattice points.
    let mut out = Surface::default();
    let mut edge_vertex: IndexMap<(usize, usize), u32> = IndexMap::default();
    for c in surface_cubes {
        let ids: [usize; 8] = CORNERS.map(|o| s.index(c[0] + o[0], c[1] + o[1], c[2] + o[2]));
        let vals: [f64; 8] = CORNERS.map(|o| s.get(c[0] + o[0], c[1] + o[1], c[2] + o[2]));
        for tet in TETS {
            let inside: Vec<usize> = tet.iter().copied().filter(|&k| vals[k] < 0.0).collect();
            let outside: Vec<usize> = tet.iter().copied().filter(|&k| vals[k] >= 0.0).collect();
            if inside.is_empty() || outside.is_empty() {
                continue;
            }
            let mut vertex = |a: usize, b: usize, out: &mut Surface| -> u32 {
                let (ga, gb) = (ids[a], ids[b]);
                let key = (ga.min(gb), ga.max(gb));
                if let Some(&v) = edge_vertex.get(&key) {
                    return v;
                }
                let (fa, fb) = (vals[a], vals[b]);
                let t = fa / (fa - fb);
                let p = s.position_of(ga).lerp(s.position_of(gb), t);
                let v = u32::try_from(out.positions.len()).expect("a rock fits 32-bit indices");
                out.positions.push(p);
                edge_vertex.insert(key, v);
                v
            };
            let mut tris: Vec<[u32; 3]> = Vec::with_capacity(2);
            match (inside.len(), outside.len()) {
                (1, 3) => {
                    let i = inside[0];
                    tris.push([
                        vertex(i, outside[0], &mut out),
                        vertex(i, outside[1], &mut out),
                        vertex(i, outside[2], &mut out),
                    ]);
                }
                (3, 1) => {
                    let o = outside[0];
                    tris.push([
                        vertex(inside[0], o, &mut out),
                        vertex(inside[1], o, &mut out),
                        vertex(inside[2], o, &mut out),
                    ]);
                }
                _ => {
                    let (i0, i1, o0, o1) = (inside[0], inside[1], outside[0], outside[1]);
                    let e00 = vertex(i0, o0, &mut out);
                    let e01 = vertex(i0, o1, &mut out);
                    let e11 = vertex(i1, o1, &mut out);
                    let e10 = vertex(i1, o0, &mut out);
                    tris.push([e00, e01, e11]);
                    tris.push([e00, e11, e10]);
                }
            }
            // Wind each triangle to face from the inside corners to the outside ones.
            let corner = |k: usize| s.position_of(ids[k]);
            let mean = |set: &[usize]| {
                set.iter().map(|&k| corner(k)).sum::<DVec3>() / f64::from(set.len() as u32)
            };
            let outward = mean(&outside) - mean(&inside);
            for mut t in tris {
                let [a, b, c] = t.map(|v| out.positions[v as usize]);
                if (b - a).cross(c - a).dot(outward) < 0.0 {
                    t.swap(1, 2);
                }
                out.indices.extend_from_slice(&t);
            }
        }
    }
    out
}

/// The representative of `i`'s set, halving the path to it on the way.
fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Drop every connected piece of `surface` that could not be seen standing:
/// one whose lowest point is above `ground` (a block left with nothing under
/// it once its neighbours weathered away, or cut loose by simplification),
/// one whose highest point is below `buried`, and one enclosing less than
/// `min_volume` cubic metres, which takes the inside-out specks the simplifier
/// leaves, as their volume is negative. Whole pieces go, so what is left is as
/// closed as what came in.
pub(super) fn drop_loose(surface: Surface, ground: f64, buried: f64, min_volume: f64) -> Surface {
    let n = surface.positions.len();
    let mut parent: Vec<usize> = (0..n).collect();
    for t in surface.indices.as_chunks::<3>().0 {
        for (a, b) in [(t[0], t[1]), (t[1], t[2])] {
            let (ra, rb) = (root(&mut parent, a as usize), root(&mut parent, b as usize));
            if ra != rb {
                parent[ra.max(rb)] = ra.min(rb);
            }
        }
    }
    let mut lowest = vec![f64::INFINITY; n];
    let mut highest = vec![f64::NEG_INFINITY; n];
    for (i, position) in surface.positions.iter().enumerate() {
        let r = root(&mut parent, i);
        lowest[r] = lowest[r].min(position.y);
        highest[r] = highest[r].max(position.y);
    }
    let mut volume = vec![0.0; n];
    for t in surface.indices.as_chunks::<3>().0 {
        let p = t.map(|i| surface.positions[i as usize]);
        let r = root(&mut parent, t[0] as usize);
        volume[r] += p[0].dot(p[1].cross(p[2])) / 6.0;
    }
    let indices = surface
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|t| {
            let r = root(&mut parent, t[0] as usize);
            lowest[r] <= ground && highest[r] >= buried && volume[r] >= min_volume
        })
        .flatten()
        .copied()
        .collect();
    Surface {
        positions: surface.positions,
        indices,
    }
}

/// Simplify `surface` to at most `max_triangles` triangles, moving it no
/// further than `max_error` metres where that is enough and otherwise by the
/// least error, raised in steps, that meets the count, because the count is a
/// budget.
///
/// The result is always closed. A candidate with an edge not used once each
/// way, or with two triangles wound the same way on one corner triple, is
/// thrown away, and the next is tried: the same count with the simplifier
/// keeping its triangles regular, then a few percent under the count. `keep`
/// returns what is kept of a closed candidate, or `None` to refuse it. When
/// no candidate passes, `surface` is returned as it was.
///
/// The simplifier does not check that a collapse keeps the surface a
/// manifold, and now and then it pinches two nearby walls into an edge four
/// triangles share. Each such edge is split back into two, one for each
/// sheet, with the second sheet's copy a tenth of a millimetre inside it.
pub(super) fn simplify(
    surface: &Surface,
    max_triangles: usize,
    max_error: f64,
    keep: impl Fn(Surface) -> Option<Surface>,
) -> Surface {
    let positions: Vec<[f32; 3]> = surface
        .positions
        .iter()
        .map(|p| p.as_vec3().to_array())
        .collect();
    let Ok(adapter) = meshopt::VertexDataAdapter::new(
        meshopt::typed_to_bytes(&positions),
        std::mem::size_of::<[f32; 3]>(),
        0,
    ) else {
        return surface.clone();
    };
    #[expect(clippy::cast_possible_truncation, reason = "an error in metres")]
    let first_error = max_error as f32;
    for share in [100, 96, 92, 88, 84, 80] {
        for options in [
            meshopt::SimplifyOptions::ErrorAbsolute,
            meshopt::SimplifyOptions::ErrorAbsolute | meshopt::SimplifyOptions::Regularize,
        ] {
            let target = max_triangles * share / 100 * 3;
            let mut indices = meshopt::simplify(
                &surface.indices,
                &adapter,
                target,
                first_error,
                options,
                None,
            );
            let mut error = first_error;
            while indices.len() > target && error < 1e3 {
                error *= 2.0;
                indices = meshopt::simplify(&indices, &adapter, target, error, options, None);
            }
            let Some(folded) = remove_folds(&indices) else {
                continue;
            };
            let mut out = compact(surface, &folded);
            unpinch(&mut out);
            if edge_faults(&out.indices).0 != 0 {
                continue;
            }
            if let Some(kept) = keep(out) {
                return kept;
            }
        }
    }
    surface.clone()
}

/// Split every edge four triangles share into two edges, one per sheet.
///
/// Round a pinched edge the four triangles are two sheets, each a triangle
/// running one way along the edge and one running back. A sheet's pair is the
/// two whose wings bound its solid: turning from one triangle's wing toward
/// the inside of the solid, the next wing met is its partner. The second
/// sheet then takes new copies of the edge's two vertices, moved a tenth of a
/// millimetre into its solid, and every triangle of its fans round them
/// takes the copies. A split that would open the surface, or not reduce its
/// pinches, is undone, so the surface is never left worse than it was: where
/// two pinches share a vertex the fans cannot always be told apart, and that
/// pinch stays, closed but shared by four triangles.
fn unpinch(surface: &mut Surface) {
    let mut skip: Vec<(u32, u32)> = Vec::new();
    for _ in 0..64 {
        let (open, pinches) = edge_faults(&surface.indices);
        let Some(&(u, v)) = pinches.iter().find(|e| !skip.contains(e)) else {
            return;
        };
        let mut trial = surface.clone();
        let better = split_pinch(&mut trial, u, v) && {
            let (open_after, pinches_after) = edge_faults(&trial.indices);
            open_after <= open && pinches_after.len() < pinches.len()
        };
        if better {
            *surface = trial;
        } else {
            skip.push((u, v));
        }
    }
}

/// How many edges are used unequally each way, and every edge used equally
/// but more than once each way, lowest first.
fn edge_faults(indices: &[u32]) -> (usize, Vec<(u32, u32)>) {
    let mut directed: HashMap<(u32, u32), u32> = HashMap::new();
    for t in indices.as_chunks::<3>().0 {
        for e in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *directed.entry(e).or_insert(0) += 1;
        }
    }
    let open = directed
        .iter()
        .filter(|&(&(a, b), &n)| directed.get(&(b, a)).copied().unwrap_or(0) != n)
        .count();
    let mut pinches: Vec<(u32, u32)> = directed
        .iter()
        .filter(|&(&(a, b), &n)| a < b && n > 1 && directed.get(&(b, a)) == Some(&n))
        .map(|(&e, _)| e)
        .collect();
    pinches.sort_unstable();
    (open, pinches)
}

/// Split the pinched edge `u`-`v`; false where its triangles are not two sheets.
#[expect(clippy::many_single_char_names, reason = "edge and triangle terms")]
fn split_pinch(surface: &mut Surface, u: u32, v: u32) -> bool {
    let tris: Vec<usize> = surface
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .enumerate()
        .filter(|(_, t)| t.contains(&u) && t.contains(&v))
        .map(|(i, _)| i)
        .collect();
    if tris.len() != 4 {
        return false;
    }
    let p = |i: u32| surface.positions[i as usize];
    let corner = |t: usize| -> [u32; 3] {
        let s = &surface.indices[3 * t..3 * t + 3];
        [s[0], s[1], s[2]]
    };
    let forward = |t: usize| {
        let c = corner(t);
        (0..3).any(|k| c[k] == u && c[(k + 1) % 3] == v)
    };
    let axis = (p(v) - p(u)).normalize_or_zero();
    let (b1, b2) = axis.any_orthonormal_pair();
    let wing = |t: usize| {
        let c = corner(t);
        let w = c.iter().copied().find(|&i| i != u && i != v).unwrap_or(u);
        let d = p(w) - p(u);
        (d - axis * d.dot(axis)).normalize_or_zero()
    };
    let angle = |t: usize| {
        let d = wing(t);
        d.dot(b2).atan2(d.dot(b1))
    };
    let normal = |t: usize| {
        let c = corner(t).map(p);
        (c[1] - c[0]).cross(c[2] - c[0]).normalize_or_zero()
    };
    let mut around = tris.clone();
    around.sort_by(|&a, &b| angle(a).total_cmp(&angle(b)));
    // Pair each forward triangle with the wing its solid turns toward.
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for (k, &t) in around.iter().enumerate() {
        if !forward(t) {
            continue;
        }
        let turn = axis.cross(wing(t));
        let next = if (-normal(t)).dot(turn) > 0.0 {
            around[(k + 1) % 4]
        } else {
            around[(k + 3) % 4]
        };
        if forward(next) {
            return false;
        }
        pairs.push((t, next));
    }
    if pairs.len() != 2 || pairs[0].1 == pairs[1].1 {
        return false;
    }
    let (start, end) = pairs[1];
    let inward = -(normal(start) + normal(end)).normalize_or_zero() * 1e-4;
    let moved = [p(u) + inward, p(v) + inward];
    for (old, at) in [(u, moved[0]), (v, moved[1])] {
        let fan = fan_between(
            &surface.indices,
            old,
            if old == u { v } else { u },
            start,
            end,
        );
        let copy = u32::try_from(surface.positions.len()).expect("a rock fits 32-bit indices");
        surface.positions.push(at);
        for t in fan {
            for k in 0..3 {
                if surface.indices[3 * t + k] == old {
                    surface.indices[3 * t + k] = copy;
                }
            }
        }
    }
    true
}

/// The triangles round vertex `at` from `start` to `end`, walking across the
/// edges at `at` other than the one to `other`.
fn fan_between(indices: &[u32], at: u32, other: u32, start: usize, end: usize) -> Vec<usize> {
    let corner = |t: usize| [indices[3 * t], indices[3 * t + 1], indices[3 * t + 2]];
    let mut fan = vec![start];
    let mut current = start;
    let mut came_from = other;
    for _ in 0..256 {
        if current == end {
            return fan;
        }
        let c = corner(current);
        let k = (0..3).find(|&k| c[k] == at).unwrap_or(0);
        // The two edges at `at`, leaving it and arriving at it; the walk
        // crosses the one it did not come in by.
        let (leave, arrive) = (c[(k + 1) % 3], c[(k + 2) % 3]);
        let across = if leave == came_from { arrive } else { leave };
        came_from = across;
        // The neighbour runs the shared edge the other way.
        let want = if across == leave {
            (across, at)
        } else {
            (at, across)
        };
        let Some(next) = (0..indices.len() / 3).find(|&t| {
            t != current && {
                let n = corner(t);
                (0..3).any(|j| n[j] == want.0 && n[(j + 1) % 3] == want.1)
            }
        }) else {
            return fan;
        };
        fan.push(next);
        current = next;
    }
    fan
}

/// The vertices `indices` uses, renumbered in the order it first uses them.
fn compact(surface: &Surface, indices: &[u32]) -> Surface {
    let mut remap = vec![u32::MAX; surface.positions.len()];
    let mut positions = Vec::new();
    let indices = indices
        .iter()
        .map(|&i| {
            let slot = &mut remap[i as usize];
            if *slot == u32::MAX {
                *slot = u32::try_from(positions.len()).expect("a rock fits 32-bit indices");
                positions.push(surface.positions[i as usize]);
            }
            *slot
        })
        .collect();
    Surface { positions, indices }
}

/// Cancel triangles on the same three vertices in opposite pairs. The
/// simplifier leaves such a pair where it collapses a thin part flat: a fin
/// of no volume, two faces back to back. Only opposite pairs cancel, so a
/// face that a fold lies over keeps one triangle, wound as it was. `None`
/// where two triangles on one triple are wound the same way: two sheets
/// pinched onto one face, which no removal closes.
fn remove_folds(indices: &[u32]) -> Option<Vec<u32>> {
    let sorted = |t: &[u32]| {
        let mut k = [t[0], t[1], t[2]];
        k.sort_unstable();
        k
    };
    // +1 where the corners run in the cyclic order of the sorted triple.
    let winding = |t: &[u32]| -> i32 {
        let k = sorted(t);
        let at = (0..3).find(|&i| t[i] == k[0]).unwrap_or(0);
        if t[(at + 1) % 3] == k[1] { 1 } else { -1 }
    };
    let mut net: IndexMap<[u32; 3], i32> = IndexMap::default();
    for t in indices.as_chunks::<3>().0 {
        *net.entry(sorted(t)).or_insert(0) += winding(t);
    }
    if net.values().any(|n| n.abs() > 1) {
        return None;
    }
    let mut out = Vec::with_capacity(indices.len());
    for t in indices.as_chunks::<3>().0 {
        let w = winding(t);
        if let Some(left) = net.get_mut(&sorted(t))
            && *left * w > 0
        {
            *left -= w;
            out.extend_from_slice(t);
        }
    }
    Some(out)
}

/// The directions a rock's UVs are projected along: the six axes and the
/// twelve diagonals between them. Every direction is within 35 degrees of one
/// of them, and a face is charted no more than 40 degrees off its own, so a
/// texture is stretched by at most 1.31 across a face.
fn chart_axes() -> [DVec3; 18] {
    let s = std::f64::consts::FRAC_1_SQRT_2;
    [
        DVec3::X,
        DVec3::NEG_X,
        DVec3::Y,
        DVec3::NEG_Y,
        DVec3::Z,
        DVec3::NEG_Z,
        DVec3::new(s, s, 0.0),
        DVec3::new(-s, s, 0.0),
        DVec3::new(s, -s, 0.0),
        DVec3::new(-s, -s, 0.0),
        DVec3::new(0.0, s, s),
        DVec3::new(0.0, -s, s),
        DVec3::new(0.0, s, -s),
        DVec3::new(0.0, -s, -s),
        DVec3::new(s, 0.0, s),
        DVec3::new(-s, 0.0, s),
        DVec3::new(s, 0.0, -s),
        DVec3::new(-s, 0.0, -s),
    ]
}

/// The UV frame of a projection along `axis`: U to the right and V up as the
/// face is seen from outside, so a texture is never mirrored and stays upright
/// on a wall.
fn chart_frame(axis: DVec3) -> (DVec3, DVec3) {
    let up = if axis.y.abs() < 0.9 {
        DVec3::Y
    } else {
        DVec3::NEG_Z * axis.y.signum()
    };
    let v = (up - axis * axis.dot(up)).normalize();
    let u = v.cross(axis);
    (u, v)
}

/// The field's gradient at `p`, by central differences `eps` apart.
pub(super) fn gradient<F: Fn(DVec3) -> f64>(field: &F, p: DVec3, eps: f64) -> DVec3 {
    let dx = DVec3::X * eps;
    let dy = DVec3::Y * eps;
    let dz = DVec3::Z * eps;
    DVec3::new(
        field(p + dx) - field(p - dx),
        field(p + dy) - field(p - dy),
        field(p + dz) - field(p - dz),
    ) / (2.0 * eps)
}

/// The cosine of the angle past which a vertex normal is taken for an
/// arris's rather than its triangle's: 35 degrees. Tighter, and a gently
/// curved face shades as its facets.
const CREASE_COS: f64 = 0.819;

/// How a level's vertices are shaded and charted.
pub(super) struct Finish {
    /// Gradient step for the shading normal, about half the level's edge length.
    pub normal_eps: f64,
    /// Gradient step for the chart choice: the scale of form the UV charts follow.
    pub chart_eps: f64,
    /// Whether a corner on an arris takes its own triangle's normal. A level
    /// whose triangles are much larger than the rock's arrises is shaded by
    /// the smooth gradient alone: there every corner would count as on an
    /// arris, and the level would shade as cut facets.
    pub arrises: bool,
}

/// The cosine under which a face is charted along another direction: past 40
/// degrees the texture stretches by more than a third.
const CHART_COS: f64 = 0.766;

/// The triangles across each edge of each triangle, `usize::MAX` where none
/// runs the edge back.
fn neighbours(indices: &[u32]) -> Vec<[usize; 3]> {
    let tris = indices.as_chunks::<3>().0;
    let mut by_edge: IndexMap<(u32, u32), usize> = IndexMap::default();
    for (i, t) in tris.iter().enumerate() {
        for k in 0..3 {
            by_edge.insert((t[k], t[(k + 1) % 3]), i);
        }
    }
    tris.iter()
        .map(|t| {
            [0, 1, 2].map(|k| {
                by_edge
                    .get(&(t[(k + 1) % 3], t[k]))
                    .copied()
                    .unwrap_or(usize::MAX)
            })
        })
        .collect()
}

/// One chart per triangle, grown into regions. The triangle facing most
/// squarely along any projection seeds the first region, on the projection
/// nearest the rock's broad form there where that keeps its own stretch in
/// bound and on its own face's otherwise; the region takes in every connected
/// triangle that projection still maps within [`CHART_COS`]. The next region
/// starts from the squarest triangle left, and so on. A chart boundary is a
/// UV seam, and every seam splits the vertices along it, so few large regions
/// mean few vertices for the same triangles.
fn charts(
    units: &[DVec3],
    broad: &[DVec3],
    adjacent: &[[usize; 3]],
    axes: &[DVec3; 18],
) -> Vec<usize> {
    let best = |n: DVec3| {
        (0..axes.len())
            .max_by(|&i, &j| n.dot(axes[i]).total_cmp(&n.dot(axes[j])))
            .unwrap_or(0)
    };
    let mut order: Vec<usize> = (0..units.len()).collect();
    let squareness: Vec<f64> = units.iter().map(|&n| n.dot(axes[best(n)])).collect();
    order.sort_by(|&a, &b| squareness[b].total_cmp(&squareness[a]).then(a.cmp(&b)));
    let mut chart = vec![usize::MAX; units.len()];
    let mut queue: VecDeque<usize> = VecDeque::new();
    for seed in order {
        if chart[seed] != usize::MAX {
            continue;
        }
        let along = best(broad[seed]);
        let chosen = if units[seed].dot(axes[along]) >= CHART_COS {
            along
        } else {
            best(units[seed])
        };
        chart[seed] = chosen;
        queue.push_back(seed);
        while let Some(t) = queue.pop_front() {
            for &n in &adjacent[t] {
                if n != usize::MAX
                    && chart[n] == usize::MAX
                    && units[n].dot(axes[chosen]) >= CHART_COS
                {
                    chart[n] = chosen;
                    queue.push_back(n);
                }
            }
        }
    }
    chart
}

/// Turn a surface into a mesh: shade it by the field's gradient and project
/// UVs in metres along each triangle's chart.
pub(super) fn finish<F: Fn(DVec3) -> f64>(
    field: &F,
    surface: &Surface,
    how: &Finish,
) -> TriangleMesh {
    let positions = &surface.positions;
    let normals: Vec<DVec3> = positions
        .iter()
        .map(|&p| {
            gradient(field, p, how.normal_eps)
                .try_normalize()
                .unwrap_or(DVec3::Y)
        })
        .collect();
    let broad: Vec<DVec3> = positions
        .iter()
        .map(|&p| {
            gradient(field, p, how.chart_eps)
                .try_normalize()
                .unwrap_or(DVec3::Y)
        })
        .collect();
    let tris = surface.indices.as_chunks::<3>().0;
    let pts_of = |t: &[u32; 3]| t.map(|i| positions[i as usize]);
    let along: Vec<DVec3> = tris
        .iter()
        .map(|t| {
            t.iter()
                .map(|&i| broad[i as usize])
                .sum::<DVec3>()
                .try_normalize()
                .unwrap_or(DVec3::Y)
        })
        .collect();
    // A triangle of no area draws nothing, but it stays: its edges are what
    // closes the surface round it.
    let units: Vec<DVec3> = tris
        .iter()
        .zip(&along)
        .map(|(t, &a)| {
            let p = pts_of(t);
            (p[1] - p[0])
                .cross(p[2] - p[0])
                .try_normalize()
                .unwrap_or(a)
        })
        .collect();
    let axes = chart_axes();
    let frames = axes.map(chart_frame);
    let chart = charts(&units, &along, &neighbours(&surface.indices), &axes);

    // Corner normals. A vertex on an arris has the arris's normal, and a
    // large triangle running off it would carry that across its face and
    // round the arris over the whole triangle. Such a corner takes the
    // field's normal a little way into its own triangle instead, so the
    // arris stays as tight as the rock's; the corners of one vertex on one
    // side of the arris then share the mean of theirs, so the vertex splits
    // once per side and not once per triangle.
    let mut corner: Vec<[DVec3; 3]> = Vec::with_capacity(tris.len());
    let mut sides: IndexMap<u32, Vec<(usize, usize)>> = IndexMap::default();
    for (ti, t) in tris.iter().enumerate() {
        let pts = pts_of(t);
        let unit = units[ti];
        let centroid = (pts[0] + pts[1] + pts[2]) / 3.0;
        let norms = [0, 1, 2].map(|k| {
            let n = normals[t[k] as usize];
            if (!how.arrises && n.dot(unit) > 0.0) || n.dot(unit) > CREASE_COS {
                return n;
            }
            sides.entry(t[k]).or_default().push((ti, k));
            let inside = pts[k] + (centroid - pts[k]) * 0.3;
            gradient(field, inside, how.normal_eps)
                .try_normalize()
                .filter(|n| n.dot(unit) > 0.0)
                .unwrap_or(unit)
        });
        corner.push(norms);
    }
    for list in sides.values() {
        let mut groups: Vec<(DVec3, Vec<(usize, usize)>)> = Vec::new();
        for &(ti, k) in list {
            let n = corner[ti][k];
            match groups
                .iter_mut()
                .find(|(m, _)| m.normalize_or_zero().dot(n) > 0.94)
            {
                Some((m, members)) => {
                    *m += n;
                    members.push((ti, k));
                }
                None => groups.push((n, vec![(ti, k)])),
            }
        }
        for (m, members) in groups {
            let mean = m.normalize_or_zero();
            for (ti, k) in members {
                if mean.dot(units[ti]) > 0.0 {
                    corner[ti][k] = mean;
                }
            }
        }
    }

    let mut mesh = TriangleMesh::default();
    for (ti, t) in tris.iter().enumerate() {
        let pts = pts_of(t);
        let (u, v) = frames[chart[ti]];
        let uvs = pts.map(|p| [p.dot(u), p.dot(v)]);
        mesh.push_triangle(pts, corner[ti], uvs, FaceSource::BODY);
    }
    mesh.weld(1e-6);
    mesh
}

/// How far each triangle's texture is stretched: one over the cosine between
/// its face normal and its chart's axis, read back from its UVs.
#[cfg(test)]
pub(super) fn stretch(mesh: &TriangleMesh) -> Vec<f64> {
    mesh.indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|t| {
            let p = [t[0], t[1], t[2]].map(|i| mesh.positions[i as usize]);
            let uv = [t[0], t[1], t[2]].map(|i| mesh.uvs[i as usize]);
            let area3 = (p[1] - p[0]).cross(p[2] - p[0]).length();
            let area2 = ((uv[1][0] - uv[0][0]) * (uv[2][1] - uv[0][1])
                - (uv[2][0] - uv[0][0]) * (uv[1][1] - uv[0][1]))
                .abs();
            (area3 > 1e-8 && area2 > 1e-12).then(|| area3 / area2)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fold_over_a_face_cancels_and_leaves_the_face() {
        // The face 0-1-2, and a fold on the same corners: one each way.
        let indices = [0, 1, 2, 2, 1, 0, 1, 2, 0, 0, 2, 3];
        let kept = remove_folds(&indices).expect("no doubled triple");
        assert_eq!(kept, vec![0, 1, 2, 0, 2, 3]);
    }

    #[test]
    fn two_faces_wound_alike_on_one_triple_are_refused() {
        assert!(remove_folds(&[0, 1, 2, 1, 2, 0]).is_none());
    }

    #[test]
    fn loose_pieces_are_dropped_whole() {
        // A unit tetrahedron on the ground, the same one floating, and the
        // same one inside out.
        let tet = |base: u32, y: f64, flip: bool| {
            let p = vec![
                DVec3::new(0.0, y, 0.0),
                DVec3::new(1.0, y, 0.0),
                DVec3::new(0.0, y, 1.0),
                DVec3::new(0.0, y + 1.0, 0.0),
            ];
            let mut t = vec![0, 1, 2, 0, 3, 1, 0, 2, 3, 1, 3, 2];
            if flip {
                for f in t.chunks_mut(3) {
                    f.swap(1, 2);
                }
            }
            (p, t.into_iter().map(|i| i + base).collect::<Vec<u32>>())
        };
        let mut surface = Surface::default();
        for (base, y, flip) in [(0, -0.5, false), (4, 2.0, false), (8, -0.5, true)] {
            let (p, t) = tet(base, y, flip);
            surface.positions.extend(p);
            surface.indices.extend(t);
        }
        let kept = drop_loose(surface, 0.0, -10.0, 1e-3);
        assert_eq!(kept.indices, vec![0, 1, 2, 0, 3, 1, 0, 2, 3, 1, 3, 2]);
    }
}
