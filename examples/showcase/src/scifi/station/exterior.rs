//! What the viewports see outside: the truss on its mast, the solar wings,
//! the radiators, the dish, the docking ring and the docked shuttle.
//!
//! Each piece is a part in its own frame, and the content step places it.
//! A truss runs along `+Z` from its origin, centred on `X = Y = 0`; a mast
//! is the same truss stood up. A wing hangs off its hinge at the origin and
//! spreads along `+Z`, its cells facing `+Y`. A radiator hangs down from its
//! origin in the plane `X = 0` and runs along `+Z`, with its arm reaching
//! `+X` to the truss. The dish opens along `+Y` over its hub at the origin.
//! The shuttle's nose is at the origin facing `+X`, and its body runs back
//! along `-X`.
//!
//! The pieces wear slots of their own, [`SLOTS`], beside the kit's palette,
//! so [`parts`] answers only the few that wear the palette alone and
//! [`pieces`] answers every one.
//!
//! Nothing here is ever reached by a walker, so no piece has a collider.
//! What must read from a viewport at any distance, the wings' cells and the
//! shuttle's hull, is `far`, and so are the truss's longerons. The battens
//! and diagonals are a tenth of a metre or more, two pixels at the fifty
//! metres a viewport sees the far arm from, and are kept through the first
//! level, so the truss reads as a lattice and not as four lines out to a
//! few hundred metres.

use std::f64::consts::{FRAC_PI_2, TAU};

use ashlar::{
    Axis, Element, Geometry, LoftStation, MaterialDefinition, ParamValue, Part, Pose, Profile2D,
    UvMode, ValidationError,
};
use glam::{DQuat, DVec3};

use super::{bevelled, boxed, tuned};

/// Slot to material key for the exterior's own slots.
pub const SLOTS: [(&str, &str); 9] = [
    ("truss", "station:truss"),
    ("solar", "station:solar"),
    ("radiator", "station:radiator"),
    ("dish", "station:dish"),
    ("shuttle", "station:shuttle-hull"),
    ("cockpit", "station:cockpit-glass"),
    ("tank", "station:tank"),
    ("flood-lens", "station:flood-lens"),
    ("beacon-white", "station:beacon-white"),
];
/// The main truss's square section, metres: wide enough that its lattice is
/// a few pixels across at a hundred metres.
pub const TRUSS: f64 = 1.8;
/// Its bay, the pitch of its battens.
pub const TRUSS_BAY: f64 = 1.8;
/// A truss segment's length: nine bays.
pub const SEGMENT: f64 = 16.2;
/// A solar wing's length along its hinge and its width out from it.
pub const WING: [f64; 2] = [18.0, 5.0];
/// How far the wing's cells start out from the hinge.
pub const WING_ROOT: f64 = 0.8;
/// A radiator's length along the truss and how far it hangs.
pub const RADIATOR: [f64; 2] = [8.0, 4.4];
/// How far a radiator's arm reaches from the radiator to the truss.
pub const RADIATOR_ARM: f64 = 3.4;
/// The dish's diameter.
pub const DISH: f64 = 2.6;
/// The shuttle's length, beam and height.
pub const SHUTTLE: [f64; 3] = [17.4, 4.5, 3.5];
/// The docking port's radius and length, from the collar's wall to the
/// shuttle's nose.
pub const PORT: [f64; 2] = [1.2, 1.5];

/// A square member `side` thick from `a` to `b`.
fn strut(a: [f64; 3], b: [f64; 3], side: f64) -> Geometry {
    let (a, b) = (DVec3::from_array(a), DVec3::from_array(b));
    let run = b - a;
    let h = side * 0.5;
    Geometry::extrude([[-h, -h], [h, -h], [h, h], [-h, h]], run.length())
        .placed(Pose::at(a.to_array()).rotated(DQuat::from_rotation_arc(DVec3::Y, run.normalize())))
}

/// A round member of `radius` from `a` to `b`.
fn rod(a: [f64; 3], b: [f64; 3], radius: f64, segments: u32) -> Geometry {
    let (a, b) = (DVec3::from_array(a), DVec3::from_array(b));
    let run = b - a;
    Geometry::cylinder(radius, run.length(), segments)
        .placed(Pose::at(a.to_array()).rotated(DQuat::from_rotation_arc(DVec3::Y, run.normalize())))
}

/// `a` moved towards `b` by `by`.
fn towards(a: [f64; 3], b: [f64; 3], by: f64) -> [f64; 3] {
    let (a, b) = (DVec3::from_array(a), DVec3::from_array(b));
    (a + (b - a).normalize() * by).to_array()
}

