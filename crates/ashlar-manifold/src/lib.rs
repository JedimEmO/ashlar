//! Solid evaluation adapter. The recipe domain and returned meshes have no Bevy
//! or native-kernel types. Evaluation is synchronous for offline authoring tools.
//!
//! This crate sits between [`ashlar`], which describes buildings, and a
//! renderer such as `ashlar-bevy`, which uploads them. It is the only member
//! that carries a native dependency, so a consumer that only reads fitted
//! results never compiles C++.
//!
//! # Meshing a building
//!
//! Each used part is evaluated once however many times it is placed, and the
//! collision proxies its elements declared come back from the same evaluated
//! solid the triangles did.
//!
//! ```
//! use ashlar::{Building, Collision, Element, Geometry, Instance, Part, Pose};
//! use ashlar_manifold::{ManifoldMesher, mesh_building};
//!
//! let bay = Part::builder("example:bay")
//!     .element(
//!         Element::new(
//!             "shell",
//!             Geometry::cuboid([4.0, 3.0, 0.3]).subtract(
//!                 Geometry::cuboid([1.5, 2.2, 0.5]).placed(Pose::at([1.25, 0.0, -0.1])),
//!             ),
//!             "surface",
//!         )
//!         .collision(Collision::Bounds),
//!     )
//!     .build()?;
//! let building = Building::builder("example:wall")
//!     .part(bay)
//!     .material("surface", "example:painted_metal")
//!     .instance(Instance::new("first", "example:bay"))
//!     .instance(Instance::new("second", "example:bay").placed(Pose::at([4.0, 0.0, 0.0])))
//!     .build()?;
//!
//! let meshed = mesh_building(&building, &ManifoldMesher::default())?;
//!
//! // One shared part, evaluated once, with the opening cut out of it.
//! assert_eq!(meshed.parts.len(), 1);
//! let shell = &meshed.parts["example:bay"][0];
//! assert!(shell.mesh.triangle_count() > 12, "a plain box would be twelve");
//! assert!(shell.mesh.cut_faces().any(|cut| cut), "the reveal is marked");
//!
//! // One declared proxy, placed once per instance.
//! assert_eq!(meshed.part_colliders["example:bay"].len(), 1);
//! let placed = meshed.colliders();
//! assert_eq!(placed.len(), 2);
//! assert_eq!(placed[0].solid.vertices.len(), 8, "an axis-aligned box");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A recipe that declares `merged` changes the shape of the answer, not the
//! parts: each element is still evaluated alone because its collision proxy
//! comes from that mesh, but only standalone elements are drawn from `parts`,
//! and every merge group is unioned once in building space. Its surface comes
//! back in [`MeshedBuilding::groups`] as batches of faces that share a binding,
//! each face still naming the element it came from through its operand.
//!
//! # Meshing a group
//!
//! A group is several placed solids unioned into one surface in the group's
//! frame. [`mesh_group`](ashlar::GeometryMesher::mesh_group) is stateless: the
//! same placements give the same solid, and every face names the operand it
//! came from.
//!
//! ```
//! use ashlar::{Geometry, GeometryMesher, PlacedGeometry, Pose};
//! use ashlar_manifold::ManifoldMesher;
//!
//! let cube = Geometry::cuboid([1.0; 3]);
//! let first = PlacedGeometry {
//!     geometry: &cube,
//!     pose: Pose::default(),
//! };
//! let second = PlacedGeometry {
//!     geometry: &cube,
//!     pose: Pose::at([1.0, 0.0, 0.0]),
//! };
//!
//! let group = ManifoldMesher::default().mesh_group(&[first, second])?;
//!
//! let operands: std::collections::BTreeSet<u32> =
//!     group.mesh.sources.iter().map(|source| source.operand).collect();
//! assert!(operands.contains(&0) && operands.contains(&1));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Building this crate
//!
//! The kernel is native. A first build clones and compiles upstream Manifold,
//! which needs Git, `cmake` and a C++ compiler and is not covered by
//! `cargo fetch`. Point `MANIFOLD_CSG_LIB_DIR` at a prebuilt install to skip
//! both the clone and the compile. Documentation is the exception: the sys
//! crate skips its build script under `DOCS_RS` and rustdoc links nothing, so
//! docs.rs builds this crate as it stands.

use std::collections::BTreeMap;
use std::sync::Arc;

use ashlar::sweep::CapBevelCutter;
use ashlar::{
    Binding, Building, CapBevel, Collision, ConvexSolid, Element, ElementCollider, ElementMesh,
    FaceOrigin, FaceSource, Geometry, GeometryMesher, GroupBatch, GroupMembers, GroupMesh,
    IntrinsicUvField, MergedGroup, MeshError, MeshedBuilding, Operand, PlacedGeometry, PortalShape,
    Pose, Shape, Side, TriangleMesh, UvMode, UvTransform,
};
use glam::{DMat3, DVec3};
use manifold_csg::{CrossSection, FillRule, Manifold, OpType};

mod bake;
mod cache;
pub mod fracture;
mod sdf;

pub use bake::bake;
pub use cache::{CacheStats, CachedMesher};
pub use fracture::fracture;

/// Tessellation policy, independent of architectural style.
#[derive(Clone, Copy, Debug)]
pub struct ManifoldMesher {
    /// Edges at or above this angle retain a shading crease, in degrees. An
    /// edge at exactly the angle is a crease.
    pub sharp_angle: f64,
    /// Maximum authored cylinder subdivision count.
    pub max_segments: u32,
    /// Maximum triangles after each solid operation, before copying vertex data.
    pub max_triangles: usize,
    /// Distance within which output vertices are shared. Zero keeps one vertex
    /// per triangle corner.
    pub weld_tolerance: f64,
}

impl Default for ManifoldMesher {
    fn default() -> Self {
        Self {
            sharp_angle: 45.0,
            max_segments: 4096,
            max_triangles: 1_000_000,
            weld_tolerance: ashlar::WELD_TOLERANCE,
        }
    }
}

fn error(path: &str, reason: impl ToString) -> MeshError {
    MeshError {
        path: path.into(),
        reason: reason.to_string(),
    }
}

fn matrix(pose: Pose) -> [f64; 12] {
    let rotation = DMat3::from_quat(pose.rotation).to_cols_array();
    let mut matrix = [0.0; 12];
    matrix[..9].copy_from_slice(&rotation);
    matrix[9..].copy_from_slice(&pose.translation.to_array());
    matrix
}

/// Check a group placement without the domain's private pose validator:
/// translation and rotation finite, and the rotation's length within 1e-6 of 1.
fn check_pose(pose: Pose, path: &str) -> Result<(), MeshError> {
    if pose.translation.is_finite()
        && pose.rotation.is_finite()
        && (pose.rotation.length() - 1.0).abs() < 1e-6
    {
        Ok(())
    } else {
        Err(error(path, "pose must be finite with a unit rotation"))
    }
}

/// How far beyond the core a piercing probe reaches, in metres.
///
/// It has to be small: a door facing another wall a metre away must not see
/// that wall, or the doorway would read as a recess.
const PROBE: f64 = 1e-2;

/// How far inside the core's cross-section a piercing probe stops, in metres.
///
/// Shrinking the probe off the opening's own jambs keeps their faces from
/// counting as material beyond the axis under test.
const JAMB_CLEARANCE: f64 = 1e-6;

