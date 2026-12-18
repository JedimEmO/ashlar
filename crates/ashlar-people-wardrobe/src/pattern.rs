//! Measured raglan jackets with a sewn waist, shaped sleeves, and a vented skirt.

mod dress;
mod lace;
pub use dress::{DressNeckline, DressPattern};

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use ashlar_people::{BakedMesh, BodyRegion, BodyRegionMask, MaterialBinding, MaterialParam};
use glam::{FloatExt, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::garment::{TriangleSurface, transfer_triangle_weights};
use crate::surface::RaySurface;
use crate::tailor::Section;
use crate::{BodyProfile, ClothSimData, ClothSimParams, TailoredOutput};
use crate::{PanelMesh as Panels, PanelVertex as Point};

/// Finish at the neck opening.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum CollarCut {
    /// A narrow upright band, open at the throat.
    Stand,
    /// A folded collar with two points over the front panels.
    TurnDown,
    /// Narrow binding lying flat around the neckline.
    Bound,
}

/// Construction of the front opening.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClosureCut {
    /// Single row of fabric-covered buttons.
    Buttons,
    /// Horizontal padded toggles.
    Toggles,
    /// Short throat opening with crossed cord.
    Laced,
    /// Diagonal folded facing running from waist to opposite collar.
    Wrap,
    /// A narrow fly down the centre front with a zip pull at the throat.
    Zip,
}

/// Dimensions in metres at 1.75 m stature. The cut scales with the wearer's height.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct JacketPattern {
    /// Closure used on the front panels.
    pub closure: ClosureCut,
    /// Extra radius at the sleeve opening, in metres.
    pub cuff_flare_m: f32,
    /// Additional drape in the vertical folds near the skirt hem.
    pub fold_depth_m: f32,
    /// Radial wearing ease at the waist, chest, and upper arms.
    pub ease_m: f32,
    /// Fraction of the shoulder-to-wrist path covered by each sleeve, from 0.18 to 1.0.
    pub sleeve_length: f32,
    /// Shoulder padding above the arm.
    pub padding_m: f32,
    /// Distance from waist seam to hem at the back. Use zero for a waist-length jacket.
    pub skirt_length_m: f32,
    /// Additional width at the hem on each side.
    pub flare_m: f32,
    /// Depth of the center-back vent as a fraction of the skirt length.
    pub vent_fraction: f32,
    /// Collar construction.
    pub collar: CollarCut,
    /// Fabric response of the skirt below the waist seam.
    pub cloth: ClothSimParams,
    /// Height of a standing collar.
    pub collar_m: f32,
    /// A band of the facing across the top of the chest and back and over the top of each
    /// shoulder: a colour block, as a department's colour on a uniform.
    pub yoke: bool,
    /// A patch pocket with a flap on each side of the chest.
    pub pockets: bool,
    /// A stiff board on the top of each shoulder, in the facing.
    pub boards: bool,
    /// How far the neckline stands out from the neck for what is worn under the garment.
    pub over_m: f32,
}

/// Depth of a skirt's hem pleats, as a multiple of the pattern's fold depth.
const HEM_PLEAT_DEPTH: f32 = 3.2;

impl Default for JacketPattern {
    fn default() -> Self {
        Self::traveler_coat()
    }
}

impl JacketPattern {
    /// Close padded jacket cut to the upper thigh.
    pub const fn gambeson() -> Self {
        Self {
            closure: ClosureCut::Toggles,
            cuff_flare_m: 0.,
            fold_depth_m: 0.006,
            ease_m: 0.015,
            sleeve_length: 0.86,
            padding_m: 0.008,
            skirt_length_m: 0.25,
            flare_m: 0.022,
            vent_fraction: 0.28,
            collar: CollarCut::Stand,
            cloth: ClothSimParams::gambeson(),
            collar_m: 0.035,
            yoke: false,
            pockets: false,
            boards: false,
            over_m: 0.,
        }
    }

    /// Full sleeves and a flared walking skirt with a deep rear vent.
    pub const fn traveler_coat() -> Self {
        Self {
            closure: ClosureCut::Buttons,
            cuff_flare_m: 0.003,
            fold_depth_m: 0.012,
            ease_m: 0.020,
            sleeve_length: 0.97,
            padding_m: 0.002,
            skirt_length_m: 0.48,
            flare_m: 0.073,
            vent_fraction: 0.52,
            collar: CollarCut::TurnDown,
            cloth: ClothSimParams::linen(),
            collar_m: 0.035,
            yoke: false,
            pockets: false,
            boards: false,
            over_m: 0.,
        }
    }

    /// Loose short-sleeved linen pullover with a bound neck and laced throat.
    pub const fn tunic() -> Self {
        Self {
            closure: ClosureCut::Laced,
            collar: CollarCut::Bound,
            ease_m: 0.016,
            sleeve_length: 0.39,
            cuff_flare_m: 0.010,
            skirt_length_m: 0.29,
            flare_m: 0.032,
            fold_depth_m: 0.009,
            vent_fraction: 0.17,
            padding_m: 0.,
            ..Self::traveler_coat()
        }
    }

    /// Fitted standing-collar doublet, with a short flared skirt at the hips.
    pub const fn doublet() -> Self {
        Self {
            closure: ClosureCut::Buttons,
            collar: CollarCut::Stand,
            ease_m: 0.009,
            sleeve_length: 0.88,
            cuff_flare_m: 0.,
            skirt_length_m: 0.185,
            flare_m: 0.035,
            fold_depth_m: 0.009,
            vent_fraction: 0.36,
            padding_m: 0.005,
            ..Self::traveler_coat()
        }
    }

    /// Calf-length robe with a crossed facing, bell sleeves and deep hem folds.
    pub const fn robe() -> Self {
        Self {
            closure: ClosureCut::Wrap,
            collar: CollarCut::Bound,
            ease_m: 0.024,
            sleeve_length: 0.94,
            cuff_flare_m: 0.048,
            skirt_length_m: 0.82,
            flare_m: 0.124,
            fold_depth_m: 0.024,
            vent_fraction: 0.38,
            padding_m: 0.,
            ..Self::traveler_coat()
        }
    }

    /// A one-piece suit's top half, cut close with full sleeves and no skirt, zipped down the
    /// front under a low standing collar, with a yoke and chest pockets. Its legs are the
    /// legwear slot's, in the same cloth.
    pub const fn jumpsuit() -> Self {
        Self {
            closure: ClosureCut::Zip,
            collar: CollarCut::Stand,
            collar_m: 0.028,
            ease_m: 0.012,
            sleeve_length: 0.96,
            cuff_flare_m: 0.,
            skirt_length_m: 0.,
            flare_m: 0.,
            fold_depth_m: 0.006,
            vent_fraction: 0.,
            padding_m: 0.003,
            yoke: true,
            pockets: true,
            ..Self::traveler_coat()
        }
    }

    /// A knee-length coat worn open over a suit: a turned-down collar, buttons, pockets above
    /// the hips and a vent at the back, cut with room for the suit under it.
    pub const fn lab_coat() -> Self {
        Self {
            closure: ClosureCut::Buttons,
            collar: CollarCut::TurnDown,
            ease_m: 0.030,
            sleeve_length: 0.94,
            cuff_flare_m: 0.006,
            skirt_length_m: 0.46,
            flare_m: 0.055,
            fold_depth_m: 0.008,
            vent_fraction: 0.42,
            padding_m: 0.004,
            over_m: 0.014,
            ..Self::traveler_coat()
        }
    }

    /// A waist-length jacket worn over a suit: a tall stiff collar, a zip, and a board on
    /// each shoulder.
    pub const fn duty_jacket() -> Self {
        Self {
            closure: ClosureCut::Zip,
            collar: CollarCut::Stand,
            collar_m: 0.048,
            ease_m: 0.026,
            sleeve_length: 0.95,
            cuff_flare_m: 0.,
            skirt_length_m: 0.,
            flare_m: 0.,
            fold_depth_m: 0.005,
            vent_fraction: 0.,
            padding_m: 0.010,
            boards: true,
            over_m: 0.012,
            cloth: ClothSimParams::gambeson(),
            ..Self::traveler_coat()
        }
    }

    pub(crate) fn closed_gown(&self) -> bool {
        self.closure == ClosureCut::Laced && self.vent_fraction <= 0. && self.skirt_length_m > 0.375
    }

    /// Cut and fit a jacket to the measured body. The facing trims the collar and front closure.
    pub fn build(
        self,
        name: &str,
        profile: &BodyProfile<'_>,
        fabric: MaterialBinding,
        facing: MaterialBinding,
    ) -> TailoredOutput {
        self.build_over(name, profile, fabric, facing, None)
    }