/// A square lattice truss along `+Z` from `0` to `length`, `section`
/// across, a batten frame every `bay` and one diagonal across each face of
/// each bay.
///
/// Four longerons run the length at the corners. The battens stop at the
/// longerons' faces and the diagonals short of the corners, so no two
/// members of one element cross and each element is a union of separate
/// solids. The last end carries no batten: a segment placed after it brings
/// its own, and the last segment's end meets a hinge or a node.
///
/// # Errors
///
/// What the part refuses.
pub fn truss(id: &str, length: f64, section: f64, bay: f64) -> Result<Part, ValidationError> {
    let member = (section * 0.085).max(0.04);
    let thin = member * 0.62;
    let h = section * 0.5 - member * 0.5;
    let corners = [[-h, -h], [h, -h], [h, h], [-h, h]];
    let longerons = Geometry::union_all(corners.map(|[x, y]| {
        boxed(
            [x - member * 0.5, y - member * 0.5, 0.0],
            [x + member * 0.5, y + member * 0.5, length],
        )
    }));
    let reach = h - member * 0.5;
    let t = thin * 0.5;
    let frame = Geometry::union_all([
        boxed([-reach, h - t, -t], [reach, h + t, t]),
        boxed([-reach, -h - t, -t], [reach, -h + t, t]),
        boxed([h - t, -reach, -t], [h + t, reach, t]),
        boxed([-h - t, -reach, -t], [-h + t, reach, t]),
    ]);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a whole, positive count of bays no longer than a truss"
    )]
    let bays = (length / bay).round().max(1.0) as u32;
    let step = length / f64::from(bays);
    let inset = member * 1.4;
    let diagonal =
        |a: [f64; 3], b: [f64; 3]| strut(towards(a, b, inset), towards(b, a, inset), thin);
    let diagonals = Geometry::union_all([
        diagonal([-h, h, 0.0], [h, h, step]),
        diagonal([h, -h, 0.0], [-h, -h, step]),
        diagonal([h, -h, 0.0], [h, h, step]),
        diagonal([-h, h, 0.0], [-h, -h, step]),
    ]);
    let along = Pose::at([0.0, 0.0, step]);
    // A small truss's lattice is a few centimetres and goes at the first
    // coarse level; a main truss's is kept through it.
    let lattice = if section < 1.0 { 0.0 } else { 1.0 };
    Part::builder(id)
        .element(Element::new("longerons", longerons, "truss").far())
        .element(Element::new("battens", frame.arrayed(bays, along), "truss").lod_size(lattice))
        .element(
            Element::new("diagonals", diagonals.arrayed(bays, along), "truss").lod_size(lattice),
        )
        .collated()
        .build()
}

/// The block where the mast meets the truss, `size` on a side and centred
/// on the origin, with a band of hatches round it.
///
/// # Errors
///
/// What the part refuses.
pub fn node(id: &str, size: f64) -> Result<Part, ValidationError> {
    let h = size * 0.5;
    let band = Geometry::union_all([
        boxed([-h - 0.03, -0.12, -h - 0.03], [h + 0.03, 0.12, h + 0.03]),
        boxed([-h - 0.05, -h + 0.05, -0.08], [-h + 0.02, h - 0.05, 0.08]),
    ]);
    Part::builder(id)
        .element(Element::new("block", bevelled([-h; 3], [h; 3], 0.08), "hull").far())
        .element(Element::new("band", band, "rib"))
        .collated()
        .build()
}

/// The mast's foot on the hull's roof: a plate `size` across, a collar round
/// the mast and four gussets, standing on `y = 0`.
///
/// # Errors
///
/// What the part refuses.
pub fn mast_foot(id: &str, size: f64, mast: f64) -> Result<Part, ValidationError> {
    let h = size * 0.5;
    let m = mast * 0.5 + 0.06;
    let gussets = Geometry::union_all([0.0, 1.0, 2.0, 3.0].map(|k: f64| {
        let wedge = Geometry::extrude([[0.0, 0.0], [h - m - 0.05, 0.0], [0.0, 0.45]], 0.05);
        // The wedge is drawn in `X, Z` and extruded up `Y`; a quarter turn
        // back about `X` stands it on the plate, its height up `+Y`, then it
        // is turned to its side of the mast.
        let turn = DQuat::from_rotation_y(k * FRAC_PI_2);
        wedge.placed(
            Pose::at((turn * DVec3::new(m, 0.1, 0.025)).to_array())
                .rotated(turn * DQuat::from_rotation_x(-FRAC_PI_2)),
        )
    }));
    Part::builder(id)
        .element(Element::new(
            "plate",
            bevelled([-h, 0.0, -h], [h, 0.1, h], 0.02),
            "rib",
        ))
        .element(Element::new(
            "collar",
            boxed([-m, 0.1, -m], [m, 0.5, m]),
            "hull",
        ))
        .element(Element::new("gussets", gussets, "rib"))
        .collated()
        .build()
}

/// The mast's head: a cap, a whip antenna and a red beacon on a short post,
/// standing on `y = 0`.
///
/// # Errors
///
/// What the part refuses.
pub fn mast_head(id: &str, mast: f64) -> Result<Part, ValidationError> {
    let h = mast * 0.5 + 0.04;
    Part::builder(id)
        .element(Element::new(
            "cap",
            bevelled([-h, 0.0, -h], [h, 0.12, h], 0.02),
            "rib",
        ))
        .element(Element::new(
            "post",
            Geometry::cylinder(0.06, 0.5, 8).placed(Pose::at([0.0, 0.12, 0.0])),
            "rib",
        ))
        .element(Element::new(
            "whip",
            rod(
                [h - 0.08, 0.12, h - 0.08],
                [h - 0.08, 2.6, h - 0.08],
                0.02,
                6,
            ),
            "rib",
        ))
        .element(
            Element::new(
                "beacon",
                Geometry::ball(0.09, 4).placed(Pose::at([0.0, 0.7, 0.0])),
                "lamp-red",
            )
            .far(),
        )
        .collated()
        .build()
}

