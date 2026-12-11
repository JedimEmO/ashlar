//! The yard's and the barn's surfaces: wicker, straw, weathered wood, rope and
//! drystone.
//!
//! Each is drawn for a thing seen at a metre, as the cloths are, with every
//! repeat chosen so a 512 bake holds the unit it is made of: a withy, a straw
//! stem, a strand of rope, a growth line, a field stone. The shape of the
//! thing itself (a basket's rim, a hurdle's sails, a bale's corners, a wall's
//! batter) is geometry; what is here is what the eye reads on its faces.
//!
//! A selector parameter (`pattern`, `form`, `finish`) takes whole numbers.
//! Between two of them the graph blends the two drawings, which is a picture
//! of neither, so a definition sets one.

use super::surfaces::{finish, m, p, remap};
use crate::{
    Channel, Input, MaterialGraph, MaterialGraphBuilder, MathOp, Param, PbrOutput,
    nodes::{
        Clamp, Colorize, Decompose, Invert, Levels, Math, Mix, Noise, OcclusionFromHeight, Uv,
        Voronoi, VoronoiOutput, Warp,
    },
};

/// `input` taken from `low..high` to `0..1`, clamped.
fn ramp(input: impl Into<Input>, low: f32, high: f32) -> Levels {
    Levels::new(input).in_range(low, high)
}

/// A fresh value in `0..1` from a whole number, by the sine hash the board
/// lattice uses.
fn hash(x: impl Into<Input>, scale: f32, bias: f32) -> Math {
    Math::unary(
        MathOp::Fract,
        m(
            MathOp::Mul,
            Math::unary(MathOp::Sin, m(MathOp::Add, m(MathOp::Mul, x, scale), bias)),
            4375.31,
        ),
    )
}

/// One where the selector parameter `name` is `k`, falling to zero a whole
/// step either side.
fn is(name: &str, k: f32) -> Clamp {
    Clamp::new(m(
        MathOp::Sub,
        1.0,
        Math::unary(MathOp::Abs, m(MathOp::Sub, p(name), k)),
    ))
}

/// The height of a round section across `across` in `-1..1`: one on the
/// crown, zero at the sides, a half circle between.
fn round(across: impl Into<Input> + Clone) -> Math {
    Math::unary(
        MathOp::Sqrt,
        m(MathOp::Sub, 1.0, m(MathOp::Mul, across.clone(), across)),
    )
}

/// `x` taken whole numbers modulo `n`, so an index counted from the repeat's
/// origin is the same at both seams.
fn modulo(x: impl Into<Input>, n: impl Into<Input> + Clone) -> Math {
    m(
        MathOp::Mul,
        Math::unary(MathOp::Fract, m(MathOp::Div, x, n.clone())),
        n,
    )
}

/// The occlusion and the output of a graph whose repeat is not square, with
/// the normal drawn at `strength` (metres of relief per unit height per UV
/// unit) and the occlusion read at the same scale.
fn finish_tiled(
    g: MaterialGraphBuilder,
    output: PbrOutput,
    tile: [f32; 2],
    strength: f32,
) -> MaterialGraph {
    g.node("physical_height", m(MathOp::Mul, "height", strength))
        .node(
            "ao",
            OcclusionFromHeight::new("physical_height").radius(0.012),
        )
        .tile_metres(tile)
        .output(
            output
                .height("height")
                .occlusion("ao")
                .normal_strength(strength),
        )
        .into_graph()
}

/// Withies across [`wicker`]'s repeat, along `V`.
const WITHIES: f32 = 32.0;

/// The repeat of [`wicker`], metres.
const WICKER_TILE: f32 = 0.25;

