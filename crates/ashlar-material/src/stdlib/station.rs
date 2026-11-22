//! The space station's surfaces: painted composite wall panels, open bar
//! grating and worn hazard paint.
//!
//! Each is laid out in UV arithmetic on its own physical repeat. The panel's
//! repeat is a station bay, 2.4 m along the wall by the 2.8 m clear height,
//! so its seams land on the ribs and its kick band on the floor. The grating
//! repeats on its 1.2 m panel, and the hazard paint on a square that holds a
//! whole number of its default stripes.
use super::surfaces::{m, p, remap};
use crate::{
    Channel, Input, MaterialGraph, MaterialGraphBuilder, MathOp, Param, PbrOutput,
    nodes::{
        Clamp, Decompose, Invert, Levels, Math, Mix, Noise, OcclusionFromHeight, Scratches, Uv,
    },
};

/// The panel's repeat: one bay along the wall, one clear height up it.
pub const PANEL_TILE: [f32; 2] = [2.4, 2.8];

/// The grating's repeat: one panel's width.
pub const GRATING_TILE: f32 = 1.2;

/// The hazard paint's repeat: four pairs of 0.1 m stripes across its
/// diagonal, so the default stripe tiles exactly.
pub const HAZARD_TILE: f32 = 0.8 * std::f32::consts::SQRT_2;

/// `clamp((a - b) / width)`: zero at or below `b`, one from `b + width` up.
fn ramp(a: impl Into<Input>, b: impl Into<Input>, width: f32) -> Clamp {
    Clamp::new(m(MathOp::Div, m(MathOp::Sub, a, b), width))
}

/// One within `width` of zero, falling to nothing at `width`.
fn near(distance: impl Into<Input>, width: f32) -> Clamp {
    Clamp::new(m(MathOp::Sub, 1.0, m(MathOp::Div, distance, width)))
}

/// Distance in metres from `x` (metres) to the nearest multiple of `pitch`.
fn to_multiple(x: &str, pitch: f32) -> Math {
    use MathOp::{Abs, Add, Div, Fract, Mul, Sub};
    m(
        Mul,
        Math::unary(
            Abs,
            m(Sub, Math::unary(Fract, m(Add, m(Div, x, pitch), 0.5)), 0.5),
        ),
        pitch,
    )
}

/// `1` where `x` lies in `[low, high]`. `Step(a, b)` is one where `a >= b`.
fn band(x: &str, low: f32, high: f32) -> Math {
    m(
        MathOp::Mul,
        m(MathOp::Step, x, low),
        m(MathOp::Step, high, x),
    )
}

/// The height, its occlusion and the normal strength for a repeat of
/// `tile` metres whose height spans `depth` metres.
fn finish_on(
    g: MaterialGraphBuilder,
    output: PbrOutput,
    tile: [f32; 2],
    depth: f32,
) -> MaterialGraph {
    let relief = depth / tile[0];
    g.node("physical_height", m(MathOp::Mul, "height", relief))
        .node(
            "ao",
            OcclusionFromHeight::new("physical_height").radius(0.012),
        )
        .tile_metres(tile)
        .output(
            output
                .height("height")
                .occlusion("ao")
                .normal_strength(relief),
        )
        .into_graph()
}

/// Painted composite wall panels on a 2.4 m by 2.8 m repeat, V up from the
/// floor.
///
/// A dark scuffed kick band runs to 0.15 m, two 1.2 m lower panels to 1.0 m,
/// a recessed rail groove in `accent` paint to 1.1 m, the upper panels to
/// 2.35 m and a top band with a return-air louvre to the ceiling. The left
/// upper panel is split in two at 0.6 m and the second half is an access
/// hatch with two quarter-turn latches, so every vertical seam lies on a
/// multiple of 0.6 m. Seams are recessed 6 mm in a 15 mm height range, and
/// fasteners stand 25 mm in from every seam at a 0.3 m pitch.
///
/// `grime` gathers in the seams, rises 0.4 m off the kick band and leaves
/// hand smudges on the 0.9 to 1.4 m band where people touch the wall.
/// `wear` takes the paint off the arrises and the fastener heads first, down
/// to bare metal.
#[must_use]
pub fn station_panel() -> MaterialGraph {
    let g = MaterialGraph::builder("library:station-panel")
        .param(Param::color("color", [0.62, 0.62, 0.60]))
        .param(Param::color("accent", [0.22, 0.25, 0.28]))
        .param(Param::float("grime", 0.4).range(0.0, 1.0))
        .param(Param::float("wear", 0.3).range(0.0, 1.0));
    let g = panel_finish(panel_paint(panel_grime(panel_relief(panel_fasteners(
        panel_layout(g),
    )))));
    finish_on(
        g,
        PbrOutput::new()
            .base_color("color_out")
            .roughness("roughness")
            .metallic("metallic"),
        PANEL_TILE,
        0.015,
    )
}