/// Where a wing's hinge stands off the end of the truss.
pub const HINGE: f64 = 0.35;

/// The mount at the end of a truss `section` across, for a wing's hinge: an
/// end plate over the truss's open end at the origin, facing `+Z`, and two
/// cheeks that hold the hinge barrel [`HINGE`] out along `+Z`. It stays
/// square to the truss however the wing is turned.
///
/// # Errors
///
/// What the part refuses.
pub fn wing_mount(id: &str, section: f64) -> Result<Part, ValidationError> {
    let h = section * 0.5;
    let cheeks = Geometry::union_all([-1.0, 1.0].map(|side: f64| {
        let x = side * 0.77;
        boxed([x - 0.05, -0.3, 0.08], [x + 0.05, 0.3, HINGE + 0.3])
    }));
    Part::builder(id)
        .element(Element::new(
            "plate",
            bevelled([-h, -h, 0.0], [h, h, 0.08], 0.02),
            "rib",
        ))
        .element(Element::new("cheeks", cheeks, "truss").lod_size(1.0))
        .collated()
        .build()
}

/// A solar wing on its hinge, the hinge along `X` at the origin and the
/// wing spread along `+Z` with its cells facing `+Y`.
///
/// Two blankets of cells sit in a frame [`WING`] long and wide, split along
/// their length by a middle beam, with a dark backing showing between the
/// cells. A yoke carries the frame's inner beam from the hinge barrel.
///
/// # Errors
///
/// What the part refuses.
pub fn solar_wing(id: &str) -> Result<Part, ValidationError> {
    let [length, width] = WING;
    let half = length * 0.5;
    let (inner, outer) = (WING_ROOT, WING_ROOT + width);
    let middle = f64::midpoint(inner, outer);
    // Each beam is 24 cm, two pixels at the 48 m the cabin's viewport sees
    // the wing from; at 14 cm its sunlit edge was one row that the temporal
    // resolve lit and dropped by turns.
    let beam = 0.12;
    let beams = Geometry::union_all([
        boxed(
            [-half - beam, -beam, inner - beam],
            [half + beam, beam, inner + beam],
        ),
        boxed(
            [-half - beam, -beam, middle - beam],
            [half + beam, beam, middle + beam],
        ),
        boxed(
            [-half - beam, -beam, outer - beam],
            [half + beam, beam, outer + beam],
        ),
        boxed(
            [-half - beam, -beam, inner + beam],
            [-half + beam, beam, outer - beam],
        ),
        boxed(
            [half - beam, -beam, inner + beam],
            [half + beam, beam, outer - beam],
        ),
    ]);
    let blanket = |from: f64| {
        boxed(
            [-half + beam, -0.012, from + beam],
            [half - beam, -0.002, from + width * 0.5 - beam],
        )
    };
    let backing = Geometry::union_all([blanket(inner), blanket(middle)]);
    // Twenty cells along each blanket and two across, a 2 cm gap between
    // them where the backing shows.
    let along = 20;
    let across = 2;
    let pitch = [
        (length - 2.0 * beam) / f64::from(along),
        (width * 0.5 - 2.0 * beam) / f64::from(across),
    ];
    let cell = |from: f64| {
        boxed(
            [-half + beam + 0.01, -0.002, from + beam + 0.01],
            [
                -half + beam + pitch[0] - 0.01,
                0.014,
                from + beam + pitch[1] - 0.01,
            ],
        )
        .arrayed(along, Pose::at([pitch[0], 0.0, 0.0]))
        .arrayed(across, Pose::at([0.0, 0.0, pitch[1]]))
    };
    let cells = Geometry::union_all([cell(inner), cell(middle)]);
    let barrel = Geometry::cylinder(0.26, 1.44, 16)
        .placed(Pose::at([-0.72, 0.0, 0.0]).rotated(DQuat::from_rotation_z(-FRAC_PI_2)));
    // A spar under the middle beam the whole length, and stays from the
    // barrel to its ends, so the wing has a depth to it edge on.
    // The spar is a lattice under the middle beam the whole length: two
    // chords and a zigzag between them, so the wing edge on shows its
    // structure and not a slab.
    let low = -0.5;
    let bays = 12;
    let step = length / f64::from(bays);
    let mut lattice = vec![
        boxed(
            [-half, low - 0.05, middle - 0.05],
            [half, low + 0.05, middle + 0.05],
        ),
        boxed(
            [-half, -beam - 0.08, middle - 0.18],
            [half, -beam, middle - 0.1],
        ),
        boxed(
            [-half, -beam - 0.08, middle + 0.1],
            [half, -beam, middle + 0.18],
        ),
    ];
    for k in 0..bays {
        let x0 = -half + step * f64::from(k);
        let x1 = x0 + step;
        for dz in [-0.14, 0.14] {
            lattice.push(strut(
                [x0 + 0.06, -beam - 0.04, middle + dz],
                [x1 - 0.06, low, middle],
                0.05,
            ));
        }
    }
    lattice.push(strut([-0.6, -0.1, 0.25], [-half + 0.4, low, middle], 0.08));
    lattice.push(strut([0.6, -0.1, 0.25], [half - 0.4, low, middle], 0.08));
    let spar = Geometry::union_all(lattice);
    let yoke = Geometry::union_all([
        strut([-0.45, 0.0, 0.2], [-0.45, 0.0, inner - beam], 0.12),
        strut([0.45, 0.0, 0.2], [0.45, 0.0, inner - beam], 0.12),
    ]);
    // Past the first coarse level the cells and the spar's lattice are under
    // a pixel; the backing, the frame and the yoke keep the wing's outline.
    Part::builder(id)
        .element(Element::new("cells", cells, "solar").lod_size(1.0))
        .element(Element::new("backing", backing, "dark").far())
        .element(Element::new("frame", beams, "truss").far())
        .element(Element::new("barrel", barrel, "truss").far())
        .element(Element::new("yoke", yoke, "truss").far())
        .element(Element::new("spar", spar, "truss").lod_size(1.0))
        .collated()
        .build()
}

