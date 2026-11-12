//! The Hero Asset & Multi-Lobe Surface Gallery (`hero-gallery`).
//!
//! Exercises Ashlar's upgraded Geometry Core (Track 1), Material Graph
//! Powerhouse (Track 2), and Multi-Lobe Surface Shading Core (Track 3) side by
//! side in one sunlit courtyard sanctuary:
//!
//! 1. **Gothic Groin-Vaulted Pavilion & Stained-Glass Sanctum**:
//!    `Shape::Intersection` pointed cross groin vault, `Profile2D::fluted_circle`
//!    piers with `CapBevel`, `Profile2D::arch(..., ArchStyle::Pointed)` lancet
//!    tracery, `showcase:stained-glass` Beer-Lambert pot-metal glass,
//!    `showcase:roof-scales` fish-scale spire, and `showcase:woven-banner-*`
//!    Charlie-sheen tapestries.
//! 2. **Lofted Clinker Boat Hull on Trestles**:
//!    7-station `Geometry::loft` (`LoftStation::at_z`) hollowed into an open
//!    strake hull with `Spine3D::cubic_bezier` stem/sternposts in clearcoat
//!    `showcase:hull-oak`.
//! 3. **Turned Craquelure-Glazed Ceramic Amphorae**:
//!    `Geometry::revolve` classical vessels (`UvMode::Intrinsic`) with swept
//!    `Spine3D::cubic_bezier` handles in `showcase:glaze-cobalt`,
//!    `showcase:glaze-celadon`, and `showcase:glaze-ochre` clearcoat glazes.
//! 4. **Carved Varnished-Oak Banquet Table & Barley-Sugar Balusters**:
//!    `Profile2D::rounded_rect` + `CapBevel::fillet` slab top on `Deformer::Twist`
//!    fluted legs (`showcase:varnished-oak`) with turned bronze chalices.
//! 5. **Master Armourer's Forged Weapon & Hammered Shield Rack**:
//!    `Deformer::Taper` & `Twist` anisotropic `showcase:brushed-steel` blades,
//!    `Spine3D::arc_3pt` gilded crossguards, and revolved `showcase:forged-iron`
//!    hammered shields.
//! 6. **Perimeter Catenary Forged-Iron Chains**:
//!    `Geometry::chain_along` along `Spine3D::catenary` between carved stone
//!    bollards.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use ashlar::glam::DQuat;
use ashlar::{
    ArchStyle, Axis, Building, CapBevel, Collision, Element, Geometry, Instance, LoftStation, Part,
    Pose, Profile2D, Spine3D, UvMode, ValidationError,
};

/// Top elevation of the upper courtyard flagstone terrace (`0.38 m`).
const TERRACE_Y: f64 = 0.38;

/// Build the complete `hero-gallery` showcase scene.
///
/// # Errors
///
/// Propagates any [`ValidationError`] if a part or assembly fails validation.
pub fn building() -> Result<Building, ValidationError> {
    let terrace = courtyard_terrace()?;
    let pavilion = gothic_pavilion()?;
    let boat = clinker_boat_hull()?;
    let amphorae = glazed_amphora_pedestal()?;
    let banquet = carved_banquet_set()?;
    let armoury = forged_weapon_rack()?;
    let chains = catenary_bollard_row()?;

    let b = Building::builder("showcase:hero-gallery")
        .part(terrace)
        .part(pavilion)
        .part(boat)
        .part(amphorae)
        .part(banquet)
        .part(armoury)
        .part(chains)
        .material("stone", "showcase:gothic-ashlar")
        .material("paving", "showcase:gallery-paving")
        .material("varnished_oak", "showcase:varnished-oak")
        .material("hull_oak", "showcase:hull-oak")
        .material("glaze_cobalt", "showcase:glaze-cobalt")
        .material("glaze_celadon", "showcase:glaze-celadon")
        .material("glaze_ochre", "showcase:glaze-ochre")
        .material("brushed_steel", "showcase:brushed-steel")
        .material("gilded_bronze", "showcase:gilded-bronze")
        .material("forged_iron", "showcase:forged-iron")
        .material("roof_scales", "showcase:roof-scales")
        .material("banner_crimson", "showcase:woven-banner-crimson")
        .material("banner_azure", "showcase:woven-banner-azure")
        .material("stained_glass", "showcase:stained-glass")
        .instance(Instance::new("terrace", "hero:terrace").placed(Pose::at([0.0, 0.0, 0.0])))
        .instance(
            Instance::new("pavilion", "hero:gothic-pavilion")
                .placed(Pose::at([0.0, TERRACE_Y, -2.35])),
        )
        .instance(
            Instance::new("boat-hull", "hero:boat-hull")
                .placed(Pose::at([-3.85, TERRACE_Y, 1.55]).rotated(DQuat::from_rotation_y(0.32))),
        )
        .instance(
            Instance::new("amphora-pedestal", "hero:amphora-pedestal")
                .placed(Pose::at([-1.25, TERRACE_Y, 2.55])),
        )
        .instance(
            Instance::new("banquet-table", "hero:banquet-set")
                .placed(Pose::at([1.45, TERRACE_Y, 2.55]).rotated(DQuat::from_rotation_y(-0.18))),
        )
        .instance(
            Instance::new("weapon-rack", "hero:weapon-rack")
                .placed(Pose::at([3.95, TERRACE_Y, 1.45]).rotated(DQuat::from_rotation_y(-0.42))),
        )
        .instance(
            Instance::new("front-chains-west", "hero:catenary-row")
                .placed(Pose::at([-5.20, TERRACE_Y, 4.65])),
        )
        .instance(
            Instance::new("front-chains-east", "hero:catenary-row")
                .placed(Pose::at([0.60, TERRACE_Y, 4.65])),
        );

    b.build()
}

