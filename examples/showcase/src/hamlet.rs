//! Stone arch bridge with triangular cutwaters and the flagship `river-hamlet`
//! valley diorama uniting [`crate::keep`], [`crate::cottage`], meandering
//! physical river water, cobblestone country lanes, shoreline reeds, birches,
//! oaks, and mossy river boulders.

use std::collections::BTreeSet;

use ashlar::glam::{DQuat, DVec3};
use ashlar::prop::Prop;
use ashlar::{
    ArchStyle, Binding, Building, BuildingRecipe, CapBevel, Collision, Element, Geometry, Instance,
    LoftStation, MergeGroup, ParamValue, Part, Pose, Profile2D, Room, UvMode, ValidationError,
};
use ashlar_organic::{
    DeadwoodSpec, RockSpec, TreeSpec, generate_deadwood, generate_rock, generate_tree,
};
use ashlar_terrain::{BuildingPad, PathSpline, RiverSpline, TerrainSpec, generate_terrain};

// The stone bridge, in metres. X runs along the bridge, Z across it, Y up.
// The road is at Y = 0 where it leaves the bridge at X = ±BRIDGE_END, so a
// scene places the bridge at the height of the road on its banks.

/// Half the length of the bridge, wing walls aside: the road leaves it at
/// `X = ±BRIDGE_END`, at `Y = 0`.
pub const BRIDGE_END: f64 = 9.0;
/// How far below the road at the bridge ends a scene should keep the river's
/// surface: the arches spring 0.30 m above it.
pub const BRIDGE_WATER_DROP: f64 = 1.75;
/// Outer faces of the spandrel walls: 4.5 m overall.
const HALF_W: f64 = 2.25;
/// Parapet thickness; 3.7 m of road between the parapets.
const PARAPET_T: f64 = 0.40;
const ROAD_HALF: f64 = HALF_W - PARAPET_T;
/// Clear span and rise of each segmental arch (rise about a quarter of the span).
const SPAN: f64 = 4.6;
const RISE: f64 = 1.25;
/// The river pier, 1.4 m thick (about 0.3 of the span).
const PIER_T: f64 = 1.4;
const ARCH_X: f64 = PIER_T * 0.5 + SPAN * 0.5;
const SPRING_Y: f64 = -1.45;
/// Foundations, below the river bed.
const FOUND_Y: f64 = -3.7;
/// Depth of the voussoir ring, and the number of voussoirs in it (odd, so a
/// keystone sits on the crown).
const RING: f64 = 0.42;
const VOUSSOIRS: u32 = 17;
/// The road rises 0.70 m to a crown over the pier, flat for 1.5 m either side.
const CROWN: f64 = 0.70;
const FLAT: f64 = 1.5;
/// Paving and fill between the spandrel walls' top and the road.
const DECK_T: f64 = 0.30;
/// Parapet top above the road, under a 0.16 m saddleback coping: 1.0 m in all.
const PARAPET_H: f64 = 0.84;
/// The cutwaters rise 0.55 m above the springing before their caps.
const CUTWATER_TOP: f64 = SPRING_Y + 0.55;
const CUTWATER_NOSE: f64 = 1.2;
/// Coping stones 0.9 m long, nineteen to a parapet.
const COPING_BLOCKS: u32 = 19;
const COPING_END: f64 = BRIDGE_END - 0.45;
/// The end newels stand over the last 0.58 m of each parapet.
const NEWEL_X: [f64; 2] = [BRIDGE_END - 0.60, BRIDGE_END - 0.02];
/// Wing walls splay 30 degrees out from each end for 2.6 m.
const WING_LEN: f64 = 2.6;
const WING_T: f64 = 0.45;

/// Height of the road crown over the bridge at `x`: flat over the pier, then
/// an S-curve down to `0` at the ends (steepest grade 14 %).
fn road_y(x: f64) -> f64 {
    let u = ((x.abs() - FLAT) / (BRIDGE_END - FLAT)).clamp(0.0, 1.0);
    CROWN * (1.0 - u * u * (3.0 - 2.0 * u))
}

/// `n + 1` evenly spaced values from `from` to `to`.
fn stations(from: f64, to: f64, n: u32) -> Vec<f64> {
    (0..=n)
        .map(|i| from + (to - from) * f64::from(i) / f64::from(n))
        .collect()
}

/// Drop the points of a closed polygon that lie on the line through their
/// neighbours, which an extrusion refuses.
fn drop_collinear(points: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    let n = points.len();
    let keep: Vec<bool> = (0..n)
        .map(|i| {
            let a = points[(i + n - 1) % n];
            let b = points[i];
            let c = points[(i + 1) % n];
            let cross = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
            cross.abs() > 1e-9
        })
        .collect();
    points
        .into_iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then_some(p))
        .collect()
}

/// Extrude a 2D `(x, y)` side-elevation polygon across `z in [z_min, z_max]`.
fn extrude_along_z(profile_xy: &[[f64; 2]], z_min: f64, z_max: f64) -> Geometry {
    let depth = (z_max - z_min).max(0.02);
    let pts_xz: Vec<[f64; 2]> = drop_collinear(profile_xy.to_vec())
        .into_iter()
        .map(|[x, y]| [x, -y])
        .collect();
    Geometry::extrude(pts_xz, depth).placed(
        Pose::at([0.0, 0.0, z_min]).rotated(DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2)),
    )
}

/// A convex six-faced stone with every edge chamfered by `bevel`: the hull of
/// each corner pulled in along two of its three edges. `corners` are a quad
/// and the quad opposite it, `i` facing `i + 4`.
fn dressed_stone(corners: [DVec3; 8], bevel: f64) -> Geometry {
    let mut points = Vec::with_capacity(24);
    for i in 0..8 {
        let base = i / 4 * 4;
        let ring = i % 4;
        let neighbours = [
            corners[base + (ring + 1) % 4],
            corners[base + (ring + 3) % 4],
            corners[(i + 4) % 8],
        ];
        let p = corners[i];
        let dirs = neighbours.map(|q| (q - p).normalize());
        for (a, b) in [(0, 1), (0, 2), (1, 2)] {
            points.push((p + (dirs[a] + dirs[b]) * bevel).to_array());
        }
    }
    Geometry::hull(points)
}

