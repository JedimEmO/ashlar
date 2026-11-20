//! The content step of a small game: a streamed settlement of terrain,
//! buildings, trees and rocks, cooked into the game's assets.
//!
//! ```text
//! cargo run --release -p integration-content                      # maps as baked
//! cargo run --release -p integration-content --features bc,astc   # and BC and ASTC copies
//! cargo run --release -p integration-game
//! ```
//!
//! The step itself is the library's [`cook`]; this binary picks its outputs
//! and says what it wrote. The world goes to `world/`: a manifest, one
//! terrain file per chunk, one file per building and prop, and the two trees'
//! impostor atlases. The first run bakes everything, which took 76 s on three
//! threads of a desktop with `--features bc`; later runs replay the cache
//! under `target/integration-content/cache` and took 3.3 s.
//!
//! The maps go to `materials/` as baked, which every device samples. Built
//! with `--features bc`, the step also writes `materials-bc/`: BC7, BC5 and
//! BC6H, a quarter of the memory on a desktop GPU, and nothing a phone can
//! sample. With `--features astc` it writes `materials-astc/`: ASTC 4x4, a
//! quarter of the memory on a phone, which most desktop GPUs cannot sample.
//! The game loads the copy `MapCopy::best` names for its adapter among the
//! ones that are there, and the raw one when that copy will not load. The
//! impostor atlases are written once, raw, so every adapter can sample them.
use std::num::NonZeroUsize;
use std::path::Path;
use std::time::Instant;

use anyhow::Result;
use ashlar_content::{Content, MaterialOutput, TextureEncoding};
use integration_content::{ASSETS, CookOptions, cook};

/// Where the content step keeps its bakes and meshings between runs: the
/// workspace's target directory, which nothing ships.
const CACHE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../target/integration-content/cache"
);

/// Bytes as megabytes, for a progress line.
#[expect(
    clippy::cast_precision_loss,
    reason = "a progress line, to one decimal"
)]
fn megabytes(bytes: usize) -> f64 {
    bytes as f64 / 1e6
}

fn main() -> Result<()> {
    // Three threads: the step is a background job on a developer's machine,
    // and a cache makes every run after the first quick anyway.
    let content = Content::new(ASSETS)
        .resolution(Some(512))
        .threads(NonZeroUsize::new(3))
        .cache(Some(CACHE));
    let mut outputs = vec![MaterialOutput {
        directory: "materials",
        encoding: TextureEncoding::Raw,
    }];
    for (wanted, directory, encoding) in [
        (
            cfg!(feature = "bc"),
            "materials-bc",
            TextureEncoding::BlockCompressed,
        ),
        (
            cfg!(feature = "astc"),
            "materials-astc",
            TextureEncoding::Astc,
        ),
    ] {
        if wanted {
            outputs.push(MaterialOutput {
                directory,
                encoding,
            });
        } else {
            // A copy left by an earlier run with the feature would be loaded
            // in place of the maps this run wrote.
            let stale = Path::new(ASSETS).join(directory);
            if stale.exists() {
                std::fs::remove_dir_all(&stale)?;
            }
        }
    }

    let started = Instant::now();
    let cooked = cook(
        &content,
        &CookOptions {
            outputs: &outputs,
            impostors: true,
        },
    )?;
    let world = &cooked.world;
    let directories: Vec<&str> = outputs.iter().map(|output| output.directory).collect();
    println!(
        "{} chunks; {} files ({} terrain, {} structures, {} props) and {}, {:.1} MB",
        world.chunks_written,
        world.chunks_written + world.structures_written + world.props_written,
        world.chunks_written,
        world.structures_written,
        world.props_written,
        world.manifest_path,
        megabytes(world.bytes)
    );
    println!(
        "{} loose thing files under {}, {:.1} MB",
        cooked.things.len(),
        integration_content::houses::THINGS_DIR,
        megabytes(cooked.things.iter().map(|thing| thing.bytes).sum())
    );
    println!(
        "{} bound materials into {}; maps and impostors {:.1} MB",
        cooked.bound.len(),
        directories.join(" and "),
        megabytes(cooked.material_bytes)
    );
    println!("content step: {:.1?}", started.elapsed());
    Ok(())
}