/// The rectangle one marked cutter opens through the solid it cuts.
///
/// Both manifolds are in the difference's frame. Working in the cutter's own
/// frame keeps its box tight however the cutter was rotated into the wall, so
/// the solid is carried there too. The opening is the core, `solid ∩ cutter`:
/// the material the cutter removes, not the whole solid. An axis is pierced
/// when the solid stops at the core at both of its ends, and the rectangle is
/// the core's extent on the other two axes at its mid-point there. An empty
/// core or no pierced axis is the same refusal: a cutter that does not pass
/// through the solid is not an opening.
fn portal_shape(
    id: &str,
    solid: &Manifold,
    cutter: &Manifold,
    cutter_geometry: &Geometry,
    path: &str,
) -> Result<PortalShape, MeshError> {
    let to_cutter = matrix(cutter_geometry.pose.inverse());
    let solid = solid.transform(&to_cutter);
    let cutter = cutter.transform(&to_cutter);
    // Whatever else the solid is, its bounds around the opening are the core's.
    let core = solid.intersection(&cutter);
    let Some(core_box) = core.bounding_box() else {
        return Err(error(path, "portal cutter does not pass through the solid"));
    };
    let core_min = DVec3::from_array(core_box.min());
    let core_max = DVec3::from_array(core_box.max());
    // An axis is pierced when the solid carries on at neither end of the core.
    // A probe holds the core's cross-section, a hair small so it cannot graze
    // the opening's own jambs, and sticks out a little past both ends on the
    // axis; the intersection then reaches further than the core on that axis
    // exactly when there is material beyond it. Several axes can be pierced
    // where the solid is a thin fin; the thinnest core is the wall's thickness.
    let mut pierced = None;
    for axis in 0..3 {
        let mut lo = core_min;
        let mut hi = core_max;
        lo[axis] -= PROBE;
        hi[axis] += PROBE;
        for other in 0..3 {
            if other != axis {
                lo[other] += JAMB_CLEARANCE;
                hi[other] -= JAMB_CLEARANCE;
            }
        }
        let size = hi - lo;
        let probe = Manifold::cube(size.x, size.y, size.z, false).translate(lo.x, lo.y, lo.z);
        let Some(beyond) = solid.intersection(&probe).bounding_box() else {
            continue;
        };
        let extent = core_max[axis] - core_min[axis];
        let reached = beyond.max()[axis] - beyond.min()[axis];
        // No further than the core: a probe held a hair inside a curved wall's
        // jambs meets that wall's face a hair short of where the core's box
        // ends, so the probe reaching *less* is still a wall that stops.
        if reached <= extent + 1e-9 && pierced.is_none_or(|(_, best): (usize, f64)| extent < best) {
            pierced = Some((axis, extent));
        }
    }
    let Some((axis, _)) = pierced else {
        return Err(error(path, "portal cutter does not pass through the solid"));
    };
    let (u, v) = match axis {
        0 => (1, 2),
        1 => (2, 0),
        _ => (0, 1),
    };
    let lo_u = core_min[u];
    let hi_u = core_max[u];
    let lo_v = core_min[v];
    let hi_v = core_max[v];
    if hi_u <= lo_u || hi_v <= lo_v {
        return Err(error(path, "portal cutter does not pass through the solid"));
    }
    // The core's mid-plane in the cutter's frame, mapped back with the cutter.
    let plane = f64::midpoint(core_min[axis], core_max[axis]);
    let corner = |a: f64, b: f64| {
        let mut local = [0.0; 3];
        local[u] = a;
        local[v] = b;
        local[axis] = plane;
        cutter_geometry
            .pose
            .transform_point(DVec3::from_array(local))
    };
    let corners = [
        corner(lo_u, lo_v),
        corner(hi_u, lo_v),
        corner(hi_u, hi_v),
        corner(lo_u, hi_v),
    ];
    let mut axis_unit = [0.0; 3];
    axis_unit[axis] = 1.0;
    Ok(PortalShape {
        id: id.to_owned(),
        corners,
        normal: cutter_geometry.pose.rotation * DVec3::from_array(axis_unit),
    })
}

/// Which origin each kernel original ID stands for, and the next cutter index
/// to hand out. An ID absent from the map is the body.
#[derive(Default)]
struct Origins {
    by_id: BTreeMap<u32, FaceOrigin>,
    uv_fields: BTreeMap<u32, Arc<IntrinsicUvField>>,
    next_cutter: u32,
    /// Portals contributed so far, in the frame of the geometry currently being
    /// evaluated. An ancestor applies its own pose to each in turn.
    portals: Vec<PortalShape>,
}

impl Origins {
    fn register_uv_field(&mut self, solid: &Manifold, field: Option<IntrinsicUvField>) {
        if let Some(f) = field
            && let Ok(id) = u32::try_from(solid.original_id())
        {
            self.uv_fields.insert(id, Arc::new(f));
        }
    }
}

/// Whether the geometry being evaluated is the operand's own solid or lies
/// under cutter root `k`.
#[derive(Clone, Copy)]
enum Role {
    Body,
    Cutter(u32),
}

impl ManifoldMesher {
    /// Subtract each cutter in turn, publishing a portal for every marked
    /// cutter root. A portal is measured against the solid the cutter opens,
    /// before that cutter is subtracted.
    fn evaluate_difference(
        &self,
        path: &str,
        solid: &Geometry,
        cutters: &[Geometry],
        origins: &mut Origins,
        role: Role,
    ) -> Result<Manifold, MeshError> {
        let mut result = self.evaluate(solid, &format!("{path}.solid"), origins, role)?;
        for (index, cutter) in cutters.iter().enumerate() {
            let cutter_path = format!("{path}.cutters[{index}]");
            let cutter_role = match role {
                Role::Body => {
                    let k = origins.next_cutter;
                    origins.next_cutter += 1;
                    Role::Cutter(k)
                }
                Role::Cutter(k) => Role::Cutter(k),
            };
            let cutter_solid = self.evaluate(cutter, &cutter_path, origins, cutter_role)?;
            // A portal belongs to a cutter root, so only a difference met as an
            // ordinary solid publishes one.
            if matches!(role, Role::Body)
                && let Some(id) = &cutter.portal
            {
                origins.portals.push(portal_shape(
                    id,
                    &result,
                    &cutter_solid,
                    cutter,
                    &cutter_path,
                )?);
            }
            result = result.difference(&cutter_solid);
            self.check_solid(&result, path)?;
        }
        Ok(result)
    }

    /// A profile turned about Y. The kernel revolves the X/Y plane about Y
    /// and lays the profile's Y along Z, as its cylinder does; the same quarter
    /// turn stands it back up on Y.
    /// A cylinder on Y, within the segment budget.
    fn cylinder(
        &self,
        radius: f64,
        height: f64,
        segments: u32,
        path: &str,
    ) -> Result<Manifold, MeshError> {
        if segments > self.max_segments {
            return Err(error(path, "cylinder exceeds segment budget"));
        }
        let count = i32::try_from(segments).map_err(|e| error(path, e))?;
        Ok(Manifold::cylinder(height, radius, radius, count, false).rotate(-90.0, 0.0, 0.0))
    }

    fn revolve(
        &self,
        profile: &[[f64; 2]],
        segments: u32,
        sweep: f64,
        path: &str,
    ) -> Result<Manifold, MeshError> {
        if segments > self.max_segments {
            return Err(error(path, "revolve exceeds segment budget"));
        }
        let count = i32::try_from(segments).map_err(|e| error(path, e))?;
        let section =
            CrossSection::from_polygons_with_fill_rule(&[profile.to_vec()], FillRule::EvenOdd);
        Ok(Manifold::revolve(&section, count, sweep).rotate(-90.0, 0.0, 0.0))
    }

