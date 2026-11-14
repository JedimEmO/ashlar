//! The far facade: what a tower's far stand-in wears, and the lit pattern its
//! nearer levels share with it.
//!
//! A tower's storeys light their offices a third at a time: each storey binds
//! its three pane slots to one of four glazings. At the far level the same
//! tower is a shell wearing `library:far-facade` for its family of storeys,
//! which draws the window grid and lights it window by window in the shader
//! through [`LIGHTS`]. Both sides ask [`LIGHTS`] which glazing the windows of
//! a row and a class wear, so the offices lit at the far level are the ones
//! lit nearer: a storey of a tower is row [`Tower::row`] plus its index, and a
//! pane's class is the class its storey part gives it. The city gives every
//! tower rows of its own ([`Tower::from`]), so no two light the same offices.
//!
//! A family is a facade look: the frame towers' foot and their bladed upper
//! tiers, the banded towers' three tiers, the caged towers' foot and their
//! bladed upper tiers, and the tenements'. Each is one bake of four bays by
//! four storeys that every tower of the family shares, its windows a bay
//! across and a storey up whatever the run's own bay, which the shell's UVs
//! stretch to.
use ashlar::{MaterialDefinition, ParamValue, Surface, WindowLights};

use super::STOREY;
use super::storey::{FarFacade, Plan, Style, TENEMENT};

/// A bay of the far facade's repeat, in metres of UV.
pub(super) const BAY_UV: f64 = 4.0;

/// The feature size the level before the far one keeps, the default ladder's
/// level 1: what is thinner across its middle extent is not drawn there.
const KEPT: f64 = 0.35;

/// Windows the far facade's repeat holds each way.
const CELLS: u32 = 4;

/// The far facade's bake, texels each way.
const RESOLUTION: u32 = 256;

/// The glazings a storey's panes wear, darkest first: the order and the
/// weights [`LIGHTS`] deals them in.
pub(super) const GLAZINGS: [&str; 4] = [
    "showcase:window-dark",
    "showcase:window-dim",
    "showcase:window-warm",
    "showcase:window-cold",
];

/// The lit pattern of every tower in the city: half of the panes dark, the
/// rest dim, warm or cold, and three storeys in ten dark end to end. Its
/// glazings are the emissive of the four window materials, which the far
/// facade's room light is normalised to as the office window's is. Each
/// family sets its own reveal ([`Look::lights`]).
pub(super) const LIGHTS: WindowLights = WindowLights {
    cells: [CELLS, CELLS],
    classes: 3,
    glazings: [
        [0.012, 0.014, 0.02],
        [0.16, 0.18, 0.24],
        [0.95, 0.52, 0.2],
        [0.42, 0.66, 1.0],
    ],
    weights: [0.5, 0.22, 0.16, 0.12],
    dark_rows: 0.3,
    seed: 1931,
    depth: 0.0,
    fins: [0.0, 0.0],
    blade: 0.0,
};

/// One family of far facade: the slot its storeys' shell wears, the material
/// key the palette binds the slot to, and how its facade is drawn.
#[derive(Clone, Copy, Debug)]
pub(super) struct Look {
    pub slot: &'static str,
    pub key: &'static str,
    pub facade: FarFacade,
    /// The face's colour, the near level's `clad`.
    pub wall: [f32; 3],
    /// The definition's `emissive`: the office window's room light averaged
    /// over the pane against the far facade's averaged over its glass, which
    /// leaves out the cells' levels, blinds and warmth that average to this
    /// inside an office's window, and lights a taller or a shorter window as
    /// the pane does. Measured on the bakes; a test holds it there.
    pub glow: f32,
}

/// Stained concrete and a tenement's alley wall as the far facade paints
/// them: their bakes' mean, which is darker than the graphs' base colour by
/// the soot and the streaks. A test holds them to the bakes.
const STAINED: [f32; 3] = [0.0148, 0.0147, 0.0157];
const ALLEY: [f32; 3] = [0.018, 0.0163, 0.0144];

