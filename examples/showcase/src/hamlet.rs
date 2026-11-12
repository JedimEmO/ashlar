//! Stone arch bridge with triangular cutwaters and the flagship `river-hamlet`
//! valley diorama uniting [`crate::keep`], [`crate::cottage`], meandering
//! physical river water, cobblestone country lanes, shoreline reeds, birches,
//! oaks, and mossy river boulders.

use std::collections::BTreeSet;

use ashlar::glam::{DQuat, DVec3};
use ashlar::prop::Prop;
use ashlar::{
    Building, BuildingRecipe, Collision, Element, Geometry, Instance, MergeGroup, Part, Pose, Room,
    UvMode, ValidationError,
};
use ashlar_organic::{
    DeadwoodSpec, RockSpec, TreeSpec, generate_deadwood, generate_rock, generate_tree,
};
use ashlar_terrain::{BuildingPad, PathSpline, RiverSpline, TerrainSpec, generate_terrain};

/// Smooth parabolic humpback roadway height `Y` across `x in [-8.0, 8.0]`.
fn bridge_road_y(x: f64) -> f64 {
    let u = (x / 8.0).clamp(-1.0, 1.0);
    0.88 * (1.0 - u * u)
}

/// Extrude a 2D `(x, y)` side-elevation polygon across `z in [z_min, z_max]`.
fn extrude_along_z(profile_xy: &[[f64; 2]], z_min: f64, z_max: f64) -> Geometry {
    let depth = (z_max - z_min).max(0.02);
    let pts_xz: Vec<[f64; 2]> = profile_xy.iter().map(|&[x, y]| [x, -y]).collect();
    Geometry::extrude(pts_xz, depth).placed(
        Pose::at([0.0, 0.0, z_min]).rotated(DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2)),
    )
}

