//! A game that walks a streamed settlement: the files `integration-content`
//! wrote into `assets/`, one `AshlarWorld`, and a first-person walker.
//!
//! ```text
//! cargo run --release -p integration-content   # once, and whenever content changes
//! cargo run --release -p integration-game
//! ```
//!
//! | Key | Does |
//! | --- | --- |
//! | `W` `A` `S` `D`, arrows | Run; hold `Shift` to walk; `Caps Lock` toggles always-walk |
//! | `Space` | Jump |
//! | Mouse | Look; a click captures it, `Esc` frees it; `-` and `=` change its speed |
//! | `E` | Use what the crosshair is on: open, close, search, read, unlock |
//! | `X`, `V` | Fell the tree the crosshair is on; grow the last one back |
//! | Left click | Strike what the crosshair is on (a crate, the loose wall) |
//! | `Tab` | What you carry |
//! | `Z` (hold) | Rest; the day runs on an hour a second |
//! | `B` | Head bob off and on |
//! | `R` | Bring a storm in or out |
//! | `T`, `[` `]`, `N` | Pause the day, move it an hour, jump between noon and night |
//! | `P` | Portal culling off and on |
//! | `F` | Fly the camera free of the walker, `Space` and `C` up and down |
//! | `F3` | The debug line |
//! | `F4` | Step the look: plain, soft, heavy, paint |
//! | `F1` | Hide the panel, or show it |
//! | `G` | Play the watch changing at the bridge |
//! | `Enter` | Skip the scene that plays |
//!
//! `--handheld` draws with `SurfaceQuality::HANDHELD`, the handheld particle
//! pool and no haze. `--look NAME` starts in that look, `soft` by default.
//! `--place station` walks the station the content step writes with
//! `--place station`, and `--tour` then takes the station's stills; a
//! browser page takes its place, its look and the rest from its query
//! string (`integration_game::page`). `--tier browser` draws what a browser
//! build draws, `--no-panel` opens the window without the panel,
//! `--no-scatter` draws the settlement without its grass and understory,
//! `--no-water` draws water through the surface shader, and
//! `--inside` starts the station past its airlock. A shot
//! named or placed without `--screenshot` opens the window standing there.
//! `--tour <dir>` takes its 50 stills
//! headless and exits, and `--shots a,b` takes only those of them; `--shot
//! <name> --screenshot <path>` takes one, and `--screenshot <path>` with `--at
//! X,Z`, `--yaw DEG`, `--pitch DEG`, `--lift M` (the camera above the eye),
//! `--hour H`, `--storm 0|1` and `--doors open|shut` takes any. `--wind S`
//! blows that share of the weather's wind, `--wind 0.15` for a calm. `--eye
//! X,Y,Z` flies the camera free of the walker to that world point, and
//! `--look-at X,Y,Z` aims it; with `--shot` either changes a named shot.
//! `--looks
//! plain,soft,heavy` takes every still in each look into `<name>@<look>.png`
//! and puts them side by side in `<name>.compare.png`. `--play-tour <dir>`
//! takes the play layer's stills, with its HUD drawn, and exits. The slice's
//! own stills run without the play layer.
//!
//! Three measurements use the same shots, `--shots` or one placed by hand.
//! `--flicker <dir>` counts the pixels that change between consecutive
//! frames with the day running and every other clock stopped, prints
//! `flicker <name> <pixels>`, and fails past each shot's ceiling or
//! `--flicker-ceiling N`, or on any change where no sun can land; it starts
//! in `plain`, where the ceilings were measured, unless `--look` says
//! another. `--time <dir>` times 300 frames of each into `<dir>/time.jsonl`;
//! `--size WxH` draws them at another size, and `--crowd N` stands N more
//! people on the green and along the road to time a crowd. `--model
//! NAME@X,Z,FACING` stands one more, a resident's recipe, where it says, and
//! `--levels street|mid|far` draws everybody at that level of detail.
//! `--near METRES` spawns people within that many metres of the camera, 90 by
//! default, to watch them come and go. `--scene NAME` plays a staged scene as the
//! game starts, `--scene-at SECONDS` holds it at that time for a still, and
//! `--no-close-ups` plays it with everybody's own head, and `--scene-after SECONDS`
//! waits that long before playing it; a still of a scene is taken at its hour unless
//! `--at` or `--hour` place it. `--air off` takes the haze and
//! every emitter away, for an A/B of what they cost. `--cascades
//! COUNT,FIRST[,MAP[,DEPTH_BIAS,NORMAL_BIAS]]` tries other sun shadow
//! cascades.
//!
//! `--lens all|none|temporal,shadows,focus,film` draws only those
//! parts of the lens, `all` by default; `none` is the frame before the lens.
//! `--ghost <dir>` takes a swinging door, a turn and drifting motes against
//! the same state held, and fails past each one's ceiling. `--compare <a>
//! <b>` compares every still of one directory with the other's and exits
//! nonzero if a still is missing or differs by more than
//! `capture::REPEAT_CEILING`. `--diff <accepted> <current>` is the same
//! measure as a report: the stills that changed past that ceiling, most
//! changed first, the missing and the new ones, and a contact sheet of the
//! most changed, accepted beside new; `--pairs` writes each still beside its
//! accepted one. It exits 0 whatever it finds. `just stills-diff` and `just
//! look` run it. `--where a,b` prints where those shots stand, `X,Z` a line.
//!
//! The play layer is one block in `main`, between `// play: begin` and
//! `// play: end`. Delete it, `src/play/`, `pub mod play;` in `lib.rs`, and
//! `tests/play.rs` and `tests/hud.rs`, and what is left is the bare slice.
use ashlar_bevy::prelude::{AshlarPlugin, SurfaceQuality};
use bevy::{asset::AssetMetaCheck, prelude::*};
use integration_game::{ASSETS, Options, SlicePlugin, capture, look, scatter};