/// One saddleback coping stone (vertical sides 0.10 m, ridge 0.16 m) laid
/// from `a` to `b`, the bottom-centre points of its ends, `width` across
/// `side` (a horizontal unit vector), its ends chamfered by `bevel`.
fn coping_stone(a: DVec3, b: DVec3, side: DVec3, width: f64, bevel: f64) -> Geometry {
    let along = (b - a).normalize();
    let section = |at: DVec3, inset: f64| {
        let half = width * 0.5 - inset;
        [
            at + side * half + DVec3::Y * inset,
            at - side * half + DVec3::Y * inset,
            at - side * half + DVec3::Y * 0.10,
            at + DVec3::Y * (0.16 - inset),
            at + side * half + DVec3::Y * 0.10,
        ]
    };
    let mut points = Vec::with_capacity(20);
    points.extend(section(a, bevel));
    points.extend(section(a + along * bevel, 0.0));
    points.extend(section(b - along * bevel, 0.0));
    points.extend(section(b, bevel));
    Geometry::hull(points.into_iter().map(|p| p.to_array()))
}

/// The voussoirs of one arch ring on one face, keystone on the crown. The
/// ring stands 25 mm proud of the spandrel face (`z_face`, outward
/// `outward`) and 20 mm below the soffit, so it reads as dressed stone laid
/// round the barrel.
fn voussoir_ring(arch_x: f64, z_face: f64, outward: f64) -> Vec<Geometry> {
    let radius = (RISE * RISE + SPAN * SPAN * 0.25) / (2.0 * RISE);
    let centre_y = SPRING_Y + RISE - radius;
    let a_right = (SPRING_Y - centre_y).atan2(SPAN * 0.5);
    let a_left = std::f64::consts::PI - a_right;
    let gap = 0.0006;
    let inner = radius - 0.02;
    (0..VOUSSOIRS)
        .map(|k| {
            let a0 = a_right + (a_left - a_right) * f64::from(k) / f64::from(VOUSSOIRS) + gap;
            let a1 = a_right + (a_left - a_right) * f64::from(k + 1) / f64::from(VOUSSOIRS) - gap;
            let key = k == VOUSSOIRS / 2;
            let outer = radius + RING + if key { 0.07 } else { 0.0 };
            let proud = if key { 0.045 } else { 0.025 };
            let front = z_face + outward * proud;
            let back = z_face - outward * 0.35;
            let at = |r: f64, a: f64, z: f64| {
                DVec3::new(arch_x + r * a.cos(), centre_y + r * a.sin(), z)
            };
            dressed_stone(
                [
                    at(inner, a0, front),
                    at(inner, a1, front),
                    at(outer, a1, front),
                    at(outer, a0, front),
                    at(inner, a0, back),
                    at(inner, a1, back),
                    at(outer, a1, back),
                    at(outer, a0, back),
                ],
                0.016,
            )
        })
        .collect()
}

/// A wing wall from `(end_x, z_side)` splaying 30 degrees out from the
/// bridge, its top falling from the parapet to just above the road, so it
/// retains the approach embankment. Returns the wall and its coping.
fn wing_wall(end_sign: f64, side_sign: f64) -> (Geometry, Vec<Geometry>) {
    let splay = 30_f64.to_radians();
    let start = DVec3::new(end_sign * (BRIDGE_END - 0.35), 0.0, side_sign * HALF_W);
    let dir = DVec3::new(end_sign * splay.cos(), 0.0, side_sign * splay.sin());
    let yaw = (-dir.z).atan2(dir.x);
    let rotation = DQuat::from_rotation_y(yaw);
    let local_z = rotation * DVec3::Z;
    // The inner face runs from the corner; the wall stands outside the road.
    let (z0, z1) = if local_z.z * side_sign > 0.0 {
        (0.0, WING_T)
    } else {
        (-WING_T, 0.0)
    };
    let top = [PARAPET_H, 0.15];
    let elevation = [
        [0.0, FOUND_Y],
        [WING_LEN, FOUND_Y],
        [WING_LEN, top[1]],
        [0.0, top[0]],
    ];
    let wall = extrude_along_z(&elevation, z0, z1);
    let frame = Pose::at(start.to_array()).rotated(rotation);
    let wall_pose = frame.compose(wall.pose);
    let wall = wall.placed(wall_pose);
    let mid_z = f64::midpoint(z0, z1);
    let side = (rotation * DVec3::Z).normalize();
    let copings = (0..3)
        .map(|i| {
            let s0 = WING_LEN * f64::from(i) / 3.0 + 0.0008;
            let s1 = WING_LEN * f64::from(i + 1) / 3.0 - 0.0008;
            let y = |s: f64| top[0] + (top[1] - top[0]) * s / WING_LEN;
            let a = frame.transform_point(DVec3::new(s0, y(s0), mid_z));
            let b = frame.transform_point(DVec3::new(s1, y(s1), mid_z));
            coping_stone(a, b, side, WING_T + 0.08, 0.014)
        })
        .collect();
    (wall, copings)
}

