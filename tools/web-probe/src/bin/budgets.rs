//! Ceilings on what the web demo and the world scenes ship, checked against
//! what the content step and `scene-stats` wrote: per scene and level of
//! detail, the pieces, batches, materials, meshes and triangles a full view of
//! the scene draws; per scene, the cooked file's bytes and, for the demo's
//! scenes, the bytes of the maps it binds in each copy; the gallery's maps and
//! everything the content step wrote; per streamed world, what its worst near
//! and far chunk spawn; and, when they are measured, the content step's time,
//! the WebAssembly module's size and the native frame-time spikes of a walk.
//! The ceilings are `tools/web-probe/budgets.ron`.
//!
//! ```text
//! budgets check <asset-root> [--budgets FILE] [--showcase DIR] [--content BIN [--threads N]]
//!               [--time-advisory] [--wasm PATH] [--chunks FILE] [--native FILE] [--all]
//! budgets propose <asset-root> [--budgets FILE] [--showcase DIR] [--content BIN [--threads N]]
//!               [--wasm PATH] [--chunks FILE] [--native FILE] [--margin PCT]
//!               [--time-margin PCT] [--rebase] [--write]
//! budgets check|propose --only chunk_spawns --chunks FILE [--budgets FILE] [--write] ...
//! budgets check|propose --only native --native FILE [--budgets FILE] [--write] ...
//! ```
//!
//! `--chunks` is a `chunks.ron` that `slice-stats` wrote, given once for each
//! streamed world: the settlement's and the station's. Its figures are
//! counts of what the cooked files say and the plugin spawns (roots, pieces,
//! joints, distinct materials, file bytes), so their ceilings are as tight as
//! the cooked figures'. `--native` is a file of `world-frames` lines; each
//! world's `walk` lines give its worst hitch and its 95th-percentile frame,
//! the median of each over the runs. Those are milliseconds on one machine,
//! so they are checked only when `--native` is given, which CI never does, and
//! their ceilings are generous: the measurement plus 100 %, and the hitch at
//! least 33.3 ms, two frames at 60 Hz.
//!
//! `--only SECTION` measures and checks that one section alone and needs no
//! asset root; `propose --only` rewrites that section of the budgets file and
//! leaves every other line of it as it was.
//!
//! `<asset-root>` is a directory the content step
//! (`cargo run --release -p ashlar-web --features content --example content`)
//! wrote. With `--content BIN` the checker runs that binary into it first, cold
//! (`--no-cache`) on `--threads` threads, and times it; without, the time is
//! not checked, and `--time-advisory` prints it against its ceiling without
//! failing on it. `--showcase` is the `buildings/` directory `scene-stats`
//! wrote for the world scenes the demo does not carry; without it they are not
//! checked. `--wasm` is the module trunk built, or the directory holding it,
//! and `--game-wasm` is the template game's.
//!
//! `check` exits 1 and prints a table of every quantity over its ceiling; when
//! nothing is, it prints each scene's tightest quantity and its headroom, and
//! `--all` prints every quantity. It exits 2 when it cannot measure.
//!
//! `propose` prints a budgets file. A ceiling the measurement passed, or one
//! more than the margin above it, becomes the measurement plus the margin; the
//! others are kept, so a scene that crept up within its ceiling does not get a
//! fresh margin on top. What was not measured this run is carried over.
//! `--rebase` writes every ceiling from the measurement. Each ceiling that
//! moved is listed on stderr. The file goes to stdout, or with `--write` over
//! the budgets file it was merged with.
//!
//! The cooked and map numbers are deterministic, so a ceiling over them is
//! tight: passing one means the scene grew. The time is not, and its ceiling
//! is generous for that reason.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::Instant,
};

use anyhow::{Context, Result, bail, ensure};
use ashlar::{CookedBuilding, MaterialLibrary, Surface};
use ashlar_web::catalog;
use ashlar_web_probe::chunk_work::{ChunkSpawns, ChunksFile};
use serde::{Deserialize, Serialize};

/// The checked-in ceilings.
const DEFAULT_BUDGETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/budgets.ron");

/// The scenes `scene-stats` cooks that the demo does not carry: the villa,
/// the world scenes, terrain and props included, and the two rooms of things.
const SHOWCASE: [&str; 8] = [
    "villa",
    "metropolis-large",
    "river-hamlet",
    "river-kingdom",
    "grove",
    "alpine",
    "things-village",
    "things-scifi",
];

/// The file `run_content` leaves in an asset root while the content step
/// writes it, so a root an interrupted run left behind is still recognised.
const MARKER: &str = ".budgets-content-step";

/// A file's size as it is stored and as it travels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bytes {
    /// Uncompressed.
    raw: u64,
    /// Gzipped at level 9.
    gzip: u64,
}

/// What a set of maps costs: the KTX2 files' bytes, and the bytes their
/// levels take on the GPU.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Maps {
    disk: u64,
    gpu: u64,
}

/// What one level of detail asks the renderer to draw when all of it is in
/// view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Level {
    /// Drawable pieces: one draw each before Bevy batches any.
    pieces: u64,
    /// Distinct pairs of mesh and binding: the draws left if every piece that
    /// shares both were batched.
    batches: u64,
    /// Distinct bindings, a binding with parameters counting as its own
    /// material: the material switches.
    materials: u64,
    /// Distinct meshes.
    meshes: u64,
    /// Every piece's triangles, counted once per piece.
    triangles: u64,
}

/// One scene's figures, measured or allowed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Scene {
    /// The cooked file: `raw` the `.ashlar`, `gzip` the `.ashlar.gz` the demo
    /// downloads (gzipped here for a world scene).
    cooked: Bytes,
    /// The maps the scene binds in the raw copy, which a device without BC
    /// loads. Measured as absent when the copy is missing; not held for a
    /// world scene, whose maps the demo does not ship.
    #[serde(default)]
    maps_raw: Option<Maps>,
    /// The same maps in the block-compressed copy.
    #[serde(default)]
    maps_bc: Option<Maps>,
    /// The same maps in the ASTC copy, which a phone loads.
    #[serde(default)]
    maps_astc: Option<Maps>,
    /// Level zero first.
    levels: Vec<Level>,
}

/// The whole file: every ceiling, or every measurement.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Budgets {
    /// The content step's wall time, cold, in seconds.
    #[serde(default)]
    content_seconds: Option<f64>,
    /// The WebAssembly module as trunk writes it.
    #[serde(default)]
    wasm: Option<Bytes>,
    /// The template game's module as trunk writes it.
    #[serde(default)]
    game_wasm: Option<Bytes>,
    /// Every file the content step wrote, in bytes.
    #[serde(default)]
    assets_bytes: Option<u64>,
    /// The material gallery's maps in the raw copy, every one its library
    /// names: no drawn piece binds them, so no scene holds them.
    #[serde(default)]
    gallery_raw: Option<Maps>,
    /// The gallery's block-compressed copy.
    #[serde(default)]
    gallery_bc: Option<Maps>,
    /// The gallery's ASTC copy.
    #[serde(default)]
    gallery_astc: Option<Maps>,
    /// Per demo scene.
    scenes: BTreeMap<String, Scene>,
    /// Per world scene, from `scene-stats`.
    #[serde(default)]
    showcase: BTreeMap<String, Scene>,
    /// Per streamed world, from `slice-stats`: its worst near and far chunk.
    #[serde(default)]
    chunk_spawns: BTreeMap<String, ChunkSpawns>,
    /// Per streamed world, from `world-frames` walks on one machine.
    #[serde(default)]
    native: BTreeMap<String, Native>,
}

/// The frame-time spikes of one world's walk, in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Native {
    /// The worst frame from a spawn until the scene is quiet again.
    walk_worst_hitch_ms: f64,
    /// The 95th-percentile frame of the walk.
    walk_p95_ms: f64,
}

/// A section `--only` measures and checks alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    ChunkSpawns,
    Native,
}

impl Section {
    fn parse(text: &str) -> Result<Self> {
        Ok(match text {
            "chunk_spawns" => Self::ChunkSpawns,
            "native" => Self::Native,
            other => bail!("--only wants chunk_spawns or native, not {other:?}"),
        })
    }

    /// The field's name in the budgets file.
    const fn field(self) -> &'static str {
        match self {
            Self::ChunkSpawns => "chunk_spawns",
            Self::Native => "native",
        }
    }
}

/// The margin on a native ceiling, in percent.
const NATIVE_MARGIN: f64 = 100.0;

/// The least a native hitch ceiling is: two frames at 60 Hz.
const HITCH_FLOOR_MS: f64 = 33.3;

const HITCH: &str = "walk worst hitch ms";
const P95: &str = "walk p95 ms";

/// Which measurement a row comes from: the rows of a measurement that was not
/// taken this run are not missing, only unchecked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Content,
    Wasm,
    GameWasm,
    Assets,
    Scene,
    Showcase,
    Chunks,
    Native,
}

/// One quantity under a ceiling, by where it is and what it is.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    group: Group,
    scene: String,
    quantity: String,
    value: f64,
}

#[expect(
    clippy::cast_precision_loss,
    reason = "counts and byte sizes far below 2^52"
)]
const fn float(value: u64) -> f64 {
    value as f64
}

const GALLERY: &str = "(gallery)";
const ASSETS: &str = "(all assets)";
const CONTENT: &str = "(content step)";
const WASM: &str = "(wasm)";
const GAME_WASM: &str = "(game wasm)";