/// Every family.
pub(super) fn looks() -> [Look; 8] {
    let look = |slot, key, facade, wall, glow| Look {
        slot,
        key,
        facade,
        wall,
        glow,
    };
    let of = FarFacade::of;
    [
        look(
            "far-frame",
            "showcase:far-frame",
            of(Style::Frame, 0),
            STAINED,
            0.79,
        ),
        look(
            "far-frame-blade",
            "showcase:far-frame-blade",
            of(Style::Frame, 1).between(of(Style::Frame, 2)),
            STAINED,
            0.78,
        ),
        look(
            "far-band-0",
            "showcase:far-band-0",
            of(Style::Band, 0),
            STAINED,
            0.85,
        ),
        look(
            "far-band-1",
            "showcase:far-band-1",
            of(Style::Band, 1),
            STAINED,
            0.85,
        ),
        look(
            "far-band-2",
            "showcase:far-band-2",
            of(Style::Band, 2),
            STAINED,
            0.84,
        ),
        look(
            "far-cage",
            "showcase:far-cage",
            of(Style::Cage, 0),
            STAINED,
            0.71,
        ),
        look(
            "far-cage-blade",
            "showcase:far-cage-blade",
            of(Style::Cage, 1).between(of(Style::Cage, 2)),
            STAINED,
            0.765,
        ),
        look(
            "far-tenement",
            "showcase:far-tenement",
            of(Style::Frame, 0),
            ALLEY,
            0.79,
        ),
    ]
}

/// The family a storey of `plan` belongs to. A frame tower's upper tiers
/// differ by a sill's height and a fin's reach, and so do a cage's, which
/// this far off is one look; their foot has no blade down its bays, which is
/// another. A banded tower's tiers are a ribbon, pairs and single windows.
pub(super) fn look(plan: &Plan) -> Look {
    let [
        frame,
        frame_blade,
        band0,
        band1,
        band2,
        cage,
        cage_blade,
        tenement,
    ] = looks();
    if plan.name == TENEMENT.name {
        return tenement;
    }
    match (plan.style, plan.tier) {
        (Style::Frame, 0) => frame,
        (Style::Frame, _) => frame_blade,
        (Style::Band, 0) => band0,
        (Style::Band, 1) => band1,
        (Style::Band, _) => band2,
        (Style::Cage, 0) => cage,
        (Style::Cage, _) => cage_blade,
    }
}

/// Where the left jamb of the first window of the repeat stands, in metres
/// of UV from the bay's left line.
fn first_jamb(facade: &FarFacade) -> f64 {
    if facade.group == 0 {
        0.0
    } else {
        facade.pier / 2.0
    }
}

impl Look {
    /// A point of the repeat on plain wall, in metres of UV: on a pier where
    /// the facade has piers, on the spandrel under the sill of a ribbon.
    /// Whatever of the far level is not a storey's face or steel (corners,
    /// parapets, roofs, a crown) wears the far facade read at this one point.
    pub(super) fn wall_point(&self) -> [f64; 2] {
        let facade = &self.facade;
        if facade.group == 0 || facade.pier < 0.4 {
            [BAY_UV / 2.0, f64::midpoint(facade.band[0], facade.sill)]
        } else {
            [
                facade.pier / 4.0 + 0.04,
                f64::midpoint(facade.sill, facade.head),
            ]
        }
    }

    /// The middle of the far facade's steel swatch, in metres of UV within
    /// the first window of the repeat, between the swatch's four texels so a
    /// filtered read takes them alone. A topper's steel is read here.
    pub(super) fn steel_point(&self) -> [f64; 2] {
        let [right, up] = ashlar_material::stdlib::FAR_FACADE_STEEL.map(f64::from);
        let texel = [
            BAY_UV * f64::from(CELLS) / f64::from(RESOLUTION),
            STOREY * f64::from(CELLS) / f64::from(RESOLUTION),
        ];
        // The swatch's corner is the texel line at or below `from`; read on
        // the line between its two texels.
        let middle = |from: f64, texel: f64| ((from / texel).floor() + 1.0) * texel;
        [
            middle(first_jamb(&self.facade) + right, texel[0]),
            middle(self.facade.sill + up, texel[1]),
        ]
    }

