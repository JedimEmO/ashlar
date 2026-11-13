//! A far stand-in for each building of the dark city: one part, placed once at
//! the middle of the building, that the coarsest level draws in place of its
//! storeys, ceilings, roofs and roof vents.
//!
//! At that level a tower of forty storeys is otherwise three hundred pieces,
//! seven a storey, because every storey is its own placement wearing its own
//! materials. The stand-in is the same tower as a handful of pieces, one per
//! material: a closed shell of concrete stepping in tier by tier, and on its
//! faces every pane of every storey as a flat facet in the glazing that storey
//! wears, so the offices lit at night are the same offices lit on the levels
//! nearer. The lit lines down the corners and under each parapet, the
//! shopfront, the portal and the canopy of the lobby, and a landmark's transfer
//! beams are drawn the same way. The crown and the topper stay placements of
//! their own: they are a building's silhouette and are shared between towers.
//!
//! The shell stands two centimetres inside the facade and every facet a
//! centimetre in front of it. Across the hand-over, where a renderer draws
//! the storeys and the stand-in together, the storeys hide the shell and the
//! facets fill each opening flush. Flat facets in the open would bake lighter
//! than panes in their reveals, so the stand-in's surfaces carry an occlusion
//! factor each.
use ashlar::{
    Element, Geometry, Instance, Occlusion, Part, Pose, StandIn, UvMode, ValidationError,
};

use super::storey::{CORNER_LINE, PARAPET, PaneRect, Plan, ROOF_THICKNESS, Shopfront, pane_rects};
use super::{STOREY, at};

/// The feature size past which a stand-in is drawn: between the default
/// ladder's level 1 (35 cm) and level 2 (1.5 m), so it draws level 2 alone.
pub(super) const FROM: f64 = 1.0;

/// How far the shell stands inside the facade.
const INSET: f64 = 0.02;
/// How far a pane's facet stands in front of the facade.
const PROUD: f64 = 0.01;

/// What the occlusion rays find on a pane's facet is multiplied by this. A
/// storey's pane sits in a reveal under the slab above, which takes about a
/// third of its ambient light and three fifths of its sky; the facet sits in
/// the open on a flat shell. Measured on the cooked city tower, landmark and
/// block, area-weighted over the glazing of level 1 and of the stand-in; a
/// test in `tests/city.rs` holds the two levels together.
const PANE_SHADE: Occlusion = Occlusion {
    ambient: 0.65,
    sky: 0.37,
};

/// The same for the shell, which stands for a facade of fins, bands and
/// reveals that shade one another.
const SHELL_SHADE: Occlusion = Occlusion {
    ambient: 0.7,
    sky: 0.4,
};

/// The same for the shopfront, which stands deep under the lobby's canopy.
const SHOP_SHADE: Occlusion = Occlusion {
    ambient: 0.6,
    sky: 0.05,
};

/// The slot a pane's facet wears for the glazing `key` its storey binds.
///
/// One slot per window material, each bound in the palette to that material,
/// so a collated stand-in draws one piece per material, not one per storey.
pub(super) fn glazing_slot(key: &str) -> &str {
    key.strip_prefix("showcase:").unwrap_or(key)
}

/// One level of a building's stack, as the stand-in reads it.
#[derive(Clone, Debug)]
pub(super) struct Level {
    pub plan: &'static Plan,
    /// Its base over the building's base.
    pub y: f64,
    pub height: f64,
    pub kind: Kind,
    /// The glazing each of [`PANES`] wears on a storey, by material key.
    pub panes: [&'static str; 3],
}

/// What a level of the stack is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Lobby,
    Storey,
    /// A landmark's sky floor, under a transfer beam.
    Sky,
    /// A tier's roof, the terrace the next tier stands on.
    Roof,
}

/// The facets and solids of one stand-in, gathered by what they wear.
#[derive(Default)]
struct Gather {
    shell: Vec<Geometry>,
    concrete: Vec<Geometry>,
    metal: Vec<[[f64; 3]; 4]>,
    metal_solids: Vec<Geometry>,
    dark: Vec<[[f64; 3]; 4]>,
    shop: Vec<[[f64; 3]; 4]>,
    /// The lit lines down the corners and round a sky floor, and the lit
    /// bands under the parapets, as the storeys and roofs draw them.
    lines: Vec<Geometry>,
    dark_lines: Vec<[[f64; 3]; 4]>,
    lit: Vec<[[f64; 3]; 4]>,
    neon: Vec<[[f64; 3]; 4]>,
    /// Pane facets by glazing slot and texture offset (see [`uv_offset`]).
    panes: Vec<((String, [i64; 2]), Vec<[[f64; 3]; 4]>, [f64; 2])>,
}

