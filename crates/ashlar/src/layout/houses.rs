//! Village houses: four sizes of lot, a facade at a cottage's scale, and the dress that makes
//! a generated building read as a home rather than a box.
//!
//! A house's street edge is its edge 0, along `+X` from the origin, so its street door faces
//! `-Z` and [`generate`](super::generate) hands it back in the frame it was drawn in.

use std::collections::BTreeMap;

use super::lots::SplitMix64;
use super::{
    Finish, Finishes, HouseDress, LotSpec, OpeningSizes, RoomRequest, StoreyProgram, default_facade,
};
use crate::facade::{FacadeGrammar, ModuleWidth};
use crate::floorplan::{LeafStyle, WindowDress};
use crate::footprint::Footprint;
use crate::furnish::RoomKind;
use crate::roof::RoofSpec;

/// A village house's floor to floor height.
const STOREY: f64 = 2.9;

/// The village house sizes [`seeded_house`] draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HouseSize {
    /// One storey, 8.0 to 9.2 by 5.8 to 6.8 m: a hall, a living room, a kitchen, and a store
    /// where the floor allows. Gabled at 38 to 45 degrees on the short ends.
    Cottage,
    /// Two storeys, 8.6 to 10.4 by 6.6 to 7.6 m: a hall, a living room and a kitchen; two
    /// bedrooms and a store or a bath. Gabled or hipped by seed.
    Farmhouse,
    /// Two storeys, an L of 10 to 12 by 8.5 to 10 m with a 3.6 to 4.6 by 3.2 to 4.0 m notch at
    /// a back corner: a hall, a living room, a kitchen and a store; three bedrooms and a
    /// bath. Hipped at 32 to 38 degrees.
    LHouse,
    /// Two storeys, 9.0 to 10.5 by 7.5 to 8.5 m with a 2.0 to 2.8 m chamfer at a back corner:
    /// a hall, a living room and a kitchen; two bedrooms and a study. Hipped.
    Corner,
}

impl HouseSize {
    /// Every size, smallest first.
    pub const ALL: [Self; 4] = [Self::Cottage, Self::Farmhouse, Self::LHouse, Self::Corner];

    /// The size's name, as a house's id carries it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Cottage => "cottage",
            Self::Farmhouse => "farmhouse",
            Self::LHouse => "l-house",
            Self::Corner => "corner",
        }
    }
}

/// The facade of a house: corners stretch from 0.45 m, a bay is 2.3 m with a window in it,
/// and the street door's module is 2.4 m. Rows `street`, `plain` and `blank` as in
/// [`default_facade`]. A window or door wider than these modules were sized for widens them.
#[must_use]
pub fn cottage_facade(storey_height: f64, openings: &OpeningSizes) -> FacadeGrammar {
    let mut grammar = default_facade(storey_height);
    for module in &mut grammar.modules {
        module.width = match module.id.as_str() {
            "corner" => ModuleWidth::Stretch {
                min: 0.45,
                max: None,
            },
            "bay" => ModuleWidth::Fixed((openings.window[0] + 1.3).max(2.3)),
            "entrance" => ModuleWidth::Fixed((openings.entrance[0] + 1.4).max(2.4)),
            _ => module.width,
        };
    }
    grammar
}

