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
