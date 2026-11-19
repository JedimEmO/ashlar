//! The four village houses: generated from a seed, furnished by rule, each in
//! its own palette, and placed beside the road west of the river.
//!
//! A house here is a [`seeded_house`](ashlar::layout::seeded_house) lot from
//! the showcase's village ([`parametric::VILLAGE`]): its size, its seed and the
//! slots its palette binds. [`House::new`] generates it, furnishes every room
//! from the [`Household`](ashlar_showcase::household::Household) catalogue and
//! builds it again with the furniture in. The lot's frame is the building's:
//! the street edge runs along `+X` from the origin, so the street door faces
//! `-Z`, and a [`Plot`] turns and moves that frame onto the settlement.
//!
//! Two of the houses carry ivy, grown over the meshed house in its own frame
//! and cooked into the house's file as a prop
//! ([`ashlar_content::Content::write_world_with_props`]), so it streams with
//! the house and is not a placement of its own.
//!
//! The doorsteps and the points the game's tour stands at are constants, as
//! the rest of the settlement's landmarks are, so the game needs no generator
//! to know them. A test holds each to what the generator builds.
use anyhow::{Context, Result};
use ashlar::furnish::Furnished;
use ashlar::glam::DVec3;
use ashlar::layout::{DoorOutcome, GeneratedBuilding, HouseSize, LotSpec};
use ashlar::prop::Prop;
use ashlar::roof::RoofSpec;
use ashlar::{Building, Pose};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_organic::{IvyHost, IvySpec, grow_ivy};
use ashlar_showcase::parametric::{self, furnished_house, village_spec};
use ashlar_terrain::PathSpline;
use ashlar_world::{StructurePad, WorldStructure};

use crate::settlement::Plot;

/// Where ivy climbs a house, if anywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IvyPlan {
    /// None.
    None,
    /// `roots` roots spread along the house's west end wall, the `-X` face of
    /// its plan.
    WestEnd {
        /// How many.
        roots: usize,
    },
    /// `per_corner` roots beside each of the two front corners.
    FrontCorners {
        /// How many at each corner.
        per_corner: usize,
    },
}

/// One house of the settlement: which village house, where it stands and
/// whether ivy climbs it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Site {
    /// Its id, the structure's and its parts' prefix.
    pub id: &'static str,
    /// World `[x, z]` of the middle of its footprint's bounds.
    pub centre: [f64; 2],
    /// Radians about `+Y`; zero puts the street door on the south, facing `-Z`.
    pub yaw: f64,
    /// The ivy on it.
    pub ivy: IvyPlan,
    /// Where its spur runs after the 1.5 m straight out from its door, to a
    /// point on a road's centreline.
    pub spur: &'static [[f64; 2]],
}

/// The four houses, in the order of the showcase's village. Two stand in
/// chunk `[0, 1]` either side of the road west of the green; the cottage
/// stands in `[1, 1]` east of the green, and the stone house in `[1, 2]`
/// north-east of it, its ivied west end toward the green, on ground as low
/// as the green's.
pub const SITES: [Site; 4] = [
    Site {
        id: "house-baker",
        centre: [14.0, 75.0],
        yaw: 0.0,
        ivy: IvyPlan::None,
        spur: &[[14.0, 62.83]],
    },
    Site {
        id: "house-stone",
        centre: [55.0, 100.0],
        yaw: 0.0,
        ivy: IvyPlan::WestEnd { roots: 4 },
        spur: &[[50.5, 87.0], [45.6, 79.5]],
    },
    Site {
        id: "house-cottage",
        centre: [56.0, 76.0],
        yaw: 0.0,
        ivy: IvyPlan::FrontCorners { per_corner: 2 },
        spur: &[[56.0, 60.0]],
    },
    Site {
        id: "house-brick",
        centre: [16.0, 47.0],
        yaw: std::f64::consts::PI,
        ivy: IvyPlan::None,
        spur: &[[16.0, 62.67]],
    },
];

/// Each house's doorstep, world `[x, z]`: 0.6 m out from its doorstep
/// stone, in the order of [`SITES`]. A test holds these to the plans.
pub const HOUSE_DOORS: [[f64; 2]; 4] = [[14.0, 70.1], [55.0, 94.4], [56.0, 71.5], [16.0, 52.25]];

/// How far a house's doorstep landmark stands out from its facade: the
/// stone's 0.6 m, then 0.6 m of path.
pub const DOORSTEP_OUT: f64 = 1.2;