    /// Fit the skirt over a finished leg garment. Pass the registry's `legs` surface
    /// to inherit its hip and thigh shape and skinning.
    #[allow(
        clippy::too_many_lines,
        reason = "one garment, its trim and what is laid on it, fitted in one pass"
    )]
    pub fn build_over(
        self,
        name: &str,
        profile: &BodyProfile<'_>,
        fabric: MaterialBinding,
        facing: MaterialBinding,
        legs: Option<&BakedMesh>,
    ) -> TailoredOutput {
        let cut = Cut::new(profile, self);
        let woven = matches!(
            fabric.material.as_str(),
            "cloth:linen_tunic" | "cloth:bound_wool"
        );
        let fabric = if woven {
            fabric.with_param("repeat_v", MaterialParam::Bool(true))
        } else {
            fabric
        };
        let mut upper = Panels::default();
        let mut trim = Panels::default();
        for front in [true, false] {
            upper.grid(32, BODY_ROWS, !front, |u, v| cut.bodice(u, v, front));
        }
        let coverage = BodyRegionMask::TORSO
            .with(BodyRegion::Neck)
            .with(BodyRegion::Pelvis)
            .union(BodyRegionMask::UPPER_ARMS)
            .with(BodyRegion::ForearmL)
            .with(BodyRegion::ForearmR)
            .with(BodyRegion::WristL)
            .with(BodyRegion::WristR);
        let surface = FittingSkin::body(profile, coverage);
        let chest = RaySurface::new(
            profile,
            BodyRegionMask::TORSO.union(BodyRegionMask::UPPER_ARMS),
        );
        let fit_upper = |pt: &mut Point| {
            let level = if pt.p.x.abs() > 0.16 * profile.height {
                1.0
            } else {
                ((pt.p.y - cut.waist) / (0.08 * cut.scale)).clamp(0.0, 1.0)
            };
            // At the raglan seam the nearest skin can belong to the inner arm.
            // A front/back depth check keeps the panel outside the chest as well.
            let near_pit = (1.0 - ((pt.p.y - cut.pit) / (0.125 * cut.scale)).abs()).clamp(0.0, 1.0);
            let dz = pt.p.z - cut.neck.z;
            // The shoulder blades project behind the armhole, often
            // above the armpit. Fade the depth allowance into the collar.
            let blades = ((-dz / cut.scale - 0.016) / 0.034).clamp(0., 1.)
                * ((pt.p.x.abs() / profile.height - 0.033) / 0.02).clamp(0., 1.)
                * ((pt.p.y - cut.pit) / (0.045 * cut.scale) + 0.7).clamp(0., 1.);
            // A hard lateral threshold made adjacent yarns jump from the
            // ribs to the front of the chest, folding the panel back on itself.
            // Taper the allowance on both sides of the armhole.
            let x = pt.p.x.abs() / profile.height;
            let lateral = ((x - 0.017) / 0.037).clamp(0., 1.);
            let outside = ((0.169 - x) / 0.027).clamp(0., 1.);
            let depth = ((dz.abs() / cut.scale - 0.005) / 0.021).clamp(0., 1.);
            let reach = (near_pit * lateral * lateral).max(blades).sqrt() * outside * depth;
            if reach > 0. {
                let direction = Vec3::Z * dz.signum();
                let start = pt.p + direction * 0.16 * cut.scale;
                if let Some(depth) = chest.radius(start, -direction, 0.22 * cut.scale) {
                    pt.p += direction
                        * ((0.16 * cut.scale - depth + cut.pattern.ease_m * cut.scale).max(0.0)
                            * reach);
                }
            }
            let authored = (pt.joints, pt.weights);
            surface.fit(pt, cut.pattern.ease_m * cut.scale * 0.75, level);
            // The arm and ribs almost touch in bind pose. At the armhole, keep
            // the continuous raglan weights across the bodice and sleeve seam.
            let lateral = ((pt.p.x.abs() / profile.height - 0.047) / 0.045).clamp(0., 1.);
            let shoulder = ((pt.p.y - cut.pit) / (0.090 * cut.scale) + 1.0).clamp(0., 1.);
            // Only the axilla needs the authored blend. Carry the upper back
            // and shoulder cap on the same bones as the skin beneath them.
            let pit = (1. - (pt.p.y - cut.pit).max(0.) / (0.065 * cut.scale)).clamp(0., 1.);
            let inner = (1. - dz.abs() / (0.082 * cut.scale)).clamp(0., 1.);
            let blend = lateral * shoulder * pit * inner;
            if blend > 0.0 {
                (pt.joints, pt.weights) = transfer_triangle_weights(
                    [0, 1, 1],
                    [1.0 - blend, blend, 0.0],
                    &[pt.joints, authored.0],
                    &[pt.weights, authored.1],
                );
            }
        };
        for pt in &mut upper.points {
            fit_upper(pt);
        }
        if woven {
            for first in [0, 33 * (BODY_ROWS + 1)] {
                upper.weave(first, 32, BODY_ROWS, LINEN_TILE * cut.scale);
            }
        }
        // Trim stands off the cloth under it: fitted to one shell, the two fought for
        // each pixel in blocks of the cloth's grid.
        let fit_trim = |pt: &mut Point| {
            fit_upper(pt);
            surface.lift(pt, TRIM_M * cut.scale);
        };
        cut.collar(&mut trim, woven);
        trim.points.iter_mut().for_each(&fit_trim);
        for side in [-1.0, 1.0] {
            let arm = cut.arm(side);
            let first = upper.points.len();
            cut.sleeve(&mut upper, &arm);
            for pt in &mut upper.points[first..] {
                fit_upper(pt);
            }
            ease_underarm(&mut upper.points[first..]);
            if woven {
                upper.weave(first, 3 * YOKE_ROWS, SLEEVE_ROWS, LINEN_TILE * cut.scale);
            }
            cut.cuff(&mut trim, &upper.points[first..], side, woven);
            // The yoke goes over the top of the shoulder, and a board over the yoke.
            let (cut, arm, surface, fit_upper) = (&cut, &arm, &surface, &fit_upper);
            let on_sleeve = |u: [f32; 2], v: [f32; 2], lift: f32| {
                move |a: f32, b: f32| {
                    let mut pt = cut.sleeve_point(arm, u[0].lerp(u[1], a), v[0].lerp(v[1], b));
                    fit_upper(&mut pt);
                    surface.lift(&mut pt, lift * cut.scale);
                    pt
                }
            };
            if self.yoke {
                // Lifted a little more than the bodice's yoke it meets at the raglan seam, so
                // the two do not fight for the seam's pixels.
                trim.grid(
                    10,
                    4,
                    side > 0.0,
                    on_sleeve(YOKE_CAP, [0.0, 0.16], 1.6 * TRIM_M),
                );
            }
            if self.boards {
                trim.grid(3, 4, side > 0.0, on_sleeve(BOARD, [0.0, 0.2], 2.6 * TRIM_M));
            }
        }
        if self.yoke {
            for front in [true, false] {
                trim.grid(32, 4, !front, |u, v| {
                    let mut pt = cut.bodice(u, YOKE_V.lerp(1.0, v), front);
                    fit_trim(&mut pt);
                    pt
                });
            }
        }
        let mut pockets = Panels::default();
        if self.pockets {
            for side in [-1.0_f32, 1.0] {
                let across = |a: f32| 0.5 + side * POCKET_U[0].lerp(POCKET_U[1], a);
                // The bag, then its flap over the top of it, standing off the bag.
                pockets.grid(6, 5, side < 0.0, |a, b| {
                    let mut pt = cut.bodice(across(a), POCKET_V[0].lerp(POCKET_V[1], b), true);
                    fit_trim(&mut pt);
                    pt
                });
                trim.grid(6, 2, side < 0.0, |a, b| {
                    let v = (POCKET_V[1] - 0.035).lerp(POCKET_V[1] + 0.012, b);
                    let mut pt = cut.bodice(across(a), v, true);
                    fit_trim(&mut pt);
                    surface.lift(&mut pt, 1.6 * TRIM_M * cut.scale);
                    pt
                });
            }
        }
        let mut fasteners = Panels::default();
        if woven && self.closure == ClosureCut::Laced {
            lace::sew(&upper.points, &mut trim, &mut fasteners, cut.scale);
        } else {
            cut.closure(&mut trim, &mut fasteners, fit_trim);
        }
        let mut thread = facing.clone();
        if let Some(MaterialParam::Color(color)) = facing.params.get("trim") {
            thread.fallback.base_color = [color[0], color[1], color[2], 1.];
            thread
                .params
                .insert("dye".into(), MaterialParam::Color(*color));
            thread.params.remove("trim");
        }
        let skirt = (self.skirt_length_m > 0.0).then(|| {
            let mut lower = fabric.clone();
            if woven && let Some(&trim) = facing.params.get("trim") {
                lower = lower
                    .with_param("trim", trim)
                    .with_param("edge_trim", MaterialParam::Float(1.))
                    .with_param(
                        "band_scale",
                        MaterialParam::Float(self.skirt_length_m / 0.036),
                    );
            }
            // A long closed coat is worn as a gown. Carry the rear
            // panel over the whole seat and the trousers beneath it.
            let closed = self.closed_gown();
            let hips = closed.then(|| {
                RaySurface::new(
                    profile,
                    BodyRegionMask::TORSO
                        .union(BodyRegionMask::UPPER_LEGS)
                        .with(BodyRegion::Pelvis),
                )
            });
            cut.skirt(name, lower, legs, hips.as_ref(), None)
        });
        let mut bag = fabric.clone();
        for channel in &mut bag.fallback.base_color[..3] {
            *channel *= POCKET_SHADE;
        }
        if let Some(MaterialParam::Color(dye)) = bag.params.get_mut("dye") {
            *dye = dye.map(|c| c * POCKET_SHADE);
        }
        let mut out = TailoredOutput {
            meshes: vec![
                upper.finish_sewn(format!("{name}_upper"), fabric),
                trim.finish(format!("{name}_collar"), facing),
            ],
            cloth: Vec::new(),
        };
        if !fasteners.points.is_empty() {
            out.meshes
                .push(fasteners.finish(format!("{name}_fasteners"), thread));
        }
        if !pockets.points.is_empty() {
            out.meshes
                .push(pockets.finish(format!("{name}_pockets"), bag));
        }
        if let Some((mesh, cloth)) = skirt {
            out.meshes.push(mesh);
            out.cloth.push(cloth);
        }
        out
    }
}