    /// The lit pattern this family wears: [`LIGHTS`], with the reveal its
    /// windows stand in, the fins between them and the blade down them, so a
    /// face seen at an angle hides as much of each window as the storeys'
    /// jambs, fins and blades do.
    pub(super) fn lights(&self) -> WindowLights {
        #[expect(clippy::cast_possible_truncation, reason = "metres, which f32 holds")]
        let metres = |value: f64| value as f32;
        let facade = &self.facade;
        // A fin is 14 cm across at its tip, at the line between two openings.
        let fins = if facade.fin >= KEPT {
            [metres(facade.fin), metres(facade.pier / 2.0 - 0.07)]
        } else {
            [0.0, 0.0]
        };
        WindowLights {
            depth: metres(facade.glass),
            fins,
            blade: metres(facade.blade),
            ..LIGHTS
        }
    }

    /// The material definition of this family over the library's far facade.
    ///
    /// It draws what the level before it keeps, which is what a viewer sees
    /// at the hand-over: that level drops whatever is thinner than 35 cm
    /// across its middle extent, so the mullions, rails, transoms, steel sills
    /// and a slab edge under that height are not drawn here either.
    pub(super) fn definition(&self, library: &MaterialDefinition) -> MaterialDefinition {
        let facade = &self.facade;
        let kept = |metres: f64| if metres >= KEPT { metres } else { 0.0 };
        let mut definition = library.clone();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "metres and small counts, which f32 holds"
        )]
        let float = |value: f64| ParamValue::Float(value as f32);
        if let Surface::Graph(bake) = &mut definition.surface {
            bake.resolution = RESOLUTION;
            #[expect(clippy::cast_precision_loss, reason = "a count of zero to two")]
            let params = [
                ("bay", float(BAY_UV)),
                ("storey", float(STOREY)),
                ("sill", float(facade.sill)),
                ("head", float(facade.head)),
                ("pier", float(facade.pier)),
                ("group", float(facade.group as f64)),
                ("lights", float(1.0)),
                ("transom", float(0.0)),
                ("frames", float(0.0)),
                ("glass_depth", float(facade.glass)),
                ("band", float(kept(facade.band[0]))),
                ("band_out", float(facade.band[1])),
                ("spandrel", float(facade.spandrel)),
                ("fin", float(facade.fin)),
                ("blade", float(facade.blade)),
                ("steel_sill", float(0.0)),
                ("wall", ParamValue::Color(self.wall)),
            ];
            for (name, value) in params {
                bake.params.insert(name.into(), value);
            }
        }
        // Four windows of the bay and the storey the graph is given, each
        // way, as the graph asks.
        #[expect(clippy::cast_possible_truncation, reason = "metres, which f32 holds")]
        let tile = [BAY_UV, STOREY].map(|metres| (metres * f64::from(CELLS)) as f32);
        definition.tile_metres = tile;
        definition.emissive = [self.glow; 3];
        definition.window_lights = Some(self.lights());
        definition
    }
}

/// The far facade's definitions, one per family, over the library's
/// `library:far-facade`.
pub(crate) fn materials(
    library: &ashlar::MaterialLibrary,
) -> impl Iterator<Item = (String, MaterialDefinition)> + '_ {
    let base = &library.materials["library:far-facade"];
    looks()
        .into_iter()
        .map(move |look| (look.key.to_owned(), look.definition(base)))
}

/// Where a tower's storeys sit in [`LIGHTS`]: its lobby is row `row`, the
/// storey over it the next, and so on up.
#[derive(Clone, Copy, Debug)]
pub(super) struct Tower {
    pub row: i32,
}

impl Tower {
    /// The tower whose lobby is the first row from `row` on that is not dark
    /// end to end, so its lobby is lit as every lobby is.
    pub(super) fn from(row: i32) -> Self {
        let mut row = row;
        while LIGHTS.dark_row(row) {
            row += 1;
        }
        Self { row }
    }