/// The options from the command line. An argument it does not know is
/// ignored with a warning.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_lines, reason = "one short arm an argument")]
fn options() -> Options {
    use integration_game::{
        capture::{Doors, Shot},
        scenes::SceneAsked,
    };
    use std::path::PathBuf;

    let mut options = Options::default();
    let mut shot: Option<Shot> = None;
    let mut film: Option<integration_game::film::Film> = None;
    let mut look_at: Option<[f32; 3]> = None;
    let mut arguments = std::env::args().skip(1);
    let number = |value: Option<String>| value.and_then(|v| v.parse::<f32>().ok());
    while let Some(argument) = arguments.next() {
        let custom =
            |shot: &mut Option<Shot>| shot.get_or_insert_with(Shot::spawn).name = "custom".into();
        match argument.as_str() {
            "--handheld" => options.handheld = true,
            "--place" => {
                let name = arguments.next().unwrap_or_default();
                if let Some(place) = integration_game::place::Place::parse(&name) {
                    options.place = place;
                } else {
                    warn!("no place called {name:?}; walking the settlement");
                }
            }
            "--screenshot" => options.screenshot = arguments.next().map(PathBuf::from),
            "--tour" => options.tour = arguments.next().map(PathBuf::from),
            "--flicker" => options.flicker = arguments.next().map(PathBuf::from),
            "--flicker-ceiling" => {
                options.flicker_ceiling = arguments.next().and_then(|v| v.parse().ok());
            }
            "--time" => options.time = arguments.next().map(PathBuf::from),
            "--film" => options.film = arguments.next().map(PathBuf::from),
            "--log" => options.log = arguments.next().map(PathBuf::from),
            "--film-for" | "--film-every" | "--film-step" | "--film-follow" | "--film-storm"
            | "--film-dolly" | "--film-player" | "--film-feet" | "--film-before"
            | "--film-walk" => {
                let film = film.get_or_insert_with(integration_game::film::Film::default);
                let value = arguments.next();
                match argument.as_str() {
                    "--film-for" => film.seconds = number(value).unwrap_or(film.seconds),
                    "--film-step" => film.step = number(value).unwrap_or(film.step),
                    "--film-storm" => film.storm = Some(value.as_deref() == Some("1")),
                    "--film-feet" => film.free_feet = value.as_deref() == Some("free"),
                    "--film-walk" => {
                        let v: Vec<f32> = value
                            .unwrap_or_default()
                            .split(',')
                            .filter_map(|v| v.trim().parse().ok())
                            .collect();
                        if let [x, z] = v.as_slice() {
                            film.walk = Some([*x, *z]);
                        }
                    }
                    "--film-dolly" | "--film-player" => {
                        let v: Vec<f32> = value
                            .unwrap_or_default()
                            .split(',')
                            .filter_map(|v| v.trim().parse().ok())
                            .collect();
                        if let [x, y, z] = v.as_slice() {
                            if argument == "--film-dolly" {
                                film.dolly = Some(Vec3::new(*x, *y, *z));
                            } else {
                                film.player = Some((*x, [*y, *z]));
                            }
                        }
                    }
                    "--film-every" => {
                        film.every = value.and_then(|v| v.parse().ok()).unwrap_or(film.every);
                    }
                    "--film-before" => {
                        film.before = value.and_then(|v| v.parse().ok()).unwrap_or(film.before);
                    }
                    _ => {
                        film.follow = value
                            .as_deref()
                            .and_then(integration_game::film::Follow::parse);
                    }
                }
            }
            "--crowd" => {
                options.crowd = Some(arguments.next().and_then(|n| n.parse().ok()).unwrap_or(0));
            }
            "--model" => {
                options.model = arguments
                    .next()
                    .and_then(|text| integration_game::crowd::Model::parse(&text));
            }
            "--near" => options.near = number(arguments.next()),
            "--scene" | "--scene-at" | "--scene-after" | "--no-close-ups" => {
                let asked = options.scene.get_or_insert_with(|| SceneAsked {
                    name: "watch".to_owned(),
                    at: None,
                    close_ups: true,
                    after: None,
                });
                match argument.as_str() {
                    "--scene" => asked.name = arguments.next().unwrap_or_default(),
                    "--scene-at" => asked.at = number(arguments.next()),
                    "--scene-after" => asked.after = number(arguments.next()),
                    _ => asked.close_ups = false,
                }
            }
            "--levels" => {
                use ashlar_people_bevy::PersonLevel;
                options.levels = match arguments.next().as_deref() {
                    Some("street") => Some(PersonLevel::Street),
                    Some("mid") => Some(PersonLevel::Mid),
                    Some("far") => Some(PersonLevel::Far),
                    _ => None,
                };
            }
            "--air" => options.air = arguments.next().as_deref() != Some("off"),
            "--wind" => options.wind = number(arguments.next()).unwrap_or(options.wind),
            "--cascades" => options.cascades = cascades(arguments.next()).or(options.cascades),
            "--size" => options.size = size(arguments.next()).or(options.size),
            "--play-tour" => options.play_tour = arguments.next().map(PathBuf::from),
            "--ghost" => options.ghost = arguments.next().map(PathBuf::from),
            "--compare" => {
                if let (Some(a), Some(b)) = (arguments.next(), arguments.next()) {
                    options.compare = Some([PathBuf::from(a), PathBuf::from(b)]);
                }
            }
            "--lens" => {
                let list = arguments.next().unwrap_or_default();
                if let Some(parts) = integration_game::LensParts::parse(&list) {
                    options.lens = parts;
                } else {
                    warn!("no lens parts {list:?}; drawing them all");
                }
            }
            "--look" => options.look = arguments.next(),
            "--tier" => {
                let name = arguments.next().unwrap_or_default();
                options.tier = integration_game::tier::Tier::parse(&name);
                if options.tier.is_none() {
                    warn!("no tier called {name:?}; drawing the desktop's");
                }
            }
            "--no-panel" => options.panel = false,
            "--no-scatter" => options.scatter = false,
            "--no-water" => options.water = false,
            "--fell" => options.fell = arguments.next().and_then(|age| age.parse().ok()),
            "--inside" => options.inside = true,
            "--looks" | "--shots" => {
                let names: Vec<String> = arguments
                    .next()
                    .unwrap_or_default()
                    .split(',')
                    .map(|name| name.trim().to_owned())
                    .filter(|name| !name.is_empty())
                    .collect();
                if argument == "--looks" {
                    options.looks = names;
                } else {
                    options.shots = names;
                }
            }
            "--shot" => {
                let name = arguments.next().unwrap_or_default();
                shot = Shot::named(&name);
                if shot.is_none() {
                    warn!("no shot called {name:?}; taking the spawn");
                }
            }
            "--at" => {
                let at: Vec<f32> = arguments
                    .next()
                    .unwrap_or_default()
                    .split(',')
                    .filter_map(|v| v.trim().parse().ok())
                    .collect();
                custom(&mut shot);
                if let (Some(shot), [x, z]) = (shot.as_mut(), at.as_slice()) {
                    shot.at = [*x, *z];
                }
            }
            "--eye" | "--look-at" => {
                let v: Vec<f32> = arguments
                    .next()
                    .unwrap_or_default()
                    .split(',')
                    .filter_map(|v| v.trim().parse().ok())
                    .collect();
                if let [x, y, z] = v.as_slice() {
                    if argument == "--eye" {
                        let shot = shot.get_or_insert_with(Shot::spawn);
                        if shot.name == "spawn" {
                            shot.name = "custom".into();
                        }
                        shot.eye = Some([*x, *y, *z]);
                    } else {
                        look_at = Some([*x, *y, *z]);
                    }
                }
            }
            "--yaw" | "--pitch" | "--hour" | "--lift" => {
                let value = number(arguments.next());
                custom(&mut shot);
                if let (Some(shot), Some(value)) = (shot.as_mut(), value) {
                    match argument.as_str() {
                        "--yaw" => shot.yaw = value.to_radians(),
                        "--pitch" => shot.pitch = value.to_radians(),
                        "--lift" => shot.lift = value,
                        _ => shot.hour = value,
                    }
                }
            }
            "--storm" => {
                let storm = arguments.next().as_deref() == Some("1");
                custom(&mut shot);
                if let Some(shot) = shot.as_mut() {
                    shot.storm = storm;
                }
            }
            "--storm-level" => {
                let level = number(arguments.next());
                custom(&mut shot);
                if let Some(shot) = shot.as_mut() {
                    shot.storm_level = level;
                    shot.storm = level.is_some_and(|level| level >= 0.5);
                }
            }
            "--doors" => {
                let doors = match arguments.next().as_deref() {
                    Some("open") => Some(Doors::Open),
                    Some("shut") => Some(Doors::Shut),
                    _ => None,
                };
                custom(&mut shot);
                if let Some(shot) = shot.as_mut() {
                    shot.doors = doors;
                }
            }
            other => warn!("unknown argument {other:?}"),
        }
    }
    // A still of a scene, unless it is placed by hand, is taken at the scene's hour with
    // the player standing out of everybody's way; the scene has the camera.
    if let Some(staging) = options
        .scene
        .as_ref()
        .and_then(|asked| integration_game::scenes::staging(&asked.name))
    {
        let shot = shot.get_or_insert_with(Shot::spawn);
        if shot.name == "spawn" {
            shot.name = staging.name.into();
            shot.at = staging.stand;
            shot.hour = staging.hour;
        }
    }
    // `--look-at` aims a free eye at its point, whichever came first.
    if let (Some(point), Some(shot)) = (look_at, shot.as_mut())
        && let Some(eye) = shot.eye
    {
        (shot.yaw, shot.pitch) = capture::aim(eye, point);
    }
    options.shot = shot;
    if let Some(film) = film {
        options.film_plan = film;
    }
    options
}