/// A 16 cm repeat resolves a 2.5 mm yarn even on a 256 texel map.
const LINEN_TILE: f32 = 0.16;
const YOKE_ROWS: usize = 8;
const SLEEVE_ROWS: usize = 24;
const BODY_ROWS: usize = 20;
const PIT_ROW: usize = BODY_ROWS - YOKE_ROWS;
const NECK_ANGLE: f32 = PI * 0.26;

/// Where the arm rests against the ribs, projecting adjacent samples onto
/// their nearest skin triangle can send them to opposite sides of the gap.
/// Spread the fabric between the two fixed rings. Keep the raglan seam
/// and the outer shoulder cap exactly where the pattern put them.
fn ease_underarm(sleeve: &mut [Point]) {
    const COLS: usize = 3 * YOKE_ROWS;
    const STRIDE: usize = COLS + 1;
    const END: usize = 7;
    let cap = &mut sleeve[..(END + 1) * STRIDE];
    let origin: Vec<_> = cap.iter().map(|pt| pt.p).collect();
    let mut next = origin.clone();
    for _ in 0..24 {
        for row in 1..END {
            for col in 0..COLS {
                let d = col.min(COLS - col);
                if d >= YOKE_ROWS {
                    continue;
                }
                let i = row * STRIDE + col;
                let across = (cap[i - STRIDE].p + cap[i + STRIDE].p) * 0.5;
                let prev = if col == 0 { i + COLS - 1 } else { i - 1 };
                let around = (cap[prev].p + cap[i + 1].p) * 0.5;
                let t = (d as f32 / YOKE_ROWS as f32).powi(3);
                next[i] = origin[i].lerp(across.lerp(around, 0.20), 1.0 - t);
            }
            next[row * STRIDE + COLS] = next[row * STRIDE];
        }
        for (pt, &p) in cap.iter_mut().zip(&next) {
            pt.p = p;
        }
    }
}

/// A long closed skirt hangs from both legs. At the centre front the two
/// UV vertices must follow exactly the same joints even without a cloth
/// solver. Spread the pull from each knee across several adjacent folds.
fn closed_ring(ring: &mut [Point]) {
    let count = ring.len();
    let mut source = ring.to_vec();
    for stride in [3, 2, 1] {
        for (i, pt) in ring.iter_mut().enumerate() {
            let [a, b, c] = [
                source[(i + count - stride) % count],
                source[i],
                source[(i + stride) % count],
            ];
            (pt.joints, pt.weights) = transfer_triangle_weights(
                [0, 1, 2],
                [0.25, 0.5, 0.25],
                &[a.joints, b.joints, c.joints],
                &[a.weights, b.weights, c.weights],
            );
        }
        source.copy_from_slice(ring);
    }
}

/// An arm a sleeve is cut for.
struct Arm {
    side: f32,
    shoulder: Vec3,
    elbow: Vec3,
    wrist: Vec3,
    joints: [u16; 4],
    skin: RaySurface,
}

struct Cut<'a, 'b> {
    profile: &'a BodyProfile<'b>,
    pattern: JacketPattern,
    scale: f32,
    waist: f32,
    pit: f32,
    neck: Vec3,
    sections: [Section; 4],
    neck_width: f32,
    neck_depth: f32,
    spine: [u16; 4],
    /// The skin of the trunk and of the seat under it.
    trunk: RaySurface,
}

// Fit over the trouser band. Leave more room across the belly as the hips flex.
fn dress_gap(front: f32) -> f32 {
    0.024 + 0.006 * front.max(0.)
}

impl<'a, 'b> Cut<'a, 'b> {
    fn new(profile: &'a BodyProfile<'b>, pattern: JacketPattern) -> Self {
        let scale = profile.height / 1.75;
        let neck = profile.bone_pos(&["neck_01", "neck"], Vec3::new(0.0, 0.83, 0.0));
        let shoulder = profile.bone_pos(&["upperarm_l"], Vec3::new(0.12, 0.80, 0.0));
        let (width, depth) =
            profile
                .region_bounds(BodyRegion::Neck.bit())
                .map_or((0.068, 0.073), |(lo, hi)| {
                    (
                        ((hi.x - lo.x) * 0.44 / scale).clamp(0.059, 0.084),
                        ((hi.z - lo.z) * 0.40 / scale).clamp(0.061, 0.085),
                    )
                });
        let waist = profile.waist_y();
        let pit = shoulder.y - 0.125 * scale;
        let sections =
            std::array::from_fn(|row| Section::measure(profile, waist.lerp(pit, row as f32 / 3.0)));
        Self {
            profile,
            pattern,
            scale,
            waist,
            pit,
            sections,
            neck,
            neck_width: (width + 0.008 + pattern.over_m) * scale,
            neck_depth: (depth + 0.009 + pattern.over_m) * scale,
            spine: [
                profile.bone(&["pelvis", "hips"]),
                profile.bone(&["spine_01", "spine"]),
                profile.bone(&["spine_02"]),
                profile.bone(&["spine_03", "chest"]),
            ],
            trunk: RaySurface::new(
                profile,
                BodyRegionMask::TORSO.union(BodyRegionMask::UPPER_LEGS),
            ),
        }
    }

    /// `p` on the hem at the waist, moved out where the skin stands outside the cutting
    /// block there: a block is an ellipse, and a seat is squarer than one.
    fn hemmed(&self, p: Vec3) -> Vec3 {
        let centre = Vec3::new(0., p.y, self.sections[0].center_z);
        let out = (p - centre).with_y(0.);
        let Some(skin) = out
            .try_normalize()
            .and_then(|out| self.trunk.reach(centre, out, 0.6 * self.scale))
        else {
            return p;
        };
        let short = skin + SKIRT_CLEARANCE * self.scale - out.length();
        if short > 0. {
            p + out.normalize() * short
        } else {
            p
        }
    }

    fn neckline(&self, theta: f32) -> Vec3 {
        let (s, c) = theta.sin_cos();
        self.neck
            + Vec3::new(
                s * self.neck_width,
                (-0.009
                    - (if self.pattern.collar == CollarCut::Bound {
                        0.055
                    } else {
                        0.031
                    }) * c.max(0.0).powi(2))
                    * self.scale,
                c * self.neck_depth,
            )
    }

    fn body_point(&self, p: Vec3) -> Point {
        let blend = ((p.y - self.waist) / (self.pit - self.waist).max(0.05)).clamp(0.0, 1.0);
        let spine = (1.0 - blend) * 0.35;
        let pelvis = (1.0 - blend) * 0.65;
        Point {
            p,
            joints: self.spine,
            weights: [pelvis, spine, blend * (1.0 - blend), blend * blend],
        }
    }