/// Build a reusable two-arch medieval stone road bridge: segmental arches
/// with voussoir rings and keystones, a river pier with pointed cutwaters
/// and capped starlings, ashlar spandrel walls with a chamfered string
/// course, parapets under saddleback coping, end newels, splayed wing walls,
/// a cambered sett-paved deck and an iron lantern standard.
///
/// Dimensions are real: two 4.6 m spans rising 1.25 m, a 1.4 m pier, a
/// 4.5 m wide bridge carrying 3.7 m of road between 0.40 m parapets that
/// stand 1.0 m above it, 0.42 m voussoirs (17 to a ring, about 0.33 m on the
/// soffit), 0.9 m coping stones. The road is at `Y = 0` at `X = ±9.0`
/// ([`BRIDGE_END`]) and rises 0.70 m to the crown; the arches spring 1.45 m
/// below the road ends and the foundations go 3.7 m down.
///
/// # Errors
///
/// Propagates any [`ValidationError`] if part or building validation fails.
#[allow(
    clippy::too_many_lines,
    reason = "one stone bridge, written out element by element"
)]
pub fn stone_arch_bridge() -> Result<Building, ValidationError> {
    let fine = stations(-BRIDGE_END, BRIDGE_END, 40);

    // 1. Spandrel walls, abutments and the pier, one solid of coursed ashlar
    // up to the underside of the deck, with the two barrels cut through it.
    let mut spandrel = vec![[-BRIDGE_END, FOUND_Y], [BRIDGE_END, FOUND_Y]];
    spandrel.extend(fine.iter().rev().map(|&x| [x, road_y(x) - DECK_T]));
    let body = extrude_along_z(&spandrel, -HALF_W, HALF_W);
    let barrel = |arch_x: f64| {
        let base = FOUND_Y - 0.4;
        Geometry::extrude_profile(
            Profile2D::arch(SPAN, SPRING_Y - base, RISE, ArchStyle::Round, VOUSSOIRS * 2),
            2.0 * HALF_W + 1.0,
        )
        .placed(
            Pose::at([arch_x, base, HALF_W + 0.5])
                .rotated(DQuat::from_rotation_x(-std::f64::consts::FRAC_PI_2)),
        )
    };
    let body = body.subtract(barrel(-ARCH_X).union(barrel(ARCH_X)));

    // Pointed cutwaters on both faces of the pier, carried up past the springing.
    let cutwater = |sign: f64| {
        let face = sign * HALF_W;
        let inside = sign * (HALF_W - 0.1);
        let nose = sign * (HALF_W + CUTWATER_NOSE);
        let half = PIER_T * 0.5;
        Geometry::extrude(
            [
                [-half, inside],
                [half, inside],
                [half, face],
                [0.0, nose],
                [-half, face],
            ],
            CUTWATER_TOP - FOUND_Y,
        )
        .placed(Pose::at([0.0, FOUND_Y, 0.0]))
    };
    let mut masonry = vec![body, cutwater(-1.0), cutwater(1.0)];
    let mut copings = Vec::new();
    for end_sign in [-1.0, 1.0] {
        for side_sign in [-1.0, 1.0] {
            let (wall, caps) = wing_wall(end_sign, side_sign);
            masonry.push(wall);
            copings.extend(caps);
        }
    }
    let masonry = Geometry::union_all(masonry);

    // 2. Voussoir rings on both faces of both arches.
    let mut voussoirs = Vec::new();
    for arch_x in [-ARCH_X, ARCH_X] {
        voussoirs.extend(voussoir_ring(arch_x, -HALF_W, -1.0));
        voussoirs.extend(voussoir_ring(arch_x, HALF_W, 1.0));
    }
    let voussoirs = Geometry::union_all(voussoirs);

    // 3. Cutwater caps: half pyramids with a 0.10 m drip, leaning on the face.
    let cutwater_cap = |sign: f64| {
        let wall = sign * (HALF_W - 0.06);
        let nose = sign * (HALF_W + CUTWATER_NOSE + 0.08);
        let half = PIER_T * 0.5 + 0.06;
        let mut points = Vec::new();
        for y in [CUTWATER_TOP - 0.10, CUTWATER_TOP] {
            points.extend([[-half, y, wall], [half, y, wall], [0.0, y, nose]]);
        }
        points.push([0.0, CUTWATER_TOP + 0.62, wall]);
        Geometry::hull(points)
    };

    // 4. String course at deck level, 70 mm proud with chamfered arrises.
    let band_end = BRIDGE_END - 0.4;
    let band_x = stations(-band_end, band_end, 40);
    let mut band = Vec::with_capacity(band_x.len() * 2);
    band.extend(band_x.iter().map(|&x| [x, road_y(x) - DECK_T - 0.04]));
    band.extend(band_x.iter().rev().map(|&x| [x, road_y(x) - DECK_T + 0.16]));
    let string_course = |sign: f64| {
        let (z0, z1) = if sign < 0.0 {
            (-HALF_W - 0.07, -HALF_W + 0.10)
        } else {
            (HALF_W - 0.10, HALF_W + 0.07)
        };
        extrude_along_z(&band, z0, z1).with_cap_bevel(CapBevel::chamfer(0.03))
    };

    // 5. Parapets of coursed ashlar, their tops broken at the coping joints.
    let joints = stations(-COPING_END, COPING_END, COPING_BLOCKS);
    let mut parapet = vec![[-COPING_END, road_y(COPING_END) - DECK_T]];
    parapet.extend(
        fine.iter()
            .filter(|x| x.abs() < COPING_END - 1e-6)
            .map(|&x| [x, road_y(x) - DECK_T]),
    );
    parapet.push([COPING_END, road_y(COPING_END) - DECK_T]);
    parapet.extend(joints.iter().rev().map(|&x| [x, road_y(x) + PARAPET_H]));
    let parapet_south = extrude_along_z(&parapet, -HALF_W, -ROAD_HALF);
    let parapet_north = extrude_along_z(&parapet, ROAD_HALF, HALF_W);
    for sign in [-1.0, 1.0] {
        let z = sign * (HALF_W - PARAPET_T * 0.5);
        for pair in joints.windows(2) {
            let (x0, x1) = (pair[0] + 0.0008, pair[1] - 0.0008);
            copings.push(coping_stone(
                DVec3::new(x0, road_y(x0) + PARAPET_H, z),
                DVec3::new(x1, road_y(x1) + PARAPET_H, z),
                DVec3::Z,
                PARAPET_T + 0.08,
                0.014,
            ));
        }
    }
    let coping = Geometry::union_all(copings);

    // 6. End newels: dressed piers with a capped pyramid, over the parapet ends.
    let mut newels = Vec::new();
    for end_sign in [-1.0_f64, 1.0] {
        for side_sign in [-1.0_f64, 1.0] {
            let [n0, n1] = NEWEL_X;
            let x_min = if end_sign > 0.0 { n0 } else { -n1 };
            // 40 mm proud of the parapet on the road side, 80 mm outside.
            let z_min = if side_sign > 0.0 {
                ROAD_HALF - 0.04
            } else {
                -HALF_W - 0.08
            };
            let size = [n1 - n0, 1.55, PARAPET_T + 0.12];
            let bottom = -DECK_T - 0.10;
            newels.push(
                Geometry::chamfered_cuboid(size, 0.02).placed(Pose::at([x_min, bottom, z_min])),
            );
            let top = bottom + size[1];
            let (cx, cz) = (x_min + size[0] * 0.5, z_min + size[2] * 0.5);
            let (hx, hz) = (size[0] * 0.5 + 0.05, size[2] * 0.5 + 0.05);
            let mut points = Vec::new();
            for y in [top, top + 0.09] {
                for (sx, sz) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    points.push([cx + sx * hx, y, cz + sz * hz]);
                }
            }
            points.push([cx, top + 0.34, cz]);
            newels.push(Geometry::hull(points));
        }
    }
    let newels = Geometry::union_all(newels);

    // 7. The deck: a sett-paved road cambered 60 mm to its crown line, lofted
    // through the same stations as the spandrel top so the two meet exactly.
    let deck_stations: Vec<LoftStation> = fine
        .iter()
        .map(|&x| {
            let top = road_y(x);
            let bottom = top - DECK_T;
            let section = Profile2D::polygon([
                [-ROAD_HALF, bottom],
                [ROAD_HALF, bottom],
                [ROAD_HALF, top - 0.06],
                [ROAD_HALF * 0.5, top - 0.015],
                [0.0, top],
                [-ROAD_HALF * 0.5, top - 0.015],
                [-ROAD_HALF, top - 0.06],
            ]);
            LoftStation::new(
                Pose::at([x, 0.0, 0.0])
                    .rotated(DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2)),
                section,
            )
        })
        .collect();
    let deck = Geometry::loft(deck_stations);

    // 8. Wrought-iron lantern standard on the upstream coping over the pier.
    let coping_top = road_y(0.0) + PARAPET_H + 0.16;
    let post_z = -HALF_W + PARAPET_T * 0.5;
    let iron = Geometry::union_all([
        Geometry::cylinder(0.09, 0.05, 12).placed(Pose::at([0.0, coping_top - 0.02, post_z])),
        Geometry::cylinder(0.035, 1.30, 10).placed(Pose::at([0.0, coping_top, post_z])),
        Geometry::cuboid([0.04, 0.04, 0.42]).placed(Pose::at([-0.02, coping_top + 1.20, post_z])),
        Geometry::cylinder(0.13, 0.04, 6).placed(Pose::at([0.0, coping_top + 1.10, post_z + 0.38])),
        Geometry::cylinder(0.012, 0.07, 6).placed(Pose::at([
            0.0,
            coping_top + 1.14,
            post_z + 0.38,
        ])),
    ]);
    let lantern_glow =
        Geometry::cylinder(0.09, 0.22, 6).placed(Pose::at([0.0, coping_top + 0.88, post_z + 0.38]));

    let bridge_part = Part::builder("bridge:span")
        .element(
            Element::new("arch_masonry", masonry, "bridge_ashlar")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new("voussoirs", voussoirs, "bridge_dressed")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new(
                "cutwater_caps",
                cutwater_cap(-1.0).union(cutwater_cap(1.0)),
                "bridge_dressed",
            )
            .uv(UvMode::Box)
            .standalone(),
        )
        .element(
            Element::new(
                "string_course",
                string_course(-1.0).union(string_course(1.0)),
                "bridge_dressed",
            )
            .uv(UvMode::Box)
            .standalone(),
        )
        .element(
            Element::new("deck", deck, "bridge_setts")
                .uv(UvMode::Box)
                .collision(Collision::Hull)
                .standalone(),
        )
        .element(
            Element::new("parapet_south", parapet_south, "bridge_ashlar")
                .uv(UvMode::Box)
                .collision(Collision::Hull)
                .standalone(),
        )
        .element(
            Element::new("parapet_north", parapet_north, "bridge_ashlar")
                .uv(UvMode::Box)
                .collision(Collision::Hull)
                .standalone(),
        )
        .element(
            Element::new("parapet_coping", coping, "bridge_dressed")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new("end_newels", newels, "bridge_dressed")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new("lantern_iron", iron, "bridge_iron")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new("lantern_glow", lantern_glow, "bridge_lamp")
                .uv(UvMode::Box)
                .far()
                .standalone(),
        )
        .build()?;

    Building::builder("showcase:stone-bridge")
        .material("bridge_ashlar", "library:ashlar-blocks")
        // Dressings (voussoirs, string course, coping, newels and cutwater
        // caps) in a tooled limestone a shade warmer than the walling, with
        // no joints of its own: each stone shows one face.
        .binding(
            "bridge_dressed",
            Binding::new("library:dressed-stone")
                .param("color", ParamValue::Color([0.25, 0.235, 0.205])),
        )
        .material("bridge_setts", "library:soi-cobblestone")
        .material("bridge_iron", "showcase:forged-iron")
        .material("bridge_lamp", "showcase:embers")
        .group(MergeGroup::new("ground").storey(0))
        .part(bridge_part)
        .instance(Instance::new("span", "bridge:span").group("ground"))
        .build()
}

