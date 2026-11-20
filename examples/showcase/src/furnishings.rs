//! Procedural interior furniture [`Part`] constructors for walkable rooms:
//! stone hearth fireplace, refectory table & benches, oak bookshelf, timber
//! bedframe with linen mattress, and iron-strapped storage chest.
//!
//! Every element is tagged [`.interior()`](ashlar::Element::interior), assigned
//! to its enclosing [`ZoneId::Room`], and dimensionally offset so no two
//! materials ever share a coplanar face.

use ashlar::glam::DQuat;
use ashlar::{Collision, Element, Geometry, Part, Pose, UvMode, ValidationError, ZoneId};

/// Dressed-stone hearth & chimney breast with oak mantel, soot firebox and
/// glowing ember bed (`1.96 m` wide × `2.80 m` tall × `1.00 m` total depth).
///
/// # Errors
///
/// Propagates [`ValidationError`] if part validation fails.
pub fn hearth_fireplace(id: &str, room: &str) -> Result<Part, ValidationError> {
    let zone = ZoneId::Room(room.into());

    let breast = Geometry::chamfered_cuboid([1.70, 2.80, 0.56], 0.018)
        .placed(Pose::at([-0.85, 0.0, 0.0]))
        .subtract(Geometry::cuboid([1.00, 0.86, 0.50]).placed(Pose::at([-0.50, 0.12, -0.06])));
    let apron =
        Geometry::chamfered_cuboid([1.92, 0.12, 0.96], 0.014).placed(Pose::at([-0.96, 0.0, -0.40]));

    let mantel = Geometry::chamfered_cuboid([1.98, 0.14, 0.68], 0.016)
        .placed(Pose::at([-0.99, 1.04, -0.14]));

    let soot_back = Geometry::cuboid([0.94, 0.80, 0.04]).placed(Pose::at([-0.47, 0.14, 0.38]));

    let embers =
        Geometry::chamfered_cuboid([0.68, 0.07, 0.24], 0.02).placed(Pose::at([-0.34, 0.125, 0.10]));

    let log_a = Geometry::cylinder(0.065, 0.62, 10).placed(
        Pose::at([-0.30, 0.21, 0.20])
            .rotated(DQuat::from_rotation_z(-std::f64::consts::FRAC_PI_2))
            .rotated(DQuat::from_rotation_y(0.18)),
    );
    let log_b = Geometry::cylinder(0.058, 0.56, 10).placed(
        Pose::at([0.26, 0.24, 0.24])
            .rotated(DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2))
            .rotated(DQuat::from_rotation_y(-0.26)),
    );

    Part::builder(id)
        .element(
            Element::new("masonry", breast.union(apron), "stone_plinth")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .zone(zone.clone())
                .interior()
                .standalone(),
        )
        .element(
            Element::new(
                "mantel_and_logs",
                mantel.union(log_a).union(log_b),
                "timber_frame",
            )
            .uv(UvMode::Box)
            .zone(zone.clone())
            .interior()
            .standalone(),
        )
        .element(
            Element::new(
                "firebox_liner",
                soot_back.union(crate::household::coal_lumps(
                    [0.0, 0.195, 0.22],
                    [0.64, 0.20],
                )),
                "metal",
            )
            .uv(UvMode::Box)
            .zone(zone.clone())
            .interior()
            .standalone(),
        )
        .element(
            Element::new("ember_bed", embers, "coals")
                .uv(UvMode::Box)
                .zone(zone)
                .interior()
                .standalone(),
        )
        .build()
}