    fn bodice(&self, u: f32, v: f32, front: bool) -> Point {
        let pit_v = PIT_ROW as f32 / BODY_ROWS as f32;
        let t = ((v - pit_v) / (1.0 - pit_v)).clamp(0.0, 1.0);
        let arc = (2.0 * u - 1.0) * FRAC_PI_2.lerp(NECK_ANGLE, t);
        let theta = if front { arc } else { PI - arc };
        let neck = self.neckline(theta);
        let level = (v / pit_v).min(1.0) * 3.0;
        let i = (level as usize).min(2);
        let ease = self.scale * self.pattern.ease_m;
        let mut lower = self.sections[i].point(theta, ease);
        if i == 0 {
            lower = self.hemmed(lower);
        }
        let upper = self.sections[i + 1].point(theta, ease);
        let chest = lower.lerp(upper, level - i as f32);
        self.body_point(chest.lerp(neck, t))
    }

    fn armhole(&self, side: f32, u: f32) -> Point {
        // The first and last thirds are the matching edges of the two bodice panels.
        let edge = f32::from(side > 0.0);
        let pit_v = PIT_ROW as f32 / BODY_ROWS as f32;
        if u <= 1.0 / 3.0 {
            self.bodice(edge, pit_v.lerp(1.0, 3.0 * u), true)
        } else if u >= 2.0 / 3.0 {
            self.bodice(edge, 1.0_f32.lerp(pit_v, 3.0 * u - 2.0), false)
        } else {
            self.body_point(self.neckline(side * NECK_ANGLE.lerp(PI - NECK_ANGLE, 3.0 * u - 1.0)))
        }
    }

    /// What a sleeve on `side` is measured from: its bones, joints and the skin of its arm.
    fn arm(&self, side: f32) -> Arm {
        let left = side > 0.0;
        let names = if left {
            ["upperarm_l", "lowerarm_l", "hand_l", "clavicle_l"]
        } else {
            ["upperarm_r", "lowerarm_r", "hand_r", "clavicle_r"]
        };
        let shoulder = self
            .profile
            .bone_pos(&names[..1], Vec3::new(0.12 * side, 0.80, 0.0));
        let elbow_names = [names[1], if left { "forearm_l" } else { "forearm_r" }];
        let elbow = self
            .profile
            .bone_pos(&elbow_names, Vec3::new(0.23 * side, 0.68, 0.0));
        let wrist = self
            .profile
            .bone_pos(&names[2..3], Vec3::new(0.30 * side, 0.61, 0.09));
        let joints = [&names[..1], &elbow_names, &names[2..3], &names[3..]]
            .map(|aliases| self.profile.bone(aliases));
        let mask = if left {
            BodyRegion::ShoulderL
                .bit()
                .with(BodyRegion::UpperArmL)
                .with(BodyRegion::ForearmL)
                .with(BodyRegion::WristL)
        } else {
            BodyRegion::ShoulderR
                .bit()
                .with(BodyRegion::UpperArmR)
                .with(BodyRegion::ForearmR)
                .with(BodyRegion::WristR)
        };
        Arm {
            side,
            shoulder,
            elbow,
            wrist,
            joints,
            skin: RaySurface::new(self.profile, mask),
        }
    }

