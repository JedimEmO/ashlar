//! The one 48-bit quaternion code for clips, on disk and in memory.
//!
//! A unit quaternion is stored as its three smaller components and the index of the
//! largest, which is left out and rebuilt from the others. The sign is chosen so the one
//! left out is positive; `q` and `-q` are the same rotation. Each kept component lies in
//! `[-1/√2, 1/√2]` and takes 15 bits, signed around an exact zero, so the identity and any
//! rotation about a single axis keep their zero components exactly. The step between two
//! codes of a component is `1/√2 / 16383`, about `4.3e-5`, which turns a rotation by at
//! most about `1e-4` rad (0.006°).
//!
//! Encoding a decoded code gives the same code back, so a clip read from a file and
//! compressed again in memory is quantised once.

use glam::Quat;

/// Largest value of a kept component's 15-bit magnitude.
const STEPS: f32 = 16_383.0;
/// Offset that makes a signed component an unsigned 15-bit field; zero is `16_384`.
const ZERO: i32 = 16_384;
const INV_SQRT_2: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// A rotation packed into six bytes: two bits for the component left out, then three
/// 15-bit components, little-endian, one bit spare.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PackedQuat(pub [u8; 6]);

impl PackedQuat {
    /// The identity rotation, exactly.
    pub const IDENTITY: Self = Self::pack_raw(3, [ZERO as u16; 3]);

    /// Packs `q`. A quaternion of no length packs as the identity.
    #[must_use]
    pub fn encode(q: Quat) -> Self {
        let q = unit(q);
        let mut code = Self::encode_unit(q);
        // Near a tie between the two largest components, the decoded rotation can have a
        // different largest component than `q` had. Re-encoding the decoded value until it
        // settles makes the code a fixed point, so decoding and encoding again is exact.
        for _ in 0..4 {
            let decoded = code.decode();
            let again = Self::encode_unit(decoded);
            if again == code {
                break;
            }
            code = again;
        }
        code
    }

    /// The rotation the code stands for, unit length.
    #[must_use]
    pub fn decode(self) -> Quat {
        let mut word = [0u8; 8];
        word[..6].copy_from_slice(&self.0);
        let packed = u64::from_le_bytes(word);
        let largest = ((packed >> 45) & 0x3) as usize;
        let field = |shift: u32| {
            let raw = ((packed >> shift) & 0x7FFF) as i32;
            (raw - ZERO) as f32 / STEPS * INV_SQRT_2
        };
        let kept = [field(30), field(15), field(0)];
        let rest = (1.0 - kept.iter().map(|c| c * c).sum::<f32>())
            .max(0.0)
            .sqrt();
        let mut out = [0.0_f32; 4];
        let mut next = 0;
        for (index, slot) in out.iter_mut().enumerate() {
            if index == largest {
                *slot = rest;
            } else {
                *slot = kept[next];
                next += 1;
            }
        }
        unit(Quat::from_array(out))
    }

    fn encode_unit(q: Quat) -> Self {
        let q = q.to_array();
        let mut largest = 0;
        for index in 1..4 {
            if q[index].abs() > q[largest].abs() {
                largest = index;
            }
        }
        let sign = if q[largest] < 0.0 { -1.0 } else { 1.0 };
        let mut fields = [0u16; 3];
        let mut next = 0;
        for (index, &c) in q.iter().enumerate() {
            if index == largest {
                continue;
            }
            let scaled = (c * sign / INV_SQRT_2).clamp(-1.0, 1.0);
            fields[next] = ((scaled * STEPS).round() as i32 + ZERO).clamp(1, 32_767) as u16;
            next += 1;
        }
        Self::pack_raw(largest as u64, fields)
    }

    const fn pack_raw(largest: u64, fields: [u16; 3]) -> Self {
        let packed = (largest << 45)
            | ((fields[0] as u64) << 30)
            | ((fields[1] as u64) << 15)
            | fields[2] as u64;
        let b = packed.to_le_bytes();
        Self([b[0], b[1], b[2], b[3], b[4], b[5]])
    }
}

/// `q` at unit length, or the identity for a quaternion of no length or not finite.
fn unit(q: Quat) -> Quat {
    let length = q.length_squared();
    if length > 1e-12 && length.is_finite() {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The angle between two rotations, radians, without the loss `acos` has near nought.
    fn apart(a: Quat, b: Quat) -> f32 {
        let d = a.inverse() * b;
        2.0 * glam::Vec3::new(d.x, d.y, d.z).length().atan2(d.w.abs())
    }

    /// A spread of rotations from a fixed seed.
    fn spread(count: usize) -> Vec<Quat> {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
        };
        (0..count)
            .map(|_| Quat::from_xyzw(next(), next(), next(), next()))
            .collect()
    }

    #[test]
    fn a_rotation_comes_back_within_a_ten_thousandth_of_a_radian() {
        let mut worst = 0.0_f32;
        for q in spread(20_000) {
            let back = PackedQuat::encode(q).decode();
            worst = worst.max(apart(unit(q), back));
        }
        assert!(worst < 1.2e-4, "worst error {worst} rad");
    }

    #[test]
    fn the_identity_and_single_axis_turns_keep_their_zeros() {
        assert_eq!(PackedQuat::encode(Quat::IDENTITY), PackedQuat::IDENTITY);
        assert_eq!(PackedQuat::IDENTITY.decode(), Quat::IDENTITY);
        let turn = PackedQuat::encode(Quat::from_rotation_y(0.3)).decode();
        assert_eq!((turn.x, turn.z), (0.0, 0.0));
    }

    #[test]
    fn encoding_a_decoded_code_gives_the_same_code() {
        let mut ties = spread(5_000);
        // Rotations whose two largest components are nearly equal.
        ties.extend((0..2_000).map(|i| {
            let e = i as f32 * 1e-6;
            Quat::from_xyzw(0.5 + e, 0.5 - e, 0.5, 0.5)
        }));
        ties.push(Quat::from_xyzw(-0.5, 0.5, -0.5, 0.5));
        for q in ties {
            let code = PackedQuat::encode(q);
            assert_eq!(PackedQuat::encode(code.decode()), code, "{q:?}");
        }
    }

    #[test]
    fn a_quaternion_of_no_length_packs_as_the_identity() {
        assert_eq!(
            PackedQuat::encode(Quat::from_xyzw(0.0, 0.0, 0.0, 0.0)),
            PackedQuat::IDENTITY
        );
        assert_eq!(
            PackedQuat::encode(Quat::from_xyzw(f32::NAN, 0.0, 0.0, 1.0)),
            PackedQuat::IDENTITY
        );
    }
}
