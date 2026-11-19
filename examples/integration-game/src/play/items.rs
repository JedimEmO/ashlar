//! Taking from containers and eating from the inventory.
//!
//! The panels hold no game state: a click or a key writes a [`PanelAction`],
//! and [`apply`] moves the items. Every move says what it did in a [`Say`]
//! line.
use bevy::prelude::*;

use super::{
    Containers, FATIGUE_MAX, Fatigue, Inventory, ItemId, Panel, PanelAction, PanelKind, PlaySet,
    Say, item, named,
};

/// Registers [`apply`], after `E`, `Tab` and `Space` have been read.
pub fn plugin(app: &mut App) {
    app.add_systems(Update, apply.in_set(PlaySet::Act).after(super::target::act));
}

/// Items as one line: "a hank of twine, 2 copper bits".
#[must_use]
pub fn listed(items: &[(ItemId, u32)]) -> String {
    items
        .iter()
        .map(|&(id, count)| named(id, count))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Apply each [`PanelAction`]: take one or everything from the open
/// container, eat one of something, or close the panel.
pub fn apply(
    mut actions: MessageReader<PanelAction>,
    mut panel: ResMut<Panel>,
    mut containers: ResMut<Containers>,
    mut inventory: ResMut<Inventory>,
    mut fatigue: ResMut<Fatigue>,
    mut say: MessageWriter<Say>,
) {
    for action in actions.read() {
        let open = match &panel.0 {
            Some(PanelKind::Container { state, .. }) => containers.0.get_mut(state),
            _ => None,
        };
        match (action, open) {
            (&PanelAction::Take(id), Some(stock)) => {
                if stock.take(id, 1) == 1 {
                    inventory.0.add(id, 1);
                    say.write(Say(format!("Taken: {}.", named(id, 1))));
                }
            }
            (PanelAction::TakeAll, Some(stock)) => {
                let taken = stock.drain();
                if taken.is_empty() {
                    say.write(Say("Nothing inside.".to_owned()));
                    continue;
                }
                for &(id, count) in &taken {
                    inventory.0.add(id, count);
                }
                say.write(Say(format!("Taken: {}.", listed(&taken))));
            }
            (PanelAction::Eat(id), _) => {
                let Some(food) = item(id).filter(|food| food.eat > 0.0) else {
                    continue;
                };
                if inventory.0.take(food.id, 1) == 1 {
                    fatigue.value = (fatigue.value + food.eat).min(FATIGUE_MAX);
                    say.write(Say(format!("You eat {}.", food.name)));
                }
            }
            (PanelAction::Close, _) => panel.0 = None,
            _ => {}
        }
    }
}