impl Gather {
    /// One pane's facet in glazing `slot`, mapped as a storey whose origin
    /// is `origin` maps it, on a face that looks along X or along Z.
    fn pane(&mut self, slot: &str, facet: [[f64; 3]; 4], origin: [f64; 3], looks_along_x: bool) {
        let offset = uv_offset(origin, looks_along_x);
        // The glazing repeats once a storey each way, so two offsets a whole
        // number of repeats apart map alike and share an element. A test
        // holds the glazing's repeat to that.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "an offset within one repeat, in millimetres"
        )]
        let millimetres = |metres: f64| (metres * 1000.0).round() as i64;
        let phase = offset.map(|o| millimetres(o.rem_euclid(STOREY)) % millimetres(STOREY));
        let key = (slot.to_owned(), phase);
        match self.panes.iter_mut().find(|(k, _, _)| *k == key) {
            Some((_, facets, _)) => facets.push(facet),
            None => self.panes.push((key, vec![facet], offset)),
        }
    }
}

/// An upright facet between two plan points `a` and `b` (X/Z), from `y[0]`
/// to `y[1]`, facing away from `centre`.
fn upright(a: [f64; 2], b: [f64; 2], y: [f64; 2], centre: [f64; 2]) -> [[f64; 3]; 4] {
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let mid = [
        f64::midpoint(a[0], b[0]) - centre[0],
        f64::midpoint(a[1], b[1]) - centre[1],
    ];
    // The quad's corners run anticlockwise seen from (-dz, dx).
    let (a, b) = if -dz * mid[0] + dx * mid[1] >= 0.0 {
        (a, b)
    } else {
        (b, a)
    };
    [
        [a[0], y[0], a[1]],
        [b[0], y[0], b[1]],
        [b[0], y[1], b[1]],
        [a[0], y[1], a[1]],
    ]
}

/// The texture offset that puts a pane's planar mapping where a storey's own
/// pane has it. A storey's frame starts at its footprint's corner and its
/// floor; the stand-in's at the building's middle. Planar mapping reads U
/// along X on a face that looks along Z and along Z on one that looks along X,
/// and V up, so the offset is the storey's origin in the stand-in's frame,
/// subtracted.
fn uv_offset(origin: [f64; 3], looks_along_x: bool) -> [f64; 2] {
    [
        -(if looks_along_x { origin[2] } else { origin[0] }),
        -origin[1],
    ]
}

/// A plan point of `plan`, whose footprint corner stands at `origin` (X/Z),
/// from a point `[x, z]` in the frame of run `side`.
fn on_run(plan: &Plan, side: usize, x: f64, z: f64, origin: [f64; 2]) -> [f64; 2] {
    let point = plan
        .side(side)
        .transform_point(ashlar::glam::DVec3::new(x, 0.0, z));
    [point.x + origin[0], point.z + origin[1]]
}

/// The front face of each corner's line, as its two ends on the plan: where
/// [`CORNER_LINE`] stands proud of the chamfer, for the footprint whose
/// corner is at `origin`. Front-left, front-right, back-right, back-left.
fn corner_line_faces(plan: &Plan, origin: [f64; 2]) -> [[[f64; 2]; 2]; 4] {
    let (w, d) = (plan.width, plan.depth);
    let m = plan.chamfer / 2.0;
    let out = CORNER_LINE[2][1];
    let along = CORNER_LINE[1][0];
    let at = |along: f64| {
        [
            m + (along - out) / std::f64::consts::SQRT_2,
            m + (-along - out) / std::f64::consts::SQRT_2,
        ]
    };
    let ends = [at(-along), at(along)];
    let mirror = |flip_x: bool, flip_z: bool| {
        ends.map(|[x, z]| {
            [
                origin[0] + if flip_x { w - x } else { x },
                origin[1] + if flip_z { d - z } else { z },
            ]
        })
    };
    [
        mirror(false, false),
        mirror(true, false),
        mirror(true, true),
        mirror(false, true),
    ]
}