    /// The glazing key each of a storey's three pane slots wears: storey
    /// `storey` counted from the lobby.
    pub(super) fn panes(self, storey: u32) -> [&'static str; 3] {
        let row = self.row + i32::try_from(storey).unwrap_or(0);
        [0, 1, 2].map(|class| GLAZINGS[LIGHTS.glazing(row, class)])
    }

    /// Whether storey `storey` is dark from end to end.
    pub(super) fn dark(self, storey: u32) -> bool {
        LIGHTS.dark_row(self.row + i32::try_from(storey).unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use ashlar_material::bake::{BakeRequest, Planes, rasterise};

    use super::*;

    fn luminance(colour: [f32; 3]) -> f64 {
        f64::from(colour[0]) * 0.2126
            + f64::from(colour[1]) * 0.7152
            + f64::from(colour[2]) * 0.0722
    }

    /// `definition`'s graph rasterised at `resolution`, unencoded.
    fn planes(definition: &MaterialDefinition, resolution: u32) -> Planes {
        let Surface::Graph(bake) = &definition.surface else {
            panic!("a graph surface");
        };
        let graphs = ashlar_material::stdlib::graphs();
        rasterise(&BakeRequest {
            graph: &graphs.graphs[&bake.graph],
            library: &graphs,
            params: &bake.params,
            resolution,
            mips: false,
            threads: NonZeroUsize::new(4),
        })
        .expect("the graph bakes")
        .0
    }

    /// A lit window far off is the colour its pane is nearer: each glazing's
    /// colour is the emissive of the window material it stands for, and every
    /// family is lit by the pattern its storeys are.
    #[test]
    fn the_far_facade_glows_in_the_window_materials_colours() {
        let library = crate::library::dark_city_materials();
        for (key, colour) in GLAZINGS.iter().zip(LIGHTS.glazings) {
            let emissive = library.materials[*key].emissive;
            assert!(
                emissive
                    .iter()
                    .zip(colour)
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "{key}: {emissive:?} against {colour:?}"
            );
        }
        for look in looks() {
            let definition = &library.materials[look.key];
            let lights = definition.window_lights.expect("lit window by window");
            assert_eq!(
                WindowLights {
                    depth: 0.0,
                    fins: [0.0, 0.0],
                    blade: 0.0,
                    ..lights
                },
                LIGHTS,
                "{}",
                look.key
            );
            assert!(lights.depth > 0.2, "{}: glass in a reveal", look.key);
            definition.check(look.key).expect("valid");
            assert!(
                definition
                    .tile_metres
                    .iter()
                    .zip([16.0_f32, 15.2])
                    .all(|(have, want)| (have - want).abs() < 1e-4),
                "{}",
                look.key
            );
        }
    }

    /// A lit far window emits what the office's pane it stands for does: the
    /// office window's room light averaged over a pane, against the far
    /// facade's averaged over its glass and scaled by its `emissive`, within
    /// five per cent for every family.
    #[test]
    #[expect(clippy::cast_precision_loss, reason = "texel counts of a small bake")]
    fn a_lit_far_window_emits_the_light_of_the_pane_it_stands_for() {
        const SIZE: u32 = 256;
        let library = crate::library::dark_city_materials();
        let office = planes(&library.materials["showcase:window-warm"], SIZE);
        let office = office.emissive.expect("the office window glows");
        let mut ratios = Vec::new();
        for look in looks() {
            // The pane from sill to head, under box UVs from the storey's
            // floor over a 3.8 m repeat, all the way across.
            let rows = |from: f64, to: f64| {
                let size = f64::from(SIZE);
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a texel row of a small bake"
                )]
                let row = |v: f64| ((v * size).round().clamp(0.0, size)) as usize;
                row(from)..row(to)
            };
            let width = SIZE as usize;
            let pane = rows(look.facade.sill / STOREY, look.facade.head / STOREY);
            let near: f64 = office[pane.start * width..pane.end * width]
                .iter()
                .map(|e| luminance(*e))
                .sum::<f64>()
                / ((pane.end - pane.start) * width) as f64;
            let definition = &library.materials[look.key];
            let far = planes(definition, SIZE)
                .emissive
                .expect("the far facade glows");
            let glass: Vec<f64> = far
                .iter()
                .map(|e| luminance(*e))
                .filter(|lit| *lit > 0.02)
                .collect();
            let mean = glass.iter().sum::<f64>() / glass.len() as f64;
            let ratio = mean * f64::from(definition.emissive[0]) / near;
            println!(
                "{}: office {near:.3}, far {mean:.3}, ratio {ratio:.3}",
                look.key
            );
            ratios.push((look.key, ratio));
        }
        for (key, ratio) in ratios {
            assert!(
                (ratio - 1.0).abs() < 0.05,
                "{key}: a lit far window emits {ratio:.3} of the office's"
            );
        }
    }