/// Compose multiple validated [`Building`]s at arbitrary world [`Pose`]s into one
/// unified [`Building`], preserving per-building slot bindings, rooms, portals,
/// collision proxies, and storey groups.
fn compose_buildings(
    id: &str,
    entries: &[(&str, Building, Pose)],
) -> Result<Building, ValidationError> {
    let mut recipe = BuildingRecipe {
        version: ashlar::SCHEMA_VERSION,
        id: id.into(),
        grid: None,
        parts: Vec::new(),
        instances: Vec::new(),
        merged: false,
        groups: Vec::new(),
        rooms: Vec::new(),
        mounts: Vec::new(),
        materials: std::collections::BTreeMap::new(),
        things: Vec::new(),
    };
    let mut seen_parts = BTreeSet::new();
    let mut seen_groups = BTreeSet::new();

    for (prefix, bldg, world_pose) in entries {
        for (slot, binding) in &bldg.recipe().materials {
            recipe
                .materials
                .entry(slot.clone())
                .or_insert_with(|| binding.clone());
        }

        let per_inst_bindings: Vec<Vec<(String, ashlar::Binding)>> = bldg
            .recipe()
            .instances
            .iter()
            .map(|inst| {
                bldg.recipe()
                    .materials
                    .keys()
                    .filter_map(|slot| {
                        bldg.binding(&inst.id, slot)
                            .map(|b| (slot.clone(), b.clone()))
                    })
                    .collect()
            })
            .collect();

        let sub = bldg.clone().into_recipe();
        for part in sub.parts {
            if seen_parts.insert(part.id.clone()) {
                recipe.parts.push(part);
            }
        }
        for group in sub.groups {
            if seen_groups.insert(group.id.clone()) {
                recipe.groups.push(group);
            }
        }
        for room in sub.rooms {
            let mut moved = Room::new(room.id, room.size).placed(Pose {
                translation: world_pose.transform_point(room.pose.translation),
                rotation: world_pose.rotation * room.pose.rotation,
            });
            moved.group = room.group;
            moved.portals = room.portals;
            recipe.rooms.push(moved);
        }
        // Loose things go with their building; rooms keep their ids here, so theirs do too.
        for mut thing in sub.things {
            thing.id = format!("{prefix}/{}", thing.id);
            thing.pose = world_pose.compose(thing.pose);
            recipe.things.push(thing);
        }
        for (mut inst, bindings) in sub.instances.into_iter().zip(per_inst_bindings) {
            inst.id = format!("{prefix}/{}", inst.id);
            inst.attach = None;
            inst.pose = Pose {
                translation: world_pose.transform_point(inst.pose.translation),
                rotation: world_pose.rotation * inst.pose.rotation,
            };
            for (slot, binding) in bindings {
                inst = inst.binding(slot, binding);
            }
            recipe.instances.push(inst);
        }
    }

    recipe.build()
}