impl Finishes {
    /// The village's finishes.
    ///
    /// Walls: `wall-lime` anywhere (weight 1.5), `wall-ochre` in a living room, kitchen or hall
    /// (1.5), `wall-sage` in a bedroom or study (1.5), `wall-blue` in a bedroom or bath (1),
    /// `wall-rose` in a bedroom or living room (1). Floors: `floor-boards` in a living room,
    /// bedroom, study, hall or stair (3), `floor-flags` in a kitchen, hall or store (3),
    /// `floor-tiles` in a bath (1). Ceilings: `ceiling` anywhere (3), `ceiling-boards` in a
    /// kitchen or store (2). Trims: `trim-oak` anywhere (2), `trim-white` in a living room,
    /// bedroom or bath (1).
    #[must_use]
    pub fn village() -> Self {
        use RoomKind::{Bath, Bedroom, Hall, Kitchen, Living, Stair, Store, Study};
        Self {
            walls: vec![
                Finish::new("wall-lime", &[], 1.5),
                Finish::new("wall-ochre", &[Living, Kitchen, Hall], 1.5),
                Finish::new("wall-sage", &[Bedroom, Study], 1.5),
                Finish::new("wall-blue", &[Bedroom, Bath], 1.0),
                Finish::new("wall-rose", &[Bedroom, Living], 1.0),
            ],
            floors: vec![
                Finish::new("floor-boards", &[Living, Bedroom, Study, Hall, Stair], 3.0),
                Finish::new("floor-flags", &[Kitchen, Hall, Store], 3.0),
                Finish::new("floor-tiles", &[Bath], 1.0),
            ],
            ceilings: vec![
                Finish::new("ceiling", &[], 3.0),
                Finish::new("ceiling-boards", &[Kitchen, Store], 2.0),
            ],
            trims: vec![
                Finish::new("trim-oak", &[], 2.0),
                Finish::new("trim-white", &[Living, Bedroom, Bath], 1.0),
            ],
        }
    }
}

impl HouseDress {
    /// The village's dress: a boarded street door and panelled doors between rooms standing
    /// open at 1.45 rad, windows of two by three panes with stools and curtains and no
    /// shutters, far glass, blind bays, a doorstep, and [`Finishes::village`].
    #[must_use]
    pub fn village() -> Self {
        Self {
            leaves: true,
            street_leaf: LeafStyle::Boarded,
            inner_leaf: LeafStyle::Panelled,
            inner_open: 1.45,
            window: WindowDress {
                bars: [2, 3],
                shutters: false,
                stool: true,
                curtains: true,
            },
            far_glass: true,
            blind_bays: true,
            doorstep: true,
            finishes: Finishes::village(),
        }
    }
}

/// A storey's rooms from `(id, weight)` pairs, the first the entrance when `entrance` is set.
fn program(rooms: &[(&str, f64)], entrance: bool) -> StoreyProgram {
    StoreyProgram {
        rooms: rooms
            .iter()
            .enumerate()
            .map(|(k, &(id, weight))| {
                let request = RoomRequest::new(id, weight);
                if entrance && k == 0 {
                    request.entrance()
                } else {
                    request
                }
            })
            .collect(),
    }
}