/// Woven willow: a basket, a lobster pot's side, a hurdle (`library:wicker`).
///
/// Thirty-two withies run along `U` across a quarter-metre repeat, a little
/// under eight millimetres each, and weave in front of one stake and behind
/// the next. Each withy is round in section, its own shade of willow, and is
/// joined to the next length somewhere along the row; a dark gap shows
/// between two withies, and the stakes show where a withy passes behind.
/// `peel` is the share of the crowns rubbed through the bark to the buff wood
/// under it.
///
/// `pattern` picks the weave:
///
/// - 0, stake-and-strand: eight stakes a repeat, 31 mm apart, each row
///   passing the other way round them from the row under it;
/// - 1, randed: the same withies on an odd count of stakes, so the weave
///   steps half a stake a row and spirals, with the stakes hidden behind it;
/// - 2, wattle: four sails a repeat and rods of uneven girth with their bark
///   on, for a hurdle or a wall laid at a larger repeat (at 0.6 m a rod is 15
///   to 19 mm and the sails 15 cm apart).
///
/// Extras: `stakes` (one where a stake is in front) and `peeled`.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one graph, in field dependency order"
)]
pub fn wicker() -> MaterialGraph {
    use MathOp::{Add, Div, Floor, Fract, Max, Mul, Sin, Step, Sub};
    let g = MaterialGraph::builder("library:wicker")
        .param(Param::float("pattern", 0.0).range(0.0, 2.0))
        .param(Param::color("color", [0.26, 0.15, 0.065]))
        .param(Param::float("peel", 0.3).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("randed", is("pattern", 1.0))
        .node("wattle", is("pattern", 2.0))
        .node("vr", m(Mul, "v", WITHIES))
        .node("row", Math::unary(Floor, "vr"))
        .node("lv", Math::unary(Fract, "vr"))
        .node(
            "parity",
            m(Mul, Math::unary(Fract, m(Mul, "row", 0.5)), 2.0),
        )
        // A withy within a tenth of its neighbours' girth; a wattle rod
        // within two fifths.
        .node(
            "girth",
            m(
                Sub,
                1.0,
                m(
                    Mul,
                    hash("row", 0.1731, 0.391),
                    Mix::new(0.12, 0.4, "wattle"),
                ),
            ),
        )
        .node("across", m(Div, m(Sub, m(Mul, "lv", 2.0), 1.0), "girth"))
        .node("section", round("across"))
        .node("stakes", Mix::new(8.0, 4.0, "wattle"))
        .node(
            "offset",
            Mix::new(
                m(Mul, "parity", 0.5),
                Math::unary(Fract, m(Mul, "row", 0.25)),
                "randed",
            ),
        )
        // One where the withy passes in front of a stake, zero behind it; the
        // stakes stand at whole multiples of a spacing.
        .node(
            "weave",
            m(
                Add,
                0.5,
                m(
                    Mul,
                    Math::unary(
                        Sin,
                        m(
                            Add,
                            m(Mul, m(Mul, "u", "stakes"), 0.5),
                            m(Add, "offset", 0.25),
                        ),
                    ),
                    0.5,
                ),
            ),
        )
        .node("su", Math::unary(Fract, m(Add, m(Mul, "u", "stakes"), 0.5)))
        .node(
            "stake_across",
            m(Div, m(Sub, "su", 0.5), Mix::new(0.16, 0.1, "wattle")),
        )
        .node(
            "stake_h",
            m(Mul, round("stake_across"), Mix::new(0.62, 0.25, "randed")),
        )
        .node(
            "withy_h",
            m(Mul, "section", m(Add, 0.42, m(Mul, "weave", 0.48))),
        )
        .node("stakes_mask", m(Step, "stake_h", "withy_h"))
        .node("body", m(Max, "withy_h", "stake_h"))
        // Where one length of withy ends and the next begins, staggered by the
        // row so no joint runs up the basket.
        .node(
            "piece",
            modulo(
                Math::unary(Floor, m(Add, m(Mul, "u", 2.0), hash("row", 0.3713, 0.2271))),
                2.0,
            ),
        )
        .node(
            "withy_shade",
            hash(m(Add, "row", m(Mul, "piece", 32.0)), 0.7131, 0.113),
        )
        .node(
            "stake_index",
            modulo(
                Math::unary(Floor, m(Add, m(Mul, "u", "stakes"), 0.5)),
                "stakes",
            ),
        )
        .node("stake_shade", hash("stake_index", 1.913, 0.77))
        .node(
            "shade",
            Mix::new("withy_shade", "stake_shade", "stakes_mask"),
        )
        // The fibre along a withy, as one tone: with every parameter live a
        // shader binds each field a parameter reads as a texture of its own.
        .node(
            "fibre",
            remap(
                Noise::perlin().periods(8, 256).octaves(2).seed(1101),
                0.9,
                1.08,
            ),
        )
        // A peel spot's own number, raised by one outside it, so one field
        // says both where the spots are and which of them are rubbed.
        .node(
            "peel_g",
            m(
                Add,
                Voronoi::new()
                    .periods(16, 64)
                    .jitter(0.9)
                    .seed(1103)
                    .output(VoronoiOutput::Cell),
                ramp(
                    Voronoi::new().periods(16, 64).jitter(0.9).seed(1103),
                    0.18,
                    0.4,
                ),
            ),
        )
        // Rubbed through on the crown of a withy in front, where a hand or a
        // load wears it.
        .node(
            "peeled",
            m(
                Mul,
                Clamp::new(m(Mul, m(Sub, m(Mul, p("peel"), 0.7), "peel_g"), 8.0)),
                m(Mul, ramp("body", 0.6, 0.78), Invert::new("stakes_mask")),
            ),
        )
        .node("bark", m(Mul, p("color"), remap("shade", 0.62, 1.25)))
        // Some withies are greener and greyer than the rest, as a bundle of
        // willow is.
        .node(
            "greyed",
            Mix::new(
                "bark",
                Input::color([0.20, 0.17, 0.10]),
                // Hazel rods in a hurdle keep their grey-brown bark.
                Clamp::new(m(
                    MathOp::Add,
                    m(Mul, ramp("withy_shade", 0.7, 0.95), 0.6),
                    m(Mul, "wattle", 0.4),
                )),
            ),
        )
        .node(
            "wood",
            Mix::new("greyed", Input::color([0.46, 0.35, 0.20]), "peeled"),
        )
        .node(
            "albedo",
            Mix::new(
                Input::color([0.012, 0.009, 0.006]),
                // A withy going behind a stake is in its neighbours' shade,
                // which is what makes the over and under read at a metre.
                // The fibre's tone goes on last, a scalar over the colour, so
                // a shader samples it once.
                m(
                    Mul,
                    "wood",
                    m(
                        Mul,
                        Mix::new(Mix::new(0.45, 1.0, "weave"), 1.0, "stakes_mask"),
                        "fibre",
                    ),
                ),
                ramp("body", 0.04, 0.4),
            ),
        )
        .node(
            "roughness",
            Clamp::new(m(
                Sub,
                Mix::new(0.92, 0.6, ramp("body", 0.05, 0.4)),
                m(Mul, "peeled", 0.12),
            )),
        )
        .node(
            "height",
            Clamp::new(m(Add, 0.04, m(Mul, "body", m(Mul, "fibre", 0.86)))),
        );
    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0)
            .extra("stakes", "stakes_mask")
            .extra("peeled", "peeled"),
        WICKER_TILE,
        0.008,
    )
}