/// A radiator: four white panels hanging [`RADIATOR`] long and deep from a
/// coolant header at the origin, in the plane `X = 0`, with heat pipes
/// ridging both faces, and an arm [`RADIATOR_ARM`] long reaching `+X` to the
/// truss.
///
/// # Errors
///
/// What the part refuses.
pub fn radiator(id: &str) -> Result<Part, ValidationError> {
    let [length, drop] = RADIATOR;
    let panels = 4;
    let gap = 0.25;
    let width = (length - gap * f64::from(panels - 1)) / f64::from(panels);
    let top = -0.22;
    // A thin panel in a frame of tube: the frame reads at a distance and
    // the panel between is no slab.
    let bottom = top - drop + 0.2;
    let panel = boxed([-0.02, bottom, 0.0], [0.02, top, width]);
    let frame = Geometry::union_all([
        boxed(
            [-0.05, bottom - 0.05, -0.05],
            [0.05, bottom + 0.05, width + 0.05],
        ),
        boxed([-0.05, top - 0.05, -0.05], [0.05, top + 0.05, width + 0.05]),
        boxed([-0.05, bottom, -0.05], [0.05, top, 0.05]),
        boxed([-0.05, bottom, width - 0.05], [0.05, top, width + 0.05]),
    ]);
    let pitch = Pose::at([0.0, 0.0, width + gap]);
    let pipes_per = 8;
    let pipe_step = width / f64::from(pipes_per);
    let pipe = Geometry::union_all([-1.0, 1.0].map(|side: f64| {
        boxed(
            [
                side * 0.03 - 0.015,
                top - drop + 0.25,
                pipe_step * 0.5 - 0.015,
            ],
            [side * 0.03 + 0.015, top - 0.05, pipe_step * 0.5 + 0.015],
        )
    }))
    .arrayed(pipes_per, Pose::at([0.0, 0.0, pipe_step]));
    let header = rod([0.0, -0.12, -0.15], [0.0, -0.12, length + 0.15], 0.08, 10);
    let hangers = Geometry::union_all((0..panels).map(|k| {
        let z = f64::from(k) * (width + gap) + width * 0.5;
        boxed([-0.03, top - 0.02, z - 0.3], [0.03, -0.12, z + 0.3])
    }));
    let middle = length * 0.5;
    let arm = Geometry::union_all([
        boxed(
            [-0.1, -0.1, middle - 0.1],
            [RADIATOR_ARM, 0.1, middle + 0.1],
        ),
        strut(
            [0.1, -0.1, middle - 2.0],
            [RADIATOR_ARM * 0.6, 0.0, middle - 0.15],
            0.07,
        ),
        strut(
            [0.1, -0.1, middle + 2.0],
            [RADIATOR_ARM * 0.6, 0.0, middle + 0.15],
            0.07,
        ),
    ]);
    Part::builder(id)
        .element(Element::new(
            "panels",
            panel.arrayed(panels, pitch),
            "radiator",
        ))
        .element(Element::new("pipes", pipe.arrayed(panels, pitch), "radiator").lod_size(0.0))
        .element(Element::new("frames", frame.arrayed(panels, pitch), "truss").lod_size(1.0))
        .element(Element::new("header", header, "pipe-yellow").lod_size(0.0))
        .element(Element::new("hangers", hangers, "rib").lod_size(0.0))
        .element(Element::new("arm", arm, "truss").lod_size(1.0))
        .collated()
        .build()
}