    /// The far facade's wall is the near level's wall at the distance it is
    /// seen from: each colour is its material's bake averaged, within ten per
    /// cent.
    #[test]
    fn the_far_walls_are_the_mean_of_the_walls_they_stand_for() {
        let library = crate::library::dark_city_materials();
        for (key, colour) in [
            ("showcase:stained-concrete", STAINED),
            ("showcase:alley-wall", ALLEY),
        ] {
            let base = planes(&library.materials[key], 256).base_color;
            #[expect(clippy::cast_precision_loss, reason = "a small bake's texel count")]
            let count = base.len() as f64;
            let mean: [f64; 3] = [0, 1, 2]
                .map(|channel| base.iter().map(|c| f64::from(c[channel])).sum::<f64>() / count);
            let tint = library.materials[key].base_color;
            for channel in 0..3 {
                let baked = mean[channel] * f64::from(tint[channel]);
                let drawn = f64::from(colour[channel]);
                assert!(
                    (drawn / baked - 1.0).abs() < 0.1,
                    "{key}: channel {channel} is {drawn} where the bake's mean is {baked:.4}"
                );
            }
        }
    }

    #[test]
    fn the_lights_are_valid_and_every_family_has_a_wall_and_a_steel_point() {
        LIGHTS.check("lights").expect("valid");
        for look in looks() {
            look.lights().check(look.slot).expect("valid");
            let facade = look.facade;
            let in_opening = |[x, y]: [f64; 2]| {
                let jamb = first_jamb(&facade);
                (facade.group == 0 || (jamb..BAY_UV - jamb).contains(&x))
                    && (facade.sill..facade.head).contains(&y)
            };
            let [x, y] = look.wall_point();
            assert!(
                (0.0..BAY_UV).contains(&x) && (0.0..STOREY).contains(&y),
                "{}",
                look.slot
            );
            assert!(
                !in_opening([x, y]),
                "{} reads its wall in an opening",
                look.slot
            );
            let steel = look.steel_point();
            assert!(
                in_opening(steel),
                "{} keeps its steel in a window",
                look.slot
            );
        }
    }

    /// The steel swatch is where [`Look::steel_point`] reads, four texels of
    /// steel round the point and the glass beside it, for every family.
    #[test]
    fn a_topper_reads_steel_at_the_steel_point() {
        let library = crate::library::dark_city_materials();
        for look in looks() {
            let planes = planes(&library.materials[look.key], RESOLUTION);
            let size = RESOLUTION as usize;
            let texel = |[u, v]: [f64; 2]| {
                let tile = [BAY_UV, STOREY].map(|m| m * f64::from(CELLS));
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a texel of the bake"
                )]
                let at = |metres: f64, tile: f64| {
                    (metres / tile * f64::from(RESOLUTION)).round() as usize
                };
                [at(u, tile[0]), at(v, tile[1])]
            };
            let [u, v] = look.steel_point();
            let [x, y] = texel([u, v]);
            // The point is a texel corner: the four texels round it.
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let at = (y - dy) * size + x - dx;
                let colour = planes.base_color[at];
                assert!(
                    colour[1] > 0.5,
                    "{}: {colour:?} at the steel point",
                    look.slot
                );
                assert!(planes.metallic[at] > 0.9, "{}: steel is metal", look.slot);
            }
            let beside = planes.base_color[(y + 2) * size + x];
            assert!(
                beside[1] < 0.2,
                "{}: the swatch runs on: {beside:?}",
                look.slot
            );
        }
    }
}
