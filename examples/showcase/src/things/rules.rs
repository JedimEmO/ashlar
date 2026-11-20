//! The reference dress rules: what each piece of furniture gets put on it.
//!
//! A rule names a catalogue item, one of its sockets (or every socket with a prefix) and an
//! arrangement of roles; a kit makes the roles a style. The village rules dress the
//! household catalogue: books along every bookcase shelf, a place setting at every seat of
//! a table, an open book and a stack on a study desk, a stack on a chest whose lid is fixed,
//! cups along a dresser's rack. The sci-fi rules name the kit's furniture, for a game that
//! furnishes its hab with a catalogue of its own; the showcase's own sci-fi rooms are placed
//! by hand and dressed with [`ashlar_things::on_surface`].

use std::collections::BTreeMap;
use std::f64::consts::FRAC_PI_2;

use ashlar::furnish::RoomKind;
use ashlar_things::{Arrangement, DressRule, SettingItem};

use super::Style;

/// A row of `role` along a shelf.
fn row(role: &str, fill: [f64; 2], lean: f64, lying: f64) -> Arrangement {
    Arrangement::Row {
        role: role.into(),
        fill,
        gap: [0.0005, 0.004],
        lean,
        lying,
    }
}

/// A place setting: a plate in front of the seat, a fork to the sitter's left, a knife and
/// spoon to the right, a cup above the knife; a jug and a bowl down the middle.
fn settings() -> Arrangement {
    let item = |role: &str, at: [f64; 2], turn: f64| SettingItem {
        role: role.into(),
        at,
        turn,
    };
    Arrangement::Settings {
        seat: "seat".into(),
        setting: vec![
            item("plate", [0.0, 0.17], 0.0),
            item("fork", [0.17, 0.16], FRAC_PI_2),
            item("knife", [-0.165, 0.16], FRAC_PI_2),
            item("spoon", [-0.2, 0.16], FRAC_PI_2),
            item("cup", [-0.2, 0.34], 0.0),
        ],
        centre: vec!["jug".into(), "bowl".into()],
    }
}

/// The reference rules of a style.
#[must_use]
pub fn rules(style: Style) -> Vec<DressRule> {
    use RoomKind::{Bedroom, Hall, Kitchen, Living, Store, Study};
    let rule =
        |id: &str, host: &str, socket: &str, rooms: &[RoomKind], arrangement, chance| DressRule {
            id: id.into(),
            host: host.into(),
            socket: socket.into(),
            rooms: rooms.to_vec(),
            arrangement,
            chance,
        };
    let open = BTreeMap::from([("state".to_owned(), "open".to_owned())]);
    match style {
        Style::Village => vec![
            rule(
                "shelf-books",
                "bookshelf",
                "shelf-",
                &[],
                row("book", [0.6, 0.95], 0.5, 0.15),
                1.0,
            ),
            rule(
                "table-settings",
                "table-set",
                "top",
                &[Kitchen, Living],
                settings(),
                1.0,
            ),
            rule(
                "desk-book",
                "desk",
                "top",
                &[Study],
                Arrangement::Single {
                    role: "book".into(),
                    state: open,
                    turn: 0.25,
                },
                1.0,
            ),
            rule(
                "desk-stack",
                "desk",
                "top",
                &[Study],
                Arrangement::Stack {
                    role: "book".into(),
                    count: [1, 4],
                    skew: 0.25,
                },
                0.7,
            ),
            rule(
                "chest-top",
                "chest",
                "lid-top",
                &[Hall, Bedroom, Store],
                Arrangement::Stack {
                    role: "book".into(),
                    count: [1, 3],
                    skew: 0.3,
                },
                0.5,
            ),
            rule(
                "dresser-cups",
                "dresser",
                "shelf-",
                &[Kitchen],
                row("cup", [0.3, 0.6], 0.0, 0.0),
                0.7,
            ),
        ],
        Style::Scifi => vec![
            rule(
                "shelf-cartridges",
                "shelving",
                "shelf-",
                &[],
                row("shelf-item", [0.5, 0.9], 0.3, 0.1),
                1.0,
            ),
            rule("table-settings", "table", "top", &[], settings(), 1.0),
            rule(
                "console-slate",
                "console",
                "top",
                &[],
                Arrangement::Single {
                    role: "book".into(),
                    state: BTreeMap::new(),
                    turn: 0.3,
                },
                1.0,
            ),
        ],
    }
}
