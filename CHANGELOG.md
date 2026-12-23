# Changelog

Notable changes to the ashlar workspace. Every crate shares one version.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and
the project uses [semantic versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

First extraction of the building system out of the game it grew in. Nothing has
been released yet, so this section is the whole story so far.

### Added

- **People load faster** (2026-12-22). A cooked person reads and draws as before.
  - Added: the feature `zstd_c` of `ashlar-people` and `ashlar-people-bevy`, which unpacks a cooked person with the C library in place of `ruzstd`. It needs a C compiler, so it is off by default and a web build leaves it off.
  - Added: `CookedDrawn::split`, which hands over the meshes a caller keeps and the rest as two bodies without copying either.
  - Changed: the loader moves a person's maps and meshes into Bevy's images and meshes, where it copied them.
- **A face, hair and better clothes for a character of your own** (2026-12-19). Changes to what existing games draw first. The cook's revision is 10, so what was cooked before is cooked again.
  - Changed: the wardrobe's own cuts. Short sleeves fit the measured shoulders and are sewn into a dress's panels, closed skirts drape over both knees, belts leave the arms out of their measure, and boots join the moving ankle.
  - Changed: planted heels and toes stay clear of the floor while two poses blend.
  - Changed: the iris is lit through the cornea by lamps close by.
  - Added: `face_frame` in a glTF pack's manifest. Six measurements give the character sliders for the midface, temples, eyes, brows, nose and lips, and brows, lashes and expressions follow them.
  - Added: `complexion: Measured` bakes a character's age and complexion into the skin it came with. `FaceFrame::finishes` lists the rest: weathering, scars, marks, stubble and cosmetics.
  - Added: `irises` names the iris on an eye's map, and the character's eye colour is baked into it.
  - Added: `figure_frame` fits the contours of the torso and the legs without moving a joint.
  - Added: `groom` on a part grows hair on a measured scalp in place of importing it: `Knot`, `Plait`, `Bob`, `Crop`, `Crown`, `Coils` or `Waves`. `pack-gltf --grooms FILE` fits a catalogue of cuts kept apart from the character.
  - Added: `include_meshes` in the manifest imports only the meshes it names, and `license` records the artwork's SPDX identifier.
  - Added: `Jewellery` in the wardrobe, a brooch and a necklace fitted after the cut; silk damask with a sash; and a shoulder cape that a brooch can pin.
  - Added: `cook-cast --record FILE` saves every choice of a cast and `--recipe FILE` cooks it again, whatever has become of the roles and the seeds. `--record-only` cooks nothing.
  - Added: `cook-cast --jobs N` cooks up to four pieces at once, `--sleeve-roots` cuts the skin under short sleeves as a piece of its own, and `--moving-hems` makes the shapes that carry a short skirt with the legs (`HemLift`). `Dialogue` is a level of detail for people seen in conversation.
  - Added: `scan-fit` looks through a skinned garment in motion for gaps at its seams and surfaces that cross.
- **One role casts on any pack** (2026-12-17).
  - Added: a pack declares what of it follows a person, in `BodyPack::traits`. `PackTrait::Slider` moves a slider by a `PersonMeasure`, and `PackTrait::Dye` sets a dye from a `PersonColour`. `BodyPack::slider_value` and `dyes_of` give where a slider stands and what a person's colours are. A pack as it was made is the default person, so an empty spec cooks as before.
  - Added: `traits` in a glTF pack's manifest, and `build_traits`: `build.weight`, `build.muscle`, `build.shoulders` and `build.hips` follow a person's weight, muscle and breadths without a declaration. A spec with a weight or a muscle of its own now changes a character that has those sliders.
  - Added: `RoleProfile::cast_on` and `RoleTable::cast_on` cast a role on a pack. `RoleProfile` holds the draws by a pack's names, `sliders`, `shapes`, `dyes` and `wears`, and `CastPerson` holds the parts worn.
  - Changed: a role that draws a pack's names is a `RoleProfile` like any other, and its people have a drawn height, weight, age and colouring.
  - Changed: every field of a `RoleProfile` has a default, so a role in a file names only what differs. A `RoleProfile` built in code needs `..RoleProfile::default()`.
  - Changed: an `OutfitRule` with no presets wears nothing of the wardrobe. It picked `Commoner`.
  - Changed: `cook-cast` reads a `RoleTable`, cuts the wardrobe a role gives, grows the hair a role gives where the pack grows hair, and prints who each person is.
- **A character of your own has a head of its own** (2026-12-17). A character whose manifest declares no `head_swap` is cooked as before.
  - Added: `head_swap: Some(())` in a glTF pack's manifest cooks a character with a trunk and limbs as a body and a head. `PeopleWorkshop::cook_head_wearing` cooks the head in the pack's own materials: the skin of the head and the neck, and the meshes only the head's bones move. `cook_body_wearing` leaves them out of the body. `cook-character` writes the `.head` and names it in the recipe.
  - Added: `cook-character --head-spec FILE` puts another person's head on the body, and `PeopleWorkshop::cook_parts_under` cuts the pack's parts under that head.
  - Changed: `PackAbility::HeadSeam` no longer stands for a generated face. `GeneratedFace` and `FigureShapes` are had by a pack that brings no materials of its own and has a seam, and the cook draws a pack in its own materials by that. `cook_head` on a pack with its own face cooks its own head, and refuses hair to grow on it.
  - Changed: `GltfHeadSwapSpec::head_regions` may be left out. A character whose skin is in the humanoid regions then has the scalp, the face, the ears and the neck.
  - Added: a head's file gives the eye shapes of a body whose eyes have no bones, when the body's own file has no such shapes.
- **The wardrobe dresses a character of your own** (2026-12-17). A pack made before this is made again to get its waist. The library's own people are cooked again: their skirts and hems move by up to 28 mm where the skin stood outside them.
  - Changed: `PackAbility::Measures` is had by any pack with its skin in the humanoid regions and a pelvis, three bones of spine, a neck, a head, arms and legs among its bones' roles. `cook_garments` cuts for it. The skin of such a pack is cut in all six pieces.
  - Added: `FittedSkeleton::find_standard` and `find_any_standard` find the bone that plays the part a library bone's name stands for, whatever the skeleton calls it. The patterns, the armour, the gauntlets and the pauldrons ask through them.
  - Changed: `pack-gltf` ends the hips of a humanoid character at the waist the patterns hem at. Skin above it that the pelvis or a thigh moves is the abdomen's or the lower back's.
  - Fixed: a skirt lay inside the seat of a body fuller than its cutting block, and its top rows hung from the pelvis where the skin under them followed a thigh. A skirt now stands at least 10 mm off the seat and the thighs, moves with the skin where it lies within 40 mm of it, and the hem at the waist clears the skin there.
  - Added: `cook-character --garb SLOT=STYLE` cooks a garment of the wardrobe for the character, and `WardrobeSpec::nothing()` is a wardrobe with every slot empty.
- **The cook asks a pack what it has** (2026-12-17). A pack made before this is made again to get its sockets.
  - Changed: `BodyPack::is_human` is gone. `BodyPack::has` and `needs` answer for one `PackAbility` at a time: `HumanoidRegions`, `HeadSeam`, `FigureShapes`, `GeneratedFace` and `Measures`. `cook_head` and `cook_garments` refuse a pack with what it lacks.
  - Added: a part's `covers` hides the skin of a character from a file. The cook cuts the skin of a humanoid pack where a part covers it, each piece `Shown::Uncovered` and named after its material and its cut, such as `body_Skin_feet`.
  - Added: `pack-gltf` gives a character with a trunk and limbs the seventeen standard sockets, from its bones' roles and its skin's regions. A socket of the file or the manifest keeps its place, and `build_sockets: false` leaves them out.
  - Added: `inspect X.body --list` says where each socket rests.
  - Added: maps shared between files. `CookedDrawn::share_maps` takes the larger maps out and leaves their names, `CookedImage::to_map_bytes` and `from_map_bytes` are the `.map` file, and `MapLoader` loads one image for every file that names it. `cook-character` and `cook-cast` share maps of 64 KiB or more. `CookedImage` has a new field, `shared`.
  - Changed: what a character from a file is at a distance is decided by its materials, not by what its meshes are called. A part has a far piece unless its material is blended; a piece of skin a part covers has one, shown as it is near; hair of cards has one, in the colour its cards come to. A mesh that happened to be named `cards` lost its hair past the mid level.
  - Changed: the runtime draws cards to the mid level for the hair and beard grown here, by their own names, and no longer for any part with `cards` in its name.
- **A character of your own is a base people are declared on** (2026-12-17, ADR 0038). A character cooked with nothing declared is cooked as before.
  - Added: `parts` in a glTF pack's manifest and `BodyPack::parts`: what of a character is put on and taken off, each a name, a slot, a layer and its meshes, from the character's own file or `from` another glTF of the same skeleton. `PeopleWorkshop::cook_parts` cooks each as a garment and `cook_body_wearing` cooks the body under what is worn. `cook-character` writes a `.garment` for every part and a `.person` recipe, and takes `--wear`.
  - Added: a garment carries the sways of what it is made of, and a person has the sways and the face's shapes of what they have on (`GarmentAsset::sways`).
  - Added: `dyes` in a manifest, `BodyPack::dyes` and `CharacterSpec::dyes`: a named colour, or a material by its name, is given the colour its surfaces are to be on average. `BodyPack::recolors` and `Recolor` are how a material gets there, and `BodyPack::made_colors` is what each was made in.
  - Added: `SliderRule::Reshape` and `BoneGrowth`: a slider that grows and shrinks pieces of the body about their bones, with skin, hair and clothes following by their skin weights. `pack-gltf` generates sixteen from the roles of the bones, `build.size` to `build.muscle` (`build_sliders`), unless the manifest sets `build_sliders: false`.
  - Added: `cook-character --spec FILE`, `--slider NAME=VALUE` and `--dye NAME=COLOUR`; `inspect X.bodypack` lists a pack's parts, its materials with the colour each was made in, its dyes and its sliders.
  - Added: `ashlar-people-cast` casts people on any pack by the names it declares: `SliderDraw`, `ShapeDraw`, `DyeDraw`, `WearDraw` and `CastError`, drawn by a `RoleProfile`. A `ShapeDraw` holds a share of the pack's shapes where a face rests, so two faces of one model differ. Every draw has dice of its own, so a role can grow without changing anybody already cast. `cook-cast` cooks a list of `NAME=ROLE:SEED` from a table.
  - Changed: a `CharacterSpec` read from a file takes the default for a field it leaves out.
  - Changed: a `CharacterSpec` and a `BodyPack` written out field by field need the new fields, `dyes` on both and `parts` on the pack. A `match` on `SliderRule` needs the new arm.
- **A character of your own, drawn as its file draws it** (2026-12-17). Changes to what existing games draw first.
  - Changed: eyes that look at something rest on one part of it and then another, each eye and the mouth, a second or so at each on a beat that is each person's own. They rested dead on the point.
  - Changed: a `PersonDrive` that looks at a point brings the face round to it whichever way the clip stands the person. The look was added to the clip's own turn of the head, so somebody talking from a stance with the trunk turned aside looked past whoever they spoke to. `PersonAnimation::look_over_clip` is new and says how much of the clip's turn a look takes off: the drive sets it to how far its look has taken hold, and at 0 a `look` is the offset it was. The head takes off the turn a clip holds for half a second and more, and leaves the clip a nod or the swing of a blow; the eyes make up the rest at once. A pose that turns the face more than 1.4 rad from ahead, a roll or somebody lying down, is looked from as before. A `PersonAnimation` written out field by field needs the new field or `..default()`.
  - Fixed: a look turned the head in the frame of the neck's parent, which is the person's own only where bones rest unturned. On a skeleton made with its bones' length along their own `x` the head rolled to the shoulder.
  - Fixed: a pose's pelvis offset is in character space, and on a skeleton whose root rests on its side the pelvis swayed into the ground. `Rig::pelvis_frame` turns the offset into the bone's own frame. A `.body` cooked before this is cooked again.
  - Fixed: a foot placed where it already is leaves the leg as it was. The solver keeps the roll of the thigh and the calf about their own lengths, and lets a leg drawn straighter than a reach stay that straight.
  - Changed: a pack keeps its source's vertex normals and colours and each material's `KHR_texture_transform`, and the cook draws a pack's own parts with them. A character kept at its authored height stands on the lowest of its parts, the sole of a shoe and not the foot inside it. A part in a blended material casts no shadow.
  - Added: a clip holds the weights of the shapes it moves (`ShapeTrack`), through the importers, the cooked container and the bank, and the runtime plays them in place of the procedural blink where a take has its own. A looping clip that ends near the pose and the face it began with is brought round to them (`close_loop`).
  - Added: `EyeShapes`, on a person whose eyes have no bones. It measures how far `eyeLookInLeft` and the seven like it turn each eye, and a look the head has not turned yet is given to them.
  - Added: `hair_materials` in a glTF pack's manifest. Cards of baked locks are drawn with the people's hair shader, cut softly about their own cutoff and lit as one mass of hair: `MaterialKind::Hair` with `tint[3]` at `HAIR_MADE_ELSEWHERE`. Hair made here is drawn as it was.
  - Added: skin that hair made elsewhere lies close over is cooked in the hair's shade, in its vertex colours, so a parting is not a white line. It reaches from the crown to the jaw and is deeper the more hair lies over the skin.
  - Added: `sways` in a glTF pack's manifest, `BodyPack::sways` and `CookedDrawn::sways`: what hangs loose from a bone, a head of hair, a hem or soft flesh, is cooked with shapes named by `sway_shape` and swung on a spring by the runtime (`Sways`). What hangs is moved out from its bone and round it and never in toward the body. A file without sways reads as before.
  - Fixed: a mesh with shapes was drawn into the motion vectors as if it had none the frame before, unless its pipelines happened to be made twice, and a temporal resolve smeared a face that held an expression: the lashes over a lowered lid, the corners of a smile. The people's plugin has a shaped mesh's pipelines made again on its second frame in view, when Bevy holds its weights of the frame before.
  - Added: `cook-character --detail portrait|street`; `inspect X.body` lists a body's sways, and with `--pose CLIP@SECONDS` and `--held` says where each bone is and what the foot lock changes.
- **What a game on the landscape found** (2026-12-11). Changes to what existing games draw first.
  - Changed: the glow round a low sun goes from white through gold to orange. It went through a dusky pink, and the sky toward a sun between ten and twenty degrees up was mauve.
  - Changed: `library:weathered-wood`'s `lichen` grows in colonies, crusts of every size gathered in patches with specks between them and one crust in eight orange. It was one round dot to a cell of an even lattice, and read as polka dots. A definition with `lichen` 0 draws as before.
  - Changed: on the water a gust's front is broken into catspaws that wander and come apart, where it was a straight band the width of the lake.
  - Changed: the water's mirror of the scene is dithered afresh each frame under a temporal resolve, which averages it away; it was a still grain. A camera with no `TemporalJitter` keeps the still dither.
  - Changed: in a hazed camera a lamp lights the haze by its light over a whole step of the march and never nearer than its `radius`, so a shadowed fire is a glow over the hearth and not a white ball (`haze::FOG_SHADER_LOCAL`, a third line of Bevy's fog shader). A lamp seen in haze is dimmer within its radius and the same past a step from it.
  - Added: `AshlarCloudDrift`, a resource that moves the clouds at a speed and a heading of their own (`steady`), holds them (`STILL`) or leaves them with the wind (`Wind`, the default and the old rule). `CLOUD_DECK_METRES` is the height the speed is measured at.
  - Added: `ScatterLayerSettings::tint_spread`, a colour for each plant from its seed, which its impostor wears too. 0 by default.
  - Added: `WaterUniform::with_far_roughness`, a cap on the roughness the ripples too small to draw turn into, and `with_broken_fronts`, how broken a gust's front is, 1 by default. A cap of 0, the default, keeps the old rule.
- **A landscape: scatter, water and one wind** (2026-12-02, ADR 0037; the arboretum is ADR 0020 amended). Changes to what existing games draw first.
  - Changed: `ashlar_vertex_wind` is rewritten, and every tree, shrub, tuft of grass, reed and ivy in an existing game sways otherwise. A plant leans down the wind as a gust crosses it and swings about that lean by a third as much; the gust is `ashlar_gust`, two waves that travel down the wind. A vertex higher on a plant answers up to a seventh of a second later and keeps its distance from the plant's foot. A banner and the water's ripples read the same gust.
  - Changed: the surface uniform is 80 bytes longer for every surface, for `WaterProfile::swell`.
  - Changed: the surface shader's water no longer lights a pale base colour where it lets the bed through, and how much comes through goes by the depth alone and not by the profile's `refraction`.
  - Changed: the surface shader lights a water face whose normal is within 45 degrees of straight up as level, and reads the lean of its normal as the way the water runs, 8 m/s for a lean of one in one. `ashlar-terrain` cooks every river and lake so. A game's own water mesh whose level faces do not point straight up now runs.
  - Changed: a rule's clearance from a river, a shoreline band and a prop seated at the water are measured from the edge the terrain carved, with its wandering banks, narrows and falls, and no longer from the ruled channel. A prop is seated at the nearest water, a lake included. In the settlement one oak near the bank is planted and one birch is not.
  - Changed: validation refuses more. A rule with `as_stratum` must have a `scale_range` that is finite, positive and in order; a sheer fall cannot start at a river's source; `WorldSpec::with_water_cell` must be finite and positive and give a chunk no more than `ashlar::water::MAX_SIDE` samples a side; and a `PlacedWorldAsset` must have finite `wet`, `tint` and `wear` and a `room` of two non-empty parts.
  - Fixed: `generate_world` put every world's skirt floor at least 3 m under its lowest ground whatever `WorldTerrainConfig::skirt_depth` said. It takes the configured depth when there is one.
  - Added: `ashlar_terrain::RiverCourse`, a river measured once, which answers `shore_distance` and `water_level` by the functions the terrain carves with.
  - Added: scatter strata in `ashlar-terrain`. A `ScatterStratum` is a lattice of candidate points over a world, and each `ScatterLayer` claims a share of them by a `ScatterDensity` over splat, slope, height, shore, road and patches of noise; `with_wade` lets a layer into the water. `TerrainSpec::place_scatter` answers the points, and raising a density adds points and moves none. `ScatterClearing`, `WorldStructure::with_scatter_exclusion` and `WorldPropArchetype::with_ground_clearing` keep ground clear.
  - Added: `ashlar::scatter`, with no Bevy: the `.scatter` file, 16 bytes a point before Zstandard, `ScatterId`, `ScatterCollider::of_prop` and `ScatterField`, which answers the plants near a point, along a ray and in the way of a swept upright cylinder. `ashlar` has a `zstd` feature for the writer, which `ashlar-content` turns on; reading is `ruzstd`.
  - Added: `ScatterFile::rebased(coords, chunk_size, offset)` moves a file's plants into another world's chunk. The offset must be a whole number of every stratum's footprint.
  - Added: `WorldSpec::with_stratum` and `with_scatter_clearing`; `BiomeScatterRule::as_stratum`, which plants a rule's placements as scatter, and `with_stream`, which pins a rule's placements; `GeneratedWorld::scatter_file` and `plantings`. A planted tree stays in its own chunk and one to a cell, and `RulePlanting::dropped` counts the placements that could not. The manifest has `scatter_asset` on a chunk and `scatter_species` on the world, written only for a world with strata, and `Content::write_world` writes `chunks/scatter_<x>_<z>.scatter`.
  - Added: `ashlar-bevy`'s feature `scatter` and its `ScatterPlugin`, which `AshlarPlugin` does not add. A species in a tile is one entity drawn as instances, in the material a prop of the species wears, through a pipeline and a vertex stage of ashlar's own. A plant takes its level, thins and ends by its own distance, dissolves between levels and is its species' impostor past the last mesh level. `ScatterSettings` and `ScatterLayerSettings` hold the thinning, reach, shadows, `follow_slope`, `sway` and `heavy_wood` of a stratum or a species, and `ScatterLayerSettings::ground_cover()` is grass.
  - Added: plants a game can touch. `ScatterIndex` answers `near`, `ray`, `sweep` and `get`; `ScatterHidden` takes a plant out at every distance; `ScatterIndex::promotion` gives the prop and the transform to stand in its place. Each world keeps its own plants: `ScatterIndex::world` asks one world's by its root, and the index's own questions ask every world's. A question reads no more than the field holds whatever its reach, and a NaN, a negative reach or an origin that is not finite answers nothing.
  - Added: `ashlar_organic::generate_grass` and `GrassSpec` with the presets `meadow`, `lawn` and `dry_tall`: a tuft of real blades at three levels, with `camber` for a blade's shading. `WorldPropArchetype::grass` makes one an archetype, and `ashlar_material::foliage::grass_blade` and `grass_materials` are its graph and its two materials. The default library does not hold them.
  - Added: `ashlar-bevy`'s feature `water` and its `WaterPlugin`, which `AshlarPlugin` does not add. Water is a material of its own: it reads the frame behind it bent by the ripples, absorbs by colour with depth, mirrors the sky by Fresnel and, with `WaterSettings::scene_reflections`, marches a mirrored ray across the screen. Without the plugin the surface shader draws water as before.
  - Added: a flow field. `TerrainSpec::water_flow` and `water_field` answer how the water runs, round rocks and over falls; the content step writes `chunks/water_<cx>_<cz>.ashwater` for each chunk water crosses, named by `water_asset` in the manifest, and `WorldSpec::with_water_cell` sets the spacing. `ashlar::water::WaterField::sample` and `ashlar_bevy::water::water_at` read it on the CPU, and a file with bytes after its field is refused. `water_surface_at` says how high the water stands there, a fall's pool under its sheet included, from the spawned water pieces' own meshes. A ribbon's vertex normal leans along the flow (`flow_normal`, `normal_flow`), so water with no field still runs.
  - Added: on `RiverSpline`, `with_narrows` and `with_flow_speed`, `with_banks` and `with_steady_banks`, `with_rock` and `with_rocks` with `rock_sites`, and `with_fall`. A fall steeper than one in two and a metre high is sheer: the bed is a step, the ribbon stops at the brink and a cooked sheet hangs to the pool. A lower fall is a rapid, white in tongues and stood in waves.
  - Added: a sheer fall's rock. `RiverSpline::fall_rocks` says where rock belongs and `generate_world` makes and places five archetypes; `with_fall_rock` and `with_fall_stone` name the materials and `without_fall_rocks` leaves a fall bare. `PlacedWorldAsset` has `wet`, `tint` and `wear`, none written when plain.
  - Added: rocks seated by their own mesh. `ashlar_world::falls::hang` says how far a placed prop stands over a surface, a fall's loose rock is lowered into what it lies on, and a stone in water is raised or lowered until the water closes round it. `WorldPropArchetype::settled()` asks for it on a hero placement.
  - Added: `ashlar_terrain::Lake`, a body the terrain carves and fills to a level, with `Lake::pond` and `WorldSpec::with_lake`. `water_height` answers for it, and strata treat its shore as a river's. A world takes several rivers, so a brook feeds a lake and another drains it.
  - Added: `ashlar_surface::WaterWaves` in `WaterProfile::swell`, four travelling waves, still by default. `height` and `normal` answer on the CPU what either shader lifts and leans the surface by, and the wind raises them by its square.
  - Added: `WaterRings`, with `drop_in` for a ring and `wake` for a stride of a wake; every water material draws the eight most recent. `WaterMotionMaterial` writes water's motion vectors in the prepass, so a temporal resolve no longer draws moving foam out into streaks. The water draws a line of broken water against what stands steeply out of it.
  - Added: `PlacedWorldAsset::room` and `in_room`, which stand a prop in a structure's room. The world's spawner hangs it under that structure and marks it `AshlarRoomOf`, and the portal culler hides it when the room is not seen from inside that building. From out of doors and from another building it is drawn.
  - Added: `ScatterLayerSettings::heavy_wood`, for a plant whose stalks stand free of its leaves, and `sway`, how far a layer goes for its wind.
  - Added: the settlement's grass, an understory of shrubs and ferns, and reeds that wade are three strata, and its 150 oaks and birches a fourth: 43 moved, the furthest by 6.3 cm. The walker is stopped by a scattered trunk, and the play layer fells the tree under the crosshair with `X` and grows the last one back with `V`. Boulders and logs stay props.
  - Added: the settlement's river has wandering banks, stones, a waterfall of 2.4 m with 23 rocks round it and a rapid of 0.5 m above the bridge; a pond 22 m across lies in the east meadow, fed by a brook and drained by another, with a log afloat that drifts and leaves a wake. A walker wades slower and leaves rings and a wake, but only while its feet are under the water's surface (`water_surface_at`), so not on the bridge, on the arboretum's walkway or in flight. No building, road, bridge or yard moved.
  - Added: the station's fifth section, an arboretum under a glazed dome south of the mess. Its garden is a `WorldSpec` of one chunk set down in the station's chunk: a fall of 5 m in two steps down a cliff, a pool, a stream, ground cover, ferns, shrubs, reeds and seven trees. `FixtureKind::Canopy` (`light-canopy-`) is a grow lamp under the dome. The template game lights canopy lamps as a kind of their own, `RoomLights::canopies`, out of a pool they share with the lamps (`RoomLights::lamp_pool`), so a garden's lamps take no room's strips and a frame draws no more lights than it did. The handheld tier lights two, spread over the garden and turned up for the rest. The station's air moves at 0.3 of the weather's wind. The crew do not use it yet.
  - Added: the station's airlock has a second cycle panel, `airlock-panel-outer`, by the outer door, since the suit lockers hid the first from anyone coming in from the collar. `play::station::is_airlock_panel` knows both.
  - Added: the game's `--no-scatter` and `--no-water` (`?scatter=0` on a page), `--wind S` for a share of the weather's wind, and the loading screen waits for the render world's pipelines.
  - Added: `budgets.ron` holds `scatter_points` and `scatter_bytes` a chunk, and `slice-stats` counts them. The settlement's ceilings are 23,339 points and 332,919 bytes. The station's rows moved for the arboretum: 42 roots where it had 7, 113 materials for 85, 248 far pieces for 136, 36,792 hull bytes for 33,088, 14,055,472 file bytes for 6,498,679, and 2,867 scatter points in 43,028 bytes. `world-frames` draws scatter and water, with `--no-scatter`, `--handheld-scatter`, `--no-water` and `--route arboretum`.
  - Not built: the far tier of merged chunks ADR 0037 decides. Nothing here was run in a browser or on the handheld tier.
- **A metropolis you can walk** (2026-11-30, ADR 0036).
  - Added: the template's third place, `--place metropolis` on `integration-content` and `integration-game`: three by three blocks of the city kit at night in the rain, with a skyline round it. A block is a chunk; one within 64 m is drawn whole and the rest from their far levels.
  - Added: `ashlar_showcase::city::{district, street_cell, skyline, footprints}`, which lay the city a building a block. `metropolis` lays what it laid.
  - Changed: a lobby's leaves are the part `city:lobby-doors`, on sliders that close the entrance; a billboard has a proxy for each post; a vending machine stands clear of a tower's door.
  - Added: nineteen people of the city on nine bodies, with a `RoleTable`, an `ActivityTable` and routines in `integration_content::metropolis::cast`, and a crowd of 40.
  - Added: `integration_content::metropolis::village`, the city's ways and places derived from its blocks as built: pavements, crossings, alleys, the market's lanes, and the shops and bars behind the lobbies with a keeper's spot behind each counter. Everybody has haunts within 95 m of home, where their day's eating, talking and waiting is done.
  - Added: `integration_game::city`, the lights of lamps, signs and shopfronts read from the cooked files, and `SkyShare`; `Place::night_bloom`, a place's gain on the look's night bloom.
  - Added: rain. `integration_game::air::rain` keeps one emitter of streaks ahead of the camera in any place with weather, as heavy as the storm, and none indoors or in the station.
  - Changed: in `ashlar-bevy`'s surface shader a wet, level surface is glossier seen at a grazing angle: its roughness eases toward 0.10 by the cube of one minus N·V. Dry surfaces draw as before; a storm's roads, cobbles and paving change.
  - Added: `CollisionWorld::set_deck_rise`, so people stand on a road, a kerb and a lobby's floor in a place with no height field.
  - Added: `slice-stats --place metropolis` and the place's chunk row in `budgets.ron`. `slice-stats` counts a far chunk past its own world's load distance.
  - Changed: `integration_game::Options::crowd` is an `Option<usize>`, so `--crowd 0` means nobody.
  - Fixed: the city hung a light for every room of every tower, 8,905 in the first three blocks, and asked which of a block's 8,000 rooms the camera saw at each step and turn. It hangs the ground floors' 1,130, ranks them by distance and asks nothing, so a room's lights no longer turn up and down as the camera moves. In a browser a walk's frame went from 19.9 ms to 8.5 ms and its 42 stalls over 50 ms to one.
  - Fixed: a block coming into reach held a browser's frame for 617 ms. The fixtures and the air's effects are worked out from the block's ground-floor rooms, `fixtures::cone_reach` marches in strides of 0.2 m before its 2 cm steps, and `ashlar-bevy`'s portal graph looks a point's rooms up by height in place of testing every room, which also joins storeys without setting every pair of rooms against each other. The worst frame of a minute's walk is 96 ms.
  - Fixed: the game's page names an empty icon, so a browser no longer asks the site for a `favicon.ico` it does not have.
  - Changed: by night the city's key light casts no shadow and gives no light. Its three cascades were 2,620 of a frame's 5,036 draws.
  - Added: `probe.mjs --hold KEYS` walks the page through the window and counts its long frames, and `--draws` says which pass each draw was in.
  - Fixed: the walker stood still a step short of a lowered kerb. Its snap to the ground takes the feet down and no longer takes a push back from the edge below.
- **The template game is the live demo** (2026-11-29).
  - Added: the metropolis is in the site's place list, `examples/web/site/places.sh`, with the settlement and the station. The site is 816 MB of GitHub Pages' 1 GB.
  - Fixed: `examples/web/site/bodypack.sh` fetches the anny clone again when it is not whole or not at the pinned commit; a build cache had restored its directories without their files. The site's API docs are built into an emptied `target/doc`, so they hold the published crates alone.
  - Changed: the site's `demo/` is `examples/integration-game` built for the browser, the hamlet and the station with their people. The viewer of single scenes and materials, `examples/web`, is at `demo/gallery/`.
  - Added: `ashlar_bevy::paint::AshlarPaintTaps` and `AshlarOilPaint::taps`. `Spokes` reads the anisotropic filter along its sectors' own strips, about a fifth of the last pass's time for the same strokes at a small zeta. `Kernel`, the default, draws as before.
  - Added: the template's panel, `integration_game::panel`: buttons for the place, the look, the time of day and the weather in every window, `F1` to hide it, and none in a still. `--no-panel` leaves it out.
  - Added: the template's `Tier`, `--tier desktop|browser`. A browser build draws the `paint` look with `AshlarPaintTaps::Spokes`; nothing else differs from the desktop's frame.
  - Added: a browser build of the template reads its options from the page's query string, `?place=station&look=paint`, and `--shot NAME` or `--hour H` without `--screenshot` opens a window standing there.
  - Changed: `just slice-web` cooks the settlement and the station, builds the body pack when it is missing, and runs wasm-opt at `-O1`. `ASHLAR_PLACES` names the places a browser build is cooked and compiled with.
  - Added: `examples/web/site/game.sh` and `bodypack.sh`, which `just site` and the Pages workflow run. The body pack is built from `naver/anny` at a pinned commit. `examples/web/site/places.sh` names the places the site ships.
  - Changed: `integration_content::people::cook`, `cook_station` and `cook_metropolis` take a `PeopleMaps`, `Full` or `Half`; `integration-content --people-maps half` cooks every person's maps at half the side. The site's build asks for it.
  - Added: a browser's page asks only for the people within 30 m while the place loads, and for the rest once the loading screen has gone (`Tier::people_waited_for`). The hamlet is 90 MB before the first walk and the station 69 MB, from 170 MB and 93 MB.
  - Added: `--inside` and `Place::inside`: a visit that starts past the station's airlock, in the dock. A browser's page does; `?inside=0` starts in the collar.
  - Added: `budgets --game-wasm` and a `game_wasm` ceiling in `budgets.ron`. The `Web` workflow builds the game with trunk, holds its module to the ceiling, opens its page on SwiftShader for the refusal, and measures the station's chunks beside the settlement's.
  - Fixed: the smoke test on SwiftShader. Chrome 158 could not present a WebGPU canvas there and the device was lost on the first frame; `--angle swiftshader` also passes `--use-vulkan=swiftshader --enable-features=Vulkan`.
  - Added: `tools/web-probe/probe.mjs --app slice` measures the template game, `--capture` reads the canvas back from the GPU as a PNG, `--click` presses points of the page, and `--mbps` holds the downloads to a connection's speed and reports what had arrived when the loading screen went.
- **A game's own material** (2026-11-29, ADR 0035). Breaking changes first.
  - Changed: `ashlar_bevy::MaterialHandle` has a `Custom` variant and is non-exhaustive; `AshlarPiece` has a `binding` field; `AshlarPlugin` and `BakedBuildingLoader` have a `vertex` field; `ashlar_people::cooked::MaterialKind` is non-exhaustive.
  - Added: `ashlar_bevy::AshlarPieceMaterials`, a provider asked once per library and binding for a Bevy `Material` of the game's own, with `PieceMaterialRequest` giving the definition's constants and maps and `needs_ashlar_shader()` saying which bindings to leave alone.
  - Added: `CookedVertex::Standard`, a loader-wide layout with Bevy's own normals and tangents that any material draws. The compact layout is the default and is unchanged.
  - Added: `AshlarReady` and `AshlarBounds` on a building's root, and `anti_tiling::is_shadow_view`.
  - Added: `ashlar_people_bevy::AshlarPersonMaterials`, the same for a person's parts, skin variants and far levels, with the cooked types a provider names re-exported from `ashlar_people_bevy::materials`.
  - Added: `ashlar_bevy::CustomMaterial`, the one handle both use, and `AshlarCustomSurface` on every entity drawn in a game's material.
  - Added: `consumers/painterly`, a game outside the workspace that draws a cottage and a traveller in its own material through the public API, and `just consumer`.
  - Fixed: on an unpacked mesh with a vertex colour, ashlar's own material no longer tints by it or reads it as terrain weights.
  - Added: `ashlar_bevy::paint`, three camera passes ported from the `cozy-trains` project's `bevy_camera_filters`: `AshlarOilPaint` (Kuwahara's filter, classic or anisotropic), `AshlarOutline` and `AshlarTiltShift`. `AshlarFilmPlugin` adds them, and a camera without the components draws as before. The template has a `paint` look, `integration-game --look paint`.
  - Added: `AshlarPlugin::far_levels`. `FarLevels::LastMeshLevel` draws a far building's last mesh level in the impostor's place, so it wears the game's material.
  - Added: `AshlarBounds::corners`, `world_center` and `in_world`.
  - Added: `AshlarPersonMaterials::with_distant` and `DistantMaterialRequest`, `PersonMaterialRequest::feature` with `HeadFeature`, `PersonReady` on a person's root, and the cooked part names as constants in `ashlar_people::cooked::part_names`.
- **Species, and bodies of any size** (2026-11-29, ADR 0034). Breaking changes first.
  - Removed: `ashlar_people_bevy::drive::EYES`, `FOOT_GROUND` and the levels' `MIDDLE` and `REACH`; `ashlar_people_nav::building::HALF_WIDTH` and `BODY`. A person's measures are `ashlar_people_bevy::PersonBuild`, taken from their skeleton at spawn, and a building's ways are derived for an `ashlar_people_nav::Walker` through `RoomNavBuilder::walker`. `head_turn` takes the eyes' height.
  - Changed: the template's people are measured, not assumed 1.75 m: eyes at 1.53 to 1.72 m against 1.55, level-of-detail ranges 3.5% nearer to 8% further, and scene close-ups aim about 5 cm lower.
  - Changed: the canonical pack is made as `.bodypack` version 3 by `pack-anny`: 280 morphs and 46 declared sliders, per-corner UVs. A human comes out as before.
  - Added: `ashlar_people::Species`, data a game brings: control ranges, a skin pigment, eye and hair colours, beards, and parts such as tusks, on the canonical body. `CharacterSpec::species` carries it and `AppearanceSpec::pigment` tints the baked skin. The library ships `Species::human()` alone; the template's elf and orc are in `examples/integration-content/species.ron`.
  - Added: the studio's Kind tab, with the species picker and the pack's sliders, and its `--species`, `--species-table`, `--outfit` and `--expression` flags.
- **People on the rest of ashlar** (2026-11-29, ADR 0034). Breaking changes first. The entries below this one describe the people crates as they were when each was written; where they name something this entry removes, this entry is right.
  - Changed: every cooked person is cooked again, `COOK_REVISION` 8, `BODY_VERSION` 7 and `PERSON_VERSION` 8, and everybody is cast afresh: a person is drawn from their seed and the hash of their role's key, so the same seed gives another body, face, hair and dyes.
  - Removed: the enums `ashlar_people_cast::Role` and `Department` and `ashlar_people_life::Activity`, with `Routine`'s named days. A game writes an `ashlar_people_cast::RoleTable` and an `ashlar_people_life::ActivityTable`; the hamlet's and the station's are in `examples/integration-content/src/cast_tables.rs`. A village that names an activity its table lacks is refused, `VillageError::Activity`.
  - Removed: `ashlar_people_bevy::PeopleIndoorLight`. People take the rooms' bounce from `ashlar_bevy::AshlarInteriorLight` by the share a game sets, `PeopleInteriorLightShare`, 0 by default; the template's station sets 1.
  - Changed: `ashlar-people-bake` links no Bevy and has no `astc` feature. Cloth, leather, metal and trim are `ashlar-material` graphs baked through `ashlar_people_skin::MaterialSynthCatalog`; `synthesize_planes` takes its thread count and returns a `Result`. The cook and the studio's preview read one recipe, `ashlar_people_bake::recipe`.
  - Changed: each people shader has one uniform block at `@binding(100)`; a struct literal of `SkinExtension`, `HairExtension`, `EyeExtension` or `ClothExtension` is written anew.
  - Changed: `.bodypack` is version 3: declared regions and sliders, UVs per face corner, bind rotations, bone roles, twist drivers, named sockets, the pack's own materials and maps, and a `HeightPolicy`. A version 2 file is read and upgraded.
  - Changed: `ashlar_people::cooked::PersonRecipe::head` is an `Option`; `CookedBone` has `role` and `twist`; `CookedSocket` has `name` and an optional `id`; `CookedClip` has `contacts`; rotations are `cooked::PackedQuat`.
  - Changed: `ashlar_people_life::Village` has `walls`; a struct literal must give it, and a village file without it reads as before.
  - Changed: `ashlar-people-bevy` holds feet on a game's `PeopleGround`, through `PeopleGroundPlugin::<G>`, and does not depend on `ashlar-people-nav`.
  - `ashlar-people-packer pack-gltf` packs a rigged glTF from Blender, with an optional `.bodypack.ron` manifest: binds from the file's inverse bind matrices, every set of influences cut to the four largest, shape keys on every mesh, materials with their maps, humanoid regions from the skin weights where the skeleton is one. The character keeps the size it was drawn at unless the manifest says otherwise.
  - A character that is not one of the library's people is cooked whole, in its own materials, with no generated face, hair or garments; `cook_head` and `cook_garments` refuse it. Its declared sockets are spawned by name, `ashlar_people_bevy::{PersonSocket, socket_named}`, and a tool's `socket` can name one. `ashlar-people-packer cook-character` cooks one with its clips and `people-studio --body x.body` shows it.
  - `ashlar_people_anim::{from_bvh, from_bvh_in, from_gltf}` read clips from other tools, `onto_skeleton` plays one on the skeleton it was made for and `retarget_generic` moves one onto a rig; `PeopleWorkshop::cook_body_with_clips` cooks them into a body.
  - `ashlar_people_nav::BuildingNav` derives the ways of a cooked building: storeys from its merge groups, doorways from the portals its collision proxies leave passable, ways that clear the proxies, flights from proxies whose tops rise, and narrow places. The template's station takes its ways from it, where they were written by hand. `Ways` routes by A\*, and `avoid_velocity` keeps walkers off each other and the ways' walls.
  - `ashlar_people_bevy::PersonReach`: a hand reaches for a point with two-bone arm IK, and `ashlar-people-life-bevy` sets it for the tool of somebody's work.
  - The station's reactor technician takes the midnight meal at 02:00, a quarter of an hour later, so the bridge is not empty at the handover.
  - Removed, because nothing called them: `CookCache`, external `.ktx2` maps, the shared `.motion` bank, `PoseStack`, `BoneMask`, `HandReach`, `OutfitSpec`, `WorldStage`, and the scene crate's `Choice` and `Interact` beats, occlusion tests, walk-and-talk and viseme hook.

- **An outside to the station** (2026-11-27, ADR 0033).
  - The template's station has a skin made from its plans, `integration_content::station::skin`: an elliptic pressure tube of 48 sides round each span of a section's rooms, `shells`, eased shoulders where a tube meets a larger one, `taper`, faceted caps at the dock's port and the bridge's nose, a lined tunnel out through the tube for every viewport, `tunnels`, ring frames, handrails, hazard bands on the airlock, and floodlights on the north flanks the sun never reaches. The truss crosses the works' tube on saddles, and what stands on a tube stands at its height, `exterior::Layout`. The hull drops its bezel rings.
  - Each section's viewports glow from far off, `station:window-lit`, a stand-in past the first level in the section's own file; the game dims it on the night shift and with the section's power.
  - The showcase's station kit: a 1.8 m truss whose lattice lasts to the first coarse level, wings with a lattice spar and stays, radiators of thin panels in tube frames, the shuttle's plating at the hull's scale, `hull::PANEL_SCALE`, `exterior::{tanks, whips, flood, running_lights}`, and `station:hull-panel`, `station:tank`, `station:flood-lens`, `station:beacon-white` and `station:window-lit`.
  - Changed: `capture::Shot` has `eye`, a free camera's world point; a struct literal must give it. `--eye X,Y,Z` and `--look-at X,Y,Z` place one, and `landmarks::station::OUTSIDE_SHOTS` names seven shots outside, which the station's tour and `--film` take.
  - Outside the station's hull the game takes an outdoor exposure, `lights::STATION_OUTDOOR_EV`, no haze, 300 m light clusters, the floodlights' shadowed spots, `space::{hang_floods, show_floods}`, and a shadowless fill from the planet's side, `space::{planet_fill, PLANET_FILL_LUX}`.
  - The station's ceilings in `budgets.ron`: file bytes 6,498,679 where they were 5,651,025, raised by hand; terrain bytes 33,088 where they were 109,203 and far pieces 136 where they were 139, by the ratchet.

- **A crew** (2026-11-27, ADR 0032). Breaking changes first.
  - Changed: `ashlar_people_life::Village` has `keep_right`, `ashlar_people_life_bevy::OpenDoorsPlugin` has `passes`, and `ashlar_people_wardrobe::JacketPattern` has `collar_m`, `yoke`, `pockets`, `boards` and `over_m`. A struct literal must give them; a village file without `keep_right` reads as before, with the lanes 0.9 m from the way.
  - Changed: `Activity`, `EquipmentSlot`, `TorsoStyle`, `LegStyle`, `BeltStyle`, `FootwearStyle`, `ArmorStyle`, `ClosureCut`, `OutfitPreset` and `Role` have new variants; an exhaustive match must take them.
  - The wardrobe cuts a work suit, `TorsoStyle::Jumpsuit` and `LegStyle::Coverall`, zipped, with a yoke, collar and cuffs in the facing's colour and patch pockets; `EquipmentSlot::Outer` holds a coat, `outer:lab_coat`, a jacket with shoulder boards, `outer:duty_jacket`, or a strap harness, `outer:harness`, cut over it; `BeltStyle::Webbing` and `ToolBelt`, `FootwearStyle::DeckBoots` and `ArmorStyle::WorkGloves`. Presets `CrewJumpsuit`, `CrewHarness`, `CrewLabCoat` and `CrewDutyJacket`.
  - The skin library has `cloth:ripstop`, `cloth:webbing`, `cloth:coated` and `polymer:rubber`, `polymer:boots` and `polymer:gloves`.
  - `ashlar_people_cast::Role::CREW`: seven crew roles in four `Department`s, each a colour.
  - `ashlar_people_life::Activity` has `Operate`, `Adjust`, `Mend`, `Inspect`, `Read`, `Tend`, `Cook` and `Dine`, a meal others can see, with their clips in `clips_for`.
  - Six takes from ARDY: `console`, `panel`, `read-pad`, `inspect-up`, `crouch-panel` and `tend-rack`, each ending within 0.049 m of `idle`'s pose.
  - The showcase's `scifi:hand-tool`: a datapad, a scanner, a torque driver and a sample tray.
  - `ashlar_people_bevy::PeopleIndoorLight`: the light that has gone round a room, on the people in it as on its walls, and `IndoorMaterial`, which a person's plain parts and merged meshes are drawn in while it is there. Changed: `SkinExtension`, `HairExtension`, `EyeExtension` and `ClothExtension` have `indoor`; a struct literal must give it. The template's station keeps it at its rooms' bounce, so the crew no longer draw darker than the walls beside them.
  - The template's station has a crew of eight on five bodies, cooked into `station/people`, whose village the content step writes from the station's sections; five hand tools lie in its sections; `integration-content diary --place station`; the game stands people on the station's deck, and its tour has seven stills with the crew in them.

- **The ends of a walk, a tool in the hand and a scene's ground** (2026-11-27, ADR 0031). Breaking changes first.
  - Changed: `ashlar_people_scene::Stage::ground` and `ashlar_people_scene_bevy::SceneStage::ground` return `Ground`, which is `At(height)`, `Level` or `Unknown`, where they returned `Option<f32>` and meant both level ground and ground not known by `None`. A stage that returned `Some(height)` returns `Ground::At(height)`; one that returned `None` because it has no heights returns `Ground::Level`, the default; one that returned `None` because the ground had not loaded returns `Ground::Unknown`.
  - Changed: `ashlar_people_anim::Retarget` has `shift`, and `Take` has `follows`. A struct literal of `Retarget` must give `shift`; a sidecar without `follows` reads as before.
  - Changed: a cooked body is version 4: `ashlar_people::cooked::CookedClip` has `travel`, a clip played once that travels keeps its path along the ground, and every body is cooked again. `ashlar_people_life::Resident` has `stride`, `setting_out` and `stopping`, and `Moment` has `gait`; a struct literal must give them, and a village file without them reads as before. `ashlar_people_anim::Retarget` has `travels` and `Take` has `from` and `travels`.
  - A walk sets out from a stand and comes to one in clips of its own, where it was the stand faded into the walk with the body at full pace from the first frame: `ashlar_people_life::Gait` and `along`. Four of the clips are cut from the walk's own take, `walk-start`, `walk-elegant-start`, `walk-elegant-stop` and `stroll-stop`, and two are new takes from ARDY, `walk-stop` and `stroll-start`, each the best of 32 samples by how near its pose comes to the loop's first and to idle's; a clip with `"travels": true` has its path taken out of its poses and kept, `Clip::travel`, and the body is moved along it. Between the two the loop is walked as much faster as makes up the time they take, a quarter at most, and ends on a whole loop where the stop begins, so the walker arrives when the plan says; a walk too short for that leaves the stop out, then the start. The foot lock holds the feet as before, within 1.1 cm in the probe.
  - Changed: `ashlar_people_life::Tool` has `spot`, `grip` and `both_hands`; `ashlar_people_life_bevy::Bracket`'s ends are `Played`, a clip and whether it plays backwards, where they were clip names; `CarryToolsPlugin::grip` is an `Option`, and nothing takes a tool's grip from the village. A village file without the new fields reads as before.
  - `ashlar_people_life::Life::takes_tool`: of those at one work at a place, whoever began first takes up its tool and keeps it to the end of their stay, and one who began while it was in somebody's hands goes without for the whole of theirs, so a tool no longer goes from one pair of hands to another. A tool can lie at one spot of its place, and only whoever works there takes it.
  - A tool for two hands is held the right way up: its head lies past the hand the clip of its work holds furthest from the chest, `Clip::far_hand` and `Villager::far_hand`, where it went past the right hand at the wrong end of the tool, and a rake and a broom were held with their heads at the shoulder. The kit's tools lie with their heads at `-x`. The near hand holds the rake 0.42 m from its top, the broom 0.52 m and the axe 8 cm from its end, and the hammer by its handle where it held it by its head. `ashlar_people_anim::reaches_of` measures a take's hands for a step with no rig. Changed: `in_hands` takes the near hand and the far one.
  - A tool is picked up with `put-down` played backwards and put down with it played forwards, so the hands come down to the same place both times, and goes from where it lies into the hands over `GRASP`, 0.15 s, from the frame a hand is lowest, and back the same way: `Villager::grasp`, `ashlar_people_life_bevy::on_the_way`. The template lays each tool where the grips of a body come down at its spot, along the line from the left hand to the right, on the slope of the ground under it: `streets::laid`, `PUT_DOWN_GRIPS`. Filmed on the first day, the hand came down 0.6 to 3.3 m from the tool it took up and the tool went there in a frame; now 2.6 to 5.4 cm on flat ground and 14.5 cm at the stall, on a steep slope, taken up over nine frames.
  - A take can follow another: `"follows": "sit-down"` places it so its first frame's hips stand where that take's last frame leaves them, by `ashlar_people_anim::following`. `sit` follows `sit-down` and `get-up` follows `sit`, so the hips no longer slide 6 to 9 cm along the bench as one fades into the next; the feet move instead, and the lock holds them. The template's sitters stand 0.40 m out from the bench where they stood 0.50, `SEAT_REACH`. The example `stay_ends` measures the hips and hands at the ends of a stay on cooked bodies.
  - The template game: `--film-before N` writes the first frames of a film's loading, `--log <dir>` logs every frame of a still as a film's log does, and the log has each person's hips and hand grips and each tool of somebody's work.
  - A scene shows nobody on ground the stage does not know: an actor there is not seen, and one waiting to come on at an entrance there is put there unseen, so a game that spawns people only near spawns them once the ground is known. The day watchman was drawn at height 0, 3.3 m under the bridge, for a frame in one entrance of twelve; in twelve after, in none.
- **Gestures, and the ends of a stay** (2026-11-27, ADR 0030). Breaking changes first.
  - Changed: `ashlar_people_life::Moment` has `turn_in`, `turn_out` and `heeds`, `ashlar_people_life_bevy::LifeSettings` has `brackets`, and `ashlar_people_anim::Retarget` and `Take` have `anchor`. A struct literal must give them.
  - Fifteen takes from ARDY in `assets/people/motion`: `nod`, `point`, `shrug`, `beckon`, `bow`, `hand-up`, `give`, `take`, `sit-down`, `get-up`, `pick-up` and `put-down`, played once, and the loops `stand`, `attend` and `talk-quiet`. Each starts and ends within 0.065 m of `idle`'s pose, or of `sit`'s. No shake of the head: ARDY gave none that read as one.
  - `ashlar_people_anim::Anchor`: a sidecar's `"anchor": "feet"` places a take by its feet, and `sit` is placed so. `Clip::lowest_hand` says when a hand comes lowest.
  - `ashlar_people_life_bevy::Bracket` and `brackets_for`: a stay opens and closes with a clip played once, read from the plan's time. A villager sits down before a spell on a bench and gets up after it, and picks the tool of their work up and puts it down; `Villager::holding` says when the tool is in the hands.
  - People in company turn half way to whoever is speaking and look at them, and go over to the next speaker over `ashlar_people_life::HEED`.
  - The template's villagers are cooked with the fifteen, 0.58 MB more a body; a sitter's spot is where their feet are, `SEAT_REACH` out from the bench. The watch at the bridge is acted with a raised hand, a point, two nods, a bow and a shrug, says its close-up lines in `talk-quiet`, waits in `stand`, and is 52 s long.
- **Feet on the ground, and the frames between** (2026-11-27, ADR 0029).
  - `ashlar_people_anim::feet`: `Contacts` says which feet each pose of a clip has down, and `FootLock` holds a foot that is down where it was put down with two-bone leg IK, letting it go when its clip lifts it or the body has moved 30 cm or turned 0.6 rad from it. `foot`, `slide` and `world` measure it. `Rig::from_cooked` measures a cooked skeleton. The examples `foot_slide` and `feet_trace` measure the slide on cooked bodies.
  - `ashlar_people_bevy` holds the feet of everybody at street detail: `PersonFeet` and `PersonRig` are put on a person spawned, and `BodyFeet` is a body's rig and contacts. A planted foot slid up to 16 cm in a step and 30 to 90 cm as a walk started, stopped or broke into a run; held, a centimetre at most.
  - `Unposed` and `AnimatePlugin`. A driven person is hidden the frame they are spawned and posed the first frame they are drawn, as is one just come into view; the dressing runs after `DrivePeople::Apply`.
  - A skin that becomes visible is given its own joints as the frame before's, so a garment put on, a head for a close-up or a person come into view is not drawn dark for a frame under the temporal resolve.
  - `drive::STEP_RATE`: a person driven up or down a step goes over it at 2 m/s.
  - `ashlar_people_life_bevy`: a villager fades out of the clip the step before ended in, a walk held where it stopped, and out of the clip they were last in when it changes with nothing planned.
  - `ashlar_people_life::Life::send_home`: one walking finishes their walk and turns for home where it ends.
  - `ashlar_people_nav`: a walk from a spot past its node joins the way where it comes nearest the spot, and does not cut across to the next node.
  - The template's content step marks the two nodes beside the well narrow; the game's footing for people looks through a bench; and `--film <dir>` films a shot frame by frame with a log of every person, with `--film-for`, `--film-every`, `--film-step`, `--film-follow`, `--film-dolly`, `--film-storm`, `--film-player`, `--film-feet` and `--storm-level`.
  - Changed: walks to and from spots past their nodes are other lines, so where people stand at an hour differs.
  - A person driven more than 0.75 m up or down in a frame is put there rather than eased; the day watchman no longer stands sunk to his knees, or out of his close-up, in a scene held for a still.
  - `ashlar-bevy`: the clouds drift on `AshlarClock`, from nothing at a settle, so an outdoor still's sky repeats. A still of the template lets go of held feet and poses everybody afresh a frame before its resolve's history restarts. A film logs the frames before it starts into `before.txt`, and each person's drive.
- **Staged scenes** (2026-11-26, ADR 0028). Nothing existing breaks.
  - `ashlar-people-scene`, with no Bevy: a `Script` of roles, marks, a track of `Beat`s a role and a track of `Shot`s, read from RON with `Script::from_ron` and checked with `Script::check`. `Staged::plan` plans it from the people cast as each stood when it began, the game's `Stage` and the roles lost; `Staged::moment` reads every role's drive, look and face and the camera's `View` back at any time; `cues`, `said`, `point` and `shots` say what happens when. `face::mouth` moves a mouth with a line, which is not lip sync, and `face::FACE_SHAPES` names the 26 shapes a scene moves.
  - `ashlar-people-scene-bevy`: `ScenePlugin<S: SceneStage>`, `SceneAsset` and its loader for `.scene.ron`, and `ScenePlay`, which waits for its cast, claims them as `"scene"` at 100, writes their `PersonDrive` and `PersonFace`, and lets them go where it leaves them; `pause`, `resume`, `skip`, `stop` and `hold_at`. `SceneEvent` says what happens. `SceneView` is the camera the scene wants, and `SceneCamera` on a camera has the scene drive it. A stronger claim on an optional role loses that role and the scene goes on; on any other it stops.
  - `ashlar_people_bevy::PersonFace`, weights of the face's shapes laid over the preset, and `CloseUp`, a head a spawned person is drawn with while it is on them.
  - `ashlar_people_bake::PeopleDetail::CLOSE_UP` and `PeopleWorkshop::keeping_shapes`.
  - The template's content step cooks heads for close-ups of the two watchmen and the elder into `people/close/`, 3.96 to 4.26 MB each with BC7 maps, and copies the scenes from `examples/integration-content/scenes/` into `scenes/`. The game plays the watch changing at the bridge with `G`, skips it with `Enter`, and plays it as the clock passes 17:36; its lines are shown at the foot of the screen. `--scene NAME`, `--scene-at SECONDS`, `--scene-after SECONDS` and `--no-close-ups` play it for a still or a timing.
  - Changed: a villager given back to their plan fades out of the clip they were handed in, where they cut to their plan's.
  - Changed: the template's `people::CookedPeople` is no longer `Eq`.
- **What people do all day** (2026-11-25, ADR 0023).
  - `ashlar-people-life`: a `Village` of places, ways and residents with a `Routine` each, and `Life`, which plans a resident's day ahead and reads it back at any time with `moment`. The plan depends on the village, the resident and the day's number alone, so the clock can jump and a still repeats. `ashlar-people-bevy` re-exports it as `life` and loads a `.village.ron` file as a `VillageAsset`.
  - The template's content step writes `people/hamlet.village.ron`, and the game plans from it: people draw water, keep and look over the stall, work the field, sweep, split wood, sit on the benches, talk on the green and go home through their own doors, which open for them. `integration-content diary [DAY] [--at HOUR]` prints everybody's day.
  - People take up the tools of their work: a rake at the field, brooms by the doors and the stall, an axe and a hammer in the woodcutter's yard. A `Place` of a village has `tools`, each a loose thing the game puts in the worker's hands. `ashlar_people_bevy` re-exports `SocketId`.
  - A routine's task can be a round (`Where::Round`: every place of work that takes it, nearest next) and can be one that must be done (`Task::must`). Meals are, and so is the watchman's round of the street's lamps at dusk and dawn; a lamp he sees to casts its light from when he lights it. `Life::last_did` says when somebody last did a thing at a place.
  - A storm sends people home and they come back out when it passes: `Life::send_home` and `Life::call_back`, the one way a plan is set aside. The watchman stays out.
  - A street lamp's glass is dark until the watchman lights it: the template cooks each street lamp as a loose thing with an `@out` twin of the kit's unlit post, and the game swaps the file. A round is walked in the order that walks least.
  - People run home from a storm. `Resident::hurry` is a second pace, `Moment::pace` says how fast a walker goes, and every villager is cooked with the `jog` take. The elder walks.
  - Three more residents, eleven in all: a baker, a farmhand and a night watchman on `Routine::night_watch`, who sleeps by day.
  - A person under the crosshair can be asked what they are about with `E`: the play layer's `Act::Ask`, answered from their plan.
  - Nine more takes in `assets/people/motion`: `sweep`, `hoe`, `weed`, `chop`, `hammer`, `draw-water`, `stretch`, `sit` and `tend-lamp`. Every villager is cooked with their walk and the other sixteen.
  - Changed: the game's `people::CAST` and `people::Day` are gone, and `landmarks::ROAD` with them. The three stills of the people are taken at other hours and places, and show other things.
- **People** (2026-11-25, ADR 0022). Nothing existing changes.
  - Nine crates: `ashlar-people`, `ashlar-people-skin`, `ashlar-people-wardrobe`, `ashlar-people-anim`, `ashlar-people-cast`, `ashlar-people-gltf`, `ashlar-people-bake`, `ashlar-people-bevy` and the tool `ashlar-people-packer`, with `examples/people-studio` to look at one person. `ashlar-bevy` does not depend on them.
  - `ashlar_people_cast::Person::cast(seed, role)` makes a farmer, villager, merchant, guard, traveller or elder: body, face, hair, dyed clothes and gait.
  - `ashlar_people_anim` reads an ARDY take from its `.npz` and retargets it onto a person's own rig, with the legs solved again by IK, and `find_loop` finds the stretch of a take that repeats. Twelve takes are in `assets/people/motion`, each with a sidecar of its prompt, seed and model.
  - `ashlar_people_bake::PeopleWorkshop` makes a person at `PeopleDetail::PORTRAIT` or `STREET`: `spawn` into a world, or `cook` to an `ashlar_people::cooked::CookedPerson`, which `to_bytes` writes as a `.person` file.
  - `ashlar_people_bevy` is what a game links: `AshlarPeoplePlugin`, `PersonFile` to spawn a cooked person when its file loads, and `PersonAnimation`, which plays a named clip, fades out of the one in `leaving` and turns the head by `look`.
  - The template's content step cooks eight villagers into `people/`, and the game loads them: five on the road and three on the green. The game links `ashlar-people-bevy` beside `ashlar-bevy` and `bevy`. Eight cost 4 to 5 ms a frame on a desktop GPU. The tour has three stills of them, `people-green`, `people-road` and `people-street`, and is 72 stills.
  - A cooked person's maps can be BC7: `ashlar_people::cooked::MapEncoding`, and `ashlar_people_bake::block_compressed` behind the crate's `bc` feature. Built with `bc`, the template's content step writes a second copy under `people-bc/`, and the game loads it where the adapter samples BC. A person's maps go from 31 MB to 7.7 MB in memory. The cooked file is version 3, and a version 2 file is refused: run the content step again.
  - The body pack is not committed. `ashlar-people-packer pack-anny` builds `assets/people/canonical.bodypack`, and without it no people are cooked.

### Changed

- **Faces in close-up** (2026-11-27, ADR 0028 amended). Breaking changes first, each with what replaces it.
  - A `.head` is version 3: its lower teeth and tongue carry the body pack's jaw shapes. A version 2 head is refused; run the content step again.
  - `AshlarPerson` has `shaped_parts`, the head's other parts with shapes and their names, which the pose gives the skin's weights by name. A struct literal must give it.
  - `PeopleDetail` has `head_maps`, whether a head keeps its own skin colour map: `CLOSE_UP` does, `PORTRAIT` and `STREET` do not. A struct literal must give it. A head with its own map is drawn in it over the body's normal and roughness maps, when dressed and after a change of heads.
  - A shape's normals are worked out over the skin as one surface, not over the skin cut along its UV seams, so no seam on the jaw or the neck turns when the face moves. Every head's file changes.
  - The eye's wet coat lies on the eyeball's normal, so the iris and the white show at dusk, at noon and in a storm, near and at five metres. Every eye in the stills changes.
  - `ashlar_people_scene::face::mouth` opens the jaw to 0.35 where it opened to 0.2.
  - Added: `ashlar_people_bake::COOK_REVISION`, the revision of what the cook writes into files of an unchanged layout. The template's content step keys every people's file on it, so the people are cooked again.
  - A close-up head is 4.64 to 4.98 MB with BC7 maps, where it was 3.96 to 4.26; the night watchman's takes 8.22 MB of meshes and 6.82 MB of maps on the GPU, where it took 8.20 and 5.42.
  - The teeth and the tongue are shaded at their vertices by how far into the mouth each is, and the enamel is ivory: an open mouth is dark where it was a light blue-grey band.
  - The skin's shoulders are a piece of their own, `human_body_shoulders`, and a jacket with a bound neck covers the upper arms and not the shoulders: the robe's neckline shows skin where it showed the robe's inside in blocks. A person whose shoulders show draws one piece more.
  - Trim on a jacket, a binding, a facing or a placket, stands 2.5 mm off the cloth under it, where the two lay in one surface and flickered in blocks.
  - `COOK_REVISION` is 4.
- **A crowd** (2026-11-26, ADR 0027). Breaking changes first, each with what replaces it.
  - A `.body` is version 3, a `.head` version 2 and a `.garment` version 2: each holds `distant`, its pieces for further off, `ashlar_people::cooked::CookedDistant`. Files of the old versions are refused; run the content step again. A `.person` is unchanged.
  - `PeopleDetail` has `distant`, whether a cook writes those pieces: `STREET` does, `PORTRAIT` does not. A struct literal must give it.
  - A spawned part's `VisibilityRange` is the library's: `LevelsPlugin`, which `AshlarPeoplePlugin` adds, gives every part of a person the range of its levels, capped by the part's own `visible_to`. A game that set ranges on a person's parts loses them.
  - `PersonPart` is on every drawn part of a person, with its triangles and its `PartLevels`.
  - Added: levels of detail by size on screen. `PeopleLevels` (the sizes, in pixels of a person 1.7 m tall, and how often each level is posed), `PeopleView` (the camera they are seen from), `PersonLevel` on each person, `LevelDistances` (the metres for the camera this frame), `Posed`, the `LevelPeople` set and `DistantMaterial`. Past street detail a person is one merged mesh of the pieces their outfit shows, posed every second or fourth frame with no face; out of view and not near they are not posed; past the shadow size they cast none.
  - Added: presence by distance. `PersonNear` spawns a person from their recipe's path only while they are seen and near the camera, with `PresenceSettings`, `PresencePlugin` and the `PresencePeople` set; away, they hold nothing, and they come back in what they wore.
  - `ashlar-people-life-bevy` writes where an unspawned villager is, which way they face and whether they are seen.
  - `ashlar_people_bake` has `DISTANT_LEVELS`, `DistantLevel` and `drawn_far`, and the cook writes the pieces with `meshopt`'s simplifier. `person_stats` prints a recipe's mid and far meshes.
  - The eye shader holds the mirror image round the eye at 0.08 of its strength, where it was 0.3, so an iris in the shade of its socket reads under an open sky. Every near eye in the stills changes by a few pixels.
  - The template game marks its camera `PeopleView`, spawns its residents with `PersonNear` within 90 m, and has lost `far_shadows`. A watchman's storm recipe is held only while he is spawned. `--crowd N`, `--model NAME@X,Z,FACING[,rest]`, `--levels street|mid|far` and `--near METRES` are added, and `--time` writes the people's meshes, casters and triangles, the worst frame and how many people came in.
  - The template's content step removes every people's file it wrote that no recipe names, and its keys see the levels' settings.
  - Measured with `--crowd`: 200 people in the view over the green and the road take 24.0 ms a frame where they took 36.3, 100 take 20.0 where they took 28.5, and their meshes drawn go from 2,333 to 352 and their triangles from 12.2 million to 2.9 million. With everybody forced to street detail the 200 take 37.4 ms. `AnimatePeople` takes 0.24 ms for 199 where it took 0.72. People near are drawn as before but for their eyes. The files come to 105.4 MB plain and 87.3 MB with BC7 maps, where they were 102.3 and 84.5.

- **A head of one's own** (2026-11-26, ADR 0026). Breaking changes first, each with what replaces it.
  - A `.person` is version 5 and names a head: `PersonRecipe::head`. A `.body` is version 2 and holds the skeleton, the skin below the neck in pieces and the clips; the head, the face's shapes and the hair are gone from it. Files of the old versions are refused; run the content step again.
  - Added: `CookedHead` (`.head`, magic `APHD`, `HEAD_MAGIC`, `HEAD_VERSION`, `HEAD_EXTENSION`), the skin of the head and the neck with the face's shapes, the eyes, lashes, brows, teeth, tongue, beard and the hair cut for each headgear, and the body it fits. Its skin's material names no maps; it is the person's colouring, drawn over the body's maps on all their skin.
  - `CookedBody::morph_names` is `CookedHead::morph_names`.
  - `PeopleWorkshop::cook_body(spec, takes)` takes no hair and no clips. Added: `PeopleWorkshop::cook_head(body, head, hair, clips)`, a head for a body, the body's own or another person's.
  - Added: `ashlar_people::generate_character_with_head`, a body baked with another person's head and neck on it, giving way to the body's down the neck, with the body's skeleton; and `BodyRegionMask::HEAD_AND_NECK`.
  - `ashlar_people_bevy::PersonAsset` has a `head`. Added: `HeadAsset`, `HeadLoader` and `PersonHead`, which `PersonFile` gives a person from their recipe. A head cut for another body is not put on. A person whose colouring is not their body's has a skin material of their own, shared by everybody on that body in that colouring.
  - `AshlarPerson::body_entity` is the head's skin, which carries the face's shapes, or the root for a person with no head.
  - The template's content step cooks nine bodies and eleven heads for eleven people. The night watchman has his own face, hair and colouring on the day watchman's body, and the farmhand has the woodcutter's body and a head of his own. `person_stats` reads `.head` files and estimates what a file takes on the GPU.
  - Measured: everybody else is drawn to the pixel as before, but for the woodcutter, a step later on the path in one still because the farmhand walks on his legs. A person draws one part more. One more person on a body already loaded costs a head, 1.71 MB on disk with BC7. The files come to 102.3 MB plain and 84.5 MB with BC7 maps. The frame is about 0.3 ms slower where people are in view.

- **A person is a body and what they wear** (2026-11-26, ADR 0025). Breaking changes first, each with what replaces it.
  - A `.person` is a recipe, version 4, `ashlar_people::cooked::PersonRecipe`: a `.body` and the `.garment` files worn over it, named relative to the recipe. A version 3 file, the whole person baked together, is refused; run the content step again.
  - `CookedPerson` is gone. `CookedBody` (`.body`, magic `APBD`) holds the skeleton, the skin in pieces, the face, eyes, hair and clips; `CookedGarment` (`.garment`, magic `APGM`) holds what one slot puts on one body. Both keep their parts in a `CookedDrawn`, and each part has a `Shown`. `COOKED_MAGIC`, `COOKED_VERSION` and `COOKED_EXTENSION` are `PERSON_MAGIC`, `PERSON_VERSION` and `PERSON_EXTENSION`, beside `BODY_*` and `GARMENT_*`. `CookedError::NotAPerson` is `CookedError::Magic { what }`, and the other variants name the kind of file.
  - `PeopleWorkshop::cook` is gone: `cook_body(spec, hair, clips, takes)` cooks a bare body with a cut of hair for each `HairClipMode` asked for, and `cook_garments(spec, wardrobe)` a garment for each slot the wardrobe fills. `capture` returns a `CookedBody`. `block_compressed` takes and returns a `CookedDrawn`. `PeopleWorkshop::hair_clip_mode` says which cut a wardrobe needs.
  - `ashlar_people_bevy::spawn_cooked` is gone; a person is spawned by the `DressPlugin`, which `AshlarPeoplePlugin` adds. `PersonAsset` is the recipe, with `body` and `garments` handles. `BodyAsset`, `GarmentAsset`, `BodyLoader` and `GarmentLoader` are added, and a body's or garment's meshes, maps and materials are labelled assets of its file, shared by everybody who loads it.
  - Added: `PersonBody`, the body a person is spawned with, and `Outfit`, what they wear, which a game changes in play; a change is put on when its garments have loaded, and `Dressing` is on the person until then. A garment cut for another body is not put on.
  - Added: `GeneratedCharacter::body_regions`, the region of each triangle of the skin; `EquippedCharacter::equipment_slots` and `worn`, with `WornSlot`; `WardrobeSpec::covered_by`; `EquipmentRegistry::hair_clip_mode`.
  - The template's content step cooks ten bodies for eleven people: the night watchman is the day watchman's brother, on his body. Each watchman has a second recipe, `@storm`, and the game puts the watch's cloak on them in a storm. `person_stats` reads all three kinds of file, and counts a `.person` as it is drawn.
  - Measured: the ten stills of ADR 0024 differ by a mean of 0.0010 of 255 or less. The four people counted whose body did not change draw the triangles they drew before; a person in a dress draws five more pieces of skin. The files come to 105.8 MB plain, as before, and 87.8 MB with BC7 maps, where they were 87.1. The frame did not get slower.

- **People are driven, and a plan is one driver** (2026-11-25, ADR 0024). Breaking changes first, each with what replaces it.
  - `ashlar_people_bevy::life` is gone, and `ashlar-people-bevy` no longer depends on `ashlar-people-life`. Name `ashlar_people_life` itself, or `ashlar_people_life_bevy::life`.
  - `VillageAsset`, `VillageLoader`, `VillageLoadError` and `VILLAGE_EXTENSION` moved from `ashlar-people-bevy` to `ashlar-people-life-bevy`, and `AshlarPeoplePlugin` no longer registers them; `LifePlugin` does. The village file is unchanged.
  - `Walk` and `KEEP_RIGHT` live in `ashlar-people-nav`; `ashlar_people_life` re-exports both, and the crate as `nav`. `Walk::along` is public.
  - `ashlar_people_life::StepKind` has a third variant, `Held`, which only a taken resident's steps have. A `match` on it needs an arm.
  - In the template game, `people::Resident` is `ashlar_people_life_bevy::Villager`, and `said` and `title` are the functions `people::said` and `people::title`. `people::clips_for` is `ashlar_people_life_bevy::clips_for`, which `people::settings()` names. `Hamlet::now` and `Hamlet::life` are gone; the life is the `VillageLife` resource.
  - Added: `ashlar_people_bevy::PersonDrive`, which any driver writes each frame, with `Motion`, `LookAt`, `head_turn`, the `DrivePeople` sets and `DrivePlugin`, which `AshlarPeoplePlugin` adds. A `Motion::Travel` clip is timed by the metres walked.
  - Added: `ashlar_people_bevy::Claims`, which says which driver has a person.
  - Added: `ashlar-people-nav`, with the `Navigator` trait, `End`, `Walk` and `Ways`, the hand-drawn graph moved out of `ashlar-people-life`. `Life::with_navigator` plans over another navigator.
  - Added: `Life::take`, `Life::taken` and `Life::give_back`, which take a resident out of their plan and put them back into it from wherever they were left.
  - Added: `ashlar-people-life-bevy`: `LifePlugin`, which drives every `Villager` from their plan, with `LifeSettings`, `LifeClock`, `Presence`, the `Footing` trait and `FlatGround`; `OpenDoorsPlugin`; and `CarryToolsPlugin` with `Grip` and `in_hands`.
  - The template game's `people.rs` is 618 lines where it was 1113: what is left is the game's own files, storm, lamps, ground, player, capsules and shadows.
  - Measured: ten release stills, each taken twice before and after. Seven differ by a mean of 0.0001 of 255 or less. The two storm stills on the road differ by 0.019 and 0.013, where two runs of one build differed by up to 4.6 and 6.2. The storm on the green differs by 0.02, where two runs of one build did not differ.

- **Bevy 0.20** (2026-11-24, ADR 0021). Breaking changes first, each with what replaces it.
  - `ashlar-bevy` is the Bevy 0.20 adapter, and the workspace's rust-version is 1.97.1. A game on Bevy 0.19 stays on the commit before this one.
  - A camera that draws a stained pane needs `bevy::pbr::ScreenSpaceTransmission`, which Bevy 0.19 gave every `Camera3d`. `ashlar-bevy` logs once when a pane meets a camera without it.
  - The shader text constants are WESL and renamed: `environment::SKY_WGSL` is `SKY_WESL`, `film::FILM_WGSL` is `FILM_WESL`, `space::SPACE_WGSL` is `SPACE_WESL` and the particles' `DRAW_WGSL` is `DRAW_WESL`. The shaders register as `ashlar/sky.wesl`, `ashlar/space.wesl`, `ashlar/film.wesl`, `ashlar/particles/draw.wesl`, `ashlar/anti_tiling.wesl`, `ashlar/impostor.wesl` and `ashlar/strand-wind/<stage>.wesl`; `ashlar/particles/simulate.wgsl` is unchanged.
  - `ashlar_material::wgsl::Shader::module` is WESL: it opens with `import bevy_pbr::` and names its bind group `constants::MATERIAL_BIND_GROUP`. `core` and `standalone` are unchanged.
  - `environment::SHADOW_BLOCKER_PATCH` is anchored on Bevy 0.20.1's `shadow_sampling.wesl`, and `haze::FOG_SHADER_ERODE` names `package::render::mesh_view_bindings`.
  - `strands::GpuStrandRoot::words` is added; the roots are uploaded as eight `u32` each.
  - The cooked building, world, material and impostor formats are unchanged.
  - Measured on the release game against 0.19.1: all 95 tour stills within a mean of 0.99 of 255, and the frame 2 to 3 ms slower in the near views, unexplained.

- **The station: a second place, a space station, in the template and the sci-fi kit's first lit rooms** (2026-11-22, ADR 0020). Breaking changes first, each with what replaces it.
  - `ashlar::layout::GeneratedBuilding` has a public field `plan: Floorplan`, the plan the building was compiled from. A struct literal gives it.
  - In the template's game, `Options` and `SlicePlugin` have a `place: Place`, and `Fixture` has `fault` and `gain`. `FixtureKind` has `Strip`, `Panel`, `Glow`, `Guide` and `Grow`, `LampLook` has `grow`, `station_dark_ev` and `station_dark_bounce`, `AirLook` has `haze_station` and `light_station`, `RoomLight` has `structure`, and `play::stills::Stage` has `airlock`. A `match` on the kind and a struct literal of any of these must give them.
  - In the template's capture, `ghost_tour()` lists both places' ghost shots, settlement first, and the plugin drops the other place's; `GhostMotion::Door` carries the doorway's point where it was the cottage door's. A door ghost opens every leaf of its doorway that closes the same portals within 2 m, in its own building.
    `capture::Shot::spawn_in(place)` takes a place, and `FLICKER_CEILINGS` has the station's two shots at 150.
  - `scifi:bunk` is rebuilt: an open tube frame of 2.05 by 0.9 m, two drawers, a head shelf with a `top` socket and a privacy curtain through `ashlar_cloth::hang`. Every scene that places it moves: `things-scifi` cooks 625,544 bytes where it cooked 550,758, and `scifi-outpost` draws 230 level-0 batches where it drew 206.
  - `ashlar-material` ships 104 graphs where it shipped 100, and `AshlarPlugin` adds `AshlarSpacePlugin`.
  - `slice-stats` takes `--place settlement|station`, and `budgets` takes `--chunks` once for each world, refuses two files for one world, and keeps the ceilings of a world a run did not measure. `just budgets` and `just budgets-propose` pass both chunk files.
    `budgets.ron` gains `integration-station` in `chunk_spawns` and `native`, and moves `things-scifi` and `scifi-outpost`.
  - `just slice-check` also walks the station, and `just spikes` walks it three times.
  - Added:
    - `ashlar`: `Floorplan::furnishing_rooms`, a hand-written plan's `FurnishRoom`s with each door's hinge read from the built leaf.
    - `ashlar-bevy`: the module `space`, in the prelude: `AshlarSpace`, `AshlarPlanet`, `AshlarSpaceUniform`, `AshlarSpaceSkyMaterial`, `AshlarSpaceDome`, `AshlarSpacePlugin`, `space_dome_bundle`, `space_environment_cubemap` and `space_environment_light`. The sky takes no texture and has no time term.
    - `ashlar-material`: `library:station-panel`, `library:deck-grating`, `library:hazard-paint` and `library:viewport-glass`, each with a line in `examples/web/src/catalog.rs`.
    - The showcase: the kit `scifi::station` (`structure`, `doors`, `viewport`, `hull`, `cabin`, `galley`, `hydro`, `engineering`, `dock`, `bridge` and `exterior`, with `PALETTE` of 30 slots), and the families `scifi:seat` and `scifi:tool`, which makes 86.
    - The template's content step: `--place station`, `populated --place station`, and the module `station` with `sections`, `cook`, `cook_only`, `structure_keys`, `ladder_of`, `SPAWN` and `WALK`, and a module for each of the sections `dock`, `hab`, `works` and `bridge`, the `hull`, the `exterior` and the `crew`.
      It writes `station-dock`, `station-hab`, `station-works`, `station-bridge`, `station-hull` and `station-exterior` under `station/world/structures/`, with 69 loose things.
    - The template's game: `--place station`, `Place` (`place.rs`, and `ASHLAR_PLACE` at compile time for a browser), `space.rs` (`station_space`, `night_shift`, `spawn_station_view`), `Player::on_deck` and `colliders::landing` over a static deck, `StationPower`, the station's fixtures, looks, haze, steam, mist and grow motes, `landmarks::station`, `capture::station_tour` with 26 stills and `station-ghost-bulkhead`, and `play/station.rs`.
      The play layer gains the airlock cycle, the breaker, a card lock on the bridge bulkhead, searchable lockers, consoles that read five texts and eight items.
    - `tools/web-probe`: `tests/station_walk.rs` and `world-frames --scene integration-station`.
    - `justfile`: `station`, `station-tour`, `station-look`, `station-accept`, `station-flicker`, `station-ghost` and `station-repeat`.
    - The tests: `crates/ashlar/tests/floorplan_rooms.rs`, `crates/ashlar-material/tests/station.rs`, `crates/ashlar-bevy/tests/space.rs` and a draw case, `examples/showcase/tests/station.rs`, `examples/integration-content/tests/{station,station_hab,station_ends,station_works,station_exterior}.rs`, `examples/integration-game/tests/{station,lights_station,play_station}.rs`, and the station's floors in `tests/populated.rs`.
  - After the review: the hull's roof and a viewport's liner and flange carry a `Collision::Bounds`, so no jump gets a walker through a ceiling or out of a viewport; the breaker turns the grow lights and the lamps off with the strips and panels; the `station-viewport` flicker is back under 150 by a heavier wing frame and a level 0 that ends at 30 m for the exterior; a door ghost opens only its own building's leaves; and the release cook is compared at one job and at three.
  - Not done: the medbay, a module grammar, zero-g, auto-opening doors, a red alert, lettering, instancing merged clutter and a station scene in the web demo.
    The station's near chunk is 2.2 times the design's pieces, and its budget is the measured one; the lenses glow with the power off; the cooked-station light tests read whatever cook is on disk; a loaded game would strand a player outside the airlock; and the door panels have no collision proxy. The roadmap's known gaps hold them.
  - [ADR 0020](docs/adr/0020-a-station.md), the sections on a second place, a world whose ground is a hull, the station kit, the four graphs and the station's tests in the integration, worlds, kits, materials and testing guides, the props guide, the skill's reference, and the READMEs of `ashlar-bevy` and `integration-game`.
- **Populate tuning: rooms dressed on their floors, walls and sills, fuller yards, a laid drystone wall** (2026-11-21, ADR 0019, "The tuning"). Breaking changes first.
  - `ashlar_things::Anchor` has a variant `Under { item, front }`; a `match` on it must take it.
  - `dress_floors` stands a rule's things under a window when all of them are lower than the room's lowest sill less 3 cm, and sizes a corner to the rule's depth from 0.3 to 0.8 m, so floor placements move in every dressed room.
  - Every house, yard and street file changes: the rules are copied, fuller, stand no chests, and add rugs, sills, a range shelf and a dresser top; a shelf's row book is lighter and a merged rug's weave coarser.
  - The slice's ceilings moved to measured: a house to 180,000 triangles and 4,125,000 bytes, a room to 31 merged batches, a yard to 1.3 MB and 50,000 triangles.
  - The template's fixtures skip any instance whose id holds a `/`, so a thing on a range or a hearth is no longer lit as its fire.
  - Added: `dress_sills`, `SillRule` and `STOOL_TOP`; the household catalogue's range `shelf` and dresser `top` sockets; `things::rules::sill_rules`; the slice's `houses::FULLER`, `Site::fuller`, `yards::{TERRACE, under_window_rules}` and `palette::{FIELD_STONE, FIELD_STONE_TINT, WEATHERED_SILVER, WEATHERED_COLOR, WEATHERED_TINT, AWNING}`.
  - `library:drystone`'s courses wave by whole periods over its repeat and sit half a course off its seam, with two stones to a course over the metre; the wall no longer reads as a zig-zag.
- **Populate: more things, clutter, devices, fences and yards, and the rules that place them** (2026-11-21, ADR 0019). Breaking changes first, each with what replaces it.
  - `ThingId::prefix` splits at the last `#`, where it split at the first. An id with one `#` keeps its stream, and every id in the four cooked houses has one; an id nested in another now draws from its own rule's stream and not its host's.
  - `ashlar_things::Around` has a public field `hooks`. A struct literal gives it, or ends in `..Around::default()`.
  - `apply` refuses a merged thing that stands on a loose one, at `things[{id}].host`, before it adds anything.
  - `houses::indoors` is gone from the template. `apply_with` takes an `ApplyOptions` whose `exposure` closure answers `Exposure::indoors(INDOOR_SKY)` for a placement in a room and an open exposure over `ThingClass::outdoor()` for one in none. `apply` bakes under `Exposure::OPEN` and keeps its digests.
  - The household catalogue's barrels, crates, candles and rug are the families' things at the catalogue's sizes, and its crane, firebox, crock and dresser counter are new geometry, so every house file changes. The furnisher's draws, ids and footprints do not (`the_furnisher_places_what_it_placed_before`).
    `furnishings::{wooden_bed, storage_chest, refectory_table_set}` are gone and `bookshelf` is private; the cottage, the keep and the keep yard use the catalogue's pieces at their old instance ids.
  - The template's `FixtureKind` has `Street`, `LampLook` has `street` and `RoomLights` has `streets`; a `match` on the kind and a struct literal of either must give them. `Scene` has four more variants, `ThingsKitchen`, `ThingsYard`, `ThingsKeep` and `ThingsHab`, and `Scene::ALL` is 35.
  - The tour is 69 stills where it was 59, and `just slice-check` also walks the loose things.
  - The ceilings moved on purpose: a house to 175,000 level-0 triangles, 460 near pieces, 14 joints and 3.3 MB from 144,500 and 2.85 MB; a room to 48,000 triangles and 24 merged batches from 40,000 and 18; the cottage to 110,000 triangles from 40,000, the keep to 100,000 from 45,000, a yard to 1.1 MB.
    The near chunk's `file_bytes` in `budgets.ron` is 10,534,812, which `just budgets-propose` wrote and nobody has agreed to, and its materials are held at 85. The library ships 100 graphs where it shipped 92.
  - Added:
    - `ashlar`: `Spine3D::filleted(corners, radius, segments)`, a polyline with its corners rounded into arcs, refused at `spine.filleted`.
    - `ashlar-cloth`: `hang`, `hang_ladder`, `HangSpec`, `Weight` and `Hold` (`Rod`, `Line`, `Frame`, `Hook`), with the bed's retry ladder moved in.
    - `ashlar-things`: `Arrangement::{Pile, Lean, Hang, Fill}`, `Family::hook` and `Family::surfaces`, `Kit::role_params` and `Kit::params_of`, `LEANING` and `HUNG`, `ThingClass::outdoor`, and `check` that takes a placement as a host.
      `floor_plan`, `dress_floors`, `dress_walls`, `dress_contents` and `walkable` with `FloorRule`, `WallRule`, `ContentRule`, `Anchor`, `Side2`, `Over`, `Span`, `FloorPlan` and `WAY_RADIUS`; `overlaps` and `outside_rooms`.
      `Household`, `Occupation`, `When`, `Ruled` and `select`. `Lot`, `LotDoor`, `Way`, `Ground`, `YardRule`, `YardZone`, `YardAnchor`, `dress_lot`, `boundary_run` and `along`.
      `RunSpec`, `Opening`, `GateKind`, `Station`, `StationKind`, `Bay`, `Gate`, `Run`, `RunStyle`, `lay_run` and `build_run`. `Exposure`, `Twin`, `ApplyOptions` and `apply_with`.
    - `ashlar-material`: `library:wicker`, `straw`, `weathered-wood`, `rope`, `drystone`, `produce`, `screen` and `painted-canvas`, and `stdlib::{SCREEN_CELLS, CANVAS_CELLS, SCREEN_TILE, CANVAS_TILE, ROPE_TILE, WEATHERED_TILE}`. All are baked to maps, with no blend, cut-out or new binding.
    - The showcase: 66 families in `things/{vessels,kitchen,homewares,hearth,armoury,scifi_devices,scifi_storage,outdoors,tools,street}.rs`, which makes 84, and the run styles `village:wattle`, `post-and-rail`, `picket`, `drystone` and `scifi:railing` (`things::styles`).
      `things::bindings`, `things::rules::{OCCUPATIONS, surface_rules, floor_rules, wall_rules, content_rules, household_kit, merged_detail}`, `parametric::{populated_house, populate, village_household, hand_furnished}`,
      the scenes `things-kitchen`, `things-yard`, `things-keep` and `things-hab`, 35 `showcase:` definitions and three atlases over the new graphs (`library::{POPULATE_MATERIALS, POPULATE_ATLASES}`), and a line for each graph in `examples/web/src/catalog.rs`.
      The timber cottage, the keep, the keep yard and the hab pod are dressed on families: 25 hand things and 3 heaps in the cottage, 25 and 2 in the keep, a service panel, terminal and floor lights in the pod.
    - The template: `Site::household`, `houses::{household_of, is_loose, held_clear, lit_twins, VIEW_CLEAR, WALKER}`, `yards` (five lots, `LOTS`, `yard`, `yards`), `streets` (the common and `street-{cx}-{cz}`), `Structures` and `structures_of`.
      In the game: `play/devices.rs` (`Lit`, `LanternLight`, `wind_back`, `pair_leaves`, `light_lanterns`, `relight_lanterns`), `FixtureKind::Street` and `light_streets`, torches and braziers as fixtures, notices, and the items loaf, cheese, bottle, crock, kettle, bucket, water and candlestick.
      A yard's gates are hinges `gate-{lot}-{n}-a` and `-b`; a cupboard's doors, a crate's `lid` and the well's `crank` are hinges the door rule already reads.
    - The tests: `crates/ashlar/tests/filleted.rs`, `crates/ashlar-cloth/tests/hang.rs`, `crates/ashlar-things/tests/{pile,floor,clearance,household,run,lot}.rs`, `crates/ashlar-material/tests/populate.rs`,
      `examples/showcase/tests/{things_household,things_outdoor,things_keep_scifi,populated}.rs`, `examples/integration-content/tests/yards.rs`, and legs added to the existing walk, house, room and play tests.
  - After the review: six families' coplanar faces are a millimetre apart; every fence bay has a `Collision::Hull`; a gate leaf hangs from its own post's ground (`Gate::cross`); a yard thing stands 2 cm under its lowest corner; the hand-dressed places are checked against their doors and furniture;
    a wall band stops under the ceiling; `shapes::fresh` makes both copies of a drape in the twice-the-same test; and the family loops take `THINGS_TEST_THREADS`, four by default.
  - Not done: instancing repeated merged clutter, chairs, curtains and tablecloths, a way from a back door to a gate, a shared post where two fence styles meet, a lit lantern's flame in the air, and the budgets the roadmap's known gaps list. The house, room and chunk figures over the design's are measured in the ADR.
  - [ADR 0019](docs/adr/0019-populate.md), sections on populating a place, yards and streets, the eight graphs and exposure in the props, worlds, materials and integration guides, the testing, preview and architecture guides, both skills and the crate READMEs.
- **The lens's leftovers: stills that repeat, a fringe you can see, `heavy` with its colour** (2026-11-21, ADR 0018 amended). Breaking changes first, each with what replaces it.
  - `AshlarFilm::fringe` is zero inside half the half-diagonal and grows with the square of the distance past it, not with the square of the radius from the centre; the value at the corners means what it did.
  - `AshlarFilm`'s grain is value noise, hashes at a lattice `grain_size` pixels apart blended smoothly, not one hash per square cell; `grain` keeps its spread.
  - In the template: `capture::compare_dirs` reports a `capture::Repeat` (pixels changed, most summed change) where it reported a count, and `--compare` fails past `capture::REPEAT_CEILING`, 400 pixels or a summed 24, not on any changed pixel.
  - In the template: the capture moves `FrameCount` forward to the next whole `capture::FRAME_PHASE` (1024) on the frame after a shot is ready, where it set 0 on the ready frame. A count set back to 0 met the counts the world's pieces were written at, and Bevy's mesh preprocessing gave those pieces a stray previous transform; `just lens-repeat` passes.
  - In the template: `soft`'s fringe is 0.0016 and `heavy`'s 0.004, 1.2 and 3 px at the corners at 1280 by 800. `heavy`'s grade is a post saturation of 0.95, 0.96 in every section, a contrast of 0.97, a lift of 0.004, temperature 0.025 and tint −0.02; its day mist is 1.6, its grain 0.030 at 1.5 px.
  - Added, in the template: `capture::{Repeat, REPEAT_CEILING, repeat, FRAME_PHASE, next_phase}`.

- **A lens: a temporal resolve, soft shadows, depth of field and a film after the tonemapper** (2026-11-21, ADR 0018). Breaking changes first, each with what replaces it.
  - `AshlarFilm` draws after the tonemapper, FXAA, SMAA and sharpening, not before the tonemapper, so its grain and vignette act on display-referred colour; the grain fades in the highlights by `1 - smoothstep(0.55, 1.0, luma)`. The same numbers draw about as before.
  - Every cooked surface draws both faces into shadow maps. A camera's own depth prepass still culls back faces.
  - `AshlarFilmPlugin`, which `AshlarPlugin` adds, adds Bevy's `AutoExposurePlugin` when the app has an asset server and nobody added it. Bevy panics on a second one, so a game adds its own before `AshlarPlugin` or not at all.
  - `haze::FOG_SHADER_PATCH` replaces Bevy's jitter line with one that also reads a jitter under −2 as a dither that moves with the frame.
  - `ashlar-bevy` names Bevy's `bevy_anti_alias` feature.
  - In the template: every look of the full tier carries an `AshlarLens` and FXAA is the look's, on only where the lens is not temporal; `spawn_view_in` no longer inserts it.
    The flicker check counts consecutive frames with the day running, `FLICKER_WAIT` is gone, `FLICKER_CEILINGS` are 110 on `sun-patch` and 123 on `beam`, and `SHADE_BOXES` fail any change where no sun can land.
    The scripted exposure eases by `lights::ADAPT_SECONDS`, 0.35 s out into the light and 0.9 s into a room, and every unshadowed light outside the camera's room stops short of every room the camera sees but its own, eased by `lights::CUT_SECONDS` and held for `lights::CUT_HOLD` after a room leaves the view.
    The tour is 59 stills.
  - Added:
    - `ashlar-bevy`: `film::{AshlarLens, AshlarDepthOfField, AshlarLensSettle, AshlarFocus, AshlarMetering, FOCUS_SECONDS, HOLD_SECONDS, NEAREST_FOCUS, FARTHEST_FOCUS}`, `AshlarFilm::fringe` and `with_fringe`;
      `environment::{AshlarSoftShadow, AshlarSoftShadowPlugin, SUN_PENUMBRA, SUN_SEARCH_METRES, SHADOW_BLOCKER_PATCH, SUN_PCSS_IMPORT_PATCH, SUN_PCSS_CALL_PATCH, SUN_PCSS_FUNCTION_PATCH}`, added by `AtmospherePlugin`;
      `haze::TEMPORAL_DITHER` and `particles::render::RESOLVED_LABEL`. The lens types, `AshlarSoftShadow` and `SUN_PENUMBRA` are in the prelude.
    - `ashlar-bevy`: cooked pieces, strands and the sky dome write true motion vectors; on a camera with `TemporalJitter` particles draw after the resolve and the haze halves its steps under a moving dither.
    - The template: `look::LensLook` on every `Look`, `look::{storm_softness, lens_for, SOFT_METERING, HEAVY_METERING}`, `lights::SoftLamps`, `LensParts` and `--lens`, `view::{aim_focus, FOCUS_REACH}`, the play layer's focus hold and its `play-focus` still,
      `--ghost` and `--compare` (any changed pixel, and a still only one run wrote), `capture::{changed, to_next_wrap}`, `capture::{lens_tour, ghost_tour, ghost, shade_count, RESOLVE_FRAMES, FLICKER_WARM, GHOST_THRESHOLD, GHOST_CEILINGS}`, and `just slice-lens`, `lens-ghost`, `lens-repeat` and `lens-cost`. `just draw` runs `tests/temporal.rs`.
  - Fixed: the cooked prepass wrote its world position only under a shader def Bevy never sets, so a motion vector from a cooked piece was not a number.
  - Known short: `SUN_PCSS_CALL_PATCH` replaces Bevy's own directional PCSS in every app with `AtmospherePlugin`.
  - Not built: metering in any look (built in the library, cut from the looks because it corrected the wrong way), Bokeh, motion blur, lens dirt and Bevy's effect stack. The handheld tier and the web demo are unchanged.

- **Things: books, chests, beds and cups you can stand a metre from** (2026-11-20, ADR 0017). Breaking changes first, each with what replaces it.
  - `COOKED_VERSION` is 5. A version 4 `.ashlar` is refused with `BakedError::Version(4)`, in `ashlar` and as `AshlarFailed` in `ashlar-bevy`; cook it again. `ashlar-content`'s cache `FORMAT` is 13, so the step re-cooks rather than replay a version 4 file.
  - `BuildingRecipe` has a field `things: Vec<ThingRef>` and `Socket` a field `surface: Option<SocketSurface>`, both skipped when empty, so a recipe that sets neither writes as before; a struct literal must give them.
  - `IntrinsicUvField` has a variant `Grid`, and `Shape` a variant `Grid`; a `match` over either outside `ashlar` needs the arm.
  - `ThingId::check` allows `[a-z0-9_.:#/-]`.
  - In the showcase: the household's bed and chest are `village:bed` and `village:chest` at the catalogue's sizes and element ids, and the bookcase is a carcass with four `shelf-N` surfaces.
    The table runner, jug, bowls and loaf, the desk's books, the chest's and the bed's blankets and the dresser's cups are no longer elements of the catalogue's parts; the rules place them.
    Wooden furniture wears a slot `furniture`, the village palette binds every slot a thing wears, and a building that places the household must bind them too.
    `village-houses` is dressed, and `Scene::ALL` has `things-village` and `things-scifi`.
  - In the template: the four houses are dressed, so their cooked files, `budgets.ron` and the house and chunk ceilings grew (near pieces 688 to 884 a chunk, level-0 triangles to 144,500 and bytes to 2,850,000 a house, the stone house measuring 127,354 and 2.52 MB); `ROOM_TRIANGLES` is 40,000.
    The tour is 53 stills. Every household chest has a candle on its lid, so it gets a fixed lid and books on it; `houses::FOOT_CHESTS` places a hinged chest at the foot of the stone house's first bed.
  - Added:
    - `ashlar`: `Shape::Grid`, `GridBack`, `Geometry::grid`, `with_grid_uvs` and `rounded_box`; `grid` (`tessellate`, `subsampled`, `rest_uvs`, `front_normals`, `crossing_triangles`, `GridUvField`, `MAX_GRID_POINTS`, `MIN_GRID_THICKNESS`, `MAX_GRID_THICKNESS`, `MIN_GRID_EDGE`);
      `thing` (`ThingMeta`, `ThingLook`, `ThingRef`, `SocketSurface`, `CookedSocket`, `ThingFile`), `Socket::surface`, `BuildingBuilder::thing`, `Building::things`, `Part::slots`,
      `CookedBuilding::{things, sockets, thing}`, `BakedBuilding::with_thing`, `with_level_shadows`, `thing` and `level_casts`.
    - `ashlar-cloth`, a new crate: `drape` and `ClothSpec`, `Fold`, `Pin`, `Edge`, `Collider`, `Rumple`, `Draped`, `DrapeReport`; `cushion` and `CushionSpec`, `Dent`. Built at `opt-level = 3` in the dev profile.
    - `ashlar-things`, a new crate: `Family`, `Kit`, `Thing`, `ThingRequest`, `ParamSpec`, `ParamRange`, `StateSpec`, `Value`, `REST`, `UPRIGHT`, `FLAT`; `ThingClass` and `ClassLevel`; `ThingId`, `SplitMix64`, `fnv1a`;
      `Arrangement`, `SettingItem`, `Arranged` (with `look`), `Around`, `arrange`, `arrange_around` and the footprint helpers; `DressRule`, `Dressing`, `Placement` (with `look`, the unfolded draw that seeds an instanced look), `Source`, `SurfaceRequest`, `dress`, `on_surface`, `by_hand`, `Overrides`, `check`; `Disposition`, `Dressed`, `apply`.
    - `ashlar-content`: `Content::write_things` and `ThingWritten`.
    - `ashlar-material`: `library:linen-weave`, `wool-twill`, `ticking`, `leather`, `ripstop`, `paper-block`, `book-cloth`, `joinery-oak`, `moulded-polymer`, `anodised-metal` and `status-strip`, with definitions;
      `stdlib::BOOK_CLOTH_GROUNDS`, `BOOK_CLOTH_CELLS`, `STATUS_CELLS` and `STATUS_TILE`. The library ships 92 graphs.
    - `ashlar-bevy`: `AshlarThing`, `AshlarThings`, `AshlarThingSockets`, `AshlarThingSpawned`, `AshlarSystems::Spawn`, `AshlarThingReach`, `AshlarPlugin::thing_reach`, `things::overrides` and `things::scaled`, in the prelude.
      The loader loads a building's thing files as dependencies, the spawner adds one child root per `ThingRef`, the portal culler files a thing under its room, and `tag_bases` measures it from its room's floor.
      `cargo run -p ashlar-bevy --example things` cooks and loads three loose books.
    - The showcase: `things` (`Style`, `kit`, `families`, `rules`, `BINDINGS` and eighteen families: `village:book`, `chest`, `bed`, `plate`, `bowl`, `cup`, `tankard`, `jug`, `knife`, `spoon`, `fork`; `scifi:slate`, `cartridge`, `cargo-case`, `bunk`, `tray`, `mug`, `spork`),
      `parametric::{dressed_house, village_dressing}`, `household::chest`, `furnishings::bookshelf_carcass`, and nineteen `showcase:` definitions over the new graphs (`library::THINGS_MATERIALS`), among them `furniture-oak`, `bedsheet`, `blanket-madder`, `book-cloth` and `cargo-polymer`.
    - `ashlar-preview --things DIR` and `just things-gallery`: every family at four turns, a raking still, twelve seeds, its states and its levels, with `index.html` and `manifest.tsv`.
    - The template: `houses::{slice_disposition, fix_candle_chests, shelved_in_rows, foot_chests, THINGS_DIR}`, `cook` writing the thing files, `play::taking` (`TAKE`, `Taken`, `forget_taken`, `shut_lid`), `Act::Take`, the journal's text, and the stills `stone-bed`, `brick-desk` and `baker-table`.
      `thing_reach` is 0.6 under `--handheld`.
    - `tools/web-probe`: `things` and `thing_bytes` per chunk in `slice-stats` and `budgets.ron`, and the scenes `things-village` and `things-scifi` in `scene-stats` and the budgets. `just configs` checks and documents `ashlar-cloth` and `ashlar-things`.
    - The tests: `crates/ashlar/tests/{grid,things}.rs`, `crates/ashlar-cloth/tests/{drape,cushion}.rs`, `crates/ashlar-manifold/tests/grid.rs`, `crates/ashlar-things/tests/{arrange,dress,apply}.rs`, `crates/ashlar-content/tests/things.rs`,
      `crates/ashlar-material/tests/things.rs`, `crates/ashlar-bevy/tests/{things,instancing}.rs`, `examples/showcase/tests/things.rs` and `examples/integration-content/tests/things.rs`, and three more cases in `examples/integration-game/tests/play.rs`.
  - After a look at the stills: the village bed's sheet and blanket are laid on the mattress in seeded wrinkles and folds and no longer draped, with the sheet turned down in a roll; the bunk's made blanket the same.
    Bed posts are worn round and the boards sawn to an arch. Book covers are darker, with a weave or a grain in the height and roughness, no clearcoat, crisp bands and a joint groove; `BOOK_CLOTH_GROUNDS` changed.
    `library:joinery-oak`'s lines vary in pitch. The household's table is a trestle table, its wardrobe and dresser have panelled doors, and tall pieces run their grain upright.
    The template bakes loose things as indoors (`houses::INDOOR_SKY`); cooked alone they took the whole sky's light under a roof, which is why loose books were pastel and cups cream.
    `just things-gallery --things-only bed,book-turn` renders only the stills whose names hold a piece.
  - Not done: the cottage's, the keep's and the hab pod's furniture are as they were, household chests do not open, and the stone house is 16 % over the design's 2.2 MB. The roadmap's known gaps list the rest.
  - [ADR 0017](docs/adr/0017-things.md), sections on things in the props, integration, adapter, recipes, materials, testing, preview and architecture guides, and both skills.
- **Air: haze, fire, smoke and dust** (2026-11-19, ADR 0016). Changes in behaviour first.
  - `AshlarPlugin` adds `AshlarClockPlugin`, `AshlarHazePlugin` and `AshlarParticlesPlugin`. A game with no `AshlarHaze` and no `AshlarEmitter` draws as before.
  - `AshlarFilm`'s grain hashes `AshlarClock::steps() % 1024` where the render world has the clock, and `FrameCount` where it has none, so a given frame shows a different grain pattern and a held still repeats it.
  - In `examples/integration-game`: the sun's first cascade ends at 6 m where it ended at 16 m (three cascades to 150 m, a 2048 map), the fires flicker on `AshlarClock::seconds()`,
    a showcase fireplace (a part ending `-hearth`) is a hearth fixture with its fire at `FIREPLACE_FIRE`, so the timber cottage's parlour and the keep's two hearths are lit,
    `rank_lights`' hidden rule is `RoomSight::hides`, and a light carries `VolumetricLight` while it casts a shadow by night.
    `Options` has fields `flicker`, `flicker_ceiling`, `time`, `air` (true by default), `cascades` and `size`; a struct literal must give them, and `..Default::default()` does.
    `main` returns the app's `AppExit`, so a still that gives up exits non-zero.
    `--flicker` starts in `plain` unless `--look` is given (`Options::start_look`), and `--handheld` also inserts `AshlarParticleBudget::HANDHELD` and takes the haze off the camera.
  - The tour is 50 stills where it was 44.
  - The four generated houses carry a chimney stack over each hearth and range, two pieces a level a house, so their cooked files and `budgets.ron` grew.
  - Added:
    - `ashlar-bevy`: `AshlarClock` (fixed 1/60 s steps from `Time<Virtual>`, at most four a frame, `hold`, `run`, `settle`) and `AshlarClockPlugin`.
      `AshlarHaze` (`OFF`, `new`, `with_steps`, `with_reach`, `with_tint`, `to_bevy`, `to_bevy_in`), `AshlarHazeBox`, `AshlarHazeVolume` and `AshlarHazePlugin`: Bevy's volumetric fog in one box, round the camera or where `AshlarHazeBox` puts it, the ambient term off, Bevy's whole-box attenuation divided back out,
      and the ray's start dithered by a pattern that holds still, for which the plugin replaces one line of Bevy's fog shader (`haze::FOG_SHADER_PATCH`, `haze::DITHER`); the key light scatters while any camera has haze.
      `AshlarEmitter`, `AshlarEffect`, `SpawnShape`, `ParticleSprite` (`Soft`, `Puff`, `Flame`, `Streak`), `ParticleBlend` (`Add`, `Alpha`), `ParticleLight`, `AshlarEmitterSlots`, `AshlarParticleBudget` (`FULL`, `HANDHELD`), `AshlarParticleWind`, `MAX_EMITTER_CAPACITY` and `AshlarParticlesPlugin`:
      particles simulated in one compute pass with no readback, drawn lit and soft in the transparent phase on `Hdr` cameras, culled and sorted by `AshlarEffect::reach`, which leans the `bounds` sphere along the drift. `particles::sim` is the layout the GPU uses and a CPU mirror of its step.
      No vertex layout, cooked format version or cache `FORMAT` changed.
    - `integration-game`: `air` (`effects`, `emitter`, `preset`, `AirLook` with `PLAIN`, `SOFT` and `HEAVY`, `haze_for`), the haze by look, hour, storm and indoors, `AshlarParticleWind` from the storm,
      the keep's smoke at `landmarks::KEEP_CHIMNEY`, the stills `beam`, `motes`, `hearth-fire`, `candle`, `chimney` and `chimney-storm`,
      and the options `--flicker DIR`, `--flicker-ceiling N`, `--time DIR`, `--air on|off`, `--size WxH` and `--cascades`.
    - `integration-content`: `houses::{Stack, stacks, with_stacks, breast_middle}` and the stack's sizes, and `settlement::KEEP_CHIMNEY`.
    - `examples/web`: smoke from the timber cottage's two chimney pots on both tiers, and `AshlarParticleBudget::HANDHELD` on the handheld tier.
    - `just slice-air`, `just slice-flicker` and `just air-cost`. `just draw` also runs `crates/ashlar-bevy/tests/air.rs`'s GPU cases, and `just browser-check` draws the timber cottage on both tiers.
    - The tests: `crates/ashlar-bevy/tests/air.rs` (four headless, six on the GPU), unit tests in `clock`, `haze`, `particles` and `particles::sim`, `examples/integration-game/tests/air.rs`,
      the stacks and the keep's chimney in `examples/integration-content`'s tests, `the_timber_cottage_smokes_from_both_pots` in `examples/web`, and `KEEP_CHIMNEY` in `the_game_and_the_content_agree_on_their_landmarks`.
      `webgpu_limits.rs` holds Bevy's volumetric pipeline and the particle pipelines to the floor, writes compute stages, and writes Bevy's volumetric shader.
  - Fixed: the shadow flicker in a sunlit room is about halved. Over five hours of the `sun-patch` view in `plain`, one frame of the day changed 926 pixels on average, against 1,744 with the old cascades,
    and the round blobs at the glazing bars are gone. The slice's `--flicker` check counts in `plain` and holds `sun-patch` under 1,200 and `beam` under 850 (960 and 680 measured; the old cascades measure 2,079 and 1,013), and fails any pair that changes over 5,000 pixels as a step of the whole frame.
  - Not fixed: dots along the sun patch's edges and a few blobs of sun in the shade still flicker, a still with a tree in its window differs between runs, a flame is pale amber in `soft` and `heavy`, whose tonemappers take the colour out of what is bright, and the haze is in houses only: no shaft under a tree.
  - Fixed: the sun came through ceilings and walls. A room the portal culler hid cast no shadow, so a storey above or the next room stopped shading the room the camera stood in: blobs of sun in the shade, and in haze a shaft with no window behind it.
    A hidden room is now hidden from the cameras' visibility check only and seen by the lights'; its pieces are drawn into the shadow maps again.
    The haze also drops lit patches of the sun's shadow map under about three texels across (`haze::FOG_SHADER_ERODE`), which were hairs of beam through the seams between pieces.
  - Changed: the hearths' ember beds wear the new `showcase:coals` under dark lumps, where they wore the lamps' `showcase:embers` and were a white slab. `ashlar_showcase::furnishings::hearth_fireplace` has a `coals` slot for its bed, which a building that places it must bind; `household::coal_lumps` is public.
  - Fixed: a camera with bloom and `AshlarFilm` lost its bloom for a frame now and then, a pulse of the whole picture. The film pass was ordered against the tonemapper and not against bloom; it now runs after bloom. The slice's `--flicker --look soft` stepped in 3 of 6 runs before and in none of 12 after.
  - [ADR 0016](docs/adr/0016-air.md), dated notes on ADRs 0014 and 0015, sections on haze, particles and the clock in the adapter and integration guides, the air's checks in the testing guide, and the browser floor's new pipelines in the roadmap.
- **The browser is WebGPU** (2026-11-19, ADR 0015). WebGL2 is gone from the workspace, and the browser builds draw the desktop frame. Breaking changes first, each with what replaces it.
  - `ashlar_bevy::baked::Bands::Auto` and `Bands::abrupt_on` are removed, and `Bands::Crossfade` is the default. Compare with `bands == Bands::Abrupt`.
    A browser crossfades as a desktop does.
  - `AntiTilingUniform::flags.y` and `.z` are unused; the shader asks each map with `textureNumLevels`. The layout stays 43 `vec4` rows.
  - On a device without `TEXTURE_FORMAT_16BIT_NORM`, which every browser is, the plugin narrows an arriving `R16Unorm` image to `R16Float` before its first upload.
  - In `examples/integration-game`: `Profile`, `Options::profile_webgl2` and `--webgl2-profile` are gone.
    `SlicePlugin` is `{ headless }`, `spawn_view` and `spawn_view_in` and `Look::{plain, soft, heavy}` take no profile,
    and `Looks::for_profile` and `RoomLights::for_profile` are `Default` impls (soft on; 28 lights, 3 shadow units).
    The browser draws `Hdr`, SSAO, the generated environment map, three cascades, shadowed room lights, bloom and the film pass.
  - In `examples/web`: the full tier draws the native rig everywhere (depth prepass, SSAO, FXAA, the environment cubemap, the fill light, three cascades, night shadows, 128 lamps, shadow-casting interiors).
    The handheld tier fits WebGPU's guaranteed limits, and its sky is filtered on the CPU at startup, because Bevy's compute filter needs 6 storage textures.
  - Both apps name bevy's `webgpu` feature in place of `webgl2`, so the GL backend is not in the module.
  - `just webgl2` is `just webgpu`, and CI's "WebGL2 shaders" step is "WebGPU limits". `crates/ashlar-bevy/tests/web_limits.rs` is `tests/webgpu_limits.rs`.
    `just draw` has no `ASHLAR_WEB_LIMITS_ADAPTER` runs.
  - `tools/web-probe`: `probe.mjs` loses `--webgpu` and `--gpu-timer`, its default `--angle` is `vulkan`, and `--draws` counts `GPURenderPassEncoder` draws.
    `build.sh` loses `--webgpu`. `smoke.mjs` runs on WebGPU, `vulkan` by default and `swiftshader` in CI.
  - Added:
    - `ashlar_bevy::browser`: `BROWSER_LIMITS` (WebGPU's guaranteed limits with 24 sampled and 8 storage textures per stage), `HANDHELD_LIMITS` (the guaranteed limits), `FLOOR_FEATURES` (`RG11B10UFLOAT_RENDERABLE | FLOAT32_FILTERABLE`) and `HANDHELD_FEATURES` (`RG11B10UFLOAT_RENDERABLE`), which bloom and SSAO need, `browser_features()`, `held_to_browser(limits)` and `prefiltered_environment_light(images, cubemap, intensity)`, an `EnvironmentMapLight` filtered on the CPU for a device with fewer than 6 storage textures. The four constants are in the prelude.
    - `crates/ashlar-bevy/web/webgpu-check.mjs`, a Trunk initializer that refuses a browser without a secure context, WebGPU, an adapter, the floor's limits or its features, with a message on the page, before the module runs. Both pages name it and say their floors in `<meta name="ashlar-webgpu">`.
    - `tests/webgpu_limits.rs` holds every layout and pipeline to the floor on wgpu's noop device, with each tier's features and no more, checks that each camera's view has an environment map and that the filter runs only on the floor, and writes every ashlar stage as WGSL; `the_browser_floor_raises_only_what_it_names` and `the_page_check_demands_the_floor` hold the floor and the script together.
    - `just browser-check`: every ashlar stage compiled by Chrome's own compiler (`tools/web-probe/shaders.mjs`), then the slice and two demo scenes drawn in headless Chrome on the GPU.
    - `smoke.mjs --app slice` and the `:refused` scene suffix; `smoke.test.mjs` checks recorded WebGPU consoles, a validation error and a refusal, and that both pages name the check.
    - Tests in the template (`the_view_asks_for_the_desktop_frame`, `every_look_blooms_by_night`, `the_room_lights_are_the_desktop_budget`) and in the demo (`the_full_camera_draws_the_desktop_frame`, `the_handheld_camera_fits_webgpus_guaranteed_limits`, `the_rig_lights_the_same_everywhere`).
  - The slice's Trunk link runs wasm-opt at `-Oz`, as the demo's does.
  - [ADR 0015](docs/adr/0015-the-browser-is-webgpu.md), dated notes on ADRs 0009, 0013 and 0014, the browser floor as the roadmap's third invariant, and the guides rewritten for one frame.
- **A look you can step through: warm, dim, hazy and a little soft** (2026-11-19, ADR 0014). Breaking changes first, each with what replaces it.
  - `AntiTilingUniform` has two more rows, `interior_light` and `interior_windows`, so it is 43 `vec4` rows, 688 bytes; a struct literal must give them, and `..Default::default()` does.
  - An interior piece of a room whose `AshlarSpaces` its root holds measures its height gradient and rising damp from that room's floor, not from the building's lowest point.
    It acts with no resource set, so a scene with such roots draws its damp band at a different height.
  - The slice spawns no fill light, and its default look is `soft`: `TonyMcMapface`, a warm grade, bloom by day, grain, a vignette and thicker haze.
    `plain` is the old tone with the faults fixed, and `F4` steps through `plain`, `soft` and `heavy`.
  - In `examples/integration-game`, `Options` has fields `look`, `looks` and `shots`, `lights::INDOOR_DAY_EV` and `INDOOR_NIGHT_EV` are gone (a look's `LampLook::open_ev` says it),
    `RoomLights` has per-kind caps `lamps`, `fires`, `candles` and `windows` and its `shadows` is a count of units, and the desktop draws 28 room lights where it drew 16.
    `sky::write_atmosphere` is public and no longer writes the ambient. `spawn_view_in` is `spawn_view` in a given look; `spawn_view` spawns `soft`.
  - `household::SLOTS` is `[&str; 11]` with `"shade"`, so a pendant's shade wears its own slot, and `village_palette` binds `ceramic` to `showcase:earthenware`, so the household's tub and bowls are brown glaze wherever the catalogue is used.
    `showcase:lamp-glow` is `[8.0, 3.3, 0.85]`.
  - The solver gives a house a hall that is a room: it ranks a stair core by whether the street door's floor can give one, tries two hall tiers first, and refuses a cut within 1.8 m of an inside corner.
    A lot builds a different building from the same seed; halls 2.4 m across with an aspect of at most 2.2 are 125 of 144 over seeds 0 to 47 of every size, from 18.
    The slice's four houses have new plans and furnishing, and the tour's views of them moved with them, 19 to 21.
    `rectangular_lots_keep_room_areas_near_their_targets` lets `s0-hall` take 0.65 to 1.75 of its target.
  - Each of the slice's houses stands 2 cm over its pad, because the grade had put its boards and the grass in one plane.
  - The tour is 44 stills where it was 37, and `capture::Shot` has a field `look`.
  - Added:
    - `ashlar-bevy`: `AshlarInteriorLight { bounce, window_glow, mapped_room_light }`, a resource whose default changes nothing, in the prelude.
      The bounce is added where the sky is shut out, times the albedo and the occlusion, and is skipped on water, glazing, stained glass, a splat and unlit materials.
      `AshlarFilm` and `AshlarFilmPlugin` (`AshlarFilm::OFF`, a `const fn new(grain, grain_size, vignette, vignette_from)`), one fullscreen pass that `AshlarPlugin` adds.
      `AshlarAtmosphere::key_illuminance` and `environment_illuminance`.
      No binding, texture or vertex attribute was added, the cooked file stays at version 4 and `FORMAT` at 12.
      `web_limits.rs` has a `TonyMcMapface` camera with the film and an `AgX` camera, so `just webgl2` writes 1,340 stages, or 1,418 with `strands`,.
    - `integration-game`: `look` (`Look`, `Looks`, `F4`, `--look`, `--looks`, `--shots`, the indoor light written in 32nds at most four times a second),
      `fixtures` (a pendant at its bulb, a hearth, a range, a candle and a window's cone, read from the cooked ids) and `lights` that hang them,
      pendants as downward spots in `soft` and `heavy` with their near plane inside the shade, candles by night and windows by day, and a storm that drops the sun's shadow from level 0.8.
      Rooms the camera cannot see are dark from inside a house and from the street, the nearest seen rooms cast shadows on a desktop, and every unshadowed light stops short of the camera's room.
      `just slice-looks` takes the tour in each look and writes `<still>.compare.png` with the three side by side; seven stills are new, among them `sun-patch` and `hearth-night`.
    - `integration-content`: `palette::tune`, which warms and darkens the slice's plaster, paints, cloths, boards and tiles and gives the glazed panes a warm glow;
      the interior plaster is at smoothness 0.55, so it and the four washes cloned from it are the settlement's own bake.
    - The showcase: clutter on the household's pieces (a table set, books, a blanket, cups, a pot, a pan, a hat), `showcase:lamp-shade`, `showcase:earthenware`, and seven roots and 90 stem metres of ivy on the keep.
    - The tests: `examples/integration-game/tests/lights.rs`, `tools/web-probe/tests/lights.rs`, `crates/ashlar/tests/halls.rs`, and more in `slice.rs`, `draw.rs`, `web_limits.rs`, `settlement.rs`, `houses.rs` and the showcase's `household.rs` and `ivy.rs`.
  - Fixed: a dark disc on the ceiling under every pendant, plaster that read pale blue, rooms near black from outside by day, light from a lamp through partitions (not wholly; see below),
    halls that were strips, a far pane that glowed by day, a stair room's light away from its pendant, a storm that kept hard shadows, the stair core's boards fighting the grass for the depth, and the green's lamp post glowing cool white.
  - Not fixed: two rooms seen at once, both lit and neither shadowed, light each other a little, and an unshadowed pendant upstairs lights the walls of the room below through its ceiling.
    Grain and flicker repeat only if a capture waited the same number of frames. The gargoyle is unchanged.
  - [ADR 0014](docs/adr/0014-a-look-you-can-step-through.md), a section on looks and a rewritten one on light indoors in the integration guide, a section in the adapter guide, the stills in the testing guide,
    and the skill's note on where damp is measured from.
- **Windows you can see through and houses you can walk into** (2026-11-19, ADR 0013). Breaking changes first, each with what replaces it.
  - `MaterialDefinition` has a field `glazing: Option<GlazingProfile>`, skipped when `None`; a struct literal must give it, and `..Default::default()` does.
    `AntiTilingUniform` has two more rows, `glazing` and `glazing_glow`.
  - `LotSpec` has fields `openings: OpeningSizes` and `dress: Option<HouseDress>`, `RoomRequest` has `kind: Option<RoomKind>`,
    `RoomOutcome` has `kind`, `ring`, `floor`, `height` and `slots`, `DoorOutcome` has `width`, `height`, `sill`, `normal` and `leaf`,
    and `LayoutReport` has `blind_bays` and `slid_windows`, plus `StairLink::landing`. A struct literal of any must give them.
  - The solver ranks the stair core by how few pieces too small for a room it leaves, retries a failed cut moved as little as gives both sides 1.8 m, and tries cuts that leave a side over three times as long as wide last.
    A lot builds a different building from the same seed, with fewer bays bare (14.3 % of 1,749 over seeds 0 to 47, from 22.2 %) and slightly fewer slender rooms (14.9 %, from 15.2 %).
    A lot with `dress: None` is otherwise unchanged.
  - `library:window-glass` is a new graph, so the library has 81 and the WGSL stage count is 208.
    `ashlar_material::stdlib::WINDOW_GLASS_COLOUR` is its base colour, 0.3.
  - The slice's chunk ceilings moved: near pieces 396 to 688, far 152 to 227, materials 35 to 50 and file bytes 3,095,707 to 3,767,802.
  - The cooked file stays at version 4 and the content cache's `FORMAT` at 12.
  - Added:
    - `GlazingProfile` in `ashlar-surface`, re-exported from `ashlar`: `tint`, `opacity` (above 0, at most 0.6), `reflectance`, `glow` and `glow_from`, each checked at its own path.
      A glazed definition is drawn premultiplied, one-sided and with no shadow, needs no `Hdr`, and is refused together with stained glass, water, interior mapping, window lights, a splat, strands, transmission or a mask.
      The surface shader takes one runtime branch on it, with no new binding and no shader def.
    - The portal culler tests an outlined room as a prism and finds its portal side by probing, so a camera in an L room's notch is outside it and a room seen through its window stays drawn.
    - In `ashlar`'s `Floorplan`: `DoorLeaf`, `Hinge` and `LeafStyle` with `DoorSpec::with_leaf`;
      `WindowDress` (glazing bars, a stool, curtains, shutters) with `WindowSpec::dressed`;
      `RoomSpec::with_trim`; and the slots `Floorplan::{door_slot, shutter_slot, curtain_slot, metal_slot, far_glass_slot}`.
      A plan that asks for none of it builds what it built before.
      A leaf hangs on a hinge that closes its doorway's portal, and its open limit is refused at `.leaf.open` where it would meet a wall.
      With `far_glass_slot`, a window's clear pane takes `lod_size(0.0)` and an opaque far twin stands in from level 1.
    - `ashlar::furnish`: `RoomKind`, `Mount`, `FurnitureItem`, the `Catalogue` trait, `FurnishRoom`, `RoomOpening`, `Placed`, `FurnishedRoom`, `Furnished`, `LAMP_DROP`, `hub` and `lamp_point`.
      `ashlar::layout` adds `rooms_of`, `furnish_rooms` and `with_furniture`, which place a catalogue's items by seed and keep door swings, approaches, corridors between doors and windows' stools and curtains clear.
    - `ashlar::layout`: `HouseDress` and `Finishes`, `OpeningSizes`, `HouseSize`, `seeded_house` and `cottage_facade`.
      A dressed lot hangs leaves, dresses its windows, adds a doorstep, picks finishes per room, slides a window within its bay, and closes a bay that takes none with shutters.
      The trim of a dressed lot joins its storey's merge group.
    - `Content::write_world_with_props`, which cooks each structure's props into its own file; `write_world` calls it with none.
    - The showcase's `Household` catalogue, its `library` keys for the village's paints, plasters, cloths and glass, `parametric::{VILLAGE, village_spec, furnished_house}`
      and the `village-houses` scene: `just preview --scene village-houses`.
    - In the slice, `examples/integration-content/src/houses.rs` (four generated houses with ivy on two, and the hand-authored adobe cottage in `kit.rs`),
      `examples/integration-game/src/lights.rs` (`RoomLights`, a light in every room near the camera, and an exposure that eases while the camera is in a room),
      and a tour of 37 stills.
    - The tests: `crates/ashlar-surface/tests/glazing.rs`, `crates/ashlar-bevy/tests/glazing.rs`, `crates/ashlar/tests/{floorplan_dress,furnish_vocabulary,furnish,houses}.rs`,
      `crates/ashlar-manifold/tests/floorplan_dress.rs`, `examples/showcase/tests/{household,windows}.rs`, `examples/integration-content/tests/houses.rs`,
      and more in `layout.rs`, `portals.rs`, `draw.rs`, `web_limits.rs`, `generated_buildings.rs`, `slice.rs` and `slice_walk.rs`.
  - Fixed: a pane of opacity 0 drew as an opaque white slab, and is refused now; furniture stood through a window's stool and curtains;
    the generator's doorstep had a proxy that held a walker on the threshold; and a house's ceiling proxy reached outside a polygon room.
  - [ADR 0013](docs/adr/0013-glazing-and-houses-you-can-enter.md), a section each in the integration, materials and recipes guides, the household catalogue in the kits guide, and the skill's notes on the new builders.
- **A slice that feels like a game: jumping, a living camera, a crosshair and a play layer** (2026-11-19, ADR 0012).
  The change is in `examples/integration-game` and `tools/web-probe`; no library crate and no cooked file moves.
  Breaking changes first, each with what replaces it.
  - `WalkerSettings` has seven more fields (`jump_height`, `coyote_time`, `jump_buffer`, `ground_accel`, `ground_friction`, `air_accel`, `air_steps`),
    and its `gravity` default is 13 where it was 9.81. A struct literal must give the fields; `..WalkerSettings::default()` does.
  - A walker on the ground keeps its speed between steps and gains it at `ground_accel`, where the velocity was the wish. A game that relied on an instant stop must set `ground_accel` and `ground_friction` high.
  - `Walker` has fields `airborne`, `jump_wanted`, `jumped`, `air_steps_left` and `events`. `CollisionWorld::set_moving` is `set_moving_owned` with owner 0.
  - `DayCycle` has a field `day`, and `N` does not touch it.
  - `Options` has a field `play_tour`. `Options::captures` lists the slice's own stills only, and `play::stills::captures(dir)` has the play tour's.
  - The default gait is a run, and `Shift` walks. `E` acts on what the crosshair is on when the play layer is there, and on the nearest door when it is not.
    The debug line is hidden until `F3` shows it.
  - Added:
    - `walk`: a jump with coyote time, a press buffer and one airborne step-up, exact gravity, air steering that cannot turn round,
      `StepEvents { stepped, landed, jumped }` on `Walker::events`, `CollisionWorld::cast_ray` returning a `RayHit` with a `HitKind`,
      `set_moving_owned`, `set_limits` and `limits`. `colliders` adds `WalkerGate`, `MouseLook`, `Gait`, `SENSITIVITY`, `SENSITIVITY_STEP` and `fence`,
      which keeps the walker inside the manifest's chunks.
      `Caps Lock` toggles always-walk, `Space` jumps and `-` and `=` change the mouse's speed.
    - `view`: the eye glides out of a step's lift, dips on a landing, bobs at a stride (`B` turns it off) and kicks when a strike lands.
      `Kick`, `Footfall`, `ViewFeel` and `ViewState` are public; the eye stays under the capsule's crown.
    - `play`, deletable as one block in `main.rs` and a directory: `PlayPlugin`, `PlaySet`, a crosshair and a label that names the thing under it and its key,
      a table and rules that name things from the ids a cooked file carries, containers, an inventory, three readable books, a locked keep and its key,
      fatigue that jumps spend and rest restores, `Z` to rest while the day runs on, crates and a wall that break with shards that fall and settle,
      a clock with a day count, message lines and panels that free the mouse.
    - `--play-tour DIR`, eight stills of the play layer's states, and `tools/web-probe/tests/slice_jump.rs`, which holds every roof out of reach of anything a walker can stand on.
  - [ADR 0012](docs/adr/0012-a-play-layer-that-names-things-by-cooked-ids.md), the integration guide's "Playing it", the template's README and controls,
    and the testing guide's `slice_jump` and play tests.
- **Sculpted solids and ivy grown over a building** (2026-11-18, ADR 0011). Nothing breaks.
  No cooked file or cache moves: the cooked file stays version 4 and the content cache's `FORMAT` stays 12.
  `Shape` is `#[non_exhaustive]`, so a `match` over it already has a wildcard for the new variant.
- Added:
  - `ashlar::sdf`: `Sdf`, a signed distance field as recipe data, negative inside and in metres.
    The primitives are `sphere`, `ellipsoid`, `capsule`, `round_cone` and `round_box`;
    `smooth_union`, `smooth_intersect` and `minus` join them, `posed` places them, `folded` mirrors them and `displaced` roughens them with value noise.
    `eval`, `bounds`, `node_count`, `check` and `simplified` are pure Rust.
    The module also has `mesh_bounds`, `sample_count`, and the limits `MIN_SDF_EDGE`, `MAX_SDF_EDGE`, `MAX_SDF_NODES`, `MAX_SDF_DEPTH`, `MAX_SDF_SAMPLES` and `MIN_SDF_RADIUS`.
  - `Shape::Sdf { field, edge }` and `Geometry::sdf`, validated by path at `<path>.field` and `<path>.edge`:
    at most 256 nodes and 32 levels, an `edge` of 4 mm to 0.5 m, and a lattice of at most 8,000,000 samples.
    A sculpt takes the element's `UvMode`, and `UvMode::Triplanar` is the one to use.
    `Geometry::bounds` of one is the mesh box, the field's bounds grown by two edges.
  - The ladder coarsens a sculpt by recipe.
    The edge grows by the level's segment scale, so level 1 of the default ladder meshes at twice the edge and level 2 at four times.
    A displacement whose `4 * amplitude` is under the level's feature size is dropped, and so is a union member or cutter whose middle extent is.
    An element with `lod_size` keeps every member and coarsens only the edge.
  - `ashlar-manifold` meshes `Shape::Sdf` with the kernel's level set, `Manifold::from_sdf_seq`, sequentially so the same field gives the same triangles.
    The result is a closed two-manifold solid that can be cut, used as a cutter, joined into a merge group and coarsened by the ladder.
    A sculpt comes out at about `5.3 * area / edge²` triangles, measured: a 1.15 m² gargoyle is 18,740 at 0.018 m and 6,514 at 0.030 m.
  - `ashlar::OccluderBvh::closest_hit_normal`: the nearest hit and the wound normal of the face, over the traversal `closest_hit` already runs.
  - `ashlar_organic::ivy`: `grow_ivy(&IvySpec, &IvyHost)` grows seeded ivy over a meshed building and cooks a `Prop` in the building's frame,
    with woody stems, leaf cards, wind weights, `ashlar:ao_sky` ray traced against the host, three levels and no collider.
    `IvyHost::from_meshed` reads a `MeshedBuilding`, with a keep-out box round every portal and room, and `IvyHost::new` takes raw triangles.
    `IvySpec::climbing` gives the defaults, and `grow_stems` with `IvyStems`, `IvyStem`, `IvyNode` and `GrowthStats` shows where stems went and why they stopped.
    Stems stand 6 mm off every face they pass, both faces of an inner corner included, and a step into a slot too narrow for a stem is refused.
  - The showcase's `carving` module (`gargoyle_field`, `gargoyle`, `GARGOYLE_EDGE`), `keep::carved` (two gargoyles fused into the parapet through the roof's merge group),
    `keep::ivy_roots`, the `ivy` module (`keep_ivy_spec`, `keep_ivy`, `front_roots`) and the material `showcase:ivy-leaves`.
    `keep::building` is unchanged bit for bit.
  - The preview's `ivy-keep` scene: `just preview --scene ivy-keep`.
  - The tests: `crates/ashlar/tests/{sdf,occluder_hits}.rs`, `crates/ashlar-manifold/tests/sdf.rs`, `crates/ashlar-organic/tests/ivy.rs`
    and `examples/showcase/tests/{carving,ivy}.rs`.
    The last grows ivy over the stone keep, the timber cottage, the villa and the stone bridge and holds every stem and leaf clear of the host and out of every keep-out.
  - [ADR 0011](docs/adr/0011-sculpted-solids-and-surface-grown-ivy.md), a section in the recipes guide, one in the props guide, and the skill's notes on `Geometry::sdf`.
- **Parametric buildings: polygon plans, skeleton roofs, a facade grammar and a room solver** (2026-11-18,
  ADR 0010). Breaking changes first, each with what replaces it.
  - The cooked file is version 4 and version 3 is refused, so every cooked file is cooked
    again; the content cache's `FORMAT` is 12 for the same reason. `Room` has a field
    `outline`, which a struct literal must give; `Room::new` sets it empty.
  - A `Floorplan` takes simple-polygon rooms, and the old refusal of anything but an
    axis-aligned rectangle is gone. Every room, rectangles included, must be over 0.5 m²
    with sides of at least 0.2 m. A cutout must lie in a rectangular room and so must the
    room under it.
  - Rectangular plans do not build what they built. A plan's ceilings and baseboards follow
    the wall faces, the back door casing is turned half a turn, and a `Stair`'s risers stand
    3 mm clear of the tread or floor below it. The villa, the timber cottage and the stone keep
    have new cooked bytes, and so does anything else that places a `Stair`; wall bodies, aprons and room boxes are unchanged.
    The corporate tower is unchanged bit for bit.
  - `corporate::ring` is gone from the showcase; `corporate::facade()` returns the grammar
    that places the tower's bays.
- Added:
  - `ashlar::footprint`: `Footprint` (`new`, `with_holes`, `rect`, `offset`, `offset_edges`,
    `chamfered`, `simplified`, `transformed`, `principal_yaw` and the ring queries),
    `FootprintEdge`, and the ring functions `split_ring`, `rings_overlap`, `clean_ring`,
    `ring_contains`, `ring_area`, `ring_is_simple` and `line_intersection`. At most 256 vertices,
    edges of at least 5 cm and corners of at least 5 degrees, refused at `footprint.*`.
  - `ashlar::skeleton::straight_skeleton`: the straight skeleton of any footprint, holes
    and simultaneous events included, as a `StraightSkeleton` of nodes, arcs and one face per edge.
  - `ashlar::roof`: `FootprintRoof` (`hip`, `mansard`, `gable`, `overhang`, `deck`, `gable_wall`,
    `slots`, `ridge_height`, `build`) and `RoofSpec`. Hips, gable ends on triangular hip ends, a
    mansard with a curb and a courtyard roof over any footprint, with decks thick across the
    slope and no pyramid under 0.2 m of difference. The old `Roof` is unchanged and keeps its gaps.
  - `UvMode::Slope` and `ashlar::slope_uvs`: courses level on every face of a slope, the same way
    up on front, back and hip-end slopes. `ashlar-manifold` reads it in the building frame in a
    merged group.
  - `Room::outline` and `Room::with_outline`: a room may be a prism, and `Room::contains` tests it.
  - `RoomSpec::polygon` and `ashlar::floorplan::{WallRun, wall_runs}`. Exterior walls meet at
    any corner from 60 to 300 degrees, mitred unless the corner is square; partitions meet at right
    angles. A non-convex room collides as convex floor pieces.
  - `ashlar::facade`: `FacadeGrammar` (`validate`, `resolve_row`, `stack`, `place`), `Module`,
    `ModuleWidth`, `Row`, `Term`, `Tier`, `TierCount`, `EdgeRows`, `FacadeEdge`, `Slot`,
    `TierSlot`, `Placement` and `instances`. A length solver that fits modules to an edge and
    places nothing itself.
  - `ashlar::layout`: `generate` turns a `LotSpec` into a `GeneratedBuilding` with a
    `LayoutReport`, with a stair core, rooms, doors on a spanning tree, windows, dressing and a
    roof; `room_graph` reads connectivity off meshed portals; `seeded_spec`, `seeded_lot` and
    `LotFamily` draw lots of six kinds. A storey may ask for up to 32 rooms, refused above that at
    `lot.storeys[{s}]`.
  - The showcase's `parametric-street` scene: eight generated buildings and a hand-written courtyard
    block, with `showcase::parametric::street`.
  - The acceptance test, `crates/ashlar-manifold/tests/generated_buildings.rs`: no coplanar overlap
    and every room reachable from the street door through the meshed portals, over 48 seeds, and 300
    in an ignored sweep (`cargo test --release -p ashlar-manifold --test generated_buildings -- --ignored`).
  - `the_villa_plan_fights_nothing_for_depth`, the first test to mesh a `Floorplan`'s own
    output with no pair filtered out.
- Fixed:
  - Doc comments that still said the cooked file is version 3 now say 4.
- **A streamed slice, a far ring and chunk-spawn gates** (2026-11-18, ADR 0009). Breaking
  changes first, each with what replaces it.
  - A streamed chunk is spawned `Visibility::Hidden` and shown on the frame its
    terrain root has `AshlarSpawned` or `AshlarFailed`, which also puts
    `AshlarChunkReady` on it. Code that reads a chunk's visibility before then
    sees `Hidden`; wait for `AshlarChunkReady`.
  - `AshlarWorld` and `AshlarLoadedChunks` have a field `far`; a struct literal
    of either must give it. `AshlarWorld::new` sets `None`.
  - `integration-content` is a library and a binary, and its step cooks a
    streamed world under `world/` in place of `buildings/village.ashlar`. The
    step never deletes a directory it did not write, so a checkout that ran the
    old one keeps the old file; `rm -rf examples/integration-game/assets` clears it.
  - `just budgets` also runs `slice-stats`, and `tools/web-probe/budgets.ron`
    has `chunk_spawns` and `native` sections. A `budgets.ron` with no
    `chunk_spawns` entry for `integration-settlement` fails the checked-in
    test.
- Added:
  - `PropCollider::height_at(x, z)` and `normal_at(x, z)`: the ground a
    `HeightField` draws, read off the triangle its checkerboard split puts under
    the point, so exact on level 0 and not a blend of four corners.
  - `ashlar_bevy::world`: `WorldFarRing` (`new`, `distance`, `overhang`,
    `chunks_per_frame`), `AshlarWorld::far` and `with_far_ring`,
    `AshlarLoadedChunks::far`, `AshlarFarChunk`, `AshlarChunkTerrain`,
    `AshlarChunkReady` and `FAR_UNLOAD_FACTOR`. A chunk past the load distance
    and within the ring is spawned far, nearest first within the ring's own
    budget, and a chunk changing sides keeps the self it is leaving until the
    other has `AshlarChunkReady`.
  - `ashlar_bevy::baked::AshlarSpawnBeyond`: on a root, it spawns only the
    pieces whose band reaches past its distance. A far chunk's roots carry it
    at the load distance less the ring's overhang. The spawn also reads the
    cached template by reference and clones only what it spawns.
  - The integration template is the flagship slice. `integration-content` cooks
    a settlement of fifteen 64 m chunks (`cook`, `CookOptions`, `Cooked`,
    `structures`, `materials`, `shape_props`, `add_impostors`, `manifest_files`,
    `bound_materials`, and `settlement::spec`): a river valley, a hamlet, a stone
    bridge and a keep, with two tree species that end in impostors, and only the
    materials its files bind. `integration-game` streams it with one
    `AshlarWorld` and a far ring to 300 m, and walks it with a kinematic capsule
    over the colliders the plugin spawns (`walk`, `colliders`), with doors on
    `E`, a day and a storm (`sky`), portal culling, a loading screen and a HUD
    (`hud`), and headless stills (`capture`). It links no kernel, no graph
    engine and no physics engine, which `boundary.rs` holds.
  - `index.html` and `Trunk.toml` for a browser build of the template,
    `--webgl2-profile` to draw the browser's choices on a device held to WebGL2's
    limits, and `cargo check --target wasm32-unknown-unknown -p integration-game`
    in the Web workflow. The slice has been built with trunk and not yet opened
    in a browser.
  - `slice-stats` counts what each file of the settlement spawns, near and far,
    headless, and `budgets check --chunks` holds the worst chunk to
    `chunk_spawns`; `world-frames --scene integration-settlement` walks the
    route from the spawn to the keep gate, every line now carries `p95_ms` and
    `max_ms`, and `just spikes` holds the median worst hitch and 95th-percentile
    frame to `native`, locally. `budgets` takes `--chunks`, `--native` and
    `--only chunk_spawns|native`, and `propose --only` splices one section.
  - `tools/web-probe/tests/slice_walk.rs` walks the cooked settlement: the route,
    the bridge, both doors, the stair and the keep gate. The Web workflow runs it.
  - The recipes `slice`, `slice-tour`, `slice-web`, `slice-serve`, `slice-check`
    and `spikes`.
  - [ADR 0009](docs/adr/0009-a-streamed-slice-and-its-walker.md), the integration
    guide rewritten around the slice, and the template's README.

- **Joints, sway and offline fracture** (2026-11-18, ADR 0008). Breaking
  changes first, each with what replaces it.
  - The cooked file is version 3 and version 2 is refused, so every cooked file
    is cooked again; the content cache's `FORMAT` is 11 for the same reason.
    `CookedBuilding` has fields `joints` and `fractures`, and `CookedElement`,
    `CookedHull` and `CookedPiece` have a field `joint`; a struct literal needs
    `..Default::default()`, which `CookedBuilding` now derives.
  - `MeshedBuilding::colliders`, `CookedBuilding::colliders` and
    `AshlarColliders` leave out the proxy of a jointed element, so a
    walkability check over them sees every door open. The proxy is on its
    joint: `CookedBuilding::joint_colliders`, `AshlarJointColliders`.
  - `.collision` is version 2 and `CollisionFile` has a field `joints`, one
    `CollisionJoint` per placement and joint that carries a proxy; a server
    that reads `colliders` alone sees every door open.
  - The pieces of a joint and the shards of a break hang under an
    `AshlarNode` entity, one level below the building root. A system that
    walks the root's children must walk those too.
  - A `MeshTag` height code is at most 4,093, so the highest base a building
    can be tagged at is 383.625 m, down from 383.75 m; `0xffe` is the sway
    code.
  - `Part` has a field `joints` and `Element` has fields `joint` and
    `fracture`, which a struct literal must give.
  - The showcase's `keep:gate` leaves are no longer authored open: they stand
    shut at position zero and a joint's `starting_at` opens them, and
    `door_leaf` has no `open` argument. The web demo ships `keep-yard` in
    place of `stone-keep`; `tools/web-probe/budgets.ron` still budgets the
    old name until `just budgets-propose` is run.
- Added:
  - `ashlar::joint`: `Joint` with `hinge`, `slider`, `rotor`, `swing`,
    `flexing`, `starting_at`, `closing` and `pose_at`, `JointKind`,
    `SWAY_MAX_ANGLE` and `CLOSES_REACH`. A part declares joints
    (`PartBuilder::joint`) and an element names one (`Element::on_joint`).
    Position zero is the geometry as authored, which for a door is shut;
    `Joint::closes` names the portals a hinge or slider shuts there, and the
    cook refuses one with no portal of that id within 2 m of the pivot. The
    portal culler never hides the pieces of a closing joint.
  - `ashlar::fracture`: `Fracture`, `cells`, `shard_geometry`,
    `volume_and_centroid`, `Shard` and `ElementFracture`, and
    `Element::fracture`. `ashlar_manifold::fracture` meshes the shards, which
    `ashlar_manifold::bake` calls once; `BakedBuilding::fractures` holds them,
    and `CookedFracture` carries each with a convex hull, a volume and a
    centroid. A shard is the element less the half-spaces outside its Voronoi
    cell, so the faces a break exposes wear the fracture slot.
  - `ashlar_bevy::joints`: `AshlarJoint` (`open`, `close`, `toggle`,
    `set_target`, `is_shut`, `physics`), `AshlarJoints`, `AshlarShutPortals`,
    `AshlarJointChanged` and `AshlarJointPhysics`, the plain data a game
    builds an Avian or Rapier joint from with `driven = false`. No physics
    crate is a dependency, and `boundary.rs` holds that.
  - `ashlar_bevy::fracture`: the `AshlarBreak` message, `AshlarBroken`,
    `AshlarShard` and `AshlarBreakables`. A break creates no mesh and no
    material.
  - A swing sways in the surface shader's vertex stage, flagged by
    `SWAY_TAG_CODE` and scaled by the wind weight; nothing on the CPU moves
    it, and it has no collider.
  - The showcase's `keep-yard` scene, and `doors=open|shut` and `break=all`
    on the web demo. The cottage's doors are jointed with colliders.

- **A far facade material for the city's stand-ins** (2026-11-14). Breaking
  changes first, each with what replaces it.
  - `MaterialDefinition` has a field `window_lights`; a struct literal
    without `..MaterialDefinition::default()` needs it (`None` keeps the old
    meaning). `AntiTilingUniform` has rows `window_grid`, `window_cuts` and
    `window_glazing`, so a game that writes the uniform itself gives them
    their defaults.
  - The showcase's palette has no `window-dark`, `window-dim`,
    `window-warm` and `window-cold` slots; its stand-ins wear `far-frame`,
    `far-frame-blade`, `far-band-0` to `far-band-2`, `far-cage`,
    `far-cage-blade` and `far-tenement`.
  - `stdlib::FAR_FACADE_STEEL` is new and public: where the far facade keeps
    its steel swatch.
- Added:
  - `WindowLights`: a facade's lit pattern, window by window, decided in
    `ashlar-bevy`'s surface shader. A window is the UV cell a fragment
    falls in; its row and class pick one of four glazings by an integer
    hash, whose colour multiplies the surface's emissive.
    `WindowLights::glazing` and `dark_row` run the same hash on the CPU, so
    a game can light its near levels slot by slot and its far level agrees
    to the bit; a GPU draw test holds the shader to it, a dark row and
    negative cells included. `depth`, `fins` and `blade` say how deep the
    glass stands and what stands beside it, and seen at an angle the shader
    hides the strip of each window a modelled reveal, fin or blade would,
    light and reflection both, by reading the emissive map a second time
    where the line of sight meets the glass. The pattern needs no texture
    and no binding, so it is the same in the raw, BC and ASTC copies of the
    maps and in WebGL2. Without the surface extension every window glows.
  - `library:far-facade`: a tower's facade as it reads from a few hundred
    metres, four bays by four storeys a repeat, its openings, piers, fins,
    spandrels, slab edges, frames and reveals drawn as relief, and the
    office window's glass in quarter-bay cells with their blinds. Its room
    light is the same in every window, the definition's `emissive` setting
    its level. A two-texel steel swatch sits low in its first window, for a
    far level to read rooftop steel at.
- Behaviour that changes output for the same input:
  - Each city building's stand-in is a shell of flat faces wearing the far
    facade of its family of storeys, with its crown, topper and roof
    services folded in, where it was a shell, a facet a pane and eight
    materials. The stand-in is three to six pieces at level 2, five or
    fewer for 232 of the 235 buildings of the two metropolises, where it
    was eleven to seventeen with its crown and topper. Counting every
    placement under a building's prefix that level 2 draws (facade signs,
    fire-escape stacks, holo pillars), a building is three to thirteen,
    median six. The metropolis cooks to 4,903,320 bytes (5,486,343 before,
    4,774,065 before stand-ins), and `metropolis-large` to 10,614,297
    (12,930,362, and 9,607,591).
  - A far window emits the light of the pane it stands for, measured on the
    bakes per family; a frame tower's and a cage's upper tiers have a far
    facade of their own, with the blade down each bay.
  - A topper's steel reads the far facade's steel swatch, so a mast, a
    spire, a helipad or a dish stays light at the hand-over.
  - The city gives each building its own rows of the lit pattern, in the
    order it raises them, so no two light the same offices, and a building
    starts on a row that is lit, so no lobby is dark. A tower's storeys
    light their panes by that pattern (`far::LIGHTS` in the showcase), so
    the lit offices differ from before for the same seed.
  - The stand-ins no longer replace their storeys' ceilings, which no
    level past the nearest draws.
  - The eight far facade bakes add 298 KB to the web demo's BC maps, 338 KB
    to the raw copy and 311 KB to the ASTC copy.

- **An ASTC copy of the maps for phones** (2026-11-14). Breaking changes
  first, each with what replaces it.
  - `AntiTilingUniform::flags.w` is written when the bind group is made: one
    where the bound normal map is ASTC, whose y the shader then reads from
    alpha. A value a game put there is overwritten.
  - In the web demo, `Maps::block_compressed` is `Maps::copy`, which answers
    a `MapCopy`, and `catalog::scene_library` and `gallery_library` take a
    `MapCopy` where they took a `bool`.
- Added:
  - `TextureEncoding::Astc`, behind `ashlar-content`'s and
    `ashlar-material`'s `astc` feature: colour, ORM and normal maps in ASTC
    4x4 LDR with their mip chains, the normal map with x in red, green and
    blue and y in alpha, emissive raw and no height map. The encoder is ARM's
    astcenc through `ctt-astcenc` 0.6.1, C++ built with the system's
    compiler, on the content step's thread budget. Level 0 of the web demo's
    scene maps decodes at 54.7 dB (colour), 52.4 dB (normal) and 54.2 dB
    (ORM) mean PSNR against the RGBA8 bake, where BC7 and BC5 measure 54.7,
    52.0 and 53.8.
  - `BlockFormat::Astc4x4Srgb`, `Astc4x4Unorm` and `Astc4x4Normal`,
    `BlockFormat::is_astc`, `TextureEncoding::block_format` and
    `keeps_height`, `Ktx2Error::Encoder`, and `Content::encoding`.
  - `ashlar_bevy::prelude::MapCopy`, with `samplable` and `best`: the copy of
    the maps an adapter should load, BC before ASTC before raw.
    `AshlarPlugin` logs which compressed copies the adapter samples.
  - The web demo's content step writes `materials-astc/` and `gallery-astc/`
    and lists them in `formats.ron`; `--no-astc` leaves them out. The demo
    loads them where the adapter samples ASTC and not BC, and `maps=astc`
    forces them. The template's content step has an `astc` feature.
  - `tools/web-probe/budgets.ron` holds ceilings for the ASTC copy.
- Behaviour that changes output for the same input:
  - The web demo's content step takes 58 s longer cold on three threads
    (283 s against 225 s, one run each), and the deployed assets grow by
    56.2 MB, from 154.1 to 210.3 MB.
  - A forced `maps=bc` or `maps=astc` on an adapter that cannot sample the
    copy loads the raw copy with a warning, where a forced `bc` loaded maps
    that could not upload.
  - An adapter without BC logs at `info` when it samples ASTC, and warns only
    when it samples neither.

- **Far stand-ins, rebuilt rocks, three building materials, and budgets in
  CI** (2026-11-13). Breaking changes first, each with what replaces it.
  - `Element` has fields `stand_in` and `occlusion`, and `Instance` a field
    `stand_in`; a struct literal needs them (`None` keeps the old meaning).
    `CookedInstance` has fields `replaces` and `shadow`, and `AshlarPlugin`
    a field `stand_in_shadows`; a literal without `..default()` stops
    compiling.
  - `InteriorMapping` has a field `blinds`, the share of virtual rooms with
    venetian blinds. A library written without it reads 0.58, which is what
    every interior drew before; a struct literal needs it.
    `AntiTilingUniform::lobe_glass.z` carries it.
  - `RockKind` has a variant `RiverBoulder`, made by
    `RockSpec::river_boulder`; a `match` on `RockKind` without a wildcard arm
    stops compiling.
  - `generate_rock` refuses a spec with a number outside its documented
    range: a dimension under 5 cm or over 100 m, `subdivisions` outside
    `1..=5`, or a strength, frequency or roughness that is not finite or out
    of range. It used to clamp some, return an empty rock for others, and
    panic on a NaN strata strength.
  - `ashlar-content`'s cache format is 9, so every cached bake and cook is
    missed once.
- Behaviour that changes output for the same input:
  - A level hand-over between two points waits one crossfade margin: a piece
    replaced by a stand-in, or handed to a cell, runs on by its distance to
    the farthest piece taking over plus one margin, so the replaced piece
    fades only once what replaces it is whole. Cell bands move by that
    margin.
  - `Floorplan` gives every door and unglazed window in an exterior wall a
    shut leaf, `shut_<n>`, in the trim or reveal slot, drawn from level 1
    until the opening closes at its own size. Level 0 is unchanged.
  - The showcase city's towers, landmarks and tenements each place one
    stand-in at level 2 for their storeys, roofs and lobby, and their fire
    escapes stand in as one stack a run. The metropolis cooks to 2,023
    pieces at level 2 where it had 9,997, and its cooked file grows from
    4.77 to 5.49 MB.
  - Rocks other than columnar basalt are signed distance fields meshed into
    closed, consistently wound levels, each piece reaching the ground, with
    budgets from 3,200 / 640 / 64 triangles (boulder) to 12,000 / 2,400 / 420
    (crag); the crate's README gives vertices beside triangles.
    `subdivisions` sets the lattice relative to the preset. `mossy_erratic`
    is subrounded, and `WorldPropArchetype::rock` seats a rock `0.05 h` deep
    where it was `0.14 h`.
  - Leaf cards author their albedo as reflectance plus transmittance,
    because Bevy reflects `albedo * (1 - diffuse_transmission)`; they carry
    no masonry weathering and no subsurface profile, and the pine bough's
    sprays are narrower.
  - `library:woven-banner`'s sheen is a wool colour rather than a velvet one.
  - The cottage's oak frame, porch, barge boards and casement frames are
    swept along their members and mapped intrinsically on
    `showcase:beam-oak`; the villa's dressings, the keep's and the bridge's
    are `library:dressed-stone`, and the villa's roof is `library:pantiles`.
    `showcase:cottage-glass` and `showcase:keep-glass` draw no blinds.
  - The river hamlet's river boulders are rolled river boulders,
    2.4 by 2.5 by 2.0 m, that break the water.
  - The web demo casts the city's shadows from its stand-ins on layer 7, and
    groups streamed pieces by band end in 32 m steps.

- **Levels of detail that keep walls closed, collated parts, and a
  performance pass over the shader, the city, the content step and streamed
  worlds** (2026-11-13). Breaking changes first, each with what replaces it.
  - `WorldStreamingBudget` has a field `held_loads_per_frame`; a struct
    literal without `..default()` stops compiling.
  - `Part` has a field `collated` and `CookedElement` a field `members`;
    struct literals need them. `PieceOrigin::Element` carries
    `members: &[String]`, empty for a piece drawn under its own element id;
    a pattern with `..` is unchanged.
  - `ashlar_material::ir::Target` has a variant `DeviceBake { live }` and
    `bake::Plan` a field `params`; an exhaustive match or a struct literal
    needs them.
  - `AntiTilingUniform::flags.y` and `.z` are written when the bind group is
    made, with the last mip level of the bound base colour and height maps;
    a value a game put there is overwritten. The shader no longer calls
    `textureNumLevels`, which WebGL2's GLSL cannot express.
  - `ashlar-content`'s cache format is 8, so every cached bake and cook is
    missed once.
- Behaviour that changes output for the same input:
  - `Floorplan`'s exterior wall pieces (shell, piers, lintels, sill walls,
    collars, the end pier) and its slab aprons are `far`, so its exterior
    walls stay closed at every level. Partitions are not far. In a far or
    sized element an opening closes at the level that drops its fill: a
    Floorplan window's frame and pane are judged at the opening's size, so
    pane, frame and hole go together. A door, and a window with no pane,
    close by their own size, and from level 1 a door can stand open onto a
    dropped interior.
  - A sweep is bounded by the box of its section rings, not by its path grown
    by 2.5 times the profile, so a thin swept trim drops where its section
    says: a 10 cm moulding at level 1.
  - Occlusion is baked per level. A mesh a nearer level already cooked keeps
    that level's record; a mesh new at a level is baked against what that
    level draws, so a far level carries no shadow of what it dropped.
  - `BakedBuilding::with_props` gives each level the prop level drawn where
    that building level starts. `MeshedBuilding::from_props` and `with_props`
    are `from_props_at` and `with_props_at` at 0 m, as before.
  - A scaled prop's part (`prop:<id>-<n>`) and its instance
    (`prop-inst-<n>`) are numbered by the recipe's instance count when the
    instance is pushed, so a placement that draws nothing no longer makes a
    later call reuse an id.
  - The terrain marches parallax on its heaviest splat layer only, its depth
    faded by `smoothstep(0, 0.25, heaviest - next)`; every weighted layer is
    still read. Under `WEBGL2`, water reads no prepass depth.
  - A GPU bake (`gpu::bake_with_report`, `bake_images_gpu`) plans with
    `bake::device_plan`: float and colour parameters are read from the
    kernels' uniform block, so a moved parameter compiles no kernel. The CPU
    bake, and what the content step writes, are unchanged.
  - `Content` cooks `jobs` buildings at a time (two by default) and bakes
    `jobs` CPU material sets at a time, sharing the `threads` budget, which
    also caps `jobs`. The files are the same bytes whatever the count.
  - Splat layers are assembled after `AshlarPlugin` spawns buildings. A layer
    whose image is in the main world without its pixels is loaded once more,
    and one still waiting after five seconds logs a warning.
  - An adapter without BC support logs a warning that block-compressed maps
    will not load on it, where it logged an error.
  - An `AshlarWorld` holds every prop file for its life, and a structure file
    while a chunk placing it is near (`WorldAssetRetention::Props`), so a
    chunk that streams in again uploads nothing. Measured on the river
    kingdom's fly-through, the worst frame of a first arrival went from
    34-42 ms to 26 ms and of re-streaming to 27-30 ms (9 ms with
    `Everything`), RTX 4090.
  - The web demo loads its block-compressed maps where the adapter samples BC
    and falls back to the raw copy when they fail to load, draws with
    `SurfaceQuality::HANDHELD` at the handheld quality, and frames a scene on
    the cooked file's bounds. Its content step writes no `.collision` files.
  - The showcase's city, corporate and sci-fi kits are collated; the sci-fi
    lights, neon and warning strips are `standalone`. The metropolis cooks to
    31,816 pieces at level 0 where it had 70,593.
- **Shading lobes, the GPU bake, masonry scale, and the showcase's buildings
  and trees** (2026-11-13). Breaking changes first, each with what replaces it.
  - The surface shader's own clearcoat, anisotropic highlight and
    alpha-blended stained glass are removed. `ClearcoatProfile` and
    `AnisotropyProfile` are written onto the base as
    `StandardMaterial::clearcoat` and `anisotropy_strength`, which Bevy lights
    with every light, its shadow and the environment map.
    `StainedGlassProfile` is `specular_transmission` with the pane's haze as
    `diffuse_transmission`: the pane is opaque to Bevy, drawn in its
    transmissive pass, and shows what is behind it refracted and tinted.
    Give the camera `Hdr`; without it Bevy 0.19 draws a pane black where the
    frame behind it is black, and the plugin logs a warning once.
  - `StainedGlassProfile::glow` is the pane's haze, `glow / (1 + glow)` of
    the transmitted light, where it was a radiance multiplier.
  - `SubsurfaceProfile` keeps its name and is now a *wrap scatter*: part of
    each directional light's diffuse is moved past the terminator and none is
    added. The forward phase lobe and the back-lit term are removed, `power`
    is not read, a `color` channel above one is scaled down, and a definition
    with `diffuse_transmission` takes no wrap.
  - `SheenProfile` is one Charlie lobe for directional, point and spot lights
    and the environment, with the surface under it dimmed by the sheen's
    albedo. The extra grazing sky term is removed; `color` is clamped to one
    and `roughness` drawn at no less than 0.2.
  - `AntiTilingUniform::lobe_coat_aniso` is removed; `lobe_glass` is
    `[is a pane, optical thickness, 0, 0]` and `surface_polish.x` is unused.
  - A kernel from `wgsl::emit_compute*` declares a 48-byte `AshlarInputs`
    block (`wgsl::COMPUTE_INPUTS_SIZE`, was 32) whose last word a dispatch
    writes as zero.
- Behaviour that changes output for the same input:
  - CPU bakes of graphs that hash cells with a sine (`library:brick` and its
    moss variants, `wood-floor`, `painted-boards`, `damaged-plaster`,
    `clay-roof-tiles`; slightly `ashlar-blocks`, `stone-cladding` and
    `substances:timber`) draw some cells differently: the interpreter's
    `Op::Sin` and `Op::Cos` are `ashlar_material::trig`, which the GPU bake
    computes bit for bit, instead of the platform's libm. The courses and
    boards are the same; some bricks and boards take another tone.
  - GPU bakes match CPU bakes cell for cell (`wgsl::Arithmetic::Pinned`, the
    default), at about twice the driver's compile time.
    `GpuBaker::with_arithmetic(Arithmetic::Plain)` gives the old kernels and
    their per-cell differences back. Fragment stages are unchanged.
  - `library:ashlar-blocks` repeats at 2 m (was 2.4 m), with jittered courses
    and head joints: 0.175 to 0.325 m courses of 0.35 to 0.65 m blocks, every
    head joint lapped by at least 0.1 m, a 6 mm joint with an 8 mm chamfer,
    and a lime grout about 0.7 of the stone rather than near black.
  - `library:brick`, its moss variants and `library:damaged-plaster` are
    declared at 1.4 m (`stdlib::BRICK_TILE_METRES`), so a course is 87.5 mm;
    the bake is unchanged. `library:roof-scales` lays 0.2 m slates on a 1.6 m
    repeat (was 0.9 m) with 25 mm of relief (was 14 mm). In the showcase the
    gothic ashlar is laid at 2.4 times the library's, the varnished oak and
    roof scales at the library's own repeats, and the stained glass takes
    `AntiTiling::macro_only()`.
  - The occlusion bake samples a vertex whose hemisphere is mostly buried
    within 6 cm, under a sill or behind a quoin or stud, again part way into
    each of its faces and keeps the least buried answer, so open wall next to
    dressing is no longer shaded as if indoors.
  - A leaf loses the glow the shader added on top of Bevy's diffuse
    transmission. A piece whose material transmits diffusely gets a
    `TransmittedShadowReceiver`, so the light through it is shadowed.
  - The back face of a double-sided surface with no normal map is lit from
    its own side.
  - `ashlar-organic` trees grow a skeleton of limbs, branches and twigs, with
    leaf-sized sprig cards and large mass cards that keep a crown's body at a
    distance; rocks are polyhedral blocks cut by joints and beds, each block's
    bed planes 2 mm from the last so overlapping blocks do not z-fight.
    `RockSpec::subdivisions` sets how finely a face is cut. Triangle counts
    per level are in the crate's README.
  - The showcase's `stone-keep`, `timber-cottage`, `villa` and `stone-bridge`
    are rebuilt at real dimensions, with closed solids, walkable gates and
    doors and coarser levels of detail held by tests. The river hamlet's
    bridge meets its lanes at both ends, and its lanes leave the diorama.
  - The preview's gallery renders by day in a studio of its own (`studio.rs`):
    a sun, a sky cubemap that fills the shadows and is the backdrop, a 0.15
    grey ground, EV100 10.6 and Khronos PBR Neutral on an HDR camera. The
    interactive viewer keeps its rig, and its camera is HDR.
- **Review of the curved-solid, material and world work** (2026-11-13).
  Breaking changes first, each with what replaces it.
  - `IntrinsicUvField::Spine` is a tuple variant over the opaque
    `ashlar::loft::SpineUvField`, which meshes itself with
    `SpineUvField::tessellate(sharp_angle)`.
  - `IntrinsicUvField::from_sweep(profile, path, closed, scale_end,
    twist_degrees)` takes the taper and twist and answers `Result<Self,
    String>`; `IntrinsicUvField::from_loft` answers `Result<Self, String>`.
    Both were `Option`.
  - `ashlar_bevy::baked::AshlarColliders::parts` and `::root` are
    `Arc<[AshlarCollider]>` and `Arc<[PropCollider]>`, shared by every root
    spawned from one asset. Indexing, iterating and `len` are unchanged.
  - `PortalCullingPlugin` hides room pieces through `InheritedVisibility`,
    between `VisibilitySystems::VisibilityPropagate` and
    `VisibilitySystems::CheckVisibility`, and never writes `Visibility`.
    A game that read a piece's `Visibility` to see what the culler hid reads
    `InheritedVisibility` or `ViewVisibility`. `visible_rooms_for_view` keeps
    its signature and uses portal normals, rectangle containment and
    thick-wall matching, so its answers differ for long rooms, thick walls and
    a smaller second door.
  - A terrain piece wears `MeshMaterial3d<TerrainSplatMaterial>` and a
    `TerrainSplatSource` in place of `MeshMaterial3d<AntiTilingMaterial>`, from
    the frame it spawns. Code that finds pieces by the surface material no
    longer sees terrain.
  - `AntiTilingUniform` has a field `flags`; a struct literal without
    `..default()` stops compiling.
  - Stream distances (`WorldManifest::stream_load_distance`,
    `stream_unload_distance`, the `WorldSpec` fields and the `AshlarWorld`
    overrides) are measured to the nearest point of a chunk's square, not its
    centre, so the same numbers load more chunks.
  - `generate_terrain` refuses a `grid_resolution` that is not `4k + 1` per
    axis, at `grid_resolution`.
  - Validation refuses what used to mesh into a wrong solid:
    `ArchStyle::Pointed` with `rise` under half the width; sweep turns over
    about 133 degrees; sweeps and lofts that fold or tangle (at
    `<path>.path` and `<path>.stations[i]`); a closed sweep with
    `scale_end` other than 1 or a twist that is not whole turns; a loft whose
    merged ring passes 1024 vertices; a `CapBevel` on an outline corner that
    turns more than about 133 degrees (at `<path>.bevel`); `chain_along` with
    `link_width <= 4 * wire_radius`; `RoofStyle::Mansard` `curb_inset` and
    `curb_height_ratio` out of range, which were clamped.
  - `Floorplan` refuses rooms that are not axis-aligned rectangles,
    overlapping rooms, a slab that cuts into the storey below, exterior walls
    thinner than half a partition, openings that are too narrow or leave a
    lintel under 5 cm, and cutouts that are not inside one room or that cross
    a wall below. Paths are `storeys[s].rooms[r]`, `storeys[s].elevation`,
    `floorplan.thicknesses`, `storeys[s].doors[d]`, `.windows[w]` and
    `storeys[s].cutouts[c]`.
  - `Stair`, `Railing` and `Roof` errors are at `parts[<id>].<field>`, not
    `stair`, `railing` and `roof`. Every dimension must be finite, and more
    than 1000 risers is refused.
  - The Manifold mesher reports a sweep, loft or cap-bevel cutter the kernel
    will not import as an error, where it built a union of prism hulls
    instead. A top-level `Shape::Sweep` or `Shape::Loft` is imported and
    checked as a closed solid too.
  - `Shape::Deform` takes `max_edge: 0.0` as no refinement, and the mesher
    refuses a refinement whose lower-bound triangle count is over its budget,
    at `<path>.max_edge`.
- Behaviour that changes output for the same input:
  - Sweep and loft UVs are one parameterisation whether meshed alone, cut or
    merged. Cap UVs are station arc length plus metres across the section in
    U, and the normalised section height in V. Revolve U is each vertex's own
    angle times radius.
  - `UvMode::TrimBand` maps per triangle, so a triangle across the seam keeps
    its strip; `TriangleMesh::project_uvs` with it unwelds the mesh.
  - Lofts between stations of different vertex counts keep every station's
    corners instead of resampling every ring uniformly.
  - Sweep and loft triangles are not merged by `retriangulate_coplanar`
    during extraction: slightly more triangles, and no sliver cleanup on them.
  - Stair treads carry `Collision::Hull`, the ramp none, and the landing deck
    `Collision::Bounds`; a `StairShape::USwitchback` with an odd riser count
    puts the extra one in the first flight. Gable and shed walls reach the deck underside; a
    mansard's upper ridge runs along the longer side; cornices follow the
    partition faces and stay in rooms a ceiling well does not reach.
  - `cull_coplanar_abutments` culls only faces covered by the union of the
    faces against them, and keeps colours and attributes.
  - `CellUv` is not wrapped into 0 to 1; it runs to `1 + variation`.
    `CellUv` and `CellTilt` draw per-cell numbers from the cell ID and seed
    only, the same at every resolution and on the CPU and the GPU.
    `WoodGrain` picks the knot that bends a ring by distance in that knot's
    own radius, and `Splatter`'s row stagger wraps correctly.
  - `TrimBandRegion::uv_bounds_inset` insets 2.5 texels and no longer claims
    to be mip-safe; `uv_bounds_inset_to_level` insets for a given mip level.
  - A double-sided, masked or interior-mapped surface that is not a leaf keeps
    its roughness and reflectance; only `diffuse_transmission` marks a leaf
    (`SURFACE_FLAG_THIN_LEAF`). The sheen's environment term is the scene's
    ambient light and environment map, not a constant. Parallax cavity and the
    terrain seam darken indirect light only, and baked AO combines with Bevy's
    by `min`. Quarter-turned stochastic reads turn their normals the right way.
    The sky dome scales with the camera's exposure, identical at Bevy's
    default.
  - Terrain levels 1 and 2 keep a full-resolution border, so neighbouring
    chunks at different levels share every border vertex; coarse levels carry
    more triangles. Capped scatter rules thin evenly over the chunk. A river
    over ground lower than its water meets the ground without a cliff.
    Tree and deadwood bark wraps a whole number of times per limb.
  - Chunks stream in at most `WorldStreamingBudget::chunks_per_frame` (default
    1) a frame, nearest first.

### Removed

- **`AshlarMetering`** (2026-11-22): `ashlar_bevy::film::AshlarMetering`, the field `AshlarLens::metering` and `AshlarLens::with_metering`, and the film plugin's `AutoExposurePlugin` and metering mask.
  No look metered, and the metering corrected a window and a doorway the wrong way.
  A game that wants Bevy's `AutoExposure` adds `AutoExposurePlugin` and the component itself, and `AshlarLensSettle` settles the focus alone.
  The template's `look::{SOFT_METERING, HEAVY_METERING}`, `LensLook::{metering_reference, lens_at}`, `LensParts::metering` and the `metering` part of `--lens` went with it.
- **The web probe's hand-run profiling kit** (2026-11-22): `baseline.sh`, `native.sh`, `world.sh`, `world-table.py`, `trace-split.py`, `summarise.mjs`, the `scene-frames` and `bake-cost` binaries, and the crate's `trace` feature.
  No recipe, test or CI step ran them; `scene-stats`, `world-frames` and `probe.mjs` stay.
- **Three hand-run writers in the showcase's tests** (2026-11-22): `triangle_table`, `dump_villa_levels` and `write_levels_for_review`, which wrote a table and recipe files that nothing read.
- **Legacy v1 runtime CSG `Damage` / `GroupSolids`** (`ashlar::Damage`,
  `ashlar_manifold::solids`), with `FaceOrigin::Damage`,
  `mesh_building_with_damage`, the `damage_server` example and the preview's
  blast tool. Damage would come back as offline fracture; see `ROADMAP.md`.
- **The `.ashprop` runtime** (`ashlar_bevy::prop`): `PropAsset`, `AshlarProp`,
  `AshlarPropPiece`, `AshlarPropImpostor`, `AshlarPropSpawned` and
  `prop_level_range`. `Content::write_prop` writes a cooked `.ashlar`
  (`Prop::write_cooked`), and `AshlarBuilding` spawns it like a building.
- `ashlar::sweep::sweep_prism_hulls` and `ashlar::loft::loft_prism_hulls`, the
  stand-in solids the mesher no longer builds.

### Added

- **Far stand-ins, rebuilt rocks, three building materials, and budgets in
  CI** (2026-11-13).
  - *Stand-ins (`ashlar`)*: `StandIn { from, replaces, shadow }`,
    `StandIn::from_size`, `replacing` and `casting_shadow`;
    `Element::stand_in` and `Instance::stand_in` draw an element or a
    placement only where a level's feature size is past `from`, in place of
    what it replaces. Validation refuses one that could leave a level empty,
    or that carries a collider or a portal.
  - *Facets and occlusion factors (`ashlar`)*: `Geometry::facets` and
    `Shape::Facets`, one-sided flat quads for a far shell's panes, root-only
    and never a collider; `Element::occlusion` with `Occlusion`, factors on
    what the cooked writer bakes. A merged building takes either only on a
    `standalone` element.
  - *Sweeps (`ashlar`)*: `Geometry::sweep_section(section, run)` sweeps a
    closed outline given in part space from where it lies.
  - *Cooked file*: `CookedInstance::replaces` and `CookedInstance::shadow`.
  - *Runtime (`ashlar-bevy`)*: `AshlarPlugin::stand_in_shadows`,
    `AshlarShadows` and `AshlarShadowCaster`: a stand-in that casts for what
    it replaces is drawn once more, on a layer only the sun renders, and its
    placements cast nothing.
  - *Materials*: `library:dressed-stone`, tooled freestone with no joints,
    with a `perpends` parameter for long runs of stones;
    `library:beam-oak`, hewn frame oak with its grain along `U` over a 4 m by
    0.5 m repeat; `library:pantiles`, Mediterranean S-profile pantiles;
    `InteriorMapping::blinds`.
  - *Rocks (`ashlar-organic`)*: `RockSpec::river_boulder` and
    `RockKind::RiverBoulder`. The crate is optimised in dev and test builds,
    since every crate whose tests build rocks pays for it.
  - *Budgets and CI*: `tools/web-probe`'s `budgets` binary holds what the web
    content step and six world scenes write to `tools/web-probe/budgets.ron`:
    pieces, batches, materials, meshes and triangles per level, cooked and map
    bytes, the asset root and the step's time. `just budgets` checks it
    (`--time-advisory` prints the time without failing on it, `--wasm DIR`
    adds the module), and `just budgets-propose` rewrites it from a fresh run
    (`--rebase` rewrites every ceiling). The WebGL2 shader tests in `crates/ashlar-bevy/tests/web_limits.rs`
    open wgpu's noop device, so `just webgl2` and CI run them with no GPU;
    `ASHLAR_WEB_LIMITS_ADAPTER=1` opens a real adapter. `.github/workflows/web.yml`
    builds the demo, checks the budgets and runs `tools/web-probe/smoke.mjs`,
    a headless Chrome smoke test (`just web-smoke`). `docs/guide/testing.md`
    describes all of it.
  - *Integration template*: the content step writes a block-compressed copy
    with `--features bc` and the game falls back to the raw one; `--handheld`
    draws with `SurfaceQuality::HANDHELD`; the cottage and the lamp are
    collated.
  - *Measurement*: `world-frames` measures with stand-in shadows on, as the
    demo draws them.

- **Levels of detail, collated parts, and what the performance pass
  measured with** (2026-11-13).
  - *Levels of detail (`ashlar`)*: `Element::lod_size(metres)` judges an
    element as that size, so `lod_size(1.0)` keeps it whole through level 1 of
    the default ladder and drops it at level 2; it must be finite, at least
    zero, and not set together with `far`. `Prop::level_at(distance)`;
    `MeshedBuilding::from_props_at`, `with_props_at` and
    `with_props_seen_from(placed, eye)`, which gives each prop the level its
    own distance from the eye calls for.
  - *Collated parts (`ashlar`)*: `Part::collated` and
    `PartBuilder::collated()` cook each placement of a part as one piece per
    material slot, cut, side and zone (`collated:<slot>[:cut][:interior][:<n>][:room=<id>]`),
    with each member's occlusion baked as it would be alone.
    A `standalone` element stays its own piece. A collated part refuses
    element ids starting `collated:` and slots holding `:`.
    `CookedElement::members` names what a collated piece draws, and
    `AshlarPlugin` hands a collated piece over to the cells that hold its
    members.
  - *Surface quality (`ashlar-bevy`)*: `SurfaceQuality { stochastic,
    parallax }`, a resource with `FULL` and `HANDHELD`, compiles the lattice
    and parallax out of every surface and terrain pipeline in the app; it is
    in the prelude.
  - *GPU bake*: `bake::device_plan`, `Target::DeviceBake` and `Plan::params`
    in `ashlar-material`. `GpuBaker` keeps the pipelines it compiles, keyed
    by kernel text, shared by its clones, at most `gpu::KEPT_KERNELS` (256)
    and dropping the one used longest ago; `GpuBaker::compiles`,
    `kept_pipelines` and `forget_pipelines`. A repeated bake of brick at 512
    went from 4.5 s to 0.1 s, and a bake with one parameter moved compiles
    nothing (cobblestone 8.6-14.7 s to 1.1-1.3 s), RTX 4090.
  - *Content step (`ashlar-content`)*: `Content::jobs`,
    `Content::write_buildings`, `Content::write_building_with_props`,
    `Content::collision_files`, `Content::write_materials_as` with
    `MaterialOutput` (one bake written as several copies, each with its own
    `TextureEncoding` and library), `ContentError::SharedOutput`, and the
    `TextureEncoding` re-export. Within one call, a map whose bytes equal an
    earlier map in the same slot is written once and both libraries name
    that file.
  - *Worlds (`ashlar-bevy`)*: `WorldAssetRetention` (`Nothing`, `Props`,
    `Everything`), `AshlarWorld::retention` and `with_retention`,
    `AshlarWorldAssets`, `RETAIN_FACTOR` and `RELEASE_FACTOR`, and
    `WorldStreamingBudget::held_loads_per_frame` (four).
  - *Web demo*: the `maps=auto|raw|bc` query key (`--maps` natively); the
    content step writes `materials-bc/` and `gallery-bc/` beside the raw
    copies and `formats.ron` naming them, takes `--threads`, `--cache`,
    `--no-cache` and `--raw-only`, and caches under one directory per build
    of the step. `just web-content` runs it alone.
  - *Tests and tools*: `every_ashlar_pipeline_compiles_to_webgl2_glsl` in
    `crates/ashlar-bevy/tests/web_limits.rs` writes every pipeline the plugin
    builds as WebGL2's GLSL ES 3.00 through naga, and `just draw` runs it.
    `tools/web-probe` gains `world-frames`, which cooks and times the world
    scenes, the villa and `metropolis-large` natively, `--maps` on
    `scene-frames`, and a `bake-cost` that plans as a GPU bake does. The
    preview's `Scene::seen_from` builds a scene's props at the level each of
    its eyes calls for.
- **A sine both bakes share, pinned GPU kernels, masonry jitter and the
  shading constants** (2026-11-13).
  `ashlar_material::trig` (`sin`, `cos`, `wgsl_f32`); `wgsl::Arithmetic`,
  `wgsl::emit_compute_with`, `wgsl::COMPUTE_INPUTS_SIZE` and
  `ComputeShader::arithmetic`; `GpuBaker::with_arithmetic` and
  `GpuBaker::arithmetic`; `stdlib::BRICK_TILE_METRES`; `course_jitter` and
  `head_jitter` on `layouts:slab-lattice`; and in `ashlar_bevy::anti_tiling`,
  `SHEEN_ALBEDO_FIT`, `SHEEN_MIN_ROUGHNESS`, `LEAF_REACH_METRES` and
  `STAINED_GLASS_METRES`. The preview's gallery gains its daylight studio.
- **Curved solids, deformers, hero materials, natural props, terrain and
  worlds** (2026-11-12; reviewed 2026-11-13). `ROADMAP.md` says which of these
  are tested and which are drafts.
  - *Geometry (`ashlar`, `ashlar-manifold`)*: `Profile2D` cross-sections
    (rectangles, rounded rectangles, circles, ellipses, regular polygons,
    stars, fluted circles, arches, and corner and path contours) with
    `offset_by` and `hollow`; `Spine3D` (`Polyline`, `Arc3Pt`, `Catenary`,
    `QuadBezier`, `CubicBezier`, `Helix`); sweeps along them
    (`Geometry::sweep`, `sweep_closed`, `sweep_tapered`, `sweep_curve`,
    `sweep_curve_closed`) framed by discrete parallel transport; lofts over
    `LoftStation`s (`Geometry::loft`, `loft_closed`); `Shape::Intersection`
    (`Geometry::intersect`) on Manifold's floating-point boolean;
    `Shape::Deform` with `Deformer::Taper`, `Twist`, `Bend` and
    `SculptWobble` (`tapered`, `twisted`, `bent`, `sculpt_wobble`), refined by
    the kernel's uniform edge split; `CapBevel` on cylinders and extrusions;
    `Geometry::chain_along`; `UvTransform`; the `UvMode::Intrinsic` and
    `UvMode::TrimBand` modes and `map_trim_band`; `Floorplan`, `Stair`,
    `Railing` and `Roof` builders; `MeshedBuilding::pick_ray` and
    `resolve_face`; and `CachedMesher`, keyed by `Geometry::content_hash`.
    `ashlar::sweep::cap_bevel_cutter` and `CapBevelCutter` build a cap
    bevel's cutter, as a surface or as exact convex pieces on corners tighter
    than the inset.
  - *Material graph nodes and library (`ashlar-material`)*: `Splatter`,
    `CellUv`, `CellTilt`, `CellEdge`, `WoodGrain`, `AnisotropicStreak` and
    `HammeredMetal`; the `trim_sheet` and `foliage` atlas builders; thirteen
    `library:*` surfaces (`basalt`, `red-sandstone`, `bedrock`, `snow`,
    `tree-bark`, `birch-bark`, `varnished-oak`, `brushed-steel`,
    `forged-iron`, `glazed-ceramic`, `stained-glass`, `woven-banner`,
    `roof-scales`); `ktx2::write_block_with_threads`,
    `ktx2::write_block_array_with_threads` and `ExportedSet::threads`, so a
    caller bounds the encoder's threads.
  - *Surface shading and atmosphere (`ashlar-surface`, `ashlar-bevy`)*: the
    32-byte cooked vertex (`ATTRIBUTE_ASHLAR_FRAME`,
    `ATTRIBUTE_ASHLAR_SURFACE`; terrain adds `ATTRIBUTE_ASHLAR_SPLAT`);
    `ClearcoatProfile` and `AnisotropyProfile`, which are Bevy's clearcoat
    and anisotropy; `StainedGlassProfile`, which is Bevy's specular
    transmission with its haze as diffuse transmission; `SheenProfile`, a
    Charlie lobe drawn after Bevy's lighting for directional, point and spot
    lights and the environment; `SubsurfaceProfile`, a wrap scatter for
    directional lights, not light transport, and not drawn on leaves;
    `SmartProfile`, `InteriorMapping` and
    `WaterProfile`, an alpha-blended tint; `TerrainSplat`, four height-blended
    layers with triplanar projection on the rock layer, drawn as
    `TerrainSplatMaterial`; baked dual ambient occlusion; rain, wetness and
    puddles (`AshlarWetness`) and wind (`AshlarWind`); and a sky dome
    (`AtmospherePlugin`, `AshlarAtmosphere`) that is a palette gradient with
    two scattering lobes, a sun disc and clouds, with Bevy's `DistanceFog` for
    aerial perspective.
  - *Runtime (`ashlar-bevy`)*: `PortalCullingPlugin` with `NoPortalCulling`
    and `ScreenRect::contains`; `WorldStreamingPlugin`, `AshlarWorld` and
    `WorldStreamingBudget`; `AshlarLevelHold`. `AshlarPlugin` adds all three
    plugins.
  - *Natural props, terrain and worlds*: `ashlar-organic` (seeded rocks,
    cliffs, trees, shrubs and deadwood as `Prop`s), `ashlar-terrain` (terrain
    chunks graded around building pads, with carved rivers and roads, splat
    weights and height-field colliders; `spline_centreline`,
    `closest_on_centreline`, `CentrelineHit` and `thin_to_cap`), and
    `ashlar-world` (`WorldSpec`, `generate_world`, `WorldManifest`), cooked by
    `Content::write_world`.
  - *Showcase*: `hero-gallery`, `stone-keep`, `timber-cottage`,
    `stone-bridge` and `river-kingdom`. The preview composes `river-kingdom`
    into one mesh; it does not stream.
  - `crates/ashlar-bevy/tests/boundary.rs` holds with `cargo tree` that the
    game path links neither `ashlar-manifold` nor `ashlar-material`, and
    `crates/ashlar-bevy/tests/web_limits.rs` holds the web texture budget.

### Earlier work

The entries from the extraction to the end of October are summarised here.
`git show 44a1615:CHANGELOG.md` has them in full, with the reasons for each.

- The extraction from the game it grew in: `scrolls-buildings`, `scrolls-building-mesh`, `scrolls-building-render` and `veyra-buildings` became `ashlar`, `ashlar-manifold`, `ashlar-bevy` and `ashlar-showcase`, and the preview became a library over a `Catalog` of scenes.
- The recipe: `Shape::Union`, `Array` and `Mirror`, UV modes, indexed meshes, derived collision, socket attachment, grounding to collision, terrain triangulation, the coplanar-face lint, and property and gallery tests.
- Materials: `ashlar-material`'s graph engine with buffered filters, mip chains, a KTX2 writer and a runtime bake; three node sets, subgraphs that take signals, the WGSL emitter and the shader partition, `ProceduralMaterial`, a GPU bake held to the CPU by a conformance test, the standard library, and the default material library shipped one way.
- Strands: `ashlar-strands` and its file, cards, wind, and `ashlar-bevy`'s `strands` game feature.
- Merged geometry, interiors and damage ([ADR 0005](docs/adr/0005-merged-geometry-and-damage.md)), anti-tiling, anisotropic filtering, and the join between a meshed building and its materials through `tile_metres` and `tile_scale`.
- The production path: `BakedBuilding` and the cooked `.ashlar` file (version 2 from 2026-10-21), levels of detail from the recipe and concatenated levels, `AshlarPlugin`, `ashlar-content` with its cache and named asset sources, props, prop tables, impostors, cut-out and translucent materials, the integration template, the browser demo, and the manual and its site.
- The showcase: the outpost, office, corporate and city kits, a dark city, and its geometry taken to production quality.
- The build: the Manifold kernel is built with the system compiler, and x86-64 builds with `+sse4.1,+fma` (`.cargo/config.toml` says why).
- Removed on the way: the in-game site-fitting example, the reference gallery's pixel baseline, every baked file in the repository (the Rust graphs are the source), the `study:*` graphs and the `benchmark:` key shim, and the finished plans and research notes under `docs/design` and `docs/research`.