    #[allow(
        clippy::too_many_lines,
        reason = "evaluates all solid shapes, sweeps, holes and boolean ops"
    )]
    fn evaluate(
        &self,
        geometry: &Geometry,
        path: &str,
        origins: &mut Origins,
        role: Role,
    ) -> Result<Manifold, MeshError> {
        let first = origins.portals.len();
        let solid = match &geometry.shape {
            Shape::ChamferedCuboid { size, bevel } => chamfered_box(*size, *bevel),
            Shape::Cuboid { size: [x, y, z] } => Manifold::cube(*x, *y, *z, false),
            Shape::Cylinder {
                radius,
                height,
                segments,
                bevel,
            } => {
                if let Some(b) = bevel {
                    let meridian = b.cylinder_meridian(*radius, *height);
                    let rev = self
                        .revolve(&meridian, *segments, 360.0, path)?
                        .as_original();
                    origins.register_uv_field(&rev, IntrinsicUvField::from_revolve(&meridian));
                    rev
                } else {
                    self.cylinder(*radius, *height, *segments, path)?
                }
            }
            Shape::Extrusion {
                profile,
                holes,
                shape_2d,
                depth,
                bevel,
            } => {
                let (outer, resolved_holes) = ashlar::resolve_extrusion(
                    profile,
                    holes,
                    shape_2d.as_ref(),
                    *depth,
                    bevel.as_ref(),
                    path,
                )
                .map_err(|e| error(&e.path, e.reason))?;
                // Map X/Z to the kernel's X/Y plane, then rotate Z extrusion to +Y.
                // Negating the second profile coordinate preserves authored Z.
                let mut rings = Vec::with_capacity(1 + resolved_holes.len());
                rings.push(outer.iter().map(|[x, z]| [*x, -*z]).collect());
                for hole in &resolved_holes {
                    rings.push(hole.iter().map(|[x, z]| [*x, -*z]).collect());
                }
                // Exact -90 deg rotation around +X (`(x, -z, y_ext) -> (x, y_ext, z)`)
                // without `cos(-pi/2) = 6.123e-17` trigonometric drift.
                let mut ext = CrossSection::from_polygons_with_fill_rule(&rings, FillRule::EvenOdd)
                    .extrude(*depth)
                    .transform(&[
                        1.0, 0.0, 0.0, // col 0
                        0.0, 0.0, -1.0, // col 1
                        0.0, 1.0, 0.0, // col 2
                        0.0, 0.0, 0.0, // trans
                    ]);
                if let Some(b) = bevel {
                    let cutter = extrusion_cap_bevel_cutter(
                        &outer,
                        &resolved_holes,
                        *depth,
                        *b,
                        self.sharp_angle,
                    )
                    .map_err(|reason| error(path, reason))?;
                    ext = ext.difference(&cutter).as_original();
                    self.check_solid(&ext, path)?;
                }
                ext
            }
            Shape::Sweep {
                profile,
                shape_2d,
                path: spine,
                spine_3d,
                closed,
                scale_end,
                twist_degrees,
            } => {
                let (resolved_profile, resolved_spine) = ashlar::resolve_sweep(
                    profile,
                    shape_2d.as_ref(),
                    spine,
                    spine_3d.as_ref(),
                    *closed,
                    *scale_end,
                    *twist_degrees,
                    path,
                )
                .map_err(|e| error(&e.path, e.reason))?;
                let field = IntrinsicUvField::from_sweep(
                    &resolved_profile,
                    &resolved_spine,
                    *closed,
                    *scale_end,
                    *twist_degrees,
                )
                .map_err(|reason| error(path, reason))?;
                let result = surface_solid(&field, self.sharp_angle, "sweep")
                    .map_err(|reason| error(path, reason))?
                    .as_original();
                self.check_solid(&result, path)?;
                origins.register_uv_field(&result, Some(field));
                result
            }
            Shape::Loft { stations, closed } => {
                let field = IntrinsicUvField::from_loft(stations, *closed)
                    .map_err(|reason| error(path, reason))?;
                let result = surface_solid(&field, self.sharp_angle, "loft")
                    .map_err(|reason| error(path, reason))?
                    .as_original();
                self.check_solid(&result, path)?;
                origins.register_uv_field(&result, Some(field));
                result
            }
            Shape::Revolve {
                profile,
                shape_2d,
                segments,
                sweep,
            } => {
                let resolved =
                    ashlar::resolve_revolve(profile, shape_2d.as_ref(), *segments, *sweep, path)
                        .map_err(|e| error(&e.path, e.reason))?;
                let rev = self
                    .revolve(&resolved, *segments, *sweep, path)?
                    .as_original();
                origins.register_uv_field(&rev, IntrinsicUvField::from_revolve(&resolved));
                rev
            }
            Shape::Grid {
                points,
                columns,
                uvs,
                back,
            } => {
                let field = grid_field(points, *columns, uvs, back, path)?;
                let result = surface_solid(&field, self.sharp_angle, "grid")
                    .map_err(|reason| error(path, reason))?
                    .as_original();
                self.check_solid(&result, path)?;
                origins.register_uv_field(&result, Some(field));
                result
            }
            Shape::Hull { points } => Manifold::hull_pts(points),
            Shape::SurfaceMesh { .. } | Shape::Facets { .. } => {
                return Err(error(
                    path,
                    "facets are a surface with no inside and cannot be cut, joined or deformed",
                ));
            }
            Shape::Difference { solid, cutters } => {
                self.evaluate_difference(path, solid, cutters, origins, role)?
            }
            Shape::Union { solids } => {
                let mut operands = Vec::with_capacity(solids.len());
                for (index, solid) in solids.iter().enumerate() {
                    operands.push(self.evaluate(
                        solid,
                        &format!("{path}.solids[{index}]"),
                        origins,
                        role,
                    )?);
                }
                let result = Manifold::batch_union(&operands);
                self.check_solid(&result, path)?;
                result
            }
            Shape::Intersection { solids } => {
                let mut operands = Vec::with_capacity(solids.len());
                for (index, solid) in solids.iter().enumerate() {
                    operands.push(self.evaluate(
                        solid,
                        &format!("{path}.solids[{index}]"),
                        origins,
                        role,
                    )?);
                }
                let result = Manifold::batch_boolean(&operands, OpType::Intersect);
                self.check_solid(&result, path)?;
                result
            }
            Shape::Array { solid, count, step } => {
                let source = self.evaluate(solid, &format!("{path}.solid"), origins, role)?;
                // Validation refuses a portal under an array, whose copies would
                // not share one rigid frame; this is the backend's backstop.
                if origins.portals.len() != first {
                    return Err(error(
                        path,
                        "a portal cannot sit under an array or a mirror",
                    ));
                }
                let mut copies = Vec::with_capacity(*count as usize);
                let mut placement = Pose::default();
                for _ in 0..*count {
                    copies.push(source.transform(&matrix(placement)));
                    placement = placement.compose(*step);
                }
                // Copies of one solid share an original ID, so a cutter inside
                // the source marks the cut faces of every copy at once.
                let result = match copies.len() {
                    1 => copies.remove(0),
                    _ => Manifold::batch_union(&copies),
                };
                self.check_solid(&result, path)?;
                result
            }
            Shape::Mirror { solid, plane } => {
                let source = self.evaluate(solid, &format!("{path}.solid"), origins, role)?;
                if origins.portals.len() != first {
                    return Err(error(
                        path,
                        "a portal cannot sit under an array or a mirror",
                    ));
                }
                let normal = plane.axis.unit();
                let to_plane = normal * plane.offset;
                // The kernel mirrors through the origin, and flips the winding
                // itself because the reflection has a negative determinant.
                let reflected = source
                    .translate(-to_plane.x, -to_plane.y, -to_plane.z)
                    .mirror(normal.to_array())
                    .translate(to_plane.x, to_plane.y, to_plane.z);
                self.check_solid(&reflected, path)?;
                // The kernel flips the winding for us, but it was the kernel's
                // own normals that needed the rebuild: a reflection leaves its
                // property association crossed, so normals calculated directly
                // on the result belong to the wrong faces. We derive normals
                // ourselves now, but the rebuild stays, because it keeps the
                // surface IDs the cut slots are matched against and the
                // cut-provenance tests were written against it.
                let result = Manifold::from_meshgl64(&reflected.to_meshgl64())
                    .map_err(|e| error(path, e))?;
                self.check_solid(&result, path)?;
                result
            }
            Shape::Deform {
                solid,
                deformer,
                max_edge,
            } => {
                let source = self.evaluate(solid, &format!("{path}.solid"), origins, role)?;
                if origins.portals.len() != first {
                    return Err(error(
                        path,
                        "a portal cannot sit under an array, mirror or deform",
                    ));
                }
                let refined = if *max_edge > 0.0 {
                    // Refining is allocated in full before any budget check
                    // can see it, so the result's size is bounded first. A
                    // refined triangle has edges no longer than `max_edge`,
                    // so it covers at most an equilateral triangle's area of
                    // that edge: the surface area over that is the fewest
                    // triangles refinement can give.
                    let fewest = source.surface_area() / (0.433 * max_edge * max_edge);
                    #[expect(
                        clippy::cast_precision_loss,
                        reason = "a triangle budget is far below 2^52"
                    )]
                    let budget = self.max_triangles as f64;
                    if fewest > budget {
                        return Err(error(
                            &format!("{path}.max_edge"),
                            format!(
                                "deform refinement to {max_edge} m would need at least \
                                 {fewest:.0} triangles, over the budget of {}",
                                self.max_triangles
                            ),
                        ));
                    }
                    let refined = source.refine_to_length(*max_edge);
                    self.check_solid(&refined, path)?;
                    refined
                } else {
                    source
                };
                let def = *deformer;
                let warped =
                    refined.warp(|x, y, z| def.apply_point(DVec3::new(x, y, z)).to_array());
                self.check_solid(&warped, path)?;
                warped
            }
            Shape::Sdf { field, edge } => sdf::solid(field, *edge, path)?,
            // `Shape` is non-exhaustive so the domain can grow a node before
            // every backend implements it; refusing by path beats a panic.
            other => return Err(error(path, format!("unsupported shape {other:?}"))),
        }
        .transform(&matrix(geometry.pose));
        self.check_solid(&solid, path)?;
        // A portal this subtree contributed is still in the child's frame, so it
        // gets the same pose the solid did. An ancestor transforms it again,
        // which is how each level of nesting composes.
        let pose = geometry.pose;
        for portal in &mut origins.portals[first..] {
            portal.corners = portal.corners.map(|corner| pose.transform_point(corner));
            portal.normal = pose.rotation * portal.normal;
        }
        if let Role::Cutter(k) = role
            && !matches!(geometry.shape, Shape::Difference { .. })
        {
            for id in solid.to_meshgl64().run_original_id() {
                origins.by_id.insert(id, FaceOrigin::Cutter(k));
            }
        }
        Ok(solid)
    }

    /// Union placed solids, answering the solid and the table that names an
    /// operand for every kernel original ID in it.
    ///
    /// This is the union half of [`mesh_group`](GeometryMesher::mesh_group),
    /// split out so a kept solid can be unioned once and then cut. Each operand
    /// is evaluated with its own `Origins`: a fresh evaluation builds fresh
    /// primitives, a fresh primitive gets a fresh original ID, and that is what
    /// makes an ID name exactly one operand.
    fn union_operands(
        &self,
        solids: &[PlacedGeometry<'_>],
    ) -> Result<
        (
            Manifold,
            BTreeMap<u32, FaceSource>,
            BTreeMap<u32, Arc<IntrinsicUvField>>,
        ),
        MeshError,
    > {
        let mut sources: BTreeMap<u32, FaceSource> = BTreeMap::new();
        let mut uv_fields: BTreeMap<u32, Arc<IntrinsicUvField>> = BTreeMap::new();
        let mut operands = Vec::with_capacity(solids.len());
        for (i, placed) in solids.iter().enumerate() {
            let operand_index = u32::try_from(i).map_err(|e| error(&format!("solids[{i}]"), e))?;
            let mut origins = Origins::default();
            let operand = self
                .evaluate(
                    placed.geometry,
                    &format!("solids[{i}]"),
                    &mut origins,
                    Role::Body,
                )?
                .transform(&matrix(placed.pose));
            for (uid, field) in origins.uv_fields {
                uv_fields.insert(uid, field);
            }
            for id in operand.to_meshgl64().run_original_id() {
                let source = FaceSource {
                    operand: operand_index,
                    origin: origins.by_id.get(&id).copied().unwrap_or_default(),
                };
                if sources
                    .get(&id)
                    .is_some_and(|seen| seen.operand != operand_index)
                {
                    return Err(error(
                        &format!("solids[{i}]"),
                        "kernel reused an original ID across operands",
                    ));
                }
                sources.insert(id, source);
            }
            operands.push(operand);
        }
        let result = match operands.len() {
            0 => Manifold::empty(),
            1 => operands.remove(0),
            _ => Manifold::batch_union(&operands),
        };
        self.check_solid(&result, "group")?;
        Ok((result, sources, uv_fields))
    }

    /// Finish a sweep or loft meshed directly, without the kernel. The kernel
    /// still has to accept the surface as a closed solid, as it would inside a
    /// boolean, so a surface that is only sound when meshed alone is refused
    /// here too.
    fn direct_surface(
        &self,
        mut mesh: TriangleMesh,
        pose: Pose,
        what: &str,
    ) -> Result<TriangleMesh, MeshError> {
        if mesh.triangle_count() > self.max_triangles {
            return Err(error("geometry", "solid exceeds triangle budget"));
        }
        if manifold_from_triangle_mesh(&mesh).is_none() {
            return Err(error(
                "geometry",
                format!("{what} surface is not a closed solid the kernel accepts"),
            ));
        }
        apply_pose_and_weld(&mut mesh, pose, self.weld_tolerance);
        Ok(mesh)
    }

    fn check_solid(&self, solid: &Manifold, path: &str) -> Result<(), MeshError> {
        solid.status().map_err(|e| error(path, e))?;
        if solid.num_tri() > self.max_triangles {
            return Err(error(path, "solid exceeds triangle budget"));
        }
        Ok(())
    }
}