/// Stepped courtyard plinth with filleted corners and bevelled coping.
fn courtyard_terrace() -> Result<Part, ValidationError> {
    let lower_step =
        Geometry::extrude_profile(Profile2D::rounded_rect([14.2, 11.8], 0.55, 6), 0.20)
            .with_cap_bevel(CapBevel::chamfer(0.035).top_only());

    let upper_deck =
        Geometry::extrude_profile(Profile2D::rounded_rect([13.4, 11.0], 0.45, 6), 0.18)
            .with_cap_bevel(CapBevel::chamfer(0.028).top_only())
            .placed(Pose::at([0.0, 0.20, 0.0]));

    let mut kerbs = Vec::new();
    for (x, z) in [(-6.3, -5.1), (6.3, -5.1), (-6.3, 5.1), (6.3, 5.1)] {
        kerbs.push(
            Geometry::beveled_cylinder(0.28, 0.22, 16, CapBevel::chamfer(0.03))
                .placed(Pose::at([x, 0.38, z])),
        );
    }

    Part::builder("hero:terrace")
        .element(
            Element::new(
                "lower-plinth",
                lower_step.union(Geometry::union_all(kerbs)),
                "stone",
            )
            .uv(UvMode::Box)
            .collision(Collision::Bounds),
        )
        .element(
            Element::new("flagstone-deck", upper_deck, "paving")
                .uv(UvMode::Box)
                .collision(Collision::Bounds),
        )
        .build()
}