/// `--cascades COUNT,FIRST[,MAP[,DEPTH_BIAS,NORMAL_BIAS]]`: the sun's
/// shadow cascades for an experiment, the rest as [`Cascades::default`].
#[cfg(not(target_arch = "wasm32"))]
fn cascades(value: Option<String>) -> Option<integration_game::Cascades> {
    use integration_game::Cascades;
    let values: Vec<f32> = value
        .unwrap_or_default()
        .split(',')
        .filter_map(|v| v.trim().parse().ok())
        .collect();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a cascade count of a few, a map of a few thousand texels"
    )]
    let whole = |value: f32| value.max(1.0) as usize;
    let made = Cascades::default();
    match values.as_slice() {
        [count, first] => Some(Cascades {
            count: whole(*count),
            first: *first,
            ..made
        }),
        [count, first, map] => Some(Cascades {
            count: whole(*count),
            first: *first,
            map: whole(*map),
            ..made
        }),
        [count, first, map, depth, normal] => Some(Cascades {
            count: whole(*count),
            first: *first,
            map: whole(*map),
            bias: [*depth, *normal],
        }),
        _ => None,
    }
}

/// `--size WIDTHxHEIGHT`: the headless image's size.
#[cfg(not(target_arch = "wasm32"))]
fn size(value: Option<String>) -> Option<[u32; 2]> {
    let values: Vec<u32> = value
        .unwrap_or_default()
        .split(['x', ','])
        .filter_map(|v| v.trim().parse().ok())
        .collect();
    match values.as_slice() {
        [width, height] => Some([*width, *height]),
        _ => None,
    }
}