impl Budgets {
    /// Every whole-number figure, in a fixed order, with where it is and what
    /// it is: the module, the asset root and the gallery, then each scene's
    /// files and maps and its levels.
    fn leaves_mut(&mut self, visit: &mut dyn FnMut(Group, &str, &str, &mut u64)) {
        fn maps(
            visit: &mut dyn FnMut(Group, &str, &str, &mut u64),
            group: Group,
            scene: &str,
            copy: &str,
            maps: &mut Option<Maps>,
        ) {
            if let Some(maps) = maps {
                visit(
                    group,
                    scene,
                    &format!("{copy} maps disk bytes"),
                    &mut maps.disk,
                );
                visit(
                    group,
                    scene,
                    &format!("{copy} maps gpu bytes"),
                    &mut maps.gpu,
                );
            }
        }
        if let Some(wasm) = &mut self.wasm {
            visit(Group::Wasm, WASM, "raw bytes", &mut wasm.raw);
            visit(Group::Wasm, WASM, "gzip bytes", &mut wasm.gzip);
        }
        if let Some(wasm) = &mut self.game_wasm {
            visit(Group::GameWasm, GAME_WASM, "raw bytes", &mut wasm.raw);
            visit(Group::GameWasm, GAME_WASM, "gzip bytes", &mut wasm.gzip);
        }
        if let Some(bytes) = &mut self.assets_bytes {
            visit(Group::Assets, ASSETS, "disk bytes", bytes);
        }
        maps(visit, Group::Assets, GALLERY, "raw", &mut self.gallery_raw);
        maps(visit, Group::Assets, GALLERY, "bc", &mut self.gallery_bc);
        maps(
            visit,
            Group::Assets,
            GALLERY,
            "astc",
            &mut self.gallery_astc,
        );
        for (group, scenes) in [
            (Group::Scene, &mut self.scenes),
            (Group::Showcase, &mut self.showcase),
        ] {
            for (name, scene) in scenes {
                visit(group, name, "cooked bytes", &mut scene.cooked.raw);
                visit(group, name, "cooked gzip bytes", &mut scene.cooked.gzip);
                maps(visit, group, name, "raw", &mut scene.maps_raw);
                maps(visit, group, name, "bc", &mut scene.maps_bc);
                maps(visit, group, name, "astc", &mut scene.maps_astc);
                for (index, level) in scene.levels.iter_mut().enumerate() {
                    for (quantity, value) in [
                        ("pieces", &mut level.pieces),
                        ("batches", &mut level.batches),
                        ("materials", &mut level.materials),
                        ("meshes", &mut level.meshes),
                        ("triangles", &mut level.triangles),
                    ] {
                        visit(group, name, &format!("level {index} {quantity}"), value);
                    }
                }
            }
        }
        for (name, spawns) in &mut self.chunk_spawns {
            for (ring, work) in [("near", &mut spawns.near), ("far", &mut spawns.far)] {
                for (quantity, value) in work.fields_mut() {
                    visit(
                        Group::Chunks,
                        name,
                        &format!("{ring} chunk {quantity}"),
                        value,
                    );
                }
            }
        }
    }

    /// The native figures, which are not whole numbers.
    fn native_mut(&mut self, visit: &mut dyn FnMut(&str, &str, &mut f64)) {
        for (name, native) in &mut self.native {
            visit(name, HITCH, &mut native.walk_worst_hitch_ms);
            visit(name, P95, &mut native.walk_p95_ms);
        }
    }

    /// Only `section`, everything else left out.
    fn section(&self, section: Section) -> Self {
        let mut out = Self::default();
        match section {
            Section::ChunkSpawns => out.chunk_spawns.clone_from(&self.chunk_spawns),
            Section::Native => out.native.clone_from(&self.native),
        }
        out
    }

    /// Every quantity, the content step's time first.
    fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        if let Some(seconds) = self.content_seconds {
            rows.push(Row {
                group: Group::Content,
                scene: CONTENT.to_owned(),
                quantity: "seconds".to_owned(),
                value: seconds,
            });
        }
        self.clone()
            .leaves_mut(&mut |group, scene, quantity, value| {
                rows.push(Row {
                    group,
                    scene: scene.to_owned(),
                    quantity: quantity.to_owned(),
                    value: float(*value),
                });
            });
        self.clone().native_mut(&mut |scene, quantity, value| {
            rows.push(Row {
                group: Group::Native,
                scene: scene.to_owned(),
                quantity: quantity.to_owned(),
                value: *value,
            });
        });
        rows
    }

    /// The groups this measurement took, so a ceiling in another is not
    /// reported missing. An asset root measures the demo's scenes and its
    /// files together.
    fn measured_groups(&self) -> BTreeSet<Group> {
        let mut groups = BTreeSet::new();
        if self.assets_bytes.is_some() {
            groups.extend([Group::Assets, Group::Scene]);
        }
        if !self.chunk_spawns.is_empty() {
            groups.insert(Group::Chunks);
        }
        if !self.native.is_empty() {
            groups.insert(Group::Native);
        }
        if self.content_seconds.is_some() {
            groups.insert(Group::Content);
        }
        if self.wasm.is_some() {
            groups.insert(Group::Wasm);
        }
        if self.game_wasm.is_some() {
            groups.insert(Group::GameWasm);
        }
        if !self.showcase.is_empty() {
            groups.insert(Group::Showcase);
        }
        groups
    }

    /// Every ceiling the measurement plus `margin` percent, and the time plus
    /// `time_margin` percent, rounded up.
    fn with_margin(&self, margin: f64, time_margin: f64) -> Self {
        // In hundredths of a percent and integers, so 10 % of 100 is 10 and
        // not the 11 that `100.0 * 1.1` rounds up to.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a margin parsed as a non-negative percentage"
        )]
        let basis = (margin * 100.0).round() as u64;
        let mut out = self.clone();
        out.content_seconds = self
            .content_seconds
            .map(|seconds| (seconds * (1.0 + time_margin / 100.0)).ceil());
        out.leaves_mut(&mut |_, _, _, value| {
            *value += (*value * basis).div_ceil(10_000);
        });
        // Up to a tenth of a millisecond, the hitch no lower than its floor.
        out.native_mut(&mut |_, quantity, value| {
            let ceiling = (*value * (1.0 + NATIVE_MARGIN / 100.0) * 10.0).ceil() / 10.0;
            *value = if quantity == HITCH {
                ceiling.max(HITCH_FLOOR_MS)
            } else {
                ceiling
            };
        });
        out
    }
}

/// The budgets `propose` writes: `fresh` (the measurement plus the margin)
/// where the old ceiling was passed or is looser than `fresh`, the old one
/// where it still holds, and the old ones of whatever was not measured. With
/// `rebase`, `fresh` throughout. Also a line for each ceiling that moved.
fn merge(
    fresh: &Budgets,
    old: Option<&Budgets>,
    measured: &Budgets,
    rebase: bool,
) -> (Budgets, Vec<String>) {
    let mut out = fresh.clone();
    let Some(old) = old else {
        return (
            out,
            vec!["no budgets file to keep ceilings from".to_owned()],
        );
    };
    if out.content_seconds.is_none() {
        out.content_seconds = old.content_seconds;
    }
    if out.wasm.is_none() {
        out.wasm = old.wasm;
    }
    if out.game_wasm.is_none() {
        out.game_wasm = old.game_wasm;
    }
    if out.showcase.is_empty() {
        out.showcase.clone_from(&old.showcase);
    }
    // Per world: a run that measured one world keeps the other's ceilings.
    for (world, spawns) in &old.chunk_spawns {
        out.chunk_spawns.entry(world.clone()).or_insert(*spawns);
    }
    for (world, native) in &old.native {
        out.native.entry(world.clone()).or_insert(*native);
    }
    let key = |r: &Row| (r.scene.clone(), r.quantity.clone());
    let before: BTreeMap<_, f64> = old.rows().iter().map(|r| (key(r), r.value)).collect();
    let now: BTreeMap<_, f64> = measured.rows().iter().map(|r| (key(r), r.value)).collect();
    let mut moved = Vec::new();
    let mut settle = |scene: &str, quantity: &str, ceiling: f64| -> f64 {
        let k = (scene.to_owned(), quantity.to_owned());
        let Some(&previous) = before.get(&k) else {
            moved.push(format!(
                "{scene} {quantity}: new, {}",
                shown(Some(ceiling), quantity)
            ));
            return ceiling;
        };
        let held = now.get(&k).is_none_or(|&value| value <= previous);
        let kept = if !rebase && held && previous <= ceiling {
            previous
        } else {
            ceiling
        };
        if (kept - previous).abs() > f64::EPSILON {
            moved.push(format!(
                "{scene} {quantity}: {} -> {}",
                shown(Some(previous), quantity),
                shown(Some(kept), quantity)
            ));
        }
        kept
    };
    if let Some(seconds) = out.content_seconds {
        out.content_seconds = Some(settle(CONTENT, "seconds", seconds));
    }
    out.native_mut(&mut |scene, quantity, value| {
        *value = settle(scene, quantity, *value);
    });
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a ceiling read back from a whole number"
    )]
    out.leaves_mut(&mut |_, scene, quantity, value| {
        *value = settle(scene, quantity, float(*value)).round() as u64;
    });
    let after: BTreeSet<_> = out.rows().iter().map(key).collect();
    for (scene, quantity) in before.keys().filter(|k| !after.contains(*k)) {
        moved.push(format!("{scene} {quantity}: dropped"));
    }
    (out, moved)
}

/// How one quantity stands against its ceiling.
#[derive(Clone, Debug, PartialEq)]
enum Verdict {
    /// Within it, with this share of the ceiling unused.
    Within { headroom: f64 },
    /// Over it.
    Over,
    /// Measured as nothing against a ceiling above nothing: a copy, a file or
    /// a scene's pieces that the content step stopped writing.
    Vanished,
    /// Measured, with no ceiling written for it.
    Unbudgeted,
    /// A ceiling nothing measured: a scene, level or map copy that went
    /// missing.
    Missing,
}

#[derive(Clone, Debug, PartialEq)]
struct Checked {
    scene: String,
    quantity: String,
    measured: Option<f64>,
    ceiling: Option<f64>,
    verdict: Verdict,
}

