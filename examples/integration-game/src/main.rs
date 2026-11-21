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
//! | Left click | Strike what the crosshair is on (a crate, the loose wall) |
//! | `Tab` | What you carry |
//! | `Z` (hold) | Rest; the day runs on an hour a second |
//! | `B` | Head bob off and on |
//! | `R` | Bring a storm in or out |
//! | `T`, `[` `]`, `N` | Pause the day, move it an hour, jump between noon and night |
//! | `P` | Portal culling off and on |
//! | `F` | Fly the camera free of the walker, `Space` and `C` up and down |
//! | `F3` | The debug line |
//! | `F4` | Step the look: plain, soft, heavy |
//!
//! `--handheld` draws with `SurfaceQuality::HANDHELD`, the handheld particle
//! pool and no haze. `--look NAME` starts in that look, `soft` by default.
//! `--tour <dir>` takes its 50 stills
//! headless and exits, and `--shots a,b` takes only those of them; `--shot
//! <name> --screenshot <path>` takes one, and `--screenshot <path>` with `--at
//! X,Z`, `--yaw DEG`, `--pitch DEG`, `--lift M` (the camera above the eye),
//! `--hour H`, `--storm 0|1` and `--doors open|shut` takes any. `--looks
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
//! `--size WxH` draws them at another size. `--air off` takes the haze and
//! every emitter away, for an A/B of what they cost. `--cascades
//! COUNT,FIRST[,MAP[,DEPTH_BIAS,NORMAL_BIAS]]` tries other sun shadow
//! cascades.
//!
//! `--lens all|none|temporal,shadows,focus,metering,film` draws only those
//! parts of the lens, `all` by default; `none` is the frame before the lens.
//! `--ghost <dir>` takes a swinging door, a turn and drifting motes against
//! the same state held, and fails past each one's ceiling. `--compare <a>
//! <b>` compares every still of one directory with the other's and exits
//! nonzero if a still is missing or differs by more than
//! `capture::REPEAT_CEILING`.
//!
//! The play layer is one block in `main`, between `// play: begin` and
//! `// play: end`. Delete it, `src/play/`, `pub mod play;` in `lib.rs`, and
//! `tests/play.rs` and `tests/hud.rs`, and what is left is the bare slice.
use ashlar_bevy::prelude::{AshlarPlugin, SurfaceQuality};
use bevy::{asset::AssetMetaCheck, prelude::*};
use integration_game::{ASSETS, Options, SlicePlugin, capture, look};

/// The options from the command line. An argument it does not know is
/// ignored with a warning.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_lines, reason = "one short arm an argument")]
fn options() -> Options {
    use integration_game::capture::{Doors, Shot};
    use std::path::PathBuf;

    let mut options = Options::default();
    let mut shot: Option<Shot> = None;
    let mut arguments = std::env::args().skip(1);
    let number = |value: Option<String>| value.and_then(|v| v.parse::<f32>().ok());
    while let Some(argument) = arguments.next() {
        let custom =
            |shot: &mut Option<Shot>| shot.get_or_insert_with(Shot::spawn).name = "custom".into();
        match argument.as_str() {
            "--handheld" => options.handheld = true,
            "--screenshot" => options.screenshot = arguments.next().map(PathBuf::from),
            "--tour" => options.tour = arguments.next().map(PathBuf::from),
            "--flicker" => options.flicker = arguments.next().map(PathBuf::from),
            "--flicker-ceiling" => {
                options.flicker_ceiling = arguments.next().and_then(|v| v.parse().ok());
            }
            "--time" => options.time = arguments.next().map(PathBuf::from),
            "--air" => options.air = arguments.next().as_deref() != Some("off"),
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
    options.shot = shot;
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

/// A browser has no command line.
#[cfg(target_arch = "wasm32")]
fn options() -> Options {
    Options::default()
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
fn add_host_plugins(app: &mut App, headless: bool, size: Option<[u32; 2]>) {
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
            title: "ashlar — the settlement".into(),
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

fn main() -> AppExit {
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
    app.insert_resource(options.lens);
    add_host_plugins(&mut app, headless, options.size);
    // A phone draws loose things to 0.6 of their reach: a cup goes at 12 m.
    let thing_reach = if options.handheld { 0.6 } else { 1.0 };
    app.add_plugins((
        AshlarPlugin {
            thing_reach,
            ..AshlarPlugin::default()
        },
        SlicePlugin { headless },
    ))
    .insert_resource(integration_game::air::AirOn(options.air));
    if options.time.is_some() {
        app.add_plugins(bevy::render::diagnostic::RenderDiagnosticsPlugin);
    }
    if let Some(name) = options.start_look() {
        let mut looks = app.world_mut().resource_mut::<look::Looks>();
        if !looks.select(name) {
            warn!("no look called {name:?}; the looks are {:?}", looks.names());
        }
    }
    let captures = options.captures();
    app.insert_resource(capture::Compares::new(options.compares()));
    // play: begin. The game on top, and its stills under `--play-tour`. The
    // slice's own stills run without it, so they draw what they always drew.
    // The crate documentation says what goes with this block when it goes.
    if !headless || options.play_tour.is_some() {
        app.add_plugins(integration_game::play::PlayPlugin { hud: true });
    }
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