/// Ground under the hamlet's cottage and keep. The bridge's road ends are at
/// 3.11 m: the cottage sits on the meadow just below them, and the keep on a
/// raised platform on the bluff, its lane climbing 0.7 m from the bridge.
const COTTAGE_GROUND: f64 = 2.95;
const KEEP_GROUND: f64 = 3.80;
/// Where the lanes end in each building's plan: 0.35 m before the bottom step.
const COTTAGE_STEP_Z: f64 = -2.14 - 0.35;
const KEEP_STEP_Z: f64 = -1.90 - 0.35;

/// Where a building stands in a scene: its ground-floor footprint centred on
/// a point, turned by a yaw, its ground at an elevation. The footprint is read
/// from the building, so a pad and a doorstep follow it if the building grows.
struct Site {
    centre: DVec3,
    rotation: DQuat,
    /// Ground-floor footprint in the building's own plan, `[x, z]`.
    min: [f64; 2],
    max: [f64; 2],
}

impl Site {
    fn new(building: &Building, centre: [f64; 2], elevation: f64, yaw: f64) -> Self {
        let recipe = building.recipe();
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for instance in &recipe.instances {
            let Some(part) = recipe.parts.iter().find(|p| p.id == instance.part) else {
                continue;
            };
            for element in &part.elements {
                let Some([lo, hi]) = element.geometry.bounds() else {
                    continue;
                };
                let corners = [
                    DVec3::new(lo.x, lo.y, lo.z),
                    DVec3::new(hi.x, lo.y, lo.z),
                    DVec3::new(lo.x, lo.y, hi.z),
                    DVec3::new(hi.x, lo.y, hi.z),
                ]
                .map(|corner| instance.pose.transform_point(corner));
                // Only what stands on the ground, measured where the
                // instance puts it: walls, porch, gatehouse, not a parapet
                // whose own frame starts at its wallhead. Footings that go
                // down into the ground are left out too: their bounds are
                // conservative (a swept plinth's box grows by its profile in
                // every direction, 1.25 m round the cottage) and the walls
                // they carry already give the footprint.
                let bottom = corners.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
                if !(-0.3..=0.3).contains(&bottom) {
                    continue;
                }
                for p in corners {
                    min = [min[0].min(p.x), min[1].min(p.z)];
                    max = [max[0].max(p.x), max[1].max(p.z)];
                }
            }
        }
        Self {
            centre: DVec3::new(centre[0], elevation, centre[1]),
            rotation: DQuat::from_rotation_y(yaw),
            min,
            max,
        }
    }

    fn pose(&self) -> Pose {
        let mid = DVec3::new(
            f64::midpoint(self.min[0], self.max[0]),
            0.0,
            f64::midpoint(self.min[1], self.max[1]),
        );
        Pose::at((self.centre - self.rotation * mid).to_array()).rotated(self.rotation)
    }

    /// The world `[x, z]` of a point in the building's own plan.
    fn plan(&self, x: f64, z: f64) -> [f64; 2] {
        let p = self.pose().transform_point(DVec3::new(x, 0.0, z));
        [p.x, p.z]
    }

    /// A pad under the turned footprint, `margin` wider all round.
    fn pad(&self, margin: f64, blend: f64) -> BuildingPad {
        let pose = self.pose();
        let mut half = [0.0_f64; 2];
        for (x, z) in [
            (self.min[0], self.min[1]),
            (self.max[0], self.min[1]),
            (self.min[0], self.max[1]),
            (self.max[0], self.max[1]),
        ] {
            let p = pose.transform_point(DVec3::new(x, 0.0, z)) - self.centre;
            half = [half[0].max(p.x.abs()), half[1].max(p.z.abs())];
        }
        BuildingPad::new(
            [self.centre.x, self.centre.z],
            [half[0] + margin, half[1] + margin],
            self.centre.y,
            blend,
        )
    }
}

/// The river-hamlet's ground and what stands on it: the valley with its
/// pads and lanes, the bridge's frame, and the two buildings by their sites.
struct HamletLayout {
    valley: TerrainSpec,
    bridge_centre: DVec3,
    bridge_rot: DQuat,
    bridge_elev: f64,
    cottage: Building,
    keep: Building,
    cottage_site: Site,
    keep_site: Site,
}

impl HamletLayout {
    /// World `[x, z]` of the point `s` metres along the bridge's axis from its
    /// centre and `t` metres across it.
    #[cfg(test)]
    fn bridge_point(&self, s: f64, t: f64) -> [f64; 2] {
        bridge_point(self.bridge_centre, self.bridge_rot, s, t)
    }

    fn bridge_pose(&self) -> Pose {
        Pose::at([self.bridge_centre.x, self.bridge_elev, self.bridge_centre.z])
            .rotated(self.bridge_rot)
    }
}

fn bridge_point(centre: DVec3, rotation: DQuat, s: f64, t: f64) -> [f64; 2] {
    let p = centre + rotation * DVec3::new(s, 0.0, t);
    [p.x, p.z]
}