/// Every measured quantity against its ceiling, and every ceiling against its
/// measurement. The ceilings of a measurement this run did not take (the
/// time, the module, the world scenes) are not checked.
fn compare(measured: &Budgets, ceilings: &Budgets) -> Vec<Checked> {
    let ceiling_rows = ceilings.rows();
    let measured_rows = measured.rows();
    let key = |r: &Row| (r.scene.clone(), r.quantity.clone());
    let allowed: BTreeMap<_, f64> = ceiling_rows.iter().map(|r| (key(r), r.value)).collect();
    let seen: BTreeSet<_> = measured_rows.iter().map(key).collect();
    let mut checked: Vec<Checked> = measured_rows
        .iter()
        .map(|r| {
            let ceiling = allowed.get(&key(r)).copied();
            let verdict = match ceiling {
                None => Verdict::Unbudgeted,
                Some(ceiling) if r.value > ceiling => Verdict::Over,
                // A walk that opened no hitch window measured no hitch, which
                // is a pass, not a file the content step stopped writing.
                Some(ceiling) if r.value == 0.0 && ceiling > 0.0 && r.group != Group::Native => {
                    Verdict::Vanished
                }
                Some(ceiling) => Verdict::Within {
                    headroom: if ceiling > 0.0 {
                        1.0 - r.value / ceiling
                    } else {
                        0.0
                    },
                },
            };
            Checked {
                scene: r.scene.clone(),
                quantity: r.quantity.clone(),
                measured: Some(r.value),
                ceiling,
                verdict,
            }
        })
        .collect();
    let groups = measured.measured_groups();
    for r in &ceiling_rows {
        if !seen.contains(&key(r)) && groups.contains(&r.group) {
            checked.push(Checked {
                scene: r.scene.clone(),
                quantity: r.quantity.clone(),
                measured: None,
                ceiling: Some(r.value),
                verdict: Verdict::Missing,
            });
        }
    }
    checked
}

fn failed(checked: &Checked) -> bool {
    !matches!(checked.verdict, Verdict::Within { .. })
}

/// Whether a quantity is a time, whose ceiling is generous on purpose.
fn is_timed(quantity: &str) -> bool {
    quantity == "seconds" || quantity.ends_with(" ms")
}

/// A number as the table prints it: whole numbers with thousands separated,
/// seconds and milliseconds to one decimal.
fn shown(value: Option<f64>, quantity: &str) -> String {
    let Some(value) = value else {
        return "-".to_owned();
    };
    if is_timed(quantity) {
        return format!("{value:.1}");
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a count or a byte size, printed"
    )]
    let digits = (value.round() as u64).to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn status(checked: &Checked) -> String {
    match &checked.verdict {
        Verdict::Within { headroom } => format!("{:.1}% headroom", headroom * 100.0),
        Verdict::Over => match (checked.measured, checked.ceiling) {
            (Some(measured), Some(ceiling)) if ceiling > 0.0 => {
                format!("OVER by {:.1}%", (measured / ceiling - 1.0) * 100.0)
            }
            _ => "OVER".to_owned(),
        },
        Verdict::Vanished => "NOTHING: was it written?".to_owned(),
        Verdict::Unbudgeted => "no ceiling: add one".to_owned(),
        Verdict::Missing => "not measured: scene, level or copy missing".to_owned(),
    }
}

/// The rows as an aligned, plain-text table.
fn table(rows: &[&Checked]) -> String {
    let header = ["scene", "quantity", "measured", "ceiling", "status"];
    let cells: Vec<[String; 5]> = rows
        .iter()
        .map(|c| {
            [
                c.scene.clone(),
                c.quantity.clone(),
                shown(c.measured, &c.quantity),
                shown(c.ceiling, &c.quantity),
                status(c),
            ]
        })
        .collect();
    let mut widths = header.map(str::len);
    for row in &cells {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.len());
        }
    }
    let mut out = String::new();
    let line = |out: &mut String, row: [&str; 5]| {
        let _ = writeln!(
            out,
            "{:<w0$}  {:<w1$}  {:>w2$}  {:>w3$}  {}",
            row[0],
            row[1],
            row[2],
            row[3],
            row[4],
            w0 = widths[0],
            w1 = widths[1],
            w2 = widths[2],
            w3 = widths[3],
        );
    };
    line(&mut out, header);
    let rule = widths.map(|w| "-".repeat(w));
    line(
        &mut out,
        [&rule[0], &rule[1], &rule[2], &rule[3], &"-".repeat(14)],
    );
    for row in &cells {
        line(&mut out, [&row[0], &row[1], &row[2], &row[3], &row[4]]);
    }
    out
}

/// What `check` prints, and whether it passed.
fn report(checked: &[Checked], all: bool, slack: f64) -> (String, bool) {
    let over: Vec<&Checked> = checked.iter().filter(|c| failed(c)).collect();
    let mut out = String::new();
    if !over.is_empty() {
        let _ = writeln!(
            out,
            "{} of {} quantities are over budget, missing or unbudgeted:\n",
            over.len(),
            checked.len()
        );
        out += &table(&over);
        out += "\nA change meant to cost this much rewrites tools/web-probe/budgets.ron \
                with `budgets propose` and says why in its commit.\n";
        return (out, false);
    }
    if all {
        out += &table(&checked.iter().collect::<Vec<_>>());
    } else {
        // Each scene's tightest quantity.
        let mut tightest: BTreeMap<&str, &Checked> = BTreeMap::new();
        for c in checked {
            let Verdict::Within { headroom } = c.verdict else {
                continue;
            };
            let entry = tightest.entry(&c.scene).or_insert(c);
            if let Verdict::Within { headroom: best } = entry.verdict
                && headroom < best
            {
                *entry = c;
            }
        }
        let _ = writeln!(
            out,
            "all {} quantities within budget; each scene's tightest:\n",
            checked.len()
        );
        out += &table(&tightest.into_values().collect::<Vec<_>>());
    }
    let loose: Vec<String> = checked
        .iter()
        .filter_map(|c| match c.verdict {
            Verdict::Within { headroom } if headroom > slack && !is_timed(&c.quantity) => {
                Some(format!(
                    "  {} {}: {:.0}% headroom",
                    c.scene,
                    c.quantity,
                    headroom * 100.0
                ))
            }
            _ => None,
        })
        .collect();
    if !loose.is_empty() {
        let _ = writeln!(
            out,
            "\n{} ceilings sit more than {:.0}% above their measurement, and can come down \
             (`budgets propose`):",
            loose.len(),
            slack * 100.0
        );
        for line in loose {
            let _ = writeln!(out, "{line}");
        }
    }
    (out, true)
}

/// GPU bytes and file bytes of one KTX2 file, from its level index: each
/// level's uncompressed length is what that level takes on the GPU.
fn ktx2(path: &Path) -> Result<Maps> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let at = |offset: usize, len: usize| -> Result<&[u8]> {
        bytes
            .get(offset..offset + len)
            .with_context(|| format!("{} ends inside its header", path.display()))
    };
    ensure!(
        at(0, 12)? == b"\xABKTX 20\xBB\r\n\x1A\n",
        "{} is not a KTX2 file",
        path.display()
    );
    let levels = u32::from_le_bytes(at(40, 4)?.try_into()?).max(1);
    let mut gpu = 0;
    for level in 0..usize::try_from(levels)? {
        gpu += u64::from_le_bytes(at(80 + level * 24 + 16, 8)?.try_into()?);
    }
    Ok(Maps {
        disk: bytes.len() as u64,
        gpu,
    })
}

fn gzip_len(bytes: &[u8]) -> Result<u64> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(bytes)?;
    Ok(encoder.finish()?.len() as u64)
}

/// The maps `keys` bind in one copy of the library, each file counted once;
/// every material's when `keys` is `None`. `None` when the copy is not there.
fn maps(
    root: &Path,
    library: Option<&MaterialLibrary>,
    keys: Option<&BTreeSet<String>>,
) -> Result<Option<Maps>> {
    let Some(library) = library else {
        return Ok(None);
    };
    let mut paths = BTreeSet::new();
    let all: BTreeSet<String>;
    let keys = if let Some(keys) = keys {
        keys
    } else {
        all = library.materials.keys().cloned().collect();
        &all
    };
    for key in keys {
        let definition = library
            .materials
            .get(key)
            .with_context(|| format!("the library names no material {key:?}"))?;
        if let Surface::Files {
            base_color,
            normal,
            orm,
            height,
            emissive,
            ..
        } = &definition.surface
        {
            paths.extend(
                [base_color, normal, orm, height, emissive]
                    .into_iter()
                    .flatten()
                    .cloned(),
            );
        }
    }
    let mut total = Maps::default();
    for path in paths {
        let cost = ktx2(&root.join(&path))?;
        total.disk += cost.disk;
        total.gpu += cost.gpu;
    }
    Ok(Some(total))
}

fn library(root: &Path, path: &str) -> Result<Option<MaterialLibrary>> {
    let path = root.join(path);
    if !path.exists() {
        return Ok(None);
    }
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    Ok(Some(
        ron::from_str(&text).with_context(|| format!("parsing {}", path.display()))?,
    ))
}

/// One cooked file's figures per level, and the material keys its pieces
/// bind.
fn levels(bytes: &[u8], path: &str) -> Result<(Vec<Level>, BTreeSet<String>)> {
    let cooked = CookedBuilding::read(bytes).with_context(|| format!("reading {path}"))?;
    let binding_index = |binding: &ashlar::Binding| {
        cooked
            .bindings
            .iter()
            .position(|each| std::ptr::eq(each, binding))
            .unwrap_or(usize::MAX)
    };
    let mut keys = BTreeSet::new();
    let mut levels = Vec::new();
    for level in 0..cooked.levels.len() {
        let mut figures = Level::default();
        let mut batches = BTreeSet::new();
        let mut materials = BTreeSet::new();
        let mut meshes = BTreeSet::new();
        for piece in cooked.pieces(level) {
            figures.pieces += 1;
            let binding = binding_index(piece.binding);
            batches.insert((piece.mesh, binding));
            materials.insert(binding);
            meshes.insert(piece.mesh);
            keys.insert(piece.binding.material.clone());
            figures.triangles += cooked
                .meshes
                .get(piece.mesh as usize)
                .map_or(0, |mesh| mesh.indices.len() as u64 / 3);
        }
        figures.batches = batches.len() as u64;
        figures.materials = materials.len() as u64;
        figures.meshes = meshes.len() as u64;
        levels.push(figures);
    }
    Ok((levels, keys))
}