/// Rustic oak trestle refectory table flanked by two pegged benches
/// (`1.90 m × 0.77 m × 1.56 m`).
///
/// # Errors
///
/// Propagates [`ValidationError`] if part validation fails.
pub fn refectory_table_set(id: &str, room: &str) -> Result<Part, ValidationError> {
    let zone = ZoneId::Room(room.into());

    let top = Geometry::chamfered_cuboid([1.90, 0.065, 0.88], 0.010)
        .placed(Pose::at([-0.95, 0.705, -0.44]));
    let leg_l = Geometry::chamfered_cuboid([0.11, 0.705, 0.68], 0.008)
        .placed(Pose::at([-0.74, 0.0, -0.34]));
    let leg_r =
        Geometry::chamfered_cuboid([0.11, 0.705, 0.68], 0.008).placed(Pose::at([0.63, 0.0, -0.34]));
    let stretcher = Geometry::chamfered_cuboid([1.54, 0.08, 0.10], 0.008)
        .placed(Pose::at([-0.77, 0.18, -0.05]));

    let mut woodwork = top.union(leg_l).union(leg_r).union(stretcher);

    for bz in [-0.66_f64, 0.66_f64] {
        let seat = Geometry::chamfered_cuboid([1.68, 0.048, 0.28], 0.008).placed(Pose::at([
            -0.84,
            0.412,
            bz - 0.14,
        ]));
        let bleg_l = Geometry::chamfered_cuboid([0.08, 0.412, 0.24], 0.006).placed(Pose::at([
            -0.68,
            0.0,
            bz - 0.12,
        ]));
        let bleg_r = Geometry::chamfered_cuboid([0.08, 0.412, 0.24], 0.006).placed(Pose::at([
            0.60,
            0.0,
            bz - 0.12,
        ]));
        woodwork = woodwork.union(seat).union(bleg_l).union(bleg_r);
    }

    let strap_l = Geometry::cuboid([0.035, 0.079, 0.894]).placed(Pose::at([-0.958, 0.698, -0.447]));
    let strap_r = Geometry::cuboid([0.035, 0.079, 0.894]).placed(Pose::at([0.923, 0.698, -0.447]));

    Part::builder(id)
        .element(
            Element::new("woodwork", woodwork, "timber_frame")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .zone(zone.clone())
                .interior()
                .standalone(),
        )
        .element(
            Element::new("iron_cleats", strap_l.union(strap_r), "metal")
                .uv(UvMode::Box)
                .zone(zone)
                .interior()
                .standalone(),
        )
        .build()
}

/// Tall oak bookcase (`1.36 m × 2.04 m × 0.36 m`) stocked with bound volumes.
///
/// # Errors
///
/// Propagates [`ValidationError`] if part validation fails.
pub fn bookshelf(id: &str, room: &str) -> Result<Part, ValidationError> {
    let zone = ZoneId::Room(room.into());

    let stile_l =
        Geometry::chamfered_cuboid([0.06, 2.00, 0.34], 0.006).placed(Pose::at([-0.68, 0.0, 0.0]));
    let stile_r =
        Geometry::chamfered_cuboid([0.06, 2.00, 0.34], 0.006).placed(Pose::at([0.62, 0.0, 0.0]));
    let crown = Geometry::chamfered_cuboid([1.42, 0.06, 0.38], 0.008)
        .placed(Pose::at([-0.71, 1.98, -0.02]));
    let back = Geometry::cuboid([1.32, 1.98, 0.03]).placed(Pose::at([-0.66, 0.01, 0.31]));

    let mut carcass = stile_l.union(stile_r).union(crown).union(back);
    let shelf_ys = [0.10_f64, 0.56, 1.02, 1.48];
    for sy in shelf_ys {
        let shelf = Geometry::chamfered_cuboid([1.26, 0.036, 0.31], 0.004)
            .placed(Pose::at([-0.63, sy, 0.01]));
        carcass = carcass.union(shelf);
    }

    let mut red_books: Option<Geometry> = None;
    let mut blue_books: Option<Geometry> = None;
    for (s_idx, &sy) in (0_u32..).zip(&shelf_ys) {
        let base_y = sy + 0.039;
        for b in 0..5_u32 {
            let bx = -0.56 + f64::from(b) * 0.22;
            let bh = 0.24 + 0.035 * f64::from((b + s_idx) % 3);
            let bw = 0.14;
            let is_red = (b + s_idx).is_multiple_of(2);
            let bz = if is_red { 0.058 } else { 0.072 };
            let vol = Geometry::chamfered_cuboid([bw, bh, 0.21], 0.004)
                .placed(Pose::at([bx, base_y, bz]));
            if is_red {
                red_books = Some(match red_books {
                    Some(acc) => acc.union(vol),
                    None => vol,
                });
            } else {
                blue_books = Some(match blue_books {
                    Some(acc) => acc.union(vol),
                    None => vol,
                });
            }
        }
    }

    let mut builder = Part::builder(id).element(
        Element::new("carcass", carcass, "timber_frame")
            .uv(UvMode::Box)
            .collision(Collision::Bounds)
            .zone(zone.clone())
            .interior()
            .standalone(),
    );
    if let Some(rb) = red_books {
        builder = builder.element(
            Element::new("books_red", rb, "book_red")
                .uv(UvMode::Box)
                .zone(zone.clone())
                .interior()
                .standalone(),
        );
    }
    if let Some(bb) = blue_books {
        builder = builder.element(
            Element::new("books_blue", bb, "book_blue")
                .uv(UvMode::Box)
                .zone(zone)
                .interior()
                .standalone(),
        );
    }
    builder.build()
}