/// Build a reusable twin-arch medieval stone bridge (`16.0 m` span × `4.70 m` width)
/// with triangular cutwater starlings, humpback cobblestone roadway, coped parapets,
/// and a wrought-iron bridge-warden lantern.
///
/// # Errors
///
/// Propagates any [`ValidationError`] if part or building validation fails.
#[allow(
    clippy::too_many_lines,
    reason = "complete twin-arch stone bridge recipe with cutwaters, voussoirs, roadway, parapets and lantern"
)]
pub fn stone_arch_bridge() -> Result<Building, ValidationError> {
    let samples = 17_usize;
    let half_span = 8.0_f64;

    // 1. Spandrel & pier body (`Z = -2.35 .. +2.35`, `Y = -2.50 .. bridge_road_y(x) - 0.08`)
    let mut spandrel_profile = Vec::with_capacity(samples + 2);
    spandrel_profile.push([-half_span, -2.50]);
    for i in 0..samples {
        #[expect(clippy::cast_precision_loss, reason = "small sample index")]
        let t = (i as f64) / ((samples - 1) as f64);
        let x = -half_span + t * (2.0 * half_span);
        spandrel_profile.push([x, bridge_road_y(x) - 0.08]);
    }
    spandrel_profile.push([half_span, -2.50]);

    let arch_r = 1.84_f64;
    let arch_spring_y = -0.82_f64;
    let mut masonry = extrude_along_z(&spandrel_profile, -2.35, 2.35);

    // Carve twin semicircular barrel vaults centred at `X = -2.44` and `X = +2.44`
    for arch_cx in [-2.44_f64, 2.44_f64] {
        let mut vault_xy = Vec::with_capacity(19);
        vault_xy.push([arch_cx - arch_r, -2.70]);
        for k in 0..=16_u32 {
            let theta = std::f64::consts::PI * (1.0 - f64::from(k) / 16.0);
            let (sin_t, cos_t) = theta.sin_cos();
            vault_xy.push([arch_cx + arch_r * cos_t, arch_spring_y + arch_r * sin_t]);
        }
        vault_xy.push([arch_cx + arch_r, -2.70]);
        masonry = masonry.subtract(extrude_along_z(&vault_xy, -2.70, 2.70));
    }

    // Triangular upstream (`-Z`) & downstream (`+Z`) cutwater starlings tucked cleanly
    // inside the central pier (`Z = ±1.80` out to pointed prows at `Z = ±3.22`).
    let cutwater_xz = [
        [-0.52, -1.80],
        [0.0, -3.22],
        [0.52, -1.80],
        [0.52, 1.80],
        [0.0, 3.22],
        [-0.52, 1.80],
    ];
    let cutwater = Geometry::extrude(cutwater_xz, 2.82).placed(Pose::at([0.0, -2.46, 0.0]));
    // Central pedestrian refuge pilasters rising above the cutwaters on both parapets
    // (leaving the central `Z = -1.92 .. +1.92` cobblestone roadway 100% open!)
    // plus four terminal abutment piers anchoring the bridge ends into both banks.
    let refuge_south = Geometry::chamfered_cuboid([0.96, 1.62, 0.58], 0.020)
        .placed(Pose::at([-0.48, 0.24, -2.55]));
    let refuge_north =
        Geometry::chamfered_cuboid([0.96, 1.62, 0.58], 0.020).placed(Pose::at([-0.48, 0.24, 1.97]));
    masonry = masonry
        .union(cutwater)
        .union(refuge_south)
        .union(refuge_north);
    for end_x in [-8.12_f64, 7.54_f64] {
        for end_z in [-2.52_f64, 1.96_f64] {
            masonry = masonry.union(
                Geometry::chamfered_cuboid([0.58, 3.60, 0.56], 0.018)
                    .placed(Pose::at([end_x, -2.48, end_z])),
            );
        }
    }

    // 2. Cobblestone humpback roadway (`Z = -1.96 .. +1.96`, `X = -8.46 .. +8.46`)
    // with gentle threshold aprons (`|X| > 7.96`) tucking cleanly into both bank road pads.
    let mut cobble_profile = Vec::with_capacity(samples * 2 + 4);
    cobble_profile.push([-8.46, -0.065]);
    for i in 0..samples {
        #[expect(clippy::cast_precision_loss, reason = "small sample index")]
        let t = (i as f64) / ((samples - 1) as f64);
        let x = -7.96 + t * 15.92;
        cobble_profile.push([x, bridge_road_y(x) + 0.02]);
    }
    cobble_profile.push([8.46, -0.065]);
    cobble_profile.push([8.46, -0.16]);
    for i in (0..samples).rev() {
        #[expect(clippy::cast_precision_loss, reason = "small sample index")]
        let t = (i as f64) / ((samples - 1) as f64);
        let x = -7.96 + t * 15.92;
        cobble_profile.push([x, bridge_road_y(x) - 0.08]);
    }
    cobble_profile.push([-8.46, -0.16]);
    let cobble_deck = extrude_along_z(&cobble_profile, -1.96, 1.96);

    // 3. Waist-high stone parapets (`Z = -2.35 .. -1.97` and `Z = +1.97 .. +2.35`)
    let mut parapet_profile = Vec::with_capacity(samples * 2);
    for i in 0..samples {
        #[expect(clippy::cast_precision_loss, reason = "small sample index")]
        let t = (i as f64) / ((samples - 1) as f64);
        let x = -half_span + t * (2.0 * half_span);
        parapet_profile.push([x, bridge_road_y(x) + 0.90]);
    }
    for i in (0..samples).rev() {
        #[expect(clippy::cast_precision_loss, reason = "small sample index")]
        let t = (i as f64) / ((samples - 1) as f64);
        let x = -half_span + t * (2.0 * half_span);
        parapet_profile.push([x, bridge_road_y(x) - 0.06]);
    }
    let parapet_south = extrude_along_z(&parapet_profile, -2.35, -1.97);
    let parapet_north = extrude_along_z(&parapet_profile, 1.97, 2.35);

    // 4. Overhanging dressed coping stones (`Z = -2.41 .. -1.91` and `Z = +1.91 .. +2.41`)
    let mut coping_profile = Vec::with_capacity(samples * 2);
    for i in 0..samples {
        #[expect(clippy::cast_precision_loss, reason = "small sample index")]
        let t = (i as f64) / ((samples - 1) as f64);
        let x = -8.04 + t * 16.08;
        coping_profile.push([x, bridge_road_y(x) + 1.00]);
    }
    for i in (0..samples).rev() {
        #[expect(clippy::cast_precision_loss, reason = "small sample index")]
        let t = (i as f64) / ((samples - 1) as f64);
        let x = -8.04 + t * 16.08;
        coping_profile.push([x, bridge_road_y(x) + 0.90]);
    }
    let mut coping = extrude_along_z(&coping_profile, -2.41, -1.91)
        .union(extrude_along_z(&coping_profile, 1.91, 2.41))
        .union(
            Geometry::chamfered_cuboid([1.06, 0.11, 0.68], 0.014)
                .placed(Pose::at([-0.53, 1.86, -2.60])),
        )
        .union(
            Geometry::chamfered_cuboid([1.06, 0.11, 0.68], 0.014)
                .placed(Pose::at([-0.53, 1.86, 1.92])),
        );
    for end_x in [-8.16_f64, 7.50_f64] {
        for end_z in [-2.56_f64, 1.92_f64] {
            coping = coping.union(
                Geometry::chamfered_cuboid([0.66, 0.10, 0.64], 0.014)
                    .placed(Pose::at([end_x, 1.12, end_z])),
            );
        }
    }

    // 5. Wrought-iron bridge-warden lantern standard on the upstream refuge pier
    let post = Geometry::cylinder(0.045, 1.28, 10).placed(Pose::at([0.0, 1.97, -2.32]));
    let arm = Geometry::cuboid([0.05, 0.05, 0.36]).placed(Pose::at([-0.025, 3.20, -2.34]));
    let cap = Geometry::cylinder(0.14, 0.06, 10).placed(Pose::at([0.0, 3.12, -2.04]));
    let iron = post.union(arm).union(cap);
    let lantern_glow = Geometry::chamfered_cuboid([0.16, 0.22, 0.16], 0.025)
        .placed(Pose::at([-0.08, 2.90, -2.12]));

    let bridge_part = Part::builder("bridge:span")
        .element(
            Element::new("arch_masonry", masonry, "masonry")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new("cobble_deck", cobble_deck, "cobble")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .standalone(),
        )
        .element(
            Element::new("parapet_south", parapet_south, "masonry")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .standalone(),
        )
        .element(
            Element::new("parapet_north", parapet_north, "masonry")
                .uv(UvMode::Box)
                .collision(Collision::Bounds)
                .standalone(),
        )
        .element(
            Element::new("parapet_coping", coping, "coping")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new("lantern_iron", iron, "metal")
                .uv(UvMode::Box)
                .standalone(),
        )
        .element(
            Element::new("lantern_glow", lantern_glow, "embers")
                .uv(UvMode::Box)
                .far()
                .standalone(),
        )
        .build()?;

    Building::builder("showcase:stone-bridge")
        .material("masonry", "library:ashlar-blocks")
        .material("cobble", "library:soi-cobblestone")
        .material("coping", "showcase:trim-stone")
        .material("metal", "showcase:dark-metal")
        .material("embers", "showcase:embers")
        .group(MergeGroup::new("ground").storey(0))
        .part(bridge_part)
        .instance(Instance::new("span", "bridge:span").group("ground"))
        .build()
}