/// One demo scene's figures from its gzipped cooked file and the maps it
/// binds.
fn scene(
    root: &Path,
    path: &str,
    raw_maps: Option<&MaterialLibrary>,
    bc_maps: Option<&MaterialLibrary>,
    astc_maps: Option<&MaterialLibrary>,
) -> Result<Scene> {
    let gzipped = std::fs::read(root.join(path)).with_context(|| format!("reading {path}"))?;
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(gzipped.as_slice())
        .read_to_end(&mut bytes)
        .with_context(|| format!("inflating {path}"))?;
    let (levels, keys) = levels(&bytes, path)?;
    Ok(Scene {
        cooked: Bytes {
            raw: bytes.len() as u64,
            gzip: gzipped.len() as u64,
        },
        maps_raw: maps(root, raw_maps, Some(&keys))?,
        maps_bc: maps(root, bc_maps, Some(&keys))?,
        maps_astc: maps(root, astc_maps, Some(&keys))?,
        levels,
    })
}

/// One world scene's figures from the `.ashlar` `scene-stats` wrote.
fn showcase_scene(directory: &Path, name: &str) -> Result<Scene> {
    let path = directory.join(format!("{name}.ashlar"));
    let bytes = std::fs::read(&path).with_context(|| {
        format!(
            "reading {}; run `scene-stats` for the world scenes first",
            path.display()
        )
    })?;
    let (levels, _) = levels(&bytes, &path.display().to_string())?;
    Ok(Scene {
        cooked: Bytes {
            raw: bytes.len() as u64,
            gzip: gzip_len(&bytes)?,
        },
        maps_raw: None,
        maps_bc: None,
        maps_astc: None,
        levels,
    })
}

/// The bytes of every file under `root`, the marker aside.
fn tree_bytes(root: &Path) -> Result<u64> {
    let mut total = 0;
    for entry in std::fs::read_dir(root).with_context(|| format!("listing {}", root.display()))? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            total += tree_bytes(&entry.path())?;
        } else if entry.file_name() != MARKER {
            total += entry.metadata()?.len();
        }
    }
    Ok(total)
}

/// The module trunk wrote: `path` itself, or the one `*_bg.wasm` in it.
fn wasm(path: &Path) -> Result<Bytes> {
    let file = if path.is_dir() {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(path)? {
            let entry = entry?.path();
            if entry.extension().is_some_and(|ext| ext == "wasm") {
                found.push(entry);
            }
        }
        ensure!(
            found.len() == 1,
            "{} holds {} .wasm files, not one",
            path.display(),
            found.len()
        );
        found.remove(0)
    } else {
        path.to_owned()
    };
    let bytes = std::fs::read(&file).with_context(|| format!("reading {}", file.display()))?;
    Ok(Bytes {
        raw: bytes.len() as u64,
        gzip: gzip_len(&bytes)?,
    })
}

/// The chunk figures `slice-stats` wrote, under the world they name.
fn read_chunks(path: &Path) -> Result<BTreeMap<String, ChunkSpawns>> {
    let text = std::fs::read_to_string(path).with_context(|| {
        format!(
            "reading {}; run `slice-stats` for the settlement first",
            path.display()
        )
    })?;
    let file: ChunksFile =
        ron::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    ensure!(file.chunks > 0, "{} counts no chunks", path.display());
    Ok(BTreeMap::from([(
        file.world,
        ChunkSpawns {
            near: file.near,
            far: file.far,
        },
    )]))
}

/// The number after `"key":` in a `world-frames` line; `None` when the key
/// is missing or its value is `null`.
fn json_number(line: &str, key: &str) -> Option<f64> {
    let at = line.find(&format!("\"{key}\":"))? + key.len() + 3;
    let rest = &line[at..];
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | 'e' | 'E' | '+')))
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// The string after `"key":` in a `world-frames` line.
fn json_string<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let at = line.find(&format!("\"{key}\":\""))? + key.len() + 4;
    let rest = &line[at..];
    Some(&rest[..rest.find('"')?])
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    if values.len().is_multiple_of(2) {
        f64::midpoint(values[middle - 1], values[middle])
    } else {
        values[middle]
    }
}

/// Each world's walk spikes from `world-frames` lines: the median over its
/// `walk` lines of the worst hitch and of the 95th-percentile frame. A walk
/// that opened no hitch window counts its worst hitch as nothing.
fn read_native(text: &str) -> Result<BTreeMap<String, Native>> {
    let mut runs: BTreeMap<String, (Vec<f64>, Vec<f64>)> = BTreeMap::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        if json_string(line, "segment") != Some("walk") {
            continue;
        }
        let scene = json_string(line, "scene").context("a walk line names no scene")?;
        let p95 = json_number(line, "p95_ms").context("a walk line has no p95_ms")?;
        let hitch = json_number(line, "worst_hitch_ms").unwrap_or(0.0);
        let entry = runs.entry(scene.to_owned()).or_default();
        entry.0.push(hitch);
        entry.1.push(p95);
    }
    ensure!(
        !runs.is_empty(),
        "no walk lines: run `world-frames --segments walk`"
    );
    Ok(runs
        .into_iter()
        .map(|(scene, (mut hitches, mut p95s))| {
            (
                scene,
                Native {
                    walk_worst_hitch_ms: median(&mut hitches),
                    walk_p95_ms: median(&mut p95s),
                },
            )
        })
        .collect())
}

/// Run the content step into `root`, cold, and time it. A root is replaced
/// only when it is a content step's output, finished or interrupted, or
/// empty.
fn run_content(binary: &Path, root: &Path, threads: usize) -> Result<f64> {
    if root.exists() {
        ensure!(
            root.join("formats.ron").exists()
                || root.join(MARKER).exists()
                || std::fs::read_dir(root)?.next().is_none(),
            "{} exists and is not a content step's output; refusing to replace it",
            root.display()
        );
        std::fs::remove_dir_all(root)?;
    }
    std::fs::create_dir_all(root)?;
    std::fs::write(
        root.join(MARKER),
        "a content step that `budgets` started is writing here\n",
    )?;
    eprintln!(
        "running {} into {} on {threads} threads, no cache",
        binary.display(),
        root.display()
    );
    let started = Instant::now();
    let status = Command::new(binary)
        .arg(root)
        .args(["--threads", &threads.to_string(), "--no-cache"])
        .status()
        .with_context(|| format!("starting {}", binary.display()))?;
    let seconds = started.elapsed().as_secs_f64();
    ensure!(status.success(), "the content step failed: {status}");
    std::fs::remove_file(root.join(MARKER))?;
    eprintln!("content step: {seconds:.1} s");
    Ok(seconds)
}

/// Every figure the asset root, the world scenes, the module and the timing
/// give.
fn measure(
    root: &Path,
    showcase: Option<&Path>,
    content_seconds: Option<f64>,
    module: Option<&Path>,
) -> Result<Budgets> {
    ensure!(
        !root.join(MARKER).exists(),
        "{} holds the output of a content step that did not finish; run it again",
        root.display()
    );
    let raw_maps = library(root, catalog::SCENE_LIBRARY)?;
    let bc_maps = library(root, catalog::SCENE_LIBRARY_BC)?;
    let astc_maps = library(root, catalog::SCENE_LIBRARY_ASTC)?;
    ensure!(
        raw_maps.is_some(),
        "{} has no {}; is it a content step's output?",
        root.display(),
        catalog::SCENE_LIBRARY
    );
    let mut scenes = BTreeMap::new();
    for demo in &catalog::SCENES {
        scenes.insert(
            demo.name.to_owned(),
            scene(
                root,
                &demo.path(),
                raw_maps.as_ref(),
                bc_maps.as_ref(),
                astc_maps.as_ref(),
            )?,
        );
    }
    let mut world = BTreeMap::new();
    if let Some(directory) = showcase {
        for name in SHOWCASE {
            world.insert(name.to_owned(), showcase_scene(directory, name)?);
        }
    }
    Ok(Budgets {
        content_seconds,
        wasm: module.map(wasm).transpose()?,
        game_wasm: None,
        assets_bytes: Some(tree_bytes(root)?),
        chunk_spawns: BTreeMap::new(),
        native: BTreeMap::new(),
        gallery_raw: maps(
            root,
            library(root, catalog::GALLERY_LIBRARY)?.as_ref(),
            None,
        )?,
        gallery_bc: maps(
            root,
            library(root, catalog::GALLERY_LIBRARY_BC)?.as_ref(),
            None,
        )?,
        gallery_astc: maps(
            root,
            library(root, catalog::GALLERY_LIBRARY_ASTC)?.as_ref(),
            None,
        )?,
        scenes,
        showcase: world,
    })
}

fn maps_line(out: &mut String, indent: &str, field: &str, maps: Option<Maps>) {
    if let Some(maps) = maps {
        let _ = writeln!(
            out,
            "{indent}{field}: (disk: {}, gpu: {}),",
            maps.disk, maps.gpu
        );
    }
}

fn scenes_block(out: &mut String, field: &str, scenes: &BTreeMap<String, Scene>) {
    let _ = writeln!(out, "    {field}: {{");
    for (name, scene) in scenes {
        let _ = writeln!(out, "        {name:?}: (");
        let _ = writeln!(
            out,
            "            cooked: (raw: {}, gzip: {}),",
            scene.cooked.raw, scene.cooked.gzip
        );
        maps_line(out, "            ", "maps_raw", scene.maps_raw);
        maps_line(out, "            ", "maps_bc", scene.maps_bc);
        maps_line(out, "            ", "maps_astc", scene.maps_astc);
        *out += "            levels: [\n";
        for level in &scene.levels {
            let _ = writeln!(
                out,
                "                (pieces: {}, batches: {}, materials: {}, meshes: {}, \
                 triangles: {}),",
                level.pieces, level.batches, level.materials, level.meshes, level.triangles
            );
        }
        *out += "            ],\n        ),\n";
    }
    *out += "    },\n";
}

