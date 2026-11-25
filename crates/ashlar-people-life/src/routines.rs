//! Routines a village can start from.
//!
//! Each is a list of tasks with the hours they are open. A walk across a village takes an
//! hour or two of a day that runs in 24 minutes, so a task is given a length that reads
//! well beside one: a spell of work is two or three hours of the clock. A game is free to write its
//! own: a [`Routine`] is data, and travels in the village's file.

use crate::village::{
    Activity::{
        Browse, Chat, Chop, DrawWater, Eat, Guard, Hammer, Hoe, Housework, Rest, Sell, Sit,
        Stretch, Sweep, TendLamp, Watch, Weed,
    },
    Routine, Task,
    Where::{Anywhere, Home, Round, Work},
};

impl Routine {
    /// Up before the sun, on the land until the evening, and on the green after.
    #[must_use]
    pub fn farmer() -> Self {
        Self {
            wake: 5.25,
            bed: 21.0,
            tasks: vec![
                Task::new(DrawWater, Anywhere, [5.0, 8.0], [20.0, 35.0])
                    .weight(6.0)
                    .times(1),
                Task::new(Hoe, Work, [5.5, 11.5], [90.0, 180.0]).weight(5.0),
                Task::new(Weed, Work, [6.0, 17.5], [70.0, 140.0]).weight(3.0),
                Task::new(Stretch, Work, [8.0, 17.0], [6.0, 10.0]).weight(0.6),
                Task::new(Eat, Home, [11.5, 13.0], [40.0, 70.0]).must(),
                Task::new(Hoe, Work, [13.0, 17.0], [90.0, 180.0]).weight(4.0),
                Task::new(Chop, Home, [15.0, 18.5], [60.0, 110.0])
                    .weight(2.0)
                    .times(1),
                Task::new(Chat, Anywhere, [17.0, 20.0], [60.0, 150.0]).weight(5.0),
                Task::new(Rest, Anywhere, [17.0, 20.0], [30.0, 60.0]).weight(1.5),
                Task::new(Eat, Home, [18.5, 20.5], [40.0, 70.0]).must(),
            ],
        }
    }

    /// The house first, then errands, and a good deal of the day in talk.
    #[must_use]
    pub fn villager() -> Self {
        Self {
            wake: 6.25,
            bed: 21.5,
            tasks: vec![
                Task::new(Sweep, Home, [6.5, 10.0], [45.0, 80.0])
                    .weight(5.0)
                    .times(1),
                Task::new(DrawWater, Anywhere, [6.5, 10.0], [20.0, 35.0])
                    .weight(5.0)
                    .times(1),
                Task::new(Browse, Anywhere, [8.0, 16.5], [25.0, 50.0])
                    .weight(3.0)
                    .times(2),
                Task::new(Weed, Home, [8.0, 17.0], [70.0, 140.0])
                    .weight(2.0)
                    .times(2),
                Task::new(Housework, Home, [8.0, 17.0], [60.0, 120.0]).weight(2.0),
                Task::new(Chat, Anywhere, [9.0, 20.5], [60.0, 150.0]).weight(3.0),
                Task::new(Eat, Home, [12.0, 13.5], [40.0, 70.0]).must(),
                Task::new(Sit, Anywhere, [13.0, 20.0], [90.0, 200.0]).weight(1.5),
                Task::new(DrawWater, Anywhere, [16.0, 18.5], [20.0, 35.0])
                    .weight(2.0)
                    .times(1),
                Task::new(Eat, Home, [18.5, 20.5], [40.0, 70.0]).must(),
            ],
        }
    }

    /// Sets out a stall in the morning and keeps it until the light goes.
    #[must_use]
    pub fn merchant() -> Self {
        Self {
            wake: 6.5,
            bed: 22.0,
            tasks: vec![
                Task::new(Sweep, Work, [6.75, 8.5], [45.0, 80.0])
                    .weight(3.0)
                    .times(1),
                Task::new(Sell, Work, [7.5, 12.5], [150.0, 300.0]).weight(20.0),
                Task::new(Eat, Home, [12.5, 13.5], [40.0, 70.0]).must(),
                Task::new(Sell, Work, [13.0, 18.0], [150.0, 300.0]).weight(20.0),
                Task::new(Stretch, Work, [9.0, 17.5], [6.0, 10.0]).weight(1.0),
                Task::new(Chat, Anywhere, [18.0, 21.0], [60.0, 150.0]).weight(4.0),
                Task::new(Eat, Home, [19.0, 21.0], [40.0, 70.0]).must(),
            ],
        }
    }