/// Lay out the river hamlet: river, bridge height, building sites, pads and
/// lanes. Kept apart from the props so a test can sample the same ground.
fn hamlet_layout() -> Result<HamletLayout, ValidationError> {
    let river = RiverSpline::new(
        vec![
            [-9.5, 29.0],
            [-4.2, 15.5],
            [0.0, 2.0],
            [2.4, -12.0],
            [8.0, -29.0],
        ],
        7.4,
        1.45,
        4.2,
        [1.55, 1.15],
        "showcase:riverbed",
        "showcase:river-water",
    );

    // The bridge crosses square to the river at (0, 2), its road ends 1.75 m
    // above the water so the arches spring clear of it; the approaches are
    // graded up to it by pads, the way a bridge sits on its embankments.
    let bridge_centre = DVec3::new(0.0, 0.0, 2.0);
    let bridge_rot = DQuat::from_rotation_y(-0.22);
    let along = |s: f64| bridge_point(bridge_centre, bridge_rot, s, 0.0);
    let mut valley = TerrainSpec::river_valley("showcase:hamlet-valley", 89).with_river(river);
    valley.size_xz = [58.0, 58.0];
    valley.grid_resolution = [105, 105];
    valley.height_amplitude = 5.8;
    valley.skirt_depth = 3.6;
    let water = valley
        .water_height(bridge_centre.x, bridge_centre.z)
        .unwrap_or(1.35);
    let bridge_elev = water + BRIDGE_WATER_DROP;

    // The cottage on the west meadow faces south-east onto the lane; the keep
    // on the east bluff faces south-west down to the bridge. Each is placed by
    // its ground-floor footprint, so a pad covers it whatever its size.
    let cottage = crate::cottage::building()?;
    let keep = crate::keep::building()?;
    let cottage_site = Site::new(&cottage, [-18.2, 6.7], COTTAGE_GROUND, -0.42);
    let keep_site = Site::new(&keep, [19.0, 13.2], KEEP_GROUND, 0.55);
    // Front doors in each building's own plan (`DoorSpec` positions in
    // `cottage.rs` and `keep.rs`): the lanes end 0.35 m in front of the
    // bottom step, the cottage's porch steps reaching plan Z -2.14 and the
    // keep's gate steps -1.90 (its stair turret stands further forward).
    let cottage_door = cottage_site.plan(2.30, COTTAGE_STEP_Z);
    let keep_gate = keep_site.plan(2.65, KEEP_STEP_Z);

    // The west lane comes in from beyond the diorama's south-west edge (the
    // ground runs to +/-29 m), so it leaves the map rather than ending in it.
    let west_lane = PathSpline::new(
        vec![
            [-31.5, -24.5],
            [-22.5, -17.0],
            [-19.2, -10.4],
            along(-BRIDGE_END - 7.0),
            along(-BRIDGE_END - 3.0),
            along(-BRIDGE_END - 1.0),
            along(-BRIDGE_END + 0.4),
        ],
        3.70,
        2.5,
        "library:soi-cobblestone",
    );
    let cottage_path = PathSpline::new(
        vec![
            cottage_door,
            cottage_site.plan(2.30, COTTAGE_STEP_Z - 1.5),
            along(-BRIDGE_END - 6.4),
        ],
        2.4,
        1.8,
        "library:soi-cobblestone",
    );
    // The keep stands at the bridgehead: the lane climbs straight from the
    // bridge to its gate, square to the gatehouse for the last 2.5 m.
    let east_lane = PathSpline::new(
        vec![
            along(BRIDGE_END - 0.4),
            along(BRIDGE_END + 1.2),
            keep_site.plan(2.65, KEEP_STEP_Z - 2.5),
            keep_gate,
        ],
        3.70,
        2.6,
        "library:soi-cobblestone",
    );

    // Paths run 30 mm under the ground they are graded on, so the pads stand
    // 20 mm proud and the setts meet the bridge's at the same height.
    let valley = valley
        .with_pad(cottage_site.pad(1.0, 5.2))
        .with_pad(keep_site.pad(1.0, 6.4))
        .with_pad(BuildingPad::new(
            along(-BRIDGE_END - 1.4),
            [2.6, 2.6],
            bridge_elev + 0.02,
            3.0,
        ))
        .with_pad(BuildingPad::new(
            along(BRIDGE_END + 1.4),
            [2.6, 2.6],
            bridge_elev + 0.02,
            3.0,
        ))
        .with_path(west_lane)
        .with_path(cottage_path)
        .with_path(east_lane);

    Ok(HamletLayout {
        valley,
        bridge_centre,
        bridge_rot,
        bridge_elev,
        cottage,
        keep,
        cottage_site,
        keep_site,
    })
}