/// What `propose` wrote the file with, for its header.
struct Provenance {
    margin: f64,
    time_margin: f64,
    /// The threads the content step ran on, when this run timed it.
    timed_on: Option<usize>,
}

/// A budgets file: the header that says where the numbers came from, then
/// the ceilings, one level of detail to a line.
fn proposal(ceilings: &Budgets, provenance: &Provenance) -> String {
    let Provenance {
        margin,
        time_margin,
        timed_on,
    } = provenance;
    let mut out = format!(
        "// Ceilings on what the web demo and the world scenes ship, checked by\n\
         // `just budgets` (tools/web-probe/src/bin/budgets.rs says what each figure\n\
         // counts). Written by `budgets propose`: a ceiling is the measurement plus\n\
         // {margin}%, or an older, tighter ceiling the measurement still keeps under.\n"
    );
    if let Some(threads) = timed_on {
        let _ = writeln!(
            out,
            "// The content step's time is plus {time_margin}%, measured cold on {threads} threads."
        );
    }
    out += "#![enable(implicit_some)]\n(\n";
    if let Some(seconds) = ceilings.content_seconds {
        let _ = writeln!(out, "    content_seconds: {seconds:.1},");
    }
    if let Some(wasm) = ceilings.wasm {
        let _ = writeln!(out, "    wasm: (raw: {}, gzip: {}),", wasm.raw, wasm.gzip);
    }
    if let Some(wasm) = ceilings.game_wasm {
        let _ = writeln!(
            out,
            "    game_wasm: (raw: {}, gzip: {}),",
            wasm.raw, wasm.gzip
        );
    }
    if let Some(bytes) = ceilings.assets_bytes {
        let _ = writeln!(out, "    assets_bytes: {bytes},");
    }
    maps_line(&mut out, "    ", "gallery_raw", ceilings.gallery_raw);
    maps_line(&mut out, "    ", "gallery_bc", ceilings.gallery_bc);
    maps_line(&mut out, "    ", "gallery_astc", ceilings.gallery_astc);
    scenes_block(&mut out, "scenes", &ceilings.scenes);
    if !ceilings.showcase.is_empty() {
        scenes_block(&mut out, "showcase", &ceilings.showcase);
    }
    for section in [Section::ChunkSpawns, Section::Native] {
        out += &section_block(ceilings, section);
    }
    out + ")\n"
}

/// One of the sections `--only` rewrites, with the comment that opens it;
/// nothing when it is empty.
fn section_block(ceilings: &Budgets, section: Section) -> String {
    let mut out = String::new();
    match section {
        Section::ChunkSpawns if !ceilings.chunk_spawns.is_empty() => {
            out += "    // What the worst near and far chunk of each streamed world spawn, from\n\
                    \x20   // `slice-stats`: counts and bytes, as tight as the cooked figures.\n\
                    \x20   chunk_spawns: {\n";
            for (name, spawns) in &ceilings.chunk_spawns {
                let _ = writeln!(out, "        {name:?}: (");
                let _ = writeln!(out, "            near: {},", spawns.near.ron());
                let _ = writeln!(out, "            far: {},", spawns.far.ron());
                out += "        ),\n";
            }
            out += "    },\n";
        }
        Section::Native if !ceilings.native.is_empty() => {
            let _ = writeln!(
                out,
                "    // Native walk spikes on one workstation, from `just spikes`: plus\n\
                 \x20   // {NATIVE_MARGIN}%, the hitch at least {HITCH_FLOOR_MS} ms. CI does not check them.\n\
                 \x20   native: {{"
            );
            for (name, native) in &ceilings.native {
                let _ = writeln!(
                    out,
                    "        {name:?}: (walk_worst_hitch_ms: {:.1}, walk_p95_ms: {:.1}),",
                    native.walk_worst_hitch_ms, native.walk_p95_ms
                );
            }
            out += "    },\n";
        }
        _ => {}
    }
    out
}

/// `text`, a budgets file `propose` wrote, with `section`'s block replaced by
/// the one `ceilings` give and every other line as it was. The result must
/// read back as `ceilings`, or this refuses it.
fn splice(text: &str, section: Section, ceilings: &Budgets) -> Result<String> {
    let mut lines: Vec<&str> = text.lines().collect();
    let opening = format!("    {}: {{", section.field());
    if let Some(start) = lines.iter().position(|line| *line == opening) {
        let end = start
            + lines[start..]
                .iter()
                .position(|line| *line == "    },")
                .with_context(|| format!("the {} section never closes", section.field()))?;
        let mut first = start;
        while first > 0 && lines[first - 1].starts_with("    //") {
            first -= 1;
        }
        lines.drain(first..=end);
    }
    let close = lines
        .iter()
        .rposition(|line| *line == ")")
        .context("the budgets file does not end with `)`")?;
    let block = section_block(ceilings, section);
    let mut out = String::new();
    for line in &lines[..close] {
        out += line;
        out += "\n";
    }
    out += &block;
    for line in &lines[close..] {
        out += line;
        out += "\n";
    }
    let read: Budgets = ron::from_str(&out).context("the spliced budgets file does not parse")?;
    ensure!(
        read == *ceilings,
        "the spliced budgets file does not read back as the ceilings it was given"
    );
    Ok(out)
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "one field per command-line switch"
)]
struct Options {
    command: String,
    /// `None` only with `--only`.
    root: Option<PathBuf>,
    budgets: PathBuf,
    showcase: Option<PathBuf>,
    content: Option<PathBuf>,
    threads: usize,
    time_advisory: bool,
    wasm: Option<PathBuf>,
    game_wasm: Option<PathBuf>,
    /// One `chunks.ron` a world; `--chunks` given once for each.
    chunks: Vec<PathBuf>,
    native: Option<PathBuf>,
    only: Option<Section>,
    all: bool,
    rebase: bool,
    write: bool,
    margin: f64,
    time_margin: f64,
    slack: f64,
}

const USAGE: &str = "usage: budgets check|propose <asset-root> [--budgets FILE] [--showcase DIR] \
                     [--content BIN] [--threads N] [--time-advisory] [--wasm PATH] \
                     [--chunks FILE] [--native FILE] [--all] [--margin PCT] [--time-margin PCT] \
                     [--slack PCT] [--rebase] [--write]\n       \
                     budgets check|propose --only chunk_spawns|native [--chunks FILE] \
                     [--native FILE] [--budgets FILE] [--all] [--rebase] [--write]";

fn number<T: std::str::FromStr>(name: &str, value: &str) -> Result<T>
where
    T::Err: std::error::Error + Send + Sync + 'static,
{
    value
        .parse()
        .with_context(|| format!("{name} wants a number, not {value:?}"))
}

fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Options> {
    let mut arguments = arguments.into_iter();
    let command = arguments.next().context(USAGE)?;
    ensure!(
        command == "check" || command == "propose",
        "unknown command {command:?}\n{USAGE}"
    );
    let mut options = Options {
        command,
        root: None,
        budgets: PathBuf::from(DEFAULT_BUDGETS),
        showcase: None,
        content: None,
        threads: 3,
        time_advisory: false,
        wasm: None,
        game_wasm: None,
        chunks: Vec::new(),
        native: None,
        only: None,
        all: false,
        rebase: false,
        write: false,
        margin: 10.0,
        time_margin: 100.0,
        slack: 0.25,
    };
    let mut root = None;
    while let Some(argument) = arguments.next() {
        let mut value = |name: &str| {
            arguments
                .next()
                .with_context(|| format!("{name} wants a value\n{USAGE}"))
        };
        match argument.as_str() {
            "--budgets" => options.budgets = value("--budgets")?.into(),
            "--showcase" => options.showcase = Some(value("--showcase")?.into()),
            "--content" => options.content = Some(value("--content")?.into()),
            "--threads" => options.threads = number("--threads", &value("--threads")?)?,
            "--wasm" => options.wasm = Some(value("--wasm")?.into()),
            "--game-wasm" => options.game_wasm = Some(value("--game-wasm")?.into()),
            "--chunks" => options.chunks.push(value("--chunks")?.into()),
            "--native" => options.native = Some(value("--native")?.into()),
            "--only" => options.only = Some(Section::parse(&value("--only")?)?),
            "--margin" => options.margin = number("--margin", &value("--margin")?)?,
            "--time-margin" => {
                options.time_margin = number("--time-margin", &value("--time-margin")?)?;
            }
            "--slack" => options.slack = number::<f64>("--slack", &value("--slack")?)? / 100.0,
            "--time-advisory" => options.time_advisory = true,
            "--all" => options.all = true,
            "--rebase" => options.rebase = true,
            "--write" => options.write = true,
            flag if flag.starts_with("--") => bail!("unknown option {flag}\n{USAGE}"),
            path => {
                ensure!(root.is_none(), "one asset root, not two\n{USAGE}");
                root = Some(PathBuf::from(path));
            }
        }
    }
    match options.only {
        None => options.root = Some(root.context(USAGE)?),
        Some(section) => {
            ensure!(
                root.is_none()
                    && options.content.is_none()
                    && options.showcase.is_none()
                    && options.wasm.is_none()
                    && options.game_wasm.is_none(),
                "--only {} measures that section alone: no asset root, --content, --showcase \
                 or --wasm",
                section.field()
            );
            let (wanted, other) = match section {
                Section::ChunkSpawns => (!options.chunks.is_empty(), options.native.is_some()),
                Section::Native => (options.native.is_some(), !options.chunks.is_empty()),
            };
            ensure!(
                wanted && !other,
                "--only {} wants {} and nothing else to measure",
                section.field(),
                match section {
                    Section::ChunkSpawns => "--chunks",
                    Section::Native => "--native",
                }
            );
        }
    }
    ensure!(options.threads > 0, "--threads wants at least one");
    ensure!(
        options.margin >= 0.0 && options.time_margin >= 0.0,
        "a margin is a percentage of zero or more"
    );
    Ok(options)
}