impl GeometryMesher for ManifoldMesher {
    fn mesh(&self, geometry: &Geometry) -> Result<TriangleMesh, MeshError> {
        geometry.check().map_err(|e| error(&e.path, e.reason))?;
        if !self.sharp_angle.is_finite() || !(0.0..=180.0).contains(&self.sharp_angle) {
            return Err(error(
                "mesher.sharp_angle",
                "must be between 0 and 180 degrees",
            ));
        }
        if let Shape::Sweep {
            profile,
            shape_2d,
            path: spine,
            spine_3d,
            closed,
            scale_end,
            twist_degrees,
        } = &geometry.shape
        {
            let (resolved_profile, resolved_spine) = ashlar::resolve_sweep(
                profile,
                shape_2d.as_ref(),
                spine,
                spine_3d.as_ref(),
                *closed,
                *scale_end,
                *twist_degrees,
                "geometry",
            )
            .map_err(|e| error(&e.path, e.reason))?;
            let mesh = ashlar::sweep::tessellate_sweep(
                &resolved_profile,
                &resolved_spine,
                *closed,
                *scale_end,
                *twist_degrees,
                self.sharp_angle,
            )
            .map_err(|reason| error("geometry", reason))?;
            return self.direct_surface(mesh, geometry.pose, "sweep");
        }
        if let Shape::Loft { stations, closed } = &geometry.shape {
            let (_, _, mesh) = ashlar::loft::tessellate_loft(stations, *closed, self.sharp_angle)
                .map_err(|reason| error("geometry", reason))?;
            return self.direct_surface(mesh, geometry.pose, "loft");
        }
        if let Shape::Grid {
            points,
            columns,
            uvs,
            back,
        } = &geometry.shape
        {
            let field = grid_field(points, *columns, uvs, back, "geometry")?;
            let IntrinsicUvField::Grid(grid) = &field else {
                return Err(error("geometry", "grid has no surface of its own"));
            };
            let mesh = grid
                .tessellate(self.sharp_angle)
                .map_err(|reason| error("geometry", reason))?;
            return self.direct_surface(mesh, geometry.pose, "grid");
        }
        if let Shape::SurfaceMesh { mesh } = &geometry.shape {
            if mesh.triangle_count() > self.max_triangles {
                return Err(error("geometry", "surface exceeds triangle budget"));
            }
            let mut mesh = mesh.as_ref().clone();
            apply_pose_and_weld(&mut mesh, geometry.pose, self.weld_tolerance);
            return Ok(mesh);
        }
        if let Shape::Facets { quads } = &geometry.shape {
            // Open by design, so the kernel never sees them and the closed
            // check the other direct surfaces take does not apply.
            if quads.len() * 2 > self.max_triangles {
                return Err(error("geometry", "solid exceeds triangle budget"));
            }
            let mut mesh = facets(quads);
            apply_pose_and_weld(&mut mesh, geometry.pose, self.weld_tolerance);
            return Ok(mesh);
        }
        let mut origins = Origins::default();
        let solid = self.evaluate(geometry, "geometry", &mut origins, Role::Body)?;
        // Positions and run metadata only. The kernel's own normals decided an
        // edge at the sharp angle by floating-point noise, which is the bug the
        // tie in `ashlar::shade_normals` fixes, so they are not asked for.
        extract_solid(
            &solid,
            "geometry",
            |id| {
                Ok(FaceSource {
                    operand: 0,
                    origin: origins.by_id.get(&id).copied().unwrap_or_default(),
                })
            },
            &origins.uv_fields,
            true,
            self,
        )
    }

    fn portals(&self, geometry: &Geometry) -> Result<Vec<PortalShape>, MeshError> {
        geometry.check().map_err(|e| error(&e.path, e.reason))?;
        let mut origins = Origins::default();
        self.evaluate(geometry, "geometry", &mut origins, Role::Body)?;
        Ok(origins.portals)
    }