/// The repeat of [`straw`], metres.
const STRAW_TILE: f32 = 0.5;

/// Coils across [`straw`]'s coiled form, along `V`.
const STRAW_COILS: f32 = 16.0;

/// Straw: a bale, a thatch's face, a skep (`library:straw`).
///
/// Stems run along `U`, 128 across a half-metre repeat, so a stem is about
/// four millimetres wide: round in section, each its own shade from pale gold
/// to a dull ochre, with dark gaps between them. `weather` greys the straw in
/// broad patches, as a bale left out does.
///
/// `form` picks how the straw lies:
///
/// - 0, loose: long stems, 12 cm between joints, with open gaps;
/// - 1, baled: the stems packed tight, and nearly half of them sheared
///   every three centimetres, each at its own place;
/// - 2, coiled: sixteen round coils of straw stacked along `V`, each bound
///   by split bramble every eight centimetres, the binding slanting across
///   the coil and stepping from one coil to the next: a skep's side, with
///   `U` round the hive.
///
/// Extras: `gaps` and `binding`.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one graph, in field dependency order"
)]
pub fn straw() -> MaterialGraph {
    use MathOp::{Add, Floor, Fract, Mul, Step, Sub};
    let stems = |u: u32, v: u32, seed: u32| Voronoi::new().periods(u, v).jitter(0.85).seed(seed);
    let g = MaterialGraph::builder("library:straw")
        .param(Param::float("form", 0.0).range(0.0, 2.0))
        .param(Param::color("color", [0.48, 0.33, 0.11]))
        .param(Param::float("weather", 0.2).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("baled", is("form", 1.0))
        .node("coiled", is("form", 2.0))
        // One lattice of stems serves every form. The fields below the
        // parameters are few and named, because with every parameter live a
        // shader samples each field a live parameter reads as a texture of
        // its own, and may bind eight.
        .node("edge", stems(4, 128, 1201).output(VoronoiOutput::Edge))
        .node("stem_id", stems(4, 128, 1201).output(VoronoiOutput::Cell))
        .node(
            "streak",
            Noise::perlin().periods(4, 256).octaves(2).seed(1207),
        )
        // The stem's round section, and the dark gap at its sides.
        .node("stem_s", ramp("edge", 0.0, 0.32))
        .node("side_s", Invert::new(ramp("edge", 0.01, 0.05)))
        // A bale's stems are sheared every three centimetres, each stem at
        // its own place along the bale.
        .node(
            "shear_s",
            m(
                Mul,
                Invert::new(ramp(
                    Math::unary(Fract, m(Add, m(Mul, "u", 16.0), m(Mul, "stem_id", 7.31))),
                    0.025,
                    0.06,
                )),
                // Not every stem is cut in every stretch.
                m(Step, Math::unary(Fract, m(Mul, "stem_id", 13.7)), 0.45),
            ),
        )
        // The stems' shades over the colour: a stem in five is a duller
        // ochre, and a few are nearly green.
        .node(
            "figure",
            Mix::new(
                Mix::new(
                    m(
                        Mul,
                        remap("stem_id", 0.72, 1.22),
                        remap("streak", 0.9, 1.08),
                    ),
                    m(
                        Mul,
                        m(
                            Mul,
                            remap("stem_id", 0.72, 1.22),
                            remap("streak", 0.9, 1.08),
                        ),
                        Input::color([0.86, 0.80, 0.62]),
                    ),
                    ramp(hash(m(Mul, "stem_id", 97.0), 0.37, 0.11), 0.8, 0.85),
                ),
                m(
                    Mul,
                    remap("stem_id", 0.72, 1.22),
                    Input::color([0.80, 0.86, 0.55]),
                ),
                ramp(hash(m(Mul, "stem_id", 61.0), 0.53, 0.29), 0.93, 0.97),
            ),
        )
        .node(
            "grey_s",
            m(
                Mul,
                Input::color([0.20, 0.19, 0.17]),
                remap("stem_id", 0.85, 1.15),
            ),
        )
        .node(
            "weather_s",
            remap(
                ramp(
                    Noise::perlin().periods(4, 4).octaves(3).seed(1209),
                    0.3,
                    0.7,
                ),
                0.5,
                1.4,
            ),
        )
        .node(
            "stem",
            m(
                Mul,
                "stem_s",
                Invert::new(m(Mul, m(Mul, "shear_s", "baled"), 0.6)),
            ),
        )
        .node(
            "gaps",
            Clamp::new(m(
                Add,
                m(Mul, "side_s", Mix::new(1.0, 0.55, "baled")),
                m(Mul, m(Mul, "shear_s", "baled"), 0.6),
            )),
        )
        // Coils: a round section across each, and the binding.
        .node("cv", m(Mul, "v", STRAW_COILS))
        .node("coil", Math::unary(Floor, "cv"))
        .node("lc", Math::unary(Fract, "cv"))
        .node("coil_section", round(m(Sub, m(Mul, "lc", 2.0), 1.0)))
        .node(
            "wrap",
            Math::unary(
                Fract,
                m(
                    Add,
                    m(Add, m(Mul, "u", 6.0), m(Mul, "lc", 0.35)),
                    hash("coil", 0.6131, 0.27),
                ),
            ),
        )
        .node(
            "binding",
            m(
                Mul,
                m(Mul, m(Step, 0.1, "wrap"), ramp("coil_section", 0.25, 0.4)),
                "coiled",
            ),
        )
        .node(
            "greyed",
            Mix::new(
                m(Mul, p("color"), "figure"),
                "grey_s",
                Clamp::new(m(Mul, p("weather"), "weather_s")),
            ),
        )
        .node(
            "bramble",
            m(
                Mul,
                Input::color([0.20, 0.12, 0.06]),
                Mix::new(0.8, 1.15, "stem_s"),
            ),
        )
        .node(
            "stalks",
            Mix::new(
                "greyed",
                Input::color([0.02, 0.015, 0.008]),
                m(
                    Add,
                    m(Mul, "gaps", 0.6),
                    m(
                        Mul,
                        Invert::new(ramp("coil_section", 0.0, 0.6)),
                        m(Mul, "coiled", 0.8),
                    ),
                ),
            ),
        )
        .node("albedo", Mix::new("stalks", "bramble", "binding"))
        .node(
            "roughness",
            Clamp::new(m(
                Add,
                Mix::new(0.58, 0.68, p("weather")),
                m(Add, m(Mul, "gaps", 0.25), m(Mul, "binding", -0.12)),
            )),
        )
        .node("loose_h", m(Add, 0.22, m(Mul, "stem", 0.6)))
        .node(
            "coil_h",
            m(
                Add,
                m(Add, 0.05, m(Mul, "coil_section", 0.6)),
                m(
                    Add,
                    m(Mul, m(Mul, "stem", "coil_section"), 0.15),
                    m(Mul, "binding", 0.12),
                ),
            ),
        )
        .node(
            "height",
            Clamp::new(Mix::new("loose_h", "coil_h", "coiled")),
        );
    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0)
            .extra("gaps", "gaps")
            .extra("binding", "binding"),
        STRAW_TILE,
        0.012,
    )
}