/// An antenna dish [`DISH`] across, opening along `+Y` over a hub at the
/// origin: the shell, a feed horn held at the focus by three struts, a
/// back frame of six ribs and a gimbal block under the hub.
///
/// # Errors
///
/// What the part refuses.
pub fn dish(id: &str) -> Result<Part, ValidationError> {
    let radius = DISH * 0.5;
    let focus = 1.0;
    let lift = 0.35;
    let shell_thickness = 0.04;
    let rings = 10;
    let front: Vec<[f64; 2]> = (0..=rings)
        .map(|k| {
            let r = radius * f64::from(k) / f64::from(rings);
            [r, lift + r * r / (4.0 * focus)]
        })
        .collect();
    let mut profile = front.clone();
    profile.extend(front.iter().rev().map(|[r, y]| [*r, y - shell_thickness]));
    let shell = Geometry::revolve(profile, 24);
    let rim = lift + radius * radius / (4.0 * focus);
    let feed_at = [0.0, lift + focus, 0.0];
    let struts = Geometry::union_all((0..3).map(|k| {
        let a = TAU * f64::from(k) / 3.0;
        let foot = [radius * 0.93 * a.cos(), rim - 0.04, radius * 0.93 * a.sin()];
        rod(foot, towards(feed_at, foot, 0.12), 0.018, 6)
    }));
    let feed = Geometry::revolve([[0.0, -0.16], [0.07, -0.16], [0.11, 0.08], [0.0, 0.08]], 12)
        .placed(Pose::at(feed_at));
    let ribs = Geometry::union_all((0..6).map(|k| {
        let a = TAU * f64::from(k) / 6.0;
        let r = radius * 0.85;
        let under = lift + r * r / (4.0 * focus) - shell_thickness - 0.02;
        strut(
            [0.2 * a.cos(), 0.02, 0.2 * a.sin()],
            [r * a.cos(), under, r * a.sin()],
            0.05,
        )
    }));
    let hub = Geometry::cylinder(0.24, lift, 16);
    let gimbal = Geometry::union_all([
        bevelled([-0.22, -0.46, -0.22], [0.22, 0.0, 0.22], 0.03),
        Geometry::cylinder(0.12, 0.7, 12)
            .placed(Pose::at([-0.35, -0.3, 0.0]).rotated(DQuat::from_rotation_z(-FRAC_PI_2))),
    ]);
    Part::builder(id)
        .element(Element::new("shell", shell, "dish").far())
        .element(Element::new("feed", feed, "dark").lod_size(0.0))
        .element(Element::new("struts", struts, "truss").lod_size(1.0))
        .element(Element::new("ribs", ribs, "truss").lod_size(1.0))
        .element(Element::new("hub", hub, "rib"))
        .element(Element::new("gimbal", gimbal, "rib"))
        .collated()
        .build()
}

/// A ring round a box tube, its inside `[across, up]` and centred on the
/// origin, a quarter of a metre thick and `depth` along `+X`, with two latch
/// blocks on its face along each side.
///
/// # Errors
///
/// What the part refuses.
pub fn docking_ring(id: &str, inside: [f64; 2], depth: f64) -> Result<Part, ValidationError> {
    let [across, up] = inside;
    let rim = 0.25;
    // A profile drawn in `X, Z` and extruded along `+Y`, laid so the
    // extrusion runs along `+X`: its first axis is then `-Y` and its second
    // `Z`, so the size is `[up, across]`.
    let lay = DQuat::from_rotation_z(-FRAC_PI_2);
    let ring = Geometry::extrude_profile(
        Profile2D::rounded_rect([up + 2.0 * rim, across + 2.0 * rim], 0.4, 4),
        depth,
    )
    .placed(Pose::default().rotated(lay))
    .subtract(
        Geometry::extrude_profile(Profile2D::rounded_rect([up, across], 0.15, 4), depth + 0.2)
            .placed(Pose::at([-0.1, 0.0, 0.0]).rotated(lay)),
    );
    let (y_rim, z_rim) = (up * 0.5 + rim * 0.5, across * 0.5 + rim * 0.5);
    let latches = Geometry::union_all([-1.0, 1.0].into_iter().flat_map(|a: f64| {
        [-1.0, 1.0].into_iter().flat_map(move |b: f64| {
            [[a * y_rim, b * across * 0.25], [a * up * 0.25, b * z_rim]].map(|[y, z]| {
                bevelled(
                    [depth, y - 0.12, z - 0.12],
                    [depth + 0.1, y + 0.12, z + 0.12],
                    0.02,
                )
            })
        })
    }));
    Part::builder(id)
        .element(Element::new("ring", ring, "rib"))
        .element(Element::new("latches", latches, "hull").lod_size(1.0))
        .collated()
        .build()
}