    /// The point of the sleeve on `arm` at `u` round its armhole and `v` from the armhole to
    /// the cuff.
    #[allow(
        clippy::many_single_char_names,
        reason = "a pattern's u and v, the sine and cosine round the arm, and the point"
    )]
    fn sleeve_point(&self, arm: &Arm, u: f32, v: f32) -> Point {
        const ROWS: f32 = SLEEVE_ROWS as f32;
        const CAP_ROWS: f32 = 6.;
        let Arm {
            side,
            shoulder,
            elbow,
            wrist,
            joints,
            ref skin,
        } = *arm;
        let root = self.armhole(side, u);
        if v == 0.0 {
            return root;
        }
        let upper = (elbow - shoulder).normalize_or_zero();
        let lower = (wrist - elbow).normalize_or_zero();
        let cap = (v * ROWS / CAP_ROWS).min(1.0);
        let reach = self.pattern.sleeve_length.clamp(0.18, 1.0);
        let run = ((v * ROWS - CAP_ROWS) / (ROWS - CAP_ROWS)).max(0.0);
        let len = (elbow - shoulder).length();
        let cuff_distance = (len + (wrist - elbow).length()) * reach;
        let dist = (0.32 * len)
            .min(cuff_distance * 0.7)
            .lerp(cuff_distance, run);
        let fore = ((dist - len) / (wrist - elbow).length().max(0.001)).clamp(0.0, 1.0);
        let center = shoulder + upper * dist.min(len) + (wrist - elbow) * fore;
        let elbow_mix = ((dist - len) / (0.11 * self.scale) + 0.5).clamp(0.0, 1.0);
        let axis = upper.lerp(lower, elbow_mix).normalize_or_zero();
        let up = (Vec3::Y - axis * axis.y).normalize_or_zero();
        let forward = axis.cross(up) * side;
        let (s, c) = (TAU * u).sin_cos();
        let dir = forward * s - up * c;
        let ease = self.pattern.ease_m * self.scale;
        let base = (0.053_f32.lerp(0.031, run) + self.pattern.padding_m) * self.scale;
        let radius = skin
            .radius(center, dir, 0.14 * self.scale)
            .unwrap_or(base)
            .max(base);
        let cuff = ((run - 0.88) / 0.04).clamp(0.0, 1.0) * ((1.0 - run) / 0.024).clamp(0.0, 1.0);
        let fold =
            0.003 * self.scale * (run * PI * 15.0 + s * 1.8).cos() * elbow_mix * (1.0 - fore);
        let flare = self.pattern.cuff_flare_m * self.scale * run.powi(2);
        let shell = center + dir * (radius + ease + flare + fold + cuff * 0.003 * self.scale);
        let mut p = root.p.lerp(shell, cap);
        if cap < 1.0 {
            // Crown allowance gives the shoulder a curved cap between the neck and arm rings.
            p.y += (cap * PI).sin() * (0.024 + self.pattern.padding_m) * self.scale * (-c).max(0.0);
            p.z += (cap * PI).sin() * s * 0.019 * self.scale;
        }
        let cap_skin = cap * cap * (3.0 - 2.0 * cap);
        Point {
            p,
            joints: [self.spine[3], joints[3], joints[0], joints[1]],
            weights: [
                1.0 - cap_skin,
                (1.0 - cap) * cap_skin,
                cap * cap_skin * (1.0 - elbow_mix),
                cap * cap_skin * elbow_mix,
            ],
        }
    }

    fn sleeve(&self, panels: &mut Panels, arm: &Arm) {
        panels.grid(3 * YOKE_ROWS, SLEEVE_ROWS, arm.side > 0.0, |u, v| {
            self.sleeve_point(arm, u, v)
        });
    }

    fn cuff(&self, trim: &mut Panels, sleeve: &[Point], side: f32, woven: bool) {
        let cols = 3 * YOKE_ROWS;
        let stride = cols + 1;
        let end = &sleeve[sleeve.len() - stride..];
        let start = &sleeve[sleeve.len() - 2 * stride..sleeve.len() - stride];
        let center = end[..cols].iter().map(|pt| pt.p).sum::<Vec3>() / cols as f32;
        if woven {
            // Copy the last three fitted rows so the embroidered cuff rides
            // on exactly the same joints and folds as the short sleeve.
            trim.patch(cols, 5, side > 0., |u, v| {
                let i = (u * cols as f32).round() as usize;
                let row = (v * 5.).round() as usize;
                let back = 3_usize.saturating_sub(row);
                let mut pt = sleeve[sleeve.len() - (back + 1) * stride + i];
                let radial = (end[i].p - center).normalize_or_zero();
                pt.p += radial * [0.0025, 0.0035, 0.0035, 0.002, 0.004, -0.004][row] * self.scale;
                let across = [0.0, 0.315, 0.63, 0.94, 0.97, 1.0][row];
                (pt, Vec2::new(2. * u, across))
            });
            return;
        }
        // The last row returns into the sleeve opening, exposing the thickness of the facing.
        trim.grid(cols, 3, side > 0.0, |u, v| {
            let i = (u * cols as f32).round() as usize;
            let radial = (end[i].p - center).normalize_or_zero();
            let mut pt = if v == 0.0 { start[i] } else { end[i] };
            let offset = if v < 0.6 {
                0.002
            } else if v < 0.9 {
                0.004
            } else {
                -0.004
            };
            pt.p += radial * offset * self.scale;
            pt
        });
    }

    fn closure(&self, trim: &mut Panels, fasteners: &mut Panels, fit_upper: impl Fn(&mut Point)) {
        let cut = self.pattern.closure;
        let fitted = |u: f32, v: f32| {
            let mut pt = self.bodice(u, v, true);
            fit_upper(&mut pt);
            pt
        };
        if cut == ClosureCut::Laced {
            for side in [-1., 1.] {
                trim.grid(3, 12, false, |u, v| {
                    let mut pt = fitted(
                        0.5 + side * (0.035 + 0.010 * u) * (0.3 + 0.7 * v),
                        0.72 + 0.28 * v,
                    );
                    pt.p.z += 0.002 * self.scale;
                    pt
                });
                for row in 0..3 {
                    fasteners.grid(8, 2, true, |u, v| {
                        let level = (row as f32 + u) / 3.;
                        let mut pt = fitted(
                            0.5 + side * (2. * u - 1.) * (0.013 + 0.022 * level),
                            0.73 + 0.24 * level + 0.007 * v,
                        );
                        pt.p.z += (0.004 + 0.001 * (PI * u).sin()) * self.scale;
                        pt
                    });
                }
            }
            return;
        }
        if self.pattern.collar == CollarCut::TurnDown {
            // Folded pocket welts sit on the front panels immediately above the belt.
            for side in [-1., 1.] {
                trim.grid(12, 4, false, |u, v| {
                    let mut pt =
                        fitted(0.5 + side * (0.11 + 0.15 * u), 0.16 + 0.13 * u + 0.026 * v);
                    pt.p.z += (0.003 + 0.002 * (PI * v).sin()) * self.scale;
                    pt
                });
            }
        }
        let placket = |u: f32, v: f32| {
            let wrap = cut == ClosureCut::Wrap;
            let width = match cut {
                ClosureCut::Wrap => 0.030,
                ClosureCut::Zip => 0.014,
                _ => 0.010,
            } * self.scale;
            let half_span = self.sections[0]
                .width
                .lerp(self.neck_width, v.powi(4))
                .max(0.02);
            let center = if wrap { 0.71 - 0.49 * v } else { 0.5 };
            let mut pt = fitted(center + (u - 0.5) * width / half_span, v);
            pt.p.z += self.scale * (0.002 + 0.003 * (PI * u).sin());
            pt
        };
        trim.grid(4, BODY_ROWS, false, placket);
        if cut == ClosureCut::Wrap {
            return;
        }
        if cut == ClosureCut::Zip {
            // The pull hangs from the slider at the throat.
            let anchor = placket(0.5, 0.955);
            fasteners.grid(2, 3, true, |u, v| {
                let mut pt = anchor;
                pt.p += Vec3::new((u - 0.5) * 0.009, -0.020 * v, 0.003 + 0.002 * v) * self.scale;
                pt
            });
            return;
        }
        for height in [0.18, 0.37, 0.56, 0.75, 0.92] {
            let anchor = placket(0.52, height);
            fasteners.grid(16, 4, true, |u, v| {
                let (s, c) = (TAU * u).sin_cos();
                let radius = 0.0065 * (v * FRAC_PI_2).cos().max(0.06);
                let mut pt = anchor;
                let width = if cut == ClosureCut::Toggles { 2.4 } else { 1.0 };
                pt.p += Vec3::new(s * radius * width, c * radius, 0.001 + 0.007 * v) * self.scale;
                pt
            });
        }
    }

    fn collar(&self, panels: &mut Panels, woven: bool) {
        let turned = matches!(self.pattern.collar, CollarCut::TurnDown);
        panels.patch(48, 4, false, |u, v| {
            let gap = if turned {
                0.09 + v * 0.52
            } else if woven {
                0.
            } else {
                0.09
            };
            let theta = gap + u * (TAU - 2.0 * gap);
            let (s, c) = theta.sin_cos();
            let base = self.neckline(theta);
            let (out, rise) = if turned {
                if v <= 0.25 {
                    (0.001, v * 0.084)
                } else {
                    let fold = (v - 0.25) / 0.75;
                    let tip = c.max(0.0).powi(5);
                    (
                        fold * (0.044 + 0.040 * tip - 0.018 * (-c).max(0.0)),
                        0.021 - fold * (0.025 + 0.068 * tip + 0.025 * (-c).max(0.0)),
                    )
                }
            } else if self.pattern.collar == CollarCut::Bound {
                if woven {
                    (0.020 * v, -0.019 * v + 0.004 * (v * PI).sin())
                } else {
                    (0.011 * v, -0.007 * v + 0.003 * (v * PI).sin())
                }
            } else {
                (0.004 * (v * PI).sin(), v * self.pattern.collar_m)
            };
            (
                self.body_point(base + Vec3::new(s * out, rise, c * out) * self.scale),
                Vec2::new(if woven { 2. * u } else { u }, 1. - v),
            )
        });
    }

    fn waist_point(&self, theta: f32, surface: Option<&RaySurface>, dress: bool) -> Vec3 {
        let section = &self.sections[0];
        let min_gap = if dress { dress_gap(theta.cos()) } else { 0. };
        let mut p = self.hemmed(section.point(theta, self.pattern.ease_m * self.scale));
        if let Some(surface) = surface {
            let center = Vec3::new(0., self.waist, section.center_z);
            let dir = (p - center).normalize_or(Vec3::Z);
            if let Some(hit) = surface.radius(center, dir, 0.35 * self.scale) {
                p = center + dir * (hit + (self.pattern.ease_m + 0.004).max(min_gap) * self.scale);
            }
        }
        p
    }

    #[allow(clippy::too_many_lines)]
    fn skirt(
        &self,
        name: &str,
        material: MaterialBinding,
        legs: Option<&BakedMesh>,
        hip_surface: Option<&RaySurface>,
        bodice: Option<&FittingSkin<'_>>,
    ) -> (BakedMesh, ClothSimData) {
        // Denser gores catch the narrower silk pleats, especially
        // at the hem. Reuse both rows while sewing the rings.
        let damask = material.material == "cloth:damask";
        let wool = material.material == "cloth:bound_wool";
        let (columns, rows): (usize, usize) = if damask {
            (112, 28)
        } else if wool {
            (96, 24)
        } else {
            (64, 18)
        };
        let mut panels = Panels::default();
        let mut pins = Vec::new();
        let mut stitches = Vec::new();
        let mut prev = vec![0; columns + 2];
        let mut curr = prev.clone();
        let mut ring = Vec::with_capacity(columns + 2);
        let seat_depth = if hip_surface.is_some() { 0.21 } else { 0.15 };
        let seat_y = self.waist - seat_depth * self.scale;
        let mut seat = Section::from_regions(self.profile, seat_y, BodyRegionMask::UPPER_LEGS);
        if hip_surface.is_some() {
            // The fullest part of the seat moves with the body shape. Carry its
            // width and depth down to the hem so the skirt cannot turn under it.
            for depth in [0.13, 0.17, 0.25, 0.29] {
                let ring = Section::from_regions(
                    self.profile,
                    self.waist - depth * self.scale,
                    BodyRegionMask::UPPER_LEGS,
                );
                let back = (seat.center_z - seat.depth).min(ring.center_z - ring.depth);
                let front = (seat.center_z + seat.depth).max(ring.center_z + ring.depth);
                seat.width = seat.width.max(ring.width);
                seat.center_z = f32::midpoint(front, back);
                seat.depth = (front - back) * 0.5;
            }
        }
        let braided = material.params.contains_key("band_scale");
        let tile = if damask {
            0.384
        } else if braided {
            0.164
        } else if material.material == "cloth:calico" {
            0.36
        } else {
            0.52
        } * self.scale;
        let mut uv_width = PI * (seat.width + seat.depth) / tile;
        if braided {
            // End on a complete motif at the centre seam.
            let repeats = if damask {
                4.
            } else if wool {
                12.
            } else {
                5.
            };
            uv_width = (uv_width * repeats).round() / repeats;
        }
        let vent_row =
            ((1.0 - self.pattern.vent_fraction.clamp(0.0, 1.0)) * rows as f32).round() as usize;
        let hip_fit = legs.and_then(|mesh| {
            crate::band::BandFit::measure(
                mesh,
                seat_y - 0.07 * self.scale,
                self.waist - 0.07 * self.scale,
                columns,
                0.010 * self.scale,
            )
        });
        let guide = legs.map_or_else(
            || {
                FittingSkin::body(
                    self.profile,
                    BodyRegionMask::UPPER_LEGS
                        .with(BodyRegion::ShinL)
                        .with(BodyRegion::ShinR),
                )
            },
            FittingSkin::garment,
        );
        // The seat and the thighs themselves. Where a body is fullest between the waist
        // and the seat, the rings above are measured too narrow for it.
        let body = RaySurface::new(self.profile, BodyRegionMask::UPPER_LEGS);
        for row in 0..=rows {
            let v = row as f32 / rows as f32;

            for col in 0..curr.len() {
                // Both back panels use one particle per row until the vent opens.
                if col == columns / 2 + 1 && row <= vent_row {
                    curr[col] = curr[columns / 2];
                    continue;
                }
                let column = if col > columns / 2 { col - 1 } else { col };
                let u = column as f32 / columns as f32;
                let side = if col <= columns / 2 { 1.0 } else { -1.0 };
                let vent =
                    (row.saturating_sub(vent_row) as f32 / (rows - vent_row).max(1) as f32).powi(2);
                let front = (TAU * u).cos().max(0.0);
                let back = (-((TAU * u).cos())).max(0.0);
                let opening = match self.pattern.closure {
                    ClosureCut::Laced => 0.,
                    ClosureCut::Wrap => -0.24 * (1. - v) - 0.07,
                    _ => -0.10 * v * (1. - v) + 0.125 * v * v,
                };
                let lap = if self.pattern.closure == ClosureCut::Wrap {
                    0.65 - 0.25 * v
                } else {
                    0.
                };
                let theta = TAU * u
                    + front.powi(3) * lap
                    + side * (opening * front.powi(6) - 0.060 * vent * back.powi(8));
                let waist = self.waist_point(theta, hip_surface, bodice.is_some());
                let dir = Vec3::new(theta.sin(), 0.0, theta.cos());
                // The open coat curves away from the front split. A sewn
                // gown needs just enough rise for the instep.
                let rise = if wool { 0.024 } else { 0.10 };
                let hem = self.pattern.skirt_length_m * self.scale * (1.0 - rise * front.powi(3));
                let y = self.waist - v * hem;
                // Pleats: rounded ridges between narrow valleys, uneven in width, that deepen
                // towards the hem as the cloth falls away from the hips.
                let wander = 0.5 * (3.0 * theta + 1.3).sin() + 0.3 * (5.0 * theta - 0.7 * v).sin();
                let gather = if damask {
                    let pleat = 7.0 * theta + wander + 0.23 * (theta * 3.0 + v * 5.0).sin();
                    let flounce = 0.52 * (4.0 * theta + v * 2.0).cos();
                    2.85 * (pleat.sin().abs() - 0.48) + flounce
                } else if wool {
                    // A thick wool fold turns gradually. Keep the centre
                    // front on a broad crest between the pleats.
                    let bias = 1. - front.powi(4);
                    let angle = 9. * theta + 1.45 * bias * wander + 0.6 * v;
                    1.22 * angle.cos() - 0.26 * (2. * angle).cos()
                } else {
                    HEM_PLEAT_DEPTH * ((4.5 * theta + wander + 0.3 * v).sin().abs() - 0.55)
                };
                // A long skirt hangs straight off the seat before opening
                // below the hands. Keep the fabric over the knees while
                // taking the extra width out of the side seams at the hip.
                let fullness = if hip_surface.is_some() && self.pattern.skirt_length_m > 0.45 {
                    let t = ((self.waist - y) / self.scale - 0.10).max(0.);
                    let held = (1. - t / 0.56).max(0.).powi(2);
                    1. - 0.42 * dir.x.powi(2) * held
                } else {
                    1.
                };
                let allowance = self.scale
                    * (self.pattern.ease_m
                        + v * self.pattern.flare_m * fullness
                        + v.powf(1.4) * self.pattern.fold_depth_m * gather);
                // Below the seat the hem hangs from hip width rather than tracing the thighs.
                let mut hip = seat.point(theta, self.pattern.ease_m * self.scale);
                if let Some(fit) = &hip_fit {
                    hip = fit.enclose(hip, seat.center_z);
                }
                hip += dir * (allowance - self.pattern.ease_m * self.scale);
                let blend = ((self.waist - y) / (self.waist - seat_y)).clamp(0.0, 1.0);
                let mut position = waist.lerp(hip, blend * (2.0 - blend));
                position.y = y;
                if self.pattern.closure != ClosureCut::Laced {
                    position += dir * front.powi(12) * 0.006 * self.scale * (PI * v).sin() * side;
                }
                let hip_depth = (self.waist - y) / self.scale;
                if let Some(surface) = hip_surface.filter(|_| hip_depth < 0.30) {
                    let center = Vec3::new(0., y, seat.center_z);
                    let direction = (position - center).normalize_or(dir);
                    if let Some(radius) = surface.radius(center, direction, 0.35 * self.scale) {
                        let gap = if bodice.is_some() {
                            dress_gap(direction.z)
                        } else {
                            0.016
                        };
                        let clearance = (radius + gap * self.scale - position.distance(center))
                            .max(0.)
                            * (hip_depth / 0.055).min(1.);
                        position +=
                            direction * clearance * ((0.30 - hip_depth) / 0.06).clamp(0., 1.);
                    }
                }
                let mut pt = self.body_point(position);
                // Sew the first ring to the same moving skin as the bodice.
                // A fixed spine blend can leave the hips behind as they twist.
                if let Some(skin) = bodice {
                    let amount = ((0.14 - hip_depth) / 0.075).clamp(0., 1.);
                    skin.fit(&mut pt, 0., amount);
                }
                // Whatever the pattern made of it, the cloth is nowhere inside the body
                // it is cut for. Where it lies close on the skin it moves as that skin
                // does, or a thigh that swings comes through cloth hung from the pelvis.
                let centre = Vec3::new(0., pt.p.y, seat.center_z);
                let out = (pt.p - centre).with_y(0.);
                let mut close = 0.0_f32;
                // The first row is the bodice's hem, and stays on it.
                if let Some(skin) = out
                    .try_normalize()
                    .filter(|_| row > 0)
                    .and_then(|out| body.reach(centre, out, 0.6 * self.scale))
                {
                    let gap = out.length() - skin;
                    let short = SKIRT_CLEARANCE * self.scale - gap;
                    if short > 0. {
                        pt.p += out.normalize() * short;
                    }
                    close = 1.
                        - ((gap.max(0.) / self.scale - SKIRT_CLEARANCE) / SKIRT_LOOSE)
                            .clamp(0., 1.);
                }
                let hung = if bodice.is_some() {
                    ((hip_depth - 0.065) / 0.075).clamp(0., 1.)
                } else {
                    ((self.waist - y) / (0.14 * self.scale)).clamp(0.0, 1.0)
                };
                guide.fit(&mut pt, 0.012 * self.scale, hung.max(close));
                let along = if braided { v } else { v * hem / tile };
                curr[col] = panels.vertex(pt, Vec2::new(u * uv_width, along));
                let pin = 0.17 + 0.83 * (1.0 - v).powi(3);
                pins.push(if hip_surface.is_some() {
                    pin.max(((0.30 - hip_depth) / 0.12).clamp(0., 1.))
                } else {
                    pin
                });
            }
            if row > 0 && self.pattern.closure == ClosureCut::Laced && vent_row == rows {
                closed_ring(&mut panels.points[curr[0] as usize..curr[columns + 1] as usize]);
            } else if row > 0 {
                ring.clear();
                ring.extend(curr.iter().map(|&i| panels.points[i as usize]));
                for (col, &id) in curr.iter().enumerate() {
                    let left = ring[col.saturating_sub(3)];
                    let right = ring[(col + 3).min(curr.len() - 1)];
                    let center = ring[col];
                    let pt = &mut panels.points[id as usize];
                    (pt.joints, pt.weights) = transfer_triangle_weights(
                        [0, 1, 2],
                        [0.25, 0.5, 0.25],
                        &[left.joints, center.joints, right.joints],
                        &[left.weights, center.weights, right.weights],
                    );
                }
            }
            if row > 0 {
                for c in (0..=columns).filter(|&c| c != columns / 2) {
                    panels.quad([prev[c], prev[c + 1], curr[c + 1], curr[c]], true);
                }
            }
            if self.pattern.closure == ClosureCut::Laced {
                panels.points[curr[columns + 1] as usize] = panels.points[curr[0] as usize];
                stitches.push((curr[0], curr[columns + 1]));
            }
            std::mem::swap(&mut prev, &mut curr);
        }
        let mesh = panels.finish_sewn(
            format!("{name}_skirt"),
            material.with_param("repeat_v", MaterialParam::Bool(!braided)),
        );
        let mut sim = ClothSimData::from_mesh(&mesh, pins, self.pattern.cloth);
        sim.closed_skirt = self.pattern.closure == ClosureCut::Laced && vent_row == rows;
        // Two UVs at the front seam share one position on the sewn pullover.
        for (a, b) in stitches {
            sim.constraints.push(crate::DistanceConstraint {
                a,
                b,
                rest_len: 0.,
                stiffness: 1.,
            });
        }
        (mesh, sim)
    }
}