/// Build the flagship `river-hamlet` valley diorama components `(Building, props)`:
/// a `58 m × 58 m` meandering river valley crossed by [`stone_arch_bridge`], linking
/// [`crate::cottage`] on the west meadow bank to [`crate::keep`] on the east crag
/// bluff along a cobblestone lane, framed by shoreline reeds, birches, oaks, and
/// mossy boulders.
///
/// # Errors
///
/// Propagates any [`ValidationError`] from building, terrain, or prop generation.
#[allow(
    clippy::too_many_lines,
    reason = "assembles the complete multi-building river-hamlet valley diorama and riparian ecology"
)]
pub fn river_hamlet_parts() -> Result<(Building, Vec<(Prop, Pose, f64)>), ValidationError> {
    let layout = hamlet_layout()?;
    let bridge_pose = layout.bridge_pose();
    let HamletLayout {
        valley: valley_spec,
        cottage,
        keep,
        cottage_site,
        keep_site,
        ..
    } = layout;

    let combined_bldg = compose_buildings(
        "showcase:river-hamlet",
        &[
            ("cottage", cottage, cottage_site.pose()),
            ("keep", keep, keep_site.pose()),
            ("bridge", stone_arch_bridge()?, bridge_pose),
        ],
    )?;

    // Generate terrain & riparian organic props
    let terrain = generate_terrain(&valley_spec)?;
    let reeds_a = generate_tree(&TreeSpec::reeds("showcase:hamlet-reeds-a", 17))?;
    let reeds_b = generate_tree(&TreeSpec::reeds("showcase:hamlet-reeds-b", 43))?;
    let birch = generate_tree(&TreeSpec::birch("showcase:hamlet-birch", 61))?;
    let birch_gold = generate_tree(&TreeSpec::birch_autumn("showcase:hamlet-birch-gold", 79))?;
    let oak = generate_tree(&TreeSpec::broadleaf("showcase:hamlet-oak", 103))?;
    let shrub = generate_tree(&TreeSpec::shrub("showcase:hamlet-shrub", 131))?;
    let fern = generate_tree(&TreeSpec::fern("showcase:hamlet-fern", 157))?;
    let cliff = generate_rock(
        &RockSpec::cliff("showcase:hamlet-bluff-cliff", 181)
            .with_dimensions([11.0, 7.5, 4.8])
            .with_material("showcase:cliff-rock"),
    )?;
    let river_boulder = generate_rock(
        &RockSpec::river_boulder("showcase:hamlet-river-boulder", 211)
            .with_dimensions([2.4, 2.5, 2.0])
            .with_material("showcase:mossy-rock"),
    )?;
    let talus = generate_rock(
        &RockSpec::talus("showcase:hamlet-talus", 241).with_material("showcase:cliff-rock"),
    )?;
    let log = generate_deadwood(&DeadwoodSpec::fallen_log("showcase:hamlet-log", 277))?;

    let mut props: Vec<(Prop, Pose, f64)> = vec![(terrain, Pose::default(), 1.0)];

    // Rocky crag escarpment behind the keep bluff (`+Z / +X`)
    props.push((
        cliff,
        valley_spec.embed_pose(22.5, 23.0, -0.35, 2.8, 0.32, 0.0),
        1.0,
    ));

    let river_x_at_z = |z: f64| -> f64 {
        let segs = [
            (29.0_f64, -9.5_f64, 15.5_f64, -4.2_f64),
            (15.5, -4.2, 2.0, 0.0),
            (2.0, 0.0, -12.0, 2.4),
            (-12.0, 2.4, -29.0, 8.0),
        ];
        for (z0, x0, z1, x1) in segs {
            if z <= z0 && z >= z1 {
                let t = ((z0 - z) / (z0 - z1)).clamp(0.0, 1.0);
                return x0 + (x1 - x0) * t;
            }
        }
        if z > 29.0 { -9.5 } else { 8.0 }
    };

    // Partially submerged shoreline & mid-channel boulders creating real `OccluderBvh` wakes!
    for (rz, offset, yaw, sc) in [
        (-7.8, -2.9, 0.4, 0.88),
        (-14.5, 1.6, -0.9, 0.96),
        (11.2, -2.7, 1.3, 0.84),
        (-21.0, 2.8, 0.7, 0.92),
        (-1.8, 9.8, -0.5, 0.86),
        (-9.2, -9.8, 1.1, 0.78),
    ] {
        let rx = river_x_at_z(rz) + offset;
        props.push((
            river_boulder.clone(),
            valley_spec.embed_pose(rx, rz, yaw, 0.8 * sc, 0.06, 0.42),
            sc,
        ));
    }
    for (tx, tz, yaw, sc) in [
        (12.8, -1.6, 0.5, 0.95),
        (8.0, 11.0, -1.1, 0.88),
        (-5.8, -6.2, 0.8, 0.85),
    ] {
        props.push((
            talus.clone(),
            valley_spec.embed_pose(tx, tz, yaw, 0.8, 0.04, 0.55),
            sc,
        ));
    }

    // Swaying shoreline reeds & cattail beds tucked along the shallow littoral banks!
    for (idx, (wz, bank_offset, yaw, sc)) in [
        (-4.6_f64, -3.10_f64, 0.2_f64, 1.05_f64),
        (-6.0, -3.25, 1.4, 0.95),
        (-5.0, 3.05, -0.6, 1.08),
        (-6.6, 3.22, 0.9, 1.00),
        (-11.8, -3.15, 2.1, 1.10),
        (-13.2, -3.28, 0.4, 0.96),
        (-16.8, 3.12, -1.3, 1.04),
        (-21.5, -3.18, 0.5, 1.02),
        (7.8, -3.12, 1.7, 1.02),
        (9.2, -3.26, -0.8, 0.94),
        (8.4, 3.15, -0.4, 0.98),
        (15.2, -3.18, 0.8, 1.06),
        (16.8, 3.10, -1.8, 0.96),
        (21.8, 3.20, 1.1, 1.05),
    ]
    .into_iter()
    .enumerate()
    {
        let wx = river_x_at_z(wz) + bank_offset;
        let reed = if idx % 2 == 0 {
            reeds_a.clone()
        } else {
            reeds_b.clone()
        };
        let wy = valley_spec
            .water_height(wx, wz)
            .unwrap_or_else(|| valley_spec.sample_height(wx, wz));
        let pose = Pose::at([wx, wy - 0.16, wz]).rotated(DQuat::from_rotation_y(yaw));
        props.push((reed, pose, sc));
    }

    // Riparian silver birches & broadleaf oaks framing the valley without blocking sightlines
    let tree_at = |x: f64, z: f64, yaw: f64| valley_spec.embed_pose(x, z, yaw, 0.60, 0.10, 0.05);
    for (bx, bz, yaw, sc, gold) in [
        (-23.0, 9.5, 0.3, 1.02, false),
        (-19.5, 14.5, 1.4, 0.94, true),
        (-10.5, 18.0, -0.6, 1.00, false),
        (7.5, 19.5, 0.9, 1.05, true),
        (22.5, 2.5, -1.2, 0.96, false),
        (16.5, -11.5, 0.4, 1.02, false),
        (-8.5, -18.5, -0.8, 0.92, true),
    ] {
        let prop = if gold {
            birch_gold.clone()
        } else {
            birch.clone()
        };
        props.push((prop, tree_at(bx, bz, yaw), sc));
    }
    for (ox, oz, yaw, sc) in [
        (-23.5, -3.5, 0.6, 1.04),
        (25.5, 5.0, -0.5, 1.08),
        (13.5, -19.5, 1.5, 0.95),
    ] {
        props.push((oak.clone(), tree_at(ox, oz, yaw), sc));
    }

    // Shrubs, ferns & fallen riverbank deadwood
    for (sx, sz, yaw, sc) in [
        (-10.2, 7.2, 0.4, 0.95),
        (-18.5, -11.0, 1.6, 1.02),
        (9.2, -6.5, -0.7, 0.98),
        (19.5, -3.5, 1.1, 0.92),
    ] {
        props.push((
            shrub.clone(),
            valley_spec.embed_pose(sx, sz, yaw, 0.55, 0.08, 0.28),
            sc,
        ));
    }
    for (fx, fz, yaw) in [
        (-7.2, -7.8, 0.3),
        (8.6, -4.2, 1.5),
        (-11.4, 5.8, -0.9),
        (11.0, -9.2, 2.1),
    ] {
        props.push((
            fern.clone(),
            valley_spec.embed_pose(fx, fz, yaw, 0.45, 0.05, 0.65),
            1.0,
        ));
    }
    props.push((
        log,
        valley_spec.embed_pose(8.2, -13.0, -0.65, 1.4, 0.08, 0.85),
        0.92,
    ));

    Ok((combined_bldg, props))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ashlar::{GeometryMesher, LodPolicy, TriangleMesh};
    use std::collections::BTreeMap;

    /// Every undirected edge of an unwelded mesh appears exactly twice, in
    /// opposite directions, once its end points are quantised.
    fn closed(mesh: &TriangleMesh) -> bool {
        let mut mesh = mesh.clone();
        mesh.unweld();
        let key = |p: DVec3| {
            #[expect(clippy::cast_possible_truncation, reason = "quantised micrometres")]
            let q = |v: f64| (v * 1e5).round() as i64;
            [q(p.x), q(p.y), q(p.z)]
        };
        let mut edges: BTreeMap<([i64; 3], [i64; 3]), i32> = BTreeMap::new();
        for corners in mesh.corners() {
            let points = corners.map(|index| key(mesh.positions[index]));
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let (from, to) = (points[a], points[b]);
                if from == to {
                    continue;
                }
                if from < to {
                    *edges.entry((from, to)).or_default() += 1;
                } else {
                    *edges.entry((to, from)).or_default() -= 1;
                }
            }
        }
        edges.values().all(|count| *count == 0)
    }

    #[test]
    fn the_bridge_is_closed_and_coarser_at_every_level_of_detail() {
        let mesher = ashlar_manifold::ManifoldMesher::default();
        let bridge = stone_arch_bridge().expect("bridge");
        let mut totals = Vec::new();
        for policy in LodPolicy::ladder() {
            let level = bridge
                .simplified(&policy)
                .expect("simplifies")
                .expect("the bridge survives");
            let mut total = 0;
            for part in &level.recipe().parts {
                for element in &part.elements {
                    let mesh = mesher
                        .mesh(&element.geometry)
                        .unwrap_or_else(|error| panic!("{}: {error}", element.id));
                    assert!(closed(&mesh), "{} at {policy:?} is not closed", element.id);
                    total += mesh.triangle_count();
                }
            }
            totals.push(total);
        }
        println!("stone bridge triangles by level: {totals:?}");
        assert!(
            totals.windows(2).all(|pair| pair[1] <= pair[0]),
            "{totals:?}"
        );
        assert!(totals[0] < 12_000, "{totals:?}");
    }

    #[test]
    fn the_bridge_road_meets_its_ends_and_clears_its_arches() {
        assert!(road_y(BRIDGE_END).abs() < 1e-12);
        let radius = (RISE * RISE + SPAN * SPAN * 0.25) / (2.0 * RISE);
        let keystone_top = SPRING_Y + RISE + RING + 0.07;
        // The string course runs over the keystones, and the road over it.
        assert!(road_y(ARCH_X) - DECK_T - 0.04 >= keystone_top - 0.005);
        assert!(radius > SPAN * 0.5 && RISE < SPAN * 0.5, "a segmental arch");
        // Steepest grade, sampled.
        let grade = stations(0.0, BRIDGE_END, 400)
            .windows(2)
            .map(|w| (road_y(w[1]) - road_y(w[0])).abs() / (w[1] - w[0]))
            .fold(0.0_f64, f64::max);
        assert!(grade < 0.15, "grade {grade}");
    }

    /// The bridge stands on its embankments and the lanes run onto it: half
    /// a metre past each end of the deck the ground holds the road's height
    /// across the whole road (paths run 30 mm under their grade, the pads
    /// 20 mm over the deck). The lanes end on ground at each building's own
    /// level, and nothing of either building's ground floor is buried or
    /// left standing over a hollow.
    #[test]
    fn the_hamlet_bridge_meets_its_lanes_and_the_lanes_meet_the_doors() {
        let layout = hamlet_layout().expect("layout");
        let ground = |[x, z]: [f64; 2]| layout.valley.sample_height(x, z);
        for side in [-1.0, 1.0] {
            for across in [-1.8, 0.0, 1.8] {
                let at = layout.bridge_point(side * (BRIDGE_END + 0.5), across);
                let h = ground(at);
                assert!(
                    (h - layout.bridge_elev).abs() < 0.04,
                    "end {side} across {across}: ground {h:.3}, deck {:.3}",
                    layout.bridge_elev
                );
            }
        }
        for (label, site, door, step_z) in [
            ("cottage", &layout.cottage_site, 2.30, COTTAGE_STEP_Z),
            ("keep", &layout.keep_site, 2.65, KEEP_STEP_Z),
        ] {
            let h = ground(site.plan(door, step_z));
            assert!(
                (h - site.centre.y).abs() < 0.06,
                "{label} lane ends at {h:.3}, its ground is {:.3}",
                site.centre.y
            );
            for (x, z) in [
                (site.min[0], site.min[1]),
                (site.max[0], site.min[1]),
                (site.min[0], site.max[1]),
                (site.max[0], site.max[1]),
            ] {
                let h = ground(site.plan(x, z));
                assert!(
                    (h - site.centre.y).abs() < 0.06,
                    "{label} corner ({x:.2}, {z:.2}) on ground {h:.3}, floor {:.3}",
                    site.centre.y
                );
            }
        }
    }

    #[test]
    fn river_hamlet_composes_buildings_bridge_river_and_props_cleanly() {
        let (bldg, props) = river_hamlet_parts().expect("river hamlet parts");
        assert!(props.len() > 20, "expected terrain + riparian props");
        let meshed =
            ashlar_manifold::mesh_building(&bldg, &ashlar_manifold::ManifoldMesher::default())
                .expect("mesh combined hamlet")
                .with_props(&props)
                .expect("attach hamlet props");
        assert!(meshed.parts.len() > 25);
        assert_ne!(meshed.colliders(), [] as [ashlar::InstanceCollider; 0]);
    }
}