/// The stand-in part `id` for a building whose stack is `levels`, from its
/// base to the top of its last roof, and the height of its middle, where the
/// part's origin is: place it there. `lines` says whether the building's
/// corners are lit, in which case they wear `crown` with its lit parapets, and
/// otherwise `dark` with the doorway: unlit, `edge` binds the same material,
/// and one slot is one piece fewer.
///
/// # Errors
///
/// If the part does not validate, which would be a bug here.
#[expect(
    clippy::too_many_lines,
    reason = "one pass up the stack, level by level, gathering what each draws"
)]
pub(super) fn part(
    id: &str,
    levels: &[Level],
    lines: bool,
) -> Result<(Part, f64), ValidationError> {
    let top = levels.last().map_or(0.0, |level| level.y + level.height);
    let middle = top / 2.0;
    let mut gather = Gather::default();
    let mut tier_base = levels.first().map_or(0.0, |level| level.y);
    for (index, level) in levels.iter().enumerate() {
        let plan = level.plan;
        let (w, d) = (plan.width, plan.depth);
        let corner = [-w / 2.0, -d / 2.0];
        let base = level.y - middle;
        let origin = [corner[0], base, corner[1]];
        let centre = [0.0, 0.0];
        match level.kind {
            Kind::Roof => {
                // The tier's shell runs from its base to the top of this
                // roof's parapet, its lit band under the coping.
                let parapet = base + ROOF_THICKNESS + PARAPET;
                // Every storey of the tier carries its corners' lines, so the
                // tier carries one line a corner from its base to this roof.
                let from = tier_base - middle;
                if lines {
                    // Lit, its sides glow too, so it is the storeys' prism.
                    gather.lines.extend(
                        plan.on_corners(CORNER_LINE, from, base - from)
                            .map(|line| at(line, Pose::at([corner[0], 0.0, corner[1]]))),
                    );
                } else {
                    // Unlit, only its face reads.
                    for [a, b] in corner_line_faces(plan, corner) {
                        gather.dark_lines.push(upright(a, b, [from, base], centre));
                    }
                }
                gather.shell.push(
                    Geometry::extrude(plan.outline(INSET), parapet - (tier_base - middle))
                        .placed(Pose::at([corner[0], tier_base - middle, corner[1]])),
                );
                let outline: Vec<[f64; 2]> = plan
                    .outline(-0.03)
                    .into_iter()
                    .map(|[x, z]| [x + corner[0], z + corner[1]])
                    .collect();
                for i in 0..outline.len() {
                    gather.lit.push(upright(
                        outline[i],
                        outline[(i + 1) % outline.len()],
                        [parapet - 0.18, parapet - 0.08],
                        centre,
                    ));
                }
                tier_base = levels
                    .get(index + 1)
                    .map_or(level.y + level.height, |next| next.y);
                continue;
            }
            Kind::Lobby | Kind::Storey | Kind::Sky => {}
        }
        // Two panes side by side in one opening that wear the same glazing
        // meet at a mullion the far level does not draw, so they are one
        // facet.
        let mut runs: Vec<(PaneRect, &str)> = Vec::new();
        for pane in pane_rects(plan, level.height, level.kind == Kind::Lobby) {
            let slot = glazing_slot(level.panes[pane.class]);
            match runs.last_mut() {
                Some((last, last_slot))
                    if *last_slot == slot
                        && last.side == pane.side
                        && (0..2).all(|i| (last.y[i] - pane.y[i]).abs() < 1e-9)
                        && (last.x[1] - pane.x[0]).abs() < 1e-9 =>
                {
                    last.x[1] = pane.x[1];
                }
                _ => runs.push((pane, slot)),
            }
        }
        for (pane, slot) in runs {
            let a = on_run(plan, pane.side, pane.x[0], -PROUD, corner);
            let b = on_run(plan, pane.side, pane.x[1], -PROUD, corner);
            let facet = upright(a, b, [base + pane.y[0], base + pane.y[1]], centre);
            gather.pane(slot, facet, origin, pane.side % 2 == 1);
        }
        if level.kind == Kind::Sky {
            // The transfer beam and its lit line.
            gather.concrete.push(at(
                plan.ring(-0.5, 0.0, base + level.height - 1.35, 1.25),
                Pose::at([corner[0], 0.0, corner[1]]),
            ));
            gather.lines.push(at(
                plan.ring(-0.52, -0.49, base + level.height - 0.7, 0.18),
                Pose::at([corner[0], 0.0, corner[1]]),
            ));
        }
        if level.kind == Kind::Lobby {
            let front = Shopfront::of(plan, level.height);
            let on_front = |x0: f64, x1: f64, y0: f64, y1: f64, z: f64| {
                upright(
                    on_run(plan, 0, x0, z, corner),
                    on_run(plan, 0, x1, z, corner),
                    [base + y0, base + y1],
                    centre,
                )
            };
            for (from, to) in front.spans {
                gather
                    .shop
                    .push(on_front(from, to, 0.0, front.transom, -PROUD));
                gather
                    .metal
                    .push(on_front(from, to, front.transom, front.fascia, -PROUD));
                gather.pane(
                    glazing_slot(PANE_DARK),
                    on_front(from, to, front.fascia, front.beam, -PROUD),
                    origin,
                    false,
                );
                gather.neon.push(on_front(
                    from + 0.15,
                    to - 0.15,
                    front.transom - 0.05,
                    front.transom,
                    -0.26,
                ));
            }
            // The portal round the door, the dark doorway, and the canopy.
            let (left, right) = (front.left - front.jamb, front.right + front.jamb);
            let face = -front.proud - PROUD;
            gather.metal.extend([
                on_front(left, front.left, 0.0, front.beam, face),
                on_front(front.right, right, 0.0, front.beam, face),
                on_front(front.left, front.right, front.door, front.beam, face),
            ]);
            gather
                .dark
                .push(on_front(front.left, front.right, 0.0, front.door, face));
            gather.metal_solids.push(
                Geometry::cuboid([right - left + 2.0, 0.25, front.reach + 0.3]).placed(Pose::at([
                    corner[0] + left - 1.0,
                    base + front.door + 0.6,
                    corner[1] - front.proud - front.reach - 0.2,
                ])),
            );
        }
    }
    let lines_slot = if lines { "crown" } else { "dark" };
    let mut part = Part::builder(id)
        .element(
            Element::new("shell", fuse(gather.shell), "clad")
                .uv(UvMode::Box)
                .occlusion(SHELL_SHADE)
                .far(),
        )
        .element(Element::new("lit", Geometry::facets(gather.lit), "crown").far())
        .collated();
    if !gather.lines.is_empty() {
        part = part.element(Element::new("lines", fuse(gather.lines), lines_slot).far());
    }
    // The lobby's steel trim and canopy wear `dark` with the doorway: both
    // read black this far out, and one slot is one piece fewer.
    for (name, slot, facets) in [
        ("dark-lines", "dark", gather.dark_lines),
        ("neon", "crown", gather.neon),
        ("trim", "dark", gather.metal),
        ("doorway", "dark", gather.dark),
    ] {
        if !facets.is_empty() {
            part = part.element(Element::new(name, Geometry::facets(facets), slot).far());
        }
    }
    if !gather.shop.is_empty() {
        part = part.element(
            Element::new("shop", Geometry::facets(gather.shop), "shop")
                .occlusion(SHOP_SHADE)
                .far(),
        );
    }
    if !gather.concrete.is_empty() {
        part = part.element(
            Element::new("beams", fuse(gather.concrete), "concrete")
                .uv(UvMode::Box)
                .far(),
        );
    }
    if !gather.metal_solids.is_empty() {
        part = part.element(
            Element::new("canopy", fuse(gather.metal_solids), "dark")
                .uv(UvMode::Box)
                .far(),
        );
    }
    for (index, ((slot, _), facets, offset)) in gather.panes.into_iter().enumerate() {
        part = part.element(
            Element::new(format!("panes-{index}"), Geometry::facets(facets), slot)
                .uv_offset(offset)
                .occlusion(PANE_SHADE)
                .far(),
        );
    }
    Ok((part.build()?, middle))
}