/// Gothic cross groin-vaulted stone pavilion with lancet & rose stained glass,
/// overlapping scale turret roof, hanging sanctuary chain, and woven banners.
#[allow(
    clippy::too_many_lines,
    reason = "complete vaulted gothic pavilion with tracery, stained glass, scale spire, and banners"
)]
fn gothic_pavilion() -> Result<Part, ValidationError> {
    let span = 4.60;
    let half = span * 0.5;
    let pier_h = 3.10;

    // Four fluted Gothic corner piers with moulded plinths and capitals.
    let mut piers = Vec::new();
    for sx in [-1.0_f64, 1.0] {
        for sz in [-1.0_f64, 1.0] {
            let px = sx * (half - 0.34);
            let pz = sz * (half - 0.34);
            let plinth = Geometry::chamfered_cuboid([0.74, 0.34, 0.74], 0.04).placed(Pose::at([
                px - 0.37,
                0.0,
                pz - 0.37,
            ]));
            let shaft = Geometry::extrude_profile(
                Profile2D::fluted_circle(0.27, 0.032, 12, 3),
                pier_h - 0.58,
            )
            .with_cap_bevel(CapBevel::fillet(0.025, 3))
            .placed(Pose::at([px, 0.34, pz]));
            let capital = Geometry::chamfered_cuboid([0.70, 0.24, 0.70], 0.045).placed(Pose::at([
                px - 0.35,
                pier_h - 0.24,
                pz - 0.35,
            ]));
            piers.push(plinth.union(shaft).union(capital));
        }
    }

    // Gothic Cross Groin Vault (`Shape::Intersection` of perpendicular pointed barrels
    // minus an intersecting/unioned pointed inner vault).
    // Note: `extrude_profile` extrudes in X/Z along `+Y`, so rotating `+Y` onto `+Z` or `+X`
    // places the arch silhouette vertically!
    let outer_arch = Profile2D::arch(span, 0.32, 1.78, ArchStyle::Pointed, 16);
    let barrel_z = Geometry::extrude_profile(outer_arch.clone(), span)
        .placed(Pose::at([0.0, pier_h, -half]).rotated(DQuat::from_rotation_x(FRAC_PI_2)));
    // Wait: `DQuat::from_rotation_x(FRAC_PI_2)` maps local `+Y` (extrusion) -> `+Z`,
    // and local `+Z` (arch height `y_2d`) -> `-Y`! Let's orient so arch height `y_2d` (local `+Z` in `extrude_profile`)
    // maps to world `+Y`: `DQuat::from_rotation_x(-FRAC_PI_2)` maps local `(x, y_extrude, z_arch)` -> `(x, z_arch, -y_extrude)`!
    let outer_barrel_ns = Geometry::extrude_profile(outer_arch.clone(), span)
        .placed(Pose::at([0.0, pier_h, half]).rotated(DQuat::from_rotation_x(-FRAC_PI_2)));
    let outer_barrel_ew = Geometry::extrude_profile(outer_arch, span).placed(
        Pose::at([-half, pier_h, 0.0])
            .rotated(DQuat::from_rotation_y(-FRAC_PI_2) * DQuat::from_rotation_x(-FRAC_PI_2)),
    );
    let _ = barrel_z;
    let groin_outer = outer_barrel_ns.intersect(outer_barrel_ew);

    let inner_arch = Profile2D::arch(span - 0.76, 0.38, 1.48, ArchStyle::Pointed, 16);
    let inner_barrel_ns = Geometry::extrude_profile(inner_arch.clone(), span + 0.40).placed(
        Pose::at([0.0, pier_h - 0.04, half + 0.20]).rotated(DQuat::from_rotation_x(-FRAC_PI_2)),
    );
    let inner_barrel_ew = Geometry::extrude_profile(inner_arch, span + 0.40).placed(
        Pose::at([-half - 0.20, pier_h - 0.04, 0.0])
            .rotated(DQuat::from_rotation_y(-FRAC_PI_2) * DQuat::from_rotation_x(-FRAC_PI_2)),
    );
    let groin_vault = groin_outer.subtract(inner_barrel_ns.union(inner_barrel_ew));

    // Upper cornice ring above the groin vault at `Y = pier_h + 1.92`.
    let cornice_y = pier_h + 1.92;
    let cornice = Geometry::extrude_profile(
        Profile2D::rounded_rect([span + 0.28, span + 0.28], 0.14, 4)
            .with_hole(Profile2D::centered_rect([span - 0.64, span - 0.64])),
        0.24,
    )
    .with_cap_bevel(CapBevel::chamfer(0.035))
    .placed(Pose::at([0.0, cornice_y, 0.0]));

    // Back sanctuary wall (`Z = -half + 0.28`) pierced with a pointed Gothic lancet
    // window + circular rose oculus above.
    let wall_z = -half + 0.26;
    let wall_thick = 0.38;
    let lancet_cut = Geometry::extrude_profile(
        Profile2D::arch(1.96, 1.72, 1.18, ArchStyle::Pointed, 16),
        wall_thick + 0.30,
    )
    .placed(
        Pose::at([0.0, 0.42, wall_z + wall_thick * 0.5 + 0.15])
            .rotated(DQuat::from_rotation_x(-FRAC_PI_2)),
    );

    let rose_y = 3.88;
    let rose_cut = Geometry::cylinder(0.56, wall_thick + 0.30, 24).placed(
        Pose::at([0.0, rose_y, wall_z - wall_thick * 0.5 - 0.15])
            .rotated(DQuat::from_rotation_x(FRAC_PI_2)),
    );

    let rear_wall_raw =
        Geometry::chamfered_cuboid([span - 0.56, cornice_y - 0.02, wall_thick], 0.025).placed(
            Pose::at([-(span - 0.56) * 0.5, 0.0, wall_z - wall_thick * 0.5]),
        );
    let rear_wall = rear_wall_raw.subtract(lancet_cut).subtract(rose_cut);

    // Stone tracery mullions inside the lancet and rose openings.
    let center_mullion = Geometry::chamfered_cuboid([0.11, 2.76, 0.16], 0.018).placed(Pose::at([
        -0.055,
        0.42,
        wall_z - 0.08,
    ]));
    let side_mullion_l = Geometry::chamfered_cuboid([0.085, 2.24, 0.14], 0.015).placed(Pose::at([
        -0.54,
        0.42,
        wall_z - 0.07,
    ]));
    let side_mullion_r = Geometry::chamfered_cuboid([0.085, 2.24, 0.14], 0.015).placed(Pose::at([
        0.455,
        0.42,
        wall_z - 0.07,
    ]));
    let transom_bar = Geometry::chamfered_cuboid([1.92, 0.09, 0.14], 0.015).placed(Pose::at([
        -0.96,
        1.98,
        wall_z - 0.07,
    ]));

    let mut rose_spokes = Vec::new();
    for i in 0..6 {
        let ang = PI * f64::from(i) / 6.0;
        rose_spokes.push(
            Geometry::chamfered_cuboid([0.065, 1.08, 0.12], 0.012).placed(
                Pose::at([0.0, rose_y, wall_z])
                    .rotated(DQuat::from_rotation_z(ang))
                    .compose(Pose::at([-0.0325, -0.54, -0.06])),
            ),
        );
    }
    let tracery = center_mullion
        .union(side_mullion_l)
        .union(side_mullion_r)
        .union(transom_bar)
        .union(Geometry::union_all(rose_spokes));

    // Stained-glass jewel panes inset inside the lancet and rose openings.
    let lancet_glass = Geometry::extrude_profile(
        Profile2D::arch(1.90, 1.69, 1.14, ArchStyle::Pointed, 16),
        0.032,
    )
    .placed(Pose::at([0.0, 0.44, wall_z + 0.016]).rotated(DQuat::from_rotation_x(-FRAC_PI_2)));
    let rose_glass = Geometry::cylinder(0.53, 0.032, 24)
        .placed(Pose::at([0.0, rose_y, wall_z - 0.016]).rotated(DQuat::from_rotation_x(FRAC_PI_2)));

    // Steep square Gothic pavilion spire (`spire_h > eave_half` so `UvMode::Box`
    // projects every slope onto its vertical wall plane with downward-overlapping
    // fish-scales and zero radial apex pinching) + 4 gilded-bronze hip ridges.
    let spire_base_y = cornice_y + 0.22;
    let eave_h = 2.48;
    let spire_h = 2.96;
    let spire_outer = Geometry::hull([
        [-eave_h, 0.0, -eave_h],
        [eave_h, 0.0, -eave_h],
        [eave_h, 0.0, eave_h],
        [-eave_h, 0.0, eave_h],
        [0.0, spire_h, 0.0],
    ]);
    let spire_inner_cut = Geometry::hull([
        [-(eave_h - 0.36), -0.05, -(eave_h - 0.36)],
        [eave_h - 0.36, -0.05, -(eave_h - 0.36)],
        [eave_h - 0.36, -0.05, eave_h - 0.36],
        [-(eave_h - 0.36), -0.05, eave_h - 0.36],
        [0.0, spire_h - 0.42, 0.0],
    ]);
    let spire_roof =
        spire_outer
            .subtract(spire_inner_cut)
            .placed(Pose::at([0.0, spire_base_y, 0.0]));

    let mut hip_ribs = Vec::new();
    let rib_prof = Profile2D::circle(0.036, 10);
    for (sx, sz) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        hip_ribs.push(Geometry::sweep_curve(
            rib_prof.clone(),
            Spine3D::polyline([
                [
                    sx * (eave_h + 0.02),
                    spire_base_y + 0.01,
                    sz * (eave_h + 0.02),
                ],
                [0.0, spire_base_y + spire_h + 0.02, 0.0],
            ]),
        ));
    }

    // Gilded-bronze spire finial + sanctuary hanging thurible/lantern on chain.
    let finial = Geometry::revolve(
        [
            [0.0, 0.0],
            [0.14, 0.0],
            [0.10, 0.18],
            [0.20, 0.34],
            [0.07, 0.54],
            [0.025, 0.86],
            [0.0, 0.96],
        ],
        16,
    )
    .placed(Pose::at([0.0, spire_base_y + spire_h - 0.06, 0.0]));

    let vault_chain = Geometry::chain_along(
        &Spine3D::polyline([[0.0, pier_h + 1.42, 0.0], [0.0, pier_h + 0.28, 0.0]]),
        0.13,
        0.082,
        0.016,
        8,
    )?;
    let censer = Geometry::revolve(
        [
            [0.0, 0.0],
            [0.06, 0.04],
            [0.22, 0.16],
            [0.18, 0.30],
            [0.08, 0.38],
            [0.0, 0.42],
        ],
        16,
    )
    .placed(Pose::at([0.0, pier_h - 0.12, 0.0]));

    // Flanking woven banners hung on forged-iron brackets from the front piers (`Z = +half`).
    let front_z = half + 0.06;
    let banner_x = half - 0.34;
    let banner_bar_l = Geometry::beveled_cylinder(0.026, 0.96, 12, CapBevel::chamfer(0.01)).placed(
        Pose::at([-banner_x - 0.48, 2.76, front_z]).rotated(DQuat::from_rotation_z(-FRAC_PI_2)),
    );
    let banner_bar_r = Geometry::beveled_cylinder(0.026, 0.96, 12, CapBevel::chamfer(0.01)).placed(
        Pose::at([banner_x - 0.48, 2.76, front_z]).rotated(DQuat::from_rotation_z(-FRAC_PI_2)),
    );

    let make_banner_cloth = |seed_sign: f64| {
        // Pointed swallowtail / shield-tip tapestry cloth gently bowed in the breeze
        // so Charlie microfibre sheen sweeps across curved folds.
        let cloth_2d = Profile2D::polygon([
            [-0.40, 0.0],
            [0.0, -0.34],
            [0.40, 0.0],
            [0.40, 1.72],
            [-0.40, 1.72],
        ]);
        Geometry::extrude_profile(cloth_2d, 0.024)
            .placed(Pose::at([0.0, 1.02, 0.012]).rotated(DQuat::from_rotation_x(-FRAC_PI_2)))
            .bent(Axis::Y, Axis::Z, [0.70, 2.74], 14.0 * seed_sign, 0.06)
    };
    let banner_crimson = make_banner_cloth(1.0).placed(Pose::at([-banner_x, 0.0, front_z]));
    let banner_azure = make_banner_cloth(-1.0).placed(Pose::at([banner_x, 0.0, front_z]));

    let masonry = Geometry::union_all(piers)
        .union(groin_vault)
        .union(cornice)
        .union(rear_wall)
        .union(tracery);

    Part::builder("hero:gothic-pavilion")
        .element(
            Element::new("pavilion-masonry", masonry, "stone")
                .uv(UvMode::Box)
                .collision(Collision::Bounds),
        )
        .element(
            Element::new(
                "sanctuary-stained-glass",
                lancet_glass.union(rose_glass),
                "stained_glass",
            )
            .uv(UvMode::Box),
        )
        .element(Element::new("turret-scale-roof", spire_roof, "roof_scales").uv(UvMode::Box))
        .element(
            Element::new(
                "pavilion-bronze",
                finial.union(censer).union(Geometry::union_all(hip_ribs)),
                "gilded_bronze",
            )
            .uv(UvMode::Intrinsic),
        )
        .element(
            Element::new(
                "pavilion-ironwork",
                vault_chain.union(banner_bar_l).union(banner_bar_r),
                "forged_iron",
            )
            .uv(UvMode::Box),
        )
        .element(Element::new("banner-crimson", banner_crimson, "banner_crimson").uv(UvMode::Box))
        .element(Element::new("banner-azure", banner_azure, "banner_azure").uv(UvMode::Box))
        .build()
}