/// A patch pocket with a flap on the outside of each thigh of `legs`, a finished leg
/// garment: each laid on it a little off the cloth, in `cloth` a shade darker, and skinned as
/// the cloth under it is.
pub(crate) fn thigh_pockets(
    profile: &BodyProfile<'_>,
    legs: &BakedMesh,
    cloth: MaterialBinding,
) -> Vec<BakedMesh> {
    let scale = profile.height / 1.75;
    let rays = RaySurface::from_mesh(legs);
    let skin = FittingSkin::garment(legs);
    let mut bag = Panels::default();
    for side in [-1.0_f32, 1.0] {
        let [hip, knee] = if side > 0.0 {
            [["thigh_l"], ["calf_l"]]
        } else {
            [["thigh_r"], ["calf_r"]]
        }
        .map(|bone| profile.bone_pos(&bone, Vec3::new(side * 0.09, 0.5, 0.0)));
        // Out to the side and a little forward of it, as a pocket on a work suit is sewn.
        let out = Vec3::new(side, 0.0, 0.3).normalize();
        let across = Vec3::Y.cross(out).normalize();
        let lay = |a: f32, b: f32, lift: f32| {
            let along = THIGH_POCKET_V[0].lerp(THIGH_POCKET_V[1], b);
            let axis = hip.lerp(knee, along);
            let origin = axis + across * (a - 0.5) * THIGH_POCKET_W * scale;
            let depth = rays
                .radius(origin, out, 0.3 * scale)
                .unwrap_or(0.08 * scale);
            let mut pt = Point::rigid(origin + out * depth, 0);
            skin.fit(&mut pt, lift * scale, 1.0);
            pt
        };
        let flip = side < 0.0;
        bag.grid(5, 6, flip, |a, b| lay(a, b, TRIM_M));
        // The flap over its mouth, at the top.
        bag.grid(5, 2, flip, |a, b| lay(a, 0.04 * b - 0.02, 2.2 * TRIM_M));
    }
    let mut shade = cloth;
    for channel in &mut shade.fallback.base_color[..3] {
        *channel *= POCKET_SHADE;
    }
    if let Some(MaterialParam::Color(dye)) = shade.params.get_mut("dye") {
        *dye = dye.map(|c| c * POCKET_SHADE);
    }
    vec![bag.finish("work_suit_thigh_pockets".into(), shade)]
}

