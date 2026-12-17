# ADR 0038: A character of your own is declared

Status: accepted, 2026-12-17.
Parts, dyes, reshape sliders and roles are built, and proved on generated characters and on one licensed character a game brought.
Garments from the wardrobe on such a character are not built.

## Context

A game brought a character made in another tool: a rigged glTF with its own skin, hair cards, clothes and takes.
ashlar drew it as its file draws it, through `pack-gltf` and `cook-character`, with the people's shaders and runtime.

The owner then said what it was for:
"want to make sure this is fully customizable for all characters like the people crate
so that we can procedurally declare high fidelity characters. also, base models should be BYO compatible.
generalizable is the keyword here".

One character is not a cast.
The library's own people are declared: a `CharacterSpec` gives a build and colours, a wardrobe gives clothes,
and a game writes a table of them.
A brought character had none of that. It was cooked whole, so three things were fixed by its file:

- *What it wears.* Its hair, its dress and its boots were part of its body.
  A game could not take one off, and two people of one body dressed alike.
- *Its colours.* Every material drew as its maps were painted.
- *Its build.* It had the shapes its maker gave it, and those are for a face, seldom for a longer leg.

A file from a character editor is the best body a game will get, and it should be a base, not a single person.

## Decision

A pack declares what a declaration may change, and a `CharacterSpec` changes it.
Nothing in the cook or the runtime knows which character it is.

### Parts are garments

A pack names `parts`: what of the character is put on and taken off, each a name, a slot, a layer and its meshes.
The cook leaves a part out of the body and writes it as a `.garment`, the file the wardrobe's garments already are.
`cook-character` writes a `.person` recipe that names the body and what is worn.

We chose the existing files over a format of their own.
The runtime already loads a recipe, puts garments on a body by slot and layer, and changes an `Outfit` at any time.
A part needed two things a tailored garment did not: the shapes of the face that move it, and the sways that swing it.
Both went into the garment, and the runtime gives a person the sways of what they have on.

A part is read from the character's own file or `from` another glTF of the same skeleton.
A second head of hair is a second export in practice, and without this it was a second pack and a second body.
Meshes from the other file are bound by the names of the bones.

### A dye moves an average

A pack names `dyes`: a name, and the materials it colours together.
A spec gives a dye, or one material by name, the linear colour its surfaces are to be on average.

A declaration says "auburn", and has no way to know that the map is dark brown.
So the cook measures what each material is on average as made, through its colour map over the faces drawn in it,
and takes it from there to the colour asked.

We tried scaling red, green and blue each by its own amount first.
It reaches the same average, and it is wrong whenever a channel is nearly empty:
a wine cloth has almost no green, the little it has is scaled the most, and the cloth came out slate blue.
What is built keeps each texel's lightness against the rest and shifts its tint by the difference between the tint asked and the tint made.
A colour map is rewritten texel by texel for that.
How much lighter the dye makes the material goes to the colour the map is multiplied by, so a dark map dyed pale keeps its steps.

The materials of one dye each come to the tint asked, and keep their lightness against each other.
A first cut kept their tints against each other too, and a strap a shade off its dress turned green on a pale dye.

### A build is made at the bones

A brought file has no shape for a longer leg, and we cannot sculpt one.
Its skeleton is what every such character has.

`SliderRule::Reshape` scales pieces of the body about their bones where the body rests.
A piece is a bone and the bones under it that are no piece of their own.
What hangs from a piece is carried, and every vertex follows the bones it is skinned to by its weights.
Skin, hair, clothes and boots are skinned to the same bones, so one rule reshapes them all,
and a part cooked for a reshaped body fits it.

The skeleton is placed from the pieces and not from the vertices.
A pack's bone follows the vertex nearest its joint, and on a thicker limb that vertex moves off the joint.

`pack-gltf` generates sixteen such sliders from the roles of the bones, `build.size` to `build.muscle`.
They are on unless the manifest sets them off, since a slider at rest moves nothing.

We did not map the library's own controls, `phenotype.weight` and the rest, onto these sliders.
A game that cooks a brought character from a seeded spec gets the character it had, and names `build.weight` when it wants it.

### One role, and the pack says what follows it

`ashlar-people-cast` cast the library's people only: a `RoleProfile` is ages, ancestries, hair styles and wardrobe presets.
A brought character has sliders and dyes under names of its own.
For a while it had a second kind of role, which drew those names and nothing else.
Two kinds of role meant two casts, and a game that moved its people to a brought base rewrote every role.

There is one role now. `RoleProfile::cast_on` casts it on any pack, and the person is the same on each.
The pack ties the person to its own names in `traits`: a slider follows a measure, a dye follows a colour.
A pack as it was made is the default person, so a trait moves nothing for a spec that says nothing.
The build sliders the packer makes come with their traits, since the packer knows what each one is.

A role may still draw a pack's names: a range for a slider, colours for a dye, parts for a slot,
and a range for a share of a shape held where the face rests.
Each of those draws has dice of its own, from the seed, the role's key and the name of what is drawn.
The person is drawn from one stream, so a role grows by names without changing anybody already cast.

What a pack cannot do is left out, not refused: hair is grown only on a generated face,
and the wardrobe is cut only where the body has the measures.
A name the pack lacks is refused, because a role that names it was written for a pack that has it.

## Consequences

- A game declares many people on one brought base: what each wears, its colours and its build, in a spec or on the command line,
  or cast from a role and a seed.
- A character cooked with nothing declared is cooked as before. A pack made before this has no parts, dyes or build sliders until it is made again.
- Each person is a body and its garments. A map is a file of its own that they share when its texels are the same,
  so ten people of one base hold its normal map once. A skin colour drawn for one person is still a map of her own.
- A body is cooked under the hair it wears, and hair changed at runtime lies on skin shaded for the first.
- Reshaping is proportions and girth. A face is changed by the shape keys its file has, through a slider declared over them.
  Without them a longer or a wider head, and a share of an expression held at rest, tell two people of one model apart.
  They do not give one of them another nose.
- A brought body's head is a file of its own where its manifest says where the head leaves the body.
  A seam does not make a face generated: a pack that brings materials is drawn in them, head and body alike.
- The wardrobe's garments fit a brought body with a trunk and limbs. A pattern finds its bones by their roles,
  and the body's skin is cut wherever a garment may cover it. The hips of such a body end at the waist the patterns hem at,
  whatever bone moves the skin above it.