/// 7-station lofted clinker timber boat hull with curved cubic-Bézier stem/sternposts,
/// oak thwarts, bronze dragon/scroll finial, and shipwright's trestles.
#[allow(
    clippy::too_many_lines,
    reason = "complete multi-station shipwright boat hull assembly"
)]
fn clinker_boat_hull() -> Result<Part, ValidationError> {
    let station_section = |half_beam: f64, keel_y: f64, sheer_y: f64| -> Profile2D {
        let h = sheer_y - keel_y;
        Profile2D::polygon([
            [0.0, keel_y],
            [half_beam * 0.52, keel_y + h * 0.20],
            [half_beam * 0.88, keel_y + h * 0.56],
            [half_beam, sheer_y],
            [-half_beam, sheer_y],
            [-half_beam * 0.88, keel_y + h * 0.56],
            [-half_beam * 0.52, keel_y + h * 0.20],
        ])
    };

    let outer_specs: [(f64, f64, f64, f64); 7] = [
        (-1.95, 0.14, 0.58, 1.18),
        (-1.35, 0.44, 0.44, 1.04),
        (-0.65, 0.68, 0.38, 0.96),
        (0.00, 0.76, 0.36, 0.94),
        (0.65, 0.68, 0.38, 0.96),
        (1.35, 0.44, 0.44, 1.04),
        (1.95, 0.13, 0.60, 1.20),
    ];
    let outer_hull = Geometry::loft(
        outer_specs
            .into_iter()
            .map(|(z, b, ky, sy)| LoftStation::at_z(z, station_section(b, ky, sy))),
    );

    let wall = 0.085;
    let inner_specs: [(f64, f64, f64, f64); 5] = [
        (-1.55, 0.30, 0.54, 1.32),
        (-0.80, 0.55, 0.47, 1.28),
        (0.00, 0.66, 0.45, 1.28),
        (0.80, 0.55, 0.47, 1.28),
        (1.55, 0.30, 0.54, 1.32),
    ];
    let inner_cut = Geometry::loft(inner_specs.into_iter().map(|(z, b, ky, sy)| {
        LoftStation::at_z(z, station_section((b - wall * 0.2).max(0.12), ky, sy))
    }));
    let shell = outer_hull.subtract(inner_cut);

    // Swept cubic-Bézier Nordic prow & stern posts + external keel spine.
    let stem_section = Profile2D::rounded_rect([0.09, 0.13], 0.02, 3);
    let bow_post = Geometry::sweep_curve(
        stem_section.clone(),
        Spine3D::cubic_bezier(
            [0.0, 0.36, 1.10],
            [0.0, 0.38, 1.78],
            [0.0, 0.92, 2.24],
            [0.0, 1.62, 2.08],
            14,
        ),
    );
    let stern_post = Geometry::sweep_curve(
        stem_section,
        Spine3D::cubic_bezier(
            [0.0, 0.36, -1.10],
            [0.0, 0.38, -1.76],
            [0.0, 0.88, -2.18],
            [0.0, 1.48, -2.02],
            14,
        ),
    );
    let keel_bar = Geometry::chamfered_cuboid([0.09, 0.09, 2.40], 0.015)
        .placed(Pose::at([-0.045, 0.30, -1.20]));

    // Three internal rowing thwarts (benches) across the open hull.
    let mut thwarts = Vec::new();
    for (z, span_x, y) in [(-0.78, 1.06, 0.78), (0.0, 1.24, 0.77), (0.78, 1.06, 0.78)] {
        thwarts.push(
            Geometry::chamfered_cuboid([span_x, 0.048, 0.24], 0.010).placed(Pose::at([
                -span_x * 0.5,
                y,
                z - 0.12,
            ])),
        );
    }

    // Two heavy joiner's trestles cradling the hull above the flagstone terrace.
    let mut trestles = Vec::new();
    for tz in [-0.95_f64, 0.95_f64] {
        let beam = Geometry::chamfered_cuboid([1.36, 0.11, 0.16], 0.016).placed(Pose::at([
            -0.68,
            0.24,
            tz - 0.08,
        ]));
        let chock_l = Geometry::chamfered_cuboid([0.22, 0.18, 0.16], 0.016).placed(Pose::at([
            -0.54,
            0.34,
            tz - 0.08,
        ]));
        let chock_r = Geometry::chamfered_cuboid([0.22, 0.18, 0.16], 0.016).placed(Pose::at([
            0.32,
            0.34,
            tz - 0.08,
        ]));
        let leg_l = Geometry::chamfered_cuboid([0.11, 0.28, 0.42], 0.014).placed(Pose::at([
            -0.58,
            0.0,
            tz - 0.21,
        ]));
        let leg_r = Geometry::chamfered_cuboid([0.11, 0.28, 0.42], 0.014).placed(Pose::at([
            0.47,
            0.0,
            tz - 0.21,
        ]));
        trestles.push(beam.union(chock_l).union(chock_r).union(leg_l).union(leg_r));
    }

    // Gilded-bronze prow spiral/orb finial.
    let prow_boss = Geometry::revolve(
        [
            [0.0, 0.0],
            [0.07, 0.0],
            [0.11, 0.09],
            [0.09, 0.18],
            [0.0, 0.22],
        ],
        16,
    )
    .placed(Pose::at([0.0, 1.56, 2.06]));

    Part::builder("hero:boat-hull")
        .element(
            Element::new(
                "clinker-planking",
                shell.union(bow_post).union(stern_post).union(keel_bar),
                "hull_oak",
            )
            .uv(UvMode::Intrinsic)
            .collision(Collision::Bounds),
        )
        .element(
            Element::new(
                "trestles-and-thwarts",
                Geometry::union_all(thwarts).union(Geometry::union_all(trestles)),
                "varnished_oak",
            )
            .uv(UvMode::Box),
        )
        .element(Element::new("prow-bronze", prow_boss, "gilded_bronze").uv(UvMode::Intrinsic))
        .build()
}