/// The glazing a pane wears where nothing lights it.
pub(super) const PANE_DARK: &str = "showcase:window-dark";

/// The solids of one element fused into one, or the one.
fn fuse(mut solids: Vec<Geometry>) -> Geometry {
    if solids.len() == 1 {
        solids.remove(0)
    } else {
        Geometry::union_all(solids)
    }
}

/// The stand-in's placement: at the middle of the building whose base is
/// `base`, `middle` above it, replacing `replaces`. Its shell is the
/// building's mass, so it casts the building's shadow in their place.
pub(super) fn instance(
    id: &str,
    part: &str,
    base: Pose,
    middle: f64,
    replaces: Vec<String>,
) -> Instance {
    Instance::new(id, part)
        .placed(base.compose(Pose::at([0.0, middle, 0.0])))
        .stand_in(
            StandIn::from_size(FROM)
                .replacing(replaces)
                .casting_shadow(),
        )
}

#[cfg(test)]
mod tests {
    use ashlar::LodPolicy;

    use super::*;

    #[test]
    fn the_stand_in_is_drawn_at_the_default_ladders_last_level_only() {
        let ladder = LodPolicy::ladder();
        let standin = StandIn::from_size(FROM);
        for (index, level) in ladder.iter().enumerate() {
            assert_eq!(
                standin.starts_at(level),
                index + 1 == ladder.len(),
                "level {index}"
            );
        }
    }

