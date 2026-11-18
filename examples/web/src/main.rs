//! The demo's entry point: options from the command line natively, and from
//! the page's query string in a browser, so `?scene=city-alley&night=1` opens
//! the demo on one view.
use ashlar_web::{Doors, LodView, Maps, Options, Quality};

/// Fold one `key`/`value` pair into the options. Both sources speak the same
/// keys, so a native flag and a query parameter are one vocabulary.
fn set(options: &mut Options, key: &str, value: &str) -> Result<(), String> {
    let number = |value: &str| {
        value
            .parse::<i32>()
            .map_err(|_| format!("{key} wants a whole number, not {value:?}"))
    };
    match key {
        "scene" => {
            if !ashlar_web::catalog::SCENES
                .iter()
                .any(|scene| scene.name == value)
            {
                return Err(format!(
                    "unknown scene {value:?}; see --help for scene names"
                ));
            }
            options.scene = Some(value.to_owned());
        }
        "night" => options.night = Some(value != "0" && value != "false"),
        "day" => options.night = Some(value == "0" || value == "false"),
        "material" => options.material = Some(value.to_owned()),
        "param" => {
            let (name, value) = value
                .split_once('=')
                .ok_or_else(|| format!("param wants name=value, not {value:?}"))?;
            options.params.push((name.to_owned(), value.to_owned()));
        }
        "storey" => options.max_storey = Some(number(value)?),
        "interior" => options.hide_exterior = value != "0" && value != "false",
        "lod" => {
            options.lod = match value {
                "bands" => LodView::Bands,
                "tint" => LodView::Tint,
                level => LodView::Force(
                    usize::try_from(number(level)?)
                        .map_err(|_| format!("lod wants bands, tint or a level, not {level:?}"))?,
                ),
            }
        }
        "walk" => options.walk = value != "0" && value != "false",
        "quality" => {
            options.quality = match value {
                "full" => Quality::Full,
                "handheld" => Quality::Handheld,
                _ => return Err(format!("quality wants full or handheld, not {value:?}")),
            }
        }
        "maps" => {
            options.maps = match value {
                "auto" => Maps::Auto,
                "raw" => Maps::Raw,
                "bc" => Maps::BlockCompressed,
                "astc" => Maps::Astc,
                _ => return Err(format!("maps wants auto, raw, bc or astc, not {value:?}")),
            }
        }
        "doors" => {
            options.doors = Some(match value {
                "open" => Doors::Open,
                "shut" => Doors::Shut,
                _ => return Err(format!("doors wants open or shut, not {value:?}")),
            });
        }
        "break" => {
            if value != "all" {
                return Err(format!("break wants all, not {value:?}"));
            }
            options.break_all = true;
        }
        "assets" => options.assets = Some(value.to_owned()),
        "screenshot" => options.screenshot = Some(value.to_owned()),
        _ => return Err(format!("unknown option {key:?}")),
    }
    Ok(())
}

/// `--key value` pairs, and `--night`, `--day`, `--interior` and `--walk`
/// alone.
#[cfg(not(target_arch = "wasm32"))]
fn options() -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let key = flag
            .strip_prefix("--")
            .ok_or_else(|| format!("expected --option, found {flag:?}"))?;
        let value = if matches!(key, "night" | "day" | "interior" | "walk") {
            "1".to_owned()
        } else {
            args.next()
                .ok_or_else(|| format!("--{key} wants a value"))?
        };
        set(&mut options, key, &value)?;
    }
    Ok(options)
}

/// The query string, `?scene=metropolis&night=0`. A key the demo does not
/// know is ignored rather than refused: a link somebody pasted with a stray
/// tracking parameter should still open.
#[cfg(target_arch = "wasm32")]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the native reader's signature, which can refuse a flag"
)]
fn options() -> Result<Options, String> {
    let window = web_sys::window();
    let search = window
        .as_ref()
        .and_then(|window| window.location().search().ok())
        .unwrap_or_default();
    // A finger for a pointer is a phone or a tablet; a link's own `quality`
    // is read after, so it wins.
    let handheld = window
        .and_then(|window| window.match_media("(pointer: coarse)").ok().flatten())
        .is_some_and(|query| query.matches());
    let mut options = Options {
        quality: if handheld {
            Quality::Handheld
        } else {
            Quality::Full
        },
        ..Options::default()
    };
    query_options(&mut options, &search);
    Ok(options)
}