/// A browser has no command line: the page's query string carries the
/// options (`integration_game::page`), over the place the build was compiled
/// for (`ASHLAR_PLACE`).
#[cfg(target_arch = "wasm32")]
fn options() -> Options {
    let search = web_sys::window()
        .and_then(|window| window.location().search().ok())
        .unwrap_or_default();
    integration_game::page::options(&search)
}

/// The renderer: a headless capture compiles each pipeline before the frame
/// that needs it, so no still is taken with a surface missing.
fn render_plugin(headless: bool) -> bevy::render::RenderPlugin {
    bevy::render::RenderPlugin {
        synchronous_pipeline_compilation: headless,
        ..default()
    }
}

/// The window, or for a headless capture no window, a manual clock at 60 Hz
/// and an image of `size` (1280 × 800) to draw into.
fn add_host_plugins(
    app: &mut App,
    headless: bool,
    size: Option<[u32; 2]>,
    place: integration_game::place::Place,
) {
    let assets = AssetPlugin {
        file_path: ASSETS.to_owned(),
        // A `.meta` file is a request per asset and a 404 per request over
        // HTTP; the content step writes none.
        meta_check: AssetMetaCheck::Never,
        ..default()
    };
    #[cfg(not(target_arch = "wasm32"))]
    if headless {
        app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_secs_f64(1.0 / 60.0),
        ))
        .add_plugins(
            DefaultPlugins
                .set(render_plugin(true))
                .set(assets)
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: bevy::window::ExitCondition::DontExit,
                    ..default()
                })
                .disable::<bevy::winit::WinitPlugin>()
                .disable::<bevy::render::pipelined_rendering::PipelinedRenderingPlugin>(),
        )
        .add_plugins(bevy::app::ScheduleRunnerPlugin::run_loop(
            std::time::Duration::from_millis(1),
        ));
        let [width, height] = size.unwrap_or([1280, 800]);
        let target =
            app.world_mut()
                .resource_mut::<Assets<Image>>()
                .add(Image::new_target_texture(
                    width,
                    height,
                    bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
                    None,
                ));
        app.insert_resource(capture::RenderTo(target));
        return;
    }
    let _ = (headless, size);
    let window = WindowPlugin {
        primary_window: Some(Window {
            title: place.title().into(),
            canvas: Some("#slice".into()),
            fit_canvas_to_parent: true,
            prevent_default_event_handling: true,
            resolution: (1280, 800).into(),
            ..default()
        }),
        ..default()
    };
    app.add_plugins(
        DefaultPlugins
            .set(render_plugin(false))
            .set(assets)
            .set(window),
    );
}