fn read_budgets(path: &Path) -> Result<Budgets> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    ron::from_str(&text).with_context(|| format!("parsing {}", path.display()))
}

/// Everything this run measures: the asset root and what rides with it
/// unless `--only` names one section, then the chunk and native files.
fn measure_all(options: &Options) -> Result<(Budgets, Option<f64>)> {
    let mut seconds = None;
    let mut measured = Budgets::default();
    if let Some(root) = &options.root {
        seconds = options
            .content
            .as_deref()
            .map(|binary| run_content(binary, root, options.threads))
            .transpose()?;
        measured = measure(
            root,
            options.showcase.as_deref(),
            seconds,
            options.wasm.as_deref(),
        )?;
    }
    if let Some(path) = &options.game_wasm {
        measured.game_wasm = Some(wasm(path)?);
    }
    for path in &options.chunks {
        for (world, spawns) in read_chunks(path)? {
            ensure!(
                measured
                    .chunk_spawns
                    .insert(world.clone(), spawns)
                    .is_none(),
                "two --chunks files measure {world}"
            );
        }
    }
    if let Some(path) = &options.native {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading {}; run `just spikes` first", path.display()))?;
        measured.native =
            read_native(&text).with_context(|| format!("reading {}", path.display()))?;
    }
    Ok((measured, seconds))
}

/// The proposal for one section: the old file with that section's ceilings
/// merged from the measurement, and the lines that moved.
fn propose_section(
    old: &Budgets,
    measured: &Budgets,
    section: Section,
    (margin, rebase): (f64, bool),
) -> (Budgets, Vec<String>) {
    let measured = measured.section(section);
    let fresh = measured.with_margin(margin, 0.0);
    let (merged, moved) = merge(&fresh, Some(&old.section(section)), &measured, rebase);
    let mut ceilings = old.clone();
    match section {
        Section::ChunkSpawns => ceilings.chunk_spawns = merged.chunk_spawns,
        Section::Native => ceilings.native = merged.native,
    }
    (ceilings, moved)
}

fn run() -> Result<bool> {
    let options = parse(std::env::args().skip(1))?;
    let (measured, seconds) = measure_all(&options)?;
    if options.command == "propose" {
        let old = if options.budgets.exists() {
            Some(read_budgets(&options.budgets)?)
        } else {
            None
        };
        let (moved, text) = if let Some(section) = options.only {
            let old = old.with_context(|| {
                format!(
                    "--only rewrites one section of {}, which is not there",
                    options.budgets.display()
                )
            })?;
            let (ceilings, moved) =
                propose_section(&old, &measured, section, (options.margin, options.rebase));
            let text = splice(
                &std::fs::read_to_string(&options.budgets)?,
                section,
                &ceilings,
            )?;
            (moved, text)
        } else {
            let fresh = measured.with_margin(options.margin, options.time_margin);
            let (ceilings, moved) = merge(&fresh, old.as_ref(), &measured, options.rebase);
            let text = proposal(
                &ceilings,
                &Provenance {
                    margin: options.margin,
                    time_margin: options.time_margin,
                    timed_on: seconds.map(|_| options.threads),
                },
            );
            (moved, text)
        };
        eprintln!("ceilings that moved from {}:", options.budgets.display());
        for line in &moved {
            eprintln!("  {line}");
        }
        if moved.is_empty() {
            eprintln!("  none");
        }
        if options.write {
            std::fs::write(&options.budgets, text)
                .with_context(|| format!("writing {}", options.budgets.display()))?;
            eprintln!("wrote {}", options.budgets.display());
        } else {
            print!("{text}");
        }
        return Ok(true);
    }
    let ceilings = read_budgets(&options.budgets)?;
    let mut checked = compare(&measured, &ceilings);
    let mut notes = Vec::new();
    if options.time_advisory
        && let Some(at) = checked.iter().position(|c| c.scene == CONTENT)
    {
        let time = checked.remove(at);
        notes.push(format!(
            "content step: {} s against a ceiling of {} s, not enforced (--time-advisory)",
            shown(time.measured, "seconds"),
            shown(time.ceiling, "seconds"),
        ));
    }
    let (out, passed) = report(&checked, options.all, options.slack);
    print!("{out}");
    if options.only.is_none() {
        if seconds.is_none() && ceilings.content_seconds.is_some() {
            notes.push("content step time not checked: run with --content to time it".to_owned());
        }
        if options.wasm.is_none() && ceilings.wasm.is_some() {
            notes.push("module size not checked: pass --wasm to measure it".to_owned());
        }
        if options.showcase.is_none() && !ceilings.showcase.is_empty() {
            notes.push(
                "world scenes not checked: pass --showcase with scene-stats' buildings/".to_owned(),
            );
        }
        if options.chunks.is_empty() && !ceilings.chunk_spawns.is_empty() {
            notes.push(
                "chunk spawns not checked: pass --chunks with slice-stats' chunks.ron".to_owned(),
            );
        }
    }
    if options.native.is_none() {
        notes.push("native spikes: not measured in this run".to_owned());
    }
    if !notes.is_empty() {
        println!();
        for note in notes {
            println!("{note}");
        }
    }
    Ok(passed)
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("budgets: {error:#}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
#[expect(
    clippy::unwrap_used,
    reason = "fixtures built in the test, where a failure is the test failing"
)]
mod tests {
    use super::*;
    use ashlar_web_probe::chunk_work;

    fn keep() -> Scene {
        Scene {
            cooked: Bytes {
                raw: 1000,
                gzip: 400,
            },
            maps_raw: Some(Maps { disk: 10, gpu: 40 }),
            maps_bc: Some(Maps { disk: 5, gpu: 10 }),
            maps_astc: Some(Maps { disk: 6, gpu: 10 }),
            levels: vec![Level {
                pieces: 100,
                batches: 50,
                materials: 10,
                meshes: 40,
                triangles: 9000,
            }],
        }
    }

    fn measured() -> Budgets {
        Budgets {
            content_seconds: Some(100.0),
            wasm: None,
            game_wasm: None,
            assets_bytes: Some(5000),
            gallery_raw: Some(Maps {
                disk: 300,
                gpu: 1200,
            }),
            gallery_bc: Some(Maps {
                disk: 150,
                gpu: 300,
            }),
            gallery_astc: Some(Maps {
                disk: 160,
                gpu: 310,
            }),
            scenes: BTreeMap::from([("keep".to_owned(), keep())]),
            showcase: BTreeMap::from([(
                "grove".to_owned(),
                Scene {
                    maps_raw: None,
                    maps_bc: None,
                    maps_astc: None,
                    ..keep()
                },
            )]),
            chunk_spawns: BTreeMap::from([("settlement".to_owned(), settlement())]),
            native: BTreeMap::new(),
        }
    }

    fn settlement() -> ChunkSpawns {
        let near = chunk_work::ChunkWork {
            roots: 40,
            pieces: 400,
            joints: 9,
            materials: 30,
            terrain_bytes: 270_000,
            file_bytes: 2_800_000,
            things: 120,
            thing_bytes: 400_000,
            scatter_points: 21_000,
            scatter_bytes: 300_000,
        };
        ChunkSpawns {
            near,
            far: chunk_work::ChunkWork {
                pieces: 140,
                things: 0,
                thing_bytes: 0,
                ..near
            },
        }
    }

    fn walk_line(scene: &str, hitch: Option<f64>, p95: f64) -> String {
        format!(
            "{{\"label\":\"\",\"scene\":\"{scene}\",\"segment\":\"walk\",\"frame_ms\":{{\"median\":8.0,\
             \"p95\":{p95},\"max\":40.0}},\"p95_ms\":{p95},\"max_ms\":40.0,\"worst_hitch_ms\":{}}}",
            hitch.map_or_else(|| "null".to_owned(), |ms| ms.to_string())
        )
    }

    #[test]
    fn chunk_work_over_its_ceiling_fails_the_check() {
        let measured = measured();
        let ceilings = measured.clone();
        let (_, passed) = report(&compare(&measured, &ceilings), false, 0.25);
        assert!(passed, "a chunk equal to its ceiling passes");

        let mut grown = measured.clone();
        grown.chunk_spawns.get_mut("settlement").unwrap().far.pieces += 1;
        let (out, passed) = report(&compare(&grown, &ceilings), false, 0.25);
        assert!(!passed);
        assert!(out.contains("far chunk pieces"), "{out}");
        assert!(!out.contains("near chunk pieces"), "{out}");

        // The loose things a chunk spawns and the bytes of their files are
        // held as the rest are.
        for grow in [
            |work: &mut chunk_work::ChunkWork| work.things += 1,
            |work: &mut chunk_work::ChunkWork| work.thing_bytes += 1,
        ] {
            let mut grown = measured.clone();
            grow(&mut grown.chunk_spawns.get_mut("settlement").unwrap().near);
            let (out, passed) = report(&compare(&grown, &ceilings), false, 0.25);
            assert!(!passed && out.contains("near chunk thing"), "{out}");
        }
        // A file written before things had either figure still reads, as none.
        let old: chunk_work::ChunkWork = ron::from_str(
            "(roots: 1, pieces: 2, joints: 0, materials: 3, terrain_bytes: 4, file_bytes: 5)",
        )
        .unwrap();
        assert_eq!((old.things, old.thing_bytes), (0, 0));
        assert_eq!((old.scatter_points, old.scatter_bytes), (0, 0));

        // A chunk's scatter is held too: its points, and the bytes of its file.
        for grow in [
            |work: &mut chunk_work::ChunkWork| work.scatter_points += 1,
            |work: &mut chunk_work::ChunkWork| work.scatter_bytes += 1,
        ] {
            let mut grown = measured.clone();
            grow(&mut grown.chunk_spawns.get_mut("settlement").unwrap().far);
            let (out, passed) = report(&compare(&grown, &ceilings), false, 0.25);
            assert!(!passed && out.contains("far chunk scatter"), "{out}");
        }

        // A world whose chunks stopped spawning joints, and one not measured
        // at all, fail; a run with no chunk file checks none of them.
        let mut lost = measured.clone();
        lost.chunk_spawns.get_mut("settlement").unwrap().near.joints = 0;
        let (out, passed) = report(&compare(&lost, &ceilings), false, 0.25);
        assert!(!passed && out.contains("NOTHING"), "{out}");
        let mut renamed = measured.clone();
        let spawns = renamed.chunk_spawns.remove("settlement").unwrap();
        renamed.chunk_spawns.insert("hamlet".to_owned(), spawns);
        assert!(
            compare(&renamed, &ceilings)
                .iter()
                .any(|c| c.scene == "settlement" && c.verdict == Verdict::Missing)
        );
        let mut unmeasured = measured;
        unmeasured.chunk_spawns.clear();
        assert!(compare(&unmeasured, &ceilings).iter().all(|c| !failed(c)));
    }