/// The panel's zones and the distance from every point to its nearest seam.
fn panel_layout(g: MaterialGraphBuilder) -> MaterialGraphBuilder {
    use MathOp::{Abs, Min, Mul, Sub};
    g.node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("x", m(Mul, "u", PANEL_TILE[0]))
        .node("y", m(Mul, "v", PANEL_TILE[1]))
        .node("kick", m(MathOp::Step, 0.15, "y"))
        .node("groove", band("y", 1.0, 1.1))
        .node("upper", band("y", 1.1, 2.35))
        .node("top", m(MathOp::Step, "y", 2.35))
        // Vertical seams every 1.2 m, and at 0.6 m across the left upper
        // panel, whose right half is the hatch.
        .node("seam_wide", to_multiple("x", 1.2))
        .node("split_left", m(Mul, "upper", m(MathOp::Step, 1.2, "x")))
        .node(
            "seam_x",
            Mix::new(
                "seam_wide",
                m(Min, "seam_wide", Math::unary(Abs, m(Sub, "x", 0.6))),
                "split_left",
            ),
        )
        .node(
            "seam_y",
            m(
                Min,
                m(
                    Min,
                    Math::unary(Abs, m(Sub, "y", 0.15)),
                    Math::unary(Abs, m(Sub, "y", 2.35)),
                ),
                m(
                    Min,
                    m(Min, "y", m(Sub, PANEL_TILE[1], "y")),
                    m(
                        Min,
                        Math::unary(Abs, m(Sub, "y", 1.0)),
                        Math::unary(Abs, m(Sub, "y", 1.1)),
                    ),
                ),
            ),
        )
        .node("edge", m(Min, "seam_x", "seam_y"))
        .node(
            "hatch",
            m(
                Mul,
                m(Mul, "upper", band("x", 0.6, 1.2)),
                ramp("edge", 0.004, 0.001),
            ),
        )
        .node(
            "louvre_zone",
            m(Mul, band("x", 1.45, 2.15), band("y", 2.47, 2.7)),
        )
}

/// The fasteners: a head 25 mm in from every seam at a 0.3 m pitch, and a
/// ring round each where dirt gathers.
fn panel_fasteners(g: MaterialGraphBuilder) -> MaterialGraphBuilder {
    use MathOp::{Add, Fract, Max, Mul, Sqrt, Sub};
    // A fastener: its offset from the row 25 mm in from a seam, and from the
    // nearest of a 0.3 m pitch along it (0.311 m up a wall, nine to the
    // repeat, so the rows close).
    let along_y = m(
        Mul,
        m(Sub, Math::unary(Fract, m(Mul, "v", 9.0)), 0.5),
        0.311,
    );
    let along_x = m(Mul, m(Sub, Math::unary(Fract, m(Mul, "u", 8.0)), 0.5), 0.3);
    let radius =
        |a: Math, b: Math| Math::unary(Sqrt, m(Add, m(Mul, a.clone(), a), m(Mul, b.clone(), b)));
    g.node("bolt_v", radius(m(Sub, "seam_x", 0.025), along_y))
        .node("bolt_h", radius(m(Sub, "seam_y", 0.025), along_x))
        .node(
            "bolt_r",
            Mix::new(
                m(MathOp::Min, "bolt_v", "bolt_h"),
                1.0,
                m(Max, "groove", "kick"),
            ),
        )
        // A 14 mm head: three texels across at a 512 bake of the 2.4 m
        // repeat, so it still reads at arm's length once filtered.
        .node("bolts", Math::unary(Sqrt, near("bolt_r", 0.007)))
        .node(
            "bolt_ring",
            m(Mul, near("bolt_r", 0.016), Invert::new("bolts")),
        )
}

