# ADR 0023: What people do all day

Status: accepted, 2026-11-25. Where the Bevy side lives, and what the game lays on top, is amended by ADR 0024.
Where a person's clips are, and the night watchman's face, are amended by ADR 0025, and his face again by ADR 0026.
Amended 2026-11-27 by ADR 0029: one sent home mid-walk turns where the walk ends, and the two nodes beside the well have no lanes.
Amended 2026-11-27 by ADR 0030: people sit down and get up, pick tools up and put them down, a sitter's spot is where their feet are, and company turns to its speaker.
Amended 2026-11-27 by ADR 0031: a walk sets out and stops in clips the village times, a tool lies where the hands of whoever works at its spot come down, and of two at one work whoever began first keeps it.

## Context

The settlement had eight people (ADR 0022). It has eleven now; three came with this record.
Five walked the road to and fro and three stood on the green, and that was all any of them did, at any hour.
The owner asked for a living world: people with tasks and business, "kind of like a good version" of the engine
that gave a well-known game's townsfolk needs and let them sort it out among themselves.

That engine is remembered as much for what went wrong as for what it promised.
Its people were simulated: each had needs and acted on them moment by moment, and what one did changed what the next could do.
Nobody could say where a person would be at noon without running the morning,
and its makers have said they had to rein it in before release.

We wanted what that engine promised and what its schedules lost:
a day that differs from yesterday, people who meet, and a person you can ask what they are about.
And we had two constraints of our own.
A tour still has to repeat (ADR 0022), and the sky's clock can be stopped or moved an hour with a key.

## Decision

### A day is planned ahead, and read back

`ashlar-people-life` is a new crate with no renderer in it.
A `Village` is places, the ways between them, and residents.
A place has spots, each with what can be done at it: draw water, sit, sell.
A resident has a home, places of work, a pace and a `Routine`: the hours they keep and a list of tasks,
each with the hours it is open, how long it takes, how readily it is picked and how often in a day.

`Life` plans a resident's day from that, from the hour they wake to the hour they wake next.
It picks a task open at that hour, a place for it and a spot nobody planned earlier holds, walks them there, and picks again.
It never picks a task they could not get home from by bed.
Then `Life::moment` reads the plan back at any time: where they are, which way they face, what they are doing,
whether they can be seen, and whose turn it is to speak.

The plan is a function of the village, the resident and the number of the day.
Nothing in play changes it.
That is the whole difference from a simulation, and it buys four things:

- **The clock can jump.** Move the day an hour and everybody is where they would have been.
- **A still repeats.** The tour's three stills of people differ between two runs by a mean of 0.007 of 255.
- **A person nobody is near costs nothing.** There is no state to keep up to date.
- **A day can be read.** `integration-content diary 2` prints everybody's, and `--at 9.3` says where each one is at 09:18.

A day differs from the one before because the day's number seeds the picks.
People meet because their routines send them to the same place at the same hour,
and the planner leans that way: a place with company planned at it is five times as likely to be picked.

### What it is not

Nobody is hungry, nothing is owned, and no one changes their mind because of what another did.
A stall has a keeper because the keeper's routine says so, not because anybody needs bread.
We chose this knowing it; the costs are below.

### Company

People doing a thing that is done together, at one place at one time, are a company: talk on the green, a stall and those who look it over.
They turn to face the middle of the others, and one speaks at a time, for 6.5 s, picked by the turn's number.
(Amended 2026-11-27 by ADR 0030: a listener turns half way to the speaker and looks at them.)
None of that is planned. It is read from who is there.

### The village is cooked

The content step writes `people/hamlet.village.ron` beside the people's files.
Every number in it comes from the settlement: a door is a house's doorstep, a way is a spur, the well is the common's well.
A person's pace is the speed their own walk travels at, read from their cooked file, so feet and ground agree.
Since ADR 0025 the clips are in the file of the person's body.
The step checks the village before it writes it: every index points at something, and every place can be walked to.

The game reads the file and plans from it. It has no list of people of its own any more.

The smallholder had nowhere to work, so the step lays out a field east of the yard:
three rows of three beds from the kit's garden bed, a strip to walk between the rows, and a scarecrow.

### What the game lays on top

The plan knows nothing of the player. The game adds what does:
(ADR 0024 moved the first three to `ashlar-people-life-bevy`; the game says only how high the floor is.)

