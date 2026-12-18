//! Optional marks and cosmetics. The frame puts the eye centres at
//! (+/-30, 0) mm and the closed mouth at (0, -69), before animation.
use super::{CharacterSpec, Sample, bell, fade, patch};
use ashlar_people::BeardStyle;
use glam::{Vec3, vec2, vec3};

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Finish {
    weather: f32,
    flush: f32,
    circles: f32,
    stubble: f32,
    follicles: u32,
    scar: f32,
    mole: f32,
    kohl: f32,
    rouge: f32,
    stain: f32,
}

impl Finish {
    pub(super) fn of(spec: &CharacterSpec) -> Self {
        let value = |key: &str| {
            spec.sliders
                .get(key)
                .copied()
                .filter(|v| v.is_finite())
                .unwrap_or_default()
                .clamp(-1., 1.)
        };
        let stubble = match spec.appearance.beard {
            BeardStyle::CleanShaven => 0.0,
            BeardStyle::LightStubble => 0.36,
            BeardStyle::HeavyStubble => 0.84,
            BeardStyle::ShortBeard => 0.48,
        };
        let stubble = value("skin.stubble").max(stubble);
        Self {
            stubble,
            follicles: if stubble > 0. {
                (spec.seed ^ (spec.seed >> 32)) as u32
            } else {
                0
            },
            weather: value("skin.weather").max(0.),
            flush: value("skin.flush").max(0.),
            circles: value("skin.circles").max(0.),
            scar: value("skin.scar"),
            mole: value("skin.mole"),
            kohl: value("skin.kohl").max(0.),
            rouge: value("skin.rouge").max(0.),
            stain: value("skin.lip_stain"),
        }
    }
    fn shade_stubble(self, point: Vec3, grain: f32, variation: f32, sample: &mut Sample) {
        let x = point.x.abs();
        let y = point.y;
        let side = vec2(x, y);
        // The cheek line climbs towards the ears. Preserve a bare
        // philtrum, the skin below the lower lip and the lip corners.
        let jaw = fade(12., 30., x) * fade(69. - 0.92 * x, 94. - 0.92 * x, -y);
        let chin = fade(75., 94., -y);
        let strip = fade(50., 58., -y)
            * (1. - fade(60., 68., -y))
            * fade(1., 6., x)
            * (1. - fade(19., 28., x));
        let bare = 1.
            - fade(
                0.91,
                1.19,
                ((side - vec2(0., -69.)) / vec2(26., 13.)).length(),
            );
        let coverage = jaw.max(chin).max(strip) * (1. - bare) * fade(-5., 18., point.z + 0.36 * x);
        let density = self.stubble * coverage;
        let tip = super::spots(point.truncate(), 1.37, 0.94, self.follicles)
            + super::spots(point.truncate(), 1.02, 0.79, self.follicles ^ 0xdad1);
        let shadow = density * (1. + 0.12 * grain + 0.085 * variation);
        sample.tint -= vec3(0.325, 0.259, 0.228) * shadow + Vec3::splat(0.6 * density * tip);
        sample.height += 0.17 * density * tip;
        sample.roughness += 0.12 * density;
    }
    pub(super) fn at(self, point: Vec3, grain: f32, variation: f32) -> Sample {
        let x = point.x.abs();
        let y = point.y;
        let side = vec2(x, y);
        let mut sample = Sample::default();
        let cheek = patch(side, vec2(36., -29.), vec2(30., 21.));
        let bridge = patch(side, vec2(0., -28.), vec2(22., 24.));
        let brow = patch(side, vec2(0., 36.), vec2(63., 37.));
        let under = patch(side, vec2(31., -10.), vec2(21., 11.));
        let tip = patch(side, vec2(0., -38.), vec2(21., 15.));
        // The high planes catch the sun. Keep the transition across
        // the jaw broad so weathering does not read as cheek colour.
        let planes = patch(side, vec2(16., -9.), vec2(69., 77.));
        let exposed =
            (0.42 * planes + 0.39 * cheek + 0.36 * bridge + 0.49 * brow + 0.31 * tip).min(1.);
        let uneven = (variation * 0.69 + 1. + grain * 0.083).clamp(0.62, 1.46);
        let sun = self.weather * exposed * uneven;
        let warm = self.flush * (cheek + tip * 0.63 + bridge * 0.26) * uneven;
        sample.tint -= vec3(0.128, 0.184, 0.216) * sun;
        sample.tint += vec3(0.024, -0.095, -0.083) * warm;
        sample.tint -= vec3(0.228, 0.281, 0.203) * under * self.circles;
        sample.roughness += sun * 0.07 - warm * 0.039;

        if self.stubble > 0. && y < -20. {
            self.shade_stubble(point, grain, variation, &mut sample);
        }
        if self.scar * point.x > 0. {
            // A fine healed cut crossing the cheekbone, with two short
            // stitch marks. Keep the highlights on the raised edges.
            let amount = self.scar.abs();
            let distance = x - 41.9 - 0.47 * (y + 19.) + 0.28 * (y * 0.48).sin() + grain * 0.19;
            let taper = bell((y + 29.) / 21.);
            let width = 0.65 + amount * 0.49;
            let stitch = bell(distance / 2.76)
                * (bell((y + 24. - distance * 0.38) / 0.76)
                    + bell((y + 32. - distance * 0.31) / 0.73));
            let line = bell(distance / width) * taper;
            let rim = bell((distance.abs() - width * 0.85) / 0.88) * taper;
            let faint = bell(distance / 3.) * taper;
            sample.tint += amount
                * (vec3(0.18, 0.177, 0.144) * (line + 0.57 * stitch)
                    + vec3(0.021, -0.121, -0.089) * faint);
            sample.height += amount * (0.185 * rim - 0.21 * line - 0.115 * stitch);
            sample.roughness -= 0.14 * amount * (line + stitch * 0.43);
        }
        if self.mole * point.x > 0. {
            let r = self.mole.abs();
            let distance = (side - vec2(30.4, -55.2)).length() + 0.067 * grain;
            let centre = 1. - fade(0.55 * r, 0.59 + 1.39 * r, distance);
            sample.tint -= vec3(0.64, 0.72, 0.67) * centre * r;
            sample.height += 0.17 * centre * r;
        }
        if self.kohl > 0. && (14.0..54.0).contains(&x) && y.abs() < 17. {
            // Concentrate colour at the lashes. Soften the outer corner
            // along the lid fold, fading well before the brow.
            let t = ((x - 30.) / 13.2).clamp(-1., 1.);
            let arch = 1. - t * t;
            let upper = -1.32 + 4.84 * arch + 0.24 * t;
            let lower = -1.32 - 4.6 * arch - 0.22 * t;
            let along = fade(16., 23., x) * (1. - fade(41., 45., x));
            let lash = bell((y - upper - 0.95) / 2.45) * along;
            let lower_lash = bell((y - lower + 0.68) / 1.97) * along * fade(21., 35., x);
            let flick = bell((y - (x - 41.) * 0.46 + 0.13) / 1.96)
                * fade(38., 42., x)
                * (1. - fade(42., 49., x));
            let lid = patch(side, vec2(34., 5.1), vec2(18., 8.1));
            let edge = lash.max(flick).max(0.66 * lower_lash);
            sample.tint -=
                self.kohl * (vec3(0.82, 0.83, 0.78) * edge + vec3(0.38, 0.434, 0.289) * lid);
            sample.roughness -= self.kohl * 0.052 * lid;
        }
        if self.stain != 0. && x < 24. && y < -54. && y > -85. {
            let corner = 1. - (x / 23.).powi(2);
            let cupids_bow = 1.32 * bell((x - 5.) / 6.0);
            let top = -69. + corner * 7. + cupids_bow;
            let bottom = -69. - corner * 9.8;
            let cover = fade(bottom - 1.4, bottom + 1.64, y)
                * (1. - fade(top - 1.75, top + 1.55, y))
                * (1. - fade(19., 23., x))
                * fade(16., 24., point.z);
            let amount = self.stain * cover;
            if amount > 0. {
                sample.tint -= vec3(0.325, 0.605, 0.377) * amount;
                sample.roughness -= amount * 0.063;
            } else {
                sample.tint += vec3(-0.074, 0.47, 0.39) * (-amount);
                sample.roughness -= amount * 0.037;
            }
        }
        let blush = patch(side, vec2(38., -29. + (x - 38.) * 0.39), vec2(29., 17.));
        sample.tint += vec3(-0.005, -0.16, -0.097) * self.rouge * blush;
        sample
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preset_supplies_shadow_but_keeps_the_artists_heavier_finish() {
        let mut spec = CharacterSpec::default();
        assert_eq!(Finish::of(&spec).stubble.to_bits(), 0_f32.to_bits());
        spec.appearance.beard = BeardStyle::LightStubble;
        let light = Finish::of(&spec).stubble;
        spec.appearance.beard = BeardStyle::HeavyStubble;
        let heavy = Finish::of(&spec).stubble;
        assert!(light > 0. && heavy > light);
        spec.sliders.insert("skin.stubble".to_owned(), 0.95);
        assert!(Finish::of(&spec).stubble > heavy);
    }

    #[test]
    fn stubble_is_optional_and_stays_clear_of_the_mouth() {
        let face = Finish {
            stubble: 1.,
            ..Default::default()
        };
        for point in [
            vec3(0., -100., 20.),
            vec3(41., -62., 9.),
            vec3(10., -56., 35.),
        ] {
            let sample = face.at(point, 0., 0.);
            // Even in the taper above the lip, shadow should cool the
            // skin and roughen it. Its strength varies with coverage.
            assert!(sample.tint.x < sample.tint.y && sample.tint.y < sample.tint.z);
            assert!(sample.tint.z < 0. && sample.roughness > 0.);
            let half = Finish {
                stubble: 0.5,
                ..face
            }
            .at(point, 0., 0.);
            assert_eq!(half.tint * 2., sample.tint);
            assert_eq!(half.roughness * 2., sample.roughness);
            assert_eq!(Finish::default().at(point, 0., 0.).tint, Vec3::ZERO);
        }
        for point in [
            vec3(30., -8., 13.),
            vec3(9., -69., 30.),
            vec3(0., -101., -21.),
            vec3(3., -38., 37.),
        ] {
            assert_eq!(face.at(point, 0., 0.).tint, Vec3::ZERO);
        }
    }

    #[test]
    fn signed_marks_have_one_side_and_change_relief() {
        for sign in [-1., 1.] {
            let face = Finish {
                scar: sign,
                mole: sign,
                ..Default::default()
            };
            for centre in [vec3(37.2, -29., 14.), vec3(30.4, -55.2, 18.)] {
                let here = face.at(centre.with_x(centre.x * sign), 0., 0.);
                let there = face.at(centre.with_x(-centre.x * sign), 0., 0.);
                assert!(here.height.abs() > 0.04);
                assert!(here.tint.length() > 0.05);
                assert_eq!(there.tint, Vec3::ZERO);
                assert_eq!(there.height, 0.);
            }
        }
    }
    #[test]
    fn the_lip_stain_and_liner_fade_before_the_nose() {
        let face = Finish {
            stain: 1.,
            kohl: 1.,
            ..Default::default()
        };
        let lip = face.at(vec3(5., -65., 26.), 0., 0.);
        let lid = face.at(vec3(30., 3.5, 12.), 0., 0.);
        assert!(lip.tint.y < lip.tint.x && lip.roughness < 0.);
        assert!(lid.tint.max_element() < -0.55);
        assert_eq!(face.at(vec3(2., -37., 43.), 0., 0.).tint, Vec3::ZERO);
        assert_eq!(face.at(vec3(0., -69., 12.), 0., 0.).tint, Vec3::ZERO);
        assert_eq!(face.at(vec3(35., 17., 19.), 0., 0.).tint, Vec3::ZERO);
    }
}
