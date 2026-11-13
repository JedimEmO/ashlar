//! The sine and cosine both backends compute, operation for operation.
//!
//! [`Op::Sin`](crate::ir::Op::Sin) and [`Op::Cos`](crate::ir::Op::Cos) mean
//! the sine and cosine of an angle in radians. The interpreter used to answer
//! them with `f32::sin` and the WGSL with the `sin` builtin, and those are two
//! different functions. WGSL only bounds the builtin's error on `[-π, π]`, and a
//! GPU is free to reduce a larger argument as coarsely as it likes: on the
//! reference machine (an RTX 4090 under Vulkan) `sin` of an angle near 400
//! radians was off by 5.7e-5 from the interpreter's. A graph that only shades
//! with a sine does not care. A graph that *hashes* with one does, and the
//! classic shader hash `fract(sin(x) * 4375.31)` is all over the default
//! library: it multiplies that error by four thousand, so a cell's colour, its
//! height or whether it is lit at all came out differently on the two backends.
//!
//! So the two backends no longer call two libraries. Both run the function
//! below, written once in Rust and once as WGSL text beside it, out of nothing
//! but correctly rounded adds and multiplies, `round` and `floor`:
//!
//! - The reduction is Cody and Waite's: π/2 in three pieces, the first two
//!   twelve bits long, so that their products with the quadrant and the
//!   differences after them are exact for every quadrant below `2^12` — every
//!   angle within 6,400 radians, past anything a graph reaches. Past that it
//!   loses accuracy but not agreement: within 2 × 2⁻²⁴ of the true sine to
//!   ten thousand radians, about 3e-2 between a hundred thousand and a
//!   million, and no answer at all past ten million or so, where the reduction
//!   leaves nothing of the angle. There the polynomial would run away (to 155,
//!   then millions, then infinity), so an answer outside `[-1, 1]` is clamped
//!   to it, by its sign, on both backends: still a number a graph can take the
//!   `fract` of, and still the same number on both. Inside the range a graph
//!   reaches the polynomial never leaves `[-1, 1]` and the clamp changes
//!   nothing.
//! - The polynomials are Cephes' single-precision minimax fits on
//!   `[-π/4, π/4]`, by Horner's rule.
//! - No fused multiply-add. WGSL's `fma` is only *allowed* to be fused, not
//!   required to be — SPIR-V promises it only under a `NoContraction`
//!   decoration WGSL cannot write — so it buys nothing a pin does not.
//! - Every add and multiply is pinned by the emitter's `exact`, so the compiler
//!   can neither fuse a multiply into the add after it nor fold
//!   `(t * 2π) * 2/π` into `t * 4`, which on the reference machine put the two
//!   backends a quadrant apart wherever `4t` is a half-integer, nor undo the
//!   three-piece reduction: with the pins compiled out, every one of the 65,536
//!   angles `the_sine_and_cosine_are_bit_exact` dispatches came back different.
//!   The interpreter does none of these to begin with.
//!
//! That pinning is only for a compute kernel with pinned arithmetic
//! ([`Arithmetic::Pinned`](crate::wgsl::Arithmetic::Pinned)), which is where a
//! bake runs and where it is compared. A fragment stage, and a kernel with the
//! fragment's arithmetic, keeps WGSL's `sin` and `cos`: there is no pin to stop
//! a fragment compiler undoing the reduction, so this function would cost
//! twenty operations a call for no agreement it could promise.
//!
//! The interpreter answers with this function everywhere, which moved the CPU
//! bake of every graph that hashes with a sine: libm's `sinf` and this differ
//! by a unit or so in the last place, the hash turns that into a different draw
//! for about one cell in ten thousand, and a graph that feeds one hash into the
//! next turns a different first draw into a different second. When it came
//! in, the CPU bakes of brick and its two moss variants, wood floor, painted
//! boards and damaged plaster moved by more than two 8-bit codes in 13–42% of
//! their texels (another colour for about one brick in twenty, another tone
//! for half the floor's rows), and clay roof tiles in 2%. The old answer was no more the
//! material than the new one — libm's `sinf` is not the same function on every
//! platform either, so those graphs were already another wall on another
//! operating system or in wasm — and this one is the same everywhere. Also
//! `sin(-0.0)` is `+0.0` here, which nothing that hashes can see.
//!
//! Against the true sine this is within 1.6 × 2⁻²⁴ over `|x| <= 1e4` (the test
//! below holds it under two), where `f32::sin` is within half that — and in a
//! compute kernel it is the *same* answer on both backends.

/// `2/π` as the nearest `f32`.
const FRAC_2_PI: f32 = 0.636_619_75;
/// π/2 to twelve significant bits: `k * PIO2_HI` is exact for every quadrant
/// `|k| < 2^12`, and `x - k * PIO2_HI` with it.
const PIO2_HI: f32 = 1.570_312_5;
/// The next twelve bits of π/2, exact against the quadrant for the same reason.
const PIO2_MID: f32 = 4.837_513e-4;
/// The rest of π/2, to `f32`.
const PIO2_LO: f32 = 7.549_79e-8;

