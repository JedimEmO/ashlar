//! Prints the best repeating stretch of each take given, for its sidecar's `window`.
//!
//! ```text
//! cargo run -p ashlar-people-anim --example find_loop -- 0.4 take.npz [take.npz ...]
//! ```
//!
//! The first argument is the least speed the loop may have, in metres a second.

use std::{env, fs, process::ExitCode};

use ashlar_people_anim::{Motion, find_loop};

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(min_speed) = args.next().and_then(|speed| speed.parse::<f32>().ok()) else {
        eprintln!("usage: find_loop MIN_SPEED take.npz [take.npz ...]");
        return ExitCode::FAILURE;
    };
    for path in args {
        let motion = fs::read(&path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| Motion::from_npz(&bytes).map_err(|error| error.to_string()));
        match motion.map(|motion| find_loop(&motion, 0.8..=3.2, min_speed)) {
            Ok(Some(found)) => println!(
                "{path}: window [{:.2}, {:.2}], {:.2} m/s, seam {:.3} m, unsteady {:.2}",
                found.start, found.end, found.speed, found.seam, found.unsteady
            ),
            Ok(None) => println!("{path}: no loop at {min_speed} m/s or more"),
            Err(error) => println!("{path}: {error}"),
        }
    }
    ExitCode::SUCCESS
}