    fn mesh_group(&self, solids: &[PlacedGeometry<'_>]) -> Result<GroupMesh, MeshError> {
        if !self.sharp_angle.is_finite() || !(0.0..=180.0).contains(&self.sharp_angle) {
            return Err(error(
                "mesher.sharp_angle",
                "must be between 0 and 180 degrees",
            ));
        }
        for (i, placed) in solids.iter().enumerate() {
            placed
                .geometry
                .check()
                .map_err(|e| error(&format!("solids[{i}].{}", e.path), e.reason))?;
            check_pose(placed.pose, &format!("solids[{i}].pose"))?;
        }

        if solids.is_empty() {
            return Ok(GroupMesh::default());
        }
        let (result, sources, uv_fields) = self.union_operands(solids)?;
        let output = extract_group(&result, &sources, &uv_fields, self)?;
        Ok(GroupMesh::new(output))
    }
}

/// Two triangles a quad, each quad's corners its own vertices with its own
/// normal: a facet is flat and shares no edge it should be smoothed across.
fn facets(quads: &[[[f64; 3]; 4]]) -> TriangleMesh {
    let mut mesh = TriangleMesh::default();
    for quad in quads {
        let corners = quad.map(DVec3::from_array);
        let normal = (corners[2] - corners[0])
            .cross(corners[3] - corners[1])
            .normalize_or_zero();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the facet limit keeps four corners a quad well inside u32"
        )]
        let first = mesh.positions.len() as u32;
        for corner in corners {
            mesh.positions.push(corner);
            mesh.normals.push(normal);
            mesh.uvs.push([0.0, 0.0]);
        }
        mesh.indices
            .extend([first, first + 1, first + 2, first, first + 2, first + 3]);
        mesh.sources.extend([FaceSource::BODY; 2]);
    }
    mesh
}

fn apply_pose_and_weld(mesh: &mut TriangleMesh, pose: Pose, weld_tolerance: f64) {
    if pose != Pose::default() {
        for pos in &mut mesh.positions {
            *pos = pose.transform_point(*pos);
        }
        for normal in &mut mesh.normals {
            *normal = pose.rotation * *normal;
        }
    }
    mesh.weld(weld_tolerance);
}

fn manifold_from_triangle_mesh(mesh: &TriangleMesh) -> Option<Manifold> {
    if mesh.indices.is_empty() {
        return None;
    }
    let mut seen: std::collections::HashMap<[i64; 3], u64> =
        std::collections::HashMap::with_capacity(mesh.positions.len());
    let mut vert_props: Vec<f64> = Vec::with_capacity(mesh.positions.len() * 3);
    let mut tri_indices: Vec<u64> = Vec::with_capacity(mesh.indices.len());
    let quant = |v: f64| -> i64 {
        #[allow(clippy::cast_possible_truncation)]
        {
            (v * 1e8).round() as i64
        }
    };
    for [i0, i1, i2] in mesh.corners() {
        let mut tri = [0_u64; 3];
        for (k, src_idx) in [i0, i1, i2].into_iter().enumerate() {
            let p = mesh.positions[src_idx];
            if !p.is_finite() {
                return None;
            }
            let key = [quant(p.x), quant(p.y), quant(p.z)];
            let next_id = (vert_props.len() / 3) as u64;
            let mapped = *seen.entry(key).or_insert_with(|| {
                vert_props.extend_from_slice(&[p.x, p.y, p.z]);
                next_id
            });
            tri[k] = mapped;
        }
        if tri[0] == tri[1] || tri[1] == tri[2] || tri[2] == tri[0] {
            continue;
        }
        tri_indices.extend_from_slice(&tri);
    }
    if tri_indices.len() < 12 {
        return None;
    }
    let m = Manifold::from_mesh_f64(&vert_props, 3, &tri_indices).ok()?;
    (m.status().is_ok() && !m.is_empty()).then_some(m)
}

/// The solid a sweep or loft field was built from. The surface is the one the
/// field answers UVs for, so the faces that survive a boolean map back onto
/// it exactly. A surface the kernel will not take is an error: a stand-in
/// solid built some other way would be a different shape.
fn surface_solid(
    field: &IntrinsicUvField,
    sharp_angle: f64,
    what: &str,
) -> Result<Manifold, String> {
    let mesh = match field {
        IntrinsicUvField::Spine(surface) => surface.tessellate(sharp_angle)?,
        IntrinsicUvField::Grid(grid) => grid.tessellate(sharp_angle)?,
        IntrinsicUvField::Revolve { .. } => {
            return Err(format!("{what} has no surface of its own"));
        }
    };
    manifold_from_triangle_mesh(&mesh)
        .ok_or_else(|| format!("{what} surface is not a closed solid the kernel accepts"))
}

/// The UV field of a grid solid, refused by path when its front and back
/// cross: the kernel would take such a mesh and every boolean on it would go
/// wrong, so it is caught here instead.
fn grid_field(
    points: &[[f64; 3]],
    columns: u32,
    uvs: &[[f64; 2]],
    back: &ashlar::GridBack,
    path: &str,
) -> Result<IntrinsicUvField, MeshError> {
    let field = IntrinsicUvField::from_grid(points, columns as usize, uvs, back)
        .map_err(|reason| error(path, reason))?;
    if let IntrinsicUvField::Grid(grid) = &field
        && grid.crossing().is_some()
    {
        return Err(error(
            path,
            "the grid's front and back cross; drape it with more bend stiffness or a larger fold gap",
        ));
    }
    Ok(field)
}

fn signed_xz_area(ring: &[[f64; 2]]) -> f64 {
    let mut twice = 0.0;
    for i in 0..ring.len() {
        let [ax, az] = ring[i];
        let [bx, bz] = ring[(i + 1) % ring.len()];
        twice += ax * bz - bx * az;
    }
    twice * 0.5
}

fn extrusion_cap_bevel_cutter(
    outer: &[[f64; 2]],
    holes: &[Vec<[f64; 2]>],
    depth: f64,
    bevel: CapBevel,
    sharp_angle: f64,
) -> Result<Manifold, String> {
    let mut oriented_rings: Vec<Vec<[f64; 2]>> = Vec::with_capacity(1 + holes.len());
    let mut outer_ccw = outer.to_vec();
    if signed_xz_area(&outer_ccw) < 0.0 {
        outer_ccw.reverse();
    }
    oriented_rings.push(outer_ccw);
    for hole in holes {
        let mut hole_cw = hole.clone();
        if signed_xz_area(&hole_cw) > 0.0 {
            hole_cw.reverse();
        }
        oriented_rings.push(hole_cw);
    }

    let mut cutters = Vec::new();
    for (is_top, y) in [(true, depth), (false, 0.0)] {
        if (is_top && !bevel.top) || (!is_top && !bevel.bottom) {
            continue;
        }
        let cutter_prof = bevel.extrusion_cutter_profile(is_top);
        for ring in &oriented_rings {
            let spine: Vec<[f64; 3]> = ring.iter().map(|&[x, z]| [x, y, z]).collect();
            let cutter = ashlar::sweep::cap_bevel_cutter(&cutter_prof, &spine, sharp_angle)
                .map_err(|reason| format!("cap bevel cannot follow the outline: {reason}"))?;
            cutters.push(match cutter {
                CapBevelCutter::Surface(mesh) => manifold_from_triangle_mesh(&mesh)
                    .ok_or("cap bevel surface is not a closed solid the kernel accepts")?,
                CapBevelCutter::Pieces(pieces) => {
                    let hulls: Vec<Manifold> =
                        pieces.iter().map(|p| Manifold::hull_pts(p)).collect();
                    Manifold::batch_union(&hulls)
                }
            });
        }
    }
    Ok(match cutters.len() {
        0 => Manifold::empty(),
        1 => cutters.remove(0),
        _ => Manifold::batch_union(&cutters),
    })
}

/// Turn a group's solid and the ID table built while evaluating it into a mesh.
/// This is [`mesh`](GeometryMesher::mesh)'s extraction with a group's own source
/// lookup and its own policy for a degenerate triangle.
fn extract_group(
    solid: &Manifold,
    sources: &BTreeMap<u32, FaceSource>,
    uv_fields: &BTreeMap<u32, Arc<IntrinsicUvField>>,
    mesher: &ManifoldMesher,
) -> Result<TriangleMesh, MeshError> {
    extract_solid(
        solid,
        "group",
        |id| {
            sources
                .get(&id)
                .copied()
                .ok_or_else(|| error("group", "surface run names no operand"))
        },
        uv_fields,
        false,
        mesher,
    )
}