/// Seams, fasteners, the hatch's groove and latches, the louvre and the
/// rail groove as one 15 mm relief.
fn panel_relief(g: MaterialGraphBuilder) -> MaterialGraphBuilder {
    use MathOp::{Abs, Add, Fract, Max, Mul, Sqrt, Sub};
    let radius =
        |a: Math, b: Math| Math::unary(Sqrt, m(Add, m(Mul, a.clone(), a), m(Mul, b.clone(), b)));
    // The hatch: a groove 30 mm in, and two latches at its free edge.
    g.node(
        "hatch_groove",
        m(
            Mul,
            "hatch",
            near(Math::unary(Abs, m(Sub, "edge", 0.03)), 0.003),
        ),
    )
    .node(
        "latch_r",
        m(
            MathOp::Min,
            radius(m(Sub, "x", 1.13), m(Sub, "y", 1.42)),
            radius(m(Sub, "x", 1.13), m(Sub, "y", 2.04)),
        ),
    )
    .node("latch", m(Mul, "hatch", near("latch_r", 0.014)))
    .node(
        "latch_slot",
        m(
            Mul,
            "latch",
            near(Math::unary(Abs, m(Sub, "x", 1.13)), 0.0025),
        ),
    )
    .node("slat", Math::unary(Fract, m(Mul, "y", 55.0)))
    .node(
        "louvre",
        m(
            Mul,
            "louvre_zone",
            m(Mul, m(MathOp::Step, 0.7, "slat"), m(Mul, "slat", 1.4)),
        ),
    )
    .node(
        "dent",
        Noise::perlin().periods(32, 32).octaves(3).seed(2401),
    )
    .node(
        "panel_face",
        m(Add, Mix::new(0.7, 0.8, "kick"), remap("dent", -0.02, 0.02)),
    )
    .node(
        "faced",
        Mix::new(
            Mix::new(
                "panel_face",
                m(Add, 0.18, m(Mul, "louvre", 0.4)),
                "louvre_zone",
            ),
            0.08,
            m(Mul, "groove", ramp("edge", 0.004, 0.003)),
        ),
    )
    .node("face", ramp("edge", 0.004, 0.003))
    // The floor and ceiling lines: a shadow gap, the same both sides of the
    // repeat's edge in V, so the wall closes on itself there.
    .node(
        "gap",
        m(
            Max,
            m(MathOp::Step, 0.008, "y"),
            m(MathOp::Step, "y", PANEL_TILE[1] - 0.008),
        ),
    )
    .node(
        "relief",
        m(
            Add,
            m(
                Sub,
                Mix::new(0.3, "faced", "face"),
                m(Add, m(Mul, "hatch_groove", 0.3), m(Mul, "latch_slot", 0.25)),
            ),
            m(
                Add,
                m(Mul, "bolts", 0.2),
                m(Mul, m(Sub, "latch", "latch_slot"), 0.08),
            ),
        ),
    )
    .node("height", Mix::new("relief", 0.3, "gap"))
}

/// Where dirt sits: in the seams and the louvre, rising off the kick band,
/// and in smudges on the band hands reach.
fn panel_grime(g: MaterialGraphBuilder) -> MaterialGraphBuilder {
    use MathOp::{Add, Max, Mul, Sub};
    g.node(
        "dirt",
        Levels::new(Noise::perlin().periods(16, 16).octaves(4).seed(2403)).in_range(0.3, 0.85),
    )
    .node(
        "rise",
        m(Mul, near(m(Sub, "y", 0.15), 0.45), remap("dirt", 0.35, 1.0)),
    )
    .node(
        "smudge",
        m(
            Mul,
            m(Mul, band("y", 0.9, 1.4), m(Sub, 1.0, "groove")),
            Levels::new(Noise::perlin().periods(64, 64).octaves(3).seed(2405)).in_range(0.62, 0.9),
        ),
    )
    // Dirt a few centimetres either side of a seam, thicker where the noise
    // says it was not wiped, so a seam reads as a line of dirt at a metre and
    // not as a hairline.
    .node(
        "seam_dirt",
        m(
            Mul,
            near(m(Sub, "edge", 0.004), 0.035),
            remap("dirt", 0.25, 0.8),
        ),
    )
    .node(
        "grime_field",
        Clamp::new(m(
            Add,
            m(
                Add,
                m(Add, m(Mul, Invert::new("face"), 0.9), "seam_dirt"),
                m(
                    Add,
                    m(Mul, m(Add, "hatch_groove", "louvre_zone"), 0.5),
                    m(Mul, "bolt_ring", 0.7),
                ),
            ),
            m(
                Add,
                m(Max, "rise", m(Mul, "kick", 0.6)),
                m(Mul, "smudge", 0.55),
            ),
        )),
    )
    .node(
        "wear_bias",
        Levels::new(Noise::perlin().periods(16, 16).octaves(4).seed(2407)).in_range(0.35, 0.8),
    )
    .node(
        "chip",
        Levels::new(Noise::value().periods(128, 128).octaves(2).seed(2409)).in_range(0.35, 0.9),
    )
    .node(
        "wear_field",
        Clamp::new(m(
            Mul,
            m(
                Max,
                m(
                    Mul,
                    m(Mul, near(m(Sub, "edge", 0.003), 0.007), "face"),
                    m(Add, 0.4, m(Mul, "chip", 0.8)),
                ),
                m(
                    Max,
                    m(Mul, "bolts", 1.1),
                    m(Mul, "kick", m(Mul, "chip", 0.45)),
                ),
            ),
            m(Add, 0.6, m(Mul, "wear_bias", 0.6)),
        )),
    )
}

