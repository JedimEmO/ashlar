//! A close beard for imported skin. Paint in millimetres on the neutral
//! face so the strands move with the jaw, cheek and lip shapes.
use super::{Sample, bell, fade, mix};
use ashlar_people::{BeardStyle, CharacterSpec};
use glam::{Vec2, Vec3, vec2};

#[derive(Clone, Copy)]
pub(super) struct Beard {
    dye: Vec3,
    seed: u32,
}

impl Beard {
    pub(super) fn of(spec: &CharacterSpec, seed: u32) -> Option<Self> {
        if spec.appearance.beard != BeardStyle::ShortBeard {
            return None;
        }
        let hair = Vec3::from(spec.appearance.hair_color);
        let skin = Vec3::from(spec.dyes.get("skin").copied().unwrap_or([0.47, 0.26, 0.17]));
        // The colour channel carries the dyed skin in sRGB. Keep the
        // lighting and pore detail of the source, including on a grey chin.
        let ratio = hair.max(Vec3::ZERO) / skin.max(Vec3::splat(0.02));
        let dye = (ratio.powf(0.45) * 0.78).clamp(Vec3::splat(0.36), Vec3::splat(1.1));
        Some(Self { dye, seed })
    }

    pub(super) fn sample(self, p: Vec3) -> Option<Sample> {
        let x = p.x.abs();
        let y = -p.y;
        if !(7.0..125.0).contains(&y) || x > 72. || p.z < -62. {
            return None;
        }
        // Follow the cheek down from the ear. Carry the growth round the
        // jaw but stop short of the ear, the neck and the lips themselves.
        let side = fade(19., 33., x) * fade(72. - 0.97 * x, 93. - 0.88 * x, y);
        let chin = fade(78., 95., y);
        let temples = fade(53., 64., x) * fade(8., 29., y);
        let lip = vec2(x / 26., (y - 69.) / 11.).length();
        let jaw = side.max(chin).max(temples)
            * fade(0.83, 1.28, lip)
            * (1. - fade(65., 72., x))
            * fade(-59., -33., p.z)
            * fade(0., 13., 124. - y - 0.32 * (-p.z).max(0.));
        let sweep = y - 0.015 * x * x;
        let moustache = fade(44., 52., sweep)
            * (1. - fade(54., 61., sweep))
            * (1. - fade(21., 31., x))
            * (0.61 + 0.39 * fade(0., 6., x))
            * fade(1., 12., p.z);
        let beneath = bell(x / 9.) * fade(79., 84., y) * fade(0., 9., p.z);
        let mask = jaw.max(moustache).max(beneath);
        if mask <= 0. {
            return None;
        }

        // Turn the strokes away from the philtrum. On the cheeks run them
        // down towards the chin. Use two pitches to break up parallel rows.
        let along = p.x.signum() * (0.26 * (y - 79.) - 0.53 * p.z);
        let across = if moustache > jaw {
            p.x.signum() * (x - 0.9 * (y - 54.))
        } else {
            p.x + along * fade(3., 34., x)
        };
        let at = vec2(across + 0.23 * (0.45 * y + 0.12 * x).sin(), y);
        let lock = stroke(at, vec2(2.35, 8.6), self.seed);
        let fibre = stroke(at + vec2(0.7, 1.3), vec2(1.22, 4.2), self.seed ^ 0xdad1);
        let shadow = (0.83 + 0.69 * lock + 0.8 * fibre).clamp(0.2, 1.94);
        let tone = (self.dye * shadow).clamp(Vec3::splat(0.1), Vec3::splat(1.34));
        Some(Sample {
            tint: (tone - Vec3::ONE) * mask,
            height: (0.13 + 0.089 * lock + 0.081 * fibre) * mask,
            roughness: mask * 0.17,
        })
    }
}

// Each lock ends softly inside its own cell. Its direction and brightness
// are stable in bind space, independent of the UV islands and map size.
fn stroke(point: Vec2, pitch: Vec2, seed: u32) -> f32 {
    let uv = point / pitch;
    let col = uv.x.floor() as i32;
    let stagger = (mix(col as u32 ^ seed) & 255) as f32 / 255.;
    let uv = uv + vec2(0., stagger);
    let row = uv.y.floor() as i32;
    let h =
        mix((col as u32).wrapping_mul(0x23a5_67d1) ^ (row as u32).wrapping_mul(0x72cb_1a9d) ^ seed);
    let unit = |shift: u32| ((h >> shift) & 255) as f32 / 255.;
    let local = uv - uv.floor() - Vec2::splat(0.5);
    let centre = (unit(0) - 0.5) * 0.27 + local.y * (unit(8) - 0.5) * 0.46;
    let intensity = 2. * unit(16) - 0.65;
    intensity * bell((local.x - centre) / 0.26) * bell(local.y / 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::vec3;

    #[test]
    fn short_hair_leaves_the_nose_lips_ears_and_throat_bare() {
        let hair = Beard {
            dye: Vec3::splat(0.31),
            seed: 42,
        };
        for p in [
            vec3(0., -36., 35.),
            vec3(0., -69., 16.),
            vec3(16., -69., 12.),
            vec3(74., -36., -55.),
            vec3(0., -120., -40.),
        ] {
            assert!(hair.sample(p).is_none(), "{p}");
        }
        for p in [
            vec3(12., -54., 13.),
            vec3(-35., -70., 2.),
            vec3(0., -94., 6.),
        ] {
            let mark = hair.sample(p).expect("beard");
            assert!(mark.tint.max_element() < -0.4);
            assert!(mark.height > 0. && mark.roughness > 0.);
        }
    }

    #[test]
    fn the_same_lock_keeps_its_tone_across_bakes() {
        let at = vec2(0.48, 2.3);
        let size = vec2(1., 6.);
        let a = stroke(at, size, 103);
        assert_eq!(a.to_bits(), stroke(at, size, 103).to_bits());
        assert_ne!(a.to_bits(), stroke(at, size, 105).to_bits());
    }
}
