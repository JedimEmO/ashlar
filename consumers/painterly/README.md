# painterly

A small game that sits outside the ashlar workspace. It draws one cooked
building and one cooked person from the template game's assets in a material
of its own, and saves a still without opening a window.

It is a test of the public API. It uses only public items of `ashlar-bevy`,
`ashlar-people-bevy` and Bevy, and it edits no library crate.

The look is `PainterlyMaterial`: diffuse light in four soft bands, the albedo
laid on in brush strokes, richer colour, and a soft rim. It is one Bevy
material with a fragment stage only, so the same material draws building
pieces, glass included, and skinned, morphed people. The camera then wears
ashlar's own paint passes, `AshlarOilPaint` and `AshlarOutline`, so the whole
frame is filtered into oil paint with a line from the depth and normal
prepasses. The sky is a painted dome. `--plain` has none of this.

## Run it

From the repository root:

```sh
just consumer painterly            # target/consumers/stills/painterly.png
just consumer painterly --plain    # the same shot in ashlar's own look: plain.png
just consumer painterly --far      # the person 50 m off, at the far level: far.png
just consumer painterly --check    # also check what every piece and part wears
just consumer-clean                # remove target/consumers
```

Other flags: `--out <path>`, `--structure <name>`, `--person <name>`, and
`--close` for the person's head and shoulders, written to
`target/consumers/crops/close.png`.

The assets come from `$ASHLAR_ASSETS`, or from
`examples/integration-game/assets`. If a file is missing the game exits with
code 2. Run `cargo run --release -p integration-content` to make them.

The build is release only, into `target/consumers`. The crate has its own
`[workspace]` and lockfile.