/// The paint, the kick band's composite, bare metal where it is worn, and
/// the grime over all three.
fn panel_paint(g: MaterialGraphBuilder) -> MaterialGraphBuilder {
    use MathOp::{Add, Floor, Fract, Mul};
    g.node(
        "panel_id",
        Math::unary(
            Fract,
            m(
                Mul,
                m(
                    Add,
                    m(
                        Add,
                        Math::unary(Floor, m(MathOp::Div, "x", 0.6)),
                        m(Mul, "upper", 5.0),
                    ),
                    m(Mul, "top", 11.0),
                ),
                0.618,
            ),
        ),
    )
    // Each panel a shade of its own, re-sprayed or replaced at a different
    // time, and a slow mottle over all of them.
    .node(
        "tone",
        m(
            Mul,
            remap("panel_id", 0.9, 1.08),
            remap(
                Noise::perlin().periods(8, 8).octaves(3).seed(2411),
                0.9,
                1.06,
            ),
        ),
    )
    .node(
        "scuffs",
        Scratches::new()
            .count(700)
            .length(0.02)
            .width(0.0006)
            .angle_spread(40.0)
            .seed(2413),
    )
    .node(
        "kick_color",
        m(
            Add,
            [0.055, 0.056, 0.06],
            m(Mul, "scuffs", [0.08, 0.08, 0.08]),
        ),
    )
    // The paint as baked shares the live colours only scale: `color` over
    // the panels, `accent` in the groove, and what neither tints (the kick
    // band, the seams and the shadow gaps) as it is. A compiled twin with
    // every parameter live then binds these planes, the tone and the two
    // fields the live amounts threshold, and no more.
    .node(
        "open",
        m(Mul, m(Mul, "face", Invert::new("kick")), Invert::new("gap")),
    )
    .node(
        "paint_share",
        m(Mul, m(Mul, "open", Invert::new("groove")), "tone"),
    )
    .node("accent_share", m(Mul, m(Mul, "open", "groove"), "tone"))
    .node(
        "fixed",
        Mix::new(
            Mix::new([0.04, 0.04, 0.042], m(Mul, "kick_color", "kick"), "face"),
            [0.03, 0.03, 0.032],
            "gap",
        ),
    )
    .node(
        "painted",
        m(
            Add,
            m(
                Add,
                m(Mul, p("color"), "paint_share"),
                m(Mul, p("accent"), "accent_share"),
            ),
            "fixed",
        ),
    )
}

/// Bare metal where the paint is worn and the grime over all of it, each a
/// baked field the live `wear` and `grime` threshold or scale.
fn panel_finish(g: MaterialGraphBuilder) -> MaterialGraphBuilder {
    use MathOp::{Mul, Sub};
    g.node("paintable", m(Mul, "face", Invert::new("gap")))
        .node("wear_masked", m(Mul, "wear_field", "paintable"))
        .node("grime_masked", m(Mul, "grime_field", Invert::new("gap")))
        .node(
            "stripped",
            ramp("wear_masked", m(Sub, 1.0, p("wear")), 0.06),
        )
        .node(
            "soiled",
            Clamp::new(m(Mul, "grime_masked", m(Mul, p("grime"), 1.8))),
        )
        // Satin paint that each panel's own shade takes a little up or down.
        .node(
            "rough_base",
            Mix::new(
                Mix::new(
                    m(MathOp::Add, 0.42, m(Mul, m(Mul, "tone", "face"), 0.12)),
                    0.72,
                    "kick",
                ),
                0.8,
                "gap",
            ),
        )
        .node(
            "color_out",
            m(
                Mul,
                Mix::new("painted", m(Mul, [0.5, 0.51, 0.52], "tone"), "stripped"),
                m(Sub, 1.0, m(Mul, "soiled", 0.72)),
            ),
        )
        .node(
            "roughness",
            Mix::new(
                m(MathOp::Add, "rough_base", m(Mul, "soiled", 0.22)),
                0.35,
                "stripped",
            ),
        )
        .node("metallic", m(Mul, "stripped", 1.0))
}