/// Compose multiple validated [`Building`]s at arbitrary world [`Pose`]s into one
/// unified [`Building`], preserving per-building slot bindings, rooms, portals,
/// collision proxies, and storey groups.
fn compose_buildings(
    id: &str,
    entries: &[(&str, Building, Pose)],
) -> Result<Building, ValidationError> {
    let mut recipe = BuildingRecipe {
        version: ashlar::SCHEMA_VERSION,
        id: id.into(),
        grid: None,
        parts: Vec::new(),
        instances: Vec::new(),
        merged: false,
        groups: Vec::new(),
        rooms: Vec::new(),
        mounts: Vec::new(),
        materials: std::collections::BTreeMap::new(),
    };
    let mut seen_parts = BTreeSet::new();
    let mut seen_groups = BTreeSet::new();

    for (prefix, bldg, world_pose) in entries {
        for (slot, binding) in &bldg.recipe().materials {
            recipe
                .materials
                .entry(slot.clone())
                .or_insert_with(|| binding.clone());
        }

        let per_inst_bindings: Vec<Vec<(String, ashlar::Binding)>> = bldg
            .recipe()
            .instances
            .iter()
            .map(|inst| {
                bldg.recipe()
                    .materials
                    .keys()
                    .filter_map(|slot| {
                        bldg.binding(&inst.id, slot)
                            .map(|b| (slot.clone(), b.clone()))
                    })
                    .collect()
            })
            .collect();

        let sub = bldg.clone().into_recipe();
        for part in sub.parts {
            if seen_parts.insert(part.id.clone()) {
                recipe.parts.push(part);
            }
        }
        for group in sub.groups {
            if seen_groups.insert(group.id.clone()) {
                recipe.groups.push(group);
            }
        }
        for room in sub.rooms {
            let mut moved = Room::new(room.id, room.size).placed(Pose {
                translation: world_pose.transform_point(room.pose.translation),
                rotation: world_pose.rotation * room.pose.rotation,
            });
            moved.group = room.group;
            moved.portals = room.portals;
            recipe.rooms.push(moved);
        }
        for (mut inst, bindings) in sub.instances.into_iter().zip(per_inst_bindings) {
            inst.id = format!("{prefix}/{}", inst.id);
            inst.attach = None;
            inst.pose = Pose {
                translation: world_pose.transform_point(inst.pose.translation),
                rotation: world_pose.rotation * inst.pose.rotation,
            };
            for (slot, binding) in bindings {
                inst = inst.binding(slot, binding);
            }
            recipe.instances.push(inst);
        }
    }

    recipe.build()
}