- A walker stops for a player who stands in their way. Their own time stands still, and they make it up after:
  they walk 15% faster, and give up three seconds of a stay for each second they are behind.
- A head turns to a player within two metres, as before.
- A door or a gate opens for a person who walks up to it, and shuts after them.
  A house's people are indoors a few steps past the door, so they are seen to go in.
- A person stands on the floor where there is one: a doorstep, a porch, a hall.

Where they are comes from the sky's clock. What their clip shows comes from two clocks:
a walk is as far into its clip as the walker is into their walk, and anything else runs on the particles' clock,
which a still settles to the same step each time and which runs on when the day is stopped.

### Motion for work

Nine more takes came from ARDY, each one sample of four: `sweep`, `hoe`, `weed`, `chop`, `hammer`, `draw-water`, `stretch`, `sit` and `tend-lamp`.
Each starts and ends standing, so the whole take loops: a spell of work, a pause, and again.
`draw-water` was asked for as turning a crank; pulling a rope gave takes that stood still or did not loop.
Every villager is cooked with their own walk, the `jog` and the sixteen takes that do not travel, so any routine can be given to anybody.
The game maps what a person is doing to a list of clips, the likeliest first, and each list ends on one everybody has.
Since ADR 0024 the list is `ashlar_people_life_bevy::clips_for`, which a game can replace.

### Tools

