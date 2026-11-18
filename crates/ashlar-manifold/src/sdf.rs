//! Sculpted solids: an [`ashlar::Sdf`] meshed by the kernel's own level set.

use ashlar::{MeshError, Sdf};
use glam::DVec3;
use manifold_csg::Manifold;

use super::error;

/// The kernel solid of `field` at `edge`.
///
/// Manifold's sequential level set samples the field over
/// [`ashlar::sdf::mesh_bounds`], the same box validation counted the lattice
/// over, and snaps the lattice to the zero set at a vertex tolerance of
/// `edge / 50`. The field is negated on the way in: ashlar counts negative as
/// inside and the kernel counts positive. It is the sequential mesher and not
/// the parallel one because the same field must give the same triangles every
/// time. The result is made an original so its faces carry an ID of their own,
/// as every other primitive's do; that ID is how a sculpt used as a cutter
/// marks the faces it cuts.
///
/// `edge` is the lattice spacing, which bounds the longest triangle edge. The
/// mean edge is well under it: a sculpt comes out at about `5.3 * area /
/// edge²` triangles.
///
/// The level set can leave a triangle collapsed to zero area, two of its
/// corners on one point, at one lattice and not the next, and a solid meshed
/// alone refuses a zero-area triangle. So the result is simplified at zero
/// tolerance, which collapses only edges under the kernel's own epsilon
/// (under a picometre): the collapsed triangles go, every other triangle and
/// the solid's tolerance stay as the level set left them. A coarser
/// `simplify` would raise the tolerance, and every boolean after it would
/// inherit the looser one.
pub(crate) fn solid(field: &Sdf, edge: f64, path: &str) -> Result<Manifold, MeshError> {
    let [lo, hi] = ashlar::sdf::mesh_bounds(field, edge)
        .ok_or_else(|| error(path, "sdf field has no inside"))?;
    let solid = Manifold::from_sdf_seq(
        |x, y, z| -field.eval(DVec3::new(x, y, z)),
        (lo.to_array(), hi.to_array()),
        edge,
        0.0,
        edge / 50.0,
    );
    solid.status().map_err(|e| error(path, e))?;
    if solid.is_empty() {
        return Err(error(path, "sdf field has no inside within its bounds"));
    }
    Ok(solid.simplify(0.0).as_original())
}