/// Rustic four-post oak bedstead with headboard, linen mattress and bolster
/// (`1.52 m × 1.06 m × 2.06 m`).
///
/// # Errors
///
/// Propagates [`ValidationError`] if part validation fails.
pub fn wooden_bed(id: &str, room: &str) -> Result<Part, ValidationError> {
    let zone = ZoneId::Room(room.into());

    let head_left_post =
        Geometry::chamfered_cuboid([0.09, 1.06, 0.09], 0.010).placed(Pose::at([-0.76, 0.0, 0.0]));
    let head_right_post =
        Geometry::chamfered_cuboid([0.09, 1.06, 0.09], 0.010).placed(Pose::at([0.67, 0.0, 0.0]));
    let foot_left_post =
        Geometry::chamfered_cuboid([0.09, 0.66, 0.09], 0.010).placed(Pose::at([-0.76, 0.0, 1.97]));
    let foot_right_post =
        Geometry::chamfered_cuboid([0.09, 0.66, 0.09], 0.010).placed(Pose::at([0.67, 0.0, 1.97]));
    let headboard =
        Geometry::chamfered_cuboid([1.40, 0.68, 0.05], 0.008).placed(Pose::at([-0.70, 0.28, 0.02]));
    let footboard =
        Geometry::chamfered_cuboid([1.40, 0.34, 0.05], 0.008).placed(Pose::at([-0.70, 0.24, 1.99]));
    let rail_l =
        Geometry::chamfered_cuboid([0.05, 0.16, 1.94], 0.006).placed(Pose::at([-0.74, 0.24, 0.06]));
    let rail_r =
        Geometry::chamfered_cuboid([0.05, 0.16, 1.94], 0.006).placed(Pose::at([0.69, 0.24, 0.06]));

    let frame = head_left_post
        .union(head_right_post)
        .union(foot_left_post)
        .union(foot_right_post)
        .union(headboard)
        .union(footboard)
        .union(rail_l)
        .union(rail_r);

    let mattress =
        Geometry::chamfered_cuboid([1.34, 0.22, 1.84], 0.032).placed(Pose::at([-0.67, 0.35, 0.10]));
    let pillow =
        Geometry::chamfered_cuboid([1.14, 0.11, 0.30], 0.035).placed(Pose::at([-0.57, 0.55, 0.14]));

    Part::builder(id)
        .element(
            Element::new("bedframe", frame, "timber_frame")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .zone(zone.clone())
                .interior()
                .standalone(),
        )
        .element(
            Element::new("bedding", mattress.union(pillow), "linen")
                .uv(UvMode::Box)
                .zone(zone)
                .interior()
                .standalone(),
        )
        .build()
}

/// Iron-banded oak storage chest (`0.96 m × 0.50 m × 0.52 m`).
///
/// # Errors
///
/// Propagates [`ValidationError`] if part validation fails.
pub fn storage_chest(id: &str, room: &str) -> Result<Part, ValidationError> {
    let zone = ZoneId::Room(room.into());

    let trunk =
        Geometry::chamfered_cuboid([0.96, 0.48, 0.52], 0.012).placed(Pose::at([-0.48, 0.0, -0.26]));
    let band_l = Geometry::cuboid([0.05, 0.474, 0.536]).placed(Pose::at([-0.32, 0.014, -0.268]));
    let band_r = Geometry::cuboid([0.05, 0.474, 0.536]).placed(Pose::at([0.27, 0.014, -0.268]));
    let clasp = Geometry::cuboid([0.09, 0.12, 0.02]).placed(Pose::at([-0.045, 0.30, -0.274]));

    Part::builder(id)
        .element(
            Element::new("chest_body", trunk, "timber_frame")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .zone(zone.clone())
                .interior()
                .standalone(),
        )
        .element(
            Element::new("iron_bands", band_l.union(band_r).union(clasp), "metal")
                .uv(UvMode::Box)
                .zone(zone)
                .interior()
                .standalone(),
        )
        .build()
}

/// The bookcase's carcass alone: stiles, crown, back and four shelves (`1.42 m × 2.04 m ×
/// 0.38 m`), its front toward `-Z`, with no books. The household stands its books on it by
/// rule.
///
/// # Errors
///
/// Propagates [`ValidationError`] if part validation fails.
pub fn bookshelf_carcass(id: &str, room: &str) -> Result<Part, ValidationError> {
    let mut part = bookshelf(id, room)?;
    part.elements.retain(|element| element.id == "carcass");
    Ok(part)
}
