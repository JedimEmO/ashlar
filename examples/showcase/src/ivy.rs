//! Ivy grown over the showcase's buildings.
//!
//! Ivy is grown over a building that is already meshed, so it follows the
//! faces the kernel made rather than the recipe's expressions, and it keeps
//! out of every portal and room the meshed building declares. The result is
//! a prop in the building's own frame; place it at the identity.

use ashlar::glam::DVec3;
use ashlar::prop::Prop;
use ashlar::{MeshedBuilding, ValidationError};
use ashlar_organic::{IvyHost, IvySpec, grow_ivy};

/// Four more roots for the keep, beyond [`crate::keep::ivy_roots`]'s three:
/// two on the front face right of the gate porch, short of the stair turret,
/// and two on the east face behind it, each 8 cm in front of the battered
/// plinth's foot as the others are. In the keep's frame its front plinth's
/// foot is at `z` -0.92 and its east plinth's at `x` 8.32.
pub const KEEP_MORE_ROOTS: [[f64; 3]; 4] = [
    [4.6, 0.05, -1.0],
    [5.9, 0.05, -1.0],
    [8.4, 0.05, 2.4],
    [8.4, 0.05, 4.6],
];

/// The keep's ivy: roots from [`crate::keep::ivy_roots`] and
/// [`KEEP_MORE_ROOTS`], seed 7, `reach` 8.5, `max_height` 6.6 (under the
/// corbels), `max_stem_metres` 90, stems in `library:tree-bark` and leaves in
/// `showcase:ivy-leaves`.
#[must_use]
pub fn keep_ivy_spec() -> IvySpec {
    let mut roots = crate::keep::ivy_roots();
    roots.extend(KEEP_MORE_ROOTS);
    let mut spec = IvySpec::climbing("showcase:keep-ivy", 7, roots);
    spec.reach = 8.5;
    spec.max_height = 6.6;
    spec.max_stem_metres = 90.0;
    spec.stem_material = "library:tree-bark".into();
    spec.leaf_material = "showcase:ivy-leaves".into();
    spec
}

/// `grow_ivy(&keep_ivy_spec(), &IvyHost::from_meshed(meshed))`: ivy over the
/// meshed carved keep, or over the plain one.
///
/// # Errors
///
/// What [`grow_ivy`] refuses; for this spec over the keep, nothing.
pub fn keep_ivy(meshed: &MeshedBuilding) -> Result<Prop, ValidationError> {
    grow_ivy(&keep_ivy_spec(), &IvyHost::from_meshed(meshed))
}

/// `count` roots along the host's minimum-Z face, for growing ivy over a
/// building that has no roots of its own.
///
/// For x at `(i + 1) / (count + 1)` of the host's X span, a ray runs along
/// +Z 5 cm above the host's lowest point, from 2 m in front of its bounds.
/// Each root stands 5 cm in front of the face its ray meets, at the ray's
/// height. A ray that meets nothing gives no root. The ray runs at the
/// root's own height so that a plinth standing proud of the wall above it
/// is the face met; a ray higher up passes over the plinth to the wall, and
/// its root lands inside the plinth.
#[must_use]
pub fn front_roots(host: &IvyHost, count: usize) -> Vec<[f64; 3]> {
    let [min, max] = host.bounds();
    let reach = max.z - min.z + 4.0;
    (0..count)
        .filter_map(|i| {
            #[expect(clippy::cast_precision_loss, reason = "a handful of roots")]
            let t = (i + 1) as f64 / (count + 1) as f64;
            let x = min.x + (max.x - min.x) * t;
            let origin = DVec3::new(x, min.y + 0.05, min.z - 2.0);
            host.hit(origin, DVec3::Z, reach)
                .map(|(distance, _)| [x, origin.y, origin.z + distance - 0.05])
        })
        .collect()
}