/// A village house lot of `size`, from `seed`.
///
/// Its street edge is edge 0, along `+X` from the origin, so the street door faces `-Z` and
/// [`generate`](super::generate)'s frame is the identity. Storeys are 2.9 m, the facade is
/// [`cottage_facade`] with the street door on edge 0, the openings are a 1.0 x 2.15 m street
/// door, 0.85 x 2.05 m doors between rooms and 1.0 x 1.25 m windows at 0.85 m, and the dress is
/// [`HouseDress::village`]. It binds no materials; the caller does.
///
/// # Panics
///
/// Never for the ranges it draws from; a panic would be a bug in a size's construction.
#[must_use]
pub fn seeded_house(size: HouseSize, seed: u64) -> LotSpec {
    let mut rng = SplitMix64::new(seed ^ 0x686F_7573_6500_0000 ^ (size as u64) << 4);
    let pitch = |rng: &mut SplitMix64, lo: f64, hi: f64| rng.range(lo, hi).to_radians();
    let (ring, storeys, roof): (Vec<[f64; 2]>, Vec<StoreyProgram>, RoofSpec) = match size {
        HouseSize::Cottage => {
            let (w, d) = (rng.metres(8.0, 9.2), rng.metres(5.8, 6.8));
            let floor = (w - 0.56) * (d - 0.56);
            let mut ground = vec![("hall", 0.8), ("living", 2.0), ("kitchen", 1.4)];
            if floor >= 44.0 {
                ground.push(("store", 0.6));
            }
            (
                vec![[0.0, 0.0], [w, 0.0], [w, d], [0.0, d]],
                vec![program(&ground, true)],
                RoofSpec::Gable {
                    pitch: pitch(&mut rng, 38.0, 45.0),
                    ends: vec![1, 3],
                },
            )
        }
        HouseSize::Farmhouse => {
            let (w, d) = (rng.metres(8.6, 10.4), rng.metres(6.6, 7.6));
            let third = if rng.below(2) == 0 {
                ("bath", 0.6)
            } else {
                ("store", 0.6)
            };
            let roof = if rng.below(2) == 0 {
                RoofSpec::Gable {
                    pitch: pitch(&mut rng, 38.0, 45.0),
                    ends: vec![1, 3],
                }
            } else {
                RoofSpec::Hip {
                    pitch: pitch(&mut rng, 32.0, 38.0),
                }
            };
            (
                vec![[0.0, 0.0], [w, 0.0], [w, d], [0.0, d]],
                vec![
                    program(&[("hall", 0.8), ("living", 2.0), ("kitchen", 1.5)], true),
                    program(&[("bed-1", 1.6), ("bed-2", 1.3), third], false),
                ],
                roof,
            )
        }
        HouseSize::LHouse => {
            let (w, d) = (rng.metres(10.0, 12.0), rng.metres(8.5, 10.0));
            let (nx, nz) = (rng.metres(3.6, 4.6), rng.metres(3.2, 4.0));
            let ring = if rng.below(2) == 0 {
                vec![
                    [0.0, 0.0],
                    [w, 0.0],
                    [w, d - nz],
                    [w - nx, d - nz],
                    [w - nx, d],
                    [0.0, d],
                ]
            } else {
                vec![
                    [0.0, 0.0],
                    [w, 0.0],
                    [w, d],
                    [nx, d],
                    [nx, d - nz],
                    [0.0, d - nz],
                ]
            };
            (
                ring,
                vec![
                    program(
                        &[
                            ("hall", 0.9),
                            ("living", 2.2),
                            ("kitchen", 1.6),
                            ("store", 0.7),
                        ],
                        true,
                    ),
                    program(
                        &[
                            ("bed-1", 1.6),
                            ("bed-2", 1.3),
                            ("bed-3", 1.1),
                            ("bath", 0.7),
                        ],
                        false,
                    ),
                ],
                RoofSpec::Hip {
                    pitch: pitch(&mut rng, 32.0, 38.0),
                },
            )
        }
        HouseSize::Corner => {
            let (w, d) = (rng.metres(9.0, 10.5), rng.metres(7.5, 8.5));
            let c = rng.metres(2.0, 2.8);
            let ring = if rng.below(2) == 0 {
                vec![[0.0, 0.0], [w, 0.0], [w, d - c], [w - c, d], [0.0, d]]
            } else {
                vec![[0.0, 0.0], [w, 0.0], [w, d], [c, d], [0.0, d - c]]
            };
            (
                ring,
                vec![
                    program(&[("hall", 0.8), ("living", 2.0), ("kitchen", 1.5)], true),
                    program(&[("bed-1", 1.6), ("bed-2", 1.3), ("study", 1.0)], false),
                ],
                RoofSpec::Hip {
                    pitch: pitch(&mut rng, 30.0, 38.0),
                },
            )
        }
    };
    let openings = OpeningSizes {
        entrance: [1.0, 2.15],
        door: [0.85, 2.05],
        window: [1.0, 1.25, 0.85],
    };
    let mut facade = cottage_facade(STOREY, &openings);
    facade.tiers[0].rows.by_edge.insert(
        "e0".into(),
        vec!["street".into(), "plain".into(), "blank".into()],
    );
    LotSpec {
        id: format!("house-{}-{seed}", size.name()),
        footprint: Footprint::new(ring).expect("a house's footprint is valid"),
        street_edge: Some(0),
        storey_height: STOREY,
        storeys,
        adjacent: vec![
            ["hall".into(), "kitchen".into()],
            ["hall".into(), "living".into()],
        ],
        roof,
        facade: Some(facade),
        materials: BTreeMap::new(),
        seed,
        openings,
        dress: Some(HouseDress::village()),
    }
}