/// The game; a run that fails, a still that never got ready or a flicker
/// check over its ceiling among them, exits with an error.
/// `--compare <a> <b>`: every still of `a` against `b`'s of the same name,
/// each printed as `compare <name> <pixels changed> <most summed change>`,
/// and an error past [`capture::REPEAT_CEILING`] or for a missing still.
fn compare([a, b]: &[std::path::PathBuf; 2]) -> AppExit {
    let ceiling = capture::REPEAT_CEILING;
    match capture::compare_dirs(a, b) {
        Ok(found) => {
            let mut changed = false;
            for (name, repeat) in &found {
                println!(
                    "compare {name} {}",
                    repeat.map_or_else(|| "missing".into(), |r| format!("{} {}", r.pixels, r.most))
                );
                changed |= !repeat.is_some_and(|r| r.within(ceiling));
            }
            if found.is_empty() || changed {
                eprintln!(
                    "the stills of {} and {} differ by more than {} pixels or a summed {}",
                    a.display(),
                    b.display(),
                    ceiling.pixels,
                    ceiling.most
                );
                AppExit::error()
            } else {
                AppExit::Success
            }
        }
        Err(error) => {
            eprintln!("cannot compare: {error}");
            AppExit::error()
        }
    }
}

/// `--diff <accepted> <current>`: every still of `current` against the
/// accepted one of the same name, by [`capture::diff_stills`], as a report.
/// It prints the stills that changed past [`capture::REPEAT_CEILING`], most
/// changed first, then the missing and the new ones, and writes a contact
/// sheet of the `--top N` (8) changed, each row the accepted still and the new
/// one side by side at half size, to `--sheet PATH` (`<current>.diff.png`).
/// `--pairs` also writes `<current>/<name>.before-after.png` at full size for
/// every still both sets hold, and `--shots a,b` keeps only those. It is a
/// report and not a check, so it exits 0 whatever it finds.
#[cfg(not(target_arch = "wasm32"))]
fn diff(arguments: &[String]) -> AppExit {
    use std::path::PathBuf;

    let (mut dirs, mut top, mut sheet, mut pairs, mut shots) =
        (Vec::new(), 8_usize, None, false, Vec::new());
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--diff" => dirs.extend(arguments.by_ref().take(2).map(PathBuf::from)),
            "--top" => top = arguments.next().and_then(|n| n.parse().ok()).unwrap_or(top),
            "--sheet" => sheet = arguments.next().map(PathBuf::from),
            "--pairs" => pairs = true,
            "--shots" => {
                shots = arguments
                    .next()
                    .map(|list| {
                        list.split(',')
                            .map(|name| name.trim().to_owned())
                            .filter(|name| !name.is_empty())
                            .collect()
                    })
                    .unwrap_or_default();
            }
            other => warn!("--diff ignores {other:?}"),
        }
    }
    let [accepted, current] = <[PathBuf; 2]>::try_from(dirs).unwrap_or_else(|_| {
        [
            PathBuf::from("target/slice/accepted"),
            PathBuf::from("target/slice/tour"),
        ]
    });
    if !accepted.is_dir() {
        println!(
            "nothing is accepted in {}: `just stills-accept` takes the stills there",
            accepted.display()
        );
        return AppExit::Success;
    }
    let found = match capture::diff_stills(&accepted, &current, &shots) {
        Ok(found) => found,
        Err(error) => {
            println!("cannot compare: {error}");
            return AppExit::Success;
        }
    };
    let stem = |name: &str| name.strip_suffix(".png").unwrap_or(name).to_owned();
    let ceiling = capture::REPEAT_CEILING;
    println!(
        "{} of {} stills changed past {} pixels or a summed {} ({} against {}):",
        found.changed.len(),
        found.changed.len() + found.same.len(),
        ceiling.pixels,
        ceiling.most,
        current.display(),
        accepted.display()
    );
    let mut faint_heading = false;
    for (name, by) in &found.changed {
        if capture::faint(by) && !faint_heading {
            faint_heading = true;
            println!(
                "  past it by the count alone, no pixel moved more than a summed {}, as cloud, \
                 smoke and the resolve's noise move them:",
                ceiling.most
            );
        }
        println!(
            "  {:<28} {:>9} pixels, most {}",
            stem(name),
            by.pixels,
            by.most
        );
    }
    for (what, names) in [
        ("missing, accepted but not taken", &found.missing),
        ("new, taken but never accepted", &found.new),
        ("at another size, not compared", &found.resized),
    ] {
        if !names.is_empty() {
            let names: Vec<String> = names.iter().map(|name| stem(name)).collect();
            println!("{what}: {}", names.join(", "));
        }
    }
    write_sheets(&found, [&accepted, &current], top, sheet, pairs);
    AppExit::Success
}

