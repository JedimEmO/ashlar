//! The game's copy of the settlement's numbers, in `f32`.
//!
//! The game reads no file the content step does not already write, so where
//! the player starts, where the tour stands and how far the world streams are
//! constants here. Each is the twin of one in `integration_content::settlement`,
//! and a test in `tools/web-probe` holds the two equal: change the
//! settlement and this file together.
//!
//! The world frame is the settlement's: metres, `+Y` up, east along `+X` and
//! north along `+Z`, chunk `[cx, cz]` centred at `(64 cx, 64 cz)`.

/// A chunk within this many metres of the player is drawn in full.
pub const LOAD_DISTANCE: f32 = 100.0;
/// A near chunk is let go past this many metres.
pub const UNLOAD_DISTANCE: f32 = 122.0;
/// A chunk within this many metres is drawn at its far levels.
pub const FAR_DISTANCE: f32 = 300.0;

/// World `[x, z]` where the player starts, on the road near the west edge.
pub const SPAWN: [f32; 2] = [-4.0, 64.0];
/// Facing `+X`, east along the road: a yaw of zero looks along `-Z`.
pub const SPAWN_YAW: f32 = -std::f32::consts::FRAC_PI_2;
/// The middle of the bridge.
pub const BRIDGE: [f32; 2] = [128.0, 64.0];
/// The bridge deck's height, metres.
pub const BRIDGE_DECK: f32 = 3.37;
/// The green's lamp, the green's origin.
pub const GREEN: [f32; 2] = [36.0, 82.0];
/// The doorstep of the green's north-east cottage.
pub const GREEN_DOOR: [f32; 2] = [43.043, 86.313];
/// The middle of the timber cottage's plan.
pub const COTTAGE: [f32; 2] = [86.0, 100.0];
/// The doorstep of the timber cottage's front door, which faces `-Z`.
pub const COTTAGE_DOOR: [f32; 2] = [83.5, 93.76];
/// The middle of the keep yard's plan.
pub const KEEP: [f32; 2] = [244.0, 72.0];
/// The doorstep of the keep's gate, which faces west.
pub const KEEP_GATE: [f32; 2] = [240.85, 67.31];

/// The top of the keep's chimney, world `[x, y, z]`: the middle of its cope
/// between the two flues, where its smoke leaves. The keep's smoke is hung
/// here by hand, the worked example of an effect placed without cooked data.
pub const KEEP_CHIMNEY: [f32; 3] = [249.3, 18.227, 66.26];

/// Where the air's chimney stills stand, world `[x, z]`, and the point they
/// look at, world `[x, y, z]`: south of the cottage by the green, looking
/// north up at its two stacks, so the wind, which blows east, leans their
/// smoke across the view.
pub const CHIMNEY_VIEW: ([f32; 2], [f32; 3]) = ([52.0, 58.0], [56.3, 11.0, 76.2]);

/// Where the air's candle still stands upstairs in the stone house's first
/// bedroom, world `[x, z]`, and the candle's flame on the chest by the bed,
/// world `[x, y, z]`.
pub const CANDLE_VIEW: ([f32; 2], [f32; 3]) = ([53.9, 100.0], [52.17, 6.01, 97.71]);

/// Each house's doorstep, 1.2 m out from its street door, in the order
/// `house-baker`, `house-stone`, `house-cottage`, `house-brick`.
pub const HOUSE_DOORS: [[f32; 2]; 4] = [[14.0, 70.1], [55.0, 94.4], [56.0, 71.5], [16.0, 52.25]];