/// Cephes' `sinf` polynomial in `r²`, highest power first.
const SIN: [f32; 3] = [-1.951_529_6e-4, 8.332_161e-3, -1.666_665_5e-1];
/// Cephes' `cosf` polynomial in `r²`, highest power first.
const COS: [f32; 3] = [2.443_315_7e-5, -1.388_731_6e-3, 4.166_664_6e-2];

/// The sine of `x` radians.
#[must_use]
pub fn sin(x: f32) -> f32 {
    quadrant(x, 0.0)
}

/// The cosine of `x` radians.
#[must_use]
pub fn cos(x: f32) -> f32 {
    quadrant(x, 1.0)
}

/// `angle` less `quarters` quarter turns.
fn reduce(angle: f32, quarters: f32) -> f32 {
    ((angle - quarters * PIO2_HI) - quarters * PIO2_MID) - quarters * PIO2_LO
}

/// The sine of `angle` advanced by `shift` quarter turns: zero for the sine,
/// one for the cosine.
#[expect(
    clippy::float_cmp,
    reason = "the quadrant is a small whole number held exactly in an f32"
)]
fn quadrant(angle: f32, shift: f32) -> f32 {
    let quarters = (angle * FRAC_2_PI).round_ties_even();
    let rest = reduce(angle, quarters);
    // Exact: every operand is an integer below 2^24, or a power of two times
    // one.
    let turned = quarters + shift;
    let turned = turned - 4.0 * (turned * 0.25).floor();
    let odd = turned - 2.0 * (turned * 0.5).floor();
    let square = rest * rest;
    let sine = rest + (square * rest) * (((SIN[0] * square + SIN[1]) * square) + SIN[2]);
    let cosine =
        (1.0 - 0.5 * square) + (square * square) * (((COS[0] * square + COS[1]) * square) + COS[2]);
    let base = if odd == 1.0 { cosine } else { sine };
    let answer = if turned >= 2.0 { -base } else { base };
    // Only past ten million radians or so, where the reduction has lost the
    // angle; a NaN fails the comparison and stays one.
    if answer.abs() > 1.0 {
        answer.signum()
    } else {
        answer
    }
}

/// The scalar sine and cosine as the WGSL a compute kernel carries:
/// `ashlar_sin_f32` and `ashlar_cos_f32`, the `ashlar_trig_f32` they share,
/// and the pin they are written with.
///
/// Public so that a test with a device can dispatch the text itself, as
/// `ashlar-bevy`'s conformance suite does for [`HASH`](crate::wgsl::HASH). The
/// text declares the private `ashlar_opaque`, which the entry point has to set
/// to a zero the compiler cannot see: a value loaded from a buffer, as the
/// emitter's kernels load it from their uniform block, and not a comparison,
/// which a compiler may version the function on.
#[must_use]
pub fn wgsl_f32() -> String {
    format!(
        "{}{}{}",
        crate::wgsl::opaque_declaration(),
        crate::wgsl::exact_helper(crate::ir::IrType::Float),
        wgsl("f32", "f32", crate::wgsl::literal)
    )
}