/// Turned craquelure-glazed ceramic amphorae & urns on a stepped stone plinth.
fn glazed_amphora_pedestal() -> Result<Part, ValidationError> {
    let plinth = Geometry::extrude_profile(Profile2D::rounded_rect([1.86, 1.12], 0.12, 4), 0.36)
        .with_cap_bevel(CapBevel::chamfer(0.032));

    // Tall classical cobalt-glazed amphora (`Y = 0.36 .. 1.50`) with hollow mouth
    // and twin cubic-Bézier swept handles.
    let cobalt_body = Geometry::revolve(
        [
            [0.0, 0.0],
            [0.15, 0.0],
            [0.16, 0.05],
            [0.09, 0.12],
            [0.24, 0.34],
            [0.31, 0.58],
            [0.26, 0.78],
            [0.11, 0.94],
            [0.10, 1.08],
            [0.16, 1.15],
            [0.15, 1.18],
            [0.08, 1.14],
            [0.07, 0.90],
            [0.0, 0.88],
        ],
        28,
    );
    let handle_prof = Profile2D::circle(0.024, 10);
    let handle_r = Geometry::sweep_curve(
        handle_prof.clone(),
        Spine3D::cubic_bezier(
            [0.09, 1.05, 0.0],
            [0.29, 1.12, 0.0],
            [0.34, 0.84, 0.0],
            [0.23, 0.70, 0.0],
            12,
        ),
    );
    let handle_l = Geometry::sweep_curve(
        handle_prof,
        Spine3D::cubic_bezier(
            [-0.09, 1.05, 0.0],
            [-0.29, 1.12, 0.0],
            [-0.34, 0.84, 0.0],
            [-0.23, 0.70, 0.0],
            12,
        ),
    );
    let cobalt_amphora = cobalt_body
        .union(handle_r)
        .union(handle_l)
        .placed(Pose::at([-0.48, 0.36, -0.06]));

    // Squat wide-bellied celadon jar (`showcase:glaze-celadon`).
    let celadon_jar = Geometry::revolve(
        [
            [0.0, 0.0],
            [0.18, 0.0],
            [0.29, 0.20],
            [0.33, 0.42],
            [0.24, 0.62],
            [0.15, 0.72],
            [0.19, 0.78],
            [0.17, 0.80],
            [0.11, 0.74],
            [0.0, 0.68],
        ],
        28,
    )
    .placed(Pose::at([0.16, 0.36, 0.12]));

    // Slender terracotta-ochre ewer (`showcase:glaze-ochre`).
    let ochre_ewer = Geometry::revolve(
        [
            [0.0, 0.0],
            [0.12, 0.0],
            [0.08, 0.09],
            [0.21, 0.32],
            [0.19, 0.54],
            [0.08, 0.74],
            [0.09, 0.90],
            [0.13, 0.96],
            [0.06, 0.92],
            [0.0, 0.84],
        ],
        24,
    )
    .placed(Pose::at([0.58, 0.36, -0.14]));

    Part::builder("hero:amphora-pedestal")
        .element(
            Element::new("pedestal-stone", plinth, "stone")
                .uv(UvMode::Box)
                .collision(Collision::Bounds),
        )
        .element(
            Element::new("amphora-cobalt", cobalt_amphora, "glaze_cobalt").uv(UvMode::Intrinsic),
        )
        .element(Element::new("jar-celadon", celadon_jar, "glaze_celadon").uv(UvMode::Intrinsic))
        .element(Element::new("ewer-ochre", ochre_ewer, "glaze_ochre").uv(UvMode::Intrinsic))
        .build()
}