/// The contact sheet of `found`'s `top` changed stills, accepted beside new
/// at half size, to `sheet` or `<current>.diff.png`, and with `pairs` each
/// still beside its accepted one at full size in `current`.
#[cfg(not(target_arch = "wasm32"))]
fn write_sheets(
    found: &capture::StillsDiff,
    [accepted, current]: [&std::path::Path; 2],
    top: usize,
    sheet: Option<std::path::PathBuf>,
    pairs: bool,
) {
    use std::path::Path;

    let stem = |name: &str| name.strip_suffix(".png").unwrap_or(name).to_owned();
    let load = |dir: &Path, name: &str| capture::load_still(&dir.join(name)).ok();
    let rows: Vec<bevy::image::Image> = found
        .changed
        .iter()
        .take(top)
        .filter_map(|(name, _)| {
            let (before, after) = (load(accepted, name)?, load(current, name)?);
            capture::side_by_side(&[&capture::half(&before)?, &capture::half(&after)?])
        })
        .collect();
    if !rows.is_empty() {
        let path = sheet.unwrap_or_else(|| current.with_extension("diff.png"));
        let refs: Vec<&bevy::image::Image> = rows.iter().collect();
        match capture::stacked(&refs).map(|joined| capture::write_still(joined, &path)) {
            Some(Ok(())) => println!(
                "contact sheet of the top {}, accepted left and new right, in the order above: {}",
                rows.len(),
                path.display()
            ),
            Some(Err(error)) => println!("cannot write the contact sheet: {error}"),
            None => println!("the changed stills differ in size; no contact sheet"),
        }
    }
    if pairs {
        let both = found
            .changed
            .iter()
            .map(|(name, _)| name)
            .chain(&found.same);
        for name in both {
            let path = current.join(format!("{}.before-after.png", stem(name)));
            let written = load(accepted, name)
                .zip(load(current, name))
                .and_then(|(before, after)| capture::side_by_side(&[&before, &after]))
                .map(|joined| capture::write_still(joined, &path));
            match written {
                Some(Ok(())) => println!("before | after: {}", path.display()),
                Some(Err(error)) => println!("cannot write {}: {error}", path.display()),
                None => println!("{} and its accepted still differ in size", stem(name)),
            }
        }
        for name in &found.new {
            println!(
                "{}: nothing accepted to set it beside; {}",
                stem(name),
                current.join(name).display()
            );
        }
    }
}

