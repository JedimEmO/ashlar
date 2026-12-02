//! How high the water stands, on the CPU.
//!
//! The water field says where water lies and how it runs, not how high its
//! surface is. The height is in the water pieces' own meshes: a lake's level
//! grid, a river's ribbon falling with its bed, and at a sheer fall the
//! ribbon stopping at the brink with the pool's below it. A cooked mesh is
//! held by the render world alone, so this module reads each water mesh's
//! triangles once more from its file, on the IO pool, and keeps the ones that
//! face up.

use std::{collections::HashMap, sync::Arc};

use bevy::{
    asset::{AssetPath, io::Reader},
    math::Affine3A,
    prelude::*,
    tasks::{IoTaskPool, Task, futures::check_ready},
};

use super::AshlarWater;
use crate::baked::AshlarPiece;

/// A triangle is part of the surface when its normal is within this of up,
/// as a cosine: 60 degrees. A sheer fall's sheet hangs steeper and is left
/// out, so a point under it answers the pool's level.
const UP_COSINE: f32 = 0.5;

/// Most cells along one side of a surface's grid.
const MAX_CELLS: usize = 256;

/// The level water triangles of one mesh, in the mesh's own frame, filed in
/// a grid over `XZ`.
#[derive(Debug)]
pub(super) struct SurfaceMesh {
    positions: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
    /// Lowest and highest corner of the triangles kept.
    min: Vec3,
    max: Vec3,
    /// Side of a grid cell, metres.
    cell: f32,
    cols: usize,
    rows: usize,
    /// The triangles that touch each cell, `rows` rows of `cols`.
    cells: Vec<Vec<u32>>,
}

impl SurfaceMesh {
    /// The triangles of `indices` over `positions` that face up, or `None`
    /// when none does.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "a grid of at most 256 cells a side over a mesh's box"
    )]
    pub(super) fn new(positions: &[[f32; 3]], indices: &[u32]) -> Option<Self> {
        let positions: Vec<Vec3> = positions.iter().copied().map(Vec3::from).collect();
        let triangles: Vec<[u32; 3]> = indices
            .as_chunks::<3>()
            .0
            .iter()
            .copied()
            .filter(|corners| {
                let [a, b, c] = corners.map(|index| positions.get(index as usize).copied());
                let (Some(a), Some(b), Some(c)) = (a, b, c) else {
                    return false;
                };
                (b - a)
                    .cross(c - a)
                    .try_normalize()
                    .is_some_and(|normal| normal.y >= UP_COSINE)
            })
            .collect();
        if triangles.is_empty() {
            return None;
        }
        let (mut min, mut max) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for corner in triangles.iter().flatten() {
            let at = positions[*corner as usize];
            min = min.min(at);
            max = max.max(at);
        }
        let extent = (max - min).xz().max(Vec2::splat(1e-3));
        let side = (triangles.len() as f32)
            .sqrt()
            .ceil()
            .clamp(1.0, MAX_CELLS as f32);
        let cell = (extent.max_element() / side).max(0.25);
        let cols = ((extent.x / cell).floor() as usize + 1).min(MAX_CELLS);
        let rows = ((extent.y / cell).floor() as usize + 1).min(MAX_CELLS);
        let mut surface = Self {
            positions,
            triangles,
            min,
            max,
            cell,
            cols,
            rows,
            cells: vec![Vec::new(); cols * rows],
        };
        for (index, corners) in surface.triangles.iter().enumerate() {
            let flat = corners.map(|corner| surface.positions[corner as usize].xz());
            let low = flat[0].min(flat[1]).min(flat[2]);
            let high = flat[0].max(flat[1]).max(flat[2]);
            let ([x0, z0], [x1, z1]) = (surface.cell_of(low), surface.cell_of(high));
            for z in z0..=z1 {
                for x in x0..=x1 {
                    surface.cells[z * cols + x].push(index as u32);
                }
            }
        }
        Some(surface)
    }

    /// The cell `[x, z]` a point of the mesh's frame falls in, held to the
    /// grid.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "held to a grid of at most 256 cells a side before it is narrowed"
    )]
    fn cell_of(&self, at: Vec2) -> [usize; 2] {
        let local = (at - self.min.xz()) / self.cell;
        [
            local.x.floor().clamp(0.0, (self.cols - 1) as f32) as usize,
            local.y.floor().clamp(0.0, (self.rows - 1) as f32) as usize,
        ]
    }

    /// The height of the highest triangle over `at`, in the mesh's frame.
    fn height_at(&self, at: Vec2) -> Option<f32> {
        let slack = 1e-4;
        if at.cmplt(self.min.xz() - slack).any() || at.cmpgt(self.max.xz() + slack).any() {
            return None;
        }
        let [col, row] = self.cell_of(at);
        self.cells[row * self.cols + col]
            .iter()
            .filter_map(|&index| {
                let [first, second, third] =
                    self.triangles[index as usize].map(|corner| self.positions[corner as usize]);
                // Weights in `XZ`; the triangle faces up, so its shadow on
                // the ground has area.
                let (along, across, to) = (
                    second.xz() - first.xz(),
                    third.xz() - first.xz(),
                    at - first.xz(),
                );
                let area = along.perp_dot(across);
                if area.abs() < 1e-9 {
                    return None;
                }
                let of_second = to.perp_dot(across) / area;
                let of_third = along.perp_dot(to) / area;
                let of_first = 1.0 - of_second - of_third;
                (of_first >= -slack && of_second >= -slack && of_third >= -slack)
                    .then_some(of_first * first.y + of_second * second.y + of_third * third.y)
            })
            .max_by(f32::total_cmp)
    }
}