/// How much wider than the house its pad is on every side.
pub const PAD_MARGIN: f64 = 1.4;

/// The site called `id`.
///
/// # Errors
///
/// No house has that id.
pub fn site(id: &str) -> Result<Site> {
    SITES
        .into_iter()
        .find(|site| site.id == id)
        .with_context(|| format!("no house is called {id}"))
}

/// The village house's size and seed for `id`.
fn sized(id: &str) -> Result<(HouseSize, u64)> {
    parametric::VILLAGE
        .into_iter()
        .find(|(name, ..)| *name == id)
        .map(|(_, size, seed)| (size, seed))
        .with_context(|| format!("the showcase's village has no {id}"))
}

/// The lot `id` is generated from: the showcase's seeded house in its
/// palette.
///
/// # Errors
///
/// No house has that id.
pub fn spec_of(id: &str) -> Result<LotSpec> {
    let (size, seed) = sized(id)?;
    let mut spec = village_spec(id, size, seed);
    if id == "house-brick" {
        // A mansard: the farmhouse is gabled and the stone house hipped, and
        // both are two storeys as this one is, so its roof is what tells it
        // apart from either.
        spec.roof = RoofSpec::Mansard {
            lower: 62_f64.to_radians(),
            run: 1.1,
            upper: 22_f64.to_radians(),
        };
    }
    Ok(spec)
}

/// The plot that stands `site`'s plan where the site says: its footprint's
/// bounds centred on [`Site::centre`], turned by its yaw.
///
/// # Errors
///
/// No house has the site's id.
pub fn plot(site: &Site) -> Result<Plot> {
    let [min, max] = spec_of(site.id)?.footprint.bounds();
    Ok(Plot {
        centre: site.centre,
        yaw: site.yaw,
        offset: [-0.5 * (min.x + max.x), -0.5 * (min.y + max.y)],
    })
}

/// A house's footprint in the world, its outer wall face, counter-clockwise
/// in its plan.
///
/// # Errors
///
/// No house has the site's id.
pub fn footprint(site: &Site) -> Result<Vec<[f64; 2]>> {
    let plot = plot(site)?;
    Ok(spec_of(site.id)?
        .footprint
        .outer()
        .iter()
        .map(|p| plot.plan_point(p.x, p.y))
        .collect())
}

/// Half the footprint's bounds in the world, `[x, z]`, the house turned.
///
/// # Errors
///
/// No house has the site's id.
pub fn half_extents(site: &Site) -> Result<[f64; 2]> {
    let points = footprint(site)?;
    let mut half = [0.0_f64; 2];
    for p in points {
        half[0] = half[0].max((p[0] - site.centre[0]).abs());
        half[1] = half[1].max((p[1] - site.centre[1]).abs());
    }
    Ok(half)
}

/// How far a house's ground floor stands above its pad. A generated house's
/// finished floor is at its origin, and a floor in the plane of the graded
/// ground fights it for depth, so the grass shows through the boards.
pub const FLOOR_ABOVE_PAD: f64 = 0.02;

/// The world structure for `site`: placed by its plot on a pad 1.4 m wider
/// than the house on every side, which holds the doorstep level, its floor
/// [`FLOOR_ABOVE_PAD`] over the pad.
///
/// # Errors
///
/// No house has the site's id.
pub fn structure(site: &Site) -> Result<WorldStructure> {
    let half = half_extents(site)?;
    Ok(plot(site)?
        .structure(site.id, site.id)
        .with_elevation_offset(FLOOR_ABOVE_PAD)
        .with_pad(StructurePad::auto(
            [half[0] + PAD_MARGIN, half[1] + PAD_MARGIN],
            5.0,
        )))
}

/// A cobbled spur 2.4 m wide from a house's doorstep: 1.5 m straight out
/// from its door, then along [`Site::spur`] to the road.
#[must_use]
pub fn spur(site: &Site, doorstep: [f64; 2]) -> PathSpline {
    let (sin, cos) = site.yaw.sin_cos();
    // The plan's -Z, turned.
    let facing = [-sin, -cos];
    let mut points = vec![
        doorstep,
        [doorstep[0] + 1.5 * facing[0], doorstep[1] + 1.5 * facing[1]],
    ];
    points.extend_from_slice(site.spur);
    PathSpline::new(points, 2.4, 1.8, "library:soi-cobblestone")
}