/// Carved varnished-oak banquet table with `Deformer::Twist` barley-sugar legs,
/// high-backed chairs, and turned gilded-bronze chalices.
fn carved_banquet_set() -> Result<Part, ValidationError> {
    let top = Geometry::extrude_profile(Profile2D::rounded_rect([2.10, 1.02], 0.08, 4), 0.075)
        .with_cap_bevel(CapBevel::fillet(0.020, 3))
        .placed(Pose::at([0.0, 0.74, 0.0]));

    let apron = Geometry::extrude_profile(
        Profile2D::rounded_rect([1.82, 0.76], 0.05, 3)
            .with_hole(Profile2D::centered_rect([1.68, 0.62])),
        0.11,
    )
    .placed(Pose::at([0.0, 0.63, 0.0]));

    // Four barley-sugar twisted fluted oak legs (`Deformer::Twist`).
    let leg_proto = Geometry::extrude_profile(Profile2D::fluted_circle(0.068, 0.014, 8, 3), 0.74)
        .twisted(Axis::Y, [0.10, 0.64], 240.0, 0.035);
    let mut legs = Vec::new();
    for (lx, lz) in [(-0.84, -0.34), (0.84, -0.34), (-0.84, 0.34), (0.84, 0.34)] {
        let foot = Geometry::chamfered_cuboid([0.16, 0.09, 0.16], 0.016).placed(Pose::at([
            lx - 0.08,
            0.0,
            lz - 0.08,
        ]));
        legs.push(foot.union(leg_proto.clone().placed(Pose::at([lx, 0.0, lz]))));
    }
    let stretcher = Geometry::chamfered_cuboid([1.68, 0.065, 0.09], 0.012)
        .placed(Pose::at([-0.84, 0.16, -0.045]));

    // Two carved high-backed chairs behind the table.
    let mut chairs = Vec::new();
    for cx in [-0.52_f64, 0.52_f64] {
        let seat = Geometry::extrude_profile(Profile2D::rounded_rect([0.48, 0.46], 0.04, 3), 0.048)
            .with_cap_bevel(CapBevel::chamfer(0.010))
            .placed(Pose::at([cx, 0.44, -0.78]));
        let back_crest = Geometry::extrude_profile(
            Profile2D::arch(0.46, 0.48, 0.16, ArchStyle::Pointed, 10),
            0.042,
        )
        .placed(Pose::at([cx, 0.48, -0.97]).rotated(DQuat::from_rotation_x(-FRAC_PI_2)));
        let mut clegs = Vec::new();
        for (dx, dz) in [(-0.19, -0.18), (0.19, -0.18), (-0.19, 0.18), (0.19, 0.18)] {
            clegs.push(
                Geometry::beveled_cylinder(0.030, 0.44, 10, CapBevel::chamfer(0.006))
                    .placed(Pose::at([cx + dx, 0.0, -0.78 + dz])),
            );
        }
        chairs.push(seat.union(back_crest).union(Geometry::union_all(clegs)));
    }

    // Turned gilded-bronze chalices & charger platter on the varnished tabletop.
    let chalice_proto = Geometry::revolve(
        [
            [0.0, 0.0],
            [0.065, 0.0],
            [0.022, 0.03],
            [0.018, 0.10],
            [0.034, 0.12],
            [0.020, 0.14],
            [0.072, 0.22],
            [0.078, 0.28],
            [0.064, 0.28],
            [0.0, 0.18],
        ],
        20,
    );
    let platter = Geometry::revolve(
        [
            [0.0, 0.0],
            [0.18, 0.0],
            [0.24, 0.035],
            [0.22, 0.048],
            [0.15, 0.020],
            [0.0, 0.018],
        ],
        24,
    )
    .placed(Pose::at([0.0, 0.815, 0.0]));

    let tableware = platter
        .union(chalice_proto.clone().placed(Pose::at([-0.46, 0.815, 0.06])))
        .union(chalice_proto.placed(Pose::at([0.48, 0.815, -0.05])));

    let woodwork = top
        .union(apron)
        .union(Geometry::union_all(legs))
        .union(stretcher)
        .union(Geometry::union_all(chairs));

    Part::builder("hero:banquet-set")
        .element(
            Element::new("carved-oak-furniture", woodwork, "varnished_oak")
                .uv(UvMode::Box)
                .collision(Collision::Bounds),
        )
        .element(Element::new("gilded-tableware", tableware, "gilded_bronze").uv(UvMode::Intrinsic))
        .build()
}