    #[test]
    fn native_spikes_are_checked_only_when_given() {
        let mut ceilings = measured();
        ceilings
            .native
            .insert("settlement".to_owned(), Native::default());
        let (_, passed) = report(&compare(&measured(), &ceilings), false, 0.25);
        assert!(
            passed,
            "without --native a native ceiling of nothing holds nothing"
        );

        let text = [
            walk_line("settlement", Some(40.0), 9.0),
            walk_line("settlement", Some(55.0), 12.0),
            walk_line("settlement", Some(31.0), 10.0),
            walk_line("other", None, 8.0),
        ]
        .join("\n");
        let native = read_native(&text).unwrap();
        assert_eq!(
            native["settlement"],
            Native {
                walk_worst_hitch_ms: 40.0,
                walk_p95_ms: 10.0,
            },
            "the median of the three walks"
        );
        assert!((native["other"].walk_worst_hitch_ms).abs() < f64::EPSILON);

        ceilings.native.insert(
            "settlement".to_owned(),
            Native {
                walk_worst_hitch_ms: HITCH_FLOOR_MS,
                walk_p95_ms: 20.0,
            },
        );
        let mut walked = measured();
        walked.native = BTreeMap::from([("settlement".to_owned(), native["settlement"])]);
        let (out, passed) = report(&compare(&walked, &ceilings), false, 0.25);
        assert!(!passed, "40 ms against 33.3 fails");
        assert!(out.contains(HITCH) && out.contains("40.0"), "{out}");

        // A walk that spawned nothing heavy enough to open a hitch window
        // reads its hitch as nothing, and that is within the ceiling.
        let mut quiet = measured();
        quiet.native = BTreeMap::from([("settlement".to_owned(), native["other"])]);
        let (out, passed) = report(&compare(&quiet, &ceilings), false, 0.25);
        assert!(passed, "a walk with no hitch fails:\n{out}");

        // The proposed ceiling is double the walk, the hitch no lower than
        // its floor.
        let fresh = walked.with_margin(10.0, 100.0);
        assert!((fresh.native["settlement"].walk_worst_hitch_ms - 80.0).abs() < 1e-9);
        assert!((fresh.native["settlement"].walk_p95_ms - 20.0).abs() < 1e-9);
        walked
            .native
            .get_mut("settlement")
            .unwrap()
            .walk_worst_hitch_ms = 5.0;
        let fresh = walked.with_margin(10.0, 100.0);
        assert!((fresh.native["settlement"].walk_worst_hitch_ms - HITCH_FLOOR_MS).abs() < 1e-9);
    }

    #[test]
    fn a_proposal_of_one_section_leaves_the_rest_of_the_file_alone() {
        let mut old = measured().with_margin(10.0, 100.0);
        old.chunk_spawns.clear();
        let text = format!(
            "// a comment the full proposal would not write\n{}",
            proposal(&old, &provenance())
        );
        let walked = Budgets {
            chunk_spawns: measured().chunk_spawns,
            ..Budgets::default()
        };
        let (ceilings, moved) = propose_section(&old, &walked, Section::ChunkSpawns, (10.0, false));
        assert_eq!(ceilings.chunk_spawns["settlement"].near.pieces, 440);
        assert_eq!(ceilings.scenes, old.scenes);
        assert!(moved.iter().all(|line| line.contains("chunk")), "{moved:?}");
        let spliced = splice(&text, Section::ChunkSpawns, &ceilings).unwrap();
        assert!(spliced.starts_with(&text[..text.rfind(")\n").unwrap()]));
        assert!(spliced.contains("    chunk_spawns: {"), "{spliced}");

        // Again over its own output: the block is replaced, not added twice.
        let mut grown = walked.clone();
        grown
            .chunk_spawns
            .get_mut("settlement")
            .unwrap()
            .near
            .pieces = 500;
        let (again, _) = propose_section(&ceilings, &grown, Section::ChunkSpawns, (10.0, false));
        let twice = splice(&spliced, Section::ChunkSpawns, &again).unwrap();
        assert_eq!(twice.matches("chunk_spawns: {").count(), 1, "{twice}");
        assert_eq!(
            read_budgets_text(&twice).chunk_spawns["settlement"]
                .near
                .pieces,
            550
        );
        assert!(twice.starts_with("// a comment the full proposal would not write\n"));
    }

    fn read_budgets_text(text: &str) -> Budgets {
        ron::from_str(text).unwrap()
    }

    fn provenance() -> Provenance {
        Provenance {
            margin: 10.0,
            time_margin: 100.0,
            timed_on: Some(3),
        }
    }

    #[test]
    fn a_measurement_within_its_margin_passes() {
        let measured = measured();
        let ceilings = measured.with_margin(10.0, 100.0);
        assert_eq!(ceilings.scenes["keep"].levels[0].pieces, 110);
        assert_eq!(ceilings.showcase["grove"].levels[0].pieces, 110);
        assert_eq!(ceilings.gallery_bc.unwrap().gpu, 330);
        assert_eq!(ceilings.content_seconds, Some(200.0));
        let checked = compare(&measured, &ceilings);
        assert!(checked.iter().all(|c| !failed(c)), "{checked:?}");
        let (out, passed) = report(&checked, false, 0.25);
        assert!(passed);
        assert!(out.contains("9.1% headroom"), "{out}");
    }

    #[test]
    fn a_quantity_over_its_ceiling_fails_and_says_by_how_much() {
        let measured = measured();
        let mut ceilings = measured.clone();
        ceilings.scenes.get_mut("keep").unwrap().levels[0].pieces = 80;
        let (out, passed) = report(&compare(&measured, &ceilings), false, 0.25);
        assert!(!passed);
        assert!(out.contains("level 0 pieces"), "{out}");
        assert!(out.contains("OVER by 25.0%"), "{out}");
        assert!(!out.contains("level 0 triangles"), "{out}");
    }

    #[test]
    fn a_missing_compressed_copy_fails() {
        let mut measured = measured();
        let ceilings = measured.with_margin(10.0, 100.0);
        measured.scenes.get_mut("keep").unwrap().maps_bc = None;
        measured.gallery_bc = None;
        measured.scenes.get_mut("keep").unwrap().maps_astc = None;
        measured.gallery_astc = None;
        let checked = compare(&measured, &ceilings);
        let missing: Vec<_> = checked
            .iter()
            .filter(|c| c.verdict == Verdict::Missing)
            .map(|c| format!("{} {}", c.scene, c.quantity))
            .collect();
        assert_eq!(
            missing,
            [
                "(gallery) bc maps disk bytes",
                "(gallery) bc maps gpu bytes",
                "(gallery) astc maps disk bytes",
                "(gallery) astc maps gpu bytes",
                "keep bc maps disk bytes",
                "keep bc maps gpu bytes",
                "keep astc maps disk bytes",
                "keep astc maps gpu bytes",
            ]
        );
    }

    #[test]
    fn nothing_measured_against_a_ceiling_above_nothing_fails() {
        let mut measured = measured();
        let ceilings = measured.with_margin(10.0, 100.0);
        measured.scenes.get_mut("keep").unwrap().maps_raw = Some(Maps::default());
        let (out, passed) = report(&compare(&measured, &ceilings), false, 0.25);
        assert!(!passed);
        assert!(out.contains("raw maps gpu bytes"), "{out}");
        assert!(out.contains("NOTHING: was it written?"), "{out}");
        // A ceiling of nothing holds a measurement of nothing.
        let zero = measured.with_margin(10.0, 100.0);
        assert!(compare(&measured, &zero).iter().all(|c| !failed(c)));
    }

    #[test]
    fn a_scene_without_a_ceiling_and_a_ceiling_without_a_scene_both_fail() {
        let measured = measured();
        let mut ceilings = measured.clone();
        let keep = ceilings.scenes.remove("keep").unwrap();
        ceilings.scenes.insert("bridge".to_owned(), keep);
        let checked = compare(&measured, &ceilings);
        assert!(
            checked
                .iter()
                .any(|c| c.scene == "keep" && c.verdict == Verdict::Unbudgeted)
        );
        assert!(
            checked
                .iter()
                .any(|c| c.scene == "bridge" && c.verdict == Verdict::Missing)
        );
    }

    #[test]
    fn a_level_that_disappears_fails() {
        let measured = measured();
        let mut ceilings = measured.clone();
        let level = ceilings.scenes["keep"].levels[0];
        ceilings.scenes.get_mut("keep").unwrap().levels.push(level);
        let checked = compare(&measured, &ceilings);
        assert!(
            checked
                .iter()
                .any(|c| c.quantity == "level 1 pieces" && c.verdict == Verdict::Missing)
        );
    }