/// How far down the thigh a thigh pocket runs, from the hip joint at nought to the knee at
/// one.
const THIGH_POCKET_V: [f32; 2] = [0.30, 0.62];
/// And how wide it is, metres at 1.75 m.
const THIGH_POCKET_W: f32 = 0.13;

/// How far trim laid on a garment stands off it, in metres at the body's scale.
const TRIM_M: f32 = 0.0025;

/// Where a yoke starts up the bodice, from the waist at nought to the neck at one.
const YOKE_V: f32 = 0.80;
/// The part of the armhole a yoke covers on the top of the shoulder, round it from the
/// front edge at nought to the back at one.
const YOKE_CAP: [f32; 2] = [0.22, 0.78];
/// And a shoulder board.
const BOARD: [f32; 2] = [0.40, 0.60];
/// A chest pocket's span across the front from the centre, and up the bodice.
const POCKET_U: [f32; 2] = [0.11, 0.26];
/// See [`POCKET_U`].
const POCKET_V: [f32; 2] = [0.60, 0.71];
/// The least a skirt stands off the seat and the thighs under it, in metres at 1.75 m.
const SKIRT_CLEARANCE: f32 = 0.010;
/// How much further off the skin a skirt hangs free of it, in metres at 1.75 m. Nearer
/// than this it takes more of the skin's weights the closer it lies.
const SKIRT_LOOSE: f32 = 0.030;

/// How much darker a pocket's bag is than the cloth it is sewn on, so it reads.
const POCKET_SHADE: f32 = 0.8;

pub(crate) struct FittingSkin<'a> {
    surface: TriangleSurface<'a>,
    normals: &'a [Vec3],
    joints: &'a [[u16; 4]],
    weights: &'a [[f32; 4]],
}