/// A house as the content step cooks it.
#[derive(Clone, Debug)]
pub struct House {
    /// Where it stands.
    pub site: Site,
    /// The lot it was generated from.
    pub spec: LotSpec,
    /// The generator's building and its report, before the furniture.
    pub generated: GeneratedBuilding,
    /// What each room was given.
    pub furnished: Furnished,
    /// The building with its furniture, which the content step cooks.
    pub building: Building,
    /// The plot that places it.
    pub plot: Plot,
}

impl House {
    /// Generate and furnish the house at `site`.
    ///
    /// # Errors
    ///
    /// No house has the site's id, or generation or furnishing refuses.
    pub fn new(site: Site) -> Result<Self> {
        let spec = spec_of(site.id)?;
        let (generated, furnished, building) =
            furnished_house(&spec).with_context(|| format!("generating {}", site.id))?;
        let building = slice_colliders(building)?;
        Ok(Self {
            site,
            plot: plot(&site)?,
            spec,
            generated,
            furnished,
            building,
        })
    }

    /// The street door: the report lists it first.
    ///
    /// # Panics
    ///
    /// Never for a generated house, which always has one.
    #[must_use]
    pub fn street_door(&self) -> &DoorOutcome {
        &self.generated.report.doors[0]
    }

    /// The doorstep in the house's plan: in front of the street door,
    /// [`DOORSTEP_OUT`] out from the facade.
    #[must_use]
    pub fn doorstep_plan(&self) -> [f64; 2] {
        let door = self.street_door();
        [door.at[0], -DOORSTEP_OUT]
    }

    /// The doorstep in the world.
    #[must_use]
    pub fn doorstep(&self) -> [f64; 2] {
        let [x, z] = self.doorstep_plan();
        self.plot.plan_point(x, z)
    }

    /// The ivy its site asks for, grown over the meshed house in the house's
    /// own frame, or `None`.
    ///
    /// # Errors
    ///
    /// The house does not mesh, or the ivy does not grow.
    pub fn ivy(&self) -> Result<Option<Prop>> {
        let Some((spec, host)) = self.ivy_spec()? else {
            return Ok(None);
        };
        let ivy =
            grow_ivy(&spec, &host).with_context(|| format!("growing {}'s ivy", self.site.id))?;
        Ok(Some(ivy))
    }

    /// What [`Self::ivy`] grows, and over what: the spec and the meshed house
    /// as its host, or `None` for a house without ivy.
    ///
    /// The roots are found by ray, as the showcase's `ivy::front_roots`
    /// finds them, from 2 m outside the named face; see [`roots`]. Stems
    /// reach 4.5 m, stop 0.3 m under the eaves, and spend 24 m in all.
    ///
    /// # Errors
    ///
    /// The house does not mesh.
    pub fn ivy_spec(&self) -> Result<Option<(IvySpec, IvyHost)>> {
        if self.site.ivy == IvyPlan::None {
            return Ok(None);
        }
        let meshed = mesh_building(&self.generated.building, &ManifoldMesher::default())
            .with_context(|| format!("meshing {} for its ivy", self.site.id))?;
        let host = IvyHost::from_meshed(&meshed);
        let [low, high] = self.spec.footprint.bounds();
        let roots = roots(&host, [low.to_array(), high.to_array()], self.site.ivy);
        #[expect(clippy::cast_precision_loss, reason = "one or two storeys")]
        let eave = self.spec.storey_height * self.spec.storeys.len() as f64;
        let mut spec = IvySpec::climbing(format!("{}:ivy", self.site.id), self.spec.seed, roots);
        spec.reach = 4.5;
        spec.max_height = (eave - 0.3).max(0.5);
        spec.max_stem_metres = 24.0;
        spec.stem_material = "library:tree-bark".into();
        spec.leaf_material = "showcase:ivy-leaves".into();
        Ok(Some((spec, host)))
    }

    /// The ivy, if any, posed as a prop of the house's own building.
    ///
    /// # Errors
    ///
    /// As [`Self::ivy`].
    pub fn props(&self) -> Result<Vec<(Prop, Pose, f64)>> {
        Ok(self
            .ivy()?
            .map(|ivy| (ivy, Pose::at([0.0, 0.0, 0.0]), 1.0))
            .into_iter()
            .collect())
    }
}