/// The repeat of [`weathered_wood`], metres: a metre along the grain and a
/// quarter across it.
pub const WEATHERED_TILE: [f32; 2] = [1.0, 0.25];

/// Growth lines across [`weathered_wood`]'s repeat, along `V`.
const WEATHERED_LINES: f32 = 24.0;

/// Timber left out in the weather: a fence, a gate, a trough, a cart
/// (`library:weathered-wood`).
///
/// Grain runs along `U`: 24 growth lines across a quarter-metre repeat,
/// about a centimetre apart, bent by a slow sweep. Weather has worn the soft
/// earlywood back between them, so each line stands as a ridge with a dark
/// furrow beside it, and long drying checks open along the grain. `silver`
/// turns the brown wood to the grey of old oak, palest on the ridges;
/// `lichen` scatters grey-green and orange crusts.
///
/// `finish` picks how the face was made: 0 sawn (flat, with faint saw marks
/// across the grain), 1 riven (a broad wave across the face and sharper
/// ridges), 2 a split face (torn fibres in deep relief).
///
/// The repeat is a metre by a quarter ([`WEATHERED_TILE`]), so a board's
/// grain runs a metre before it repeats; a definition that changes it keeps
/// the shape.
///
/// Extras: `checks`, `lichen` and `ridges`.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one graph, in field dependency order"
)]
pub fn weathered_wood() -> MaterialGraph {
    use MathOp::{Abs, Add, Div, Fract, Max, Mul, Pow, Sin, Step, Sub};
    let g = MaterialGraph::builder("library:weathered-wood")
        .param(Param::float("finish", 0.0).range(0.0, 2.0))
        .param(Param::color("color", [0.20, 0.12, 0.06]))
        .param(Param::float("silver", 0.6).range(0.0, 1.0))
        .param(Param::float("lichen", 0.3).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node("riven", is("finish", 1.0))
        .node("split", is("finish", 2.0))
        .node(
            "sweep",
            Noise::perlin()
                .periods(1, 2)
                .octaves(2)
                .persistence(0.5)
                .seed(1301),
        )
        .node("lean", Noise::perlin().periods(4, 4).octaves(2).seed(1303))
        .node(
            "phase",
            m(
                Add,
                m(Mul, "v", WEATHERED_LINES),
                m(
                    Add,
                    m(Mul, m(Sub, "sweep", 0.5), 5.0),
                    m(Mul, m(Sub, "lean", 0.5), 1.2),
                ),
            ),
        )
        .node("line", Math::unary(Fract, "phase"))
        // The latewood ridge, with a steep side and a long slope back into
        // the next furrow, as weathered oak wears.
        .node(
            "ridges",
            m(
                Mul,
                Math::new(Pow, ramp("line", 0.35, 0.82), 1.4),
                Invert::new(ramp("line", 0.84, 1.0)),
            ),
        )
        // The furrow: the narrow groove the weather opens where one year's
        // latewood meets the next year's soft earlywood.
        .node(
            "furrow",
            Invert::new(ramp(
                Math::unary(Abs, m(Sub, Math::unary(Fract, m(Add, "phase", 0.5)), 0.5)),
                0.03,
                0.11,
            )),
        )
        .node(
            "fibre",
            ramp(
                Noise::perlin().periods(16, 128).octaves(2).seed(1305),
                0.2,
                0.8,
            ),
        )
        .node("torn", Noise::perlin().periods(8, 64).octaves(3).seed(1307))
        .node("wave", Noise::perlin().periods(2, 2).octaves(2).seed(1309))
        // Saw marks: faint kerf lines across the grain every eight
        // millimetres.
        .node(
            "kerf",
            m(Add, 0.5, m(Mul, Math::unary(Sin, m(Mul, "u", 128.0)), 0.5)),
        )
        // Drying checks: three lines across the quarter metre, each open
        // over a few tenths of a metre where its gate is high.
        .node(
            "check_wander",
            Noise::perlin().periods(4, 4).octaves(2).seed(1311),
        )
        .node(
            "check_line",
            Math::unary(
                Abs,
                m(
                    Sub,
                    Math::unary(
                        Fract,
                        m(
                            Add,
                            m(Mul, "v", 3.0),
                            m(Mul, m(Sub, "check_wander", 0.5), 0.25),
                        ),
                    ),
                    0.5,
                ),
            ),
        )
        .node(
            "check_gate",
            Noise::perlin().periods(4, 2).octaves(2).seed(1313),
        )
        .node("check_open", m(Mul, ramp("check_gate", 0.5, 0.7), 0.014))
        .node(
            "checks",
            Clamp::new(m(Div, m(Sub, "check_open", "check_line"), 0.004)),
        )
        .node(
            "weather",
            Noise::perlin().periods(4, 2).octaves(3).seed(1315),
        )
        .node(
            "silvered",
            Clamp::new(m(
                Mul,
                p("silver"),
                remap(ramp("weather", 0.3, 0.7), 0.75, 1.3),
            )),
        )
        .node(
            "brown",
            m(
                Mul,
                p("color"),
                m(
                    Mul,
                    Mix::new(Mix::new(1.0, 0.8, "ridges"), 0.4, "furrow"),
                    remap("fibre", 0.85, 1.1),
                ),
            ),
        )
        // Silvered wood is palest on the ridges, which the weather bleaches,
        // and dark down the furrows, which hold the dirt.
        .node(
            "grey",
            m(
                Mul,
                Mix::new(
                    Mix::new(
                        Input::color([0.25, 0.24, 0.225]),
                        Input::color([0.37, 0.36, 0.34]),
                        "ridges",
                    ),
                    Input::color([0.06, 0.055, 0.05]),
                    "furrow",
                ),
                remap("fibre", 0.86, 1.1),
            ),
        )
        .node("wood", Mix::new("brown", "grey", "silvered"))
        // Lichen grows in colonies: where a board stays damp it takes, and a
        // hand's breadth on it is bare. A crust is a rosette a centimetre or
        // two across with a lobed edge, each its own size, and specks of young
        // ones lie round the colonies. The colonies wander over the repeat, so
        // the crusts do not stand in rows, and seen from afar a board is
        // mottled where they are and plain where they are not.
        .node(
            "lichen_patch",
            ramp(
                Noise::perlin().periods(4, 1).octaves(4).seed(1323),
                0.44,
                0.7,
            ),
        )
        .node(
            "lichen_wander",
            remap(
                Noise::perlin().periods(32, 8).octaves(2).seed(1321),
                -1.0,
                1.0,
            ),
        )
        .node(
            "lichen_cells",
            Warp::new(
                Voronoi::new().periods(32, 8).jitter(0.95).seed(1317),
                "lichen_wander",
            )
            .amount(0.008),
        )
        .node(
            "lichen_id",
            Warp::new(
                Voronoi::new()
                    .periods(32, 8)
                    .jitter(0.95)
                    .seed(1317)
                    .output(VoronoiOutput::Cell),
                "lichen_wander",
            )
            .amount(0.008),
        )
        .node(
            "lichen_rim",
            Noise::perlin().periods(128, 32).octaves(2).seed(1319),
        )
        // How far a crust reaches from its middle, a fifth to a half of its cell.
        .node(
            "lichen_size",
            m(
                Add,
                0.18,
                m(Mul, Math::unary(Fract, m(Mul, "lichen_id", 13.7)), 0.3),
            ),
        )
        .node(
            "lichen_crust",
            m(
                Mul,
                m(
                    Step,
                    m(Mul, m(Mul, p("lichen"), 1.7), "lichen_patch"),
                    "lichen_id",
                ),
                Invert::new(ramp(
                    m(
                        Sub,
                        m(Add, "lichen_cells", m(Mul, m(Sub, "lichen_rim", 0.5), 0.35)),
                        "lichen_size",
                    ),
                    -0.04,
                    0.03,
                )),
            ),
        )
        .node(
            "lichen_speck_id",
            Voronoi::new()
                .periods(64, 16)
                .jitter(0.95)
                .seed(1325)
                .output(VoronoiOutput::Cell),
        )
        .node(
            "lichen_specks",
            m(
                Mul,
                m(
                    Step,
                    m(Mul, m(Mul, p("lichen"), 0.6), "lichen_patch"),
                    "lichen_speck_id",
                ),
                Invert::new(ramp(
                    Voronoi::new().periods(64, 16).jitter(0.95).seed(1325),
                    0.14,
                    0.22,
                )),
            ),
        )
        // Thin crusts let the wood show through a little.
        .node(
            "lichen",
            m(Mul, m(Max, "lichen_crust", "lichen_specks"), 0.88),
        )
        .node(
            "lichen_color",
            Mix::new(
                m(
                    Mul,
                    Input::color([0.21, 0.24, 0.17]),
                    remap("lichen_rim", 0.8, 1.15),
                ),
                Input::color([0.40, 0.21, 0.04]),
                // One crust in eight is the orange one.
                m(Step, Math::unary(Fract, m(Mul, "lichen_id", 7.0)), 0.875),
            ),
        )
        .node("crusted", Mix::new("wood", "lichen_color", "lichen"))
        .node(
            "albedo",
            Mix::new("crusted", Input::color([0.01, 0.009, 0.008]), "checks"),
        )
        .node(
            "relief",
            Mix::new(Mix::new(0.16, 0.24, "riven"), 0.12, "split"),
        )
        .node(
            "face",
            m(
                Add,
                m(
                    Add,
                    m(
                        Sub,
                        m(Add, 0.46, m(Mul, "ridges", "relief")),
                        m(Mul, "furrow", 0.14),
                    ),
                    m(Mul, "fibre", 0.05),
                ),
                m(
                    Add,
                    m(
                        Mul,
                        m(Sub, "kerf", 0.5),
                        // A quarter of what it would be on a square repeat:
                        // along `U` the normal is drawn four times as steep.
                        m(Mul, Invert::new(m(Add, "riven", "split")), 0.008),
                    ),
                    m(
                        Add,
                        m(Mul, m(Sub, "wave", 0.5), m(Mul, "riven", 0.3)),
                        m(Mul, m(Sub, "torn", 0.5), m(Mul, "split", 0.5)),
                    ),
                ),
            ),
        )
        .node(
            "height",
            Clamp::new(m(
                Sub,
                m(Add, "face", m(Mul, "lichen", 0.04)),
                m(Mul, "checks", 0.3),
            )),
        )
        .node(
            "roughness",
            Clamp::new(m(
                Add,
                Mix::new(0.74, 0.86, "silvered"),
                m(Add, m(Mul, "lichen", 0.08), m(Mul, "checks", 0.1)),
            )),
        );
    finish_tiled(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0)
            .extra("checks", "checks")
            .extra("lichen", "lichen")
            .extra("ridges", "ridges"),
        WEATHERED_TILE,
        0.006 / WEATHERED_TILE[1],
    )
}