/// The docking port between the collar's west wall and the shuttle's nose:
/// a tube [`PORT`] round and long along `-X` from the origin, a flange at the
/// wall, a mating ring at the far end and four guide petals.
///
/// # Errors
///
/// What the part refuses.
pub fn docking_port(id: &str) -> Result<Part, ValidationError> {
    let [radius, length] = PORT;
    let west = DQuat::from_rotation_z(FRAC_PI_2);
    // The tube stops inside both flanges, so neither of its caps lies in a
    // flange's face.
    let tube = Geometry::cylinder(radius, length - 0.1, 24)
        .placed(Pose::at([-0.05, 0.0, 0.0]).rotated(west));
    let ring = |at: f64, r: f64, depth: f64| {
        Geometry::cylinder(r, depth, 24).placed(Pose::at([at, 0.0, 0.0]).rotated(west))
    };
    let flanges = Geometry::union_all([
        ring(0.0, radius + 0.25, 0.12),
        ring(-length + 0.2, radius + 0.18, 0.2),
    ]);
    let petals = Geometry::union_all((0..4).map(|k| {
        let a = TAU * (f64::from(k) + 0.5) / 4.0;
        let at = |r: f64| [a.sin() * r, a.cos() * r];
        let [y0, z0] = at(radius + 0.18);
        let [y1, z1] = at(radius - 0.05);
        strut([-length + 0.3, y0, z0], [-length - 0.05, y1, z1], 0.1)
    }));
    Part::builder(id)
        .element(Element::new("tube", tube, "hull").far())
        .element(Element::new("flanges", flanges, "rib"))
        .element(Element::new("petals", petals, "hazard").lod_size(1.0))
        .collated()
        .build()
}

/// The shuttle's cross-sections from the nose back, `[x, beam, height]`,
/// centred on its centre line.
const SECTIONS: [[f64; 3]; 6] = [
    [0.0, 2.7, 2.5],
    [-0.9, 3.8, 3.05],
    [-2.6, 4.4, 3.45],
    [-12.2, 4.5, 3.5],
    [-15.6, 4.1, 3.1],
    [-16.4, 3.7, 2.7],
];

/// A rounded cross-section of the shuttle at `x`, grown by `grow`.
fn section(at: [f64; 3], grow: f64) -> LoftStation {
    let [x, beam, height] = at;
    let size = [beam + 2.0 * grow, height + 2.0 * grow];
    LoftStation {
        pose: Pose::at([x, 0.0, 0.0]).rotated(DQuat::from_rotation_y(-FRAC_PI_2)),
        profile: Profile2D::rounded_rect(size, size[0].min(size[1]) * 0.3, 6),
    }
}

/// The docked shuttle, about [`SHUTTLE`]: a lofted hull from a blunt nose
/// at the origin back along `-X`, a cockpit band of lit glass round the
/// nose, a hatch ring on the nose, three engine bells at the stern, a pair
/// of reaction-control blocks at each end and a red and a green running
/// light.
///
/// # Errors
///
/// What the part refuses.
pub fn shuttle(id: &str) -> Result<Part, ValidationError> {
    let body = Geometry::loft(SECTIONS.map(|at| section(at, 0.0)));
    let band = Geometry::loft([
        section([-0.5, 3.311, 2.806], 0.02),
        section(SECTIONS[1], 0.02),
        section([-2.0, 4.188, 3.309], 0.02),
    ])
    .intersect(boxed([-2.1, 0.55, -3.0], [-0.4, 1.15, 3.0]));
    let stern = SECTIONS[5][0];
    let bell = Geometry::revolve(
        [
            [0.0, 0.0],
            [0.28, 0.0],
            [0.24, 0.25],
            [0.42, 0.85],
            [0.52, 1.1],
            [0.46, 1.1],
            [0.36, 0.85],
            [0.2, 0.3],
            [0.0, 0.3],
        ],
        16,
    );
    let aft = DQuat::from_rotation_z(FRAC_PI_2);
    let bells = Geometry::union_all([[0.45, 0.0], [-0.55, 0.85], [-0.55, -0.85]].map(|[y, z]| {
        bell.clone()
            .placed(Pose::at([stern + 0.05, y, z]).rotated(aft))
    }));
    let hatch = Geometry::cylinder(1.05, 0.1, 24)
        .placed(Pose::at([-0.05, 0.0, 0.0]).rotated(DQuat::from_rotation_z(-FRAC_PI_2)))
        .subtract(
            Geometry::cylinder(0.8, 0.3, 24)
                .placed(Pose::at([-0.1, 0.0, 0.0]).rotated(DQuat::from_rotation_z(-FRAC_PI_2))),
        );
    let blocks = Geometry::union_all([-3.4, -14.6].into_iter().flat_map(|x| {
        [-1.0, 1.0].map(move |side: f64| {
            // Each block sinks 0.3 m into the hull, where it narrows aft.
            let z = side * (SHUTTLE[1] * 0.5 - 0.05);
            let (inner, outer) = (z - side * 0.3, z + side * 0.15);
            bevelled(
                [x - 0.22, 0.65, inner.min(outer)],
                [x + 0.22, 1.05, inner.max(outer)],
                0.03,
            )
        })
    }));
    let light = |z: f64| Geometry::ball(0.07, 3).placed(Pose::at([-7.0, 1.77, z]));
    Part::builder(id)
        .element(
            Element::new("hull", body, "shuttle")
                .far()
                .uv(UvMode::Cylindrical { axis: Axis::X })
                .uv_scale(super::hull::PANEL_SCALE),
        )
        .element(Element::new("cockpit", band, "cockpit").far())
        .element(Element::new("bells", bells, "rib").far())
        .element(Element::new("hatch", hatch, "rib"))
        .element(Element::new("blocks", blocks, "rib").far())
        .element(Element::new("port-light", light(-1.0), "lamp-red").far())
        .element(Element::new("starboard-light", light(1.0), "lamp-green").far())
        .collated()
        .build()
}