/// Master armourer's rack showcasing anisotropic brushed-steel swords & halberds,
/// curved gilded crossguards, and revolved hand-hammered forged-iron shields.
#[allow(
    clippy::too_many_lines,
    reason = "complete armoury weapon and shield rack assembly"
)]
fn forged_weapon_rack() -> Result<Part, ValidationError> {
    // Timber A-frame stand.
    let base_l =
        Geometry::chamfered_cuboid([0.14, 0.10, 0.92], 0.016).placed(Pose::at([-0.92, 0.0, -0.46]));
    let base_r =
        Geometry::chamfered_cuboid([0.14, 0.10, 0.92], 0.016).placed(Pose::at([0.78, 0.0, -0.46]));
    let post_l = Geometry::chamfered_cuboid([0.11, 1.72, 0.12], 0.014)
        .placed(Pose::at([-0.905, 0.10, -0.06]));
    let post_r = Geometry::chamfered_cuboid([0.11, 1.72, 0.12], 0.014)
        .placed(Pose::at([0.795, 0.10, -0.06]));
    let rail_low = Geometry::chamfered_cuboid([1.88, 0.09, 0.14], 0.014)
        .placed(Pose::at([-0.94, 0.46, -0.07]));
    let rail_high = Geometry::chamfered_cuboid([1.88, 0.09, 0.16], 0.014)
        .placed(Pose::at([-0.94, 1.38, -0.08]));

    let mut blades = Vec::new();
    let mut hilts = Vec::new();
    let mut grips = Vec::new();

    // Three upright longswords / greatswords with diamond cross-sections tapered to points.
    for (idx, sx) in [(-0.56_f64), 0.0_f64, 0.56_f64].into_iter().enumerate() {
        let blade_len = if idx == 1 { 1.32 } else { 1.12 };
        let half_w = if idx == 1 { 0.052 } else { 0.044 };
        let diamond =
            Profile2D::polygon([[0.0, -0.016], [half_w, 0.0], [0.0, 0.016], [-half_w, 0.0]]);
        let mut blade = Geometry::extrude_profile(diamond, blade_len).tapered(
            Axis::Y,
            [0.0, blade_len],
            [1.0, 1.0],
            [0.06, 0.15],
            0.04,
        );
        if idx == 1 {
            // Centerpiece greatsword carries a subtle forged fuller twist near the ricasso.
            blade = blade.twisted(Axis::Y, [0.0, 0.42], 36.0, 0.035);
        }
        blades.push(blade.placed(Pose::at([sx, 0.68, 0.08])));

        let guard = Geometry::sweep_curve(
            Profile2D::rounded_rect([0.032, 0.026], 0.006, 3),
            Spine3D::arc_3pt(
                [-0.18, 0.65, 0.08],
                [0.0, 0.68, 0.08],
                [0.18, 0.65, 0.08],
                10,
            ),
        )
        .placed(Pose::at([sx, 0.0, 0.0]));
        let pommel = Geometry::beveled_cylinder(0.038, 0.030, 16, CapBevel::chamfer(0.008))
            .placed(Pose::at([sx, 0.42, 0.065]).rotated(DQuat::from_rotation_x(FRAC_PI_2)));
        hilts.push(guard.union(pommel));

        let grip = Geometry::beveled_cylinder(0.020, 0.22, 12, CapBevel::chamfer(0.005))
            .placed(Pose::at([sx, 0.45, 0.08]));
        grips.push(grip);
    }

    // Two flanking halberds at the outer posts.
    for (hx, side) in [(-0.78_f64, -1.0_f64), (0.78_f64, 1.0_f64)] {
        let shaft = Geometry::cylinder(0.022, 2.08, 12).placed(Pose::at([hx, 0.08, 0.08]));
        grips.push(shaft);

        let axe_head = Geometry::extrude_profile(
            Profile2D::polygon([
                [0.0, 0.0],
                [0.24 * side, -0.10],
                [0.28 * side, 0.12],
                [0.22 * side, 0.34],
                [0.0, 0.22],
            ]),
            0.018,
        )
        .placed(Pose::at([hx, 1.76, 0.089]).rotated(DQuat::from_rotation_x(-FRAC_PI_2)));
        let spike = Geometry::extrude_profile(
            Profile2D::polygon([[0.0, -0.012], [0.028, 0.0], [0.0, 0.012], [-0.028, 0.0]]),
            0.34,
        )
        .tapered(Axis::Y, [0.0, 0.34], [1.0, 1.0], [0.08, 0.15], 0.03)
        .placed(Pose::at([hx, 2.08, 0.08]));
        blades.push(axe_head.union(spike));
    }

    // Two domed hand-hammered forged-iron shields hung on the lower front rail.
    let mut shields = Vec::new();
    let mut bosses = Vec::new();
    for sx in [-0.36_f64, 0.36_f64] {
        let dish = Geometry::revolve(
            [
                [0.0, 0.09],
                [0.14, 0.08],
                [0.32, 0.04],
                [0.36, 0.0],
                [0.36, -0.025],
                [0.31, 0.015],
                [0.0, 0.06],
            ],
            28,
        )
        .placed(Pose::at([sx, 0.88, -0.14]).rotated(DQuat::from_rotation_x(-FRAC_PI_2 + 0.14)));
        let umbo = Geometry::revolve(
            [
                [0.0, 0.15],
                [0.06, 0.13],
                [0.095, 0.085],
                [0.12, 0.075],
                [0.0, 0.075],
            ],
            20,
        )
        .placed(Pose::at([sx, 0.88, -0.14]).rotated(DQuat::from_rotation_x(-FRAC_PI_2 + 0.14)));
        shields.push(dish);
        bosses.push(umbo);
    }

    let rack_wood = base_l
        .union(base_r)
        .union(post_l)
        .union(post_r)
        .union(rail_low)
        .union(rail_high)
        .union(Geometry::union_all(grips));

    Part::builder("hero:weapon-rack")
        .element(
            Element::new("rack-timber", rack_wood, "varnished_oak")
                .uv(UvMode::Box)
                .collision(Collision::Bounds),
        )
        .element(
            Element::new("steel-blades", Geometry::union_all(blades), "brushed_steel")
                .uv(UvMode::Box),
        )
        .element(
            Element::new(
                "hammered-shields",
                Geometry::union_all(shields),
                "forged_iron",
            )
            .uv(UvMode::Intrinsic),
        )
        .element(
            Element::new(
                "bronze-hilts-and-bosses",
                Geometry::union_all(hilts).union(Geometry::union_all(bosses)),
                "gilded_bronze",
            )
            .uv(UvMode::Box),
        )
        .build()
}