/// One spawned water piece's surface and where the piece stands.
#[derive(Debug)]
struct PieceSurface {
    mesh: Arc<SurfaceMesh>,
    to_world: Affine3A,
    to_local: Affine3A,
    /// The surface's box in the world, `XZ`.
    low: Vec2,
    high: Vec2,
}

impl PieceSurface {
    fn new(mesh: Arc<SurfaceMesh>, to_world: Affine3A) -> Self {
        let (min, max) = (mesh.min, mesh.max);
        let mut low = Vec2::splat(f32::INFINITY);
        let mut high = Vec2::splat(f32::NEG_INFINITY);
        for corner in 0..8 {
            let at = Vec3::new(
                if corner & 1 == 0 { min.x } else { max.x },
                if corner & 2 == 0 { min.y } else { max.y },
                if corner & 4 == 0 { min.z } else { max.z },
            );
            let world = to_world.transform_point3(at).xz();
            low = low.min(world);
            high = high.max(world);
        }
        Self {
            to_local: to_world.inverse(),
            mesh,
            to_world,
            low,
            high,
        }
    }

    fn height_at(&self, at: Vec2) -> Option<f32> {
        if at.cmplt(self.low).any() || at.cmpgt(self.high).any() {
            return None;
        }
        let local = self.to_local.transform_point3(Vec3::new(at.x, 0.0, at.y));
        let height = self.mesh.height_at(local.xz())?;
        Some(
            self.to_world
                .transform_point3(Vec3::new(local.x, height, local.z))
                .y,
        )
    }
}

/// The surface of the water pieces [`WaterPlugin`](super::WaterPlugin) has
/// dressed, for [`water_surface_at`].
///
/// A piece's surface is its finest level's mesh, read once from its file on
/// the IO pool when the piece is dressed, and dropped when the piece goes. A
/// piece whose mesh the main world still holds, a game's own, is read from
/// that at once. A piece drawn at a coarser level alone, as a chunk of a
/// far ring is, has none.
#[derive(Resource, Default)]
pub struct WaterSurfaces {
    /// Every dressed piece that has its surface.
    pieces: HashMap<Entity, PieceSurface>,
    /// Each mesh read, shared by the pieces that draw it.
    meshes: HashMap<AssetId<Mesh>, Arc<SurfaceMesh>>,
    /// The meshes being read, and the pieces waiting for each.
    reading: HashMap<AssetId<Mesh>, (Task<Option<SurfaceMesh>>, Vec<Entity>)>,
    /// Meshes with no level water, or that could not be read.
    empty: Vec<AssetId<Mesh>>,
}

impl WaterSurfaces {
    /// The number of pieces whose surface is known.
    #[must_use]
    pub fn len(&self) -> usize {
        self.pieces.len()
    }

    /// Whether no piece's surface is known yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    fn height_at(&self, at: Vec2) -> Option<f32> {
        self.pieces
            .values()
            .filter_map(|piece| piece.height_at(at))
            .max_by(f32::total_cmp)
    }

    fn attach(&mut self, piece: Entity, mesh: Arc<SurfaceMesh>, to_world: Affine3A) {
        self.pieces.insert(piece, PieceSurface::new(mesh, to_world));
    }
}