#[allow(
    clippy::too_many_lines,
    reason = "extracts kernel runs, inverse UV-field transforms, retriangulation and shading"
)]
fn extract_solid(
    solid: &Manifold,
    path: &str,
    source_of: impl Fn(u32) -> Result<FaceSource, MeshError>,
    uv_fields: &BTreeMap<u32, Arc<IntrinsicUvField>>,
    refuse_degenerate: bool,
    mesher: &ManifoldMesher,
) -> Result<TriangleMesh, MeshError> {
    let output = solid.to_meshgl64();
    let vertices = output.vert_properties();
    let stride = output.num_prop();
    let kernel_indices = output.tri_verts();
    let run_indices = output.run_index();
    let run_ids = output.run_original_id();
    let run_transforms = output.run_transform();
    if kernel_indices.is_empty() {
        return Ok(TriangleMesh::default());
    }
    if stride < 3 {
        return Err(error(path, "kernel omitted positions"));
    }
    let positions: Vec<DVec3> = vertices
        .chunks_exact(stride)
        .map(|v| DVec3::new(v[0], v[1], v[2]))
        .collect();
    let mut indices = Vec::with_capacity(kernel_indices.len());
    for &index in &kernel_indices {
        indices.push(u32::try_from(index).map_err(|e| error(path, e))?);
    }
    let mut uv_runs: Vec<(Arc<IntrinsicUvField>, DMat3, DVec3)> = Vec::new();
    let mut faces = vec![(FaceSource::default(), None); indices.len() / 3];
    for (run_idx, (range, id)) in run_indices.windows(2).zip(&run_ids).enumerate() {
        let start = usize::try_from(range[0] / 3).map_err(|e| error(path, e))?;
        let end = usize::try_from(range[1] / 3).map_err(|e| error(path, e))?;
        let source = source_of(*id)?;
        let uv_tag = if let Some(field) = uv_fields.get(id) {
            let (inv_lin, inv_trans) = if run_transforms.len() >= (run_idx + 1) * 12 {
                let t = &run_transforms[run_idx * 12..(run_idx + 1) * 12];
                let lin =
                    DMat3::from_cols_array(&[t[0], t[1], t[2], t[3], t[4], t[5], t[6], t[7], t[8]]);
                let trans = DVec3::new(t[9], t[10], t[11]);
                if lin.determinant().abs() > 1e-12 {
                    let inv = lin.inverse();
                    (inv, -(inv * trans))
                } else {
                    (DMat3::IDENTITY, DVec3::ZERO)
                }
            } else {
                (DMat3::IDENTITY, DVec3::ZERO)
            };
            let idx = uv_runs.len();
            uv_runs.push((Arc::clone(field), inv_lin, inv_trans));
            Some(idx)
        } else {
            None
        };
        faces
            .get_mut(start..end)
            .ok_or_else(|| error(path, "invalid surface run"))?
            .fill((source, uv_tag));
    }
    let mut kept_positions: Vec<DVec3> = Vec::new();
    let mut remap = vec![u32::MAX; positions.len()];
    let mut bucket_to_kept: std::collections::HashMap<[i64; 3], u32> =
        std::collections::HashMap::new();
    let snap_tol = (mesher.weld_tolerance.is_finite() && mesher.weld_tolerance > 0.0)
        .then_some(mesher.weld_tolerance);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "clamped within i64 range matching TriangleMesh::weld quantization"
    )]
    let bucket_of = |p: DVec3, tol: f64| -> [i64; 3] {
        p.to_array()
            .map(|v| (v / tol).round().clamp(-1e18, 1e18) as i64)
    };
    let mut kept_indices = Vec::with_capacity(indices.len());
    let mut kept_faces = Vec::with_capacity(faces.len());
    for (face, triangle) in indices.as_chunks::<3>().0.iter().enumerate() {
        let mut raw_points = [DVec3::ZERO; 3];
        let mut finite = true;
        for (corner, &index) in triangle.iter().enumerate() {
            let point = *positions
                .get(index as usize)
                .ok_or_else(|| error(path, "invalid kernel vertex index"))?;
            finite &= point.is_finite();
            raw_points[corner] = point;
        }
        if !finite {
            return Err(error(path, "non-finite or degenerate output triangle"));
        }
        if (raw_points[1] - raw_points[0])
            .cross(raw_points[2] - raw_points[0])
            .try_normalize()
            .is_none()
        {
            if refuse_degenerate {
                return Err(error(path, "non-finite or degenerate output triangle"));
            }
            continue;
        }
        let mut mapped = [0u32; 3];
        for (corner, &index) in triangle.iter().enumerate() {
            let slot = &mut remap[index as usize];
            if *slot == u32::MAX {
                let point = positions[index as usize];
                *slot = if let Some(tol) = snap_tol {
                    let b = bucket_of(point, tol);
                    if let Some(&existing) = bucket_to_kept.get(&b) {
                        existing
                    } else {
                        let next =
                            u32::try_from(kept_positions.len()).map_err(|e| error(path, e))?;
                        kept_positions.push(point);
                        bucket_to_kept.insert(b, next);
                        next
                    }
                } else {
                    let next = u32::try_from(kept_positions.len()).map_err(|e| error(path, e))?;
                    kept_positions.push(point);
                    next
                };
            }
            mapped[corner] = *slot;
        }
        if mapped[0] == mapped[1] || mapped[1] == mapped[2] || mapped[0] == mapped[2] {
            continue;
        }
        let snapped = mapped.map(|idx| kept_positions[idx as usize]);
        if (snapped[1] - snapped[0])
            .cross(snapped[2] - snapped[0])
            .try_normalize()
            .is_none()
        {
            continue;
        }
        kept_indices.extend_from_slice(&mapped);
        kept_faces.push(
            *faces
                .get(face)
                .ok_or_else(|| error(path, "invalid surface run"))?,
        );
    }
    if kept_indices.is_empty() {
        return Err(error(path, "non-finite or degenerate output triangle"));
    }
    // A sweep's or loft's UV is not affine across a flat face made of several
    // of its triangles (U is constant along each mitred ring), so merging and
    // retriangulating such a face would interpolate it differently from the
    // primitive meshed alone. Its triangles each get a tag of their own, which
    // keeps them out of the merge.
    let keyed: Vec<_> = kept_faces
        .iter()
        .enumerate()
        .map(|(index, &(source, uv_tag))| {
            let own = uv_tag
                .filter(|&run| {
                    matches!(
                        *uv_runs[run].0,
                        IntrinsicUvField::Spine(_) | IntrinsicUvField::Grid(_)
                    )
                })
                .map(|_| index);
            ((source, uv_tag), own)
        })
        .collect();
    let (kept_positions, kept_indices, keyed) =
        ashlar::retriangulate_coplanar(&kept_positions, &kept_indices, &keyed);
    let kept_faces: Vec<_> = keyed.into_iter().map(|(face, _)| face).collect();
    let normals = ashlar::shade_normals(&kept_positions, &kept_indices, mesher.sharp_angle)
        .ok_or_else(|| error(path, "non-finite or degenerate output triangle"))?;
    let mut mesh = TriangleMesh::default();
    for (face, triangle) in kept_indices.as_chunks::<3>().0.iter().enumerate() {
        let mut points = [DVec3::ZERO; 3];
        for (corner, &index) in triangle.iter().enumerate() {
            points[corner] = *kept_positions
                .get(index as usize)
                .ok_or_else(|| error(path, "invalid kernel vertex index"))?;
        }
        let (face_source, uv_tag) = *kept_faces
            .get(face)
            .ok_or_else(|| error(path, "invalid surface run"))?;
        let uvs = if let Some(run_idx) = uv_tag {
            let (field, inv_lin, inv_trans) = &uv_runs[run_idx];
            let local_pts = points.map(|p| *inv_lin * p + *inv_trans);
            field
                .project_local_triangle(local_pts)
                .or_else(|| ashlar::planar_uvs(points))
                .ok_or_else(|| error(path, "invalid surface UV frame"))?
        } else {
            ashlar::planar_uvs(points).ok_or_else(|| error(path, "invalid surface UV frame"))?
        };
        mesh.push_triangle(
            points,
            *normals
                .get(face)
                .ok_or_else(|| error(path, "invalid surface run"))?,
            uvs,
            face_source,
        );
    }
    mesh.weld(mesher.weld_tolerance);
    Ok(mesh)
}