    /// Stands the posts by day, with a look in at the green between them, and sees to
    /// the lamps at either end of it.
    #[must_use]
    pub fn guard() -> Self {
        Self {
            wake: 5.75,
            bed: 22.5,
            tasks: vec![
                // Out with the lamps at first light, and round to light them before dark.
                Task::new(TendLamp, Round, [5.9, 6.4], [6.0, 9.0]).must(),
                Task::new(TendLamp, Round, [15.5, 16.0], [6.0, 9.0]).must(),
                Task::new(Guard, Work, [6.0, 22.0], [120.0, 240.0]).weight(10.0),
                Task::new(Watch, Anywhere, [6.0, 22.0], [20.0, 40.0]).weight(3.0),
                Task::new(Eat, Home, [12.0, 13.5], [40.0, 70.0]).must(),
                Task::new(Chat, Anywhere, [16.0, 21.0], [60.0, 150.0])
                    .weight(1.5)
                    .times(2),
                Task::new(Eat, Home, [19.0, 20.5], [40.0, 70.0]).must(),
            ],
        }
    }

    /// Sleeps by day and stands watch from dusk to first light, with a meal at midnight.
    #[must_use]
    pub fn night_watch() -> Self {
        Self {
            wake: 17.5,
            bed: 7.0,
            tasks: vec![
                Task::new(Eat, Home, [18.0, 19.0], [40.0, 70.0]).must(),
                Task::new(Chat, Anywhere, [19.0, 21.0], [60.0, 120.0])
                    .weight(2.0)
                    .times(1),
                Task::new(Guard, Work, [19.0, 6.0], [100.0, 200.0]).weight(10.0),
                Task::new(Watch, Anywhere, [19.0, 6.0], [20.0, 40.0]).weight(4.0),
                Task::new(Eat, Home, [0.0, 1.0], [40.0, 70.0]).must(),
            ],
        }
    }

    /// Up late, out to a seat in the sun, and home early.
    #[must_use]
    pub fn elder() -> Self {
        Self {
            wake: 7.5,
            bed: 20.0,
            tasks: vec![
                Task::new(Sit, Anywhere, [8.0, 18.5], [90.0, 200.0]).weight(6.0),
                Task::new(Chat, Anywhere, [9.0, 19.0], [60.0, 150.0]).weight(5.0),
                Task::new(Watch, Anywhere, [8.0, 18.5], [20.0, 40.0]).weight(2.0),
                Task::new(Weed, Home, [9.0, 11.5], [70.0, 140.0])
                    .weight(2.0)
                    .times(1),
                Task::new(Eat, Home, [12.0, 13.5], [40.0, 70.0]).must(),
                Task::new(Housework, Home, [13.5, 15.0], [60.0, 120.0])
                    .weight(8.0)
                    .times(1),
                Task::new(Eat, Home, [17.5, 19.0], [40.0, 70.0]).must(),
            ],
        }
    }

    /// Comes in off the road in the morning, sees the place, and is gone by evening.
    /// Their home is the road out.
    #[must_use]
    pub fn traveller() -> Self {
        Self {
            wake: 8.0,
            bed: 18.5,
            tasks: vec![
                Task::new(Watch, Anywhere, [8.0, 18.0], [20.0, 40.0]).weight(3.0),
                Task::new(Browse, Anywhere, [8.0, 17.0], [25.0, 50.0])
                    .weight(4.0)
                    .times(2),
                Task::new(DrawWater, Anywhere, [8.0, 17.0], [20.0, 35.0])
                    .weight(3.0)
                    .times(1),
                Task::new(Sit, Anywhere, [10.0, 17.0], [90.0, 200.0]).weight(3.0),
                Task::new(Chat, Anywhere, [9.0, 17.5], [60.0, 150.0]).weight(3.0),
                Task::new(Rest, Anywhere, [9.0, 17.5], [30.0, 60.0]).weight(2.0),
            ],
        }
    }

    /// Mends what the village breaks: a morning at the bench, an afternoon about the houses.
    #[must_use]
    pub fn wright() -> Self {
        Self {
            wake: 6.0,
            bed: 21.5,
            tasks: vec![
                Task::new(DrawWater, Anywhere, [6.0, 8.0], [20.0, 35.0])
                    .weight(4.0)
                    .times(1),
                Task::new(Hammer, Work, [6.5, 12.0], [80.0, 160.0]).weight(6.0),
                Task::new(Chop, Work, [7.0, 17.0], [60.0, 110.0]).weight(3.0),
                Task::new(Eat, Home, [12.0, 13.5], [40.0, 70.0]).must(),
                Task::new(Hammer, Work, [13.0, 17.5], [80.0, 160.0]).weight(5.0),
                Task::new(Stretch, Work, [8.0, 17.0], [6.0, 10.0]).weight(0.6),
                Task::new(Chat, Anywhere, [17.0, 21.0], [60.0, 150.0]).weight(5.0),
                Task::new(Eat, Home, [18.5, 20.5], [40.0, 70.0]).must(),
            ],
        }
    }
}