/// The height of the water's surface at rest over world `[x, z]`, from the
/// water pieces that are spawned: a lake's level, a river's ribbon where it
/// runs, and the pool's level under a sheer fall's sheet. `None` where no
/// spawned piece's surface lies over the point.
///
/// It is the surface as cooked, without the swell
/// ([`WaterWaves::height`](ashlar::WaterWaves::height) adds that) or the
/// rings. Where the surface dips under a bank to hide its edge, it answers
/// the dipped surface over dry ground, so a game asks [`water_at`] whether
/// the place is wet and this how high the water stands there:
///
/// ```no_run
/// # use ashlar_bevy::water::{WaterFieldAsset, WaterSurfaces, water_at, water_surface_at};
/// # use bevy::prelude::*;
/// fn in_the_water(
///     feet: Vec3,
///     fields: &Assets<WaterFieldAsset>,
///     surfaces: &WaterSurfaces,
/// ) -> bool {
///     let at = [f64::from(feet.x), f64::from(feet.z)];
///     water_at(fields, at).is_some()
///         && water_surface_at(surfaces, at).is_some_and(|surface| feet.y <= surface)
/// }
/// ```
///
/// A piece is taken to stand upright: one turned about `Y`, moved or scaled
/// answers exactly, and one tipped is answered as if it were not.
///
/// [`water_at`]: super::water_at
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "a place in the world narrows to Bevy's f32"
)]
pub fn water_surface_at(surfaces: &WaterSurfaces, at: [f64; 2]) -> Option<f32> {
    surfaces.height_at(Vec2::new(at[0] as f32, at[1] as f32))
}

/// The surface of a mesh the main world still holds, `None` for one with no
/// level water, or an error when the render world took the mesh's data.
fn held_surface(mesh: &Mesh) -> Result<Option<SurfaceMesh>, bevy::mesh::MeshAccessError> {
    let positions = mesh.try_attribute_option(Mesh::ATTRIBUTE_POSITION)?;
    let indices = mesh.try_indices_option()?;
    Ok(match (positions.and_then(|p| p.as_float3()), indices) {
        (Some(positions), Some(indices)) => {
            let indices: Vec<u32> = indices
                .iter()
                .filter_map(|index| u32::try_from(index).ok())
                .collect();
            SurfaceMesh::new(positions, &indices)
        }
        _ => None,
    })
}

/// Reads mesh `index` of the cooked file at `file` and keeps its level
/// triangles.
async fn read_surface(
    server: AssetServer,
    file: AssetPath<'static>,
    index: usize,
) -> Option<SurfaceMesh> {
    let source = server.get_source(file.source().clone()).ok()?;
    let mut reader = source.reader().read(file.path()).await.ok()?;
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).await.ok()?;
    let cooked = ashlar::CookedBuilding::read(&bytes).ok()?;
    let mesh = cooked.meshes.get(index)?;
    SurfaceMesh::new(&mesh.positions, &mesh.indices.to_u32())
}