/// The repeat of [`rope`]: 24 centimetres along the rope, and once round it.
///
/// A sweep's intrinsic `V` is its profile's perimeter taken to `0..1`, so the
/// second number is not metres but one turn round the rope, whatever its
/// girth.
pub const ROPE_TILE: [f32; 2] = [0.24, 1.0];

/// Laid three-strand rope: a well rope, a halter, a washing line, twine
/// (`library:rope`).
///
/// Three strands twist round the rope, each completing a turn in `lay`
/// metres along it, so on the map they are diagonal bands: three across `V`,
/// which is once round, and `0.24 / lay` turns along the repeat, taken to the
/// nearest whole turn so the repeat closes. Each strand is round in section
/// with a dark groove between it and the next, and its yarns twist the other
/// way inside it. `fuzz` raises loose fibres, lighter and rougher.
///
/// The rope's family maps its sweep `UvMode::Intrinsic`, so `U` runs along
/// the rope in metres and `V` round it ([`ROPE_TILE`]).
///
/// Extras: `grooves`.
#[must_use]
pub fn rope() -> MaterialGraph {
    use MathOp::{Add, Div, Floor, Fract, Mul, Sin, Sub};
    let g = MaterialGraph::builder("library:rope")
        .param(Param::color("color", [0.42, 0.32, 0.18]))
        .param(Param::float("lay", 0.04).range(0.015, 0.08))
        .param(Param::float("fuzz", 0.4).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node(
            "turns",
            Math::unary(Floor, m(Add, m(Div, ROPE_TILE[0], p("lay")), 0.5)),
        )
        .node(
            "phase",
            m(Add, m(Mul, "v", 3.0), m(Mul, m(Mul, "u", "turns"), 3.0)),
        )
        .node("strand_t", Math::unary(Fract, "phase"))
        .node("strand", round(m(Sub, m(Mul, "strand_t", 2.0), 1.0)))
        .node("grooves", Invert::new(ramp("strand", 0.05, 0.35)))
        .node("strand_index", modulo(Math::unary(Floor, "phase"), 3.0))
        // The yarns, twisted against the lay at four to a strand.
        .node(
            "yarns",
            m(
                Add,
                0.5,
                m(
                    Mul,
                    Math::unary(
                        Sin,
                        m(Sub, m(Mul, "v", 12.0), m(Mul, m(Mul, "u", "turns"), 9.0)),
                    ),
                    0.5,
                ),
            ),
        )
        .node(
            "fibres",
            Noise::perlin().periods(64, 256).octaves(2).seed(1401),
        )
        .node("hairs", m(Mul, ramp("fibres", 0.62, 0.8), p("fuzz")))
        .node(
            "laid",
            m(
                Mul,
                p("color"),
                m(
                    Mul,
                    remap(hash("strand_index", 0.9137, 0.41), 0.9, 1.08),
                    m(
                        Mul,
                        m(
                            Mul,
                            Mix::new(0.8, 1.0, "yarns"),
                            Mix::new(0.6, 1.0, "strand"),
                        ),
                        remap("fibres", 0.9, 1.08),
                    ),
                ),
            ),
        )
        .node("haired", Mix::new("laid", m(Mul, "laid", 1.3), "hairs"))
        .node(
            "albedo",
            Mix::new("haired", m(Mul, p("color"), 0.12), m(Mul, "grooves", 0.9)),
        )
        .node(
            "roughness",
            Clamp::new(m(
                Add,
                m(Add, 0.78, m(Mul, "grooves", 0.12)),
                m(Mul, "hairs", 0.08),
            )),
        )
        .node(
            "height",
            Clamp::new(m(
                Add,
                m(Add, 0.05, m(Mul, "strand", 0.75)),
                m(
                    Add,
                    m(Mul, m(Mul, "yarns", "strand"), 0.12),
                    m(Mul, "hairs", 0.05),
                ),
            )),
        );
    finish_tiled(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0)
            .extra("grooves", "grooves"),
        ROPE_TILE,
        0.04,
    )
}

