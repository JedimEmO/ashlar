//! Faces: an expression's weights of the head's shapes, and a mouth that moves while a
//! line is said.
//!
//! The mouth is not lip sync. It opens and closes on syllables drawn from the line's text,
//! about four a second, in a few shapes: open, rounded, wide and closed. It reads as
//! somebody talking from a few metres and not as the words. The jaw opens about a third of
//! the way at most, which at a metre shows the dark of the mouth and the tongue between
//! the lips; the lower teeth and the tongue drop with it.

use crate::script::Expression;

/// The shapes an expression or a line moves. A head cooked for close-ups keeps these and
/// no others; a person whose head has none of them shows nothing.
pub const FACE_SHAPES: [&str; 26] = [
    "eyeBlinkLeft",
    "eyeBlinkRight",
    "eyeSquintLeft",
    "eyeSquintRight",
    "eyeWideLeft",
    "eyeWideRight",
    "browDownLeft",
    "browDownRight",
    "browInnerUp",
    "browOuterUpLeft",
    "browOuterUpRight",
    "cheekSquintLeft",
    "cheekSquintRight",
    "jawOpen",
    "mouthFunnel",
    "mouthPucker",
    "mouthSmileLeft",
    "mouthSmileRight",
    "mouthFrownLeft",
    "mouthFrownRight",
    "mouthStretchLeft",
    "mouthStretchRight",
    "mouthPressLeft",
    "mouthPressRight",
    "mouthLowerDownLeft",
    "mouthLowerDownRight",
];

/// Both sides of a shape that has a left and a right, or the shape alone.
fn both(name: &'static str, weight: f32) -> Vec<(String, f32)> {
    if let Some(stem) = name.strip_suffix('*') {
        vec![
            (format!("{stem}Left"), weight),
            (format!("{stem}Right"), weight),
        ]
    } else {
        vec![(name.to_owned(), weight)]
    }
}

/// The weights an expression puts on the head's shapes.
#[must_use]
pub fn weights(expression: &Expression) -> Vec<(String, f32)> {
    let set: &[(&'static str, f32)] = match expression {
        Expression::Smile => &[
            ("mouthSmile*", 0.45),
            ("cheekSquint*", 0.25),
            ("eyeSquint*", 0.1),
        ],
        Expression::Grin => &[
            ("mouthSmile*", 0.85),
            ("cheekSquint*", 0.55),
            ("eyeSquint*", 0.25),
            ("jawOpen", 0.1),
        ],
        Expression::Stern => &[
            ("browDown*", 0.55),
            ("mouthPress*", 0.4),
            ("eyeSquint*", 0.2),
            ("mouthFrown*", 0.15),
        ],
        Expression::Worried => &[
            ("browInnerUp", 0.65),
            ("mouthFrown*", 0.2),
            ("mouthStretch*", 0.15),
        ],
        Expression::Surprised => &[
            ("browInnerUp", 0.7),
            ("browOuterUp*", 0.6),
            ("eyeWide*", 0.55),
            ("jawOpen", 0.22),
        ],
        Expression::Sad => &[
            ("mouthFrown*", 0.55),
            ("browInnerUp", 0.45),
            ("mouthPress*", 0.1),
        ],
        Expression::Shapes(shapes) => {
            return shapes
                .iter()
                .map(|(name, weight)| (name.clone(), weight.clamp(0.0, 1.0)))
                .collect();
        }
    };
    set.iter()
        .flat_map(|&(name, weight)| both(name, weight))
        .collect()
}

/// A number drawn from `seed` and `index`, from 0 to 1.
fn draw(seed: u64, index: u64) -> f32 {
    let mut x = seed ^ index.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    #[allow(
        clippy::cast_precision_loss,
        reason = "the top 24 bits are a float's mantissa"
    )]
    let share = (x >> 40) as f32 / (1u64 << 24) as f32;
    share
}

/// A seed for a line, from its text, so the same line moves the mouth the same way.
#[must_use]
pub fn seed_of(line: &str) -> u64 {
    line.bytes().fold(0xCBF2_9CE4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
    })
}

/// The mouth `into` seconds into a line `lasts` seconds long, drawn from `seed`: weights
/// of the mouth's shapes.
#[must_use]
pub fn mouth(seed: u64, into: f32, lasts: f32) -> Vec<(String, f32)> {
    if into <= 0.0 || into >= lasts {
        return Vec::new();
    }
    // The syllable `into` falls in, and how far through it.
    let mut start = 0.0;
    let mut index = 0;
    let (length, open) = loop {
        let pause = index % 7 == 6 && draw(seed, index * 3 + 2) < 0.6;
        let length = if pause {
            0.22
        } else {
            0.14 + 0.16 * draw(seed, index * 3)
        };
        if start + length > into || index > 4096 {
            break (length, if pause { 0.0 } else { 1.0 });
        }
        start += length;
        index += 1;
    };
    let through = ((into - start) / length).clamp(0.0, 1.0);
    let bump = (std::f32::consts::PI * through).sin().powi(2) * open;
    // In and out of the line over a fifth of a second.
    let ends = (into / 0.2).min((lasts - into) / 0.2).clamp(0.0, 1.0);
    let amount = bump * ends;
    let kind = draw(seed, index * 3 + 1);
    let set: &[(&'static str, f32)] = if kind < 0.4 {
        &[("jawOpen", 0.35), ("mouthLowerDown*", 0.25)]
    } else if kind < 0.6 {
        &[
            ("jawOpen", 0.22),
            ("mouthFunnel", 0.35),
            ("mouthPucker", 0.2),
        ]
    } else if kind < 0.85 {
        &[("jawOpen", 0.16), ("mouthStretch*", 0.25)]
    } else {
        &[("jawOpen", 0.05), ("mouthPress*", 0.35)]
    };
    set.iter()
        .flat_map(|&(name, weight)| both(name, weight * amount))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_opens_and_closes_the_mouth_and_is_shut_at_both_ends() {
        let seed = seed_of("Quiet on the road?");
        let jaw = |into: f32| {
            mouth(seed, into, 3.0)
                .iter()
                .find(|(name, _)| name == "jawOpen")
                .map_or(0.0, |(_, weight)| *weight)
        };
        assert!(jaw(0.0).abs() < 1e-6 && jaw(3.0).abs() < 1e-6);
        let samples: Vec<f32> = (1..300_i16).map(|i| jaw(f32::from(i) * 0.01)).collect();
        let most = samples.iter().copied().fold(0.0, f32::max);
        let shut = samples.iter().filter(|w| **w < 0.02).count();
        assert!(most > 0.2 && most <= 0.36, "{most}");
        assert!(shut > 10, "the mouth closes between syllables: {shut}");
        assert_eq!(mouth(seed, 1.3, 3.0), mouth(seed, 1.3, 3.0));
    }

    #[test]
    fn every_shape_a_face_moves_is_one_a_close_up_head_keeps() {
        let expressions = [
            Expression::Smile,
            Expression::Grin,
            Expression::Stern,
            Expression::Worried,
            Expression::Surprised,
            Expression::Sad,
        ];
        let mut moved: Vec<String> = expressions
            .iter()
            .flat_map(weights)
            .map(|(n, _)| n)
            .collect();
        for i in 0..2000_i16 {
            moved.extend(
                mouth(7, f32::from(i) * 0.013, 30.0)
                    .into_iter()
                    .map(|(n, _)| n),
            );
        }
        for name in moved {
            assert!(FACE_SHAPES.contains(&name.as_str()), "{name}");
        }
    }
}