    /// The panes a stand-in reads off a plan are the panes the storey sets:
    /// as many in each slot, each with the same box once placed.
    #[test]
    fn the_stand_in_reads_every_pane_the_storey_sets() {
        use super::super::storey::{
            BANDED, CAGE, PANES, SKY_HEIGHT, SPIRE, TENEMENT, TOWER, rect_storey,
        };
        use super::super::{LOBBY, STOREY};
        // Every storey the kit builds: a floor of every plan, a lobby of each
        // foot, and the landmark's sky floors.
        let floors = TOWER
            .iter()
            .chain(&BANDED)
            .chain(&CAGE)
            .chain(&SPIRE)
            .chain([&TENEMENT]);
        let cases: Vec<(&Plan, f64, bool)> = floors
            .map(|plan| (plan, STOREY, false))
            .chain([&TOWER[0], &BANDED[0], &CAGE[0], &TENEMENT].map(|plan| (plan, LOBBY, true)))
            .chain(SPIRE[..2].iter().map(|plan| (plan, SKY_HEIGHT, false)))
            .collect();
        for (plan, height, lobby) in cases {
            {
                let part =
                    rect_storey("test:storey", plan, height, lobby).expect("the kit builds it");
                let rects = pane_rects(plan, height, lobby);
                for (class, slot) in PANES.iter().enumerate() {
                    // Each pane as its box's middle on the plan, its width
                    // along X and Z, and its sill and head.
                    let panes: Vec<([f64; 2], [f64; 2], [f64; 2])> = part
                        .elements
                        .iter()
                        .filter(|e| e.material_slot == *slot)
                        .flat_map(|e| match &e.geometry.shape {
                            ashlar::Shape::Union { solids } => solids.clone(),
                            _ => vec![e.geometry.clone()],
                        })
                        .map(|pane| {
                            let [low, high] = pane.bounds().expect("a pane is a box");
                            let mid = (low + high) / 2.0;
                            (
                                [mid.x, mid.z],
                                [high.x - low.x, high.z - low.z],
                                [low.y, high.y],
                            )
                        })
                        .collect();
                    let read: Vec<&PaneRect> = rects.iter().filter(|r| r.class == class).collect();
                    assert_eq!(panes.len(), read.len(), "{} {slot}", plan.name);
                    for rect in read {
                        let a = on_run(plan, rect.side, rect.x[0], 0.0, [0.0, 0.0]);
                        let b = on_run(plan, rect.side, rect.x[1], 0.0, [0.0, 0.0]);
                        let mid = [f64::midpoint(a[0], b[0]), f64::midpoint(a[1], b[1])];
                        let width = rect.x[1] - rect.x[0];
                        // The pane stands in the reveal, under a metre behind
                        // the face the rect is read on.
                        let found = panes.iter().any(|(at, size, y)| {
                            let along = if rect.side % 2 == 0 { size[0] } else { size[1] };
                            (at[0] - mid[0]).hypot(at[1] - mid[1]) < 1.0
                                && (along - width).abs() < 1e-6
                                && (y[0] - rect.y[0]).abs() < 1e-9
                                && (y[1] - rect.y[1]).abs() < 1e-9
                        });
                        assert!(found, "{} {slot}: no pane for {rect:?}", plan.name);
                    }
                }
            }
        }
    }

    /// Panes share an element by their texture offset modulo one storey,
    /// which holds only while every glazing repeats once a storey each way.
    #[test]
    fn every_glazing_repeats_once_a_storey() {
        let library = crate::library::dark_city_materials();
        for key in [
            PANE_DARK,
            "showcase:window-dim",
            "showcase:window-warm",
            "showcase:window-cold",
        ] {
            let glazing = &library.materials[key];
            let repeat = glazing
                .tile_metres
                .map(|t| f64::from(t) * f64::from(glazing.tile_scale.unwrap_or(1.0)));
            for metres in repeat {
                let per_storey = STOREY / metres;
                assert!(
                    (per_storey - per_storey.round()).abs() < 1e-4 && per_storey.round() >= 1.0,
                    "{key} repeats every {repeat:?} m, not a whole number of times a {STOREY} m storey"
                );
            }
        }
    }

    #[test]
    fn an_upright_facet_faces_away_from_the_middle() {
        for (a, b) in [([1.0, -2.0], [-1.0, -2.0]), ([-1.0, -2.0], [1.0, -2.0])] {
            let quad = upright(a, b, [0.0, 3.0], [0.0, 0.0]);
            Geometry::facets([quad]).check().expect("a valid facet");
            let c = quad.map(ashlar::glam::DVec3::from_array);
            let normal = (c[2] - c[0]).cross(c[3] - c[1]);
            assert!(
                normal.z < 0.0,
                "a facet on the -Z side looks along -Z: {normal}"
            );
        }
    }
}
