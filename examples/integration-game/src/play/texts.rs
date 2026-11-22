//! The books and notes on the slice's shelves.
//!
//! The settlement has five, each a title and a short body. The warden's note
//! is the one that matters: it says where the keep's key is. The journal lies
//! open on the brick house's study desk, and the notices are pinned to the
//! board on the common.
//!
//! The station's five are on its consoles, one for each room that has one
//! ([`station::console_text`](super::station::console_text)). The engineer's
//! shift log is the one that matters there: it says the bridge card is in her
//! cabin's locker.
use super::TextId;

/// A readable text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text {
    /// Its id.
    pub id: TextId,
    /// Its title, for the reading panel.
    pub title: &'static str,
    /// Its body.
    pub body: &'static str,
}

/// Every text.
pub const TEXTS: &[Text] = &[
    Text {
        id: "mill-ledger",
        title: "Mill ledger, thaw",
        body: "Third week of thaw. Wind on four days, none on the rest; \
               the sails stood still from the sixth to the ninth.\n\n\
               Ground for the cottage: two sacks of rye, one of barley.\n\
               Ground for the keep: five sacks of rye, paid in salt.\n\
               Owed by the bridge-warden: three sacks, since autumn. \
               He says the river took his cart. The river takes a lot of carts.\n\n\
               The upper stone is wearing thin on the east side. \
               Ask the mason before the summer, not after.",
    },
    Text {
        id: "wardens-note",
        title: "A note, folded small",
        body: "Bren,\n\n\
               I am away to the market until the new moon. \
               The keep stays locked; I have the gate key on me.\n\n\
               The spare is in the chest upstairs, under the blanket, \
               where nobody looks. If the yard needs seeing to, let yourself in, \
               and lock it again behind you.\n\n\
               Do not leave the postern on the latch. \
               You did last time, and the goats were in the hall by morning.\n\n\
               The warden",
    },
    Text {
        id: "gate-orders",
        title: "Standing orders",
        body: "1. The gate is barred at dusk and opened at first light. \
               Not before, whoever knocks.\n\n\
               2. The postern is not to be left on the latch. \
               It is locked, or it is watched.\n\n\
               3. Crates in the yard are counted every seventh day. \
               A broken crate is reported, with what was in it.\n\n\
               4. The wall by the old breach is not to be climbed. \
               It is loose, and it will not hold a grown man twice.\n\n\
               5. The spare key does not leave the cottage.",
    },
    Text {
        id: "open-journal",
        title: "A journal, left open",
        body: "Rain since the fair. The roof over the back bedroom lets it in \
               at the chimney again; a bowl under it, and another under that.\n\n\
               Paid the baker for the month in eggs, which he took, and in \
               opinions, which he did not.\n\n\
               The stone-house people have a new chest at the foot of their bed, \
               bound in iron, as if anyone here had anything worth the iron.\n\n\
               Must write to my sister before the road closes. \
               Must find the good pen first.",
    },
    Text {
        id: "notices",
        title: "Notices on the board",
        body: "WANTED: a boy to mind geese, the miller's lane. Fed, and a bit at \
               the month's end if the geese are all there at it.\n\n\
               The bridge is to be closed for its stones to be seen to after the \
               fair. Carts by the ford, and mind the ford.\n\n\
               Lost: a grey shawl, hand-woven, between the well and the stone house. \
               The weaver will know it, having made it.\n\n\
               Loaves on the stall every morning but the seventh. \
               What is left by noon goes to the keep.\n\n\
               Whoever took the well's bucket: bring it back.",
    },
    Text {
        id: "dock-log",
        title: "Dock log",
        body: "Berth 1: shuttle Kestrel, docked and sealed. Collar pressure \
               holds at 101 kPa; outer seal checked at the change of shift.\n\n\
               Cargo in: twelve crates of hydroponic medium, four of filters, \
               one of coffee, which is not on the manifest and is not \
               to be asked about.\n\n\
               The inner airlock door drags on its track again. \
               It closes; it closes slowly. Logged for engineering, third time.\n\n\
               Next supply run in nineteen days. Suits back in the lockers \
               after use, charged, or the dock master hears of it.",
    },
    Text {
        id: "shift-log",
        title: "Engineering, shift log",
        body: "0600. Reactor steady at 62 percent. Coolant loop B a degree warm; \
               the manifold valve by the south wall is stiff. Freed it.\n\n\
               0940. Breaker for the works and the hab tested and reset. \
               Emergency lights come up in under a second. Good.\n\n\
               1310. Pilot asked for the bridge card back. It is in my locker, \
               in my cabin, where it was last week and the week before. \
               The locker in the corner by the desk. I am not walking it up.\n\n\
               1500. Strip in the hab corridor, bay four, flickering. \
               Not a fault in the strip. Looking at the feed.",
    },
    Text {
        id: "hydro-schedule",
        title: "Hydroponics, this week",
        body: "Racks south: lettuce, day 14 of 28. Mist at 06, 12 and 18.\n\
               Racks middle: herbs and dwarf beans. Pinch out the beans. \
               Do not pinch out the herbs; they are not beans.\n\
               Racks north: seedlings. Grow lights on 18 hours, off 6.\n\n\
               Seed bench 2 is for seed. It is not for mugs.\n\n\
               The mister on the north wall drips when the hab's air \
               is cycled. That is condensation and not a leak, \
               and I have checked twice.",
    },
    Text {
        id: "orbital-note",
        title: "Orbital note",
        body: "Orbit: 412 by 418 km, inclination 51 degrees, period 92 minutes. \
               Next station-keeping burn in six days, 0.4 metres a second, \
               prograde.\n\n\
               The terminator crosses the north viewports every 46 minutes. \
               Night side city lights on the eastern continent; the storm \
               over the southern ocean is in its third day.\n\n\
               Shuttle Kestrel is cleared to undock on the pilot's word. \
               Bridge stays locked when nobody is on it. \
               The card stays with whoever has the watch.",
    },
    Text {
        id: "galley-menu",
        title: "Galley, this week",
        body: "Breakfast: oats, reconstituted, with whatever the hydroponics \
               can spare. Coffee, while the coffee lasts.\n\n\
               Midday: bean stew. Lettuce on day 28, not before.\n\n\
               Evening: the rations from the dock's last run, in rotation. \
               Number four is not to be skipped. Everyone skips number four.\n\n\
               Trays back on the pass. Mugs back in the galley, \
               not on the seed bench.",
    },
];

/// The text `id`.
#[must_use]
pub fn text(id: &str) -> Option<&'static Text> {
    TEXTS.iter().find(|text| text.id == id)
}