/// Derive a convex proxy from an evaluated surface. Returns `None` for an empty
/// solid, which is what a fully subtracted element leaves behind.
fn collider(
    mesh: &TriangleMesh,
    collision: Collision,
    path: &str,
) -> Result<Option<ConvexSolid>, MeshError> {
    if mesh.positions.is_empty() {
        return Ok(None);
    }
    match collision {
        Collision::Bounds => {
            let mut min = glam::DVec3::splat(f64::INFINITY);
            let mut max = glam::DVec3::splat(f64::NEG_INFINITY);
            for point in &mesh.positions {
                min = min.min(*point);
                max = max.max(*point);
            }
            Ok(Some(ConvexSolid::from_bounds(min, max)))
        }
        Collision::Hull => {
            let points: Vec<[f64; 3]> = mesh.positions.iter().map(DVec3::to_array).collect();
            let hull = Manifold::hull_pts(&points);
            hull.status().map_err(|e| error(path, e))?;
            let surface = hull.to_meshgl64();
            let stride = surface.num_prop();
            let values = surface.vert_properties();
            let vertices = values
                .chunks_exact(stride)
                .map(|v| DVec3::new(v[0], v[1], v[2]))
                .collect();
            Ok(Some(ConvexSolid { vertices }))
        }
        // Non-exhaustive in the domain: an unknown declaration is not a silent
        // absence of collision.
        Collision::None => Ok(None),
        other => Err(error(path, format!("unsupported collision {other:?}"))),
    }
}

/// Evaluate used definitions once, retaining element-level error locations.
///
/// The result is the building as level zero draws it, so a
/// [stand-in](ashlar::StandIn) is left out, whether it is an element or every
/// element of a part a stand-in instance places; [`bake`] meshes it at the
/// levels it is drawn at.
pub fn mesh_building(
    building: &Building,
    mesher: &dyn GeometryMesher,
) -> Result<MeshedBuilding, MeshError> {
    let weld_tolerance = ashlar::WELD_TOLERANCE;
    let merging = !building.merge_groups().is_empty();
    let (parts, part_colliders, part_portals) =
        mesh_parts(building, mesher, merging, weld_tolerance)?;
    let groups = if merging {
        mesh_groups(building, mesher, weld_tolerance)?
    } else {
        Vec::new()
    };
    Ok(MeshedBuilding {
        building: building.clone(),
        parts,
        part_colliders,
        part_portals,
        groups,
    })
}

/// What the per-part half of meshing a building answers: element batches,
/// collision proxies and portals, all keyed by part id.
type PartsOutput = (
    BTreeMap<String, Vec<ElementMesh>>,
    BTreeMap<String, Vec<ElementCollider>>,
    BTreeMap<String, Vec<(String, PortalShape)>>,
);

/// Evaluate every used part's elements: the standalone (or unmerged) batches
/// that are drawn from `parts`, the collision proxies, and the portals.
///
/// A merged element is still evaluated here because its collision proxy is the
/// mesh it would have been drawn as; whether its batches are kept is the
/// `merging` flag's business.
fn mesh_parts(
    building: &Building,
    mesher: &dyn GeometryMesher,
    merging: bool,
    weld_tolerance: f64,
) -> Result<PartsOutput, MeshError> {
    let mut parts = BTreeMap::new();
    let mut part_colliders: BTreeMap<String, Vec<ElementCollider>> = BTreeMap::new();
    let mut part_portals: BTreeMap<String, Vec<(String, PortalShape)>> = BTreeMap::new();
    for part in &building.recipe().parts {
        // Level zero never draws a stand-in, and every placement of a part a
        // stand-in places is one.
        if !building
            .recipe()
            .instances
            .iter()
            .any(|i| i.part == part.id && i.stand_in.is_none())
        {
            continue;
        }
        let mut elements = Vec::new();
        for element in part.elements.iter().filter(|e| e.stand_in.is_none()) {
            let mesh = mesh_element(&part.id, element, mesher, weld_tolerance)?;
            if element.collision != Collision::None
                && let Some(solid) = collider(
                    &mesh,
                    element.collision,
                    &format!("parts[{}].elements[{}]", part.id, element.id),
                )?
            {
                part_colliders
                    .entry(part.id.clone())
                    .or_default()
                    .push(ElementCollider {
                        id: element.id.clone(),
                        solid,
                    });
            }
            // An element with no portal cutter is not handed to the mesher
            // again: a portal costs a solid evaluation only when one is marked.
            if element
                .geometry
                .cutters()
                .iter()
                .any(|cutter| cutter.portal.is_some())
            {
                let shapes = mesher.portals(&element.geometry).map_err(|e| {
                    error(
                        &format!("parts[{}].elements[{}].{}", part.id, element.id, e.path),
                        e.reason,
                    )
                })?;
                part_portals
                    .entry(part.id.clone())
                    .or_default()
                    .extend(shapes.into_iter().map(|shape| (element.id.clone(), shape)));
            }
            // A merged element is drawn from its group rather than here, but it
            // was evaluated above because its collision proxy is this mesh.
            if !merging || element.standalone {
                elements.extend(batches(element, mesh, weld_tolerance));
            }
        }
        parts.insert(part.id.clone(), elements);
    }
    Ok((parts, part_colliders, part_portals))
}

/// One element's surface, projected into its UV mode and checked: the part of
/// meshing a part that does not depend on what else the part declares.
fn mesh_element(
    part: &str,
    element: &Element,
    mesher: &dyn GeometryMesher,
    weld_tolerance: f64,
) -> Result<TriangleMesh, MeshError> {
    let mut mesh = mesher.mesh(&element.geometry).map_err(|e| {
        error(
            &format!("parts[{part}].elements[{}].{}", element.id, e.path),
            e.reason,
        )
    })?;
    let mut touched_uvs = false;
    if !mesh.positions.is_empty() && element.uv != UvMode::Intrinsic {
        if !mesh.project_uvs(element.uv) {
            return Err(error(
                &format!("parts[{part}].elements[{}]", element.id),
                "surface cannot be projected under this UV mode",
            ));
        }
        touched_uvs = true;
    } else if element.uv == UvMode::Intrinsic && !mesh.project_uvs(UvMode::Intrinsic) {
        return Err(error(
            &format!("parts[{part}].elements[{}]", element.id),
            "surface cannot be projected under this UV mode",
        ));
    }
    if !element.uv_transform.is_identity() {
        mesh.transform_uvs(element.uv_transform);
        touched_uvs = true;
    }
    if touched_uvs {
        // Projecting splits every vertex, and a new UV seam or transform is not
        // always where the old one was.
        mesh.weld(weld_tolerance);
    }
    if !mesh.is_consistent() {
        return Err(error(
            &element.id,
            "mesher returned inconsistent surface metadata",
        ));
    }
    Ok(mesh)
}

/// Union each merge group once in building space and split its surface into
/// batches that share a binding. One entry per group, in the order
/// [`Building::merge_groups`] gives.
fn mesh_groups(
    building: &Building,
    mesher: &dyn GeometryMesher,
    weld_tolerance: f64,
) -> Result<Vec<MergedGroup>, MeshError> {
    let mut groups = Vec::new();
    for group in building.merge_groups() {
        let path = format!("groups[{}]", group.id);
        let solids: Vec<PlacedGeometry<'_>> = group
            .members
            .iter()
            .map(|(instance, element)| PlacedGeometry {
                geometry: &element.geometry,
                pose: instance.pose,
            })
            .collect();
        let mesh = mesher
            .mesh_group(&solids)
            .map_err(|e| error(&format!("{path}.{}", e.path), e.reason))?
            .mesh;
        groups.push(assemble_group(
            building,
            &group,
            &mesh,
            weld_tolerance,
            &path,
        )?);
    }
    Ok(groups)
}

/// Everything one group's evaluated surface becomes: batches split by binding
/// and side, and building-space bounds.
fn assemble_group(
    building: &Building,
    group: &GroupMembers<'_>,
    mesh: &TriangleMesh,
    weld_tolerance: f64,
    path: &str,
) -> Result<MergedGroup, MeshError> {
    let batches = group_batches(building, group, mesh, weld_tolerance, path)?;
    Ok(MergedGroup {
        id: group.id.to_owned(),
        storey: group.storey,
        operands: group
            .members
            .iter()
            .map(|(instance, element)| Operand {
                instance: instance.id.clone(),
                element: element.id.clone(),
            })
            .collect(),
        batches,
        bounds: bounds_of(&mesh.positions),
    })
}

/// The binding, side and zone each source of a group's surface resolves to.
struct Resolved<'a> {
    uv: UvMode,
    uv_transform: UvTransform,
    pose: Pose,
    binding: &'a Binding,
    side: Side,
    zone: ashlar::ZoneId,
}