/// `building` with the colliders the slice's walker needs added: every room's
/// ceiling but a stair core's has one.
///
/// A ceiling board has no proxy of its own. Under the top storey's ceiling
/// there is only the roof, so a walker that jumps from a table onto a
/// bookshelf would jump through the ceiling into the roof. With a proxy it
/// knocks its head. The proxy is the board's hull, not its box: the box round
/// a chamfered room's ceiling reaches out past the chamfered wall, an
/// invisible slab outdoors. A stair core's ceiling is left alone: its proxy
/// would close the well.
///
/// # Errors
///
/// The building does not rebuild.
pub fn slice_colliders(building: Building) -> Result<Building> {
    let mut recipe = building.into_recipe();
    for part in &mut recipe.parts {
        for element in &mut part.elements {
            let stair =
                matches!(&element.zone, ashlar::ZoneId::Room(room) if room.starts_with("stair"));
            if element.id == "ceiling" && !stair {
                element.collision = ashlar::Collision::Hull;
            }
        }
    }
    Ok(recipe.build()?)
}

/// Roots for `plan` over `host`, a house whose footprint's bounds are
/// `walls` (`[x, z]` low and high), each 5 cm in front of the face a ray from
/// 2 m outside meets, 5 cm over the ground.
///
/// The rays are spread over the walls, not over the host's bounds: the eaves
/// reach past the walls, and a ray under an eave beyond the wall's end meets
/// nothing. The footing reaches under the ground, so the host's lowest point
/// is not where ivy starts either.
#[must_use]
pub fn roots(host: &IvyHost, walls: [[f64; 2]; 2], plan: IvyPlan) -> Vec<[f64; 3]> {
    let [[x0, z0], [x1, z1]] = walls;
    let y = host.bounds()[0].y.max(0.0) + 0.05;
    let cast = |origin: DVec3, dir: DVec3, reach: f64| {
        host.hit(origin, dir, reach)
            .map(|(distance, _)| (origin + dir * (distance - 0.05)).to_array())
    };
    match plan {
        IvyPlan::None => Vec::new(),
        IvyPlan::WestEnd { roots } => (0..roots)
            .filter_map(|i| {
                #[expect(clippy::cast_precision_loss, reason = "a handful of roots")]
                let t = (i + 1) as f64 / (roots + 1) as f64;
                let z = z0 + (z1 - z0) * t;
                cast(DVec3::new(x0 - 2.0, y, z), DVec3::X, x1 - x0 + 4.0)
            })
            .collect(),
        IvyPlan::FrontCorners { per_corner } => {
            let mut out = Vec::new();
            for k in 0..per_corner {
                #[expect(clippy::cast_precision_loss, reason = "a handful of roots")]
                let inset = 0.25 + 0.3 * k as f64;
                for x in [x0 + inset, x1 - inset] {
                    out.extend(cast(DVec3::new(x, y, z0 - 2.0), DVec3::Z, z1 - z0 + 4.0));
                }
            }
            out
        }
    }
}

/// The four houses, generated and furnished, in the order of [`SITES`].
///
/// # Errors
///
/// A house that does not generate or furnish.
pub fn houses() -> Result<Vec<House>> {
    SITES.into_iter().map(House::new).collect()
}

/// A place the game's tour stands at in or by a house: where the feet are
/// and the point looked at, both on the ground plan, and the storey.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The still's name.
    pub name: &'static str,
    /// The house, by site id, or `"green"` for the green's cottage.
    pub house: &'static str,
    /// The feet, in the house's plan.
    pub plan_at: [f64; 2],
    /// The point looked at, in the house's plan.
    pub plan_towards: [f64; 2],
    /// 0 on the ground floor, 1 upstairs.
    pub storey: u32,
    /// [`Self::plan_at`] in the world.
    pub at: [f64; 2],
    /// [`Self::plan_towards`] in the world.
    pub towards: [f64; 2],
}