/// The same function in WGSL, over one scalar or vector type.
///
/// `name` is the WGSL type and `suffix` the emitter's name for it; the
/// functions are `ashlar_sin_{suffix}` and `ashlar_cos_{suffix}`, and every add
/// and multiply in them is pinned by `ashlar_exact_{suffix}`, which the module
/// must carry. `constant` prints one `f32` at that width, through the emitter's
/// exact printer, so the two sides multiply by the same bits.
pub(crate) fn wgsl(name: &str, suffix: &str, constant: impl Fn(f32) -> String) -> String {
    let c = constant;
    let p = |text: String| format!("ashlar_exact_{suffix}({text})");
    let product = |a: &str, b: &str| p(format!("{a} * {b}"));
    let reduce = {
        let hi = product("k", &c(PIO2_HI));
        let mid = product("k", &c(PIO2_MID));
        let lo = product("k", &c(PIO2_LO));
        let first = p(format!("x - {hi}"));
        let second = p(format!("{first} - {mid}"));
        p(format!("{second} - {lo}"))
    };
    let horner = |coefficients: [f32; 3]| {
        let first = p(format!(
            "{} + {}",
            product(&c(coefficients[0]), "z"),
            c(coefficients[1])
        ));
        p(format!("{} + {}", product(&first, "z"), c(coefficients[2])))
    };
    let sine = p(format!("r + {}", product(&product("z", "r"), &horner(SIN))));
    let cosine = p(format!(
        "{} + {}",
        p(format!("{} - {}", c(1.0), product(&c(0.5), "z"))),
        product(&product("z", "z"), &horner(COS))
    ));
    format!(
        "fn ashlar_reduce_{suffix}(x: {name}, k: {name}) -> {name} {{\n    \
         return {reduce};\n}}\n\
         fn ashlar_trig_{suffix}(x: {name}, shift: {name}) -> {name} {{\n    \
         let k = round({guess});\n    \
         let r = ashlar_reduce_{suffix}(x, k);\n    \
         let q0 = k + shift;\n    \
         let q = q0 - {four} * floor(q0 * {quarter});\n    \
         let odd = q - {two} * floor(q * {half});\n    \
         let z = {z};\n    \
         let sine = {sine};\n    \
         let cosine = {cosine};\n    \
         let base = select(sine, cosine, odd == {one});\n    \
         let answer = select(base, -base, q >= {two});\n    \
         return select(answer, sign(answer), abs(answer) > {one});\n}}\n\
         fn ashlar_sin_{suffix}(x: {name}) -> {name} {{\n    \
         return ashlar_trig_{suffix}(x, {zero});\n}}\n\
         fn ashlar_cos_{suffix}(x: {name}) -> {name} {{\n    \
         return ashlar_trig_{suffix}(x, {one});\n}}\n",
        guess = product("x", &c(FRAC_2_PI)),
        z = product("r", "r"),
        four = c(4.0),
        quarter = c(0.25),
        two = c(2.0),
        half = c(0.5),
        one = c(1.0),
        zero = c(0.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The worst error against the `f64` sine and cosine over `±range`, in
    /// units of `2^-24`: absolute, because near a zero crossing a relative
    /// error measures the reduction's rounding against an answer that is
    /// itself nearly nothing.
    fn worst_units(range: f32, steps: u32) -> f32 {
        let mut worst = 0.0_f32;
        for step in 0..=steps {
            #[expect(clippy::cast_precision_loss, reason = "a step count below 2^24")]
            let x = (2.0 * range).mul_add(step as f32 / steps as f32, -range);
            for (mine, truth) in [(sin(x), f64::from(x).sin()), (cos(x), f64::from(x).cos())] {
                #[expect(clippy::cast_possible_truncation, reason = "an f64 error to f32")]
                let error = ((f64::from(mine) - truth).abs() * 16_777_216.0) as f32;
                worst = worst.max(error);
            }
        }
        worst
    }

    #[test]
    fn the_sine_is_as_close_as_the_library_sine_over_the_angles_a_graph_reaches() {
        // Measured: 1.52 units within ten radians and 1.54 within ten
        // thousand. `f32::sin` is half a unit; an angle of ten thousand
        // radians is itself only known to 5e-4 in an `f32`, so a unit and a
        // half is far inside what the argument already carries.
        let near = worst_units(10.0, 200_003);
        let far = worst_units(10_000.0, 2_000_003);
        assert!(near < 2.0, "worst {near} units within ten radians");
        assert!(far < 2.0, "worst {far} units within ten thousand radians");
    }

    #[test]
    fn the_landmarks_are_exact() {
        assert_eq!(sin(0.0).to_bits(), 0.0_f32.to_bits());
        assert_eq!(cos(0.0).to_bits(), 1.0_f32.to_bits());
        assert!((sin(std::f32::consts::FRAC_PI_2) - 1.0).abs() <= f32::EPSILON);
        assert!((cos(std::f32::consts::PI) + 1.0).abs() <= f32::EPSILON);
        assert!(sin(f32::NAN).is_nan());
        assert!(sin(f32::INFINITY).is_nan());
        assert!(cos(f32::NEG_INFINITY).is_nan());
    }

    /// Inside the range a graph reaches the clamp never acts, so it moved no
    /// bake; past it, where the reduction has lost the angle, the answer is
    /// still a sine's range rather than the polynomial running away.
    #[test]
    fn the_answer_is_in_range_everywhere_and_unclamped_where_a_graph_reaches() {
        let unclamped = |x: f32| {
            let quarters = (x * FRAC_2_PI).round_ties_even();
            let rest = reduce(x, quarters);
            let square = rest * rest;
            let sine = rest + (square * rest) * (((SIN[0] * square + SIN[1]) * square) + SIN[2]);
            let cosine = (1.0 - 0.5 * square)
                + (square * square) * (((COS[0] * square + COS[1]) * square) + COS[2]);
            sine.abs().max(cosine.abs())
        };
        for step in 0..=2_000_000_u32 {
            #[expect(clippy::cast_precision_loss, reason = "a step count below 2^24")]
            let x = (step as f32).mul_add(0.05, -50_000.0);
            assert!(unclamped(x) <= 1.0, "the polynomial leaves [-1, 1] at {x}");
        }
        let mut x = 1.0e4_f32;
        while x.is_finite() {
            for angle in [x, -x, x * 1.37, -x * 2.91] {
                if !angle.is_finite() {
                    continue;
                }
                for answer in [sin(angle), cos(angle)] {
                    assert!((-1.0..=1.0).contains(&answer), "{answer} at {angle}");
                }
            }
            x *= 1.618;
        }
        assert!((-1.0..=1.0).contains(&sin(f32::MAX)));
    }

    /// The constants are the ones the module doc derives, to the bit.
    #[test]
    fn the_constants_are_the_derived_bits() {
        assert_eq!(FRAC_2_PI.to_bits(), 0x3f22_f983);
        assert_eq!(PIO2_HI.to_bits(), 0x3fc9_0000);
        assert_eq!(PIO2_MID.to_bits(), 0x39fd_a000);
        assert_eq!(PIO2_LO.to_bits(), 0x33a2_2169);
    }
}
