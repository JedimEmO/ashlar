# ADR 0023: What people do all day

Status: accepted, 2026-11-25.

## Context

The settlement had eight people (ADR 0022).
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
None of that is planned. It is read from who is there.

### The village is cooked

The content step writes `people/hamlet.village.ron` beside the people's files.
Every number in it comes from the settlement: a door is a house's doorstep, a way is a spur, the well is the common's well.
A person's pace is the speed their own walk travels at, read from their cooked file, so feet and ground agree.
The step checks the village before it writes it: every index points at something, and every place can be walked to.

The game reads the file and plans from it. It has no list of people of its own any more.

The smallholder had nowhere to work, so the step lays out a field east of the yard:
three rows of three beds from the kit's garden bed, a strip to walk between the rows, and a scarecrow.

### What the game lays on top

The plan knows nothing of the player. The game adds what does:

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

Eight more takes came from ARDY, each one sample of four: `sweep`, `hoe`, `weed`, `chop`, `hammer`, `draw-water`, `stretch` and `sit`.
Each starts and ends standing, so the whole take loops: a spell of work, a pause, and again.
`draw-water` was asked for as turning a crank; pulling a rope gave takes that stood still or did not loop.
Every villager is cooked with all twenty takes, so any routine can be given to anybody.
The game maps what a person is doing to a list of clips, the likeliest first, and each list ends on one everybody has.

### Tools

A place can have tools: a rake at the field, a broom by each door and behind the stall, an axe and a hammer in the woodcutter's yard.
Each is a thing of the kit, laid flat where it is used by the content step and drawn loose, so the game can move it.
While somebody does the work a tool is for, the game puts it in their hands, and back where it lay when they stop.
A tool for two hands runs through both: its handle is the line from the left hand to the right, with the head past the right.
The takes were made with no tool in them, and the line through the hands is where the model put the handle it imagined.
Two people at one work share one tool, and the second goes without.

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

## What it costs

- **Nothing that happens changes a day.** Block a farmer's way for an hour and they catch up; they do not go hungry, and the stall does not go unkept.
  Rain does not send anybody indoors. A reaction that lasts has to be built as an exception to the plan.
- **A walk across the hamlet is an hour or two of the clock.** The day runs in 24 minutes and people walk at walking pace.
  Tasks are long to match, two or three hours of the clock, and a meal can be missed by a spell of work that runs over.
- **The ways are drawn by hand.** 38 nodes and 37 ways for one hamlet, and the planner does not know a fence from a field.
  A way through a hedge is a way.
- **3.7 MB more of binary takes** in the repository, 8.8 MB now, and every person's file grew by about a megabyte for the clips.
- **A fourth crate in what a game links,** though only through `ashlar-people-bevy`, which re-exports it as `life`.
- **People walk through each other.** Each has a lane of their own on a way, and that is all.

## What is still short

- A tool is in the hands the moment its work starts and back on the ground the moment it ends. Nobody bends to pick it up.
- The hands do not close on a handle; the fingers hold the curl they always have.
- There is no hoe in the kit. The smallholder hoes with a hay rake.
- The field stands on a knoll, and the beds at its edge are half in the slope.
- People are indoors by vanishing a few steps inside the door. A player in the hall sees it.
- A person sits where the bench is, but walks to it through the bench's end.
- Nobody is out at night but the lamps; the watchman goes to bed.
- The keep is 240 m away, three hours' walk, and nobody goes there.

## Alternatives

- **Simulate needs.** What the owner named, and what we were asked to do better than.
  It cannot say where anybody is without running the day, which loses the still, the jump and the diary.
- **Hand-written schedules.** Repeatable, and every day the same. A routine is as easy to write and gives a new day each morning.
- **Plan in the content step and ship the plans.** The game would link no planner. But days do not end, and a file of them does.
