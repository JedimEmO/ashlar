//! The four village houses: generated from a seed, furnished by rule, each in
//! its own palette, and placed beside the road west of the river.
//!
//! A house here is a [`seeded_house`](ashlar::layout::seeded_house) lot from
//! the showcase's village ([`parametric::VILLAGE`]): its size, its seed and the
//! slots its palette binds. [`House::new`] generates it, furnishes every room
//! from the [`Household`] catalogue,
//! dresses the furniture with things by the showcase's village rules and
//! builds it again with all of it in. [`slice_disposition`] decides which
//! things are merged into the house and which are loose files of their own,
//! which the game can take. The lot's frame is the building's:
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
use ashlar::furnish::{FurnishRoom, Furnished};
use ashlar::glam::DVec3;
use ashlar::layout::{
    DoorOutcome, GeneratedBuilding, HouseSize, LotSpec, furnish_rooms, generate, rooms_of,
    with_furniture,
};
use ashlar::occlusion::OccluderBvh;
use ashlar::prop::Prop;
use ashlar::roof::RoofSpec;
use ashlar::{
    Building, Element, Geometry, Instance, Part, Pose, ThingFile, ThingMeta, UvMode,
    ValidationError, ZoneId,
};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use ashlar_organic::{IvyHost, IvySpec, grow_ivy};
use ashlar_showcase::household::{self, Household};
use ashlar_showcase::parametric::{self, village_spec};
use ashlar_showcase::things::{Style, rules};
use ashlar_terrain::PathSpline;
use ashlar_things::{
    ApplyOptions, Disposition, Exposure, Kit, Placement, ThingClass, ThingRequest, Twin, Value,
    apply_with, by_hand, check, outside_rooms, overlaps, walkable,
};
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
    /// Who lives there: an occupation of the showcase's `OCCUPATIONS`, a
    /// wealth and a tidiness, each `0..=1`. The rules that dress its rooms
    /// and its yard read it.
    pub household: (&'static str, f64, f64),
    /// How much fuller than its household's density its rooms are dressed:
    /// [`FULLER`], or none for the stone house, whose eight rooms reach the
    /// house's ceiling in bytes at its household's own density (at 0.08 more
    /// it measured 4,286,933 bytes against 4,125,000).
    pub fuller: f64,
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
        household: ("baker", 0.6, 0.7),
        fuller: FULLER,
    },
    Site {
        id: "house-stone",
        centre: [55.0, 100.0],
        yaw: 0.0,
        ivy: IvyPlan::WestEnd { roots: 4 },
        spur: &[[50.5, 87.0], [45.6, 79.5]],
        household: ("weaver", 0.55, 0.5),
        fuller: 0.0,
    },
    Site {
        id: "house-cottage",
        centre: [56.0, 76.0],
        yaw: 0.0,
        ivy: IvyPlan::FrontCorners { per_corner: 2 },
        spur: &[[56.0, 60.0]],
        household: ("smallholder", 0.2, 0.25),
        fuller: FULLER,
    },
    Site {
        id: "house-brick",
        centre: [16.0, 47.0],
        yaw: std::f64::consts::PI,
        ivy: IvyPlan::None,
        spur: &[[16.0, 62.67]],
        household: ("clerk", 0.85, 0.9),
        fuller: FULLER,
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

/// The house whose footprint holds the world point `[x, z]`, by site id, or
/// `None` outside all four.
#[must_use]
pub fn house_at([x, z]: [f64; 2]) -> Option<&'static str> {
    SITES
        .iter()
        .find(|site| {
            footprint(site).is_ok_and(|ring| {
                let mut inside = false;
                for k in 0..ring.len() {
                    let [a, b] = [ring[k], ring[(k + 1) % ring.len()]];
                    if (a[1] > z) != (b[1] > z)
                        && x < a[0] + (z - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
                    {
                        inside = !inside;
                    }
                }
                inside
            })
        })
        .map(|site| site.id)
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
    /// Who lives there, from [`Site::household`] and the lot's seed.
    pub household: ashlar_things::Household,
    /// The generator's building and its report, before the furniture.
    pub generated: GeneratedBuilding,
    /// What each room was given.
    pub furnished: Furnished,
    /// Every thing the rules put on the furniture, before
    /// [`slice_disposition`] chose how each is drawn.
    pub placements: Vec<Placement>,
    /// The files of the loose things the building names, each once, under
    /// [`THINGS_DIR`].
    pub things: Vec<ThingFile>,
    /// The building with its furniture, its merged things, its loose things
    /// by reference and its chimney stacks, which the content step cooks.
    pub building: Building,
    /// The chimney stacks over its fires, in [`Self::building`] already.
    pub stacks: Vec<Stack>,
    /// The plot that places it.
    pub plot: Plot,
}

impl House {
    /// Generate, furnish and dress the house at `site`.
    ///
    /// # Errors
    ///
    /// No house has the site's id, or generation, furnishing or dressing
    /// refuses.
    pub fn new(site: Site) -> Result<Self> {
        let spec = spec_of(site.id)?;
        let household = household_of(&site, &spec);
        let dressed =
            dressed_house(&spec, &household).with_context(|| format!("generating {}", site.id))?;
        let meshed = mesh_building(&dressed.generated.building, &ManifoldMesher::default())
            .with_context(|| format!("meshing {} for its chimneys", site.id))?;
        let stacks = stacks(
            site.id,
            &dressed.furnished,
            &OccluderBvh::from_meshed(&meshed),
        )?;
        let building = slice_colliders(with_stacks(dressed.building, &stacks)?)?;
        Ok(Self {
            site,
            plot: plot(&site)?,
            household,
            spec,
            generated: dressed.generated,
            furnished: dressed.furnished,
            placements: dressed.placements,
            things: dressed.things,
            building,
            stacks,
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
    /// The host is the house without its furniture and with its chimney
    /// stacks, so ivy sees the stacks. The roots are found by ray, as the
    /// showcase's `ivy::front_roots` finds them, from 2 m outside the named
    /// face; see [`roots`]. Stems reach 4.5 m, stop 0.3 m under the eaves,
    /// and spend 24 m in all.
    ///
    /// # Errors
    ///
    /// The house does not mesh.
    pub fn ivy_spec(&self) -> Result<Option<(IvySpec, IvyHost)>> {
        if self.site.ivy == IvyPlan::None {
            return Ok(None);
        }
        let stacked = with_stacks(self.generated.building.clone(), &self.stacks)?;
        let meshed = mesh_building(&stacked, &ManifoldMesher::default())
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

/// Where the content step writes the houses' loose things, under the asset
/// root: a directory a family and a file a variant, which every house that
/// places that variant names.
pub const THINGS_DIR: &str = "world/things";

/// How the slice draws each thing the rules place.
///
/// The study desk's open journal is loose and unique, so the game can read
/// it. Books on a shelf are merged, so a shelf of them is one batch a slot
/// however many it holds. What the game acts on is loose and instanced: one
/// file a variant, shared by every house, and each one a root the game can
/// take. That is every other book, the plates, bowls, cups, jugs and
/// tankards, the buckets, lanterns and candlesticks, a kettle off the range,
/// and the loaves, cheeses, bottles and crocks laid on a table, a desk or a
/// worktable. Everything else is set dressing nobody acts on, and
/// is merged into its room: crocks on a shelf, sacks, pictures, tools on a
/// rack.
#[must_use]
pub fn slice_disposition(placement: &Placement, meta: &ThingMeta) -> Disposition {
    let state = placement.request.state.get("state").map(String::as_str);
    match (meta.kind.as_str(), state) {
        ("book", Some("open")) => Disposition::Unique,
        (kind, _) if is_loose(placement, kind) => Disposition::Instanced,
        _ => Disposition::Merged,
    }
}

/// Whether the slice draws a thing of `kind` at `placement` loose, as
/// [`slice_disposition`] says.
#[must_use]
pub fn is_loose(placement: &Placement, kind: &str) -> bool {
    // A tool somebody takes up for their work is moved by the game, so it is its own.
    if placement.id.0.contains(crate::streets::CARRIED) {
        return true;
    }
    // A street lamp is lit and put out by whoever sees to it, each on its own.
    if placement.id.0.contains(crate::streets::LAMP_POST) {
        return true;
    }
    let socket = placement.socket.as_deref();
    // A bookcase's shelves are `shelf-{n}`; a shelf the wall rules hung is a
    // placement, `{room}/wall/{rule}#{k}`, with tiers `top-{n}`.
    let on_shelf = socket.is_some_and(|socket| {
        socket.starts_with("shelf-")
            || (socket.starts_with("top-")
                && placement
                    .host
                    .as_deref()
                    .is_some_and(|host| host.contains("/wall/")))
    });
    let on_table = socket == Some("top")
        && placement.host.as_deref().is_some_and(|host| {
            // A catalogue piece's instance is `{house}:furniture:{room}-{item}-{n}`.
            let item = host.rsplit_once('-').map_or(host, |(item, _)| item);
            ["-table", "-desk", "-worktable"]
                .iter()
                .any(|end| item.ends_with(end))
        });
    match kind {
        "book" => !on_shelf,
        // A candlestick on a catalogue piece is the piece's own candle; one
        // the rules stood on its own is the game's.
        "cup" | "bowl" | "plate" | "jug" | "tankard" | "bucket" | "lantern" | "candlestick" => true,
        // A kettle on the range is the range's: it draws as six pieces, and
        // loose it took the stone kitchen past sixteen loose draws.
        "kettle" => placement
            .host
            .as_deref()
            .is_none_or(|host| !host.contains("-range-")),
        "loaf" | "cheese" | "bottle" | "crock" => on_table,
        _ => false,
    }
}

/// The household that lives at `site`, seeded by its lot.
#[must_use]
pub fn household_of(site: &Site, spec: &LotSpec) -> ashlar_things::Household {
    let (occupation, wealth, tidiness) = site.household;
    let mut household = ashlar_things::Household::new(occupation, wealth, tidiness, spec.seed);
    household.density = (household.density + site.fuller).min(1.0);
    household
}

/// How much fuller the slice's houses are dressed than a household drawn
/// from a seed: the four are the rooms a player walks into, and at a drawn
/// household's density about a quarter of every rule's rolls left a wall or
/// a corner bare.
pub const FULLER: f64 = 0.15;

/// The walker the slice holds every room to: the game's walker's radius and
/// step, as the showcase's populated houses are held.
pub const WALKER: [f64; 2] = parametric::WALKER;

/// A house generated, furnished and dressed, before its chimneys.
struct Dressed {
    generated: GeneratedBuilding,
    furnished: Furnished,
    placements: Vec<Placement>,
    things: Vec<ThingFile>,
    building: Building,
}

/// Generate `spec`, furnish it from the household catalogue, give every chest
/// a candle stands on a fixed lid, populate it for `household` and apply
/// [`slice_disposition`].
///
/// The steps are [`parametric::populate`]'s: the furniture's surfaces and
/// hooks, the free floor, the free wall, then what those hold. One step comes
/// between the furnishing and the dressing: a lid that opens would throw the
/// candle on it, and the catalogue cannot know which chest a candle will
/// stand on when it makes the chest. What is merged is asked for the lighter
/// `detail = merged`. Every room is then held walkable by a walker of
/// [`WALKER`], and no two things may pass into each other or into a wall, as
/// the showcase's populated houses are held.
fn dressed_house(
    spec: &LotSpec,
    household: &ashlar_things::Household,
) -> Result<Dressed, ValidationError> {
    let generated = generate(spec)?;
    let rooms = rooms_of(&generated);
    let mut furnished = furnish_rooms(
        &rooms,
        &Household,
        &format!("{}:furniture:", spec.id),
        spec.seed,
    )?;
    fix_candle_chests(&mut furnished)?;
    let building = with_furniture(generated.building.clone(), &furnished)?;
    let kit = rules::household_kit(Style::Village, household);
    let mut placements = parametric::populate(&rooms, &furnished, household)?;
    shelved_in_rows(&mut placements);
    let feet = foot_chests(&spec.id, &furnished);
    // A floor thing the rules stood where the game puts its chest makes way
    // for it: the chest is the story's, the stool beside the bed is not. So
    // does one on a point the tour stands at, so a view keeps its walker's
    // room. What stood on either goes with it.
    let mut gone: std::collections::BTreeSet<String> = placements
        .iter()
        .filter(|placement| {
            // A thing on a window's sill stands over the floor a view keeps.
            placement.host.is_none()
                && !placement.id.as_str().contains("/sill-")
                && (!overlaps(
                    &[feet.as_slice(), std::slice::from_ref(*placement)].concat(),
                    &kit,
                    parametric::OVERLAP,
                )
                .is_empty()
                    || on_a_view(&spec.id, placement, &kit))
        })
        .map(|placement| placement.id.as_str().to_owned())
        .collect();
    loop {
        let more: Vec<String> = placements
            .iter()
            .filter(|placement| {
                !gone.contains(placement.id.as_str())
                    && placement
                        .host
                        .as_deref()
                        .is_some_and(|host| gone.contains(host))
            })
            .map(|placement| placement.id.as_str().to_owned())
            .collect();
        if more.is_empty() {
            break;
        }
        gone.extend(more);
    }
    placements.retain(|placement| !gone.contains(placement.id.as_str()));
    placements.extend(feet);
    rules::merged_detail(&mut placements, &kit, &|placement, kind| {
        !is_loose(placement, kind)
    });
    check(&placements, &kit, &building, &furnished.rooms)?;
    held_clear(&rooms, &furnished, &placements, &kit)?;
    let indoors = Exposure::indoors(INDOOR_SKY);
    let outdoors = Exposure {
        sky: 1.0,
        class: Some(ThingClass::outdoor()),
    };
    let exposure = |placement: &Placement| {
        if placement.room.is_some() {
            indoors.clone()
        } else {
            outdoors.clone()
        }
    };
    let applied = apply_with(
        building,
        &placements,
        &kit,
        &rooms,
        &ApplyOptions {
            dir: THINGS_DIR,
            exposure: &exposure,
            twins: &lit_twins,
        },
        &slice_disposition,
    )?;
    Ok(Dressed {
        generated,
        furnished,
        placements,
        things: applied.files,
        building: applied.building,
    })
}

/// How far a floor thing keeps from a point the tour stands at, metres: the
/// walker's radius and 5 cm.
pub const VIEW_CLEAR: f64 = 0.35;

/// Whether `placement`, a thing on a floor of `house`, stands within
/// [`VIEW_CLEAR`] of a [`VIEWS`] point on its storey.
fn on_a_view(house: &str, placement: &Placement, kit: &Kit) -> bool {
    let Some(quad) = plan_quad(placement, kit) else {
        return false;
    };
    let storey = placement
        .room
        .as_deref()
        .and_then(|room| room.strip_prefix('s'))
        .and_then(|rest| rest.split('-').next())
        .and_then(|n| n.parse::<u32>().ok());
    VIEWS
        .iter()
        .filter(|view| view.house == house && Some(view.storey) == storey)
        .any(|view| {
            let low = quad
                .iter()
                .fold([f64::INFINITY; 2], |m, c| [m[0].min(c[0]), m[1].min(c[1])]);
            let high = quad.iter().fold([f64::NEG_INFINITY; 2], |m, c| {
                [m[0].max(c[0]), m[1].max(c[1])]
            });
            let [px, pz] = view.plan_at;
            let gap = (low[0] - px)
                .max(px - high[0])
                .max(0.0)
                .hypot((low[1] - pz).max(pz - high[1]).max(0.0));
            gap < VIEW_CLEAR
        })
}

/// The plan corners of `placement`'s footprint, in the building's frame.
#[must_use]
pub fn plan_quad(placement: &Placement, kit: &Kit) -> Option<[[f64; 2]; 4]> {
    let [across, _, deep] = kit.get(&placement.family)?.footprint(&placement.request);
    let corner = |x: f64, z: f64| {
        let at = placement.pose.transform_point(DVec3::new(x, 0.0, z));
        [at.x, at.z]
    };
    let half = 0.5 * across;
    Some([
        corner(-half, 0.0),
        corner(half, 0.0),
        corner(half, deep),
        corner(-half, deep),
    ])
}

/// Hold `placements` to the rooms: each room walkable by [`WALKER`], no two
/// things more than [`parametric::OVERLAP`] into each other and none more
/// than [`parametric::INTO_WALL`] into a wall.
///
/// # Errors
///
/// At `rooms[{id}].walk`, `things[{a}].overlaps` or `things[{id}].wall`.
pub fn held_clear(
    rooms: &[FurnishRoom],
    furnished: &Furnished,
    placements: &[Placement],
    kit: &Kit,
) -> Result<(), ValidationError> {
    for room in rooms {
        let Some(furnished_room) = furnished.rooms.iter().find(|each| each.id == room.id) else {
            continue;
        };
        walkable(
            room,
            furnished_room,
            &furnished.parts,
            placements,
            kit,
            WALKER[0],
            WALKER[1],
        )?;
    }
    if let Some((a, b, depth)) = overlaps(placements, kit, parametric::OVERLAP).first() {
        return Err(ValidationError {
            path: format!("things[{a}].overlaps"),
            reason: format!("{a} passes {depth:.4} m into {b}"),
        });
    }
    if let Some((id, depth)) = outside_rooms(placements, rooms, kit, parametric::INTO_WALL).first()
    {
        return Err(ValidationError {
            path: format!("things[{id}].wall"),
            reason: format!("{id} passes {depth:.4} m into its room's wall"),
        });
    }
    Ok(())
}

/// The twins a loose thing's file is written with: a lantern's `@lit` file,
/// the same lantern with `lit = 1`, which the game swaps in when it is lit,
/// and a street lamp's `@out` file, the same post with its lantern dark.
#[must_use]
pub fn lit_twins(_: &Placement, meta: &ThingMeta) -> Vec<Twin> {
    match meta.kind.as_str() {
        "lantern" => vec![Twin {
            suffix: "lit".into(),
            state: [("lit".to_owned(), "1".to_owned())].into(),
            exposure: None,
        }],
        "lamp-post" => vec![Twin {
            suffix: crate::streets::LAMP_OUT.into(),
            state: [("lit".to_owned(), "off".to_owned())].into(),
            exposure: None,
        }],
        _ => Vec::new(),
    }
}

/// How much of the sky a loose thing in a house is baked as seeing.
///
/// A thing's file is cooked alone, and the surface shader lights a vertex by
/// the sky it was baked seeing: a book cooked under the open sky and laid on
/// a desk indoors takes the whole sky's light under a roof, and its dark
/// cloth comes out pastel beside the merged books on the shelf, which were
/// baked in their room. So a thing that stands in a room is baked as a
/// room's furniture is, and one in the open under the whole sky.
pub const INDOOR_SKY: f32 = 0.04;

/// Ask every book on a shelf for the book family's `row` detail, with no
/// raised bands.
///
/// A shelf shows its books' spines and heads and nothing else, and a living
/// room with two full bookcases holds a hundred of them or more; at full
/// detail they alone are 45,000 triangles. A row book is 164. The family's
/// raised bands cost about 110 triangles each on a row book, so a leather
/// book with five is 724, and a shelf of them would put the room back over
/// its ceiling: on a shelf a leather spine keeps its gilt rules, which are
/// material, and loses its bands. The book keeps its size, so the
/// arrangement the rules made still holds.
pub fn shelved_in_rows(placements: &mut [Placement]) {
    for placement in placements.iter_mut().filter(|placement| {
        placement.family == "village:book"
            && placement.socket.as_deref().is_some_and(|socket| {
                socket.starts_with("shelf-")
                    || (socket.starts_with("top-")
                        && placement
                            .host
                            .as_deref()
                            .is_some_and(|host| host.contains("/wall/")))
            })
    }) {
        let params = &mut placement.request.params;
        params.insert("detail".into(), Value::Choice("row".into()));
        params.insert("bands".into(), Value::Int(0));
    }
}

/// The beds that get a chest at their foot, by house and room: the game's
/// own placement by hand, beside the rules.
///
/// Every household chest of the four houses has a candle on its lid, so every
/// one is fixed, and a house would have no chest that opens. These are the
/// ones that do: a hinged chest the game puts where it wants it, which is
/// what a game does for the things its story needs.
pub const FOOT_CHESTS: [(&str, &str); 1] = [("house-stone", "s1-bed-1")];

/// The gap between a bed's foot board and the chest at its foot, metres.
pub const FOOT_GAP: f64 = 0.04;

/// The hand placements of [`FOOT_CHESTS`] in house `house`: a hinged village
/// chest at the foot of the room's first bed, its back to the foot board and
/// facing away from the bed, id `{room}-foot-chest`.
#[must_use]
pub fn foot_chests(house: &str, furnished: &Furnished) -> Vec<Placement> {
    let mut out = Vec::new();
    for (_, room) in FOOT_CHESTS.iter().filter(|(name, _)| *name == house) {
        let Some(bed) = furnished
            .rooms
            .iter()
            .filter(|each| each.id == *room)
            .flat_map(|each| &each.placed)
            .find(|placed| placed.item == "bed")
        else {
            continue;
        };
        // The household bed is 2.06 m long; its origin is the middle of its
        // head board's back, and it faces +Z toward its foot.
        let pose = bed.pose.compose(Pose::at([0.0, 0.0, 2.06 + FOOT_GAP]));
        let request = ThingRequest::seeded(ashlar_things::fnv1a(&format!("{house}/{room}")))
            .with_param("width", Value::Float(0.92))
            .with_param("depth", Value::Float(0.46))
            .with_param("height", Value::Float(0.46))
            .with_param("iron", Value::Choice("bound".into()))
            .with_state("lid", "hinged");
        out.push(by_hand(
            &format!("{room}-foot-chest"),
            "village:chest",
            request,
            pose,
            Some(room),
        ));
    }
    out
}

/// Give every chest of `furnished` that a candle stands on a fixed lid with a
/// surface on top, in place of its hinged one. Answers how many it changed.
///
/// A candle stands on a chest when its origin lies inside the chest's
/// footprint in the same room. The chest keeps its part id, size and place,
/// so nothing else in the room moves.
///
/// # Errors
///
/// The chest family refuses, or the part does not rebuild.
pub fn fix_candle_chests(furnished: &mut Furnished) -> Result<usize, ValidationError> {
    let mut fixed = Vec::new();
    for room in &furnished.rooms {
        for chest in room.placed.iter().filter(|placed| placed.item == "chest") {
            let lit = room.placed.iter().any(|candle| {
                candle.item == "candle-on-chest" && {
                    let at = candle.pose.translation;
                    inside(&chest.footprint, [at.x, at.z])
                }
            });
            if lit {
                fixed.push((room.id.clone(), chest.part.clone()));
            }
        }
    }
    for (room, id) in &fixed {
        let part = rezoned(
            household::chest(room, true)?,
            id,
            &ZoneId::Room(room.clone()),
        )?;
        if let Some(slot) = furnished.parts.iter_mut().find(|part| part.id == *id) {
            *slot = part;
        }
    }
    Ok(fixed.len())
}

/// `part` again as the catalogue gives it a room: named `id`, every element
/// interior and in `zone`, standalone only on a joint, with its sockets and
/// joints kept.
fn rezoned(part: Part, id: &str, zone: &ZoneId) -> Result<Part, ValidationError> {
    let mut builder = Part::builder(id).collated();
    for mut element in part.elements {
        element.standalone = element.joint.is_some();
        element.zone = zone.clone();
        builder = builder.element(element.interior());
    }
    for socket in part.sockets {
        builder = builder.socket(socket);
    }
    for joint in part.joints {
        builder = builder.joint(joint);
    }
    builder.build()
}

/// Whether `point` lies inside the convex quad `corners`, in either winding.
fn inside(corners: &[[f64; 2]; 4], point: [f64; 2]) -> bool {
    let sides: Vec<f64> = (0..4)
        .map(|k| {
            let [a, b] = [corners[k], corners[(k + 1) % 4]];
            (b[0] - a[0]) * (point[1] - a[1]) - (b[1] - a[1]) * (point[0] - a[0])
        })
        .collect();
    sides.iter().all(|side| *side >= 0.0) || sides.iter().all(|side| *side <= 0.0)
}

/// The rooms of a house as the furnisher and the dresser read them.
#[must_use]
pub fn rooms(house: &House) -> Vec<FurnishRoom> {
    rooms_of(&house.generated)
}

/// A chimney stack's side, metres: a square shaft.
pub const STACK_SIDE: f64 = 0.55;
/// A chimney cap's side and depth, metres: a slab over the shaft.
pub const CAP: [f64; 2] = [0.70, 0.08];
/// How far the cap's top stands over the roof's surface at the stack's
/// middle, metres.
pub const STACK_ABOVE_ROOF: f64 = 1.0;
/// How far the foot of a stack goes into the roof under its middle, metres.
pub const STACK_INTO_ROOF: f64 = 0.4;
/// Two fires closer than this in plan share one stack, metres.
pub const SHARED_FLUE: f64 = 1.2;

/// One chimney stack on a house's roof, in the house's own frame.
///
/// A stack stands over each household hearth and range, from
/// [`STACK_INTO_ROOF`] inside the roof to [`STACK_ABOVE_ROOF`] over it, and
/// two fires within [`SHARED_FLUE`] of each other share one. It is honest
/// from outside, where its smoke is seen. The flue through the storeys over
/// the fire is not built, so a room upstairs over a hearth has no breast.
#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    /// Its placement's id and its part's, `"{house}:chimney-{n}"`.
    pub id: String,
    /// The placements of the fires it serves.
    pub fires: Vec<String>,
    /// The middle of the cap's top face: the placement's origin, so smoke
    /// starts there with no offset.
    pub top: [f64; 3],
    /// The roof's height under the stack's middle, cast down onto the house
    /// without its stacks.
    pub roof: f64,
    /// The height of the shaft's foot.
    pub foot: f64,
}

/// The middle of a fire's breast in its part's frame, `[x, z]`, for a
/// household hearth or range; `None` for any other item. The breast stands
/// on the wall at `z = 0` and reaches into the room along `+Z`.
#[must_use]
pub fn breast_middle(item: &str) -> Option<[f64; 2]> {
    match item {
        "hearth" => Some([0.0, 0.275]),
        "range" => Some([0.0, 0.225]),
        _ => None,
    }
}

/// The stacks for `house`'s fires, over `roof`: the house meshed without
/// furniture or stacks, in its own frame.
///
/// Each fire's stack stands over the middle of its breast; two fires within
/// [`SHARED_FLUE`] share one over their midpoint. The roof's height comes from
/// a ray cast straight down, and the foot goes [`STACK_INTO_ROOF`] under it,
/// or deeper where the roof falls away under one of the shaft's corners, so
/// no gap shows under the downhill face.
///
/// # Errors
///
/// A ray that meets no roof over a fire.
pub fn stacks(house: &str, furnished: &Furnished, roof: &OccluderBvh) -> Result<Vec<Stack>> {
    let mut fires: Vec<(Vec<String>, Vec<DVec3>)> = Vec::new();
    for placed in furnished.rooms.iter().flat_map(|room| &room.placed) {
        let Some([x, z]) = breast_middle(&placed.item) else {
            continue;
        };
        let middle = placed.pose.transform_point(DVec3::new(x, 0.0, z));
        let near = |at: &DVec3| (at.x - middle.x).hypot(at.z - middle.z) <= SHARED_FLUE;
        match fires.iter_mut().find(|(_, ats)| ats.iter().all(near)) {
            Some((ids, ats)) => {
                ids.push(placed.instance.clone());
                ats.push(middle);
            }
            None => fires.push((vec![placed.instance.clone()], vec![middle])),
        }
    }
    let height = |x: f64, z: f64| -> Result<f64> {
        const FROM: f32 = 60.0;
        #[expect(clippy::cast_possible_truncation, reason = "a house's metres")]
        let origin = ashlar::glam::Vec3::new(x as f32, FROM, z as f32);
        let hit = roof
            .closest_hit(origin, ashlar::glam::Vec3::NEG_Y, 2.0 * FROM)
            .with_context(|| format!("{house}: no roof over [{x:.2}, {z:.2}]"))?;
        Ok(f64::from(FROM - hit))
    };
    let half = 0.5 * STACK_SIDE;
    let mut out = Vec::with_capacity(fires.len());
    for (n, (ids, ats)) in fires.into_iter().enumerate() {
        #[expect(clippy::cast_precision_loss, reason = "one fire or two")]
        let middle = ats.iter().copied().sum::<DVec3>() / ats.len() as f64;
        let over = height(middle.x, middle.z)?;
        let mut lowest = over;
        for (dx, dz) in [(-half, -half), (half, -half), (half, half), (-half, half)] {
            lowest = lowest.min(height(middle.x + dx, middle.z + dz)?);
        }
        out.push(Stack {
            id: format!("{house}:chimney-{n}"),
            fires: ids,
            top: [middle.x, over + STACK_ABOVE_ROOF, middle.z],
            roof: over,
            foot: (over - STACK_INTO_ROOF).min(lowest - 0.1),
        });
    }
    Ok(out)
}

/// `building` with each of `stacks` added: a part and a placement each,
/// named by its id, in the roof's merge group.
///
/// The shaft wears the house's `dressing` slot, the plinth's stone, and the
/// cap its `sill` slot, the stone the window sills are cut from. The house's
/// `trim` is paint or oak, and neither belongs on top of a flue. Both are
/// kept at every level of detail, as the showcase
/// villa keeps its chimney, because a stack stands on the skyline. In the
/// roof's group the shaft is unioned with the roof, so the part of it inside
/// the roof is cut away and the stack hides with the roof when a game cuts
/// the storeys.
///
/// # Errors
///
/// The building does not rebuild.
pub fn with_stacks(building: Building, stacks: &[Stack]) -> Result<Building> {
    let mut recipe = building.into_recipe();
    for stack in stacks {
        let [cap_side, cap_depth] = CAP;
        let depth = stack.top[1] - stack.foot;
        let half = 0.5 * STACK_SIDE;
        // The shaft runs up into the cap, so the union has no face where the
        // two meet.
        let shaft = Geometry::cuboid([STACK_SIDE, depth - 0.5 * cap_depth, STACK_SIDE])
            .placed(Pose::at([-half, -depth, -half]));
        let cap = Geometry::chamfered_cuboid([cap_side, cap_depth, cap_side], 0.01)
            .placed(Pose::at([-0.5 * cap_side, -cap_depth, -0.5 * cap_side]));
        let part = Part::builder(&stack.id)
            .element(
                Element::new("stack", shaft, "dressing")
                    .uv(UvMode::Box)
                    .far(),
            )
            .element(Element::new("cap", cap, "sill").uv(UvMode::Box).far())
            .build()?;
        recipe.parts.push(part);
        recipe.instances.push(
            Instance::new(&stack.id, &stack.id)
                .placed(Pose::at(stack.top))
                .group("roof"),
        );
    }
    Ok(recipe.build()?)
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
/// comes through (`sun-patch`, the baker's hall, whose window faces south),
/// a living room's hearth from 3 m (`hearth`, the stone house), and three
/// close views of things: the stone house's first bed from a metre
/// (`stone-bed`), the brick house's study desk with its open journal
/// (`brick-desk`) and the baker's table laid for six (`baker-table`). The
/// world points are written down; a test holds them to the plans, and the
/// game keeps a twin of each.
///
/// Every point inside stands clear of the furniture the seeds place and the
/// chests put by hand.
pub const VIEWS: [View; 24] = [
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
    view(
        "stone-bed",
        "house-stone",
        [4.3, 6.2],
        [3.0, 7.53],
        1,
        [53.55, 101.8],
        [52.25, 103.13],
    ),
    view(
        "brick-desk",
        "house-brick",
        [8.03, 1.45],
        [8.03, 0.5],
        1,
        [12.82, 49.6],
        [12.82, 50.55],
    ),
    view(
        "baker-table",
        "house-baker",
        [4.0, 4.4],
        [4.0, 5.85],
        0,
        [12.8, 75.7],
        [12.8, 77.15],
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