/// Pressure tanks `length` along `+X` and `radius` round, one with its
/// west end at each of `at` (`[x, z]`) on `y = 0`, its axis `radius` and a
/// saddle's height over it: a cylinder with domed ends, two saddles
/// standing on `y = 0`, a band round each and a valve block on top. One
/// part carries every tank of a group, so a level draws them as a piece a
/// material.
///
/// # Errors
///
/// What the part refuses.
pub fn tanks(id: &str, radius: f64, length: f64, at: &[[f64; 2]]) -> Result<Part, ValidationError> {
    let saddle = 0.3;
    let axis = saddle + radius;
    let rings = 4;
    let straight = (length - 2.0 * radius).max(0.0);
    // The profile in `[radius, height]` up `+Y`: a dome, the straight and a
    // dome, revolved and laid along `+X`.
    let mut profile = vec![[0.0, 0.0]];
    for k in 1..=rings {
        let a = FRAC_PI_2 * f64::from(k) / f64::from(rings);
        profile.push([radius * a.sin(), radius * (1.0 - a.cos())]);
    }
    for k in (0..rings).rev() {
        let a = FRAC_PI_2 * f64::from(k) / f64::from(rings);
        profile.push([radius * a.sin(), radius + straight + radius * a.cos()]);
    }
    let lay = DQuat::from_rotation_z(-FRAC_PI_2);
    let stations = [length * 0.25, length * 0.75];
    let (mut bodies, mut saddles, mut bands, mut valves) = (vec![], vec![], vec![], vec![]);
    for [x0, z0] in at {
        let (x0, z0) = (*x0, *z0);
        bodies.push(
            Geometry::revolve(profile.clone(), 16).placed(Pose::at([x0, axis, z0]).rotated(lay)),
        );
        for x in stations.map(|x| x0 + x) {
            saddles.push(boxed(
                [x - 0.15, 0.0, z0 - radius * 0.8],
                [x + 0.15, axis - radius * 0.5, z0 + radius * 0.8],
            ));
            bands.push(
                Geometry::cylinder(radius + 0.025, 0.1, 24)
                    .placed(Pose::at([x - 0.05, axis, z0]).rotated(lay)),
            );
        }
        let mid = x0 + length * 0.5;
        valves.push(boxed(
            [mid - 0.15, axis + radius - 0.05, z0 - 0.15],
            [mid + 0.15, axis + radius + 0.2, z0 + 0.15],
        ));
        valves.push(Geometry::cylinder(0.05, 0.3, 8).placed(Pose::at([
            mid,
            axis + radius + 0.2,
            z0,
        ])));
    }
    Part::builder(id)
        .element(Element::new("bodies", joined(bodies), "tank").far())
        .element(Element::new("saddles", joined(saddles), "rib").lod_size(1.0))
        .element(Element::new("bands", joined(bands), "dark").lod_size(0.0))
        .element(Element::new("valves", joined(valves), "pipe-yellow").lod_size(0.0))
        .collated()
        .build()
}

/// One solid of `solids`, joined if there are more.
fn joined(mut solids: Vec<Geometry>) -> Geometry {
    if solids.len() == 1 {
        solids.remove(0)
    } else {
        Geometry::union_all(solids)
    }
}

/// Whip antennas `height` tall, one on a base box standing on `y = 0` at
/// each of `at` (`[x, z]`), each with a red light at its tip.
///
/// # Errors
///
/// What the part refuses.
pub fn whips(id: &str, height: f64, at: &[[f64; 2]]) -> Result<Part, ValidationError> {
    let base = joined(
        at.iter()
            .map(|[x, z]| bevelled([x - 0.18, 0.0, z - 0.18], [x + 0.18, 0.3, z + 0.18], 0.03))
            .collect(),
    );
    let whip = joined(
        at.iter()
            .map(|[x, z]| Geometry::cylinder(0.03, height - 0.3, 6).placed(Pose::at([*x, 0.3, *z])))
            .collect(),
    );
    let tips = joined(
        at.iter()
            .map(|[x, z]| Geometry::ball(0.08, 4).placed(Pose::at([*x, height + 0.05, *z])))
            .collect(),
    );
    Part::builder(id)
        .element(Element::new("bases", base, "rib"))
        .element(Element::new("whips", whip, "rib").lod_size(1.0))
        .element(Element::new("tips", tips, "lamp-red").lod_size(1.0))
        .collated()
        .build()
}

/// A floodlight: a lamp head whose lens is at the origin facing `+Z`, and
/// a stub [`FLOOD_STUB`] back along `-Z` for a boom to meet. The game hangs
/// the light at the lens.
///
/// # Errors
///
/// What the part refuses.
pub fn flood(id: &str) -> Result<Part, ValidationError> {
    let head = bevelled([-0.3, -0.2, -0.32], [0.3, 0.2, -0.02], 0.04);
    let lens = boxed([-0.25, -0.15, -0.03], [0.25, 0.15, 0.0]);
    let stub = boxed([-0.06, -0.06, -FLOOD_STUB], [0.06, 0.06, -0.3]);
    Part::builder(id)
        .element(Element::new("head", head, "rib").lod_size(0.0))
        .element(Element::new("lens", lens, "flood-lens").lod_size(1.0))
        .element(Element::new("stub", stub, "truss").lod_size(0.0))
        .collated()
        .build()
}