/// `--where a,b`: each tour shot's feet as `X,Z` in the world, a line each,
/// for `just look` to ask the content step which houses to cook. A name the
/// tour has no shot for fails.
#[cfg(not(target_arch = "wasm32"))]
fn shots_where(list: &str) -> AppExit {
    let tour: Vec<capture::Shot> = capture::tour()
        .into_iter()
        .chain(capture::station_tour())
        .collect();
    for name in list.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        let Some(shot) = tour.iter().find(|shot| shot.name == name) else {
            eprintln!("no tour shot is called {name:?}");
            return AppExit::error();
        };
        println!("{},{}", shot.at[0], shot.at[1]);
    }
    AppExit::Success
}

/// What a run with a window has and a still does not: the panel, and a
/// start at the shot the options name, which a still would take instead.
fn dress_window(app: &mut App, options: &Options) {
    if let Some(shot) = options.shot.clone() {
        app.insert_resource(integration_game::page::Stand(shot));
    } else if let Some((at, yaw)) = options.place.inside().filter(|_| options.inside) {
        app.insert_resource(integration_game::page::Arrive { at, yaw });
    }
    if options.panel {
        app.add_plugins(integration_game::panel::plugin);
    }
}

fn main() -> AppExit {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let arguments: Vec<String> = std::env::args().skip(1).collect();
        if arguments.iter().any(|argument| argument == "--diff") {
            return diff(&arguments);
        }
        if let [flag, list] = arguments.as_slice()
            && flag == "--where"
        {
            return shots_where(list);
        }
    }
    let options = options();
    if let Some(dirs) = &options.compare {
        return compare(dirs);
    }
    let headless = options.headless();
    let mut app = App::new();
    if options.handheld {
        // Before the plugin, so the surface shader is compiled this way from
        // the first frame; changing it later recompiles every surface pipeline.
        // The phone's pool too; the haze goes with the tier (`air::drive_haze`).
        app.insert_resource(SurfaceQuality::HANDHELD)
            .insert_resource(ashlar_bevy::prelude::AshlarParticleBudget::HANDHELD);
    }
    if let Some(cascades) = options.cascades {
        app.insert_resource(cascades);
    }
    app.insert_resource(options.lens).insert_resource(
        options
            .tier
            .unwrap_or(integration_game::tier::Tier::of_build()),
    );
    add_host_plugins(&mut app, headless, options.size, options.place);
    // A phone draws loose things to 0.6 of their reach: a cup goes at 12 m.
    let thing_reach = if options.handheld { 0.6 } else { 1.0 };
    app.add_plugins((
        AshlarPlugin {
            thing_reach,
            ..AshlarPlugin::default()
        },
        SlicePlugin {
            headless,
            place: options.place,
        },
    ));
    add_weather(&mut app, &options);
    // After `AshlarPlugin`, whose cache and materials scatter draws with.
    add_scatter_and_water(&mut app, &options);
    if options.time.is_some() {
        app.add_plugins(bevy::render::diagnostic::RenderDiagnosticsPlugin)
            .init_resource::<integration_game::people::PeopleDrawn>();
    }
    // Given, it is the crowd, zero too: the metropolis has one of its own
    // when nothing is said.
    if let Some(crowd) = options.crowd {
        app.insert_resource(integration_game::people::Crowd(crowd));
    }
    if let Some(model) = options.model.clone() {
        app.insert_resource(model);
    }
    if let Some(near) = options.near {
        app.insert_resource(integration_game::people::near(near));
    }
    if let Some(scene) = options.scene.clone() {
        app.insert_resource(scene);
    }
    if let Some(dir) = options.film.as_ref().or(options.log.as_ref()) {
        let _ = std::fs::create_dir_all(dir);
        let mut plan = options.film_plan.clone();
        plan.dir = Some(dir.clone());
        app.insert_resource(plan)
            .add_plugins(integration_game::film::plugin);
    }
    if let Some(level) = options.levels {
        app.insert_resource(integration_game::people::only_at(level));
    }
    if let Some(name) = options.start_look() {
        let mut looks = app.world_mut().resource_mut::<look::Looks>();
        if !looks.select(name) {
            warn!("no look called {name:?}; the looks are {:?}", looks.names());
        }
    }
    let captures = options.captures();
    app.insert_resource(capture::Compares::new(options.compares()));
    if !headless {
        dress_window(&mut app, &options);
    }
    // play: begin. The game on top, and its stills under `--play-tour`. The
    // slice's own stills run without it, so they draw what they always drew.
    // The crate documentation says what goes with this block when it goes.
    if !headless || options.play_tour.is_some() {
        app.add_plugins(integration_game::play::PlayPlugin { hud: true });
    }
    app.add_plugins(integration_game::play::felling::ahead(options.fell));
    let captures = match &options.play_tour {
        Some(directory) => {
            app.add_plugins(integration_game::play::stills::plugin);
            integration_game::play::stills::captures(directory)
        }
        None => captures,
    };
    // play: end.
    if !captures.is_empty() {
        app.add_plugins(capture::plugin(captures))
            .insert_resource(options.mode());
    } else if headless {
        error!("nothing to capture; is the play block in `main.rs` gone?");
        return AppExit::error();
    }
    app.run()
}

/// Whether the air is drawn, and how much of the weather's wind blows.
fn add_weather(app: &mut App, options: &Options) {
    app.insert_resource(integration_game::air::AirOn(options.air))
        .insert_resource(integration_game::sky::Breeze(options.wind));
}

/// The settlement's grass and understory as instances, and water in
/// `ashlar-bevy`'s water material, each unless the options leave it out. The
/// desktop walks a mirrored ray through the frame for the far bank's
/// reflection; the handheld tier mirrors the sky alone and takes the smaller
/// detail.
fn add_scatter_and_water(app: &mut App, options: &Options) {
    app.add_plugins(scatter::plugin(options.scatter, options.handheld));
    if options.water {
        app.add_plugins(ashlar_bevy::water::WaterPlugin)
            .insert_resource(ashlar_bevy::water::WaterSettings {
                detail_side: if options.handheld { 128 } else { 256 },
                scene_reflections: if options.handheld { 0 } else { 12 },
                ..default()
            });
    }
}