/// Steel bar grating on a 1.2 m tile over a dark sub-floor, with its height
/// for parallax.
///
/// A 40 mm perimeter rail frames the tile. Inside it, 5 mm bearing bars run
/// along U at a 30 mm pitch and 4 mm cross rods cross them every 100 mm.
/// Bars stand at the top of the height, rods at 0.85 of it and the voids at
/// the bottom, so a parallax map reads the grating as open. Through the
/// voids the sub-floor shows at an albedo of 0.02 to 0.05 times `void`, in
/// low blobs where pipes run below. `wear` polishes the bar tops where feet
/// go. `color` is the steel.
#[must_use]
pub fn deck_grating() -> MaterialGraph {
    use MathOp::{Max, Mul, Sub};
    let g = MaterialGraph::builder("library:deck-grating")
        .param(Param::color("color", [0.36, 0.37, 0.38]))
        .param(Param::float("void", 1.0).range(0.0, 2.0))
        .param(Param::float("wear", 0.5).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("x", m(Mul, "u", GRATING_TILE))
        .node("y", m(Mul, "v", GRATING_TILE))
        .node(
            "rim",
            m(
                MathOp::Min,
                to_multiple("x", GRATING_TILE),
                to_multiple("y", GRATING_TILE),
            ),
        )
        .node("rail", near(m(Sub, "rim", 0.04), 0.0012))
        .node("bar", near(m(Sub, to_multiple("y", 0.03), 0.0025), 0.0012))
        .node("rod", near(m(Sub, to_multiple("x", 0.1), 0.002), 0.0012))
        .node("steel", m(Max, m(Max, "rail", "bar"), "rod"))
        .node("height", m(Max, m(Max, "rail", "bar"), m(Mul, "rod", 0.85)));
    let g = grating_finish(g);
    finish_on(
        g,
        PbrOutput::new()
            .base_color("color_out")
            .roughness("roughness")
            .metallic("metallic"),
        [GRATING_TILE; 2],
        0.03,
    )
}

/// The grating's steel, the sub-floor seen through it, and the polish.
fn grating_finish(g: MaterialGraphBuilder) -> MaterialGraphBuilder {
    use MathOp::{Add, Mul};
    g.node(
        "pipes",
        Levels::new(Noise::perlin().periods(4, 2).octaves(2).seed(2421)).in_range(0.3, 0.75),
    )
    .node(
        "void_color",
        m(
            Mul,
            m(
                Add,
                [0.02, 0.021, 0.024],
                m(Mul, "pipes", [0.03, 0.03, 0.032]),
            ),
            p("void"),
        ),
    )
    .node(
        "polish",
        m(
            Mul,
            m(Mul, "height", p("wear")),
            remap(
                Noise::perlin().periods(4, 4).octaves(3).seed(2423),
                0.2,
                1.0,
            ),
        ),
    )
    .node(
        "dirt",
        Levels::new(Noise::perlin().periods(16, 16).octaves(4).seed(2425)).in_range(0.4, 0.9),
    )
    .node(
        "steel_color",
        m(
            Mul,
            Mix::new(p("color"), [0.62, 0.62, 0.62], m(Mul, "polish", 0.7)),
            m(Add, 0.75, m(Mul, Invert::new("dirt"), 0.25)),
        ),
    )
    .node("color_out", Mix::new("void_color", "steel_color", "steel"))
    .node(
        "roughness",
        Mix::new(
            0.92,
            m(Add, Mix::new(0.5, 0.24, "polish"), m(Mul, "dirt", 0.15)),
            "steel",
        ),
    )
    // Galvanised: a zinc skin that reads as much by the light on it as by
    // what it reflects, so a bar is bright against its void under a lamp in
    // a room with nothing bright to mirror.
    .node(
        "metallic",
        m(Mul, "steel", m(MathOp::Add, 0.3, m(Mul, "polish", 0.4))),
    )
}

/// Worn paint over steel: 45° stripes of `color_a` and `color_b`, or
/// `color_a` alone when `stripes` is 0.
///
/// The stripes are `stripe` metres wide, measured across them. A repeat
/// holds a whole number of stripe pairs across its diagonal, the nearest to
/// what `stripe` asks, so the paint tiles whatever the width; at the default
/// 0.1 m it is exact. Wear chips the paint at the stripe edges first, then
/// takes it down to the steel in broad patches where the traffic goes, with
/// scratches through those; dirt settles over the lot and thickest there.
#[must_use]
pub fn hazard_paint() -> MaterialGraph {
    use MathOp::{Add, Div, Floor, Fract, Mul, Sub};
    let g = MaterialGraph::builder("library:hazard-paint")
        .param(Param::color("color_a", [0.80, 0.56, 0.04]))
        .param(Param::color("color_b", [0.035, 0.035, 0.035]))
        .param(Param::float("stripe", 0.1).range(0.02, 0.5))
        .param(Param::float("stripes", 1.0).range(0.0, 1.0))
        .param(Param::float("wear", 0.4).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        // Stripe pairs across the diagonal: the tile's diagonal over a pair's
        // width along it, rounded.
        .node(
            "pairs",
            Math::unary(
                Floor,
                m(
                    Add,
                    m(
                        Div,
                        HAZARD_TILE,
                        m(Mul, p("stripe"), 2.0 * std::f32::consts::SQRT_2),
                    ),
                    0.5,
                ),
            ),
        )
        .node(
            "phase",
            Math::unary(Fract, m(Mul, m(Add, "u", "v"), "pairs")),
        )
        .node(
            "stripe_b",
            m(Mul, m(MathOp::Step, 0.5, "phase"), p("stripes")),
        )
        // Distance to the nearest stripe edge, in metres across the stripes.
        .node(
            "edge",
            m(
                Mul,
                m(
                    MathOp::Min,
                    Math::unary(MathOp::Abs, m(Sub, "phase", 0.5)),
                    m(MathOp::Min, "phase", m(Sub, 1.0, "phase")),
                ),
                m(Mul, p("stripe"), 2.0),
            ),
        );
    let g = hazard_finish(hazard_wear(g));
    finish_on(
        g,
        PbrOutput::new()
            .base_color("color_out")
            .roughness("roughness")
            .metallic("metallic"),
        [HAZARD_TILE; 2],
        0.002,
    )
}

/// Where the hazard paint has worn through: chips along the stripe edges,
/// and knocks and scratches gathered in patches of traffic.
fn hazard_wear(g: MaterialGraphBuilder) -> MaterialGraphBuilder {
    use MathOp::{Add, Max, Mul, Sub};
    // Chips a few centimetres across, broken at the edge by a finer fleck,
    // and broad patches where feet and trolleys took the paint down: the
    // wear gathers in places and is not a pattern laid evenly over the lot.
    g.node(
        "chip",
        Levels::new(m(
            Add,
            m(Mul, Noise::perlin().period(32).octaves(3).seed(2431), 0.75),
            m(Mul, Noise::value().period(128).octaves(2).seed(2439), 0.25),
        ))
        .in_range(0.35, 0.9),
    )
    .node(
        "traffic",
        Levels::new(Noise::perlin().period(4).octaves(4).seed(2441)).in_range(0.45, 0.85),
    )
    .node(
        "scratch",
        Scratches::new()
            .count(160)
            .length(0.08)
            .width(0.0015)
            .angle_spread(50.0)
            .seed(2433),
    )
    .node(
        "wear_field",
        Clamp::new(m(
            Max,
            m(
                Mul,
                m(Mul, near("edge", 0.025), p("stripes")),
                m(Add, 0.2, m(Mul, "chip", 1.0)),
            ),
            m(
                Max,
                m(Mul, "scratch", m(Mul, "traffic", 0.9)),
                m(Mul, "chip", m(Add, 0.35, m(Mul, "traffic", 0.55))),
            ),
        )),
    )
    .node(
        "worn",
        ramp("wear_field", m(Sub, 1.0, m(Mul, p("wear"), 0.8)), 0.05),
    )
}

/// The hazard paint's colours, the steel under its chips, and its dirt.
fn hazard_finish(g: MaterialGraphBuilder) -> MaterialGraphBuilder {
    use MathOp::{Add, Mul, Sub};
    g.node(
        "dirt",
        Levels::new(Noise::perlin().period(8).octaves(4).seed(2435)).in_range(0.35, 0.9),
    )
    .node(
        "tone",
        remap(Noise::perlin().period(16).octaves(3).seed(2437), 0.9, 1.05),
    )
    // Dirt trodden into the paint where the traffic is.
    .node(
        "paint",
        m(
            Mul,
            Mix::new(p("color_a"), p("color_b"), "stripe_b"),
            m(
                Mul,
                "tone",
                m(
                    Sub,
                    1.0,
                    m(Mul, "dirt", m(Add, 0.25, m(Mul, "traffic", 0.35))),
                ),
            ),
        ),
    )
    .node("steel", m(Mul, [0.34, 0.345, 0.35], "tone"))
    .node("color_out", Mix::new("paint", "steel", "worn"))
    .node(
        "roughness",
        Mix::new(m(Add, 0.5, m(Mul, "dirt", 0.2)), 0.36, "worn"),
    )
    .node("metallic", m(MathOp::Mul, "worn", 1.0))
    .node("height", Mix::new(1.0, 0.2, "worn"))
}

/// The viewport glass's repeat: a little over a cabin viewport's width, so a
/// pane shows one reflected streak and not a pattern.
pub const VIEWPORT_GLASS_TILE: f32 = 1.6;

/// A station viewport's pane, drawn blended over space: thick glass that has
/// been looked through for years.
///
/// The base colour is the pane's own cover, as `library:window-glass`'s is:
/// near white where it is clean, down to 0.6 where `smudge` lays grease, so
/// a smudge covers more of the view behind than the clear glass round it.
/// Smudges are blotches a few centimetres across, where hands and faces have
/// been, in a broad haze that is thicker in some parts of the pane than in
/// others. `streak` lays a reflection across the pane: a soft diagonal band
/// fading over a sixth of the repeat either side of its middle, with a thin
/// line beside it, the room's strip caught in the glass, uneven where the
/// haze is.
///
/// The emissive map is that reflection and the light the prints catch, zero
/// on clean glass and under the haze alone: the definition's emissive is the room's light, and the map
/// puts it where glass shows it instead of over the whole pane. Not metal.
#[must_use]
pub fn viewport_glass() -> MaterialGraph {
    use MathOp::{Abs, Add, Fract, Max, Mul, Sub};
    MaterialGraph::builder("library:viewport-glass")
        .param(Param::float("smudge", 0.6).range(0.0, 1.0))
        .param(Param::float("streak", 0.5).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node(
            "haze",
            Levels::new(Noise::perlin().period(2).octaves(3).seed(2441)).in_range(0.3, 0.8),
        )
        .node(
            "prints",
            Levels::new(Noise::perlin().period(32).octaves(3).seed(2443)).in_range(0.6, 0.76),
        )
        .node("grease", m(Mul, m(Mul, "prints", "haze"), p("smudge")))
        .node(
            "dirt",
            m(Max, m(Mul, m(Mul, "haze", 0.35), p("smudge")), "grease"),
        )
        // Distance across the diagonal from the streak's middle, in shares
        // of the repeat: `u + v` is whole at every corner, so it tiles.
        .node(
            "across",
            Math::unary(Abs, m(Sub, Math::unary(Fract, m(Add, "u", "v")), 0.5)),
        )
        .node("broad", near("across", 0.16))
        .node(
            "band",
            m(
                Max,
                m(Mul, "broad", "broad"),
                m(
                    Mul,
                    near(Math::unary(Abs, m(Sub, "across", 0.2)), 0.012),
                    0.4,
                ),
            ),
        )
        .node(
            "reflection",
            m(Mul, m(Mul, "band", p("streak")), remap("haze", 0.55, 1.0)),
        )
        .node("color", Mix::new([1.0, 1.0, 1.0], [0.6, 0.6, 0.59], "dirt"))
        .node("roughness", m(Add, 0.04, m(Mul, "dirt", 0.3)))
        .node(
            "glow",
            Clamp::new(m(Add, "reflection", m(Mul, "grease", 0.3))),
        )
        .tile_metres([VIEWPORT_GLASS_TILE; 2])
        .output(
            PbrOutput::new()
                .base_color("color")
                .roughness("roughness")
                .metallic(0.0)
                .emissive("glow"),
        )
        .into_graph()
}