impl<'a> FittingSkin<'a> {
    pub(crate) fn body(profile: &'a BodyProfile<'_>, coverage: BodyRegionMask) -> Self {
        let quads = profile
            .canonical
            .quads
            .iter()
            .zip(&profile.canonical.face_regions)
            .filter(|(_, r)| coverage.contains(**r))
            .map(|(&q, _)| q);
        Self {
            surface: TriangleSurface::new(profile.deformed, quads, 0.065 * profile.height / 1.75),
            normals: &profile.def_normals,
            joints: &profile.canonical.joint_indices,
            weights: &profile.canonical.joint_weights,
        }
    }
    pub(crate) fn garment(mesh: &'a BakedMesh) -> Self {
        let tris = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&[a, b, c]| [a, b, c, c]);
        Self {
            surface: TriangleSurface::new(&mesh.positions, tris, 0.065),
            normals: &mesh.normals,
            joints: &mesh.joint_indices,
            weights: &mesh.joint_weights,
        }
    }

    /// Moves `pt` `by` further off the skin nearest it, along the skin's normal there.
    pub(crate) fn lift(&self, pt: &mut Point, by: f32) {
        if let Some((tri, _, bary)) = self.surface.nearest(pt.p) {
            let normal = (0..3)
                .map(|i| self.normals[tri[i]] * bary[i])
                .sum::<Vec3>()
                .normalize_or_zero();
            pt.p += normal * by;
        }
    }

    pub(crate) fn fit(&self, pt: &mut Point, clearance: f32, amount: f32) {
        if amount <= 0.0 {
            return;
        }
        if let Some((tri, surface, bary)) = self.surface.nearest(pt.p) {
            let normal = (0..3)
                .map(|i| self.normals[tri[i]] * bary[i])
                .sum::<Vec3>()
                .normalize_or_zero();
            pt.p += normal * ((clearance - (pt.p - surface).dot(normal)).max(0.0) * amount);
            let (joints, weights) = transfer_triangle_weights(tri, bary, self.joints, self.weights);
            (pt.joints, pt.weights) = if amount >= 1.0 {
                (joints, weights)
            } else {
                transfer_triangle_weights(
                    [0, 1, 1],
                    [1.0 - amount, amount, 0.0],
                    &[pt.joints, joints],
                    &[pt.weights, weights],
                )
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ashlar_people::{CharacterSpec, build_synthetic_pack, generate_character};

    #[test]
    fn a_pinched_sleeve_relaxes_without_moving_the_seams_or_rig() {
        const STRIDE: usize = 3 * YOKE_ROWS + 1;
        let mut sleeve = Panels::default();
        sleeve.grid(STRIDE - 1, SLEEVE_ROWS, false, |u, v| {
            let (s, c) = (u * TAU).sin_cos();
            let crease = if c > 0.9 && (v - 0.125).abs() < 0.01 {
                0.03
            } else {
                0.0
            };
            Point::rigid(Vec3::new(v * 0.5, s * 0.06, c * 0.06 + crease), 2)
        });
        let before = sleeve.points.clone();
        ease_underarm(&mut sleeve.points);
        let fold = |points: &[Point]| {
            let p = |i: usize| points[i * STRIDE].p;
            p(3).distance(p(2).midpoint(p(4)))
        };
        assert!(fold(&sleeve.points) < fold(&before) * 0.1);
        for (i, (old, new)) in before.iter().zip(&sleeve.points).enumerate() {
            assert_eq!(old.joints, new.joints);
            assert_eq!(old.weights, new.weights);
            if i / STRIDE == 0 || i / STRIDE >= 7 || i % STRIDE == STRIDE / 2 {
                assert_eq!(new.p, old.p);
            }
        }
        for ring in sleeve.points.as_chunks::<STRIDE>().0 {
            assert!(ring[0].p.distance(ring[STRIDE - 1].p) < 1e-6);
        }
    }

    #[test]
    fn fitted_tunic_repeats_the_weave_and_closes_the_braid_on_whole_diamonds() {
        let pack = build_synthetic_pack();
        let body = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("body");
        let profile = BodyProfile::build(
            &pack.mesh,
            &body.deformed_canonical_positions,
            &body.skeleton,
        );
        let cloth =
            MaterialBinding::new("cloth:linen_tunic", ashlar_people::PbrFallback::default());
        let trim = cloth
            .clone()
            .with_param("trim", MaterialParam::Color([0.6, 0.4, 0.2]));
        let tunic = JacketPattern::tunic().build("woven", &profile, cloth, trim);
        let piece = |name: &str| {
            tunic
                .meshes
                .iter()
                .find(|m| m.name == name)
                .expect("tunic piece")
        };
        let upper = piece("woven_upper");
        assert!(upper.material.repeats_v());
        assert!(upper.uvs.iter().any(|uv| uv.y.abs() > 1.5));
        let hem = piece("woven_skirt");
        assert!(!hem.material.repeats_v());
        assert!(hem.uvs.iter().all(|uv| (0.0..=1.0).contains(&uv.y)));
        let count = 5. * hem.uvs.iter().map(|uv| uv.x).fold(0., f32::max);
        assert!(count > 10. && (count - count.round()).abs() < 0.0001);
        let ties = piece("woven_fasteners");
        assert!(ties.positions.len() >= 8 * 12 * 5, "missing eyelets");
        for mesh in &tunic.meshes {
            assert!(mesh.positions.iter().all(|p| p.is_finite()));
            assert!(mesh.uvs.iter().all(|uv| uv.is_finite()));
            assert!(
                mesh.joint_weights
                    .iter()
                    .all(|w| (w.iter().sum::<f32>() - 1.).abs() < 0.001)
            );
        }
    }

    #[test]
    fn lacing_joins_both_sides_of_the_front_seam_but_a_wrap_stays_open() {
        let pack = build_synthetic_pack();
        let body = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("body");
        let profile = BodyProfile::build(
            &pack.mesh,
            &body.deformed_canonical_positions,
            &body.skeleton,
        );
        let cloth = MaterialBinding::new("cloth:wool", ashlar_people::PbrFallback::default());
        let mut pattern = JacketPattern::traveler_coat();
        pattern.closure = ClosureCut::Laced;
        pattern.vent_fraction = 0.;
        let (closed, _) =
            Cut::new(&profile, pattern).skirt("dress", cloth.clone(), None, None, None);
        pattern.closure = ClosureCut::Wrap;
        let (open, _) = Cut::new(&profile, pattern).skirt("coat", cloth, None, None, None);
        for start in (0..closed.positions.len()).step_by(65) {
            let end = start + 64;
            assert_ne!(closed.uvs[start], closed.uvs[end]);
            assert_eq!(closed.positions[start], closed.positions[end]);
            assert_eq!(closed.normals[start], closed.normals[end]);
            assert_eq!(closed.joint_indices[start], closed.joint_indices[end]);
            assert_eq!(closed.joint_weights[start], closed.joint_weights[end]);
            assert_ne!(open.positions[start], open.positions[end]);
        }
    }

    #[test]
    fn the_wool_gown_keeps_a_level_sewn_hem() {
        let pack = build_synthetic_pack();
        let body = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("body");
        let profile = BodyProfile::build(
            &pack.mesh,
            &body.deformed_canonical_positions,
            &body.skeleton,
        );
        let pattern = JacketPattern {
            closure: ClosureCut::Laced,
            vent_fraction: 0.,
            skirt_length_m: 0.84,
            flare_m: 0.18,
            fold_depth_m: 0.025,
            ..JacketPattern::traveler_coat()
        };
        assert!(pattern.closed_gown());
        let fabric =
            MaterialBinding::new("cloth:bound_wool", ashlar_people::PbrFallback::default())
                .with_param("band_scale", MaterialParam::Float(23.));
        let cut = Cut::new(&profile, pattern);
        let (gown, sim) = cut.skirt("gown", fabric, None, None, None);
        assert!(sim.closed_skirt);
        let hem: Vec<_> = gown
            .positions
            .iter()
            .zip(&gown.uvs)
            .filter_map(|(p, uv)| ((uv.y - 1.).abs() < f32::EPSILON).then_some(*p))
            .collect();
        assert!(hem.len() > 64);
        assert_eq!(hem.first(), hem.last());
        let back = hem[hem.len() / 2];
        let rise = hem[0].y - back.y;
        assert!((0.01..0.032).contains(&(rise / cut.scale)));
        assert!(
            hem.iter()
                .all(|p| p.y >= back.y - 1e-5 && p.y <= hem[0].y + 1e-5)
        );
    }

    #[test]
    fn skirt_follows_the_size_and_rig_of_a_custom_underlayer() {
        let pack = build_synthetic_pack();
        let body = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("body");
        let profile = BodyProfile::build(
            &pack.mesh,
            &body.deformed_canonical_positions,
            &body.skeleton,
        );
        let cloth = MaterialBinding::new("cloth:wool", ashlar_people::PbrFallback::default());
        let cut = Cut::new(&profile, JacketPattern::traveler_coat());
        let mut trousers =
            crate::TrouserPattern::straight().build("legs", &profile, false, cloth.clone());
        let (standard, _) = cut.skirt("coat", cloth.clone(), Some(&trousers), None, None);
        let driver = profile.bone(&["thigh_l"]);
        for pt in &mut trousers.positions {
            pt.x *= 1.40;
        }
        trousers.joint_indices.fill([driver, 0, 0, 0]);
        trousers.joint_weights.fill([1.0, 0.0, 0.0, 0.0]);
        let (wide, sim) = cut.skirt("coat", cloth, Some(&trousers), None, None);
        let width = |mesh: &BakedMesh| mesh.positions.iter().map(|v| v.x).fold(0.0_f32, f32::max);
        assert!(width(&wide) > width(&standard) + 0.02);
        for (i, pt) in wide.positions.iter().enumerate() {
            if pt.y < profile.waist_y() - 0.15 * cut.scale {
                assert_eq!(sim.joint_indices[i][0], driver);
                assert!(sim.joint_weights[i][0] > 0.999);
            }
        }
    }

    #[test]
    fn waist_seam_follows_the_bodice_and_back_vent_starts_partway_down() {
        let pack = build_synthetic_pack();
        let body = generate_character(&pack, &CharacterSpec::default(), BodyRegionMask::NONE)
            .expect("body");
        let profile = BodyProfile::build(
            &pack.mesh,
            &body.deformed_canonical_positions,
            &body.skeleton,
        );
        let fabric = MaterialBinding::new("cloth:wool", ashlar_people::PbrFallback::default());
        let coat = JacketPattern::traveler_coat().build("coat", &profile, fabric.clone(), fabric);
        let skirt = coat
            .meshes
            .iter()
            .find(|m| m.name == "coat_skirt")
            .expect("skirt");
        let upper = coat
            .meshes
            .iter()
            .find(|m| m.name == "coat_upper")
            .expect("bodice");
        let sim = &coat.cloth[0];
        // Different transforms per bone expose differing weights at an otherwise coincident seam.
        let pose = |mesh: &BakedMesh, i: usize| {
            let shift = (0..4)
                .map(|k| f32::from(mesh.joint_indices[i][k]).sin() * mesh.joint_weights[i][k])
                .sum::<f32>();
            mesh.positions[i] + Vec3::Y * shift
        };
        let center_back = skirt.uvs.iter().map(|uv| uv.x).fold(0.0_f32, f32::max) * 0.5;
        let mut back_rows = Vec::new();
        for (i, uv) in skirt.uvs.iter().enumerate() {
            if uv.y == 0.0 {
                assert!(sim.pin_weights[i] >= 0.999);
                assert!(
                    (0..upper.positions.len())
                        .any(|j| upper.positions[j].distance(skirt.positions[i]) < 1e-5
                            && pose(upper, j).distance(pose(skirt, i)) < 1e-5),
                    "open waist at {i}"
                );
            }
            if (uv.x - center_back).abs() < 1e-5 {
                back_rows.push(uv.y);
            }
        }
        // A sewn row has one particle on the center line. Below the vent it has two.
        let rows: Vec<_> = back_rows
            .chunk_by(|a, b| (a - b).abs() < 1e-6)
            .map(<[f32]>::len)
            .collect();
        let split = rows.iter().position(|&n| n == 2).expect("vent");
        assert!(split > 1 && split < rows.len() - 1);
        assert!(rows[..split].iter().all(|&n| n == 1));
        assert!(rows[split..].iter().all(|&n| n == 2));
    }
}