#[cfg(any(target_arch = "wasm32", test))]
fn query_options(options: &mut Options, search: &str) {
    for (key, value) in form_urlencoded::parse(search.trim_start_matches('?').as_bytes()) {
        if key == "assets" || key == "screenshot" {
            continue;
        }
        if let Err(error) = set(options, &key, &value) {
            tracing::warn!("{error}");
        }
    }
}

fn main() {
    #[cfg(not(target_arch = "wasm32"))]
    if matches!(std::env::args().nth(1).as_deref(), Some("--help" | "-h")) {
        println!(
            "ashlar-web — explorable buildings and materials

Usage: ashlar-web [OPTIONS]

  --scene NAME        Open a scene (listed below)
  --night, --day       Set lighting
  --material NAME     Open the material gallery
  --param NAME=VALUE   Override a parameter; repeat for multiple parameters
  --storey NUMBER     Hide higher storeys
  --interior          Hide exterior geometry
  --lod bands|tint|N   Show distance bands, tint levels, or force a level
  --walk              Start at street level
  --quality NAME      Draw as for a desktop (full) or a phone (handheld)
  --maps auto|raw|bc|astc
                      Load the raw, BC or ASTC maps (auto: by adapter)
  --doors open|shut   Start every door and sliding gate open or shut
  --break all         Start with everything that breaks broken
  --assets PATH       Asset root (default: target/web/assets)
  --screenshot PATH   Capture a loaded frame and exit
  -h, --help          Show this help

Bake the assets first with `just site`.

Scenes:"
        );
        for scene in ashlar_web::catalog::SCENES {
            println!("  {}", scene.name);
        }
        return;
    }
    match options() {
        Ok(options) => {
            ashlar_web::app(options).run();
        }
        Err(error) => {
            eprintln!("ashlar-web: {error}");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_decodes_colours_and_repeated_overrides_and_ignores_native_paths() {
        let mut options = Options::default();
        query_options(
            &mut options,
            "?scene=city%2Dalley&param=color%3D0.2%2C0.3%2C0.4&param=wear%3D0.8&night&assets=%2Ftmp&screenshot=out.png&quality=handheld&maps=raw",
        );
        assert_eq!(options.scene.as_deref(), Some("city-alley"));
        assert_eq!(
            options.params,
            [
                ("color".into(), "0.2,0.3,0.4".into()),
                ("wear".into(), "0.8".into())
            ]
        );
        assert_eq!(options.night, Some(true));
        assert_eq!(options.quality, Quality::Handheld);
        assert_eq!(options.maps, Maps::Raw);
        assert!(options.assets.is_none());
        assert!(options.screenshot.is_none());
    }

    #[test]
    fn maps_names_each_copy() {
        let mut options = Options::default();
        for (value, maps) in [
            ("auto", Maps::Auto),
            ("raw", Maps::Raw),
            ("bc", Maps::BlockCompressed),
            ("astc", Maps::Astc),
        ] {
            set(&mut options, "maps", value).expect("a copy");
            assert_eq!(options.maps, maps);
        }
        assert!(set(&mut options, "maps", "etc2").is_err());
    }

    #[test]
    fn doors_and_breaks_are_read_for_a_capture() {
        let mut options = Options::default();
        query_options(&mut options, "?scene=keep-yard&doors=shut&break=all");
        assert_eq!(options.scene.as_deref(), Some("keep-yard"));
        assert_eq!(options.doors, Some(Doors::Shut));
        assert!(options.break_all);
        set(&mut options, "doors", "open").expect("open is a state");
        assert_eq!(options.doors, Some(Doors::Open));
        assert!(set(&mut options, "doors", "ajar").is_err());
        assert!(set(&mut options, "break", "some").is_err());
    }

    #[test]
    fn an_unknown_scene_is_an_error_instead_of_a_silent_default() {
        assert!(set(&mut Options::default(), "scene", "city-ally").is_err());
    }
}