/// Starts reading the surface of each newly dressed piece's finest level,
/// takes in the reads that finished, follows the pieces that moved and lets
/// go of the ones that went.
pub(super) fn track_water_surfaces(
    server: Res<AssetServer>,
    meshes: Res<Assets<Mesh>>,
    mut surfaces: ResMut<WaterSurfaces>,
    added: Query<(Entity, &AshlarPiece, &Mesh3d, &GlobalTransform), Added<AshlarWater>>,
    moved: Query<(Entity, &GlobalTransform), (With<AshlarWater>, Changed<GlobalTransform>)>,
    placed: Query<&GlobalTransform, With<AshlarWater>>,
    mut gone: RemovedComponents<AshlarWater>,
) {
    let surfaces = &mut *surfaces;
    let mut forgot = false;
    for piece in gone.read() {
        forgot |= surfaces.pieces.remove(&piece).is_some();
        for (_, waiting) in surfaces.reading.values_mut() {
            waiting.retain(|&entity| entity != piece);
        }
    }
    if forgot {
        surfaces
            .meshes
            .retain(|_, mesh| Arc::strong_count(mesh) > 1);
    }

    for (piece, AshlarPiece { level, .. }, mesh, placed) in &added {
        if *level != 0 {
            continue;
        }
        let id = mesh.id();
        if let Some(surface) = surfaces.meshes.get(&id).cloned() {
            surfaces.attach(piece, surface, placed.affine());
            continue;
        }
        if surfaces.empty.contains(&id) {
            continue;
        }
        if let Some((_, waiting)) = surfaces.reading.get_mut(&id) {
            waiting.push(piece);
            continue;
        }
        if let Some(Ok(read)) = meshes.get(id).map(held_surface) {
            match read {
                Some(surface) => {
                    let surface = Arc::new(surface);
                    surfaces.meshes.insert(id, surface.clone());
                    surfaces.attach(piece, surface, placed.affine());
                }
                None => surfaces.empty.push(id),
            }
            continue;
        }
        // A cooked mesh is labelled `meshN` under its file.
        let Some(path) = server.get_path(id) else {
            surfaces.empty.push(id);
            continue;
        };
        let Some(index) = path
            .label()
            .and_then(|label| label.strip_prefix("mesh"))
            .and_then(|index| index.parse::<usize>().ok())
        else {
            surfaces.empty.push(id);
            continue;
        };
        let file = path.without_label().into_owned();
        let task = IoTaskPool::get().spawn(read_surface(server.clone(), file, index));
        surfaces.reading.insert(id, (task, vec![piece]));
    }

    let mut done = Vec::new();
    for (id, (task, _)) in &mut surfaces.reading {
        if let Some(read) = check_ready(task) {
            done.push((*id, read));
        }
    }
    for (id, read) in done {
        let Some((_, waiting)) = surfaces.reading.remove(&id) else {
            continue;
        };
        let Some(surface) = read else {
            surfaces.empty.push(id);
            continue;
        };
        let surface = Arc::new(surface);
        for piece in waiting {
            if let Ok(placed) = placed.get(piece) {
                surfaces.attach(piece, surface.clone(), placed.affine());
            }
        }
        surfaces.meshes.insert(id, surface);
    }

    for (piece, placed) in &moved {
        if let Some(surface) = surfaces.pieces.get(&piece).map(|known| known.mesh.clone()) {
            surfaces.attach(piece, surface, placed.affine());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A river that falls a sheer 3 m at `x = 10`: a level ribbon at 5 m
    /// from `x = 0` to the brink, a sheet hanging from it, and the pool at 2 m
    /// on to `x = 20`, each 4 m wide.
    fn fall() -> (Vec<[f32; 3]>, Vec<u32>) {
        let positions = vec![
            // The upper reach.
            [0.0, 5.0, -2.0],
            [10.0, 5.0, -2.0],
            [10.0, 5.0, 2.0],
            [0.0, 5.0, 2.0],
            // The sheet, leaning out a little as it falls.
            [10.0, 5.0, -2.0],
            [10.4, 2.0, -2.0],
            [10.4, 2.0, 2.0],
            [10.0, 5.0, 2.0],
            // The pool, from under the sheet.
            [9.0, 2.0, -2.0],
            [20.0, 2.0, -2.0],
            [20.0, 2.0, 2.0],
            [9.0, 2.0, 2.0],
        ];
        // Each quad wound to face up, or out of the fall for the sheet.
        let quad = |at: u32| [at, at + 3, at + 2, at, at + 2, at + 1];
        let indices = [quad(0), quad(4), quad(8)].concat();
        (positions, indices)
    }

    #[test]
    fn the_surface_steps_down_at_a_fall_and_the_sheet_is_not_a_floor() {
        let (positions, indices) = fall();
        let surface = SurfaceMesh::new(&positions, &indices).expect("level water");
        assert_eq!(surface.triangles.len(), 4, "the sheet's two are left out");
        let height = |x: f32, z: f32| surface.height_at(Vec2::new(x, z));
        assert_eq!(height(4.0, 0.0), Some(5.0));
        assert_eq!(height(9.5, 1.0), Some(5.0), "over the pool's hidden end");
        assert_eq!(height(10.2, 0.0), Some(2.0), "under the sheet, the pool");
        assert_eq!(height(15.0, -1.5), Some(2.0));
        assert_eq!(height(15.0, 2.5), None, "past the bank");
        assert_eq!(height(-1.0, 0.0), None);
    }

    #[test]
    fn a_ribbon_that_runs_downhill_is_read_between_its_corners() {
        let positions = [
            [0.0, 4.0, -1.0],
            [8.0, 3.0, -1.0],
            [8.0, 3.0, 1.0],
            [0.0, 4.0, 1.0],
        ];
        let surface = SurfaceMesh::new(&positions, &[0, 3, 2, 0, 2, 1]).expect("level water");
        let at = surface.height_at(Vec2::new(2.0, 0.5)).expect("over it");
        assert!((at - 3.75).abs() < 1e-5, "{at}");
    }

    #[test]
    fn a_wall_alone_has_no_surface() {
        let positions = [[0.0, 0.0, 0.0], [0.0, 3.0, 0.0], [4.0, 0.0, 0.0]];
        assert!(SurfaceMesh::new(&positions, &[0, 1, 2]).is_none());
    }

    /// A piece stood somewhere and turned answers in the world's frame, and
    /// the highest of two pieces wins where they overlap.
    #[test]
    fn a_placed_piece_answers_where_it_stands() {
        let (positions, indices) = fall();
        let mesh = Arc::new(SurfaceMesh::new(&positions, &indices).expect("level water"));
        let mut surfaces = WaterSurfaces::default();
        let mut world = World::new();
        let (first, second) = (world.spawn_empty().id(), world.spawn_empty().id());
        // Turned a quarter about `Y`, so the river runs along `-Z`, and
        // raised 100 m.
        let placed = Transform::from_xyz(50.0, 100.0, 0.0)
            .with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2));
        surfaces.attach(first, mesh.clone(), placed.compute_affine());
        let upper = water_surface_at(&surfaces, [50.0, -4.0]).expect("the upper reach");
        assert!((upper - 105.0).abs() < 1e-4, "{upper}");
        let pool = water_surface_at(&surfaces, [50.0, -15.0]).expect("the pool");
        assert!((pool - 102.0).abs() < 1e-4, "{pool}");
        assert_eq!(water_surface_at(&surfaces, [50.0, 4.0]), None);

        // A second piece a metre higher over the pool.
        surfaces.attach(
            second,
            mesh,
            Transform::from_xyz(50.0, 101.0, 0.0)
                .with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2))
                .compute_affine(),
        );
        let pool = water_surface_at(&surfaces, [50.0, -15.0]).expect("the pool");
        assert!((pool - 103.0).abs() < 1e-4, "{pool}");
        assert_eq!(surfaces.len(), 2);
    }

    /// A dressed piece whose mesh the main world holds has its surface the
    /// frame it is dressed, follows its piece when it moves, and goes with it.
    #[test]
    fn a_dressed_piece_brings_its_surface_and_takes_it_away() {
        use bevy::{asset::RenderAssetUsages, mesh::Indices};

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_resource::<WaterSurfaces>()
            .add_systems(Update, track_water_surfaces);
        let (positions, indices) = fall();
        let mesh = Mesh::new(
            bevy::mesh::PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_indices(Indices::U32(indices));
        let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh);
        let piece = |level| AshlarPiece {
            level,
            label: "river".into(),
            storey: None,
            side: ashlar::Side::Exterior,
            zone: ashlar::ZoneId::Exterior,
            binding: ashlar::Binding::new("water"),
        };
        let near = app
            .world_mut()
            .spawn((
                piece(0),
                Mesh3d(mesh.clone()),
                AshlarWater,
                GlobalTransform::from_xyz(0.0, 10.0, 0.0),
            ))
            .id();
        // A coarser level of the same water is not read.
        app.world_mut().spawn((
            piece(1),
            Mesh3d(mesh),
            AshlarWater,
            GlobalTransform::from_xyz(0.0, 50.0, 0.0),
        ));
        app.update();
        let surfaces = app.world().resource::<WaterSurfaces>();
        assert_eq!(surfaces.len(), 1);
        assert_eq!(water_surface_at(surfaces, [4.0, 0.0]), Some(15.0));

        *app.world_mut()
            .get_mut::<GlobalTransform>(near)
            .expect("the piece") = GlobalTransform::from_xyz(0.0, 20.0, 0.0);
        app.update();
        let surfaces = app.world().resource::<WaterSurfaces>();
        assert_eq!(water_surface_at(surfaces, [4.0, 0.0]), Some(25.0));

        app.world_mut().entity_mut(near).despawn();
        app.update();
        let surfaces = app.world().resource::<WaterSurfaces>();
        assert!(surfaces.is_empty());
        assert!(
            surfaces.meshes.is_empty(),
            "nothing holds the mesh's surface"
        );
    }
}
