# Introduction

ashlar is a toolkit for buildings, worlds, materials and people in Rust games, all made in code.
We describe a building as ordinary Rust data, a material as a graph of tiled fields and a person as a set of sliders,
and a content step turns them into files a Bevy game loads.

![A demo hamlet in the painted look](images/hamlet-paint.jpg)

An *ashlar* is a squared, dressed block of stone.
That is roughly what these crates hand you: blocks you assemble into whatever your game needs.

## The problem

A game with a city in it needs a lot of buildings,
and every one of them has to be modelled, textured, given collision, cut into levels of detail and exported.
Doing that by hand does not scale, and doing it with a node editor in a separate tool
means the buildings live somewhere our code cannot reach.

ashlar takes the other road.
A building is a `Building` value: parts made of solids, placed as instances, with material slots and sockets.
Because it is data, a loop places a hundred storeys and a seed lays out a city,
and the same recipe is validated, meshed, baked and shipped by code we can read and test.

The same holds for who lives there.
A person is cast from a seed and a role, dressed in garments cut by pattern, and given a day to live,
and an elf or an orc is data on the same body.

## What a game gets

- Buildings with levels of detail, collision proxies, rooms and portals, from one recipe.
- Streamed worlds: terrain with rivers and roads, trees and rocks, weather and a sky.
- A default library of fifty-three materials, and graphs to write more.
- Furnished insides: families of things placed by rule.
- People: an editor, a cook, a runtime, ways through buildings, planned days and staged scenes.
- A look of its own: looks to step through, a frame painted in the camera, or every surface in the game's own material.

## Tools, not content

ashlar is not a content pack.
The kits, the template's hamlet and station, and the villagers with their daily schedule are demos made with the tools.
They are there to copy from, and none of them is a style or a design a game inherits.

A game writes its own buildings, its own materials and its own people.
It writes its own tables of roles and activities, or it leaves the day planner out and drives people with its own AI.
Every layer stands alone, so a game takes the ones it wants.

## Two halves

Everything in ashlar belongs to one of two halves, and it helps to keep them apart from the start.

The *content step* is a small binary in your game's repository that runs when content changes.
It links the geometry kernel and the material graph engine, meshes every building at every level of detail,
bakes every material to KTX2 texture sets, and writes files.

The *game* links none of that.
It adds `AshlarPlugin`, spawns an `AshlarBuilding` with a building file and a material library,
and gets meshes, levels of detail, collision proxies and rooms back.
This may seem like a lot of ceremony for a game that could bake at startup, but the split is the point:
a shipped game never builds the solid kernel and spends no frame time baking.
It does still need a C++ compiler, because `ashlar` uses `meshopt`, which compiles a small C++ library.

## Where to go from here

- [Getting started](guide/getting-started.md) takes you from a clone to a building of your own on screen.
- [Building recipes](guide/recipes.md) and [Materials](guide/materials.md) are the two authoring guides.
- [Shipping to a game](guide/integration.md) is the production path: the content step and the plugin.
- [People](guide/people.md) is the path for characters, from the editor to a population.
- [A look of your own](guide/looks.md) is how a game changes the style everything is drawn in.
- [A tour of the kits](guide/kits.md) walks the showcase's buildings, which are examples to copy, not a style you are stuck with.
- The [live demo](https://jedimemo.github.io/ashlar/demo/) is the template game in the browser: the hamlet, the station and the metropolis to walk through.
  Its [gallery](https://jedimemo.github.io/ashlar/demo/gallery/) shows the showcase's scenes one at a time,
  and the materials, whose parameters you can move and watch re-bake.

The [API documentation](https://jedimemo.github.io/ashlar/api/ashlar/) has every type,
and [the decisions](adr/README.md) say why things are the way they are.
