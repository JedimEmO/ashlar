//! The crew's hand tools, laid on the deck where they are taken up.
//!
//! A tool lies in front of the spot its work is done at, where the hands of whoever takes
//! it up come down, as the hamlet's do ([`crate::streets::laid`]): picking it up is
//! `put-down` played backwards, so the hands come down to the same place both times. A
//! tool for one hand lies under the right hand; one for two lies along the line from the
//! near hand to the far one, its head past the far one, the far one being the hand the
//! take of its work works furthest from the chest with. Each is the kit's
//! `scifi:hand-tool`, laid flat, drawn loose so the game can put it in a hand.

use anyhow::{Context, Result};
use ashlar::Pose;
use ashlar::glam::{DQuat, DVec2, DVec3};
use ashlar_people_life::Place;
use ashlar_things::{ApplyOptions, Exposure, Placement, ThingRequest, Value, apply_with, by_hand};

use super::Section;
use super::village::{TOOLS, grip_of, work_take};
use crate::streets::{PUT_DOWN_GRIPS, works_right_in};

/// The kit family the tools are.
pub const FAMILY: &str = "scifi:hand-tool";

/// What the kit is asked for to draw the tool `tool`, flat: seeded by the tool, so two of
/// one kind are one file.
#[must_use]
pub fn request(tool: &str) -> ThingRequest {
    ThingRequest::seeded(ashlar_things::fnv1a(&format!("station/{tool}")))
        .with_param("tool", Value::Choice(tool.into()))
        .with_state("rest", "flat")
}

/// Where each tool lies, from the spots of `places` the village gives them, and its yaw.
///
/// # Errors
///
/// A tool whose place or spot is not there, or a kit without the family.
pub fn placements(places: &[Place], sections: &[Section]) -> Result<Vec<Placement>> {
    let kit = super::crew::kit();
    let family = kit
        .get(FAMILY)
        .with_context(|| format!("the station's kit has no {FAMILY}"))?;
    let mut out = Vec::new();
    for laid in &TOOLS {
        let place = places
            .iter()
            .find(|place| place.name == laid.place)
            .with_context(|| format!("no place {}", laid.place))?;
        let tool = place
            .tools
            .iter()
            .find(|tool| tool.thing == laid.id)
            .with_context(|| format!("{} names no tool {}", laid.place, laid.id))?;
        let spot = &place.spots[usize::from(tool.spot.context("a tool lies at a spot")?)];
        let facing = DVec2::new(f64::from(spot.facing[0]), f64::from(spot.facing[1]));
        let turn = DQuat::from_rotation_y(facing.x.atan2(facing.y));
        let stand = DVec3::new(f64::from(spot.at[0]), 0.0, f64::from(spot.at[1]));
        let [right, left] = PUT_DOWN_GRIPS.map(|grip| stand + turn * DVec3::from_array(grip));
        let (grip, both_hands) = grip_of(laid.tool);
        let (near, far) = if both_hands && !works_right_in(work_take(laid.doing)) {
            (right, left)
        } else if both_hands {
            (left, right)
        } else {
            (right, right + (right - left))
        };
        // Its `+x` runs from the head to the end it is held at.
        let along = (near - far).with_y(0.0).normalize_or(turn * DVec3::X);
        let yaw = (-along.z).atan2(along.x);
        let request = request(laid.tool);
        let [_, _, deep] = family.footprint(&request);
        let held = DVec3::new(f64::from(grip[0]), 0.0, f64::from(grip[2]) - 0.5 * deep);
        let middle = near - DQuat::from_rotation_y(yaw) * held;
        let at = DVec2::new(middle.x, middle.z);
        let room = sections
            .iter()
            .flat_map(|section| &section.rooms)
            .find(|room| inside(&room.ring, at))
            .map(|room| room.id.clone())
            .with_context(|| format!("{} lies in no room", laid.id))?;
        out.push(by_hand(
            laid.id,
            FAMILY,
            request,
            Pose::at([middle.x, 0.0, middle.z]).rotated(DQuat::from_rotation_y(yaw)),
            Some(&room),
        ));
    }
    Ok(out)
}

/// Lays `tools` in the sections whose rooms they lie in: each is put among the section's
/// placements and drawn loose with its things.
///
/// # Errors
///
/// A tool in no section, or one the kit will not draw.
pub fn lay(sections: &mut [Section], tools: &[Placement]) -> Result<()> {
    let kit = super::crew::kit();
    let indoors = Exposure::indoors(super::INDOOR_SKY);
    let exposure = |_: &Placement| indoors.clone();
    let twins = |_: &Placement, _: &ashlar::ThingMeta| Vec::new();
    for section in sections.iter_mut() {
        let mine: Vec<Placement> = tools
            .iter()
            .filter(|tool| {
                section.rooms.iter().any(|room| {
                    Some(&room.id) == tool.room.as_ref() && {
                        let at = tool.pose.translation;
                        inside(&room.ring, DVec2::new(at[0], at[2]))
                    }
                })
            })
            .cloned()
            .collect();
        if mine.is_empty() {
            continue;
        }
        let applied = apply_with(
            section.building.clone(),
            &mine,
            &kit,
            &section.rooms,
            &ApplyOptions {
                dir: super::THINGS_DIR,
                exposure: &exposure,
                twins: &twins,
            },
            &super::disposition,
        )
        .with_context(|| format!("laying the tools of {}", section.id))?;
        section.building = applied.building;
        section.things.extend(applied.files);
        section.placements.extend(mine);
    }
    Ok(())
}

/// Whether `p` is inside the ring, by the even-odd rule.
fn inside(ring: &[[f64; 2]], p: DVec2) -> bool {
    let mut odd = false;
    for (k, a) in ring.iter().enumerate() {
        let b = ring[(k + 1) % ring.len()];
        if (a[1] > p.y) != (b[1] > p.y) && p.x < a[0] + (p.y - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        {
            odd = !odd;
        }
    }
    odd
}