/// The views the tour takes of the houses and the green's cottage: from
/// inside each looking out of a window, from 4 m outside that window looking
/// in, a room of each kind, and last the floor under a window the morning sun
/// comes through (`sun-patch`, the baker's hall, whose window faces south) and
/// a living room's hearth from 3 m (`hearth`, the stone house). The world points are written down; a test
/// holds them to the plans, and the game keeps a twin of each.
///
/// Every point inside stands clear of the furniture the seeds place.
pub const VIEWS: [View; 21] = [
    view(
        "baker-door",
        "house-baker",
        [5.2, -4.2],
        [5.2, 3.7],
        0,
        [14.0, 67.1],
        [14.0, 75.0],
    ),
    view(
        "baker-window-out",
        "house-baker",
        [1.48, 4.85],
        [0.28, 4.85],
        0,
        [10.28, 76.15],
        [9.08, 76.15],
    ),
    view(
        "baker-window-in",
        "house-baker",
        [-3.72, 4.85],
        [1.0, 4.85],
        0,
        [5.08, 76.15],
        [9.8, 76.15],
    ),
    view(
        "baker-bath",
        "house-baker",
        [9.6, 2.2],
        [8.3, 0.6],
        1,
        [18.4, 73.5],
        [17.1, 71.9],
    ),
    view(
        "stone-kitchen",
        "house-stone",
        [7.9, 3.0],
        [10.9, 4.0],
        0,
        [57.15, 98.6],
        [60.15, 99.6],
    ),
    view(
        "stone-bedroom",
        "house-stone",
        [4.6, 4.6],
        [3.6, 7.6],
        1,
        [53.85, 100.2],
        [52.85, 103.2],
    ),
    view(
        "stone-window-out",
        "house-stone",
        [6.22, 7.125],
        [7.42, 7.125],
        0,
        [55.47, 102.725],
        [56.67, 102.725],
    ),
    view(
        "stone-window-in",
        "house-stone",
        [11.42, 7.125],
        [6.7, 7.125],
        0,
        [60.67, 102.725],
        [55.95, 102.725],
    ),
    view(
        "stone-bath",
        "house-stone",
        [1.2, 3.3],
        [1.8, 0.8],
        1,
        [50.45, 98.9],
        [51.05, 96.4],
    ),
    view(
        "stone-store",
        "house-stone",
        [2.0, 2.4],
        [0.6, 1.0],
        0,
        [51.25, 98.0],
        [49.85, 96.6],
    ),
    view(
        "cottage-living",
        "house-cottage",
        [4.2, 4.2],
        [1.2, 5.6],
        0,
        [55.875, 76.9],
        [52.875, 78.3],
    ),
    view(
        "cottage-window-out",
        "house-cottage",
        [4.325, 5.12],
        [4.325, 6.32],
        0,
        [56.0, 77.82],
        [56.0, 79.02],
    ),
    view(
        "cottage-window-in",
        "house-cottage",
        [4.325, 10.32],
        [4.325, 5.0],
        0,
        [56.0, 83.02],
        [56.0, 77.7],
    ),
    view(
        "brick-stair",
        "house-brick",
        [8.25, 3.7],
        [8.25, 6.5],
        0,
        [12.6, 47.35],
        [12.6, 44.55],
    ),
    view(
        "brick-study",
        "house-brick",
        [8.6, 2.6],
        [7.8, 0.6],
        1,
        [12.25, 48.45],
        [13.05, 50.45],
    ),
    view(
        "brick-window-out",
        "house-brick",
        [8.22, 1.749],
        [9.42, 1.749],
        0,
        [12.63, 49.301],
        [11.43, 49.301],
    ),
    view(
        "brick-window-in",
        "house-brick",
        [13.42, 1.749],
        [8.0, 1.749],
        0,
        [7.43, 49.301],
        [12.85, 49.301],
    ),
    view(
        "adobe-inside",
        "green",
        [1.4, 1.6],
        [1.4, 0.0],
        0,
        [40.865, 87.942],
        [41.338, 86.414],
    ),
    view(
        "adobe-in-night",
        "green",
        [1.4, -4.0],
        [1.4, 0.0],
        0,
        [42.52, 82.592],
        [41.338, 86.414],
    ),
    view(
        "sun-patch",
        "house-baker",
        [3.6, 2.7],
        [2.5, 1.2],
        0,
        [12.4, 74.0],
        [11.3, 72.5],
    ),
    view(
        "hearth",
        "house-stone",
        [6.5, 4.8],
        [6.5, 8.0],
        0,
        [55.75, 100.4],
        [55.75, 103.6],
    ),
];

/// A [`View`], for the table above.
const fn view(
    name: &'static str,
    house: &'static str,
    plan_at: [f64; 2],
    plan_towards: [f64; 2],
    storey: u32,
    at: [f64; 2],
    towards: [f64; 2],
) -> View {
    View {
        name,
        house,
        plan_at,
        plan_towards,
        storey,
        at,
        towards,
    }
}