/// How far behind its lens a floodlight's stub ends.
pub const FLOOD_STUB: f64 = 0.62;

/// Running lights: a small dome on a stub standing on each of `at`, their
/// lenses in `slot`. One part carries every light of one colour.
///
/// # Errors
///
/// What the part refuses.
pub fn running_lights(id: &str, slot: &str, at: &[[f64; 3]]) -> Result<Part, ValidationError> {
    let stubs = joined(
        at.iter()
            .map(|p| Geometry::cylinder(0.06, 0.15, 8).placed(Pose::at(*p)))
            .collect(),
    );
    let lenses = joined(
        at.iter()
            .map(|[x, y, z]| Geometry::ball(0.12, 4).placed(Pose::at([*x, y + 0.2, *z])))
            .collect(),
    );
    Part::builder(id)
        .element(Element::new("stubs", stubs, "rib"))
        .element(Element::new("lenses", lenses, slot).lod_size(1.0))
        .collated()
        .build()
}

/// The pieces of [`pieces`] that wear the kit's palette alone.
///
/// # Errors
///
/// The first piece that does not validate.
pub fn parts() -> Result<Vec<Part>, ValidationError> {
    Ok(super::hydro::on_palette(pieces()?))
}

/// One of each piece, at the station's sizes.
///
/// # Errors
///
/// The first piece that does not validate.
pub fn pieces() -> Result<Vec<Part>, ValidationError> {
    Ok(vec![
        truss("station:truss", SEGMENT, TRUSS, TRUSS_BAY)?,
        truss("station:mast", 8.0, 1.0, 1.0)?,
        truss("station:dish-boom", 5.6, 0.4, 0.7)?,
        node("station:truss-node", 1.5)?,
        mast_foot("station:mast-foot", 1.6, 1.0)?,
        mast_head("station:mast-head", 1.0)?,
        wing_mount("station:wing-mount", TRUSS)?,
        solar_wing("station:solar-wing")?,
        radiator("station:radiator")?,
        dish("station:dish")?,
        docking_ring("station:docking-ring", [3.3, 3.85], 0.3)?,
        docking_port("station:docking-port")?,
        shuttle("station:shuttle")?,
        tanks("station:tanks", 0.7, 4.2, &[[0.0, 0.0], [0.0, 2.0]])?,
        whips("station:whips", 3.0, &[[0.0, 0.0], [0.0, 7.2]])?,
        flood("station:flood")?,
        running_lights(
            "station:running-white",
            "beacon-white",
            &[[0.0; 3], [3.0, 0.0, 0.0]],
        )?,
    ])
}

/// The truss's pale paint, the wings' dark blue cells, the radiators'
/// white enamel, the dish's white, the shuttle's pale composite hull and its
/// cockpit glass lit from inside, the tanks' cream insulation paint, a
/// floodlight's lens and a white running light.
#[must_use]
pub fn materials() -> Vec<(String, MaterialDefinition)> {
    use ParamValue::{Color, Float};
    let mut solar = tuned(
        "library:hull-plating",
        &[("color", Color([0.04, 0.06, 0.14])), ("wear", Float(0.05))],
    );
    solar.roughness = 0.35;
    let mut flood = super::base().materials["library:emissive-strip"].clone();
    flood.emissive = [60.0, 58.0, 52.0];
    let mut beacon = super::base().materials["library:emissive-strip"].clone();
    beacon.emissive = [40.0, 40.0, 40.0];
    let mut cockpit = super::base().materials["library:office-window"].clone();
    cockpit.base_color = [0.1, 0.13, 0.16];
    cockpit.emissive = [0.35, 0.6, 0.75];
    vec![
        (
            "station:truss".to_owned(),
            tuned(
                "library:painted-metal",
                &[("color", Color([0.6, 0.61, 0.6])), ("wear", Float(0.2))],
            ),
        ),
        ("station:solar".to_owned(), solar),
        (
            "station:radiator".to_owned(),
            tuned(
                "library:painted-metal",
                &[("color", Color([0.34, 0.35, 0.35])), ("wear", Float(0.12))],
            ),
        ),
        (
            "station:dish".to_owned(),
            tuned(
                "library:painted-metal",
                &[("color", Color([0.8, 0.8, 0.78])), ("wear", Float(0.1))],
            ),
        ),
        (
            "station:shuttle-hull".to_owned(),
            tuned(
                "library:hull-plating",
                &[("color", Color([0.68, 0.68, 0.66])), ("wear", Float(0.35))],
            ),
        ),
        ("station:cockpit-glass".to_owned(), cockpit),
        (
            "station:tank".to_owned(),
            tuned(
                "library:painted-metal",
                &[("color", Color([0.72, 0.7, 0.64])), ("wear", Float(0.18))],
            ),
        ),
        ("station:flood-lens".to_owned(), flood),
        ("station:beacon-white".to_owned(), beacon),
    ]
}