/// Resolve each distinct source once. An operand names the placed element and
/// the slot rule is the element's own.
fn resolve_sources<'a>(
    building: &'a Building,
    group: &GroupMembers<'_>,
    mesh: &TriangleMesh,
    path: &str,
) -> Result<BTreeMap<FaceSource, Resolved<'a>>, MeshError> {
    let mut resolved: BTreeMap<FaceSource, Resolved<'a>> = BTreeMap::new();
    for source in &mesh.sources {
        if resolved.contains_key(source) {
            continue;
        }
        let (instance, element) = group
            .members
            .get(source.operand as usize)
            .ok_or_else(|| error(path, "mesher named an operand the group does not have"))?;
        let slot = element.slot_for(source.origin);
        let binding = building.binding(&instance.id, slot).ok_or_else(|| {
            error(
                path,
                format!("no binding for slot {slot:?} on instance {:?}", instance.id),
            )
        })?;
        resolved.insert(
            *source,
            Resolved {
                uv: element.uv,
                uv_transform: element.uv_transform,
                pose: instance.pose,
                binding,
                side: element.side,
                zone: element.zone.clone(),
            },
        );
    }
    Ok(resolved)
}

/// Split a group's evaluated surface into drawable batches, one per binding,
/// side and zone, resolving each face from where it came from (including
/// directional [`ashlar::FaceSlots`] in the operand's part-local frame).
fn group_batches(
    building: &Building,
    group: &GroupMembers<'_>,
    mesh: &TriangleMesh,
    weld_tolerance: f64,
    path: &str,
) -> Result<Vec<GroupBatch>, MeshError> {
    let resolved = resolve_sources(building, group, mesh, path)?;
    let mut batches: BTreeMap<(&Binding, Side, ashlar::ZoneId), TriangleMesh> = BTreeMap::new();
    for (face, corners) in mesh.corners().enumerate() {
        let source = mesh.sources[face];
        let points = corners.map(|index| mesh.positions[index]);
        let source_uvs = corners.map(|index| mesh.uvs[index]);
        // A face with no area has no surface frame, and one sliver must not
        // cost the group. A sound face that cannot be projected is a real
        // error: the projection itself is wrong.
        let face_normal = (points[1] - points[0])
            .cross(points[2] - points[0])
            .try_normalize();
        let entry = resolved
            .get(&source)
            .ok_or_else(|| error(path, "mesher named an operand the group does not have"))?;
        let Some(mut uvs) = group_uvs(entry.uv, entry.pose, points, source_uvs) else {
            if face_normal.is_none() {
                continue;
            }
            return Err(error(path, "surface cannot be projected in building space"));
        };
        if !entry.uv_transform.is_identity() {
            uvs = uvs.map(|uv| entry.uv_transform.apply(uv));
        }
        let (binding, side, zone) = if let Some(n) = face_normal
            && let Some((instance, element)) = group.members.get(source.operand as usize)
            && element.face_slots.is_some()
        {
            let local_n = instance.pose.rotation.inverse() * n;
            let (slot, side, zone) = element.resolve_face_zone(source.origin, local_n);
            let binding = building.binding(&instance.id, slot).ok_or_else(|| {
                error(
                    path,
                    format!("no binding for slot {slot:?} on instance {:?}", instance.id),
                )
            })?;
            (binding, side, zone)
        } else {
            (entry.binding, entry.side, entry.zone.clone())
        };
        batches
            .entry((binding, side, zone))
            .or_default()
            .push_triangle(
                points,
                corners.map(|index| mesh.normals[index]),
                uvs,
                source,
            );
    }
    Ok(batches
        .into_iter()
        .map(|((binding, side, zone), mut batch)| {
            batch.weld(weld_tolerance);
            GroupBatch {
                binding: binding.clone(),
                side,
                zone,
                mesh: batch,
            }
        })
        .collect())
}

/// The axis-aligned bounds of a surface, or `None` when it has no positions.
fn bounds_of(positions: &[DVec3]) -> Option<[DVec3; 2]> {
    let mut min = DVec3::splat(f64::INFINITY);
    let mut max = DVec3::splat(f64::NEG_INFINITY);
    for point in positions {
        min = min.min(*point);
        max = max.max(*point);
    }
    (!positions.is_empty()).then_some([min, max])
}

/// Project one building-space face under the element's own UV mode. `Planar`
/// and `Box` both become the building-frame box mapping, `Triplanar` uses
/// un-mirrored world-axis mapping, `Slope` lays courses level in the building
/// frame (an arm of its own, or the fallback would turn it into `Box`),
/// `Intrinsic` / `TrimBand` preserve the
/// kernel-tracked intrinsic coordinates `source_uvs`, and a cylinder wraps
/// about its own axis reached through the inverse of the pose that placed it.
fn group_uvs(
    uv: UvMode,
    pose: Pose,
    points: [DVec3; 3],
    source_uvs: [[f64; 2]; 3],
) -> Option<[[f64; 2]; 3]> {
    match uv {
        UvMode::Intrinsic => source_uvs
            .iter()
            .flatten()
            .all(|v| v.is_finite())
            .then_some(source_uvs),
        UvMode::Cylindrical { axis } => {
            let local = points.map(|point| pose.inverse().transform_point(point));
            ashlar::cylindrical_uvs(local, axis)
        }
        UvMode::Triplanar => ashlar::triplanar_uvs(points),
        UvMode::Slope => ashlar::slope_uvs(points),
        UvMode::TrimBand {
            v_min,
            v_max,
            u_scale,
        } => ashlar::loft::map_trim_band(source_uvs, v_min, v_max, u_scale),
        // `Planar`, `Box`, and any future `UvMode` fall back to the box mapping
        // rather than refusing the whole building.
        _ => ashlar::box_uvs(points),
    }
}

/// Split one element's evaluated surface into drawable batches, one per
/// resolved `(slot, side)` pair. With nothing to tell faces apart it stays a
/// single batch, cut faces and all.
fn batches(element: &Element, mesh: TriangleMesh, weld_tolerance: f64) -> Vec<ElementMesh> {
    let cutters = element.geometry.cutters();
    // Nothing can separate this element's faces into slots, sides or zones, so
    // it stays one batch even when a cutter marked some of its faces.
    if element.face_slots.is_none()
        && element.cut_material_slot.is_none()
        && cutters.iter().all(|cutter| cutter.cut_slot.is_none())
    {
        return vec![ElementMesh {
            id: element.id.clone(),
            material_slot: element.material_slot.clone(),
            is_cut: false,
            side: element.side,
            zone: element.zone.clone(),
            mesh,
        }];
    }
    let mut ordered_keys: Vec<(String, Side, ashlar::ZoneId)> = Vec::new();
    let mut buckets: Vec<TriangleMesh> = Vec::new();
    for (face, corners) in mesh.corners().enumerate() {
        let pts = corners.map(|i| mesh.positions[i]);
        let normal = (pts[1] - pts[0]).cross(pts[2] - pts[0]).normalize_or_zero();
        let (slot, side, zone) = element.resolve_face_zone(mesh.sources[face].origin, normal);
        let idx = if let Some(idx) = ordered_keys
            .iter()
            .position(|(s, sd, z)| s == slot && *sd == side && *z == zone)
        {
            idx
        } else {
            ordered_keys.push((slot.to_owned(), side, zone));
            buckets.push(TriangleMesh::default());
            ordered_keys.len() - 1
        };
        buckets[idx].push_triangle(
            pts,
            corners.map(|i| mesh.normals[i]),
            corners.map(|i| mesh.uvs[i]),
            mesh.sources[face],
        );
    }

    let mut result = Vec::with_capacity(buckets.len());
    for ((slot, side, zone), mut batch) in ordered_keys.into_iter().zip(buckets) {
        if batch.positions.is_empty() {
            continue;
        }
        batch.weld(weld_tolerance);
        result.push(ElementMesh {
            id: element.id.clone(),
            material_slot: slot,
            is_cut: batch.sources.iter().all(|source| source.is_cut()),
            side,
            zone,
            mesh: batch,
        });
    }
    result
}

// The convex hull of 24 inset corner points gives twelve planar edge chamfers
// and eight triangular corner chamfers, retaining the authored box bounds.
fn chamfered_box(size: [f64; 3], bevel: f64) -> Manifold {
    let mut points = Vec::with_capacity(24);
    for x in [false, true] {
        for y in [false, true] {
            for z in [false, true] {
                for axis in 0..3 {
                    let inset: [f64; 3] =
                        std::array::from_fn(|i| if i == axis { 0.0 } else { bevel });
                    points.push(std::array::from_fn(|i| {
                        if [x, y, z][i] {
                            size[i] - inset[i]
                        } else {
                            inset[i]
                        }
                    }));
                }
            }
        }
    }
    Manifold::hull_pts(&points)
}