    #[test]
    fn an_unmeasured_time_module_or_world_is_not_a_failure() {
        let mut measured = measured();
        measured.wasm = Some(Bytes { raw: 10, gzip: 5 });
        let ceilings = measured.with_margin(10.0, 100.0);
        measured.content_seconds = None;
        measured.wasm = None;
        measured.showcase.clear();
        assert!(compare(&measured, &ceilings).iter().all(|c| !failed(c)));
    }

    #[test]
    fn a_proposal_reads_back_as_the_ceilings_it_printed() {
        let mut measured = measured();
        measured.wasm = Some(Bytes {
            raw: 1000,
            gzip: 300,
        });
        let ceilings = measured.with_margin(10.0, 100.0);
        let text = proposal(&ceilings, &provenance());
        let read: Budgets = ron::from_str(&text).unwrap();
        assert_eq!(read, ceilings);
        assert!(text.contains("measured cold on 3 threads"), "{text}");
        let untimed = proposal(
            &ceilings,
            &Provenance {
                timed_on: None,
                ..provenance()
            },
        );
        assert!(!untimed.contains("threads"), "{untimed}");
    }

    #[test]
    fn a_proposal_keeps_the_ceilings_that_still_hold() {
        let old = measured().with_margin(10.0, 100.0);
        let mut measured = measured();
        // Crept up within its ceiling: kept, no fresh margin on top.
        measured.scenes.get_mut("keep").unwrap().levels[0].pieces = 108;
        // Passed its ceiling: the measurement plus the margin.
        measured.scenes.get_mut("keep").unwrap().levels[0].triangles = 12_000;
        // Halved: brought down to hold the gain.
        measured.scenes.get_mut("keep").unwrap().cooked.raw = 500;
        // Not measured this run: carried over.
        measured.content_seconds = None;
        measured.showcase.clear();
        let fresh = measured.with_margin(10.0, 100.0);
        let (ceilings, moved) = merge(&fresh, Some(&old), &measured, false);
        let keep = &ceilings.scenes["keep"];
        assert_eq!(keep.levels[0].pieces, 110);
        assert_eq!(keep.levels[0].triangles, 13_200);
        assert_eq!(keep.cooked.raw, 550);
        assert_eq!(ceilings.content_seconds, Some(200.0));
        assert_eq!(ceilings.showcase, old.showcase);
        assert_eq!(
            moved,
            [
                "keep cooked bytes: 1,100 -> 550",
                "keep level 0 triangles: 9,900 -> 13,200",
            ]
        );
        let (rebased, _) = merge(&fresh, Some(&old), &measured, true);
        assert_eq!(rebased.scenes["keep"].levels[0].pieces, 119);
    }

    #[test]
    fn each_world_has_its_own_chunk_file_and_keeps_its_ceilings_when_the_other_is_measured() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/web-probe")
            .join(format!("budgets-worlds-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |world: &str, pieces: u64| {
            let mut spawns = settlement();
            spawns.near.pieces = pieces;
            let path = dir.join(format!("{world}.ron"));
            let text = ChunksFile {
                world: world.to_owned(),
                chunks: 1,
                near: spawns.near,
                far: spawns.far,
            }
            .ron();
            std::fs::write(&path, text).unwrap();
            path
        };
        let (a, b) = (file("settlement", 400), file("station", 900));
        let options = parse(
            ["check", "--only", "chunk_spawns", "--chunks"]
                .into_iter()
                .map(str::to_owned)
                .chain([a.display().to_string(), "--chunks".to_owned()])
                .chain([b.display().to_string()]),
        )
        .unwrap();
        let (measured, _) = measure_all(&options).unwrap();
        assert_eq!(
            measured.chunk_spawns.keys().collect::<Vec<_>>(),
            ["settlement", "station"]
        );
        assert_eq!(measured.chunk_spawns["station"].near.pieces, 900);
        // The same world twice is refused.
        let twice = parse(
            ["check", "--only", "chunk_spawns", "--chunks"]
                .into_iter()
                .map(str::to_owned)
                .chain([a.display().to_string(), "--chunks".to_owned()])
                .chain([a.display().to_string()]),
        )
        .unwrap();
        assert!(measure_all(&twice).is_err());
        std::fs::remove_dir_all(&dir).ok();

        // A proposal from the settlement alone keeps the station's ceilings,
        // and a check of both fails the one that grew.
        let settlement_only = Budgets {
            chunk_spawns: BTreeMap::from([(
                "settlement".to_owned(),
                measured.chunk_spawns["settlement"],
            )]),
            ..Budgets::default()
        };
        let (kept, moved) = propose_section(
            &measured,
            &settlement_only,
            Section::ChunkSpawns,
            (10.0, false),
        );
        assert_eq!(
            kept.chunk_spawns["station"], measured.chunk_spawns["station"],
            "{moved:?}"
        );
        let mut grown = measured.clone();
        grown.chunk_spawns.get_mut("station").unwrap().near.pieces += 1;
        let checked = compare(&grown, &kept);
        assert!(
            checked
                .iter()
                .any(|c| c.scene == "station" && c.verdict == Verdict::Over)
        );
        assert!(
            checked
                .iter()
                .filter(|c| c.scene == "settlement")
                .all(|c| !failed(c))
        );
    }

    #[test]
    fn a_misspelt_field_is_refused() {
        let text = proposal(&measured().with_margin(10.0, 100.0), &provenance());
        assert!(ron::from_str::<Budgets>(&text).is_ok());
        let misspelt = text.replace("content_seconds:", "content_second:");
        assert!(ron::from_str::<Budgets>(&misspelt).is_err());
        let misspelt = text.replace("triangles:", "triangle:");
        assert!(ron::from_str::<Budgets>(&misspelt).is_err());
    }

    #[test]
    fn the_checked_in_budgets_parse_and_cover_every_scene() {
        let budgets = read_budgets(Path::new(DEFAULT_BUDGETS)).unwrap();
        let names: BTreeSet<&str> = catalog::SCENES.iter().map(|scene| scene.name).collect();
        let budgeted: BTreeSet<&str> = budgets.scenes.keys().map(String::as_str).collect();
        assert_eq!(names, budgeted);
        let world: BTreeSet<&str> = budgets.showcase.keys().map(String::as_str).collect();
        assert_eq!(world, SHOWCASE.into_iter().collect());
        assert!(names.is_disjoint(&world));
        for (name, scene) in budgets.scenes.iter().chain(&budgets.showcase) {
            assert!(!scene.levels.is_empty(), "{name} has no levels");
        }
        for (name, scene) in &budgets.scenes {
            assert!(
                scene.maps_raw.is_some() && scene.maps_bc.is_some() && scene.maps_astc.is_some(),
                "{name}"
            );
        }
        assert!(budgets.assets_bytes.is_some());
        // `slice-stats` names the two places so, and CI checks both; `just
        // spikes` walks both.
        for world in ["integration-settlement", "integration-station"] {
            assert!(
                budgets.chunk_spawns.contains_key(world) && budgets.native.contains_key(world),
                "{world}: chunks {:?}, native {:?}",
                budgets.chunk_spawns.keys().collect::<Vec<_>>(),
                budgets.native.keys().collect::<Vec<_>>()
            );
        }
        assert!(
            budgets.gallery_raw.is_some()
                && budgets.gallery_bc.is_some()
                && budgets.gallery_astc.is_some()
        );
    }

    #[test]
    fn numbers_print_with_separators() {
        assert_eq!(shown(Some(1_234_567.0), "cooked bytes"), "1,234,567");
        assert_eq!(shown(Some(999.0), "pieces"), "999");
        assert_eq!(shown(Some(12.34), "seconds"), "12.3");
        assert_eq!(shown(None, "pieces"), "-");
    }

    #[test]
    fn options_refuse_what_they_do_not_know() {
        let parse = |line: &str| parse(line.split_whitespace().map(str::to_owned));
        assert!(parse("check assets").is_ok());
        assert!(parse("check").is_err());
        assert!(parse("verify assets").is_err());
        assert!(parse("check assets --frobnicate").is_err());
        assert!(parse("check assets --threads 0").is_err());
        assert!(parse("propose assets --margin -5").is_err());
        let error = parse("check assets --threads x").err().unwrap();
        assert_eq!(
            format!("{error:#}"),
            "--threads wants a number, not \"x\": invalid digit found in string"
        );
        let options = parse("propose assets --margin 5 --threads 4 --rebase").unwrap();
        assert!((options.margin - 5.0).abs() < f64::EPSILON);
        assert_eq!(options.threads, 4);
        assert!(options.rebase);
        assert!(parse("check assets --time-advisory").unwrap().time_advisory);
        let only = parse("propose --only chunk_spawns --chunks c.ron --write").unwrap();
        assert_eq!(only.only, Some(Section::ChunkSpawns));
        assert!(only.root.is_none());
        assert!(parse("check --only native --native n.jsonl").is_ok());
        assert!(
            parse("check --only chunk_spawns").is_err(),
            "no file to measure"
        );
        assert!(parse("check --only native --native n --chunks c").is_err());
        assert!(parse("check assets --only chunk_spawns --chunks c").is_err());
        assert!(parse("check --only everything --chunks c").is_err());
        assert!(parse("check assets --chunks c.ron --native n").is_ok());
    }

    #[test]
    fn a_root_an_interrupted_run_left_is_recognised() {
        let root = std::env::temp_dir().join(format!("budgets-test-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("partial.ktx2"), b"x").unwrap();
        std::fs::write(root.join(MARKER), b"").unwrap();
        let error = measure(&root, None, None, None).err().unwrap();
        assert!(format!("{error}").contains("did not finish"), "{error}");
        // A content step that is not there fails after the root is accepted.
        let error = run_content(Path::new("/nonexistent/content"), &root, 1)
            .err()
            .unwrap();
        assert!(format!("{error}").contains("starting"), "{error}");
        assert!(root.join(MARKER).exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