/// Build the flagship `river-hamlet` valley diorama components `(Building, props)`:
/// a `58 m × 58 m` meandering river valley crossed by [`stone_arch_bridge`], linking
/// [`crate::cottage`] on the west meadow bank to [`crate::keep`] on the east crag
/// bluff along a cobblestone lane, framed by shoreline reeds, birches, oaks, and
/// mossy boulders.
///
/// # Errors
///
/// Propagates any [`ValidationError`] from building, terrain, or prop generation.
#[allow(
    clippy::too_many_lines,
    reason = "assembles the complete multi-building river-hamlet valley diorama and riparian ecology"
)]
pub fn river_hamlet_parts() -> Result<(Building, Vec<(Prop, Pose, f64)>), ValidationError> {
    let river = RiverSpline::new(
        vec![
            [-9.5, 29.0],
            [-4.2, 15.5],
            [0.0, 2.0],
            [2.4, -12.0],
            [8.0, -29.0],
        ],
        7.4,
        1.45,
        4.2,
        [1.55, 1.15],
        "showcase:riverbed",
        "showcase:river-water",
    );

    let west_lane = PathSpline::new(
        vec![
            [-22.5, -17.0],
            [-16.0, -8.2],
            [-12.0, -2.4],
            [-10.4, -0.32],
            [-8.0, 0.21],
            [-6.6, 0.52],
        ],
        3.70,
        2.5,
        "library:soi-cobblestone",
    );
    let east_lane = PathSpline::new(
        vec![[6.6, 3.48], [8.0, 3.79], [10.4, 4.4], [12.4, 5.2]],
        3.70,
        2.6,
        "library:soi-cobblestone",
    );

    let cottage_pad_center = [-15.8, 3.2];
    let cottage_elev = 2.55;
    let keep_pad_center = [15.8, 9.6];
    let keep_elev = 4.35;
    let bridge_elev = 2.18;

    let mut valley_spec = TerrainSpec::river_valley("showcase:hamlet-valley", 89)
        .with_pad(BuildingPad::new(
            [-8.1, 0.2],
            [2.8, 2.8],
            bridge_elev + 0.02,
            3.6,
        ))
        .with_pad(BuildingPad::new(
            [8.1, 3.8],
            [2.8, 2.8],
            bridge_elev + 0.02,
            3.6,
        ))
        .with_pad(BuildingPad::new(
            cottage_pad_center,
            [6.4, 5.2],
            cottage_elev,
            5.2,
        ))
        .with_pad(BuildingPad::new(
            keep_pad_center,
            [5.8, 5.5],
            keep_elev,
            6.4,
        ))
        .with_path(west_lane)
        .with_path(east_lane)
        .with_river(river);
    valley_spec.size_xz = [58.0, 58.0];
    valley_spec.grid_resolution = [105, 105];
    valley_spec.height_amplitude = 5.8;
    valley_spec.skirt_depth = 3.6;

    // Orient cottage on west bank facing south-east (`-0.42` rad) toward bridge & viewer
    let cottage_rot = DQuat::from_rotation_y(-0.42);
    let cottage_origin = DVec3::new(cottage_pad_center[0], cottage_elev, cottage_pad_center[1])
        - cottage_rot * DVec3::new(4.80, 0.0, 3.50);
    let cottage_pose = Pose::at(cottage_origin.to_array()).rotated(cottage_rot);

    // Orient fortified keep on east bluff facing south-west (`+0.55` rad) over the bridge
    let keep_rot = DQuat::from_rotation_y(0.55);
    let keep_origin = DVec3::new(keep_pad_center[0], keep_elev, keep_pad_center[1])
        - keep_rot * DVec3::new(3.70, 0.0, 3.40);
    let keep_pose = Pose::at(keep_origin.to_array()).rotated(keep_rot);

    // Orient twin-arch stone bridge squarely across the river channel at `[0.0, 2.18, 2.0]`
    let bridge_pose = Pose::at([0.0, bridge_elev, 2.0]).rotated(DQuat::from_rotation_y(-0.22));

    let combined_bldg = compose_buildings(
        "showcase:river-hamlet",
        &[
            ("cottage", crate::cottage::building()?, cottage_pose),
            ("keep", crate::keep::building()?, keep_pose),
            ("bridge", stone_arch_bridge()?, bridge_pose),
        ],
    )?;

    // Generate terrain & riparian organic props
    let terrain = generate_terrain(&valley_spec)?;
    let reeds_a = generate_tree(&TreeSpec::reeds("showcase:hamlet-reeds-a", 17))?;
    let reeds_b = generate_tree(&TreeSpec::reeds("showcase:hamlet-reeds-b", 43))?;
    let birch = generate_tree(&TreeSpec::birch("showcase:hamlet-birch", 61))?;
    let birch_gold = generate_tree(&TreeSpec::birch_autumn("showcase:hamlet-birch-gold", 79))?;
    let oak = generate_tree(&TreeSpec::broadleaf("showcase:hamlet-oak", 103))?;
    let shrub = generate_tree(&TreeSpec::shrub("showcase:hamlet-shrub", 131))?;
    let fern = generate_tree(&TreeSpec::fern("showcase:hamlet-fern", 157))?;
    let cliff = generate_rock(
        &RockSpec::cliff("showcase:hamlet-bluff-cliff", 181)
            .with_dimensions([11.0, 7.5, 4.8])
            .with_material("showcase:cliff-rock"),
    )?;
    let river_boulder = generate_rock(
        &RockSpec::mossy_erratic("showcase:hamlet-river-boulder", 211)
            .with_material("showcase:mossy-rock"),
    )?;
    let talus = generate_rock(
        &RockSpec::talus("showcase:hamlet-talus", 241).with_material("showcase:cliff-rock"),
    )?;
    let log = generate_deadwood(&DeadwoodSpec::fallen_log("showcase:hamlet-log", 277))?;

    let mut props: Vec<(Prop, Pose, f64)> = vec![(terrain, Pose::default(), 1.0)];

    // Rocky crag escarpment behind the keep bluff (`+Z / +X`)
    props.push((
        cliff,
        valley_spec.embed_pose(20.5, 20.0, -0.35, 2.8, 0.32, 0.0),
        1.0,
    ));

    let river_x_at_z = |z: f64| -> f64 {
        let segs = [
            (29.0_f64, -9.5_f64, 15.5_f64, -4.2_f64),
            (15.5, -4.2, 2.0, 0.0),
            (2.0, 0.0, -12.0, 2.4),
            (-12.0, 2.4, -29.0, 8.0),
        ];
        for (z0, x0, z1, x1) in segs {
            if z <= z0 && z >= z1 {
                let t = ((z0 - z) / (z0 - z1)).clamp(0.0, 1.0);
                return x0 + (x1 - x0) * t;
            }
        }
        if z > 29.0 { -9.5 } else { 8.0 }
    };

    // Partially submerged shoreline & mid-channel boulders creating real `OccluderBvh` wakes!
    for (rz, offset, yaw, sc) in [
        (-7.8, -2.9, 0.4, 0.88),
        (-14.5, 1.6, -0.9, 0.96),
        (11.2, -2.7, 1.3, 0.84),
        (-21.0, 2.8, 0.7, 0.92),
        (-1.8, 9.8, -0.5, 0.86),
        (-9.2, -9.8, 1.1, 0.78),
    ] {
        let rx = river_x_at_z(rz) + offset;
        props.push((
            river_boulder.clone(),
            valley_spec.embed_pose(rx, rz, yaw, 1.1 * sc, 0.18, 0.42),
            sc,
        ));
    }
    for (tx, tz, yaw, sc) in [
        (11.6, 1.8, 0.5, 0.95),
        (9.4, 8.8, -1.1, 0.88),
        (-5.8, -6.2, 0.8, 0.85),
    ] {
        props.push((
            talus.clone(),
            valley_spec.embed_pose(tx, tz, yaw, 0.8, 0.14, 0.55),
            sc,
        ));
    }

    // Swaying shoreline reeds & cattail beds tucked along the shallow littoral banks!
    for (idx, (wz, bank_offset, yaw, sc)) in [
        (-4.6_f64, -3.10_f64, 0.2_f64, 1.05_f64),
        (-6.0, -3.25, 1.4, 0.95),
        (-5.0, 3.05, -0.6, 1.08),
        (-6.6, 3.22, 0.9, 1.00),
        (-11.8, -3.15, 2.1, 1.10),
        (-13.2, -3.28, 0.4, 0.96),
        (-16.8, 3.12, -1.3, 1.04),
        (-21.5, -3.18, 0.5, 1.02),
        (7.8, -3.12, 1.7, 1.02),
        (9.2, -3.26, -0.8, 0.94),
        (8.4, 3.15, -0.4, 0.98),
        (15.2, -3.18, 0.8, 1.06),
        (16.8, 3.10, -1.8, 0.96),
        (21.8, 3.20, 1.1, 1.05),
    ]
    .into_iter()
    .enumerate()
    {
        let wx = river_x_at_z(wz) + bank_offset;
        let reed = if idx % 2 == 0 {
            reeds_a.clone()
        } else {
            reeds_b.clone()
        };
        let wy = valley_spec
            .water_height(wx, wz)
            .unwrap_or_else(|| valley_spec.sample_height(wx, wz));
        let pose = Pose::at([wx, wy - 0.16, wz]).rotated(DQuat::from_rotation_y(yaw));
        props.push((reed, pose, sc));
    }

    // Riparian silver birches & broadleaf oaks framing the valley without blocking sightlines
    let tree_at = |x: f64, z: f64, yaw: f64| valley_spec.embed_pose(x, z, yaw, 0.60, 0.10, 0.05);
    for (bx, bz, yaw, sc, gold) in [
        (-23.0, 9.5, 0.3, 1.02, false),
        (-19.5, 14.5, 1.4, 0.94, true),
        (-10.5, 18.0, -0.6, 1.00, false),
        (7.5, 19.5, 0.9, 1.05, true),
        (22.5, 2.5, -1.2, 0.96, false),
        (16.5, -11.5, 0.4, 1.02, false),
        (-8.5, -18.5, -0.8, 0.92, true),
    ] {
        let prop = if gold {
            birch_gold.clone()
        } else {
            birch.clone()
        };
        props.push((prop, tree_at(bx, bz, yaw), sc));
    }
    for (ox, oz, yaw, sc) in [
        (-23.5, -3.5, 0.6, 1.04),
        (23.0, 14.0, -0.5, 1.08),
        (13.5, -19.5, 1.5, 0.95),
    ] {
        props.push((oak.clone(), tree_at(ox, oz, yaw), sc));
    }

    // Shrubs, ferns & fallen riverbank deadwood
    for (sx, sz, yaw, sc) in [
        (-10.2, 7.2, 0.4, 0.95),
        (-18.5, -11.0, 1.6, 1.02),
        (9.2, -6.5, -0.7, 0.98),
        (19.5, -3.5, 1.1, 0.92),
    ] {
        props.push((
            shrub.clone(),
            valley_spec.embed_pose(sx, sz, yaw, 0.55, 0.08, 0.28),
            sc,
        ));
    }
    for (fx, fz, yaw) in [
        (-7.2, -7.8, 0.3),
        (8.6, -4.2, 1.5),
        (-11.4, 5.8, -0.9),
        (11.0, -9.2, 2.1),
    ] {
        props.push((
            fern.clone(),
            valley_spec.embed_pose(fx, fz, yaw, 0.45, 0.05, 0.65),
            1.0,
        ));
    }
    props.push((
        log,
        valley_spec.embed_pose(8.2, -13.0, -0.65, 1.4, 0.08, 0.85),
        0.92,
    ));

    Ok((combined_bldg, props))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn river_hamlet_composes_buildings_bridge_river_and_props_cleanly() {
        let (bldg, props) = river_hamlet_parts().expect("river hamlet parts");
        assert!(props.len() > 20, "expected terrain + riparian props");
        let meshed =
            ashlar_manifold::mesh_building(&bldg, &ashlar_manifold::ManifoldMesher::default())
                .expect("mesh combined hamlet")
                .with_props(&props)
                .expect("attach hamlet props");
        assert!(meshed.parts.len() > 25);
        assert!(!meshed.colliders().is_empty());
    }
}