/// The repeat of [`drystone`], metres.
const DRYSTONE_TILE: f32 = 1.0;

/// A field wall laid dry: irregular flat stones in rough courses
/// (`library:drystone`).
///
/// Courses are `course` metres high, taken to a whole count over the metre
/// repeat, and wander up and down by waves that repeat with the tile, so a
/// course meets itself across a seam. A course holds a quarter as many
/// stones as there are courses, two at the default, about four courses long,
/// their joints shifted course by course and bent and slanted so no two are
/// square.
/// Every stone is thinner than its course by its own amount and its corners
/// are rounded and broken, so between the stones the wall shows deep dark
/// voids and no mortar: `void` opens them further. `lichen` grows moss in the
/// joints and grey and orange crusts on the faces.
///
/// The faces stand up to six centimetres proud of the voids, which is the
/// relief the normal and the occlusion are drawn with.
///
/// Extras: `voids` (one in a void) and `stone_id`.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "one graph, in field dependency order"
)]
pub fn drystone() -> MaterialGraph {
    use MathOp::{Add, Div, Floor, Fract, Max, Min, Mul, Pow, Sin, Sqrt, Sub};
    use std::f32::consts::TAU;
    let corner = 0.025;
    // The textures below are combined into few named fields before any
    // parameter reads them: with every parameter live, a shader binds each
    // field a parameter reads as a texture of its own, and may bind eight.
    let g = MaterialGraph::builder("library:drystone")
        .param(Param::float("course", 0.12).range(0.08, 0.2))
        .param(Param::float("void", 0.5).range(0.0, 1.0))
        .param(Param::float("lichen", 0.4).range(0.0, 1.0))
        .node("u", Decompose::new(Uv::new(), Channel::R))
        .node("v", Decompose::new(Uv::new(), Channel::G))
        .node(
            "mottle",
            Noise::perlin().periods(8, 8).octaves(3).seed(1503),
        )
        .node(
            "grit",
            Noise::perlin().periods(64, 64).octaves(2).seed(1505),
        )
        // The relief of a stone's face, and its tone, each one field.
        .node(
            "stone_tex",
            m(
                Add,
                m(Mul, m(Sub, "mottle", 0.5), 0.2),
                m(Mul, m(Sub, "grit", 0.5), 0.08),
            ),
        )
        .node(
            "tint",
            m(Mul, remap("mottle", 0.8, 1.15), remap("grit", 0.85, 1.12)),
        )
        .node(
            "edge_term",
            m(
                Mul,
                m(
                    Sub,
                    Noise::perlin().periods(32, 32).octaves(3).seed(1501),
                    0.5,
                ),
                0.036,
            ),
        )
        // Pinning stones: one field, the distance to the nearest pin's
        // middle over its radius.
        .node(
            "pin_r",
            ramp(
                Voronoi::new()
                    .period(32)
                    .jitter(0.9)
                    .seed(1513)
                    .output(VoronoiOutput::Distance),
                0.0,
                0.3,
            ),
        )
        // Lichen crusts: a crust's own number, raised by one outside it, so
        // one field says both where the crusts are and which of them grow.
        .node(
            "crust_g",
            m(
                Add,
                Voronoi::new()
                    .period(32)
                    .jitter(0.9)
                    .seed(1509)
                    .output(VoronoiOutput::Cell),
                ramp(
                    m(
                        Add,
                        Voronoi::new()
                            .period(32)
                            .jitter(0.9)
                            .seed(1509)
                            .output(VoronoiOutput::Distance),
                        m(Mul, m(Sub, "grit", 0.5), 0.2),
                    ),
                    0.14,
                    0.24,
                ),
            ),
        )
        .node(
            "rows",
            Math::unary(Floor, m(Add, m(Div, DRYSTONE_TILE, p("course")), 0.5)),
        )
        // Courses that wander up and down a little along the wall. Each wave
        // is a whole number of periods over the repeat, in U and in V, so a
        // course meets itself at the tile's edge: a wave that did not would
        // climb across every metre and drop back at the next, which the wall
        // shows as a zig-zag. The courses are half a course up, so the tile's
        // edge runs through the stones and not along a joint.
        .node(
            "vr",
            m(
                Add,
                m(Add, m(Mul, "v", "rows"), 0.5),
                m(
                    Add,
                    m(Mul, Math::unary(Sin, m(Mul, m(Add, "u", "v"), TAU)), 0.16),
                    m(
                        Mul,
                        Math::unary(Sin, m(Mul, m(Sub, m(Mul, "u", 2.0), "v"), TAU)),
                        0.08,
                    ),
                ),
            ),
        )
        // A whole number, rounded: a remainder by three comes back a hair off
        // it, and a hash of the row or the stone would tell the two apart
        // across the tile's edge.
        .node(
            "row",
            Math::unary(Floor, m(Add, modulo(Math::unary(Floor, "vr"), "rows"), 0.5)),
        )
        .node("lv", Math::unary(Fract, "vr"))
        // Two stones to a course over the metre at the default course: long,
        // flat field stones laid along the wall, their lengths varied by the
        // bent and slanted head joints. Three to a course, or a count that
        // varied by course, broke the repeat's seam in U.
        .node(
            "per_row",
            Math::unary(Floor, m(Add, m(Mul, "rows", 0.25), 0.5)),
        )
        // Head joints: shifted by the course, bent by one wave over the
        // repeat and slanted across the course, so a stone's ends are not
        // square.
        .node(
            "w",
            m(
                Add,
                m(Add, m(Mul, "u", "per_row"), hash("row", 0.1731, 0.391)),
                m(
                    Add,
                    m(
                        Mul,
                        Math::unary(Sin, m(Mul, m(Add, "u", hash("row", 0.7131, 0.113)), TAU)),
                        m(Add, 0.12, m(Mul, "lv", 0.08)),
                    ),
                    m(
                        Mul,
                        m(Sub, "lv", 0.5),
                        m(Mul, m(Sub, hash("row", 3.719, 0.13), 0.5), 0.5),
                    ),
                ),
            ),
        )
        .node("lx", Math::unary(Fract, "w"))
        .node(
            "index",
            Math::unary(
                Floor,
                m(Add, modulo(Math::unary(Floor, "w"), "per_row"), 0.5),
            ),
        )
        .node("stone", m(Add, m(Mul, "row", 7.0), "index"))
        .node("stone_id", hash("stone", 0.3713, 0.2271))
        // Each stone sits a little above its bed and stops short of the
        // course over it.
        .node(
            "bottom",
            m(Add, 0.02, m(Mul, hash("stone", 1.317, 0.2), 0.06)),
        )
        .node("top", m(Sub, 0.98, m(Mul, hash("stone", 2.531, 0.7), 0.14)))
        .node("dx", m(Div, m(Min, "lx", m(Sub, 1.0, "lx")), "per_row"))
        .node(
            "dy",
            m(
                Div,
                m(Min, m(Sub, "lv", "bottom"), m(Sub, "top", "lv")),
                "rows",
            ),
        )
        .node("qx", m(Max, m(Sub, corner, "dx"), 0.0))
        .node("qy", m(Max, m(Sub, corner, "dy"), 0.0))
        // Inside distance to the stone's rounded and broken outline, metres.
        .node(
            "e",
            m(
                Sub,
                m(
                    Add,
                    m(
                        Sub,
                        corner,
                        Math::unary(Sqrt, m(Add, m(Mul, "qx", "qx"), m(Mul, "qy", "qy"))),
                    ),
                    "edge_term",
                ),
                m(Mul, p("void"), 0.008),
            ),
        )
        .node("gap", Invert::new(ramp("e", -0.003, 0.002)))
        .node(
            "pin",
            m(
                Mul,
                m(Mul, Clamp::new(m(Mul, m(Sub, 1.0, "pin_r"), 5.0)), "gap"),
                Clamp::new(m(Div, m(Sub, m(Sub, 0.0, "e"), 0.006), 0.006)),
            ),
        )
        .node("voids", m(Mul, "gap", Invert::new("pin")))
        .node("shape", Math::new(Pow, ramp("e", -0.002, 0.02), 0.5))
        .node(
            "face",
            m(
                Add,
                m(Add, 0.6, m(Mul, m(Sub, "stone_id", 0.5), 0.16)),
                "stone_tex",
            ),
        )
        .node(
            "height",
            Clamp::new(Mix::new(
                m(Add, 0.04, m(Mul, m(Sub, "face", 0.04), "shape")),
                m(Add, 0.2, m(Mul, m(Sub, 1.0, "pin_r"), 0.2)),
                "pin",
            )),
        )
        // Field stone of a few kinds: grey, buff, blue-grey and brown.
        .node(
            "tone",
            Colorize::new(hash("stone", 5.113, 0.4)).gradient(vec![
                (0.0, [0.17, 0.16, 0.145]),
                (0.35, [0.25, 0.21, 0.16]),
                (0.65, [0.13, 0.135, 0.14]),
                (1.0, [0.21, 0.16, 0.11]),
            ]),
        )
        // The bare wall, stones and pins in their tones: one colour field,
        // which the lichen is laid over.
        .node(
            "bare",
            m(
                Mul,
                Mix::new("tone", Input::color([0.11, 0.105, 0.095]), "pin"),
                "tint",
            ),
        )
        // Where moss can take: in the joints, on the stone just inside its
        // outline, where the stone is darker.
        .node(
            "moss_site",
            m(
                Mul,
                m(
                    Mul,
                    Invert::new(ramp("e", 0.002, 0.03)),
                    Invert::new("voids"),
                ),
                Clamp::new(m(Div, m(Sub, 1.0, "tint"), 0.1)),
            ),
        )
        .node("moss", m(Mul, "moss_site", p("lichen")))
        .node(
            "crust",
            m(
                Mul,
                Clamp::new(m(Mul, m(Sub, m(Mul, p("lichen"), 0.45), "crust_g"), 12.0)),
                Invert::new("voids"),
            ),
        )
        .node(
            "crusted",
            Mix::new(
                "bare",
                Mix::new(
                    Input::color([0.30, 0.31, 0.26]),
                    Input::color([0.40, 0.22, 0.05]),
                    m(
                        MathOp::Step,
                        Math::unary(Fract, m(Mul, "crust_g", 9.0)),
                        0.8,
                    ),
                ),
                "crust",
            ),
        )
        .node(
            "mossed",
            Mix::new("crusted", Input::color([0.045, 0.075, 0.02]), "moss"),
        )
        .node(
            "albedo",
            Mix::new("mossed", Input::color([0.008, 0.007, 0.006]), "voids"),
        )
        .node(
            "roughness",
            Clamp::new(m(
                Add,
                m(Add, 0.84, m(Mul, "moss", 0.06)),
                m(Mul, "voids", 0.1),
            )),
        );
    finish(
        g,
        PbrOutput::new()
            .base_color("albedo")
            .roughness("roughness")
            .metallic(0.0)
            .extra("voids", "voids")
            .extra("stone_id", "stone_id"),
        DRYSTONE_TILE,
        0.06,
    )
}