/// Three carved stone bollards linked by two sagging catenary forged-iron chains.
fn catenary_bollard_row() -> Result<Part, ValidationError> {
    let mut bollards = Vec::new();
    for bx in [0.0_f64, 2.30_f64, 4.60_f64] {
        let base = Geometry::beveled_cylinder(0.18, 0.16, 16, CapBevel::chamfer(0.025))
            .placed(Pose::at([bx, 0.0, 0.0]));
        let shaft = Geometry::extrude_profile(Profile2D::fluted_circle(0.13, 0.018, 10, 3), 0.68)
            .placed(Pose::at([bx, 0.16, 0.0]));
        let cap = Geometry::revolve(
            [
                [0.0, 0.0],
                [0.15, 0.0],
                [0.14, 0.06],
                [0.09, 0.13],
                [0.0, 0.16],
            ],
            16,
        )
        .placed(Pose::at([bx, 0.84, 0.0]));
        bollards.push(base.union(shaft).union(cap));
    }

    let chain_a = Geometry::chain_along(
        &Spine3D::catenary([0.13, 0.76, 0.0], [2.17, 0.76, 0.0], 0.30, 18),
        0.14,
        0.088,
        0.017,
        8,
    )?;
    let chain_b = Geometry::chain_along(
        &Spine3D::catenary([2.43, 0.76, 0.0], [4.47, 0.76, 0.0], 0.30, 18),
        0.14,
        0.088,
        0.017,
        8,
    )?;

    // Forged iron collar rings around each bollard neck.
    let mut collars = Vec::new();
    for bx in [0.0_f64, 2.30_f64, 4.60_f64] {
        let ring_path: Vec<[f64; 3]> = (0..12)
            .map(|i| {
                let a = TAU * f64::from(i) / 12.0;
                [bx + 0.142 * a.cos(), 0.76, 0.142 * a.sin()]
            })
            .collect();
        collars.push(Geometry::sweep_closed(
            [
                [-0.018, -0.022],
                [0.018, -0.022],
                [0.018, 0.022],
                [-0.018, 0.022],
            ],
            ring_path,
        ));
    }

    Part::builder("hero:catenary-row")
        .element(
            Element::new("stone-bollards", Geometry::union_all(bollards), "stone")
                .uv(UvMode::Box)
                .collision(Collision::Bounds),
        )
        .element(
            Element::new(
                "catenary-chains",
                chain_a.union(chain_b).union(Geometry::union_all(collars)),
                "forged_iron",
            )
            .uv(UvMode::Box),
        )
        .build()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use ashlar::glam::DVec3;
    use ashlar_manifold::{CachedMesher, ManifoldMesher, mesh_building};

    #[test]
    fn hero_gallery_validates_meshes_cleanly_and_supports_editor_ray_picking() {
        let gallery = building().unwrap();
        let lib = crate::library::materials();
        lib.check_for(&gallery).unwrap();

        let cached = CachedMesher::new(ManifoldMesher::default());
        let meshed = mesh_building(&gallery, &cached).unwrap();
        assert!(meshed.parts.len() >= 7);

        // Re-meshing through `CachedMesher` hits every part in the content-hash cache.
        let hits_before = cached.stats().mesh_hits;
        let _meshed_again = mesh_building(&gallery, &cached).unwrap();
        assert!(cached.stats().mesh_hits > hits_before);

        // Cast an editor ray straight into the lofted boat hull (`[-3.85, TERRACE_Y + 0.65, 1.55]`)
        // from above and verify semantic instance/part/element provenance comes back.
        let hit = meshed
            .pick_ray(DVec3::new(-3.85, 6.0, 1.55), DVec3::NEG_Y)
            .expect("ray downward into boat hull should hit");
        assert_eq!(hit.picked.instance, "boat-hull");
        assert_eq!(hit.picked.part, "hero:boat-hull");
    }
}