/// A place the tour stands at in or by a house: its name, the feet, the
/// point looked at, and the storey (0 on the ground floor, 1 upstairs).
pub type View = (&'static str, [f32; 2], [f32; 2], u32);

/// The views of the houses and of the green's cottage, by name: from inside
/// each looking out of a window, from outside that window looking in, a room
/// of each kind, a floor the morning sun falls on, a hearth, and three close
/// views of things: a bed, a study desk and a laid table.
pub const HOUSE_VIEWS: [View; 24] = [
    ("baker-door", [14.0, 67.1], [14.0, 75.0], 0),
    ("baker-window-out", [10.28, 76.15], [9.08, 76.15], 0),
    ("baker-window-in", [5.08, 76.15], [9.8, 76.15], 0),
    ("baker-bath", [18.4, 73.5], [17.1, 71.9], 1),
    ("stone-kitchen", [57.15, 98.6], [60.15, 99.6], 0),
    ("stone-bedroom", [53.85, 100.2], [52.85, 103.2], 1),
    ("stone-window-out", [55.47, 102.725], [56.67, 102.725], 0),
    ("stone-window-in", [60.67, 102.725], [55.95, 102.725], 0),
    ("stone-bath", [50.45, 98.9], [51.05, 96.4], 1),
    ("stone-store", [51.25, 98.0], [49.85, 96.6], 0),
    ("cottage-living", [55.875, 76.9], [52.875, 78.3], 0),
    ("cottage-window-out", [56.0, 77.82], [56.0, 79.02], 0),
    ("cottage-window-in", [56.0, 83.02], [56.0, 77.7], 0),
    ("brick-stair", [12.6, 47.35], [12.6, 44.55], 0),
    ("brick-study", [12.25, 48.45], [13.05, 50.45], 1),
    ("brick-window-out", [12.63, 49.301], [11.43, 49.301], 0),
    ("brick-window-in", [7.43, 49.301], [12.85, 49.301], 0),
    ("adobe-inside", [40.865, 87.942], [41.338, 86.414], 0),
    ("adobe-in-night", [42.52, 82.592], [41.338, 86.414], 0),
    ("sun-patch", [12.4, 74.0], [11.3, 72.5], 0),
    ("hearth", [55.75, 100.4], [55.75, 103.6], 0),
    ("stone-bed", [53.55, 101.8], [52.25, 103.13], 1),
    ("brick-desk", [12.82, 49.6], [12.82, 50.55], 1),
    ("baker-table", [12.8, 75.7], [12.8, 77.15], 0),
];

/// The house view called `name`.
#[must_use]
pub fn house_view(name: &str) -> Option<View> {
    HOUSE_VIEWS.into_iter().find(|view| view.0 == name)
}

/// The metropolis's numbers: the twins of `integration_content::metropolis`.
pub mod metropolis {
    /// The carriageways' height, metres: the place's deck.
    pub const ROAD: f32 = 0.0;
    /// The pavements' height over the carriageways, metres.
    pub const KERB: f32 = 0.15;
    /// The grid's pitch: a carriageway and a block.
    pub const PITCH: f32 = 60.0;
    /// The side of a block, kerb to kerb.
    pub const BLOCK: f32 = 48.0;
    /// The width of a carriageway.
    pub const ROAD_WIDTH: f32 = 12.0;
    /// How far in from the kerb the pavements are walked.
    pub const WALK_LINE: f32 = 1.95;
    /// How far over the carriageways a floor people stand on may be: a
    /// kerb, a tram stop's plinth, a lobby's floor.
    pub const RISE: f32 = 0.5;
    /// World `[x, z]` where the player starts: on the pavement at the
    /// district's south-west corner, under the first block's towers.
    pub const SPAWN: [f32; 2] = [12.0, 7.6];
    /// Facing east along the pavement, turned a little to the road so the
    /// street and not the wall fills the first frame.
    pub const SPAWN_YAW: f32 = -std::f32::consts::FRAC_PI_2 + 0.1;
    /// The hour the place is met at: night.
    pub const HOUR: f32 = 21.0;

    /// One still of the metropolis's tour: its name, the feet's world
    /// `[x, z]`, the point looked at, world `[x, y, z]`, the hour, whether
    /// it rains, and whether the lobbies' doors stand open.
    pub type Shot = (&'static str, [f32; 2], [f32; 3], f32, bool, bool);

    /// The metropolis's stills, in the order the tour takes them: the walk
    /// from the spawn in the rain at night, the market and its people, the
    /// landmark, then the same city on a dry night and by day.
    pub const SHOTS: [Shot; 18] = [
        (
            "metropolis-spawn",
            SPAWN,
            [60.0, 2.4, 2.8],
            HOUR,
            true,
            false,
        ),
        (
            "metropolis-street",
            [0.5, 30.0],
            [0.0, 16.0, 180.0],
            HOUR,
            true,
            false,
        ),
        (
            "metropolis-crossing",
            [51.5, 8.3],
            [80.0, 3.0, 8.3],
            HOUR,
            true,
            false,
        ),
        (
            "metropolis-lobby",
            [30.0, 6.0],
            [30.0, 2.2, 12.0],
            HOUR,
            true,
            false,
        ),
        (
            "metropolis-lobby-open",
            [30.0, 6.0],
            [30.0, 2.2, 12.0],
            HOUR,
            true,
            true,
        ),
        (
            "metropolis-lobby-inside",
            [30.0, 12.5],
            [26.0, 1.6, 22.0],
            HOUR,
            true,
            true,
        ),
        (
            "metropolis-shop",
            [106.2, 11.6],
            [109.5, 1.4, 14.2],
            HOUR,
            true,
            true,
        ),
        (
            "metropolis-bar",
            [34.5, 11.2],
            [38.5, 1.3, 17.5],
            HOUR,
            true,
            true,
        ),
        (
            "metropolis-alley",
            [90.0, 11.0],
            [90.0, 4.0, 45.0],
            HOUR,
            true,
            false,
        ),
        (
            "metropolis-market",
            [10.5, 90.0],
            [40.0, 2.2, 90.0],
            HOUR,
            true,
            false,
        ),
        (
            "metropolis-noodle-bar",
            [16.0, 86.6],
            [14.0, 1.5, 83.0],
            HOUR,
            true,
            false,
        ),
        (
            "metropolis-landmark",
            [57.0, 57.0],
            [90.0, 45.0, 90.0],
            HOUR,
            true,
            false,
        ),
        (
            "metropolis-forecourt",
            [90.0, 68.6],
            [90.0, 5.0, 78.0],
            HOUR,
            true,
            false,
        ),
        (
            "metropolis-tenements",
            [30.0, -2.0],
            [30.0, 9.0, 9.0],
            HOUR,
            true,
            false,
        ),
        (
            "metropolis-skyline",
            [176.0, 60.0],
            [90.0, 50.0, 90.0],
            HOUR,
            true,
            false,
        ),
        (
            "metropolis-dry",
            [0.5, 30.0],
            [0.0, 16.0, 180.0],
            23.0,
            false,
            false,
        ),
        (
            "metropolis-day",
            [57.0, 57.0],
            [90.0, 45.0, 90.0],
            14.0,
            false,
            false,
        ),
        (
            "metropolis-day-market",
            [10.5, 90.0],
            [40.0, 2.2, 90.0],
            14.0,
            false,
            false,
        ),
    ];
}

/// The station's numbers, each the twin of one in
/// `integration_content::station`.
///
/// The station frame is the world frame: metres, `+Y` up, `+X` east along
/// the spine and `+Z` north, the finished deck at `y = 0`. One chunk, `[0,
/// 0]`, covers it all.
pub mod station {
    /// The deck's height, metres.
    pub const DECK: f32 = 0.0;
    /// The rib pitch along the spine, metres.
    pub const BAY: f32 = 2.4;
    /// World `[x, z]` where the player starts: in the docking collar, a step
    /// in from the shuttle's hatch, so a walk begins by cycling the airlock.
    pub const SPAWN: [f32; 2] = [-15.6, 0.0];
    /// Facing `+X`, east along the spine at the airlock's outer door.
    pub const SPAWN_YAW: f32 = -std::f32::consts::FRAC_PI_2;
    /// World `[x, z]` just inside the dock, past the airlock's inner door,
    /// facing the same way: where a visit starts that skips the airlock.
    pub const INSIDE: [f32; 2] = [-9.0, 0.0];

    /// How the doors stand for a still: as the content left them, all
    /// shut, or all open.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Doors {
        /// As the recipes left them.
        Recipe,
        /// Every leaf at zero.
        Shut,
        /// Every leaf at its open limit.
        Open,
    }

    /// One still of the station's tour: its name, the feet's world `[x, z]`,
    /// the point looked at, world `[x, y, z]`, the hour, and the doors.
    pub type Shot = (&'static str, [f32; 2], [f32; 3], f32, Doors);

    /// The station's stills, in the order the tour takes them. Hour 10 is
    /// the day shift and 23 the night shift. The first eight are the hab
    /// corridor and the engineer's cabin, the rest stand in rooms and
    /// sections later waves build.
    pub const SHOTS: [Shot; 30] = [
        (
            "station-corridor",
            [0.9, 0.0],
            [14.0, 1.4, 0.0],
            10.0,
            Doors::Recipe,
        ),
        (
            "station-bulkhead",
            [11.6, 0.3],
            [14.0, 1.2, 0.0],
            10.0,
            Doors::Shut,
        ),
        (
            "station-bulkhead-open",
            [11.6, 0.3],
            [14.0, 1.2, 0.0],
            10.0,
            Doors::Open,
        ),
        (
            "station-cabin",
            [1.2, 1.7],
            [1.0, 1.0, 4.4],
            10.0,
            Doors::Open,
        ),
        (
            "station-viewport",
            [1.8, 4.3],
            [1.8, 0.9, 7.0],
            10.0,
            Doors::Recipe,
        ),
        (
            "station-cabin-desk",
            [2.3, 2.5],
            [3.4, 0.9, 3.1],
            10.0,
            Doors::Recipe,
        ),
        (
            "station-corridor-night",
            [0.9, 0.0],
            [14.0, 1.4, 0.0],
            23.0,
            Doors::Recipe,
        ),
        (
            "station-cabin-night",
            [1.2, 1.7],
            [1.0, 1.0, 4.4],
            23.0,
            Doors::Open,
        ),
        (
            "station-cabin-2",
            [6.0, 1.7],
            [4.4, 1.0, 4.4],
            10.0,
            Doors::Open,
        ),
        (
            "station-head",
            [8.4, 1.7],
            [8.4, 1.0, 5.0],
            10.0,
            Doors::Open,
        ),
        (
            "station-stores",
            [10.8, 1.7],
            [13.4, 0.8, 4.6],
            10.0,
            Doors::Open,
        ),
        (
            "station-mess",
            [3.6, -1.6],
            [2.0, 0.8, -6.5],
            10.0,
            Doors::Recipe,
        ),
        (
            "station-galley",
            [7.0, -3.2],
            [12.5, 1.0, -3.6],
            10.0,
            Doors::Recipe,
        ),
        (
            "station-mess-night",
            [3.6, -1.6],
            [2.0, 0.8, -6.5],
            23.0,
            Doors::Recipe,
        ),
        (
            "station-works-corridor",
            [14.9, 0.0],
            [28.0, 1.4, 0.0],
            10.0,
            Doors::Open,
        ),
        (
            "station-hydro",
            [21.0, 1.7],
            [16.0, 1.0, 7.0],
            10.0,
            Doors::Open,
        ),
        (
            "station-hydro-view",
            [21.0, 7.3],
            [21.0, 0.8, 10.0],
            10.0,
            Doors::Recipe,
        ),
        (
            "station-engineering",
            [17.6, -1.7],
            [21.0, 1.6, -5.2],
            10.0,
            Doors::Open,
        ),
        (
            "station-reactor",
            [23.5, -3.0],
            [21.0, 1.8, -5.2],
            23.0,
            Doors::Open,
        ),
        (
            "station-bridge",
            [29.0, 0.0],
            [38.0, 1.2, 0.0],
            10.0,
            Doors::Open,
        ),
        // From inside the horseshoe, over the north-east console's screens,
        // at the dish through the north-east viewport and the planet and the
        // north wing through the north one.
        (
            "station-bridge-view",
            [33.4, 0.9],
            [36.4, 1.29, 6.1],
            10.0,
            Doors::Recipe,
        ),
        (
            "station-dock",
            [-1.0, 0.0],
            [-9.0, 1.0, -2.0],
            10.0,
            Doors::Open,
        ),
        (
            "station-airlock",
            [-11.0, 0.0],
            [-14.0, 1.2, 0.0],
            10.0,
            Doors::Recipe,
        ),
        (
            "station-collar",
            [-14.5, 0.0],
            [-17.0, 1.2, 0.0],
            10.0,
            Doors::Recipe,
        ),
        // From the bridge's north viewport, north-west at the truss arm, its
        // wing and the radiators over the planet.
        (
            "station-exterior",
            [33.0, 4.5],
            [21.6, 3.5, 29.0],
            10.0,
            Doors::Recipe,
        ),
        (
            "station-power-off",
            [21.0, -1.8],
            [21.0, 1.6, -5.2],
            10.0,
            Doors::Open,
        ),
        // The arboretum: from its lobby through the doorway onto the walkway
        // and the garden; on the garden's path at the pool, the fall at the
        // back of it; across the dome from the walkway's east side; and the
        // path again on the night shift, under the grow lamps' blue.
        (
            "station-arboretum-lobby",
            [3.8, -8.3],
            [3.4, -0.4, -22.0],
            10.0,
            Doors::Open,
        ),
        (
            "station-arboretum-fall",
            [2.45, -20.4],
            [2.5, 0.4, -31.0],
            10.0,
            Doors::Recipe,
        ),
        // 13.2 m from the dome's axis on the same bearing as before: 0.6 m
        // from the drum's inner face (13.8 m), clear of the walker's 0.3 m.
        (
            "station-arboretum-dome",
            [13.23, -18.86],
            [0.0, 0.8, -31.0],
            10.0,
            Doors::Recipe,
        ),
        (
            "station-arboretum-night",
            [2.45, -20.4],
            [2.5, 0.4, -31.0],
            23.0,
            Doors::Recipe,
        ),
    ];

    /// The foot of the arboretum's waterfall, where its mist rises: the
    /// content step's `station::garden::FALL_FOOT` in the station's frame, at
    /// the pool's level.
    pub const ARBORETUM_FALL_FOOT: [f32; 3] = [2.6, -2.4, -29.4];

    /// The station's stills with its crew in them, on the first day, at hours the crew's
    /// plan has them there: the mess at lunch, the watch handing over on the bridge, the
    /// botanist at the seed benches with the sample tray, the engineer at a generator's
    /// floor panel, the cook at the galley, the dock hand at the pallet bay with a scanner,
    /// and the night watch at a console.
    pub const CREW_SHOTS: [Shot; 7] = [
        (
            "station-crew-mess",
            [7.6, -1.9],
            [3.8, 1.1, -5.3],
            13.4,
            Doors::Recipe,
        ),
        (
            "station-crew-bridge",
            [29.4, 2.6],
            [32.6, 1.2, -0.4],
            18.55,
            Doors::Recipe,
        ),
        (
            "station-crew-hydro",
            [22.4, 6.3],
            [19.2, 1.0, 7.2],
            11.5,
            Doors::Recipe,
        ),
        (
            "station-crew-engineering",
            [22.6, -2.4],
            [26.4, 0.6, -4.1],
            8.3,
            Doors::Recipe,
        ),
        (
            "station-crew-galley",
            [10.0, -2.1],
            [13.0, 1.1, -3.1],
            11.5,
            Doors::Recipe,
        ),
        (
            "station-crew-dock",
            [-1.2, 1.6],
            [-5.2, 1.0, -0.9],
            11.5,
            Doors::Recipe,
        ),
        (
            "station-crew-night",
            [30.0, -2.6],
            [34.5, 1.1, -1.3],
            23.0,
            Doors::Recipe,
        ),
    ];

    /// One still from outside the station: its name, the free camera's world
    /// `[x, y, z]`, the point looked at, world `[x, y, z]`, and the hour. The
    /// feet stand at [`SPAWN`] on the deck, so the shot waits for the station
    /// as any other.
    pub type Outside = (&'static str, [f32; 3], [f32; 3], f32);

    /// The station's stills from outside: the whole station over the planet
    /// from the south-west, a pass along the south side's tubes in the low
    /// sun, the cabins' floodlit viewports, the dock with the shuttle on its
    /// port in the sun, the bridge's nose and viewports from the north-east
    /// with the watch inside, by day and on the night shift, and a three
    /// quarter view from below the sunlit side. `--film-dolly` moves any of
    /// them; `station-outside-hull` with `--film-dolly 4,0,0` is the pass.
    pub const OUTSIDE_SHOTS: [Outside; 8] = [
        (
            "station-outside-wide",
            [-25.0, 25.0, -45.0],
            [12.0, 2.0, 3.0],
            10.0,
        ),
        (
            "station-outside-hull",
            [-20.0, 1.0, -14.0],
            [40.0, 2.0, -6.0],
            10.0,
        ),
        (
            "station-outside-cabins",
            [4.0, 6.0, 24.0],
            [12.0, 1.5, 4.0],
            10.0,
        ),
        (
            "station-outside-dock",
            [-30.0, 6.0, -14.0],
            [-16.0, 1.0, 0.0],
            10.0,
        ),
        (
            "station-outside-bridge",
            [44.0, 3.5, 13.0],
            [38.0, 1.5, 0.0],
            10.0,
        ),
        (
            "station-outside-bridge-night",
            [44.0, 3.5, 13.0],
            [38.0, 1.5, 0.0],
            23.0,
        ),
        (
            "station-outside-below",
            [-6.0, -16.0, -28.0],
            [14.0, 1.0, 0.0],
            10.0,
        ),
        // The arboretum's dome from the south-west, its garden lit under the
        // glass and the hab's tubes behind it.
        (
            "station-outside-arboretum",
            [-22.0, 10.0, -50.0],
            [2.4, 2.0, -26.4],
            10.0,
        ),
    ];
}