A place can have tools: a rake at the field, a broom by each door and behind the stall, an axe and a hammer in the woodcutter's yard.
Each is a thing of the kit, laid flat where it is used by the content step and drawn loose, so the game can move it.
While somebody does the work a tool is for, the game puts it in their hands, and back where it lay when they stop.
A tool for two hands runs through both: its handle is the line from the left hand to the right, with the head past the right.
(Amended 2026-11-27 by ADR 0031: the head was at the wrong end of the tool's frame, and came out at the shoulder; it lies past the hand the work holds furthest from the chest.)
The takes were made with no tool in them, and the line through the hands is where the model put the handle it imagined.
Two people at one work share one tool, and the second goes without.

### Rounds, and what must be done

Two things a list of tasks could not say were added to it.

A task can be a round: every one of a person's places of work that takes it, one after another, in the order that walks least.
Up to seven places every order is tried; past that the nearest is taken next.
Nearest next alone sent the watchman, who lives beside the second lamp, out from the middle of the street at dawn, and left the first lamp burning until ten.
The watchman has one at each end of the day, round the street's five lamps.
The content step gives the village each lamp as a place, where the built street put the post.

A task can be one that must be done. Nothing else is begun that would run past the hour it has to be started by,
and once it is open it is done before anything else. Meals are such tasks now, and so are the lamp rounds.
Before this a spell of work could run past a meal, and sometimes did.

A street lamp the watchman sees to casts its light from when his hand goes up to it in the evening until he comes back at dawn,
and its glass is dark while it is out.
The kit's lamp post has a lit and an unlit state. The content step cooks each street lamp as a loose thing of its street,
with the unlit post as a second file beside it, and the game spawns the post again on the other file, as it does a lantern the player lights.
On the first day he sets out at about half past three and reaches the fifth lamp at half past six, as it gets dark.
At dawn he sets out before six and has the fifth out a little after nine.
A lamp nobody sees to is lit by the hour, as all of them were.

### The one thing that sets a plan aside

A storm is brought in by the player, with a key, at any moment. No plan can know it.
So `Life` has one way out of a plan: `send_home` and `call_back`.
ADR 0024 added a general one, `take` and `give_back`, and built `call_back` on the same way back into a plan.
One sent home finishes the walk they are on, or stops what they are at, walks home and stays in.
Called back, they walk out to the next thing their plan has them at, timed to be there for it, and are in their plan again from there.
A test holds that they do not jump on the way, and that once back they are exactly where the plan says.

The game sends everybody home when the storm is two fifths in and calls them back when it has fallen to 0.15.
The watch stays out, by day and by night. Somebody has to.

One sent home hurries. A resident has a second pace, `hurry`, and the walk home is made at it.
Everybody is cooked with the `jog` take as well as their walk, and their hurry is the speed that take travels at on their own legs,
between 2.3 and 2.9 m/s. The elder has none, and walks. Called back, everybody walks.
A walk says how fast it is walked by how long its step lasts, so `Moment` has a `pace`, and the game runs the `jog` clip when it is well over the walker's own.

### Who was added

A baker in the baker's house, a farmhand at the smallholding, and a night watchman who lodges with the weaver.
The night watchman's routine is the first that sleeps by day: up at half past five in the afternoon, on watch at the bridge and the west road from seven, a meal at midnight, and in bed at seven.
Before him nobody was out once the watchman had gone to bed.
Since ADR 0025 he is the watchman's brother, with the watchman's body and face, and a walk of his own.
Since ADR 0026 he has his own face, hair and colouring again on that body, and the farmhand has the woodcutter's body and a head of his own.

This is state, the only state `Life` keeps, and it is the cost named below made concrete:
every reaction that lasts needs something like it.

### Asking

A person under the crosshair is a thing the play layer knows: its label is their calling, and `E` asks.
The answer is their plan in a sentence: "The smallholder is hoeing at the field. The well next."

## What was measured

The same four shots as ADR 0022, eight people, release build, the day running:

| Shot | Without people | With eight |
| --- | --- | --- |
| `spawn` | 14.28 ms | 18.57 |
| `green` | 15.78 | 19.01 |
| `cottage-inside` | 15.43 | 18.04 |
| `far-view` | 8.55 | 8.82 |

That is what eight people cost before they had days. Planning and reading the plans back does not show in the frame.
Who is in each shot has changed, so the rows do not compare one for one with the earlier table.

With eleven the same run gave 18.47, 17.43, 17.38 and 9.65 ms.
Three of the four are no slower than with eight, which says the run-to-run spread is as large as what three people cost, and no more than that.
The people's files grew from 78 MB to 106 MB for the three, and 64 MB to 87 MB with BC7 maps.

## What it costs

- **Nothing that happens changes a day.** Block a farmer's way for an hour and they catch up; they do not go hungry, and the stall does not go unkept.
  A reaction that lasts has to be built as an exception to the plan, as the storm was.
- **A walk across the hamlet is an hour or two of the clock.** The day runs in 24 minutes and people walk at walking pace.
  Tasks are long to match, two or three hours of the clock, and a meal can be missed by a spell of work that runs over.
- **The ways are drawn by hand.** 38 nodes and 37 ways for one hamlet, and the planner does not know a fence from a field.
  A way through a hedge is a way.
- **4 MB more of binary takes** in the repository, 9.2 MB now, and every person's file grew by about a megabyte for the clips.
  Since ADR 0025 the clips are in the body's file, once for everybody on that body.
- **Each street lamp is a thing of its own.** Five more roots, each with its own pieces and draws, where the street's posts were merged into one mesh.
  A lamp changes by being spawned again, so it is gone for the frames its other file takes to come in the first time.
- **A fourth crate in what a game links.** It came through `ashlar-people-bevy`, which re-exported it as `life`.
  Since ADR 0024 it comes through `ashlar-people-life-bevy`, and only to a game that wants planned days.
- **People walk through each other.** Each has a lane of their own on a way, and that is all.

## What is still short

- A tool is in the hands the moment its work starts and back on the ground the moment it ends. Nobody bends to pick it up. (Amended 2026-11-27 by ADR 0030: they bend for it, and it still jumps from where it lies to the hand. Amended 2026-11-27 by ADR 0031: it lies where the hands come down.)
- The hands do not close on a handle; the fingers hold the curl they always have.
- There is no hoe in the kit. The smallholder hoes with a hay rake.
- The field stands on a knoll, and the beds at its edge are half in the slope.
- People are indoors by vanishing a few steps inside the door. A player in the hall sees it.
- A person sits where the bench is, but walks to it through the bench's end. (Amended 2026-11-27 by ADR 0030: they walk to the front of the bench and sit down onto it.)
- The lamp on the green is part of the common's building and nobody sees to it. It glows at every hour.
- One man is out at night, and he carries no light.
- Somebody already on a walk when the storm comes finishes it at a walk, and only then runs.
- The baker bakes nothing: there is no oven to work at. Their day is the house, the well and the stall.
- The keep is 240 m away, three hours' walk, and nobody goes there.

## Alternatives

- **Simulate needs.** What the owner named, and what we were asked to do better than.
  It cannot say where anybody is without running the day, which loses the still, the jump and the diary.
- **Hand-written schedules.** Repeatable, and every day the same. A routine is as easy to write and gives a new day each morning.
- **Plan in the content step and ship the plans.** The game would link no planner. But days do not end, and a file of them does.
