//! The one test in the workspace that draws.
//!
//! Everything else checks a number on its way to the GPU. `tests/materials.rs`
//! and `tests/shaders.rs` check what a definition becomes without a device at
//! all; `tests/conformance.rs` opens a real one but dispatches a *compute*
//! kernel and compares texels, which is arithmetic rather than a picture. So
//! the whole of the draw path — a mesh uploaded with the attributes a material
//! reads, a KTX2 set arriving before the frame that wants it, a generated
//! fragment assembled by `naga_oil` against Bevy's shader defs and accepted by
//! the driver, and a prepass entry beside it — was held up by nothing. The
//! deferred-prepass bug fixed in 9be70ae is what came through that gap: every
//! test passed while a compiled surface was invisible on a deferred camera,
//! because no test had ever looked at a rendered pixel.
//!
//! This file looks at rendered pixels. A camera renders a fixed studio into an
//! offscreen image, the image is read back, and each case asks a question of a
//! named patch of it:
//!
//! - [`a_plain_and_a_textured_material_both_reach_the_frame`], which needs **no
//!   cargo features**, because the baked-files path is what a game compiles and
//!   it has to hold on its own;
//! - five impostor cases, featureless too, one per camera a game draws with:
//!   an atlas baked by `ashlar-impostor` and drawn by `ImpostorMaterial`,
//!   whose own vertex, fragment and prepass stages meet the driver there;
//! - three cases behind `shader`, one per branch of that commit's
//!   `swap_fragment`: the generated WGSL meeting a real driver through the
//!   forward path with a prepass, the same thing on a camera that *also* runs a
//!   deferred prepass for somebody else, and a surface drawn deferred, which is
//!   9be70ae's own.
//!
//! **Every one of them needs a GPU**, so each is `#[ignore]`d and `just draw`
//! is what runs them — twice, once featureless and once with `shader`, because
//! the first case is a claim about a build with no features in it and a run
//! with the feature on does not make that claim. The exception is
//! [`the_patches_are_disjoint_and_land_where_the_slabs_stand`], which is the
//! framing arithmetic alone and so runs in `just ci`: a patch that drifted off
//! its slab would make every assertion below a measurement of the background.
//!
//! # What the studio is, and why it is this shape
//!
//! Two slabs side by side, an **orthographic** camera square on them, and a key
//! light off to one side. Orthographic because the patch arithmetic then has no
//! projection in it: a metre is the same number of pixels everywhere, so a box
//! in metres is a box in pixels and [`pixels_of`] is four multiplications. The
//! slabs stand well inside the frame, which leaves a band of background at the
//! top that every case checks is *still* the clear colour — the control that
//! says the patches are where this file thinks they are.
//!
//! The camera tonemaps with [`Tonemapping::None`] and does not dither. Both are
//! deliberate: a tonemapper is a lookup that moves a colour for reasons that
//! have nothing to do with which material drew it, and the dither would put a
//! code of noise into the one patch this file needs to be flat — the plain
//! material's, which is the control for the textured material's variation.
//! What is under test is the join, not the grade.
#![allow(
    clippy::unwrap_used,
    reason = "fixtures built in the test, where a failure is the test failing"
)]

use ashlar::{
    Building, Element, Geometry, Instance, MaterialDefinition, MaterialLibrary, Part, Pose, Surface,
};
use ashlar_manifold::{ManifoldMesher, mesh_building};
use bevy::render::{
    RenderApp,
    error_handler::{RenderErrorHandler, RenderErrorPolicy},
    render_resource::{CachedPipelineState, PipelineCache, PipelineDescriptor},
};
use bevy::shader::ShaderCacheError;
use bevy::{
    app::{TaskPoolOptions, TaskPoolPlugin},
    camera::{ClearColorConfig, RenderTarget, ScalingMode},
    core_pipeline::{
        prepass::{DeferredPrepass, DepthPrepass, MotionVectorPrepass, NormalPrepass},
        tonemapping::{DebandDither, Tonemapping},
    },
    pbr::DefaultOpaqueRendererMethod,
    prelude::*,
    render::{
        RenderPlugin,
        pipelined_rendering::PipelinedRenderingPlugin,
        render_resource::TextureFormat,
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    window::ExitCondition,
    winit::WinitPlugin,
};

/// The asset root the cases read, as an absolute path.
///
/// Nothing baked is committed, so the files a game would ship are made here,
/// once per run, by the same content step a game runs:
/// [`ashlar_material::export`] over the default library's brick and grass,
/// written under Cargo's scratch directory for this test target. What the
/// cases then load is what a game loads — KTX2 maps and a strand set off disk —
/// and the library crate under test still has no graph engine in it.
fn assets() -> &'static str {
    use ashlar_material::{
        bake::bake_with_report,
        export::{ExportRequest, export},
        ktx2::Supercompression,
        stdlib,
    };
    static ROOT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        let root = concat!(env!("CARGO_TARGET_TMPDIR"), "/draw-assets");
        let graphs = stdlib::graphs();
        let mut definitions = stdlib::materials();
        definitions
            .materials
            .retain(|key, _| key == "library:brick" || key == "library:grass");
        let exported = export(&ExportRequest {
            graphs: &graphs,
            definitions: &definitions,
            directory: "materials",
            resolution: Some(512),
            threads: std::num::NonZeroUsize::new(4),
            backend: &bake_with_report,
            encoding: ashlar_material::export::TextureEncoding::default(),
        })
        .unwrap();
        for set in exported.sets {
            for (path, bytes) in set.files(Supercompression::Zstd).unwrap() {
                let path = std::path::Path::new(root).join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, bytes).unwrap();
            }
        }
        root.to_owned()
    })
}

/// Pixels to a side of the frame every case renders into.
///
/// Square, so that [`ScalingMode::Fixed`] over a square view makes a metre the
/// same number of pixels in both axes. Small on purpose: sixty-five thousand
/// pixels is already thousands per patch, and the readback is synchronous.
const SIDE: u32 = 256;

/// Metres across the square the camera frames.
const VIEW: f32 = 4.0;

/// Metres to a side of each slab's front face, and how deep it stands.
///
/// Two of these plus a gap fit inside [`VIEW`] with room to spare, which is
/// what leaves the background band at the top that [`SKY`] measures.
const SLAB: [f64; 3] = [1.8, 1.8, 0.4];

/// The clear colour, as the sRGB codes an `Rgba8UnormSrgb` target holds it as.
///
/// Written as codes rather than as floats because that is the form every
/// comparison in this file makes: the frame comes back as bytes, and a pixel
/// "still the clear colour" is a byte comparison with no decode in the way.
/// Dark and blue-green, so that nothing a case draws — a red slab, a brick
/// wall, a green graph — is anywhere near it.
const CLEAR_CODES: [u8; 3] = [5, 15, 26];

/// How far a pixel may sit from [`CLEAR_CODES`] and still count as untouched.
///
/// Two codes. The clear value makes a round trip — a linear clear into an sRGB
/// target and back out through the readback — and a driver is not required to
/// land on the same byte it started from.
const CLEAR_SLACK: i16 = 2;

/// The plain material's base colour: a red nothing else in the studio is near.
///
/// Strong and deliberately off-balance, because the assertion it has to support
/// is "this patch is *that* material", and a ratio between lanes survives any
/// exposure the studio is set to where an absolute value does not.
const PLAIN: [f32; 3] = [0.85, 0.05, 0.05];

/// Metres of wall one repeat of the brick set covers, for this studio.
///
/// Smaller than the 1.72 m the set was drawn for, so that a 1.8 m slab shows
/// two repeats rather than one: what the textured case measures is variation
/// across the patch, and more of the pattern in frame is more of it to measure.
const TILE: f32 = 0.9;

/// The key light, in lux.
///
/// Chosen against Bevy's default exposure so the plain slab lands near the
/// middle of the range rather than clipped at the top: with `Tonemapping::None`
/// nothing rolls a highlight off, so a light set by eye from a windowed preview
/// would saturate every lane and make the colour assertion vacuous.
const KEY_LUX: f32 = 2_500.0;

/// The ambient term, in lux.
///
/// Low but not zero, so that a surface facing away from the key is still
/// distinguishable from the background: a case that asserted "not the clear
/// colour" over an unlit face would be asserting that black is not dark blue.
const AMBIENT_LUX: f32 = 120.0;

/// Consecutive ready frames a case renders before it captures.
///
/// An asset being loaded is not the same as its texture being on the device:
/// the image arrives in the main world, and the render world uploads it in the
/// *next* extract. Four is several times that, and cheap.
const SETTLE: u32 = 4;

/// The most frames any case will render before giving up.
///
/// A cap rather than a count, because what a case waits for is a load state and
/// not a number of frames — but a load that never completes must fail the test
/// rather than hang the suite.
const FRAMES: u32 = 900;

// --------------------------------------------------------------------------
// The frame, and the patches measured in it
// --------------------------------------------------------------------------

/// One rendered frame, as the sRGB bytes the target holds.
struct Frame {
    pixels: Vec<[u8; 4]>,
}

impl Frame {
    /// The captured image, checked to be the target this file set up.
    ///
    /// The format and the size are asserted rather than adapted to: every
    /// number below is in terms of both, and a screenshot that came back as
    /// something else would be quietly measured in the wrong units.
    fn of(image: &Image) -> Self {
        assert_eq!(
            image.texture_descriptor.format,
            TextureFormat::Rgba8UnormSrgb,
            "the capture came back in a format this file does not decode"
        );
        assert_eq!(
            (image.width(), image.height()),
            (SIDE, SIDE),
            "the capture came back at a size the patch arithmetic is not for"
        );
        let data = image
            .data
            .as_ref()
            .expect("a captured screenshot carries its bytes");
        Self {
            pixels: data.as_chunks::<4>().0.to_vec(),
        }
    }

    /// What one named box of the frame came to.
    fn patch(&self, what: &str, min: [f32; 2], max: [f32; 2]) -> Patch {
        let [x0, y0, x1, y1] = pixels_of(min, max);
        let mut sum = [0.0_f32; 3];
        let mut lumas = Vec::with_capacity(((x1 - x0) * (y1 - y0)) as usize);
        let mut untouched = 0_usize;
        for y in y0..y1 {
            for x in x0..x1 {
                let texel = self.pixels[(y * SIDE + x) as usize];
                let linear = [
                    linear_of(texel[0]),
                    linear_of(texel[1]),
                    linear_of(texel[2]),
                ];
                for (lane, value) in sum.iter_mut().zip(linear) {
                    *lane += value;
                }
                lumas.push(luma(linear));
                if is_clear(texel) {
                    untouched += 1;
                }
            }
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "a pixel count below the frame's own, which f32 holds exactly"
        )]
        let texels = lumas.len() as f32;
        assert!(texels > 0.0, "{what} is an empty patch");
        let mean_luma = lumas.iter().sum::<f32>() / texels;
        let deviation = (lumas
            .iter()
            .map(|value| (value - mean_luma).powi(2))
            .sum::<f32>()
            / texels)
            .sqrt();
        // Against the patch's own mean, so that the number says how figured the
        // surface is and not how brightly it is lit. Brick is a dark material
        // and the plain slab is not, and an absolute deviation would make the
        // same pattern read as a tenth of the figure on one and half of it on
        // the other.
        let figure = if mean_luma > 0.0 {
            deviation / mean_luma
        } else {
            0.0
        };
        #[expect(
            clippy::cast_precision_loss,
            reason = "the same count, compared against itself"
        )]
        let clear = untouched as f32 / texels;
        Patch {
            what: what.to_owned(),
            mean: sum.map(|lane| lane / texels),
            figure,
            clear,
        }
    }
}

/// What one patch of one frame came to, in linear light.
///
/// Linear rather than the sRGB bytes it was read from, because both things
/// asked of a patch are ratios — one lane against another, one patch's
/// variation against another's — and sRGB is a curve that changes a ratio
/// depending on where on it the numbers sit.
struct Patch {
    /// What this patch is, for the report line and the failure message.
    what: String,
    /// Mean linear RGB over the patch.
    mean: [f32; 3],
    /// How *figured* the surface is: the standard deviation of linear
    /// luminance over the patch, against the patch's own mean. Scale-free on
    /// purpose, so that the number this file thresholds is a property of the
    /// surface and not of the studio's exposure. Zero for a flat surface, and
    /// exactly zero — see the module docs on why nothing here dithers.
    figure: f32,
    /// Fraction of the patch still holding the clear colour.
    clear: f32,
}

impl Patch {
    /// The brightest lane, which is what "this is lit at all" is about.
    fn peak(&self) -> f32 {
        self.mean.iter().copied().fold(0.0_f32, f32::max)
    }
}

impl std::fmt::Display for Patch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{:<22} mean ({:.4}, {:.4}, {:.4})  figure {:.4}  clear {:.1}%",
            self.what,
            self.mean[0],
            self.mean[1],
            self.mean[2],
            self.figure,
            self.clear * 100.0
        )
    }
}

/// The pixel box a world-space box in the camera's plane projects to.
///
/// Exact, because the camera is orthographic and square on that plane: the
/// view is [`VIEW`] metres across [`SIDE`] pixels, world `+Y` is up and pixel
/// rows run down. The ends are exclusive, as a range is.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a frame two hundred and fifty-six pixels wide, clamped into itself before it is cast"
)]
fn pixels_of(min: [f32; 2], max: [f32; 2]) -> [u32; 4] {
    let side = SIDE as f32;
    let across = |value: f32| ((value / VIEW + 0.5) * side).round();
    let down = |value: f32| ((0.5 - value / VIEW) * side).round();
    let clamp = |value: f32| value.clamp(0.0, side) as u32;
    // `down` flips the axis, so the box's top edge comes from its *larger* y.
    [
        clamp(across(min[0])),
        clamp(down(max[1])),
        clamp(across(max[0])),
        clamp(down(min[1])),
    ]
}

/// One sRGB code as the linear value it stands for.
fn linear_of(code: u8) -> f32 {
    let value = f32::from(code) / 255.0;
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// Relative luminance of a linear colour, in the usual Rec. 709 weights.
fn luma(linear: [f32; 3]) -> f32 {
    0.2126_f32
        .mul_add(linear[0], 0.7152 * linear[1])
        .mul_add(1.0, 0.0722 * linear[2])
}

/// Whether one pixel is still the colour the pass cleared to.
fn is_clear(texel: [u8; 4]) -> bool {
    texel
        .iter()
        .zip(CLEAR_CODES)
        .all(|(code, want)| (i16::from(*code) - i16::from(want)).abs() <= CLEAR_SLACK)
}

/// The clear colour as Bevy takes it.
fn clear() -> Color {
    Color::srgb_u8(CLEAR_CODES[0], CLEAR_CODES[1], CLEAR_CODES[2])
}

/// Whether a mean colour is Bevy's "something is missing" magenta.
///
/// Red and blue up with green far below both. A surface that came out this way
/// did not draw what it was asked to, whatever else it did. The compiled cases
/// ask, and the anti-tiled ones: a plain baked-files material has no shader of
/// its own to lose.
fn is_magenta(mean: [f32; 3]) -> bool {
    mean[0] > 0.15 && mean[2] > 0.15 && mean[1] < 0.2 * mean[0].min(mean[2])
}

// --------------------------------------------------------------------------
// The studio
// --------------------------------------------------------------------------

/// How the one camera renders, which is the whole of what the compiled cases
/// vary.
///
/// A resource rather than a spawn function per case, because the camera is
/// otherwise the same camera every time and a second copy of it is a second
/// place for the framing to drift.
///
/// The three combinations below are the three branches of `swap_fragment`,
/// which is the function 9be70ae added and which nothing had ever drawn
/// through. Two of them look alike from the outside and are not: a camera that
/// merely *has* a `DeferredPrepass` pushes `DEFERRED_PREPASS` into the main
/// pass of every material on it, deferred or not, so a forward surface beside a
/// deferred one must still be swapped — and a surface that is genuinely
/// deferred must not.
#[derive(Resource, Clone, Copy, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "four camera components, each on or off independently of the others"
)]
struct Rig {
    /// A depth and normal prepass: the forward path's own, and the one that
    /// makes Bevy assemble the *generated prepass entry* rather than only the
    /// main-pass fragment.
    normals: bool,
    /// A deferred prepass on the camera. On its own this changes nothing about
    /// which path a material takes and everything about which shader-defs its
    /// main pass is compiled with.
    g_buffer: bool,
    /// And materials that take it: `OpaqueRendererMethod::Auto` resolves
    /// through this resource, which Bevy defaults to forward, so a camera with
    /// a `DeferredPrepass` and nothing else still draws every `Auto` material
    /// the forward way.
    deferred: bool,
    /// A motion-vector prepass, which is what temporal anti-aliasing reads and
    /// what makes a prepass entry write the previous frame's position.
    motion: bool,
    /// A depth prepass and nothing else, which is the one prepass whose
    /// fragment stage a masked surface runs without a colour target.
    depth: bool,
    /// A real adapter held to `BROWSER_LIMITS` and the browser's features,
    /// with the environment map the browser frame binds. What a browser would
    /// refuse, wgpu refuses here.
    browser: bool,
    /// An HDR camera: the frame is drawn into a float texture and tonemapped
    /// in a pass of its own, where every other rig tonemaps in the mesh
    /// shader. It is the camera the web demo and the reference gallery use.
    hdr: bool,
    /// Four samples a pixel, where every other rig draws one. Bevy's default
    /// camera is multisampled, and a stained pane then reads a frame that was
    /// resolved for it.
    msaa: bool,
    /// Contact shadows on the camera, with the depth prepass they march.
    /// They put `CONTACT_SHADOWS` into every main pass, and a shader that
    /// lights after Bevy has to take the same shadow Bevy did.
    contact: bool,
}

impl Rig {
    /// No prepass at all: the plainest camera a game draws with.
    fn plain() -> Self {
        Self::default()
    }

    /// Forward, with a depth and normal prepass in front of it.
    fn prepass() -> Self {
        Self {
            normals: true,
            ..Self::default()
        }
    }

    /// Forward, on a camera that also runs a deferred prepass for somebody
    /// else's materials.
    fn beside_deferred() -> Self {
        Self {
            normals: true,
            g_buffer: true,
            ..Self::default()
        }
    }

    /// Deferred, for real. No `NormalPrepass`: a deferred prepass carries the
    /// normal in its G-buffer and asking for both is asking twice.
    fn deferred() -> Self {
        Self {
            g_buffer: true,
            deferred: true,
            ..Self::default()
        }
    }

    /// A depth prepass alone.
    fn depth() -> Self {
        Self {
            depth: true,
            ..Self::default()
        }
    }

    /// Depth, normals and motion vectors: what a camera under temporal
    /// anti-aliasing runs.
    fn motion() -> Self {
        Self {
            normals: true,
            motion: true,
            ..Self::default()
        }
    }

    /// The plainest camera on a device held to the browser floor.
    fn browser() -> Self {
        Self {
            browser: true,
            ..Self::default()
        }
    }

    /// The plainest camera, drawing into an HDR frame.
    fn hdr() -> Self {
        Self {
            hdr: true,
            ..Self::default()
        }
    }

    /// The plainest camera with contact shadows on it.
    fn contact() -> Self {
        Self {
            contact: true,
            ..Self::default()
        }
    }

    /// The web demo's full tier without its occlusion, which this harness
    /// does not set up: a device held to the browser floor, an HDR frame, an
    /// environment map and a depth prepass.
    fn web_demo() -> Self {
        Self {
            browser: true,
            hdr: true,
            depth: true,
            ..Self::default()
        }
    }

    /// Bevy's default camera on a device held to the browser floor: an HDR
    /// frame, an environment map and four samples a pixel.
    fn msaa() -> Self {
        Self {
            browser: true,
            hdr: true,
            msaa: true,
            ..Self::default()
        }
    }
}

/// What wgpu refused outright while a studio drew.
///
/// A pipeline whose shader does not compile lands in the `PipelineCache`,
/// which [`Studio::pipeline_errors`] reads. A pipeline *layout* over a device
/// limit does not: wgpu reports it to the device, Bevy stops rendering, and
/// the frame a case is waiting for never comes. This is where that report is
/// kept, so the case can fail on what was said and not on a timeout.
#[derive(Resource, Default)]
struct Refused(Vec<String>);

/// Where the camera draws, so that the capture can ask for the same image.
#[derive(Resource)]
struct Target(Handle<Image>);

/// The frame a `Screenshot` observer put here.
#[derive(Resource, Default)]
struct Captured(Option<Image>);

/// A headless app with one camera, one light and somewhere to draw.
///
/// The plugin set is `tools/ashlar-preview`'s reference gallery in miniature,
/// and for its reasons: no window, no winit, and no pipelined rendering —
/// without which the render world lives in another thread between frames and
/// [`Studio::pipeline_errors`] could not read its cache. Two differences from the
/// gallery, both because this is a test binary rather than a program:
/// `LogPlugin` is off, since every case here builds its own `App` in one
/// process and the logger is a global that is set once; and the frames are
/// pumped by hand with [`App::update`] rather than by a `ScheduleRunnerPlugin`,
/// which is what lets a case wait on a load state and still cap its frames.
struct Studio {
    app: App,
}

impl Studio {
    fn open(rig: Rig) -> Self {
        let mut app = App::new();
        app.insert_resource(rig)
            .insert_resource(GlobalAmbientLight {
                brightness: AMBIENT_LUX,
                ..default()
            })
            .init_resource::<Captured>()
            .init_resource::<Refused>()
            .insert_resource(RenderErrorHandler(|error, main_world, _| {
                main_world
                    .resource_mut::<Refused>()
                    .0
                    .push(error.description.clone());
                RenderErrorPolicy::StopRendering
            }));
        if rig.deferred {
            // Before `DefaultPlugins`, which only `init_resource`s this and so
            // leaves an insert alone. What it changes is what
            // `OpaqueRendererMethod::Auto` means, which is the only thing that
            // decides whether a material a camera *could* draw deferred
            // actually is.
            app.insert_resource(DefaultOpaqueRendererMethod::deferred());
        }
        app.add_plugins(
            DefaultPlugins
                .set(RenderPlugin {
                    // A pipeline that fails has to have failed by the time
                    // the case looks at the cache, and not two frames
                    // later.
                    synchronous_pipeline_compilation: true,
                    render_creation: if rig.browser {
                        // This machine's adapter as a browser sees it: no
                        // limit above the floor and no feature a browser
                        // cannot report. That takes 16-bit normalised
                        // textures away, so the baked height map arrives
                        // narrowed to `R16Float`.
                        ashlar_bevy::browser::held_to_browser(ashlar_bevy::browser::BROWSER_LIMITS)
                            .into()
                    } else {
                        default()
                    },
                    ..default()
                })
                .set(AssetPlugin {
                    file_path: assets().to_owned(),
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                // Bounded, as everything in this workspace that spreads
                // work is: the machine this runs on has been seen to fall
                // over at thirty-two.
                .set(TaskPoolPlugin {
                    task_pool_options: TaskPoolOptions::with_num_threads(4),
                })
                .disable::<WinitPlugin>()
                .disable::<bevy::gilrs::GilrsPlugin>()
                .disable::<PipelinedRenderingPlugin>()
                .disable::<bevy::log::LogPlugin>(),
        );
        let target =
            app.world_mut()
                .resource_mut::<Assets<Image>>()
                .add(Image::new_target_texture(
                    SIDE,
                    SIDE,
                    TextureFormat::Rgba8UnormSrgb,
                    None,
                ));
        app.insert_resource(Target(target));
        app.add_systems(Startup, aim);
        Self { app }
    }

    /// Render until everything a spawned material names has arrived, and the
    /// render world holds every visible mesh and its material, then read the
    /// target back.
    ///
    /// The wait is a load state and not a frame count, which is the difference
    /// between this and `examples/building.rs`: a capture taken before a KTX2
    /// set arrives is a picture of the definition's constants, and a picture of
    /// the definition's constants is exactly what the textured case must not be
    /// able to pass on.
    fn draw(&mut self) -> Frame {
        Frame::of(&self.draw_image())
    }

    /// [`Studio::draw`]'s image, whatever its size: a case that draws into a
    /// target of its own reads it whole.
    fn draw_image(&mut self) -> Image {
        // What `App::run` does before its first frame and `App::update` does
        // not. `RenderPlugin` opens the adapter in `finish`, so without this
        // there is no `RenderDevice` in either world and the first update dies
        // in `bevy_pbr`'s batching systems rather than saying there is no
        // renderer. It is here rather than in `open` because a case adds its
        // own plugins and systems to the app after it is opened, and `finish`
        // is the line after which it may not.
        self.app.finish();
        self.app.cleanup();
        let mut frames = 0;
        let mut settled = 0;
        while frames < FRAMES && settled < SETTLE {
            self.app.update();
            self.fail_on_refusal();
            frames += 1;
            settled = if ready(self.app.world()) && prepared(&self.app) {
                settled + 1
            } else {
                0
            };
        }
        assert!(
            settled >= SETTLE,
            "nothing this scene binds had finished loading after {frames} frames"
        );
        let target = self.app.world().resource::<Target>().0.clone();
        self.app
            .world_mut()
            .spawn(Screenshot::image(target))
            .observe(
                |event: On<ScreenshotCaptured>, mut captured: ResMut<Captured>| {
                    captured.0 = Some(event.image.clone());
                },
            );
        while frames < FRAMES && self.app.world().resource::<Captured>().0.is_none() {
            self.app.update();
            self.fail_on_refusal();
            frames += 1;
        }
        let captured = self
            .app
            .world()
            .resource::<Captured>()
            .0
            .clone()
            .unwrap_or_else(|| panic!("no frame came back from the target in {frames} frames"));
        println!("  drew in {frames} frames");
        captured
    }

    /// Stop the case on the first thing wgpu refused; see [`Refused`].
    fn fail_on_refusal(&self) {
        let refused = &self.app.world().resource::<Refused>().0;
        assert!(
            refused.is_empty(),
            "wgpu refused what this scene asked of it:\n{}",
            refused.join("\n")
        );
    }

    /// Every pipeline the render world failed to build, named and explained.
    ///
    /// The place to ask, rather than stderr: a shader Bevy will not assemble or
    /// a driver will not accept lands in `PipelineCache` as
    /// [`CachedPipelineState::Err`], and a test that grepped the log would pass
    /// on a machine whose log went somewhere else. The cases that ask are the
    /// ones that bring a shader of their own: the compiled graphs and the
    /// impostor.
    fn pipeline_errors(&self) -> Vec<String> {
        let cache = self
            .app
            .sub_app(RenderApp)
            .world()
            .resource::<PipelineCache>();
        cache
            .pipelines()
            .filter_map(|pipeline| match &pipeline.state {
                // Not a failure: a shader that has not arrived yet, which the
                // cache queues again every frame. Bevy's own buffer-update
                // pipeline can still be waiting on one when a short case
                // ends. A surface whose own shader never arrived does not
                // draw, and the patches say so.
                CachedPipelineState::Err(
                    ShaderCacheError::ShaderNotLoaded(_)
                    | ShaderCacheError::ShaderImportNotYetAvailable,
                ) => None,
                CachedPipelineState::Err(error) => {
                    Some(format!("{}: {error}", label_of(&pipeline.descriptor)))
                }
                _ => None,
            })
            .collect()
    }
}

/// What a cached pipeline calls itself, or a stand-in when it says nothing.
fn label_of(descriptor: &PipelineDescriptor) -> String {
    let label = match descriptor {
        PipelineDescriptor::RenderPipelineDescriptor(render) => render.label.clone(),
        PipelineDescriptor::ComputePipelineDescriptor(compute) => compute.label.clone(),
        PipelineDescriptor::MeshPipelineDescriptor(mesh) => mesh.label.clone(),
    };
    label.map_or_else(
        || "an unlabelled pipeline".to_owned(),
        |name| name.to_string(),
    )
}

/// Whether every map a spawned material names has arrived.
///
/// A map handed to `Assets<Image>` directly — which is every bound texture a
/// compiled graph has — was never loaded from anywhere and the server has no
/// state for it, so it is skipped rather than waited on. That is the same rule
/// the reference gallery follows, and it is why the compiled cases settle on
/// [`SETTLE`] frames alone.
fn ready(world: &World) -> bool {
    for entity in world.iter_entities() {
        if entity.contains::<ashlar_bevy::baked::AshlarBuilding>()
            && !entity.contains::<ashlar_bevy::baked::AshlarSpawned>()
        {
            assert!(
                !entity.contains::<ashlar_bevy::baked::AshlarFailed>(),
                "an AshlarBuilding failed to spawn: {:?}",
                entity.get::<ashlar_bevy::baked::AshlarFailed>()
            );
            return false;
        }
    }
    let server = world.resource::<AssetServer>();
    let mut all = true;
    let standard = world
        .resource::<Assets<StandardMaterial>>()
        .iter()
        .map(|(_, material)| material);
    if let Some(materials) =
        world.get_resource::<Assets<ashlar_bevy::anti_tiling::AntiTilingMaterial>>()
    {
        for (_, material) in materials.iter() {
            if material.extension.pending_splat.is_some() {
                return false;
            }
        }
    }
    // An anti-tiled material keeps its three maps on its extension and the
    // rest on its base, so both halves are waited on.
    let anti_tiled = world
        .get_resource::<Assets<ashlar_bevy::anti_tiling::AntiTilingMaterial>>()
        .into_iter()
        .flat_map(|materials| materials.iter().map(|(_, material)| material));
    let handles = standard
        .flat_map(|material| {
            [
                &material.base_color_texture,
                &material.normal_map_texture,
                &material.metallic_roughness_texture,
                &material.occlusion_texture,
                &material.emissive_texture,
            ]
        })
        .chain(anti_tiled.flat_map(|material| {
            [
                &material.extension.base_color,
                &material.extension.normal,
                &material.extension.orm,
                &material.extension.height,
                &material.extension.splat_base_color,
                &material.extension.splat_normal,
                &material.extension.splat_orm,
                &material.extension.splat_height,
                &material.base.occlusion_texture,
                &material.base.emissive_texture,
            ]
        }));
    for handle in handles.flatten() {
        let Some(state) = server.get_load_state(handle.id()) else {
            continue;
        };
        assert!(
            !matches!(state, bevy::asset::LoadState::Failed(_)),
            "a texture this scene binds failed to load: {state:?}"
        );
        all &= server.is_loaded_with_dependencies(handle.id());
    }
    all
}

/// Whether the render world has prepared every visible mesh and the material
/// it is drawn with.
///
/// The load states [`ready`] reads say a texture is in memory, not that the
/// render world has made a bind group of it. A capture taken in between draws
/// the slab whose material came through and leaves the clear colour where the
/// other one stands, which a device held to a browser's limits was seen to do
/// under load. Visibility is asked of the main world, because an entity no view
/// sees is never extracted and would hold the wait for ever.
fn prepared(app: &App) -> bool {
    use bevy::{
        camera::visibility::ViewVisibility,
        pbr::{PreparedMaterial, RenderMaterialInstances},
        render::{
            erased_render_asset::ErasedRenderAssets, mesh::RenderMesh, render_asset::RenderAssets,
            sync_world::MainEntity,
        },
    };

    let render = app.sub_app(RenderApp).world();
    let (Some(instances), Some(materials), Some(meshes)) = (
        render.get_resource::<RenderMaterialInstances>(),
        render.get_resource::<ErasedRenderAssets<PreparedMaterial>>(),
        render.get_resource::<RenderAssets<RenderMesh>>(),
    ) else {
        return false;
    };
    app.world().iter_entities().all(|entity| {
        let (Some(mesh), Some(visibility)) =
            (entity.get::<Mesh3d>(), entity.get::<ViewVisibility>())
        else {
            return true;
        };
        if !visibility.get() {
            return true;
        }
        meshes.get(&mesh.0).is_some()
            && instances
                .instances
                .get(&MainEntity::from(entity.id()))
                .is_some_and(|instance| materials.get(instance.asset_id).is_some())
    })
}

/// The one camera and the one light.
///
/// Orthographic and square on the slabs; see the module docs for why that is
/// what makes [`pixels_of`] exact. The light is off to one side rather than
/// straight down the view axis so that a normal map has something to do with
/// the picture, and shadows are off because nothing here casts one that any
/// patch is inside.
fn aim(
    mut commands: Commands,
    rig: Res<Rig>,
    target: Res<Target>,
    mut images: ResMut<Assets<Image>>,
) {
    let mut camera = commands.spawn((
        Camera3d::default(),
        // Bevy 0.19 gave every camera the frame behind a pane; 0.20 gives it to a
        // camera that asks, and the stained glass cases need it.
        bevy::pbr::ScreenSpaceTransmission::default(),
        Camera {
            clear_color: ClearColorConfig::Custom(clear()),
            ..default()
        },
        RenderTarget::Image(target.0.clone().into()),
        Projection::from(OrthographicProjection {
            scaling_mode: ScalingMode::Fixed {
                width: VIEW,
                height: VIEW,
            },
            ..OrthographicProjection::default_3d()
        }),
        Transform::from_xyz(0.0, 0.0, 8.0).looking_at(Vec3::ZERO, Vec3::Y),
        // Off, for two reasons that happen to agree: a deferred camera requires
        // it, and a patch measured through a resolve is a patch with a little
        // of its neighbours in it.
        if rig.msaa { Msaa::Sample4 } else { Msaa::Off },
        Tonemapping::None,
        DebandDither::Disabled,
    ));
    if rig.normals {
        camera.insert(NormalPrepass);
    }
    if rig.motion {
        camera.insert(MotionVectorPrepass);
    }
    if rig.normals || rig.g_buffer || rig.motion || rig.depth {
        // A `DeferredPrepass` is meaningless without the depth prepass beside
        // it, and a `NormalPrepass` implies one anyway.
        camera.insert(DepthPrepass);
    }
    if rig.g_buffer {
        camera.insert(DeferredPrepass);
    }
    if rig.hdr {
        camera.insert(bevy::camera::Hdr);
    }
    if rig.contact {
        // It requires the depth prepass, and brings it.
        camera.insert(bevy::pbr::ContactShadows::default());
    }
    if rig.browser {
        // Dim, so the key light still draws the picture: what is under test
        // is that the two cubemaps are bound, not what they add.
        let sky = images.add(ashlar_bevy::environment::sky_environment_cubemap(false));
        camera.insert(bevy::light::EnvironmentMapLight {
            diffuse_map: sky.clone(),
            specular_map: sky,
            intensity: AMBIENT_LUX,
            ..default()
        });
    }
    commands.spawn((
        DirectionalLight {
            illuminance: KEY_LUX,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_xyz(-3.0, 4.0, 6.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

// --------------------------------------------------------------------------
// Where the slabs stand, and the patches over them
// --------------------------------------------------------------------------

/// The slab's extents in the `f32` the render layer deals in.
///
/// [`SLAB`] is `f64` because that is what `ashlar` authors geometry in, and
/// every use of it below is a transform or a patch box, which are not.
#[expect(
    clippy::cast_possible_truncation,
    reason = "authored extents, written as literals a couple of decimals long"
)]
fn slab() -> [f32; 3] {
    [SLAB[0] as f32, SLAB[1] as f32, SLAB[2] as f32]
}

/// Where one slab stands, given where its left edge is: the pose that centres
/// it on the camera's axis.
///
/// The `Transform` twin of [`pose_at`], for the compiled cases, which spawn a
/// mesh themselves rather than taking the transform a `Drawable` carries.
#[cfg(feature = "shader")]
fn slab_at(left: f32) -> Transform {
    let [_, height, depth] = slab();
    Transform::from_xyz(left, -height / 2.0, -depth / 2.0)
}

/// The same placement as an authored pose, which is what a building holds.
fn pose_at(left: f32) -> Pose {
    let [_, height, depth] = slab();
    Pose::at([
        f64::from(left),
        f64::from(-height / 2.0),
        f64::from(-depth / 2.0),
    ])
}

/// Where one slab's front face sits in the camera's plane, as a box in metres.
///
/// The slabs are placed by their minimum corner — `Manifold::cube` is built
/// that way and `ashlar` keeps it — so a slab placed at `x` spans `x` to
/// `x + SLAB[0]`.
fn face_of(left: f32) -> ([f32; 2], [f32; 2]) {
    let [width, height, _] = slab();
    ([left, -height / 2.0], [left + width, height / 2.0])
}

/// Where the left slab, which wears the plain material, stands.
const LEFT: f32 = -1.9;

/// Where the right slab, which wears whatever the case is about, stands.
const RIGHT: f32 = 0.1;

/// How far inside a face a patch is measured.
///
/// A patch is the face minus this on every side, so that an edge pixel — where
/// the rasteriser has part of the background in it — is never measured. Two
/// tenths of a metre is thirteen pixels at this framing.
const INSET: f32 = 0.2;

/// The box a patch of one slab's face covers.
fn patch_of(left: f32) -> ([f32; 2], [f32; 2]) {
    let (min, max) = face_of(left);
    (
        [min[0] + INSET, min[1] + INSET],
        [max[0] - INSET, max[1] - INSET],
    )
}

/// A band of frame above both slabs, which nothing in any case draws into.
///
/// The control for the whole file: if this is not the clear colour then the
/// camera is not framing what this file believes it is, and every patch below
/// is being measured somewhere other than where it was meant to be.
const SKY: ([f32; 2], [f32; 2]) = ([-1.5, 1.2], [1.5, 1.8]);

// --------------------------------------------------------------------------
// The featureless case: baked files, which is what a game compiles
// --------------------------------------------------------------------------

/// Two slabs, one per material slot.
///
/// Deliberately two *parts* rather than two elements of one, so that the piece
/// walk, the mesh deduplication and the per-binding material creation in
/// [`ashlar_bevy::drawables`] all have more than one of everything to get
/// wrong. `merged` unions the two placed elements into the building's one
/// default group, which is the other shape the same six numbers have to answer.
fn building(merged: bool) -> anyhow::Result<Building> {
    let slab = |id: &str, slot: &str| {
        Part::builder(id)
            .element(Element::new("face", Geometry::cuboid(SLAB), slot))
            .build()
    };
    let builder = Building::builder("test:studio")
        .part(slab("left", "plain")?)
        .part(slab("right", "figured")?)
        .instance(Instance::new("left", "left").placed(pose_at(LEFT)))
        .instance(Instance::new("right", "right").placed(pose_at(RIGHT)))
        .material("plain", "test:plain")
        .material("figured", "test:brick");
    let builder = if merged { builder.merged() } else { builder };
    Ok(builder.build()?)
}

/// A constant colour and a shipped KTX2 set, as the two things a game's
/// material library holds.
///
/// The brick definition is `examples/building.rs`'s, with the repeat tightened
/// to [`TILE`]: white base colour and unit roughness and metallic, because each
/// of those is already in the maps and a definition's constants multiply what a
/// map says. So a textured patch that came out flat came out flat because no
/// map arrived.
fn library() -> MaterialLibrary {
    let map = |name: &str| Some(format!("materials/library/brick/{name}"));
    let materials = [
        (
            "test:plain".to_owned(),
            MaterialDefinition {
                base_color: PLAIN,
                roughness: 1.0,
                metallic: 0.0,
                surface: Surface::Plain,
                ..MaterialDefinition::default()
            },
        ),
        (
            "test:brick".to_owned(),
            MaterialDefinition {
                base_color: [1.0, 1.0, 1.0],
                roughness: 1.0,
                metallic: 1.0,
                tile_metres: [TILE, TILE],
                surface: Surface::Files {
                    base_color: map("base.ktx2"),
                    normal: map("normal.ktx2"),
                    orm: map("orm.ktx2"),
                    height: map("height.ktx2"),
                    emissive: None,
                    baked_from: None,
                },
                ..MaterialDefinition::default()
            },
        ),
    ]
    .into_iter()
    .collect();
    MaterialLibrary { materials }
}

/// What the mesher produced and what dresses it, as one resource.
#[derive(Resource)]
struct Shell {
    meshed: ashlar::MeshedBuilding,
    library: MaterialLibrary,
}

/// The whole spawn, through the same one call a game makes.
fn spawn(
    mut commands: Commands,
    shell: Res<Shell>,
    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut anti_tiled: Option<ResMut<Assets<ashlar_bevy::anti_tiling::AntiTilingMaterial>>>,
) -> Result {
    let mut cx = ashlar_bevy::UploadContext {
        server: &server,
        meshes: &mut meshes,
        materials: &mut materials,
        anti_tiled: anti_tiled.as_deref_mut(),
    };
    for drawable in ashlar_bevy::drawables(&shell.meshed, &shell.library, &mut cx)? {
        let mut piece = commands.spawn((Mesh3d(drawable.mesh), drawable.transform));
        drawable.material.insert(&mut piece);
    }
    Ok(())
}

/// A plain material and a textured one, drawn, and each found where it stands.
///
/// Three questions, and each one is a different way for the draw path to be
/// broken while every other test in the crate passes:
///
/// 1. **Something reached the frame at all.** A mesh uploaded without the
///    attributes the pipeline declares, a camera pointed at nothing, a material
///    whose asset never became a `RenderAsset` — all of them end here, as a
///    frame that is still the colour it was cleared to.
/// 2. **The plain patch is the plain material's colour.** Which says the join
///    put the right material on the right piece: `drawables` keys materials by
///    binding and meshes by part, element and cut batch, and a mix-up there
///    swaps two slabs without failing anything else.
/// 3. **The textured patch is figured.** Which says a *map* arrived. The
///    definition's constants are white, unit roughness and unit metallic, so a
///    slab drawn without its maps is flat — and flat is the one thing this
///    assertion does not accept.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn a_plain_and_a_textured_material_both_reach_the_frame() {
    two_slabs(false);
}

/// The same building with its two slabs merged into one group, and the same two
/// patches over them.
///
/// What the merged path has to preserve. The two slabs are now ONE group in
/// building space, drawn as two batches at the identity transform, and the same
/// two patches must come to the same colours. That is the claim that the group
/// path puts the right material on the right faces and puts them where the
/// instances stood — the two ways merging could quietly break the picture while
/// every test that reads a number instead of a pixel still passes.
///
/// The slabs stand a gap apart, so the union is two disconnected components and
/// merging adds and removes no face at either patch; only the mesh a patch's
/// triangles arrive in changes.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn a_merged_building_reaches_the_frame_the_same_way() {
    two_slabs(true);
}

/// The body both featureless cases run: one studio, one building, and one set
/// of assertions, differing only in whether the building is merged.
fn two_slabs(merged: bool) {
    let what = if merged {
        "one merged group"
    } else {
        "baked files, no features"
    };
    let mut studio = Studio::open(Rig::plain());
    drawn_slabs(what, &mut studio, merged, library());
}

/// Draw the two slabs in `studio`, dressed in `library`, and hold the frame to
/// the three questions [`a_plain_and_a_textured_material_both_reach_the_frame`]
/// asks.
fn drawn_slabs(what: &str, studio: &mut Studio, merged: bool, library: MaterialLibrary) {
    studio
        .app
        .insert_resource(Shell {
            meshed: mesh_building(
                &building(merged).expect("the studio is a valid building"),
                &ManifoldMesher::default(),
            )
            .expect("the studio meshes"),
            library,
        })
        .add_systems(Startup, spawn);
    let frame = studio.draw();

    let sky = frame.patch("background", SKY.0, SKY.1);
    let (min, max) = patch_of(LEFT);
    let plain = frame.patch("plain slab", min, max);
    let (min, max) = patch_of(RIGHT);
    let figured = frame.patch("textured slab", min, max);
    println!("\n{what}:\n  {sky}\n  {plain}\n  {figured}");
    let errors = studio.pipeline_errors();
    assert!(
        errors.is_empty(),
        "{what}: pipelines failed:\n{}",
        errors.join("\n")
    );
    assert!(
        !is_magenta(figured.mean),
        "{what}: the textured slab is the missing-shader magenta: {figured}"
    );

    assert!(
        sky.clear > 0.99,
        "the band above the slabs is not the clear colour, so the camera is not \
         framing what this file thinks it is: {sky}"
    );
    for patch in [&plain, &figured] {
        assert!(
            patch.clear < 0.01,
            "nothing was drawn over {}: {patch}",
            patch.what
        );
        assert!(
            patch.peak() > MIN_LIT,
            "{} drew something too dark to be a lit surface: {patch}",
            patch.what
        );
    }
    assert!(
        plain.mean[0] > PLAIN_RATIO * plain.mean[1] && plain.mean[0] > PLAIN_RATIO * plain.mean[2],
        "the plain slab is not its own base colour, so the wrong material was put on it: {plain}"
    );
    assert!(
        figured.figure > MIN_FIGURE,
        "the textured slab is flat, so its maps never reached the frame and what drew \
         was the definition's constants: {figured}"
    );
    assert!(
        plain.figure < MIN_FIGURE / 4.0,
        "the plain slab varies, so `figure` is measuring something other than the \
         surface and the assertion above proves nothing: {plain}"
    );
}

// --------------------------------------------------------------------------
// Anti-tiling: the featureless crate's own shader, on every camera
// --------------------------------------------------------------------------

/// The brick slab drawn with anti-tiling on `rig`, masked or not, through the
/// same assertions as the plain baked files.
///
/// What this holds up is `anti_tiling.wesl` meeting a driver in each pipeline
/// it has an entry for: the colour pass on every camera, the prepass fragment
/// that writes a normal and a motion vector, and, masked, the cut-out in the
/// prepass with and without a colour target. A deferred camera draws the
/// material forward, which is the one path it takes there. The brick's alpha
/// is one everywhere, so a masked slab must still be solid: a hole would be
/// the prepass and the colour pass reading different texels.
fn anti_tiled_slabs(what: &str, rig: Rig, masked: bool) {
    let mut library = library();
    let brick = library
        .materials
        .get_mut("test:brick")
        .expect("the studio library has its brick");
    brick.anti_tiling = Some(ashlar::AntiTiling {
        rotate: true,
        ..ashlar::AntiTiling::default()
    });
    if masked {
        brick.alpha = ashlar::Alpha::Mask { cutoff: 0.5 };
    }
    let mut studio = Studio::open(rig);
    studio
        .app
        .add_plugins(ashlar_bevy::anti_tiling::AntiTilingPlugin);
    drawn_slabs(what, &mut studio, false, library);
    let world = studio.app.world();
    assert_eq!(
        world
            .resource::<Assets<ashlar_bevy::anti_tiling::AntiTilingMaterial>>()
            .len(),
        1,
        "{what}: the brick is drawn as the anti-tiled material"
    );
}

/// The shader lights the windows `WindowLights::glazing` says, cell for cell.
///
/// The right slab glows in four colours by a window pattern three cells by
/// three over its face, and each cell's middle is held to the colour the
/// hash on the CPU picks for its row and column: black, red, green or blue. A
/// game lights its near levels by that function and its far level by the
/// shader, so the two must agree to the bit, and a cell that disagrees is a
/// window that changes as the hand-over passes. The face's UVs are offset so
/// its cells are rows -3 to -1 and columns -1 to 1: a row that is dark end to
/// end, negative rows and a negative column, which GLSL ES leaves an integer
/// remainder undefined for.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn the_shader_lights_the_windows_the_cpu_picks() {
    let what = "window lights";
    let lights = ashlar::WindowLights {
        cells: [1, 1],
        classes: 3,
        glazings: [[0.0; 3], [4.0, 0.0, 0.0], [0.0, 4.0, 0.0], [0.0, 0.0, 4.0]],
        weights: [0.25; 4],
        dark_rows: 0.2,
        // A seed whose nine cells, at the offset below, wear all four
        // glazings and hold one dark row.
        seed: 1,
        depth: 0.0,
        fins: [0.0, 0.0],
        blade: 0.0,
    };
    let offset = [-1_i32, -3_i32];
    let mut library = library();
    library.materials.insert(
        "test:brick".to_owned(),
        MaterialDefinition {
            base_color: [0.0; 3],
            roughness: 1.0,
            emissive: [1.0; 3],
            tile_metres: [0.6, 0.6],
            #[expect(clippy::cast_precision_loss, reason = "a small whole offset")]
            uv_offset: offset.map(|cells| cells as f32),
            window_lights: Some(lights),
            ..MaterialDefinition::default()
        },
    );
    let mut studio = Studio::open(Rig::plain());
    studio
        .app
        .add_plugins(ashlar_bevy::anti_tiling::AntiTilingPlugin)
        .insert_resource(Shell {
            meshed: mesh_building(
                &building(false).expect("the studio is a valid building"),
                &ManifoldMesher::default(),
            )
            .expect("the studio meshes"),
            library,
        })
        .add_systems(Startup, spawn);
    let frame = studio.draw();
    let errors = studio.pipeline_errors();
    assert!(
        errors.is_empty(),
        "{what}: pipelines failed:\n{}",
        errors.join("\n")
    );
    let (min, _) = face_of(RIGHT);
    let mut checked = 0;
    for row in 0..3_i32 {
        for column in 0..3_i32 {
            #[expect(clippy::cast_precision_loss, reason = "a cell index under three")]
            let centre = [
                min[0] + 0.3 + 0.6 * column as f32,
                min[1] + 0.3 + 0.6 * row as f32,
            ];
            let patch = frame.patch(
                &format!("cell {column}, {row}"),
                [centre[0] - 0.1, centre[1] - 0.1],
                [centre[0] + 0.1, centre[1] + 0.1],
            );
            let glazing = lights.glazing(row + offset[1], column + offset[0]);
            println!("  glazing {glazing}: {patch}");
            if glazing == 0 {
                assert!(patch.peak() < 0.1, "{what}: a dark window glows: {patch}");
            } else {
                let lane = glazing - 1;
                let others = (0..3)
                    .filter(|&other| other != lane)
                    .map(|other| patch.mean[other]);
                for other in others {
                    assert!(
                        patch.mean[lane] > 4.0 * other + 0.05,
                        "{what}: glazing {glazing} is not the colour drawn: {patch}"
                    );
                }
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 9);
    let worn: std::collections::BTreeSet<usize> = (0..3)
        .flat_map(|row| {
            (0..3).map(move |column| lights.glazing(row + offset[1], column + offset[0]))
        })
        .collect();
    assert_eq!(worn.len(), 4, "the case exercises every glazing");
    assert!(
        (0..3).any(|row| lights.dark_row(row + offset[1])),
        "the case holds a dark row"
    );
}

#[test]
#[ignore = "needs a GPU: `just draw`"]
fn an_anti_tiled_material_reaches_the_frame() {
    anti_tiled_slabs("anti-tiled", Rig::plain(), false);
}

#[test]
#[ignore = "needs a GPU: `just draw`"]
fn an_anti_tiled_mask_reaches_the_frame_through_a_depth_prepass() {
    anti_tiled_slabs("anti-tiled, masked, depth prepass", Rig::depth(), true);
}

#[test]
#[ignore = "needs a GPU: `just draw`"]
fn an_anti_tiled_mask_reaches_the_frame_through_a_normal_prepass() {
    anti_tiled_slabs("anti-tiled, masked, normal prepass", Rig::prepass(), true);
}

#[test]
#[ignore = "needs a GPU: `just draw`"]
fn an_anti_tiled_material_reaches_the_frame_under_motion_vectors() {
    anti_tiled_slabs("anti-tiled, motion vectors", Rig::motion(), false);
}

#[test]
#[ignore = "needs a GPU: `just draw`"]
fn an_anti_tiled_material_draws_forward_on_a_deferred_camera() {
    anti_tiled_slabs("anti-tiled, deferred camera", Rig::deferred(), false);
}

/// The studio's library with every lobe but glass on its brick: a clearcoat
/// and anisotropy, which Bevy lights, and a sheen and a wrap scatter, which
/// the surface shader does.
fn lobed_library() -> MaterialLibrary {
    let mut library = library();
    let brick = library.materials.get_mut("test:brick").unwrap();
    brick.clearcoat = Some(ashlar::ClearcoatProfile {
        strength: 0.85,
        roughness: 0.08,
    });
    brick.anisotropy = Some(ashlar::AnisotropyProfile {
        strength: 0.72,
        rotation: 0.45,
    });
    brick.sheen = Some(ashlar::SheenProfile {
        color: [0.32, 0.24, 0.12],
        roughness: 0.48,
    });
    brick.subsurface = Some(ashlar::SubsurfaceProfile::default());
    library
}

/// The studio's library with its brick made stained glass.
fn stained_library() -> MaterialLibrary {
    let mut library = library();
    let glass = library.materials.get_mut("test:brick").unwrap();
    glass.base_color = [0.92, 0.16, 0.12];
    glass.roughness = 0.08;
    glass.stained_glass = Some(ashlar::StainedGlassProfile {
        transmission: 0.84,
        thickness: 0.65,
        ior: 1.52,
        glow: 0.45,
    });
    library
}

/// The slab in [`lobed_library`], drawn on `rig`.
fn lobed_slabs(what: &str, rig: Rig) {
    let mut studio = Studio::open(rig);
    studio
        .app
        .add_plugins(ashlar_bevy::anti_tiling::AntiTilingPlugin);
    drawn_slabs(what, &mut studio, false, lobed_library());
}

/// The slab in [`stained_library`], drawn on `rig` with a white sheet behind
/// it.
///
/// A pane makes no light of its own, so before the clear colour alone it is
/// dark. With the sheet behind it the pane is drawn in Bevy's transmissive
/// pass and shows the sheet through the brick set's colours, lit and
/// figured.
fn stained_slabs(what: &str, rig: Rig) {
    let mut studio = Studio::open(rig);
    studio
        .app
        .add_plugins(ashlar_bevy::anti_tiling::AntiTilingPlugin)
        .add_systems(Startup, white_sheet_behind_the_right_slab);
    drawn_slabs(what, &mut studio, false, stained_library());
}

#[test]
#[ignore = "needs a GPU: `just draw`"]
fn multi_lobe_clearcoat_anisotropy_and_sheen_reach_the_frame_through_prepasses() {
    for (label, rig) in [
        ("multi-lobe, plain", Rig::plain()),
        ("multi-lobe, depth prepass", Rig::depth()),
        ("multi-lobe, normal prepass", Rig::prepass()),
    ] {
        lobed_slabs(label, rig);
    }
}

/// An unlit white sheet a metre behind the right slab: something for a pane
/// to show.
fn white_sheet_behind_the_right_slab(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let [width, height, depth] = slab();
    commands.spawn((
        Mesh3d(meshes.add(Rectangle::new(width, height))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            ..default()
        })),
        Transform::from_xyz(RIGHT + width / 2.0, 0.0, -depth - 1.0),
    ));
}

#[test]
#[ignore = "needs a GPU: `just draw`"]
fn stained_glass_transmission_reaches_the_frame_without_pipeline_errors() {
    for (label, rig) in [
        ("stained-glass, plain", Rig::plain()),
        ("stained-glass, normal prepass", Rig::prepass()),
    ] {
        stained_slabs(label, rig);
    }
}

/// Every lobe on a device held to the browser floor, with an environment map
/// on the camera.
///
/// Bevy's clearcoat and anisotropy bind no texture, the sheen reads the
/// environment map the view already holds, and a stained pane reads the
/// frame behind it, which the view holds too. So the fragment stage samples
/// what it sampled without them, and a device at the floor draws them.
/// `tests/webgpu_limits.rs` holds the count; this is the draw.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn the_lobes_draw_on_a_device_held_to_the_browser_floor() {
    lobed_slabs("multi-lobe, the browser floor", Rig::browser());
    stained_slabs("stained-glass, the browser floor", Rig::browser());
    // The web demo's camera: HDR and a depth prepass.
    lobed_slabs("multi-lobe, the web demo's camera", Rig::web_demo());
    stained_slabs("stained-glass, the web demo's camera", Rig::web_demo());
    // Bevy's default camera, multisampled, so the pane reads a float frame
    // that was resolved for it.
    lobed_slabs("multi-lobe, a multisampled camera", Rig::msaa());
    stained_slabs("stained-glass, a multisampled camera", Rig::msaa());
}

// --------------------------------------------------------------------------
// What the surface shader computes, read off the frame
// --------------------------------------------------------------------------

/// A flat face where a slab's front stands: Bevy's rectangle, with the
/// tangents a normal map is read in.
fn face_mesh() -> Mesh {
    let [width, height, _] = slab();
    let mut mesh = Mesh::from(Rectangle::new(width, height));
    mesh.generate_tangents()
        .expect("a rectangle carries what tangents are made from");
    mesh
}

/// The two surface materials a case made by hand, one per face.
#[derive(Resource)]
struct Faces {
    left: ashlar_bevy::anti_tiling::AntiTilingMaterial,
    right: ashlar_bevy::anti_tiling::AntiTilingMaterial,
}

/// Where the key light stands in a case that moves it: the direction to it.
#[derive(Resource, Clone, Copy)]
struct KeyFrom(Vec3);

/// What a case changes about the studio around its two faces.
///
/// The default changes nothing: the key at [`KEY_LUX`], the faces square on
/// the camera, nothing behind them and no lamp.
#[derive(Resource, Clone, Copy, Default)]
struct Staging {
    /// The key light's illuminance, where it is not [`KEY_LUX`].
    key_lux: Option<f32>,
    /// A lamp [`LAMP_HEIGHT`] in front of the centre of each face: the one
    /// place a face mirrors a lamp into an orthographic camera, so each face
    /// shows its own highlight whole.
    lamps: Option<Lamps>,
    /// How far the faces are tipped back about their horizontal axis, in
    /// radians, so the camera sees them at a slant.
    tilt: f32,
    /// An unlit sheet of this colour a metre behind the right face.
    backdrop: Option<Color>,
    /// The right face turned about its vertical axis to show the camera its
    /// back.
    right_from_behind: bool,
    /// The key casts shadows, and the faces receive them on the light that
    /// comes through them. The lamps cast them too.
    shadows: bool,
    /// A sheet this many metres in front of both faces that the key sees and
    /// the camera does not: it shadows the faces without hiding them.
    occluder: Option<f32>,
    /// The key casts contact shadows, on a camera that marches them
    /// ([`Rig::contact`]).
    contact_shadows: bool,
    /// The faces as cooked meshes, in the 32-byte layout a cooked building
    /// draws with, with this sky visibility baked into every vertex of the
    /// left and the right face: 0 is a room the sky never reaches, 255 open
    /// sky. `None` draws Bevy's rectangle, which carries no bake at all.
    cooked_sky: Option<[u8; 2]>,
    /// How far behind their usual plane the faces stand, in metres. The
    /// camera is orthographic, so they stay the same size in the frame.
    depth: f32,
}

/// A face as a cooked mesh: the compact layout (position, UV, the packed
/// normal and tangent, the packed surface signals) with `sky` as every
/// vertex's sky visibility, full local occlusion and no curvature, wind or
/// cut.
fn cooked_face_mesh(sky: u8) -> Mesh {
    use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
    let [width, height, _] = slab();
    let (x, y) = (width / 2.0, height / 2.0);
    // The normal +Z and the tangent +X, octahedrally packed: (0, 0) and
    // (1, 0), as `Snorm16x4`.
    let frame = [0_i16, 0, i16::MAX, 0];
    Mesh::new(
        PrimitiveTopology::TriangleList,
        bevy::asset::RenderAssetUsages::default(),
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![[-x, -y, 0.0], [x, -y, 0.0], [x, y, 0.0], [-x, y, 0.0]],
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_UV_0,
        vec![[0.0_f32, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
    )
    .with_inserted_attribute(
        ashlar_bevy::ATTRIBUTE_ASHLAR_FRAME,
        VertexAttributeValues::Snorm16x4(vec![frame; 4]),
    )
    .with_inserted_attribute(
        ashlar_bevy::ATTRIBUTE_ASHLAR_SURFACE,
        VertexAttributeValues::Unorm8x4(vec![[255, sky, 128, 0]; 4]),
    )
    .with_inserted_indices(Indices::U16(vec![0, 1, 2, 0, 2, 3]))
}

/// The lamp a case hangs before each face, by its lumens.
#[derive(Clone, Copy)]
enum Lamps {
    /// A point light.
    Point(f32),
    /// A spot light aimed square at its face.
    Spot(f32),
}

/// The render layer of what only the key light sees.
const UNSEEN: usize = 1;

/// How far in front of a face its lamp hangs, in metres.
const LAMP_HEIGHT: f32 = 1.5;

/// The lumens of a lamp that puts `lux` on the face under it.
fn lamp_lumens(lux: f32) -> f32 {
    // A point light of `lm` lumens is `lm / 4 pi` candela, and candela over
    // the distance squared is lux.
    lux * LAMP_HEIGHT * LAMP_HEIGHT * 4.0 * std::f32::consts::PI
}

/// Put [`Faces`] where the slabs stand and the key light where [`KeyFrom`]
/// says, staged as [`Staging`] says.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
#[expect(
    clippy::too_many_arguments,
    reason = "two faces, their two asset stores, the light and what stages them"
)]
fn spawn_faces(
    mut commands: Commands,
    faces: Res<Faces>,
    key: Res<KeyFrom>,
    staging: Res<Staging>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ashlar_bevy::anti_tiling::AntiTilingMaterial>>,
    mut plain: ResMut<Assets<StandardMaterial>>,
    mut lights: Query<(Entity, &mut Transform, &mut DirectionalLight)>,
) {
    let mesh = meshes.add(face_mesh());
    let [width, _, _] = slab();
    for (index, (left, material)) in [(LEFT, &faces.left), (RIGHT, &faces.right)]
        .into_iter()
        .enumerate()
    {
        let centre = Vec3::new(left + width / 2.0, 0.0, -staging.depth);
        let turn = if staging.right_from_behind && left == RIGHT {
            std::f32::consts::PI
        } else {
            0.0
        };
        let face = match staging.cooked_sky {
            Some(sky) => meshes.add(cooked_face_mesh(sky[index])),
            None => mesh.clone(),
        };
        commands.spawn((
            Mesh3d(face),
            MeshMaterial3d(materials.add(material.clone())),
            Transform::from_translation(centre)
                .with_rotation(Quat::from_rotation_y(turn) * Quat::from_rotation_x(-staging.tilt)),
        ));
        let above = Transform::from_translation(centre + Vec3::Z * LAMP_HEIGHT);
        match staging.lamps {
            Some(Lamps::Point(intensity)) => {
                commands.spawn((
                    PointLight {
                        intensity,
                        range: 20.0,
                        shadow_maps_enabled: staging.shadows,
                        ..default()
                    },
                    above,
                ));
            }
            Some(Lamps::Spot(intensity)) => {
                commands.spawn((
                    SpotLight {
                        intensity,
                        range: 20.0,
                        shadow_maps_enabled: staging.shadows,
                        outer_angle: 0.9,
                        inner_angle: 0.8,
                        ..default()
                    },
                    above.looking_at(centre, Vec3::Y),
                ));
            }
            None => {}
        }
    }
    if let Some(before) = staging.occluder {
        // Wide enough to shadow both faces whole from a key square on them.
        commands.spawn((
            Mesh3d(meshes.add(Rectangle::new(2.0 * VIEW, 2.0 * VIEW))),
            MeshMaterial3d(plain.add(StandardMaterial::default())),
            Transform::from_xyz(0.0, 0.0, before),
            bevy::camera::visibility::RenderLayers::layer(UNSEEN),
        ));
    }
    if let Some(base_color) = staging.backdrop {
        commands.spawn((
            Mesh3d(mesh),
            MeshMaterial3d(plain.add(StandardMaterial {
                base_color,
                unlit: true,
                ..default()
            })),
            Transform::from_xyz(RIGHT + width / 2.0, 0.0, -1.0),
        ));
    }
    for (key_light, mut transform, mut light) in &mut lights {
        *transform = Transform::from_translation(key.0 * 8.0).looking_at(Vec3::ZERO, Vec3::Y);
        if let Some(lux) = staging.key_lux {
            light.illuminance = lux;
        }
        light.shadow_maps_enabled = staging.shadows;
        light.contact_shadows_enabled = staging.contact_shadows;
        if staging.occluder.is_some() {
            commands
                .entity(key_light)
                .insert(bevy::camera::visibility::RenderLayers::from_layers(&[
                    0, UNSEEN,
                ]));
        }
    }
}

/// Draw `faces` in `studio`, lit from `key`, and hand back the frame.
fn draw_faces(what: &str, studio: &mut Studio, faces: Faces, key: Vec3) -> Frame {
    draw_staged(what, studio, faces, key, Staging::default())
}

/// [`draw_faces`], in a studio staged as `staging` says.
fn draw_staged(
    what: &str,
    studio: &mut Studio,
    faces: Faces,
    key: Vec3,
    staging: Staging,
) -> Frame {
    studio
        .app
        .add_plugins(ashlar_bevy::anti_tiling::AntiTilingPlugin)
        .insert_resource(faces)
        .insert_resource(KeyFrom(key))
        .insert_resource(staging)
        .add_systems(PostStartup, spawn_faces);
    let frame = studio.draw();
    let errors = studio.pipeline_errors();
    assert!(
        errors.is_empty(),
        "{what}: pipelines failed:\n{}",
        errors.join("\n")
    );
    frame
}

/// Texels to a side of the relief maps.
const RELIEF: u16 = 64;

/// How steep the relief's normal map is: its slope a unit of height gradient.
const RELIEF_DEPTH: f32 = 0.1;

/// A height field that repeats once a tile, and its gradient in `(u, v)`.
///
/// Three waves at three angles, so that the field turned a quarter is a
/// different picture and a normal turned the wrong way is a wrong one.
fn relief(u: f32, v: f32) -> (f32, Vec2) {
    use std::f32::consts::TAU;
    let (along, skew, cross) = (TAU * u, TAU * (u + 2.0 * v), TAU * (3.0 * u - v));
    let height = 0.5 + 0.17 * along.sin() + 0.13 * skew.sin() + 0.08 * cross.cos();
    let slope = Vec2::new(
        TAU * (0.17 * along.cos() + 0.13 * skew.cos() - 0.24 * cross.sin()),
        TAU * (0.26 * skew.cos() + 0.08 * cross.sin()),
    );
    (height, slope)
}

/// [`relief`] as a height image and the normal map of the same surface.
///
/// The normal is in the convention Bevy reads: red along `u`, green *up* the
/// image, which is against `v`. A surface rising along `u` leans its normal
/// back against `u`; one rising down the image leans it up the image.
fn relief_maps() -> (Image, Image) {
    use bevy::{
        asset::RenderAssetUsages,
        image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
        render::render_resource::{Extent3d, TextureDimension},
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped into 0..=255 before it is cast"
    )]
    let code = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    let texels = usize::from(RELIEF) * usize::from(RELIEF);
    let mut heights = Vec::with_capacity(texels * 4);
    let mut normals = Vec::with_capacity(texels * 4);
    for y in 0..RELIEF {
        for x in 0..RELIEF {
            let (height, slope) = relief(
                (f32::from(x) + 0.5) / f32::from(RELIEF),
                (f32::from(y) + 0.5) / f32::from(RELIEF),
            );
            heights.extend([code(height), code(height), code(height), 255]);
            let normal =
                Vec3::new(-RELIEF_DEPTH * slope.x, RELIEF_DEPTH * slope.y, 1.0).normalize();
            normals.extend(normal.to_array().map(|lane| code(lane * 0.5 + 0.5)));
            normals.push(255);
        }
    }
    let image = |data: Vec<u8>| {
        let mut image = Image::new(
            Extent3d {
                width: u32::from(RELIEF),
                height: u32::from(RELIEF),
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            data,
            TextureFormat::Rgba8Unorm,
            RenderAssetUsages::default(),
        );
        image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            mag_filter: ImageFilterMode::Linear,
            min_filter: ImageFilterMode::Linear,
            ..default()
        });
        image
    };
    (image(heights), image(normals))
}

/// How the shading of the lit face follows the relief shown on the other.
///
/// The two faces carry the same UVs, so the lattice cuts both the same way and
/// a pixel of one is the same texels as the pixel a slab's pitch along on the
/// other. The left face shows the height it reads, unlit. The right is lit from
/// up and to the right through the normal map. Where the left's height rises
/// toward the light the right must be darker, because that slope faces away:
/// the number is the correlation of the two, and a normal map that agrees
/// with its height field makes it strongly negative.
fn relief_agreement(rotate: bool) -> f32 {
    let what = if rotate {
        "relief, quarter turns"
    } else {
        "relief, no turns"
    };
    let mut studio = Studio::open(Rig::plain());
    let (height, normal) = {
        let (height, normal) = relief_maps();
        let mut images = studio.app.world_mut().resource_mut::<Assets<Image>>();
        (images.add(height), images.add(normal))
    };
    let settings = ashlar::AntiTiling {
        rotate,
        cells_per_repeat: 3.0,
        macro_strength: 0.0,
        ..ashlar::AntiTiling::default()
    };
    // Two repeats a face, and square, which is what lets a read turn.
    let uv_transform = bevy::math::Affine2::from_scale(Vec2::splat(2.0));
    let faces = Faces {
        left: ashlar_bevy::anti_tiling::anti_tile(
            StandardMaterial {
                base_color_texture: Some(height),
                unlit: true,
                uv_transform,
                ..default()
            },
            &settings,
        ),
        right: ashlar_bevy::anti_tiling::anti_tile(
            StandardMaterial {
                normal_map_texture: Some(normal),
                perceptual_roughness: 1.0,
                uv_transform,
                ..default()
            },
            &settings,
        ),
    };
    let frame = draw_faces(
        what,
        &mut studio,
        faces,
        Vec3::new(1.0, 1.0, 1.2).normalize(),
    );

    let (min, max) = patch_of(LEFT);
    let [x0, y0, x1, y1] = pixels_of(min, max);
    let (min, max) = patch_of(RIGHT);
    let pitch = pixels_of(min, max)[0] - x0;
    let height = |x: u32, y: u32| linear_of(frame.pixels[(y * SIDE + x) as usize][0]);
    let mut pairs = Vec::new();
    // Three pixels either way: the frame holds eight bits a lane, and the
    // height's step from one pixel to the next is only a few of its codes.
    let reach = 3;
    for y in y0 + reach..y1 - reach {
        for x in x0 + reach..x1 - reach {
            // Rising to the right and up the frame, which is toward the light.
            let rise = height(x + reach, y) - height(x - reach, y) + height(x, y - reach)
                - height(x, y + reach);
            let lit = frame.pixels[(y * SIDE + x + pitch) as usize];
            let shade = luma([linear_of(lit[0]), linear_of(lit[1]), linear_of(lit[2])]);
            pairs.push((rise, shade));
        }
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "a pixel count below the frame's own, which f32 holds exactly"
    )]
    let count = pairs.len() as f32;
    let mean = pairs
        .iter()
        .fold((0.0, 0.0), |sum, pair| (sum.0 + pair.0, sum.1 + pair.1));
    let mean = (mean.0 / count, mean.1 / count);
    let (mut cross, mut rises, mut shades) = (0.0_f32, 0.0_f32, 0.0_f32);
    for (rise, shade) in pairs {
        cross += (rise - mean.0) * (shade - mean.1);
        rises += (rise - mean.0).powi(2);
        shades += (shade - mean.1).powi(2);
    }
    let agreement = cross / (rises * shades).sqrt().max(1e-9);
    println!("  {what}: shading against rise {agreement:.3}");
    agreement
}

/// A read the lattice turns a quarter must turn its normal the same way.
///
/// With turns off the lattice only shifts each read, and the shading follows
/// the relief: that is the control, and it also says the fixture's normal map
/// is in the convention the shader reads. With turns on, half the lattice
/// reads the maps a quarter or three quarters round. If their normals are
/// turned back the wrong way the slope there comes out negated, bumps shade as
/// dents, and the agreement over the whole face falls toward nothing.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn a_turned_read_turns_its_normal_with_it() {
    let straight = relief_agreement(false);
    let turned = relief_agreement(true);
    assert!(
        straight < -0.5,
        "the control does not shade its own relief, so the fixture is wrong: {straight:.3}"
    );
    assert!(
        turned < 0.75 * straight,
        "turned reads do not shade the relief they show: {turned:.3} against {straight:.3} unturned"
    );
}

/// A sheet drawn from both sides is not thereby a leaf.
///
/// Two faces of one grey, semi-gloss material, lit straight down the view so
/// each returns its whole highlight to the camera; the right one is
/// double-sided. A leaf is shaded matte, with its roughness lifted and its
/// reflectance pulled down, and a double-sided window, banner or fence that
/// took that treatment by accident would lose two thirds of this patch.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn a_double_sided_surface_keeps_its_highlight() {
    let face = |double_sided: bool| {
        let definition = MaterialDefinition {
            roughness: 0.4,
            double_sided,
            ..MaterialDefinition::default()
        };
        ashlar_bevy::anti_tiling::ashlar_surface_for(
            StandardMaterial {
                base_color: Color::linear_rgb(0.2, 0.2, 0.2),
                perceptual_roughness: 0.4,
                double_sided,
                cull_mode: (!double_sided).then_some(bevy::render::render_resource::Face::Back),
                ..default()
            },
            &definition,
        )
    };
    let what = "double-sided highlight";
    let mut studio = Studio::open(Rig::plain());
    let faces = Faces {
        left: face(false),
        right: face(true),
    };
    let frame = draw_faces(what, &mut studio, faces, Vec3::Z);
    let (min, max) = patch_of(LEFT);
    let one = frame.patch("one-sided", min, max);
    let (min, max) = patch_of(RIGHT);
    let two = frame.patch("two-sided", min, max);
    println!("\n{what}:\n  {one}\n  {two}");
    assert!(
        one.peak() > MIN_LIT && one.peak() < 0.9,
        "the one-sided face is unlit or clipped, so the comparison says nothing: {one}"
    );
    let ratio = two.mean[1] / one.mean[1];
    assert!(
        (0.95..=1.05).contains(&ratio),
        "a double-sided face lost its highlight ({ratio:.3} of the one-sided face's): \
         {two} against {one}"
    );
}

/// Stained glass in a scene with no light in it is dark.
///
/// A pane passes on what is behind it and what lights it, and adds nothing
/// of its own: with the key light at nothing, no ambient and no environment
/// map, what is left in the patch is the clear colour behind the pane, tinted
/// by it.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn stained_glass_goes_dark_when_the_scene_does() {
    let what = "stained glass, unlit scene";
    let mut library = library();
    let glass = library.materials.get_mut("test:brick").unwrap();
    glass.base_color = [0.92, 0.16, 0.12];
    glass.roughness = 0.08;
    glass.stained_glass = Some(ashlar::StainedGlassProfile {
        transmission: 0.84,
        thickness: 0.65,
        ior: 1.52,
        glow: 0.45,
    });
    let mut studio = Studio::open(Rig::plain());
    studio
        .app
        .insert_resource(GlobalAmbientLight {
            brightness: 0.0,
            ..default()
        })
        .add_plugins(ashlar_bevy::anti_tiling::AntiTilingPlugin)
        .insert_resource(Shell {
            meshed: mesh_building(
                &building(false).expect("the studio is a valid building"),
                &ManifoldMesher::default(),
            )
            .expect("the studio meshes"),
            library,
        })
        .add_systems(Startup, spawn)
        .add_systems(PostStartup, |mut lights: Query<&mut DirectionalLight>| {
            for mut light in &mut lights {
                light.illuminance = 0.0;
            }
        });
    let frame = studio.draw();
    let errors = studio.pipeline_errors();
    assert!(
        errors.is_empty(),
        "{what}: pipelines failed:\n{}",
        errors.join("\n")
    );
    let (min, max) = patch_of(RIGHT);
    let pane = frame.patch("unlit pane", min, max);
    println!("\n{what}:\n  {pane}");
    let clear = CLEAR_CODES.map(linear_of).into_iter().fold(0.0, f32::max);
    assert!(
        pane.peak() < 2.0 * clear,
        "{what}: the pane glows with nothing lighting it: {pane}"
    );
}

// --------------------------------------------------------------------------
// The lobes: Bevy's own, and the two the shader keeps
// --------------------------------------------------------------------------

/// A plain surface material with `definition`'s lobes on it.
fn lobed(
    base: StandardMaterial,
    definition: &MaterialDefinition,
) -> ashlar_bevy::anti_tiling::AntiTilingMaterial {
    ashlar_bevy::anti_tiling::ashlar_surface_for(base, definition)
}

/// The brightest pixel of a box of the frame, as linear luminance.
fn brightest(frame: &Frame, min: [f32; 2], max: [f32; 2]) -> f32 {
    let [x0, y0, x1, y1] = pixels_of(min, max);
    let mut peak = 0.0_f32;
    for y in y0..y1 {
        for x in x0..x1 {
            let texel = frame.pixels[(y * SIDE + x) as usize];
            peak = peak.max(luma([
                linear_of(texel[0]),
                linear_of(texel[1]),
                linear_of(texel[2]),
            ]));
        }
    }
    peak
}

/// How much wider than tall the highlight in a box of the frame is: the
/// spread of its light across the frame over the spread up it.
///
/// Each pixel weighs in by its luminance above the box's dimmest, squared, so
/// the measure is of the highlight and not of the surface it sits on. One is
/// a round highlight.
fn highlight_stretch(frame: &Frame, min: [f32; 2], max: [f32; 2]) -> f32 {
    let [x0, y0, x1, y1] = pixels_of(min, max);
    let mut pixels = Vec::new();
    for y in y0..y1 {
        for x in x0..x1 {
            let texel = frame.pixels[(y * SIDE + x) as usize];
            let light = luma([
                linear_of(texel[0]),
                linear_of(texel[1]),
                linear_of(texel[2]),
            ]);
            #[expect(
                clippy::cast_precision_loss,
                reason = "pixel coordinates inside a 256-pixel frame"
            )]
            pixels.push((x as f32, y as f32, light));
        }
    }
    let floor = pixels.iter().map(|pixel| pixel.2).fold(f32::MAX, f32::min);
    let weigh = |light: f32| (light - floor).powi(2);
    let total: f32 = pixels.iter().map(|pixel| weigh(pixel.2)).sum();
    assert!(total > 0.0, "the box holds no highlight to measure");
    let centre = pixels.iter().fold((0.0, 0.0), |sum, pixel| {
        (
            sum.0 + pixel.0 * weigh(pixel.2),
            sum.1 + pixel.1 * weigh(pixel.2),
        )
    });
    let centre = (centre.0 / total, centre.1 / total);
    let spread = pixels.iter().fold((0.0, 0.0), |sum, pixel| {
        (
            sum.0 + (pixel.0 - centre.0).powi(2) * weigh(pixel.2),
            sum.1 + (pixel.1 - centre.1).powi(2) * weigh(pixel.2),
        )
    });
    (spread.0 / spread.1.max(1e-9)).sqrt()
}

/// A studio with no light in it but what a case stages: no ambient, and the
/// key at nothing unless the staging says otherwise.
fn dark_studio() -> Studio {
    let mut studio = Studio::open(Rig::plain());
    studio.app.insert_resource(GlobalAmbientLight {
        brightness: 0.0,
        ..default()
    });
    studio
}

/// A clearcoat is lit by a lamp, not only by the sun.
///
/// Two black, matte faces, each under a point light of its own and nothing
/// else in the scene; the right one is lacquered. The coat is Bevy's, so a
/// point light draws its highlight as a directional one would. A coat the
/// shader added for directional lights alone leaves both faces black here.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn a_clearcoat_shows_a_lamp() {
    let what = "clearcoat under a point light";
    let face = |clearcoat: Option<ashlar::ClearcoatProfile>| {
        lobed(
            StandardMaterial {
                base_color: Color::BLACK,
                perceptual_roughness: 1.0,
                ..default()
            },
            &MaterialDefinition {
                roughness: 1.0,
                clearcoat,
                ..MaterialDefinition::default()
            },
        )
    };
    let mut studio = dark_studio();
    let faces = Faces {
        left: face(None),
        right: face(Some(ashlar::ClearcoatProfile {
            strength: 1.0,
            roughness: 0.3,
        })),
    };
    let frame = draw_staged(
        what,
        &mut studio,
        faces,
        Vec3::Z,
        Staging {
            key_lux: Some(0.0),
            lamps: Some(Lamps::Point(lamp_lumens(1_000.0))),
            ..Staging::default()
        },
    );
    let (min, max) = patch_of(LEFT);
    let bare = brightest(&frame, min, max);
    let (min, max) = patch_of(RIGHT);
    let coated = brightest(&frame, min, max);
    println!("\n{what}:\n  bare peak {bare:.4}\n  coated peak {coated:.4}");
    assert!(
        coated > 0.1 && coated < 0.95,
        "{what}: the coat's highlight is missing or clipped: {coated:.4}"
    );
    assert!(
        coated > 8.0 * bare,
        "{what}: the lacquered face shows no more of the lamp than the bare one: \
         {coated:.4} against {bare:.4}"
    );
}

/// Anisotropy stretches a lamp's highlight along the tangent, and a negative
/// strength stretches it across.
///
/// Brushed metal faces, each under a point light of its own. The plain one
/// shows a round highlight. The profile says a positive strength stretches
/// the highlight along the tangent, which on these faces runs across the
/// frame, and a negative one along the bitangent, which runs up it.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn anisotropy_stretches_a_lamps_highlight_the_way_the_profile_says() {
    let face = |strength: Option<f32>| {
        lobed(
            StandardMaterial {
                base_color: Color::linear_rgb(0.6, 0.6, 0.6),
                perceptual_roughness: 0.35,
                metallic: 1.0,
                ..default()
            },
            &MaterialDefinition {
                roughness: 0.35,
                metallic: 1.0,
                anisotropy: strength.map(|strength| ashlar::AnisotropyProfile {
                    strength,
                    rotation: 0.0,
                }),
                ..MaterialDefinition::default()
            },
        )
    };
    let stretches = |what: &str, left: Option<f32>, right: Option<f32>| {
        let mut studio = dark_studio();
        let faces = Faces {
            left: face(left),
            right: face(right),
        };
        let frame = draw_staged(
            what,
            &mut studio,
            faces,
            Vec3::Z,
            Staging {
                key_lux: Some(0.0),
                lamps: Some(Lamps::Point(lamp_lumens(400.0))),
                ..Staging::default()
            },
        );
        let (min, max) = patch_of(LEFT);
        let left = highlight_stretch(&frame, min, max);
        let (min, max) = patch_of(RIGHT);
        let right = highlight_stretch(&frame, min, max);
        println!("\n{what}: stretch {left:.3} and {right:.3}");
        (left, right)
    };
    let (round, along) = stretches("anisotropy, none and along", None, Some(0.8));
    let (across, _) = stretches("anisotropy, across", Some(-0.8), None);
    assert!(
        (0.8..=1.25).contains(&round),
        "the plain face's highlight is not round, so the measure is off: {round:.3}"
    );
    assert!(
        along > 1.5 * round,
        "a positive anisotropy does not stretch the highlight along the tangent: {along:.3}"
    );
    assert!(
        across < round / 1.5,
        "a negative anisotropy does not stretch the highlight across the tangent: {across:.3}"
    );
}

/// Cloth in an evenly lit room is no brighter than the room, and a low sun
/// behind it picks out its sheen.
///
/// First the furnace: two white, matte faces seen at sixty degrees under
/// ambient light alone, the right one with a white sheen. The sheen returns
/// light, and the cloth under it is dimmed by as much, so the right face is
/// no brighter than the white one beside it, which is as bright as a matte
/// surface in that room gets. Then the lobe: two black faces at
/// the same slant under the key alone, low and in front, where only the
/// sheen has anything to return.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn sheen_returns_no_more_light_than_arrives_and_shows_at_a_slant() {
    const ROOM_LUX: f32 = 1_000.0;
    let tilt = 60.0_f32.to_radians();
    // The slanted face is half as tall in the frame as it stands.
    let slant = |left: f32| {
        let (min, max) = patch_of(left);
        ([min[0], -0.25], [max[0], 0.25])
    };
    let face = |base: f32, sheen: Option<[f32; 3]>| {
        lobed(
            StandardMaterial {
                base_color: Color::linear_rgb(base, base, base),
                perceptual_roughness: 1.0,
                ..default()
            },
            &MaterialDefinition {
                roughness: 1.0,
                sheen: sheen.map(|color| ashlar::SheenProfile {
                    color,
                    roughness: 0.5,
                }),
                ..MaterialDefinition::default()
            },
        )
    };

    let what = "sheen, furnace";
    let mut studio = Studio::open(Rig::plain());
    studio.app.insert_resource(GlobalAmbientLight {
        brightness: ROOM_LUX,
        ..default()
    });
    let frame = draw_staged(
        what,
        &mut studio,
        Faces {
            left: face(1.0, None),
            right: face(1.0, Some([1.0, 1.0, 1.0])),
        },
        Vec3::Z,
        Staging {
            key_lux: Some(0.0),
            tilt,
            ..Staging::default()
        },
    );
    let (min, max) = slant(LEFT);
    let matte = frame.patch("white, matte", min, max);
    let (min, max) = slant(RIGHT);
    let cloth = frame.patch("white, sheen", min, max);
    println!("\n{what}:\n  {matte}\n  {cloth}");
    assert!(
        matte.peak() > MIN_LIT && matte.peak() < 0.95,
        "{what}: the matte face is unlit or clipped: {matte}"
    );
    assert!(
        cloth.peak() <= 1.03 * matte.peak(),
        "{what}: cloth in an evenly lit room is brighter than the room: {cloth} against {matte}"
    );
    assert!(
        cloth.peak() >= 0.8 * matte.peak(),
        "{what}: the sheen took more light off the cloth than it gave back: {cloth} against {matte}"
    );

    let what = "sheen, low key";
    let mut studio = dark_studio();
    let frame = draw_staged(
        what,
        &mut studio,
        Faces {
            left: face(0.0, None),
            right: face(0.0, Some([1.0, 1.0, 1.0])),
        },
        // Below the camera's axis: it skims the tipped faces.
        Vec3::new(0.0, -0.3, 0.95).normalize(),
        Staging {
            tilt,
            ..Staging::default()
        },
    );
    let (min, max) = slant(LEFT);
    let matte = frame.patch("black, matte", min, max);
    let (min, max) = slant(RIGHT);
    let cloth = frame.patch("black, sheen", min, max);
    println!("\n{what}:\n  {matte}\n  {cloth}");
    assert!(
        cloth.peak() > MIN_LIT && cloth.peak() > 5.0 * matte.peak(),
        "{what}: the sheen returns nothing of a skimming light: {cloth} against {matte}"
    );
}

/// A lamp shows a cloth's sheen, as the sun does.
///
/// Faces tipped back sixty degrees under a lamp each and nothing else: no
/// key, no ambient light. What is under a sheen is dimmed by the share of
/// light the sheen sends back, whichever light it came from, so the sheen
/// has to be drawn for a lamp too, or cloth by lamplight is only darker than
/// the same cloth without it: a quarter darker at this slant, which is what
/// this case measured before the lobe was evaluated for the cluster's
/// lights. First white faces under point lights, the right one with a white
/// sheen: the cloth is at least as bright as the matte face. Then black
/// ones, where only the sheen returns anything. Then the same black faces
/// under spot lights that cast shadows, which is the other half of the
/// cluster's lights and the other shadow lookup.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn sheen_shows_under_a_lamp() {
    let tilt = 60.0_f32.to_radians();
    let slant = |left: f32| {
        let (min, max) = patch_of(left);
        ([min[0], -0.25], [max[0], 0.25])
    };
    let face = |base: f32, sheen: bool| {
        lobed(
            StandardMaterial {
                base_color: Color::linear_rgb(base, base, base),
                perceptual_roughness: 1.0,
                ..default()
            },
            &MaterialDefinition {
                roughness: 1.0,
                sheen: sheen.then_some(ashlar::SheenProfile {
                    color: [1.0, 1.0, 1.0],
                    roughness: 0.5,
                }),
                ..MaterialDefinition::default()
            },
        )
    };
    let lamplit = |what: &str, base: f32, spot_lamps: bool| {
        let mut studio = dark_studio();
        let frame = draw_staged(
            what,
            &mut studio,
            Faces {
                left: face(base, false),
                right: face(base, true),
            },
            Vec3::Z,
            Staging {
                key_lux: Some(0.0),
                lamps: Some(if spot_lamps {
                    Lamps::Spot(lamp_lumens(3_000.0))
                } else {
                    Lamps::Point(lamp_lumens(3_000.0))
                }),
                tilt,
                shadows: spot_lamps,
                ..Staging::default()
            },
        );
        let (min, max) = slant(LEFT);
        let matte = frame.patch("matte", min, max);
        let (min, max) = slant(RIGHT);
        let cloth = frame.patch("sheen", min, max);
        println!("\n{what}:\n  {matte}\n  {cloth}");
        (matte, cloth)
    };

    let (white, white_cloth) = lamplit("sheen under a point light, white", 1.0, false);
    assert!(
        white.peak() > MIN_LIT && white.peak() < 0.95,
        "the matte face is unlit or clipped: {white}"
    );
    assert!(
        white_cloth.mean[1] >= white.mean[1],
        "a lamp dims cloth and gives no sheen back: {white_cloth} against {white}"
    );
    assert!(
        white_cloth.mean[1] < 1.6 * white.mean[1],
        "the sheen under a lamp is out of all proportion: {white_cloth} against {white}"
    );

    let (black, point_cloth) = lamplit("sheen under a point light, black", 0.0, false);
    assert!(
        point_cloth.mean[1] > 0.25 * white.mean[1] && point_cloth.mean[1] > 5.0 * black.mean[1],
        "black cloth shows nothing of a lamp: {point_cloth} against {black}"
    );

    // Against what Bevy puts on the matte face under the same light, which
    // carries the spot's cone and its shadow lookup: the sheen follows both.
    let (spot_black, spot_cloth) =
        lamplit("sheen under a spot light with shadows, black", 0.0, true);
    let under_point = point_cloth.mean[1] / black.mean[1];
    let under_spot = spot_cloth.mean[1] / spot_black.mean[1];
    assert!(
        spot_cloth.mean[1] > MIN_LIT && (0.9..=1.1).contains(&(under_spot / under_point)),
        "a spot light shows the sheen at {under_spot:.2} times the matte face, a point light \
         at {under_point:.2}: {spot_cloth} against {spot_black}"
    );
}

/// Wrap scatter moves light toward the terminator and adds none.
///
/// Two light grey, matte faces under the key alone; the right one scatters
/// all of its diffuse light, wrapped half way round, with a tint whose red
/// is above one. Lit head on, the scattering face is dimmer in every lane by
/// the share the wrap carries off, a third at this wrap, and the tint makes
/// no lane brighter. Lit at a skim, it is brighter, and most in the tint's
/// strongest lane.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn wrap_scatter_dims_the_lit_side_and_lights_the_terminator() {
    let face = |subsurface: Option<ashlar::SubsurfaceProfile>| {
        lobed(
            StandardMaterial {
                base_color: Color::linear_rgb(0.8, 0.8, 0.8),
                perceptual_roughness: 1.0,
                ..default()
            },
            &MaterialDefinition {
                roughness: 1.0,
                subsurface,
                ..MaterialDefinition::default()
            },
        )
    };
    let lanes = |what: &str, key: Vec3, key_lux: f32| {
        let mut studio = dark_studio();
        let frame = draw_staged(
            what,
            &mut studio,
            Faces {
                left: face(None),
                right: face(Some(ashlar::SubsurfaceProfile {
                    color: [2.0, 1.0, 0.5],
                    strength: 1.0,
                    distortion: 0.5,
                    power: 4.0,
                })),
            },
            key,
            Staging {
                key_lux: Some(key_lux),
                ..Staging::default()
            },
        );
        let (min, max) = patch_of(LEFT);
        let plain = frame.patch("matte", min, max);
        let (min, max) = patch_of(RIGHT);
        let scattering = frame.patch("scattering", min, max);
        println!("\n{what}:\n  {plain}\n  {scattering}");
        assert!(
            plain.peak() > MIN_LIT && plain.peak() < 0.9,
            "{what}: the matte face is unlit or clipped: {plain}"
        );
        [0, 1, 2].map(|lane| scattering.mean[lane] / plain.mean[lane])
    };

    let head_on = lanes("wrap scatter, head on", Vec3::Z, KEY_LUX);
    // 1 / (1 + wrap) of Lambert's at the pole, for a wrap of a half.
    for (lane, ratio) in head_on.into_iter().enumerate() {
        assert!(
            (0.62..=0.71).contains(&ratio),
            "lit head on, lane {lane} of the scattering face is {ratio:.3} of the matte one's, \
             where the wrap leaves two thirds"
        );
    }

    // A fifth of the light's cosine left: brighter, so the key can be too.
    let skim = lanes(
        "wrap scatter, at a skim",
        Vec3::new(0.98, 0.0, 0.2).normalize(),
        3.0 * KEY_LUX,
    );
    assert!(
        skim[0] > 1.3,
        "lit at a skim the scattering face gains nothing in the tint's lane: {skim:?}"
    );
    assert!(
        skim[0] > skim[1] && skim[1] > skim[2] && skim[2] > 1.0,
        "the wrap is not tinted red over green over blue: {skim:?}"
    );
}

/// Wrap scatter takes nothing from a surface that something shadows.
///
/// Two grey faces in a room with some ambient light, the key square on them
/// and a sheet four centimetres in front that the camera does not see: both
/// faces are in its shadow. The right one scatters. What the wrap takes off
/// the lit side it takes under the shadow Bevy lit the surface with, and
/// here that is all of it, so the scattering face is as bright as the plain
/// one. Cut by the shadow eight centimetres nearer the light instead, which
/// is past the sheet and lit, it took a third of a key that never arrived.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn wrap_scatter_takes_nothing_from_a_shadowed_face() {
    let what = "wrap scatter under a near occluder";
    let face = |subsurface: Option<ashlar::SubsurfaceProfile>| {
        lobed(
            StandardMaterial {
                base_color: Color::linear_rgb(0.8, 0.8, 0.8),
                perceptual_roughness: 1.0,
                ..default()
            },
            &MaterialDefinition {
                roughness: 1.0,
                subsurface,
                ..MaterialDefinition::default()
            },
        )
    };
    let mut studio = Studio::open(Rig::plain());
    studio.app.insert_resource(GlobalAmbientLight {
        brightness: 1_000.0,
        ..default()
    });
    let frame = draw_staged(
        what,
        &mut studio,
        Faces {
            left: face(None),
            right: face(Some(ashlar::SubsurfaceProfile {
                color: [1.0, 1.0, 1.0],
                strength: 1.0,
                distortion: 0.5,
                power: 4.0,
            })),
        },
        Vec3::Z,
        Staging {
            key_lux: Some(1_000.0),
            shadows: true,
            occluder: Some(0.04),
            ..Staging::default()
        },
    );
    let (min, max) = patch_of(LEFT);
    let plain = frame.patch("matte, shadowed", min, max);
    let (min, max) = patch_of(RIGHT);
    let scattering = frame.patch("scattering, shadowed", min, max);
    println!("\n{what}:\n  {plain}\n  {scattering}");
    assert!(
        plain.peak() > MIN_LIT && plain.peak() < 0.6,
        "{what}: the matte face is unlit, or the sheet does not shadow it: {plain}"
    );
    let ratio = scattering.mean[1] / plain.mean[1];
    assert!(
        (0.97..=1.03).contains(&ratio),
        "{what}: the scattering face is {ratio:.3} of the plain one in the same shadow: \
         {scattering} against {plain}"
    );
}

/// Wrap scatter compiles and takes its share on a camera with contact
/// shadows.
///
/// The share taken from the lit side is cut by the shadow Bevy lit the
/// surface under, and on such a camera that includes the contact shadow, so
/// the shader marches the same ray. Nothing stands near these faces: the
/// march finds nothing, and the scattering face keeps the two thirds a wrap
/// of a half leaves it, as it does without contact shadows.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn wrap_scatter_draws_under_contact_shadows() {
    let what = "wrap scatter, contact shadows";
    let face = |subsurface: Option<ashlar::SubsurfaceProfile>| {
        lobed(
            StandardMaterial {
                base_color: Color::linear_rgb(0.8, 0.8, 0.8),
                perceptual_roughness: 1.0,
                ..default()
            },
            &MaterialDefinition {
                roughness: 1.0,
                subsurface,
                ..MaterialDefinition::default()
            },
        )
    };
    let mut studio = Studio::open(Rig::contact());
    studio.app.insert_resource(GlobalAmbientLight {
        brightness: 0.0,
        ..default()
    });
    let frame = draw_staged(
        what,
        &mut studio,
        Faces {
            left: face(None),
            right: face(Some(ashlar::SubsurfaceProfile {
                color: [1.0, 1.0, 1.0],
                strength: 1.0,
                distortion: 0.5,
                power: 4.0,
            })),
        },
        Vec3::Z,
        Staging {
            shadows: true,
            contact_shadows: true,
            ..Staging::default()
        },
    );
    let (min, max) = patch_of(LEFT);
    let plain = frame.patch("matte", min, max);
    let (min, max) = patch_of(RIGHT);
    let scattering = frame.patch("scattering", min, max);
    println!("\n{what}:\n  {plain}\n  {scattering}");
    assert!(
        plain.peak() > MIN_LIT && plain.peak() < 0.9,
        "{what}: the matte face is unlit or clipped: {plain}"
    );
    let ratio = scattering.mean[1] / plain.mean[1];
    assert!(
        (0.62..=0.71).contains(&ratio),
        "{what}: the scattering face is {ratio:.3} of the matte one, where the wrap leaves two \
         thirds: {scattering} against {plain}"
    );
}

/// A sunlit leaf is not dimmed by a subsurface profile.
///
/// Two leaves facing the key; the right one's definition also carries the
/// profile the leaf library gives its leaves. A sheet's scatter is the light
/// Bevy passes through it, already taken out of the lit face, so the profile
/// draws nothing: drawn as a wrap as well it took another sixth.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn a_sunlit_leaf_takes_no_wrap_scatter() {
    let what = "a leaf with a subsurface profile";
    let leaf = |subsurface: Option<ashlar::SubsurfaceProfile>| {
        let definition = MaterialDefinition {
            roughness: 1.0,
            double_sided: true,
            diffuse_transmission: 0.4,
            subsurface,
            ..MaterialDefinition::default()
        };
        lobed(
            StandardMaterial {
                base_color: Color::linear_rgb(0.3, 0.8, 0.2),
                perceptual_roughness: 1.0,
                double_sided: true,
                cull_mode: None,
                ..default()
            },
            &definition,
        )
    };
    let mut studio = dark_studio();
    let frame = draw_faces(
        what,
        &mut studio,
        Faces {
            left: leaf(None),
            right: leaf(Some(ashlar::SubsurfaceProfile {
                color: [0.86, 1.24, 0.28],
                strength: 0.56,
                distortion: 0.36,
                power: 4.2,
            })),
        },
        Vec3::Z,
    );
    let (min, max) = patch_of(LEFT);
    let plain = frame.patch("leaf", min, max);
    let (min, max) = patch_of(RIGHT);
    let profiled = frame.patch("leaf with a profile", min, max);
    println!("\n{what}:\n  {plain}\n  {profiled}");
    assert!(
        plain.mean[1] > MIN_LIT,
        "{what}: the leaf is unlit: {plain}"
    );
    let ratio = profiled.mean[1] / plain.mean[1];
    assert!(
        (0.98..=1.02).contains(&ratio),
        "{what}: the profile leaves the sunlit leaf at {ratio:.3} of the plain one: \
         {profiled} against {plain}"
    );
}

/// A pane of red glass that passes nine tenths of the light that enters it,
/// `glow` deciding how much of that is haze.
fn red_pane(glow: f32) -> ashlar_bevy::anti_tiling::AntiTilingMaterial {
    lobed(
        StandardMaterial {
            base_color: Color::linear_rgb(0.9, 0.1, 0.1),
            perceptual_roughness: 0.05,
            ..default()
        },
        &MaterialDefinition {
            roughness: 0.05,
            stained_glass: Some(ashlar::StainedGlassProfile {
                transmission: 0.9,
                thickness: 1.0,
                ior: 1.5,
                glow,
            }),
            ..MaterialDefinition::default()
        },
    )
}

/// A stained pane shows what is behind it, in its own colour, and its haze
/// is lit from behind.
///
/// Two red panes. In the first studio a white sheet stands behind the right
/// one and the clear colour behind the left: the right pane is the sheet
/// seen through red glass, and the left is dark, because a pane passes light
/// on and makes none. In the second the key shines from behind both, and the
/// right pane's glass is hazed: the haze scatters that light toward the
/// camera where clear glass lets it by.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn stained_glass_shows_what_is_behind_it_and_glows_only_when_lit() {
    let pane = red_pane;

    let what = "stained glass, a white sheet behind the right pane";
    let mut studio = Studio::open(Rig::plain());
    let frame = draw_staged(
        what,
        &mut studio,
        Faces {
            left: pane(0.0),
            right: pane(0.0),
        },
        Vec3::new(-3.0, 4.0, 6.0).normalize(),
        Staging {
            backdrop: Some(Color::WHITE),
            ..Staging::default()
        },
    );
    let (min, max) = patch_of(LEFT);
    let before_nothing = frame.patch("pane, nothing behind", min, max);
    let (min, max) = patch_of(RIGHT);
    let before_sheet = frame.patch("pane, sheet behind", min, max);
    println!("\n{what}:\n  {before_nothing}\n  {before_sheet}");
    assert!(
        before_sheet.mean[0] > 0.5,
        "{what}: the sheet does not show through the pane: {before_sheet}"
    );
    assert!(
        before_sheet.mean[0] > 3.0 * before_sheet.mean[1],
        "{what}: the pane does not tint what is behind it: {before_sheet}"
    );
    assert!(
        before_nothing.mean[0] < 0.3 * before_sheet.mean[0],
        "{what}: a pane with nothing bright behind it glows: {before_nothing}"
    );

    // What the key puts on a pane it keeps when the frame behind it is black.
    // On an HDR camera, which is what this case is drawn on. A camera that
    // tonemaps in the mesh shader has Bevy undo the tonemapping of each texel
    // it reads through the pane, by a ratio that is zero over zero for a
    // black one, and there the pane is lost with everything that lit it:
    // drawn on `Rig::plain()` this patch is black. That is Bevy's to mend.
    let what = "stained glass, a black sheet behind the right pane, HDR";
    let mut studio = Studio::open(Rig::hdr());
    let frame = draw_staged(
        what,
        &mut studio,
        Faces {
            left: pane(0.0),
            right: pane(0.0),
        },
        Vec3::new(-3.0, 4.0, 6.0).normalize(),
        Staging {
            backdrop: Some(Color::BLACK),
            ..Staging::default()
        },
    );
    let (min, max) = patch_of(LEFT);
    let before_clear = frame.patch("pane, clear colour behind", min, max);
    let (min, max) = patch_of(RIGHT);
    let before_black = frame.patch("pane, black behind", min, max);
    println!("\n{what}:\n  {before_clear}\n  {before_black}");
    assert!(
        before_black.mean[0] > 0.8 * before_clear.mean[0],
        "{what}: a pane before a black frame lost the light that falls on it: \
         {before_black} against {before_clear}"
    );

    let what = "stained glass, lit from behind";
    let mut studio = dark_studio();
    let frame = draw_staged(
        what,
        &mut studio,
        Faces {
            left: pane(0.0),
            right: pane(4.0),
        },
        -Vec3::Z,
        Staging::default(),
    );
    let (min, max) = patch_of(LEFT);
    let clear_glass = frame.patch("clear pane", min, max);
    let (min, max) = patch_of(RIGHT);
    let hazed = frame.patch("hazed pane", min, max);
    println!("\n{what}:\n  {clear_glass}\n  {hazed}");
    assert!(
        hazed.mean[0] > 0.3 && hazed.mean[0] > 5.0 * clear_glass.mean[0],
        "{what}: the haze is not lit from behind: {hazed} against {clear_glass}"
    );
    assert!(
        hazed.mean[0] > 3.0 * hazed.mean[1],
        "{what}: the haze is not the pane's colour: {hazed}"
    );
}

/// A leaf passes the light behind it whichever of its sides the camera sees.
///
/// Two double-sided leaves with the key behind them, casting shadows, and
/// the right one turned to show its back. Light through a leaf is Bevy's
/// diffuse transmission, and with a `TransmittedShadowReceiver`, which the
/// plugin gives a transmitting piece, that light is looked up in the shadow
/// map a thickness behind the face. On a back face seen through Bevy's own
/// normal "behind" is the camera's side, where the leaf shadows itself and
/// the light is lost; the surface shader hands Bevy the normal that faces
/// the viewer.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn a_leaf_is_lit_from_behind_on_either_side() {
    let what = "a leaf lit from behind";
    let leaf = || {
        let definition = MaterialDefinition {
            roughness: 1.0,
            double_sided: true,
            diffuse_transmission: 0.5,
            ..MaterialDefinition::default()
        };
        lobed(
            StandardMaterial {
                base_color: Color::linear_rgb(0.2, 0.6, 0.1),
                perceptual_roughness: 1.0,
                double_sided: true,
                cull_mode: None,
                diffuse_transmission: 0.5,
                ..default()
            },
            &definition,
        )
    };
    let mut studio = dark_studio();
    let frame = draw_staged(
        what,
        &mut studio,
        Faces {
            left: leaf(),
            right: leaf(),
        },
        -Vec3::Z,
        Staging {
            right_from_behind: true,
            shadows: true,
            ..Staging::default()
        },
    );
    let pieces = studio
        .app
        .world_mut()
        .query_filtered::<(), (
            With<MeshMaterial3d<ashlar_bevy::anti_tiling::AntiTilingMaterial>>,
            With<bevy::light::TransmittedShadowReceiver>,
        )>()
        .iter(studio.app.world())
        .count();
    assert_eq!(
        pieces, 2,
        "{what}: both leaves receive shadows on what they pass"
    );
    let (min, max) = patch_of(LEFT);
    let front = frame.patch("leaf, front to the camera", min, max);
    let (min, max) = patch_of(RIGHT);
    let back = frame.patch("leaf, back to the camera", min, max);
    println!("\n{what}:\n  {front}\n  {back}");
    assert!(
        front.mean[1] > MIN_LIT,
        "{what}: no light comes through the leaf that faces the camera: {front}"
    );
    let ratio = back.mean[1] / front.mean[1];
    assert!(
        (0.9..=1.1).contains(&ratio),
        "{what}: the leaf seen from behind passes {ratio:.3} of what the other does: \
         {back} against {front}"
    );
}

/// The splatted slab's library with every layer the same plain grey.
///
/// A blend of four identical layers is that layer, so anything the blend zone
/// shows that the pure ends do not was put there by the blend itself.
fn write_even_splat_studio_assets(
    root: &std::path::Path,
) -> (std::path::PathBuf, std::path::PathBuf) {
    let prop_path = root.join("buildings/cooked_even_splat.ashlar");
    let library_path = root.join("materials/even_splat.materials.ron");
    std::fs::create_dir_all(prop_path.parent().unwrap()).unwrap();
    let bytes = build_phase_b_splat_prop()
        .write_cooked(&ashlar_content::mikktspace_tangents)
        .expect("cooks splat terrain");
    std::fs::write(&prop_path, bytes).unwrap();
    let layer = || "test:even".to_owned();
    let materials = [
        (
            layer(),
            MaterialDefinition {
                base_color: [0.5, 0.5, 0.5],
                roughness: 1.0,
                surface: Surface::Plain,
                ..MaterialDefinition::default()
            },
        ),
        (
            "test:splat-terrain".to_owned(),
            MaterialDefinition {
                base_color: [1.0, 1.0, 1.0],
                roughness: 1.0,
                anti_tiling: Some(ashlar::AntiTiling {
                    stochastic: false,
                    macro_strength: 0.0,
                    ..ashlar::AntiTiling::default()
                }),
                terrain_splat: Some(ashlar::TerrainSplat {
                    layers: [layer(), layer(), layer(), layer()],
                    // The widest blend there is, so the zone fills a patch.
                    height_sharpness: 0.05,
                    triplanar_rock: false,
                }),
                ..MaterialDefinition::default()
            },
        ),
    ]
    .into_iter()
    .collect();
    std::fs::create_dir_all(library_path.parent().unwrap()).unwrap();
    std::fs::write(
        &library_path,
        ron::to_string(&MaterialLibrary { materials }).unwrap(),
    )
    .unwrap();
    (prop_path, library_path)
}

/// A blend between two terrain layers is not darker in direct light.
///
/// The seam between layers is a little occluded, and occlusion is what
/// indirect light is multiplied by. Under the key light alone, with no ambient
/// at all, a blend of four identical grey layers must be the grey of either
/// end. The ends differ slightly in gloss, turf being matte and a lane not, so
/// the blend is held to the mean of the two.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn a_terrain_blend_is_not_darker_in_direct_light() {
    let what = "even splat, key light only";
    let (prop_path, library_path) = write_even_splat_studio_assets(std::path::Path::new(assets()));
    let mut studio = Studio::open(Rig::plain());
    studio
        .app
        .insert_resource(GlobalAmbientLight {
            brightness: 0.0,
            ..default()
        })
        .add_plugins(ashlar_bevy::baked::AshlarPlugin::default())
        .add_systems(
            Startup,
            |mut commands: Commands, server: Res<AssetServer>| {
                commands.spawn(ashlar_bevy::baked::AshlarBuilding {
                    building: server.load("buildings/cooked_even_splat.ashlar"),
                    materials: server.load("materials/even_splat.materials.ron"),
                });
            },
        );
    let frame = studio.draw();
    let errors = studio.pipeline_errors();
    assert!(
        errors.is_empty(),
        "{what}: pipelines failed:\n{}",
        errors.join("\n")
    );
    let turf = frame.patch("pure turf end", [-1.65, -0.65], [-0.90, 0.65]);
    let blend = frame.patch("blend zone", [-0.12, -0.65], [0.12, 0.65]);
    let lane = frame.patch("pure lane end", [0.90, -0.65], [1.65, 0.65]);
    println!("\n{what}:\n  {turf}\n  {blend}\n  {lane}");
    for patch in [&turf, &blend, &lane] {
        assert!(!is_magenta(patch.mean), "{what}: magenta: {patch}");
        assert!(patch.peak() > MIN_LIT, "{what}: unlit: {patch}");
    }
    let ends = f32::midpoint(turf.mean[1], lane.mean[1]);
    let ratio = blend.mean[1] / ends;
    assert!(
        (0.985..=1.015).contains(&ratio),
        "{what}: the blend zone is {ratio:.3} of its ends in direct light: \
         {blend} against {turf} and {lane}"
    );
    let _ = std::fs::remove_file(&prop_path);
    let _ = std::fs::remove_file(&library_path);
}

/// Rock on a scarp is read from its side projections alone.
///
/// The slab stands upright, so to the terrain it is a cliff, and its right
/// end is all rock: there the UV read is skipped and the two world-space
/// projections are the whole of what the layer says. The rock wears the
/// brick's maps, so the end must come out brick, figured and lit. This guards
/// the skip, and passes with or without it: what the skip saves is samples,
/// which a frame does not show.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn rock_on_a_scarp_is_drawn_from_its_side_projections() {
    let what = "triplanar rock, full cliff";
    let root = std::path::Path::new(assets());
    let (_, library_path) = write_phase_b_splat_studio_assets(root);
    let prop_path = root.join("buildings/cooked_splat_terrain.ashlar");
    std::fs::write(
        &prop_path,
        build_splat_prop(1)
            .write_cooked(&ashlar_content::mikktspace_tangents)
            .expect("cooks splat terrain"),
    )
    .unwrap();
    // The same library, with the brick's maps on the rock layer.
    let mut library: MaterialLibrary =
        ron::from_str(&std::fs::read_to_string(&library_path).unwrap()).unwrap();
    let brick = library.materials["test:brick"].clone();
    library.materials.insert("test:rock".to_owned(), brick);
    std::fs::write(&library_path, ron::to_string(&library).unwrap()).unwrap();

    let mut studio = Studio::open(Rig::plain());
    studio
        .app
        .add_plugins(ashlar_bevy::baked::AshlarPlugin::default())
        .add_systems(
            Startup,
            |mut commands: Commands, server: Res<AssetServer>| {
                commands.spawn(ashlar_bevy::baked::AshlarBuilding {
                    building: server.load("buildings/cooked_splat_terrain.ashlar"),
                    materials: server.load("materials/phase_b_splat.materials.ron"),
                });
            },
        );
    let frame = studio.draw();
    let errors = studio.pipeline_errors();
    assert!(
        errors.is_empty(),
        "{what}: pipelines failed:\n{}",
        errors.join("\n")
    );
    let rock = frame.patch("rock on a scarp", [0.90, -0.65], [1.65, 0.65]);
    println!("\n{what}:\n  {rock}");
    assert!(!is_magenta(rock.mean), "{what}: magenta: {rock}");
    assert!(rock.clear < 0.01, "{what}: clear leaked: {rock}");
    assert!(rock.peak() > MIN_LIT, "{what}: unlit: {rock}");
    assert!(
        rock.mean[0] > 1.2 * rock.mean[1] && rock.figure > MIN_FIGURE,
        "{what}: the scarp is not the brick its rock layer wears: {rock}"
    );
    let _ = std::fs::remove_file(&prop_path);
    let _ = std::fs::remove_file(&library_path);
}

/// A wall and a terrain, each drawn on a device held to the browser floor.
///
/// The wall binds all four of its maps and the terrain all four of its
/// arrays, on a camera with an environment map. A fragment stage may sample
/// only so many textures across every bind group of its pipeline, and a
/// surface over that is refused when its pipeline layout is made, which
/// [`Studio::draw`] reports. `tests/webgpu_limits.rs` holds the count; this
/// holds that the pipelines it counts are built, and draw.
///
/// The device has no 16-bit normalised textures, as a browser's has none, so
/// the wall's baked height map has to arrive narrowed to `R16Float`.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn a_wall_and_a_terrain_draw_on_a_device_held_to_the_browser_floor() {
    use bevy::render::{render_asset::RenderAssets, texture::GpuImage};

    let mut library = library();
    let brick = library.materials.get_mut("test:brick").unwrap();
    brick.anti_tiling = Some(ashlar::AntiTiling::default());
    brick.parallax_depth = 0.02;
    let mut studio = Studio::open(Rig::browser());
    studio
        .app
        .add_plugins(ashlar_bevy::anti_tiling::AntiTilingPlugin);
    drawn_slabs(
        "a wall with four maps, the browser floor",
        &mut studio,
        false,
        library,
    );
    let heights: Vec<TextureFormat> = {
        let materials = studio
            .app
            .world()
            .resource::<Assets<ashlar_bevy::anti_tiling::AntiTilingMaterial>>();
        let images = studio
            .app
            .sub_app(RenderApp)
            .world()
            .resource::<RenderAssets<GpuImage>>();
        materials
            .iter()
            .filter_map(|(_, material)| material.extension.height.as_ref())
            .filter_map(|height| images.get(height))
            .map(|image| image.texture_descriptor.format)
            .collect()
    };
    assert!(!heights.is_empty(), "no height map was bound to the wall");
    assert!(
        heights
            .iter()
            .all(|format| *format == TextureFormat::R16Float),
        "a height map reached a device without 16-bit normalised textures as {heights:?}"
    );

    let (prop_path, library_path) =
        write_phase_b_splat_studio_assets(std::path::Path::new(assets()));
    splat_terrain_case("4-layer splat terrain, the browser floor", Rig::browser());
    let _ = std::fs::remove_file(&prop_path);
    let _ = std::fs::remove_file(&library_path);
}

fn cooked_v2_slabs(what: &str, rig: Rig) {
    let root = std::path::Path::new(assets());
    let building_rel = "buildings/cooked_studio.ashlar";
    let library_rel = "materials/cooked_studio.materials.ron";
    let building_path = root.join(building_rel);
    let library_path = root.join(library_rel);
    {
        // Written every run: a file an older build left is a version this reader refuses.
        std::fs::create_dir_all(building_path.parent().unwrap()).unwrap();
        let meshed = mesh_building(
            &building(false).expect("the studio is a valid building"),
            &ManifoldMesher::default(),
        )
        .expect("the studio meshes");
        let baked = ashlar::BakedBuilding::new(
            meshed.building,
            vec![ashlar::BakedLevel {
                until: None,
                parts: meshed.parts,
                groups: meshed.groups,
            }],
            meshed.part_colliders,
            meshed.part_portals,
        );
        let bytes = baked
            .write_cooked(&ashlar_content::mikktspace_tangents)
            .expect("cooks studio");
        std::fs::write(&building_path, bytes).unwrap();
    }
    let mut lib = library();
    lib.materials.get_mut("test:brick").unwrap().anti_tiling = Some(ashlar::AntiTiling {
        rotate: true,
        ..ashlar::AntiTiling::default()
    });
    std::fs::create_dir_all(library_path.parent().unwrap()).unwrap();
    std::fs::write(&library_path, ron::to_string(&lib).unwrap()).unwrap();

    let mut studio = Studio::open(rig);
    studio
        .app
        .add_plugins(ashlar_bevy::baked::AshlarPlugin::default())
        .add_systems(
            Startup,
            |mut commands: Commands, server: Res<AssetServer>| {
                commands.spawn((
                    ashlar_bevy::baked::AshlarBuilding {
                        building: server.load("buildings/cooked_studio.ashlar"),
                        materials: server.load("materials/cooked_studio.materials.ron"),
                    },
                    ashlar_bevy::anti_tiling::AshlarInstanceOverrides {
                        tint: [1.0, 1.0, 1.0],
                        wear: 0.15,
                        wetness: 0.1,
                        seed: 2,
                    },
                ));
            },
        );
    let frame = studio.draw();

    let sky = frame.patch("background", SKY.0, SKY.1);
    let (min, max) = patch_of(LEFT);
    let plain = frame.patch("cooked plain slab", min, max);
    let (min, max) = patch_of(RIGHT);
    let figured = frame.patch("cooked textured slab", min, max);
    println!("\n{what}:\n  {sky}\n  {plain}\n  {figured}");
    let errors = studio.pipeline_errors();
    assert!(
        errors.is_empty(),
        "{what}: pipelines failed:\n{}",
        errors.join("\n")
    );
    assert!(!is_magenta(figured.mean), "{what}: magenta: {figured}");
    assert!(sky.clear > 0.99, "{what}: sky dirty: {sky}");
    for patch in [&plain, &figured] {
        assert!(patch.clear < 0.01, "{what}: {} clear: {patch}", patch.what);
        assert!(
            patch.peak() > MIN_LIT,
            "{what}: {} dark: {patch}",
            patch.what
        );
    }
    assert!(
        plain.mean[0] > PLAIN_RATIO * plain.mean[1] && plain.mean[0] > PLAIN_RATIO * plain.mean[2],
        "{what}: plain slab wrong colour: {plain}"
    );
    assert!(
        figured.figure > MIN_FIGURE,
        "{what}: cooked textured slab flat: {figured}"
    );
}

#[test]
#[ignore = "needs a GPU: `just draw`"]
fn a_cooked_v2_building_reaches_the_frame_across_forward_prepass_and_deferred_rigs() {
    cooked_v2_slabs("cooked v2 32B, plain camera", Rig::plain());
    cooked_v2_slabs("cooked v2 32B, depth prepass", Rig::depth());
    cooked_v2_slabs("cooked v2 32B, normal prepass", Rig::prepass());
    cooked_v2_slabs("cooked v2 32B, motion vectors", Rig::motion());
    cooked_v2_slabs("cooked v2 32B, deferred camera", Rig::deferred());
}

fn write_phase_a_studio_assets(root: &std::path::Path) -> std::path::PathBuf {
    let building_path = root.join("buildings/cooked_studio.ashlar");
    let library_path = root.join("materials/phase_a_studio.materials.ron");
    {
        // Written every run: a file an older build left is a version this reader refuses.
        std::fs::create_dir_all(building_path.parent().unwrap()).unwrap();
        let meshed = mesh_building(
            &building(false).expect("the studio is a valid building"),
            &ManifoldMesher::default(),
        )
        .expect("the studio meshes");
        let baked = ashlar::BakedBuilding::new(
            meshed.building,
            vec![ashlar::BakedLevel {
                until: None,
                parts: meshed.parts,
                groups: meshed.groups,
            }],
            meshed.part_colliders,
            meshed.part_portals,
        );
        let bytes = baked
            .write_cooked(&ashlar_content::mikktspace_tangents)
            .expect("cooks studio");
        std::fs::write(&building_path, bytes).unwrap();
    }
    let mut lib = library();
    let brick = lib.materials.get_mut("test:brick").unwrap();
    brick.parallax_depth = 0.024;
    brick.anti_tiling = Some(ashlar::AntiTiling {
        rotate: true,
        ..ashlar::AntiTiling::default()
    });
    let water = lib.materials.get_mut("test:plain").unwrap();
    water.base_color = [0.22, 0.48, 0.46];
    water.roughness = 0.065;
    water.water = Some(ashlar::WaterProfile {
        deep_color: [0.01, 0.05, 0.08],
        clarity: 1.5,
        wave_amplitude: 0.35,
        wave_speed: 1.1,
        flow_direction: [0.8, 0.6],
        foam_strength: 0.7,
        ..ashlar::WaterProfile::default()
    });
    std::fs::create_dir_all(library_path.parent().unwrap()).unwrap();
    std::fs::write(&library_path, ron::to_string(&lib).unwrap()).unwrap();
    library_path
}

#[test]
#[ignore = "needs a GPU: `just draw`"]
fn pom_height_depth_prepass_water_and_surface_wind_reach_the_frame() {
    let library_path = write_phase_a_studio_assets(std::path::Path::new(assets()));
    for (what, rig) in [
        ("phase-a POM + depth water, depth prepass", Rig::depth()),
        ("phase-a POM + depth water, normal prepass", Rig::prepass()),
        ("phase-a POM + fallback water, plain camera", Rig::plain()),
    ] {
        let mut studio = Studio::open(rig);
        studio
            .app
            .insert_resource(ashlar_bevy::anti_tiling::AshlarWind {
                direction: Vec2::new(1.0, 0.35),
                strength: 0.24,
                sway_hertz: 0.9,
            })
            .add_plugins(ashlar_bevy::baked::AshlarPlugin::default())
            .add_systems(
                Startup,
                |mut commands: Commands,
                 server: Res<AssetServer>,
                 mut meshes: ResMut<Assets<Mesh>>,
                 mut materials: ResMut<Assets<StandardMaterial>>| {
                    // Spawn an angled opaque bed behind the left water slab so
                    // `DepthPrepass` sees real background geometry at varying depth.
                    let [w, h, _] = slab();
                    commands.spawn((
                        Mesh3d(meshes.add(Cuboid::new(w, h, 0.2))),
                        MeshMaterial3d(materials.add(StandardMaterial {
                            base_color: Color::linear_rgb(0.45, 0.36, 0.22),
                            perceptual_roughness: 0.9,
                            ..default()
                        })),
                        Transform::from_xyz(LEFT + w * 0.5, 0.0, -0.65)
                            .with_rotation(Quat::from_rotation_y(0.35)),
                    ));
                    commands.spawn(ashlar_bevy::baked::AshlarBuilding {
                        building: server.load("buildings/cooked_studio.ashlar"),
                        materials: server.load("materials/phase_a_studio.materials.ron"),
                    });
                },
            );
        let frame = studio.draw();
        let errors = studio.pipeline_errors();
        assert!(
            errors.is_empty(),
            "{what}: pipelines failed:\n{}",
            errors.join("\n")
        );
        let (min_l, max_l) = patch_of(LEFT);
        let water_patch = frame.patch("depth-prepass water", min_l, max_l);
        let (min_r, max_r) = patch_of(RIGHT);
        let pom_patch = frame.patch("POM brick", min_r, max_r);
        println!("\n{what}:\n  {water_patch}\n  {pom_patch}");
        assert!(
            !is_magenta(water_patch.mean) && !is_magenta(pom_patch.mean),
            "{what}: magenta pixel output: {water_patch} / {pom_patch}"
        );
        assert!(
            water_patch.clear < 0.01 && pom_patch.clear < 0.01,
            "{what}: clear leaked through: {water_patch} / {pom_patch}"
        );
        assert!(
            water_patch.peak() > MIN_LIT && pom_patch.peak() > MIN_LIT,
            "{what}: unlit output: {water_patch} / {pom_patch}"
        );
        assert!(
            pom_patch.figure > MIN_FIGURE,
            "{what}: POM brick went flat: {pom_patch}"
        );
    }
    let _ = std::fs::remove_file(&library_path);
}

fn build_phase_b_splat_prop() -> ashlar::prop::Prop {
    build_splat_prop(3)
}

/// The splatted slab: one welded grid whose weights ramp from turf (layer 0)
/// at the left to layer `far` at the right.
fn build_splat_prop(far: usize) -> ashlar::prop::Prop {
    use ashlar::glam::DVec3;

    let cols = 25_usize;
    let rows = 9_usize;
    let mut positions = Vec::with_capacity(cols * rows);
    let mut normals = Vec::with_capacity(cols * rows);
    let mut uvs = Vec::with_capacity(cols * rows);
    let mut splats = Vec::with_capacity(cols * rows);
    for r in 0..rows {
        #[expect(clippy::cast_precision_loss, reason = "small grid index")]
        let fy = r as f64 / (rows - 1) as f64;
        let y = -0.85 + fy * 1.70;
        for c in 0..cols {
            #[expect(clippy::cast_precision_loss, reason = "small grid index")]
            let fx = c as f64 / (cols - 1) as f64;
            let x = -1.85 + fx * 3.70;
            positions.push(DVec3::new(x, y, 0.0));
            normals.push(DVec3::Z);
            uvs.push([x + 1.85, y + 0.85]);
            // Continuous ramp across `x in [-0.75, 0.75]` from pure grass (`layer 0`)
            // to pure brick (`layer 3`) on a single welded mesh.
            let t = ((x + 0.75) / 1.50).clamp(0.0, 1.0);
            let u = t * t * (3.0 - 2.0 * t);
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "clamped into 0..=255"
            )]
            let road = (u * 255.0).round() as u8;
            let mut weights = [0_u8; 4];
            weights[0] = 255_u8.saturating_sub(road);
            weights[far] = road;
            splats.push(u32::from_le_bytes(weights));
        }
    }
    let mut indices = Vec::with_capacity((cols - 1) * (rows - 1) * 6);
    for r in 0..(rows - 1) {
        for c in 0..(cols - 1) {
            #[expect(clippy::cast_possible_truncation, reason = "small grid")]
            let i00 = (r * cols + c) as u32;
            let i10 = i00 + 1;
            let i01 = i00 + u32::try_from(cols).unwrap();
            let i11 = i01 + 1;
            indices.extend_from_slice(&[i00, i10, i11, i00, i11, i01]);
        }
    }
    let tri_count = indices.len() / 3;
    let mut mesh = ashlar::TriangleMesh {
        positions,
        normals,
        uvs,
        indices,
        sources: vec![ashlar::FaceSource::BODY; tri_count],
        ..ashlar::TriangleMesh::default()
    };
    mesh.attributes
        .insert("ashlar:splat".to_owned(), ashlar::VertexData::U32(splats));
    mesh.attributes.insert(
        "ashlar:ao_sky".to_owned(),
        ashlar::VertexData::F32(vec![1.0; cols * rows]),
    );
    mesh.attributes.insert(
        "ashlar:curvature".to_owned(),
        ashlar::VertexData::F32(vec![0.5; cols * rows]),
    );
    ashlar::prop::Prop::new(
        "test:splat-slab",
        vec![ashlar::prop::PropLevel {
            pieces: vec![ashlar::prop::PropPiece {
                mesh,
                material: "test:splat-terrain".into(),
            }],
            ..ashlar::prop::PropLevel::default()
        }],
        Vec::new(),
    )
}

fn write_phase_b_splat_studio_assets(
    root: &std::path::Path,
) -> (std::path::PathBuf, std::path::PathBuf) {
    let prop_path = root.join("buildings/cooked_splat_terrain.ashlar");
    let library_path = root.join("materials/phase_b_splat.materials.ron");
    std::fs::create_dir_all(prop_path.parent().unwrap()).unwrap();
    let bytes = build_phase_b_splat_prop()
        .write_cooked(&ashlar_content::mikktspace_tangents)
        .expect("cooks splat terrain");
    std::fs::write(&prop_path, bytes).unwrap();

    let grass_map = |name: &str| Some(format!("materials/library/grass/{name}"));
    let brick_map = |name: &str| Some(format!("materials/library/brick/{name}"));
    let materials = [
        (
            "test:grass".to_owned(),
            MaterialDefinition {
                base_color: [1.0, 1.0, 1.0],
                roughness: 1.0,
                metallic: 1.0,
                tile_metres: [TILE, TILE],
                surface: Surface::Files {
                    base_color: grass_map("base.ktx2"),
                    normal: grass_map("normal.ktx2"),
                    orm: grass_map("orm.ktx2"),
                    height: grass_map("height.ktx2"),
                    emissive: None,
                    baked_from: None,
                },
                ..MaterialDefinition::default()
            },
        ),
        (
            "test:rock".to_owned(),
            MaterialDefinition {
                base_color: [0.46, 0.45, 0.43],
                roughness: 0.85,
                surface: Surface::Plain,
                ..MaterialDefinition::default()
            },
        ),
        (
            "test:scree".to_owned(),
            MaterialDefinition {
                base_color: [0.38, 0.33, 0.27],
                roughness: 0.90,
                surface: Surface::Plain,
                ..MaterialDefinition::default()
            },
        ),
        (
            "test:brick".to_owned(),
            MaterialDefinition {
                base_color: [1.0, 1.0, 1.0],
                roughness: 1.0,
                metallic: 1.0,
                tile_metres: [TILE, TILE],
                parallax_depth: 0.018,
                surface: Surface::Files {
                    base_color: brick_map("base.ktx2"),
                    normal: brick_map("normal.ktx2"),
                    orm: brick_map("orm.ktx2"),
                    height: brick_map("height.ktx2"),
                    emissive: None,
                    baked_from: None,
                },
                ..MaterialDefinition::default()
            },
        ),
        (
            "test:splat-terrain".to_owned(),
            MaterialDefinition {
                base_color: [1.0, 1.0, 1.0],
                roughness: 1.0,
                tile_metres: [TILE, TILE],
                anti_tiling: Some(ashlar::AntiTiling {
                    stochastic: true,
                    rotate: true,
                    macro_strength: 0.08,
                    ..ashlar::AntiTiling::default()
                }),
                terrain_splat: Some(ashlar::TerrainSplat {
                    layers: [
                        "test:grass".to_owned(),
                        "test:rock".to_owned(),
                        "test:scree".to_owned(),
                        "test:brick".to_owned(),
                    ],
                    height_sharpness: 0.85,
                    triplanar_rock: true,
                }),
                ..MaterialDefinition::default()
            },
        ),
    ]
    .into_iter()
    .collect();
    std::fs::create_dir_all(library_path.parent().unwrap()).unwrap();
    std::fs::write(
        &library_path,
        ron::to_string(&MaterialLibrary { materials }).unwrap(),
    )
    .unwrap();
    (prop_path, library_path)
}

#[test]
#[ignore = "needs a GPU: `just draw`"]
fn a_cooked_splatted_terrain_blends_grass_and_brick_by_height_without_geometry_splits() {
    let (prop_path, library_path) =
        write_phase_b_splat_studio_assets(std::path::Path::new(assets()));
    for (what, rig) in [
        ("phase-b 4-layer splat terrain, plain camera", Rig::plain()),
        (
            "phase-b 4-layer splat terrain, normal prepass",
            Rig::prepass(),
        ),
    ] {
        splat_terrain_case(what, rig);
    }
    let _ = std::fs::remove_file(&prop_path);
    let _ = std::fs::remove_file(&library_path);
}

/// The splatted slab of [`write_phase_b_splat_studio_assets`] drawn on `rig`:
/// grass at one end, brick at the other, and a blend between that is neither.
fn splat_terrain_case(what: &str, rig: Rig) {
    let mut studio = Studio::open(rig);
    studio
        .app
        .add_plugins(ashlar_bevy::baked::AshlarPlugin::default())
        .add_systems(
            Startup,
            |mut commands: Commands, server: Res<AssetServer>| {
                commands.spawn(ashlar_bevy::baked::AshlarBuilding {
                    building: server.load("buildings/cooked_splat_terrain.ashlar"),
                    materials: server.load("materials/phase_b_splat.materials.ron"),
                });
            },
        );
    let frame = studio.draw();
    let errors = studio.pipeline_errors();
    assert!(
        errors.is_empty(),
        "{what}: pipelines failed:\n{}",
        errors.join("\n")
    );

    let sky = frame.patch("background", SKY.0, SKY.1);
    let grass_patch = frame.patch("splat pure grass", [-1.65, -0.65], [-0.90, 0.65]);
    let mid_patch = frame.patch("splat height blend", [-0.30, -0.65], [0.30, 0.65]);
    let brick_patch = frame.patch("splat pure brick", [0.90, -0.65], [1.65, 0.65]);
    println!("\n{what}:\n  {sky}\n  {grass_patch}\n  {mid_patch}\n  {brick_patch}");

    assert!(sky.clear > 0.99, "{what}: sky dirty: {sky}");
    for patch in [&grass_patch, &mid_patch, &brick_patch] {
        assert!(!is_magenta(patch.mean), "{what}: magenta: {patch}");
        assert!(patch.clear < 0.01, "{what}: clear leaked: {patch}");
        assert!(patch.peak() > MIN_LIT, "{what}: unlit: {patch}");
    }
    assert!(
        grass_patch.mean[1] > grass_patch.mean[0]
            && grass_patch.mean[1] > 2.5 * grass_patch.mean[2],
        "{what}: turf side is not olive-green grass: {grass_patch}"
    );
    assert!(
        brick_patch.mean[0] > 1.2 * brick_patch.mean[1],
        "{what}: road side is not red-warm brick: {brick_patch}"
    );
    let grass_rg = grass_patch.mean[0] / grass_patch.mean[1].max(1e-5);
    let mid_rg = mid_patch.mean[0] / mid_patch.mean[1].max(1e-5);
    let brick_rg = brick_patch.mean[0] / brick_patch.mean[1].max(1e-5);
    assert!(
        mid_rg > grass_rg * 1.15 && mid_rg < brick_rg * 0.96,
        "{what}: transition zone did not blend between grass ({grass_rg:.3}) and brick ({brick_rg:.3}): {mid_rg:.3} ({mid_patch})"
    );
    assert!(
        mid_patch.figure > MIN_FIGURE && mid_patch.figure > grass_patch.figure,
        "{what}: height-modulated transition collapsed to flat blur instead of stone/grass relief: {mid_patch} vs {grass_patch}"
    );
}

fn build_paired_shelter_prop(
    id: &str,
    material: &str,
    horizontal_ground: bool,
) -> ashlar::prop::Prop {
    use ashlar::glam::DVec3;

    let make_quad = |x0: f64, x1: f64, sky: f32| {
        let (positions, normals) = if horizontal_ground {
            (
                vec![
                    DVec3::new(x0, 0.0, 0.80),
                    DVec3::new(x1, 0.0, 0.80),
                    DVec3::new(x1, 0.0, -0.80),
                    DVec3::new(x0, 0.0, -0.80),
                ],
                vec![DVec3::Y; 4],
            )
        } else {
            (
                vec![
                    DVec3::new(x0, -0.80, 0.0),
                    DVec3::new(x1, -0.80, 0.0),
                    DVec3::new(x1, 0.80, 0.0),
                    DVec3::new(x0, 0.80, 0.0),
                ],
                vec![DVec3::Z; 4],
            )
        };
        let mut mesh = ashlar::TriangleMesh {
            positions,
            normals,
            uvs: vec![[0.0, 0.0], [1.6, 0.0], [1.6, 1.6], [0.0, 1.6]],
            indices: vec![0, 1, 2, 0, 2, 3],
            sources: vec![ashlar::FaceSource::BODY; 2],
            ..ashlar::TriangleMesh::default()
        };
        mesh.attributes.insert(
            "ashlar:ao_sky".to_owned(),
            ashlar::VertexData::F32x2(vec![[1.0, sky]; 4]),
        );
        mesh.attributes.insert(
            "ashlar:curvature".to_owned(),
            ashlar::VertexData::F32(vec![0.5; 4]),
        );
        ashlar::prop::PropPiece {
            mesh,
            material: material.to_owned(),
        }
    };

    ashlar::prop::Prop::new(
        id,
        vec![ashlar::prop::PropLevel {
            pieces: vec![make_quad(-1.75, -0.15, 1.0), make_quad(0.15, 1.75, 0.0)],
            ..ashlar::prop::PropLevel::default()
        }],
        Vec::new(),
    )
}

fn write_phase_c_studio_assets(
    root: &std::path::Path,
) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    let sss_prop = root.join("buildings/cooked_phase_c_sss.ashlar");
    let wet_prop = root.join("buildings/cooked_phase_c_wet.ashlar");
    let lib_path = root.join("materials/phase_c_polish.materials.ron");
    std::fs::create_dir_all(sss_prop.parent().unwrap()).unwrap();
    std::fs::write(
        &sss_prop,
        build_paired_shelter_prop("test:sss-pair", "test:sss-emerald", false)
            .write_cooked(&ashlar_content::mikktspace_tangents)
            .unwrap(),
    )
    .unwrap();
    std::fs::write(
        &wet_prop,
        build_paired_shelter_prop("test:wet-pair", "test:wet-brick", true)
            .write_cooked(&ashlar_content::mikktspace_tangents)
            .unwrap(),
    )
    .unwrap();

    let brick_map = |name: &str| Some(format!("materials/library/brick/{name}"));
    let materials = [
        (
            "test:sss-emerald".to_owned(),
            MaterialDefinition {
                base_color: [0.42, 0.42, 0.42],
                roughness: 0.72,
                subsurface: Some(ashlar::SubsurfaceProfile {
                    color: [0.22, 1.45, 0.18],
                    strength: 0.95,
                    distortion: 0.30,
                    power: 3.2,
                }),
                surface: Surface::Plain,
                ..MaterialDefinition::default()
            },
        ),
        (
            "test:wet-brick".to_owned(),
            MaterialDefinition {
                base_color: [1.0, 1.0, 1.0],
                roughness: 1.0,
                metallic: 1.0,
                tile_metres: [TILE, TILE],
                parallax_depth: 0.018,
                horizon_occlusion: Some(1.38),
                anti_tiling: Some(ashlar::AntiTiling::default()),
                surface: Surface::Files {
                    base_color: brick_map("base.ktx2"),
                    normal: brick_map("normal.ktx2"),
                    orm: brick_map("orm.ktx2"),
                    height: brick_map("height.ktx2"),
                    emissive: None,
                    baked_from: None,
                },
                ..MaterialDefinition::default()
            },
        ),
    ]
    .into_iter()
    .collect();
    std::fs::create_dir_all(lib_path.parent().unwrap()).unwrap();
    std::fs::write(
        &lib_path,
        ron::to_string(&MaterialLibrary { materials }).unwrap(),
    )
    .unwrap();
    (sss_prop, wet_prop, lib_path)
}

#[test]
#[ignore = "needs a GPU: `just draw`"]
fn subsurface_backlighting_and_weather_wetness_respect_sky_shelter_on_gpu() {
    let (sss_prop, wet_prop, lib_path) =
        write_phase_c_studio_assets(std::path::Path::new(assets()));

    // 1. A directional light skimming the `+Z`-facing slabs from their own
    //    side, a fifth of its cosine left. The outdoor slab (`sky_vis = 1`)
    //    wraps that light toward its terminator in the profile's emerald; the
    //    sheltered one (`sky_vis = 0`) scatters none and stays its own grey.
    //    A slab lit from straight behind is not asked for here: an opaque
    //    slab passes no light, and the wrap does not pretend it does.
    let mut sss_studio = Studio::open(Rig::plain());
    sss_studio
        .app
        .insert_resource(GlobalAmbientLight {
            brightness: 0.0,
            ..default()
        })
        .add_plugins(ashlar_bevy::baked::AshlarPlugin::default())
        .add_systems(
            PostStartup,
            |mut commands: Commands,
             server: Res<AssetServer>,
             mut lights: Query<(&mut Transform, &mut DirectionalLight)>| {
                for (mut tf, mut light) in &mut lights {
                    *tf = Transform::from_xyz(7.84, 0.0, 1.6).looking_at(Vec3::ZERO, Vec3::Y);
                    light.illuminance = 3.0 * KEY_LUX;
                }
                commands.spawn(ashlar_bevy::baked::AshlarBuilding {
                    building: server.load("buildings/cooked_phase_c_sss.ashlar"),
                    materials: server.load("materials/phase_c_polish.materials.ron"),
                });
            },
        );
    let sss_frame = sss_studio.draw();
    assert_eq!(sss_studio.pipeline_errors(), [] as [std::string::String; 0]);
    let outdoor_sss = sss_frame.patch("outdoor skimmed sss", [-1.55, -0.60], [-0.35, 0.60]);
    let indoor_sss = sss_frame.patch("indoor sheltered sss", [0.35, -0.60], [1.55, 0.60]);
    println!("\nphase-c skimmed sss:\n  {outdoor_sss}\n  {indoor_sss}");
    assert!(
        outdoor_sss.mean[1] > 1.25 * outdoor_sss.mean[0]
            && outdoor_sss.mean[1] > 1.25 * indoor_sss.mean[1],
        "the outdoor slab's terminator is not wrapped in emerald over the sheltered control: \
         {outdoor_sss} vs {indoor_sss}"
    );
    assert!(
        indoor_sss.peak() > 0.5 * MIN_LIT
            && (indoor_sss.mean[1] / indoor_sss.mean[0] - 1.0).abs() < 0.05,
        "the sheltered slab is not its own grey under the same light: {indoor_sss}"
    );

    // 2. Top-down courtyard brick (`+Y` normal): `AshlarWetness::rainstorm()` darkens porous
    //    exposed stone & forms puddles on `sky_vis = 1` while `sky_vis = 0` porch stays dry.
    let draw_courtyard = |wet: ashlar_bevy::anti_tiling::AshlarWetness| -> (Patch, Patch) {
        let mut studio = Studio::open(Rig::prepass());
        studio
            .app
            .insert_resource(wet)
            .add_plugins(ashlar_bevy::baked::AshlarPlugin::default())
            .add_systems(
                PostStartup,
                |mut commands: Commands,
                 server: Res<AssetServer>,
                 mut cams: Query<&mut Transform, With<Camera3d>>,
                 mut lights: Query<&mut Transform, (With<DirectionalLight>, Without<Camera3d>)>| {
                    for mut cam_tf in &mut cams {
                        *cam_tf =
                            Transform::from_xyz(0.0, 8.0, 0.001).looking_at(Vec3::ZERO, -Vec3::Z);
                    }
                    for mut l_tf in &mut lights {
                        *l_tf = Transform::from_xyz(-3.0, 6.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y);
                    }
                    commands.spawn(ashlar_bevy::baked::AshlarBuilding {
                        building: server.load("buildings/cooked_phase_c_wet.ashlar"),
                        materials: server.load("materials/phase_c_polish.materials.ron"),
                    });
                },
            );
        let frame = studio.draw();
        assert_eq!(studio.pipeline_errors(), [] as [std::string::String; 0]);
        (
            frame.patch("exposed brick", [-1.55, -0.60], [-0.35, 0.60]),
            frame.patch("sheltered brick", [0.35, -0.60], [1.55, 0.60]),
        )
    };
    let (dry_exp, dry_shelt) = draw_courtyard(ashlar_bevy::anti_tiling::AshlarWetness::dry());
    let (wet_exp, wet_shelt) = draw_courtyard(ashlar_bevy::anti_tiling::AshlarWetness::rainstorm());
    println!("\nphase-c wetness:\n  dry: {dry_exp} | {dry_shelt}\n  wet: {wet_exp} | {wet_shelt}");
    assert!(
        dry_exp.mean[0] > wet_exp.mean[0] * 1.18,
        "rainstorm did not darken exposed porous brick: dry={dry_exp} vs wet={wet_exp}"
    );
    assert!(
        (dry_shelt.mean[0] - wet_shelt.mean[0]).abs() < 0.005,
        "rainstorm leaked onto sky_vis=0 sheltered porch brick: dry={dry_shelt} vs wet={wet_shelt}"
    );

    let _ = std::fs::remove_file(&sss_prop);
    let _ = std::fs::remove_file(&wet_prop);
    let _ = std::fs::remove_file(&lib_path);
}

#[test]
#[ignore = "needs a GPU: `just draw`"]
fn atmosphere_sky_dome_shifts_between_midday_sunset_and_night_on_gpu() {
    use ashlar_bevy::environment::{
        AshlarAtmosphere, AshlarSkyMaterial, AtmospherePlugin, sky_dome_bundle,
    };

    let render_sky = |atmo: AshlarAtmosphere, stops_down: f32| -> (Patch, Patch) {
        let mut studio = Studio::open(Rig::prepass());
        studio
            .app
            .insert_resource(atmo)
            .add_plugins(AtmospherePlugin)
            .add_systems(
                PostStartup,
                move |mut commands: Commands,
                      mut meshes: ResMut<Assets<Mesh>>,
                      mut std_mats: ResMut<Assets<StandardMaterial>>,
                      mut sky_mats: ResMut<Assets<AshlarSkyMaterial>>,
                      mut cams: Query<
                    (Entity, &mut Transform, &mut Projection),
                    With<Camera3d>,
                >| {
                    for (camera, mut tf, mut proj) in &mut cams {
                        commands.entity(camera).insert(bevy::camera::Exposure {
                            ev100: bevy::camera::Exposure::default().ev100 + stops_down,
                        });
                        *proj = Projection::Perspective(PerspectiveProjection {
                            fov: 1.0,
                            near: 0.1,
                            ..default()
                        });
                        // Face sunset solar azimuth (-2.42 rad => (-0.75, -0.66) in XZ) slightly upward.
                        *tf = Transform::from_xyz(0.0, 1.5, 0.0)
                            .looking_to(Vec3::new(-0.75, 0.24, -0.66), Vec3::Y);
                    }
                    commands.spawn(sky_dome_bundle(&mut meshes, &mut sky_mats, &atmo));
                    // Opaque emerald marker block in the lower half to prove reversed-Z
                    // clip.z = 0.0 sky dome never overwrites finite scene geometry.
                    commands.spawn((
                        Mesh3d(meshes.add(Cuboid::new(6.0, 2.2, 0.5))),
                        MeshMaterial3d(std_mats.add(StandardMaterial {
                            base_color: Color::linear_rgb(0.05, 0.85, 0.10),
                            unlit: true,
                            ..default()
                        })),
                        Transform::from_xyz(-3.0, 0.35, -2.64)
                            .looking_to(Vec3::new(0.75, 0.0, 0.66), Vec3::Y),
                    ));
                },
            );
        let frame = studio.draw();
        let errors = studio.pipeline_errors();
        assert!(
            errors.is_empty(),
            "sky dome pipelines failed:\n{}",
            errors.join("\n")
        );
        (
            frame.patch("upper sky", [-1.2, 0.35], [1.2, 1.55]),
            frame.patch("foreground block", [-0.6, -1.75], [0.6, -1.05]),
        )
    };

    let (day_sky, day_fg) = render_sky(AshlarAtmosphere::day(), 0.0);
    let (sunset_sky, sunset_fg) = render_sky(AshlarAtmosphere::golden_hour_sunset(), 0.0);
    let (night_sky, night_fg) = render_sky(AshlarAtmosphere::night(), 0.0);
    // The same day through a camera stopped down by one: half the light.
    let (dim_sky, _) = render_sky(AshlarAtmosphere::day(), 1.0);
    println!(
        "\nphase-d sky dome:\n  day: {day_sky} | fg={day_fg}\n  sunset: {sunset_sky} | fg={sunset_fg}\n  night: {night_sky} | fg={night_fg}"
    );

    for (label, sky, fg) in [
        ("day", &day_sky, &day_fg),
        ("sunset", &sunset_sky, &sunset_fg),
        ("night", &night_sky, &night_fg),
    ] {
        assert!(!is_magenta(sky.mean), "{label} sky magenta: {sky}");
        assert!(
            sky.clear < 0.01,
            "{label} sky left clear colour untouched: {sky}"
        );
        assert!(
            fg.mean[1] > 0.70 && fg.mean[1] > fg.mean[0] * 5.0,
            "{label}: sky dome overwrote finite foreground block: {fg}"
        );
    }
    assert!(
        day_sky.mean[2] > day_sky.mean[0] * 1.45,
        "midday sky must be Rayleigh blue: {day_sky}"
    );
    assert!(
        sunset_sky.mean[0] > sunset_sky.mean[2] * 1.35 && sunset_sky.mean[0] > day_sky.mean[0],
        "golden-hour sunset sky must shift warm coral-amber over midday: sunset={sunset_sky} vs day={day_sky}"
    );
    assert!(
        night_sky.peak() < day_sky.peak() * 0.25 && night_sky.mean[2] > night_sky.mean[0],
        "night sky must drop to dark nocturnal indigo: night={night_sky} vs day={day_sky}"
    );
    // The dome is drawn in the scene's light, so it answers the camera's
    // exposure as every lit surface under it does. One stop is a factor of
    // two; the slack is for the few cloud texels that clip at full exposure.
    let stop = day_sky.mean[2] / dim_sky.mean[2].max(1e-5);
    println!("  one stop down: {dim_sky}  (day / dim = {stop:.3})");
    assert!(
        (1.8..=2.2).contains(&stop),
        "a camera stopped down by one must halve the sky: day={day_sky} vs dim={dim_sky}"
    );
}

/// The space dome's frame, wider than the studio's square, as a game's is.
const SPACE_FRAME: [u32; 2] = [256, 160];

/// The space dome drawn once into a [`SPACE_FRAME`] target at a 65° field,
/// looking at the middle of a planet lit from `+X`, with nothing else in the
/// scene: the frame's luma, row by row.
fn space_frame() -> Vec<f32> {
    use ashlar_bevy::space::{
        AshlarPlanet, AshlarSpace, AshlarSpacePlugin, AshlarSpaceSkyMaterial, space_dome_bundle,
    };

    let space = AshlarSpace {
        sun: Vec3::X,
        planet: Some(AshlarPlanet {
            centre: Vec3::NEG_Z,
            ..AshlarPlanet::default()
        }),
        ..AshlarSpace::default()
    };
    let mut studio = Studio::open(Rig::motion());
    let target =
        studio
            .app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .add(Image::new_target_texture(
                SPACE_FRAME[0],
                SPACE_FRAME[1],
                TextureFormat::Rgba8UnormSrgb,
                None,
            ));
    studio
        .app
        .insert_resource(Target(target))
        .add_plugins(AshlarSpacePlugin)
        .add_systems(
            PostStartup,
            move |mut commands: Commands,
                  mut meshes: ResMut<Assets<Mesh>>,
                  mut skies: ResMut<Assets<AshlarSpaceSkyMaterial>>,
                  mut cameras: Query<(&mut Transform, &mut Projection), With<Camera3d>>| {
                for (mut transform, mut projection) in &mut cameras {
                    *projection = Projection::Perspective(PerspectiveProjection {
                        fov: 65f32.to_radians(),
                        near: 0.1,
                        ..default()
                    });
                    *transform = Transform::default().looking_to(Vec3::NEG_Z, Vec3::Y);
                }
                commands.spawn(space_dome_bundle(&mut meshes, &mut skies, &space));
            },
        );
    let image = studio.draw_image();
    let errors = studio.pipeline_errors();
    assert!(
        errors.is_empty(),
        "space dome pipelines failed:\n{}",
        errors.join("\n")
    );
    assert_eq!(
        (image.width(), image.height()),
        (SPACE_FRAME[0], SPACE_FRAME[1])
    );
    let data = image
        .data
        .as_ref()
        .expect("a captured frame carries its bytes");
    if let Some(directory) = std::env::var_os("ASHLAR_DRAW_STILLS") {
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        image::RgbaImage::from_raw(SPACE_FRAME[0], SPACE_FRAME[1], data.clone())
            .unwrap()
            .save(directory.join("space-dome.png"))
            .unwrap();
    }
    data.as_chunks::<4>()
        .0
        .iter()
        .map(|texel| {
            luma([
                linear_of(texel[0]),
                linear_of(texel[1]),
                linear_of(texel[2]),
            ])
        })
        .collect()
}

#[test]
#[ignore = "needs a GPU: `just draw`"]
#[expect(
    clippy::cast_precision_loss,
    reason = "pixel coordinates in a frame 256 wide"
)]
fn the_space_dome_draws_stars_and_a_lit_planet() {
    let lumas = space_frame();
    assert_eq!(lumas, space_frame(), "two draws of the same sky differ");
    let [width, height] = SPACE_FRAME.map(|side| side as usize);
    let at = |x: usize, y: usize| lumas[y * width + x];
    // The planet's disc: 0.48 rad round the middle of a 65° field.
    let radius = 0.48_f32.tan() / 32.5_f32.to_radians().tan() * (height as f32) * 0.5;
    let (cx, cy) = (width as f32 * 0.5, height as f32 * 0.5);
    let off = |x: usize, y: usize| {
        (
            (x as f32 + 0.5 - cx) / radius,
            (y as f32 + 0.5 - cy) / radius,
        )
    };
    let mut planet = Vec::new();
    let mut background = Vec::new();
    let (mut lit, mut dark) = (Vec::new(), Vec::new());
    for y in 0..height {
        for x in 0..width {
            let (u, v) = off(x, y);
            let reach = u.hypot(v);
            if reach < 0.9 {
                planet.push(at(x, y));
            } else if reach > 1.15 {
                background.push(at(x, y));
            }
            if v.abs() < 0.3 && (0.55..0.85).contains(&u.abs()) {
                if u > 0.0 {
                    lit.push(at(x, y));
                } else {
                    dark.push(at(x, y));
                }
            }
        }
    }
    let mean = |values: &[f32]| values.iter().sum::<f32>() / values.len().max(1) as f32;
    let (planet, sky) = (mean(&planet), mean(&background));
    let (lit, dark) = (mean(&lit), mean(&dark));
    // A star pixel: over three times the background, and brighter than each
    // of its eight neighbours.
    let mut stars = 0;
    for y in 1..height - 1 {
        for x in 1..width - 1 {
            let (u, v) = off(x, y);
            let here = at(x, y);
            if u.hypot(v) <= 1.15 || here <= 3.0 * sky {
                continue;
            }
            let peak = (-1_isize..=1).all(|dy| {
                (-1_isize..=1).all(|dx| {
                    (dx == 0 && dy == 0)
                        || at(x.wrapping_add_signed(dx), y.wrapping_add_signed(dy)) < here
                })
            });
            stars += usize::from(peak);
        }
    }
    println!(
        "\nspace dome: planet {planet:.4}, background {sky:.5}, lit limb {lit:.4}, dark limb \
         {dark:.4}, {stars} stars"
    );
    assert!(
        planet >= 5.0 * sky,
        "the planet {planet} does not stand out of the sky {sky}"
    );
    assert!(
        stars >= 40,
        "only {stars} isolated stars over three times the sky"
    );
    assert!(
        dark < 0.3 * lit,
        "the night limb {dark} is not under 0.3 of the day limb {lit}"
    );
}

// --------------------------------------------------------------------------
// The light inside a room, and the film over the frame
// --------------------------------------------------------------------------

/// The interior bounce the room cases light a shut-in wall with, cd/m².
const BOUNCE: f32 = 50.0;

/// The albedo of the walls the bounce falls on.
const WALL: f32 = 0.8;

/// Write `frame` to `$ASHLAR_DRAW_STILLS/<name>.png` when that is set, so a
/// report can show what a case drew. A run without it writes nothing.
fn keep_still(name: &str, frame: &Frame) {
    let Some(directory) = std::env::var_os("ASHLAR_DRAW_STILLS") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    std::fs::create_dir_all(&directory).unwrap();
    let bytes: Vec<u8> = frame.pixels.iter().flatten().copied().collect();
    image::RgbaImage::from_raw(SIDE, SIDE, bytes)
        .unwrap()
        .save(directory.join(format!("{name}.png")))
        .unwrap();
}

/// A matte grey wall with nothing on it but what the case is about.
fn plain_wall() -> ashlar_bevy::anti_tiling::AntiTilingMaterial {
    ashlar_bevy::anti_tiling::ashlar_surface(
        StandardMaterial {
            base_color: Color::linear_rgb(WALL, WALL, WALL),
            perceptual_roughness: 1.0,
            ..default()
        },
        None,
    )
}

/// The bounce lights a room the sky gate shuts out, and only that room.
///
/// Two cooked faces in the dark: no key, no ambient. The left one's vertices
/// say the sky never reaches them, the right one's that it is open sky. With
/// no bounce both are black; with one, the shut-in face rises by its albedo
/// times the bounce at the camera's exposure, which is what Bevy's ambient
/// light would have given it, and the open face does not move. Under the old
/// shader the gate took the ambient term out of a room, and nothing put it
/// back: the left face stays black whatever the bounce.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn a_shut_in_wall_takes_the_bounce_and_an_open_one_does_not() {
    use ashlar_bevy::anti_tiling::AshlarInteriorLight;
    let staging = Staging {
        key_lux: Some(0.0),
        cooked_sky: Some([0, 255]),
        ..Staging::default()
    };
    let measure = |bounce: f32| {
        let what = format!("a shut-in and an open wall, bounce {bounce}");
        let mut studio = dark_studio();
        studio.app.insert_resource(AshlarInteriorLight {
            bounce: [bounce; 3],
            ..AshlarInteriorLight::default()
        });
        let frame = draw_staged(
            &what,
            &mut studio,
            Faces {
                left: plain_wall(),
                right: plain_wall(),
            },
            Vec3::Z,
            staging,
        );
        keep_still(&format!("bounce-{bounce}"), &frame);
        let (min, max) = patch_of(LEFT);
        let shut = frame.patch("shut in", min, max);
        let (min, max) = patch_of(RIGHT);
        let open = frame.patch("open", min, max);
        println!("\n{what}:\n  {shut}\n  {open}");
        (shut, open)
    };
    let (dark_shut, dark_open) = measure(0.0);
    let (lit_shut, lit_open) = measure(BOUNCE);
    let exposure = bevy::camera::Exposure::default().exposure();
    let expected = WALL * BOUNCE * exposure;
    for lane in 0..3 {
        let rise = lit_shut.mean[lane] - dark_shut.mean[lane];
        assert!(
            (rise / expected - 1.0).abs() <= 0.15,
            "lane {lane}: the shut-in wall rose by {rise:.5}, the bounce gives {expected:.5}"
        );
        let moved = (lit_open.mean[lane] - dark_open.mean[lane]).abs();
        assert!(
            moved < 1.0 / 255.0,
            "lane {lane}: the open wall moved by {moved:.5} under the bounce"
        );
    }
}

/// `library:window-glass` as a plain material, its far glow kept or taken off.
fn window_pane(glow: bool) -> ashlar_bevy::anti_tiling::AntiTilingMaterial {
    let library = ashlar_material::stdlib::materials();
    let mut definition = library.materials["library:window-glass"].clone();
    if !glow {
        definition.glazing.as_mut().unwrap().glow = [0.0; 3];
    }
    let [r, g, b] = ashlar_material::stdlib::WINDOW_GLASS_COLOUR;
    lobed(
        StandardMaterial {
            base_color: Color::linear_rgb(r, g, b),
            ..default()
        },
        &definition,
    )
}

/// `window_glow` takes a pane's far glow away, and one gives it back whole.
///
/// Two window panes 70 m from the camera, past where the glow has faded in,
/// over the dark clear colour and in the dark: the left one with its glow
/// taken off the definition, the right one as the library ships it. With
/// `window_glow` 0 the two are the same pixel; with 1 the right one is
/// brighter by the glow. The red lane of the library's glow is over one and
/// clips in an eight-bit frame, so green and blue are what is measured.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn window_glow_zero_takes_the_far_glow_away() {
    use ashlar_bevy::anti_tiling::AshlarInteriorLight;
    let staging = Staging {
        key_lux: Some(0.0),
        depth: 62.0,
        ..Staging::default()
    };
    let measure = |window_glow: f32| {
        let what = format!("window glass at 70 m, window_glow {window_glow}");
        let mut studio = dark_studio();
        studio.app.insert_resource(AshlarInteriorLight {
            window_glow,
            ..AshlarInteriorLight::default()
        });
        let frame = draw_staged(
            &what,
            &mut studio,
            Faces {
                left: window_pane(false),
                right: window_pane(true),
            },
            Vec3::Z,
            staging,
        );
        let (min, max) = patch_of(LEFT);
        let bare = frame.patch("no glow", min, max);
        let (min, max) = patch_of(RIGHT);
        let glowing = frame.patch("the library's glow", min, max);
        println!("\n{what}:\n  {bare}\n  {glowing}");
        (bare, glowing)
    };
    let (bare, off) = measure(0.0);
    for lane in 0..3 {
        assert!(
            (off.mean[lane] - bare.mean[lane]).abs() < 1.0 / 255.0,
            "lane {lane}: with window_glow 0 the pane still glows: {off} against {bare}"
        );
    }
    let (bare, on) = measure(1.0);
    let glow = ashlar_material::stdlib::materials().materials["library:window-glass"]
        .glazing
        .as_ref()
        .unwrap()
        .glow;
    for lane in 1..3 {
        let rise = on.mean[lane] - bare.mean[lane];
        assert!(
            (rise / glow[lane] - 1.0).abs() <= 0.15,
            "lane {lane}: the glow added {rise:.4}, the library's is {}",
            glow[lane]
        );
    }
}

/// An interior-mapped pane whose virtual rooms are all dark, so what it shows
/// is the scene's light on their walls.
///
/// The glass is black and reflects nothing of the key: at Bevy's default
/// reflectance its highlight under a 10,000 lux key is a third of what the
/// virtual room shows, and neither it nor the glass's own colour is what
/// `mapped_room_light` is about.
fn mapped_pane() -> ashlar_bevy::anti_tiling::AntiTilingMaterial {
    lobed(
        StandardMaterial {
            base_color: Color::BLACK,
            perceptual_roughness: 0.9,
            reflectance: 0.0,
            ..default()
        },
        &MaterialDefinition {
            roughness: 0.9,
            interior_mapping: Some(ashlar::InteriorMapping {
                night_lit_fraction: 0.0,
                blinds: 0.0,
                ..ashlar::InteriorMapping::default()
            }),
            ..MaterialDefinition::default()
        },
    )
}

/// `mapped_room_light` dims the scene light on a pane's virtual room.
///
/// Two interior-mapped panes under a 10,000 lux key, drawn once at
/// `mapped_room_light` 1 and once at 0.2. The virtual room's walls are
/// albedo, which the key lights as if they were the facade, and at 0.2 they
/// take a fifth of it, so the pane is under 30 % as bright. Measured, it is
/// 20 %.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn mapped_room_light_dims_the_virtual_room() {
    use ashlar_bevy::anti_tiling::AshlarInteriorLight;
    let staging = Staging {
        key_lux: Some(10_000.0),
        ..Staging::default()
    };
    let measure = |mapped_room_light: f32| {
        let what = format!("an interior-mapped pane, mapped_room_light {mapped_room_light}");
        let mut studio = dark_studio();
        studio.app.insert_resource(AshlarInteriorLight {
            mapped_room_light,
            ..AshlarInteriorLight::default()
        });
        let frame = draw_staged(
            &what,
            &mut studio,
            Faces {
                left: mapped_pane(),
                right: mapped_pane(),
            },
            Vec3::new(0.3, 0.4, 1.0).normalize(),
            staging,
        );
        let (min, max) = patch_of(RIGHT);
        let pane = frame.patch("pane", min, max);
        println!("\n{what}:\n  {pane}");
        luma(pane.mean)
    };
    let full = measure(1.0);
    let dim = measure(0.2);
    assert!(
        full > MIN_LIT,
        "the key does not light the virtual room at all: {full:.4}"
    );
    assert!(
        dim < 0.3 * full,
        "at 0.2 the virtual room is {dim:.4}, at 1 it is {full:.4}"
    );
}

/// What a flat-frame case puts on its camera.
#[derive(Resource, Clone, Copy)]
struct FlatFilm(Option<ashlar_bevy::film::AshlarFilm>);

/// The linear grey the flat frame is drawn in.
const FLAT: f32 = 0.5;

/// An unlit grey sheet over the whole view, and the case's film on the camera.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn spawn_flat(
    mut commands: Commands,
    film: Res<FlatFilm>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    cameras: Query<Entity, With<Camera3d>>,
) {
    commands.spawn((
        Mesh3d(meshes.add(Rectangle::new(2.0 * VIEW, 2.0 * VIEW))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::linear_rgb(FLAT, FLAT, FLAT),
            unlit: true,
            ..default()
        })),
        Transform::default(),
    ));
    if let Some(film) = film.0 {
        for camera in &cameras {
            commands.entity(camera).insert(film);
        }
    }
}

/// A flat grey frame, drawn through `film` or with no film on the camera.
fn flat_frame(what: &str, film: Option<ashlar_bevy::film::AshlarFilm>) -> Frame {
    let mut studio = Studio::open(Rig::plain());
    studio
        .app
        .add_plugins(ashlar_bevy::film::AshlarFilmPlugin)
        .insert_resource(FlatFilm(film))
        .add_systems(PostStartup, spawn_flat);
    let frame = studio.draw();
    let errors = studio.pipeline_errors();
    assert!(
        errors.is_empty(),
        "{what}: pipelines failed:\n{}",
        errors.join("\n")
    );
    frame
}

/// The film pass with nothing to do leaves the frame as it was.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn film_off_is_the_identity() {
    let plain = flat_frame("no film", None);
    let off = flat_frame("film off", Some(ashlar_bevy::film::AshlarFilm::OFF));
    let worst = plain
        .pixels
        .iter()
        .zip(&off.pixels)
        .flat_map(|(a, b)| (0..3).map(move |lane| (i16::from(a[lane]) - i16::from(b[lane])).abs()))
        .max()
        .unwrap();
    assert!(
        worst <= 1,
        "the film pass with nothing on moved a pixel by {worst} codes"
    );
    let (min, max) = ([-1.0, -1.0], [1.0, 1.0]);
    let patch = off.patch("flat", min, max);
    assert!(
        (patch.mean[1] - FLAT).abs() < 0.01,
        "the flat frame is not the grey it was drawn in: {patch}"
    );
}

/// The vignette darkens the corners and leaves the centre, and the grain is
/// a trace of noise and not a wash of it.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn film_darkens_the_corners_and_not_the_centre() {
    use ashlar_bevy::film::AshlarFilm;
    let corner = (
        [-VIEW / 2.0, VIEW / 2.0 - 0.1],
        [-VIEW / 2.0 + 0.1, VIEW / 2.0],
    );
    let centre = ([-0.05, -0.05], [0.05, 0.05]);

    let plain = flat_frame("no film", None);
    let vignetted = flat_frame("vignette 0.3", Some(AshlarFilm::new(0.0, 1.0, 0.3, 0.55)));
    let dark = vignetted.patch("corner", corner.0, corner.1);
    println!("\nvignette 0.3 from 0.55:\n  {dark}");
    assert!(
        dark.peak() <= 0.38,
        "a vignette of 0.3 leaves the corner at {dark}"
    );
    let [x0, y0, x1, y1] = pixels_of(centre.0, centre.1);
    for y in y0..y1 {
        for x in x0..x1 {
            let at = (y * SIDE + x) as usize;
            for lane in 0..3 {
                let moved = (i16::from(plain.pixels[at][lane])
                    - i16::from(vignetted.pixels[at][lane]))
                .abs();
                assert!(
                    moved <= 1,
                    "the vignette moved the centre pixel ({x}, {y}) by {moved}"
                );
            }
        }
    }

    let grained = flat_frame("grain 0.04", Some(AshlarFilm::new(0.04, 1.5, 0.0, 1.0)));
    let patch = grained.patch("grain", [-0.5, -0.5], [0.5, 0.5]);
    let deviation = patch.figure * luma(patch.mean);
    println!("\ngrain 0.04 in 1.5 px cells:\n  {patch}\n  deviation {deviation:.4}");
    assert!(
        (0.004..=0.03).contains(&deviation),
        "a grain of 0.04 on a flat {FLAT} frame deviates by {deviation:.4}"
    );
}

/// How far the plain material's red lane must stand above the other two.
///
/// A ratio rather than a colour, so the studio can be relit without this
/// moving. Five, against the seventeen the definition's own lanes are apart
/// once the ambient term is in: comfortably inside what the material says and
/// nowhere near what a wrong material, a white one or an unlit one would give.
const PLAIN_RATIO: f32 = 5.0;

/// The dimmest a lit patch's brightest lane may be, in linear light.
///
/// Between the two things it has to tell apart, with a factor of two either
/// side: on the reference machine the background's brightest lane is 0.010 and
/// the darkest surface any case draws — brick, which is a dark material seen
/// through its own occlusion map — comes to 0.100. Neither number moves with
/// the driver, because the studio has no dither, no tonemapper and no shadow in
/// it.
const MIN_LIT: f32 = 0.05;

/// How much a patch must vary for a surface to count as figured.
///
/// Measured rather than chosen, and centred between what was measured on both
/// sides. On the reference machine a figured surface comes to 0.14 for the
/// brick set over two repeats and 0.56 for the compiled graph; a flat one comes
/// to *zero* — not nearly zero, but zero, because the camera does not dither
/// and an orthographic view of a flat face is one shade. The interesting number
/// is the third: with `swap_fragment` deliberately broken so that the base
/// material draws in the graph's place, that fallback measures 0.024, which is
/// the highest reading anything unfigured has produced here. So the gap this
/// sits in runs from 0.024 to 0.14, and it is placed in the middle of it: about
/// two and a half times the loudest false reading and the same factor below the
/// quietest true one. A quarter of this again is the flatness the plain slab
/// has to stay inside, which is what says the measure means what it claims.
const MIN_FIGURE: f32 = 0.06;

/// The framing arithmetic, with no adapter in it.
///
/// Deliberately *not* `#[ignore]`d, alone in this file, so that `just ci` runs
/// it: every assertion above is a statement about a box of pixels, and a box
/// that had drifted off its slab, run off the frame or overlapped its
/// neighbour would make all of them measurements of something else while still
/// passing. This is the one thing about the studio a machine with no GPU can
/// check.
#[test]
fn the_patches_are_disjoint_and_land_where_the_slabs_stand() {
    let inside = |box_: [u32; 4], what: &str| {
        assert!(box_[0] < box_[2] && box_[1] < box_[3], "{what} is empty");
        assert!(
            box_[2] <= SIDE && box_[3] <= SIDE,
            "{what} runs off the frame: {box_:?}"
        );
    };
    let (min, max) = patch_of(LEFT);
    let plain = pixels_of(min, max);
    let (min, max) = patch_of(RIGHT);
    let figured = pixels_of(min, max);
    let sky = pixels_of(SKY.0, SKY.1);
    inside(plain, "the plain patch");
    inside(figured, "the textured patch");
    inside(sky, "the background band");

    assert!(
        plain[2] <= figured[0],
        "the two patches overlap, so neither measures one material: {plain:?} and {figured:?}"
    );
    // Each patch inside its own slab's face, and the band above both of them.
    for (left, patch, what) in [(LEFT, plain, "plain"), (RIGHT, figured, "textured")] {
        let (min, max) = face_of(left);
        let face = pixels_of(min, max);
        assert!(
            patch[0] >= face[0]
                && patch[2] <= face[2]
                && patch[1] >= face[1]
                && patch[3] <= face[3],
            "the {what} patch is not inside the {what} slab: {patch:?} against {face:?}"
        );
        assert!(
            sky[3] <= face[1],
            "the background band overlaps the {what} slab: {sky:?} against {face:?}"
        );
    }
}

// --------------------------------------------------------------------------
// The impostor: a baked atlas, drawn by the featureless `impostor` module
// --------------------------------------------------------------------------

/// The plain slab again, as an impostor: baked into pictures by
/// `ashlar-impostor` and drawn as one quad by `ImpostorMaterial`.
///
/// Featureless, like the first case, because the impostor module is game half.
/// It brings a shader of its own, so every case asks the pipeline cache for
/// failures, and it runs on every rig the compiled graphs run on and one more:
/// the vertex stage, the main-pass fragment and the prepass entry each meet a
/// real driver under the shader-defs of a plain camera, a depth and normal
/// prepass, a motion-vector prepass, a camera with a G-buffer beside it, and a
/// deferred camera. What each draw has to show is the slab's face where the
/// slab stood, lit and red, the band above it still clear although the quad
/// reaches into it, and nothing where the other slab would have been.
mod impostors {
    use ashlar::{TriangleMesh, glam::DVec3};
    use ashlar_bevy::impostor::{
        ImpostorMaterial, ImpostorPlugin, impostor_images, impostor_material, impostor_quad,
    };
    use ashlar_impostor::{ImpostorPiece, ImpostorRequest, PieceMaterial, bake};

    use super::*;

    /// The slab as a closed box about its own centre, a vertex per face
    /// corner so each face has its own normal.
    fn slab_mesh() -> TriangleMesh {
        let half = DVec3::new(SLAB[0], SLAB[1], SLAB[2]) * 0.5;
        let mut mesh = TriangleMesh::default();
        for normal in [
            DVec3::X,
            DVec3::NEG_X,
            DVec3::Y,
            DVec3::NEG_Y,
            DVec3::Z,
            DVec3::NEG_Z,
        ] {
            let u = if normal.y.abs() > 0.5 {
                DVec3::X
            } else {
                DVec3::Y.cross(normal)
            };
            let v = normal.cross(u);
            let first = u32::try_from(mesh.positions.len()).unwrap();
            for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                mesh.positions.push((normal + u * a + v * b) * half);
                mesh.normals.push(normal);
                mesh.uvs.push([a, b]);
            }
            mesh.indices
                .extend([first, first + 1, first + 2, first, first + 2, first + 3]);
        }
        mesh
    }

    /// Bake the slab and stand its impostor where the plain slab stood.
    fn spawn_impostor(
        mut commands: Commands,
        mut meshes: ResMut<Assets<Mesh>>,
        mut images: ResMut<Assets<Image>>,
        mut materials: ResMut<Assets<ImpostorMaterial>>,
    ) {
        let mesh = slab_mesh();
        let material = PieceMaterial::solid([PLAIN[0], PLAIN[1], PLAIN[2], 1.0]);
        let atlas = bake(&ImpostorRequest {
            pieces: &[ImpostorPiece {
                mesh: &mesh,
                material: &material,
            }],
            frames: 8,
            frame_px: 64,
            hemispherical: true,
            threads: std::num::NonZeroUsize::new(4),
            grade: None,
        })
        .unwrap();
        let maps = atlas.mips();
        let pictures = impostor_images(atlas.size(), &maps.albedo.mips, &maps.normal_depth.mips);
        let material = materials.add(impostor_material(
            &atlas.layout,
            images.add(pictures.albedo),
            images.add(pictures.normal_depth),
        ));
        let [width, _, _] = slab();
        commands.spawn((
            Mesh3d(meshes.add(impostor_quad(&atlas.layout))),
            MeshMaterial3d(material),
            Transform::from_xyz(LEFT + width / 2.0, 0.0, 0.0),
        ));
    }

    fn draw_on(rig: Rig, what: &str) {
        let mut studio = Studio::open(rig);
        studio
            .app
            .add_plugins(ImpostorPlugin)
            .add_systems(Startup, spawn_impostor);
        let frame = studio.draw();
        let errors = studio.pipeline_errors();
        assert!(
            errors.is_empty(),
            "the impostor's pipelines failed on {what}:\n{}",
            errors.join("\n")
        );

        let sky = frame.patch("background", SKY.0, SKY.1);
        let (min, max) = patch_of(LEFT);
        let face = frame.patch("impostor", min, max);
        let (min, max) = patch_of(RIGHT);
        let empty = frame.patch("empty", min, max);
        println!("\nimpostor, {what}:\n  {sky}\n  {face}\n  {empty}");

        assert!(
            sky.clear > 0.99,
            "the band above the impostor is not clear, so its cut-out did not cut: {sky}"
        );
        assert!(
            empty.clear > 0.99,
            "something drew where nothing stands: {empty}"
        );
        assert!(
            face.clear < 0.01,
            "the impostor did not reach the frame: {face}"
        );
        assert!(
            face.peak() > MIN_LIT,
            "the impostor drew something too dark to be lit: {face}"
        );
        assert!(
            face.mean[0] > PLAIN_RATIO * face.mean[1] && face.mean[0] > PLAIN_RATIO * face.mean[2],
            "the impostor is not the colour of what it was baked from: {face}"
        );
    }

    #[test]
    #[ignore = "needs a GPU: `just draw`"]
    fn an_impostor_reaches_the_frame() {
        draw_on(Rig::plain(), "no prepass");
    }

    #[test]
    #[ignore = "needs a GPU: `just draw`"]
    fn an_impostor_draws_behind_a_depth_and_normal_prepass() {
        draw_on(Rig::prepass(), "a depth and normal prepass");
    }

    #[test]
    #[ignore = "needs a GPU: `just draw`"]
    fn an_impostor_draws_behind_a_motion_vector_prepass() {
        draw_on(Rig::motion(), "a motion-vector prepass");
    }

    #[test]
    #[ignore = "needs a GPU: `just draw`"]
    fn an_impostor_draws_forward_beside_a_deferred_prepass() {
        draw_on(Rig::beside_deferred(), "a camera with a G-buffer");
    }

    #[test]
    #[ignore = "needs a GPU: `just draw`"]
    fn an_impostor_draws_forward_on_a_deferred_camera() {
        draw_on(Rig::deferred(), "a deferred camera");
    }
}

// --------------------------------------------------------------------------
// The compiled cases: a graph, a driver, and a prepass
// --------------------------------------------------------------------------

/// A compiled `Surface::Shader`, drawn for real.
///
/// Behind `shader` because that is the feature the whole path lives behind, and
/// in this file rather than in `tests/shaders.rs` because that file is
/// deliberately deviceless: it checks that the right text is registered under
/// the right id and stops where a pipeline would begin.
#[cfg(feature = "shader")]
mod compiled {
    use ashlar_bevy::{
        runtime_bake::{BakeCache, Baker},
        shader::{
            GraphShaders, ProceduralMaterial, ProceduralMaterialPlugin, ShaderContext,
            create_shader_material,
        },
    };
    use ashlar_material::{
        Input, MaterialGraph, MaterialGraphLibrary, Param, PbrOutput,
        nodes::{Blend, BlendMode, Noise},
    };
    use bevy::shader::Shader;

    use super::*;

    /// Texels per repeat the static half is baked at.
    ///
    /// The smallest a bake takes. What this case is about is the *fragment*,
    /// and the bound textures under it only have to exist.
    const TEXELS: u32 = 256;

    /// Rows the static bake divides across, explicit and bounded for the reason
    /// every other bake in this workspace states.
    const THREADS: Option<std::num::NonZeroUsize> = std::num::NonZeroUsize::new(4);

    /// The graph the compiled cases draw: a static field under a live tint.
    ///
    /// The smallest thing that is really a compiled surface. `tint` is live, so
    /// the partition cannot fold it away and the multiply survives into the
    /// fragment; `grain` is static, so there is a bound texture to read and the
    /// answer *varies across the face* — which is what lets the same
    /// [`MIN_FIGURE`] that catches a missing brick map catch a fragment that
    /// never ran.
    fn graph() -> MaterialGraph {
        MaterialGraph::builder("test:draw")
            .param(Param::color("tint", [0.25, 0.8, 0.35]).live())
            .node("grain", Noise::value().period(8))
            .node(
                "surface",
                Blend::new(BlendMode::Multiply, "grain", Input::param("tint")),
            )
            .output(
                PbrOutput::new()
                    .base_color("surface")
                    .roughness("grain")
                    .height("grain")
                    .normal_strength(0.01),
            )
            .into_graph()
    }

    /// The one slab the compiled cases draw, and the graph to dress it with.
    #[derive(Resource)]
    struct Compiled {
        mesh: ashlar::TriangleMesh,
        graphs: MaterialGraphLibrary,
    }

    /// Compile the graph and spawn the slab wearing it.
    ///
    /// The mesh goes up through [`ashlar_bevy::mesh`] rather than through a
    /// Bevy primitive on purpose: a generated fragment reads the tangent frame
    /// and the cut flag the `ashlar` mesh carries, and a cuboid built by
    /// `bevy_mesh` carries neither.
    #[expect(
        clippy::too_many_arguments,
        reason = "compiling a graph takes four asset stores and two registries, and a system \
                  asks for what it takes"
    )]
    fn spawn_compiled(
        mut commands: Commands,
        compiled: Res<Compiled>,
        mut meshes: ResMut<Assets<Mesh>>,
        mut images: ResMut<Assets<Image>>,
        mut shaders: ResMut<Assets<Shader>>,
        mut registry: ResMut<GraphShaders>,
        mut cache: ResMut<BakeCache>,
        mut materials: ResMut<Assets<ProceduralMaterial>>,
    ) -> Result {
        let definition = ashlar::MaterialDefinition {
            tile_metres: [TILE, TILE],
            surface: ashlar::Surface::Shader {
                graph: "test:draw".to_owned(),
                params: std::collections::BTreeMap::new(),
            },
            ..ashlar::MaterialDefinition::default()
        };
        let material = create_shader_material(
            &definition,
            &mut ShaderContext {
                graphs: &compiled.graphs,
                cache: &mut cache,
                images: &mut images,
                shaders: &mut shaders,
                registry: &mut registry,
                resolution: Some(TEXELS),
                threads: THREADS,
                baker: Baker::Cpu,
            },
        )?;
        commands.spawn((
            Mesh3d(meshes.add(ashlar_bevy::mesh(&compiled.mesh)?)),
            MeshMaterial3d(materials.add(material)),
            slab_at(RIGHT),
        ));
        Ok(())
    }

    /// The studio with one compiled slab in it, on whichever camera.
    fn studio(rig: Rig) -> Studio {
        let mut library = MaterialGraphLibrary::default();
        library.insert(graph());
        let meshed = mesh_building(
            &Building::builder("test:compiled")
                .part(
                    Part::builder("slab")
                        .element(Element::new("face", Geometry::cuboid(SLAB), "surface"))
                        .build()
                        .expect("a slab is a valid part"),
                )
                .instance(Instance::new("slab", "slab"))
                .material("surface", "test:draw")
                .build()
                .expect("a slab is a valid building"),
            &ManifoldMesher::default(),
        )
        .expect("the slab meshes");
        let mesh = meshed.parts["slab"]
            .first()
            .expect("the slab has one batch")
            .mesh
            .clone();
        let mut studio = Studio::open(rig);
        studio
            .app
            .add_plugins(ProceduralMaterialPlugin)
            .insert_resource(Compiled {
                mesh,
                graphs: library,
            })
            .add_systems(Startup, spawn_compiled);
        studio
    }

    /// A compiled graph, drawn through the forward path with a prepass in front
    /// of it.
    ///
    /// The case that matters most in this file. Nothing else anywhere assembles
    /// the generated WGSL for real: `ashlar-material` parses its own output
    /// with `naga`, and `tests/shaders.rs` checks the text was registered, but
    /// the text is a `naga_oil` module with `#import bevy_pbr::` in it and what
    /// it is finally compiled against is Bevy's own shader defs for the
    /// pipeline being specialised. A def this crate did not expect, an import
    /// that moved, a binding at a number Bevy now uses — every one of those is
    /// a pipeline that fails here and nowhere else.
    ///
    /// The prepass is on the camera deliberately: `specialize` is called once
    /// per stage, and only a camera with a `DepthPrepass` makes Bevy ask for
    /// the *prepass* entry. Without it half the generated text would never be
    /// compiled by anything.
    #[test]
    #[ignore = "needs a GPU: `just draw`"]
    fn a_compiled_graph_draws_through_a_camera_with_a_prepass() {
        let mut studio = studio(Rig::prepass());
        let frame = studio.draw();
        let errors = studio.pipeline_errors();

        let sky = frame.patch("background", SKY.0, SKY.1);
        let (min, max) = patch_of(RIGHT);
        let surface = frame.patch("compiled slab", min, max);
        println!("\na compiled graph, forward with a prepass:\n  {sky}\n  {surface}");

        assert!(
            errors.is_empty(),
            "pipelines failed:\n{}",
            errors.join("\n")
        );
        assert!(
            sky.clear > 0.99,
            "the band above the slab is not the clear colour: {sky}"
        );
        assert!(
            surface.clear < 0.01,
            "the compiled slab did not draw: {surface}"
        );
        assert!(
            surface.peak() > MIN_LIT,
            "the compiled slab drew something too dark to be a lit surface: {surface}"
        );
        assert!(
            !is_magenta(surface.mean),
            "the compiled slab drew the colour Bevy draws when something is missing: {surface}"
        );
        assert!(
            surface.figure > MIN_FIGURE,
            "the compiled slab is flat, so the generated fragment never ran and what drew \
             was the base material's constants: {surface}"
        );
    }

    /// The same graph, still forward, on a camera that also runs a deferred
    /// prepass.
    ///
    /// The half of 9be70ae that is easy to get wrong in the other direction.
    /// `DEFERRED_PREPASS` is pushed into the **main pass** of every material
    /// drawn on a camera that has a `DeferredPrepass`, whether or not that
    /// material is deferred — so a swap that stepped aside for that def alone
    /// would stop swapping here, and a forward surface standing next to a
    /// deferred one would quietly lose its graph. Only the two defs *together*
    /// name the deferred prepass pipeline.
    ///
    /// So this asserts the same figure the plain forward case does. A picture
    /// that went flat here is the over-correction.
    #[test]
    #[ignore = "needs a GPU: `just draw`"]
    fn a_forward_graph_keeps_its_shader_beside_a_deferred_prepass() {
        let mut studio = studio(Rig::beside_deferred());
        let frame = studio.draw();
        let errors = studio.pipeline_errors();

        let (min, max) = patch_of(RIGHT);
        let surface = frame.patch("compiled slab", min, max);
        println!("\na compiled graph, forward beside a deferred prepass:\n  {surface}");

        assert!(
            errors.is_empty(),
            "pipelines failed:\n{}",
            errors.join("\n")
        );
        assert!(
            surface.clear < 0.01,
            "the compiled slab did not draw: {surface}"
        );
        assert!(
            surface.figure > MIN_FIGURE,
            "the compiled slab went flat on a camera whose main pass merely mentions the \
             deferred prepass, so the swap is standing aside for a def that names the main \
             pass too: {surface}"
        );
    }

    /// The same graph drawn deferred, which is 9be70ae's own case.
    ///
    /// The generated prepass writes a normal and a motion vector and no
    /// G-buffer, so swapping it into the deferred prepass produced a fragment
    /// with a lighting-pass id of zero — which the deferred lighting pass does
    /// not light, and the surface vanished. The swap now steps aside there and
    /// `StandardMaterial`'s own deferred fragment draws instead: plainer than
    /// the graph, and *visible*, which is the half of the trade worth keeping.
    ///
    /// So this asserts visibility and not figure. A deferred camera that learns
    /// to draw the graph itself one day should not fail here for doing better.
    #[test]
    #[ignore = "needs a GPU: `just draw`"]
    fn a_compiled_graph_is_still_visible_on_a_deferred_camera() {
        let mut studio = studio(Rig::deferred());
        let frame = studio.draw();
        let errors = studio.pipeline_errors();

        let sky = frame.patch("background", SKY.0, SKY.1);
        let (min, max) = patch_of(RIGHT);
        let surface = frame.patch("compiled slab", min, max);
        println!("\na compiled graph, deferred:\n  {sky}\n  {surface}");

        assert!(
            errors.is_empty(),
            "pipelines failed:\n{}",
            errors.join("\n")
        );
        assert!(
            sky.clear > 0.99,
            "the band above the slab is not the clear colour, so the deferred lighting pass \
             wrote where nothing stands: {sky}"
        );
        assert!(
            surface.clear < 0.01,
            "the compiled slab vanished on a deferred camera, which is the bug 9be70ae \
             fixed: {surface}"
        );
        assert!(
            surface.peak() > MIN_LIT,
            "the compiled slab drew something too dark to be a lit surface: {surface}"
        );
        assert!(
            !is_magenta(surface.mean),
            "the compiled slab drew the colour Bevy draws when something is missing: {surface}"
        );
    }
}

/// The baked lawn the strand case grows, as an asset key under [`assets`].
///
/// The default library's grass, written by the content step, because the
/// point of the case is that a *shipped* file draws.
#[cfg(feature = "strands")]
const LAWN: &str = "materials/library/grass/set.strands";

/// How much of the shipped lawn the strand case grows.
///
/// A third, which is the `StrandSettings::density` cut applied at full detail.
/// The whole set is a quarter of a million strands over a two-metre repeat and
/// this case wants a picture rather than a benchmark.
#[cfg(feature = "strands")]
const LAWN_DENSITY: f32 = 0.35;

/// How many times life size the lawn is drawn.
///
/// A blade of `library:grass` is forty millimetres, which at this studio's
/// [`VIEW`] over [`SIDE`] pixels is two and a half pixels: a frame in which
/// "the blades reached above the ground" and "the ground is one pixel taller
/// than this file thinks" are the same measurement. Twenty times is eight
/// hundred millimetres, which is fifty pixels, and it is exactly what an
/// orthographic camera standing twenty times closer would see — the lawn is not
/// distorted by it, only magnified.
#[cfg(feature = "strands")]
const LAWN_ZOOM: f32 = 20.0;

/// The strip of ground the lawn grows on, in metres: across, and *deep*.
///
/// Narrow in depth on purpose. The camera is orthographic and square on, so
/// every blade in the strip's depth projects into the same band of pixels; a
/// square metre of lawn would stack a hundred rows of blades into that band and
/// draw a green rectangle, which is a picture that cannot tell grass from
/// paint. A hand's breadth of depth leaves the band with blades in it and sky
/// between them, which is what [`Patch::figure`] then has something to measure.
#[cfg(feature = "strands")]
const LAWN_STRIP: [f64; 2] = [2.0, 0.12];

/// The canopy band, in metres after [`LAWN_ZOOM`].
///
/// Well clear of the ground, which is at zero, so everything in here was drawn
/// by something *standing up* off it. This is where the silhouette lives:
/// blades with background between them.
#[cfg(feature = "strands")]
const CANOPY: ([f32; 2], [f32; 2]) = ([-1.2, 0.20], [1.2, 0.60]);

/// The band the roots are in, where a lawn is at its densest.
///
/// The colour claim is measured here rather than in the canopy, and the reason
/// is arithmetic rather than taste: the canopy is four fifths background, and
/// this studio's clear colour is itself green over red by more than three, so a
/// ratio taken up there would be mostly a measurement of the sky.
#[cfg(feature = "strands")]
const ROOTS: ([f32; 2], [f32; 2]) = ([-1.2, 0.02], [1.2, 0.14]);

/// The band the ground itself fills, which is the control for the one above:
/// the lawn is lit and reaches the frame at all.
#[cfg(feature = "strands")]
const BED: ([f32; 2], [f32; 2]) = ([-1.2, -0.34], [1.2, -0.12]);

/// Where the lawn does not reach: a blade is forty millimetres and this is a
/// metre and a half above the bed.
#[cfg(feature = "strands")]
const OVER: ([f32; 2], [f32; 2]) = ([-1.2, 1.4], [1.2, 1.9]);

/// One strip of ground, as a mesh a strand set is planted on.
///
/// Built by hand rather than meshed from a building, because that is what the
/// case is about: a game holds triangles from somewhere — a heightfield, a
/// terrain streamer, a mesh off disk — and grows a baked lawn on them without
/// any of `ashlar`'s geometry half being involved. The UVs are in **metres**,
/// which is what `ashlar` measures them in; `StrandSurface` divides them by the
/// definition's own `tile_metres`.
#[cfg(feature = "strands")]
fn lawn_ground() -> ashlar::TriangleMesh {
    use ashlar::glam::DVec3;

    let [across, deep] = LAWN_STRIP;
    let corner = |x: f64, z: f64| DVec3::new(x, 0.0, z);
    let mut surface = ashlar::TriangleMesh::default();
    for (a, b, c) in [
        ((0.0, 0.0), (across, 0.0), (across, deep)),
        ((0.0, 0.0), (across, deep), (0.0, deep)),
    ] {
        surface.push_triangle(
            [
                corner(a.0 - across * 0.5, a.1),
                corner(b.0 - across * 0.5, b.1),
                corner(c.0 - across * 0.5, c.1),
            ],
            [DVec3::Y; 3],
            [[a.0, a.1], [b.0, b.1], [c.0, c.1]],
            ashlar::FaceSource::BODY,
        );
    }
    surface
}

/// The definition the lawn is grown from: no graph anywhere in it.
///
/// A `Plain` surface, which is the strongest form of the claim — there is no
/// material graph named, no `baked_from` to recover one through, and no texture
/// set either. What the definition says about strands is which layers, how many
/// of them, and the file they are in.
#[cfg(feature = "strands")]
fn lawn_definition() -> MaterialDefinition {
    MaterialDefinition {
        // The repeat `library:grass` was drawn for. The set's roots are in UV
        // over one repeat, so this is what turns them into metres of strip.
        tile_metres: [2.0, 2.0],
        strands: Some(
            ashlar::StrandSettings::new(["blades", "fibres", "stragglers"])
                .density(LAWN_DENSITY)
                .cast_shadows(false)
                .baked_set(LAWN),
        ),
        ..MaterialDefinition::default()
    }
}

/// The bytes of the shipped lawn, read once and handed to the spawn system.
#[cfg(feature = "strands")]
#[derive(Resource)]
struct Lawn(Vec<u8>);

/// Grow the baked lawn on the strip, and stand a bed under it.
///
/// The whole of what a game does, and every line of it is the game half: read
/// the file, plant it, upload the chunks. No `ashlar-material` is linked into
/// this build's library at all — the test binary has it as a dev-dependency for
/// the *other* cases, and nothing here touches it.
#[cfg(feature = "strands")]
#[expect(
    clippy::cast_possible_truncation,
    reason = "the strip's width is a small authored number, clamped before the cast"
)]
fn grow_lawn(
    mut commands: Commands,
    lawn: Res<Lawn>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    use ashlar_bevy::strands::{StrandContext, StrandSets, create_strands, strand_material};

    let definition = lawn_definition();
    let sets = StrandSets::read(LAWN, &lawn.0).expect("the shipped lawn reads");
    let mut cards = ashlar_bevy::cards::CardCache::new();
    let mut cx = StrandContext::new(&mut images, &mut cards);
    let grown = create_strands(&definition, &lawn_ground(), &sets, &mut cx)
        .expect("the shipped lawn grows on the strip");

    // The bed, so that the band under the blades is a lit surface rather than
    // the clear colour: a dark earth slab whose top face is exactly the plane
    // the roots were planted on.
    let bed = materials.add(StandardMaterial {
        base_color: Color::linear_rgb(0.06, 0.045, 0.03),
        perceptual_roughness: 1.0,
        ..default()
    });
    // Wide enough to fill the frame and no deeper than the strip it stands
    // under. The depth is the part that matters: the camera is eight metres
    // out along `+z`, so a bed as deep as it is wide would reach past it and
    // the frame would be the inside of a box.
    // The strip's own width, in the `f32` the render layer deals in: the
    // `f64`-to-`f32` boundary is here as it is everywhere else in this stack.
    let across = LAWN_STRIP[0].abs().min(f64::from(f32::MAX)) as f32;
    let deep = LAWN_STRIP[1].abs().min(f64::from(f32::MAX)) as f32;
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(across * LAWN_ZOOM * 4.0, 0.4, deep * LAWN_ZOOM))),
        MeshMaterial3d(bed),
        Transform::from_xyz(0.0, -0.2, 0.0),
    ));

    let mut strands = 0;
    let mut triangles = 0;
    for layer in grown {
        let material = materials.add(strand_material(&definition, layer.roughness));
        strands += layer.strands;
        triangles += layer.triangles;
        // Level zero only. The definition names no `lod_metres`, so that is the
        // one level there is, and it is drawn at every distance.
        for level in &layer.levels {
            for chunk in &level.chunks {
                commands.spawn((
                    Mesh3d(meshes.add(chunk.mesh.clone())),
                    MeshMaterial3d(material.clone()),
                    // The chunk's mesh is written relative to its own origin,
                    // so the origin goes in the transform — and the zoom goes
                    // on both, which is what makes it a camera move rather than
                    // a distortion.
                    Transform::from_translation(Vec3::from_array(chunk.origin) * LAWN_ZOOM)
                        .with_scale(Vec3::splat(LAWN_ZOOM)),
                ));
            }
        }
    }
    println!("  grew {strands} strands, {triangles} triangles from {LAWN}");
    assert!(strands > 0, "the shipped lawn planted nothing on the strip");
}

/// A lawn read off disk, grown on a bare strip of ground, reaching the frame.
///
/// The claim of the whole 2026-09-20 change, drawn: a build with **no graph
/// engine in it** takes a file, plants it on triangles it made itself, and what
/// comes back is grass standing above the ground it grows on.
///
/// Four questions, and each one is a different way for that to be broken while
/// the rest of the suite passes:
///
/// 1. **The band above the ground is no longer background.** Which is the
///    whole claim: a set that failed to read, a placement that planted nothing,
///    or chunks that never reached the render world all end here as a frame
///    that is still the colour it was cleared to. Setting
///    [`LAWN_DENSITY`] to zero is what this looks like when it fails, and it
///    fails only this assertion.
/// 2. **The band is not a solid wall either.** A lawn seen side on is blades
///    with sky between them. A strip this narrow cannot stack enough rows to
///    fill the band, so a band that *is* full is a green rectangle — which is
///    what a card, a bad atlas or a mesh with its widths blown up would draw.
/// 3. **The band is figured.** The same thing said the other way and the
///    harder one to fake: a field of thin lit blades against a dark background
///    has a large luminance deviation, and a flat surface has none.
/// 4. **It is green, and the green came out of the file.** A strand carries its
///    own root-to-tip colour as a vertex attribute and [`strand_material`]
///    binds white, so the only place that colour can have come from is the
///    twenty-three floats a strand was read back as.
#[cfg(feature = "strands")]
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn a_baked_lawn_grows_on_a_bare_strip_and_stands_above_it() {
    let bytes = std::fs::read(std::path::Path::new(assets()).join(LAWN))
        .expect("the content step wrote the lawn");
    let mut studio = Studio::open(Rig::plain());
    studio
        .app
        .insert_resource(Lawn(bytes))
        .add_systems(Startup, grow_lawn);
    let frame = studio.draw();

    let over = frame.patch("above the lawn", OVER.0, OVER.1);
    let canopy = frame.patch("the canopy", CANOPY.0, CANOPY.1);
    let roots = frame.patch("down at the roots", ROOTS.0, ROOTS.1);
    let bed = frame.patch("the bed under them", BED.0, BED.1);
    println!("\nbaked strands, no graph engine:\n  {over}\n  {canopy}\n  {roots}\n  {bed}");

    assert!(
        over.clear > 0.99,
        "something drew a metre and a half above a forty-millimetre lawn, so the camera is not \
         framing what this file thinks it is: {over}"
    );
    assert!(
        bed.clear < 0.01,
        "the bed under the lawn did not draw, so the band above it is being measured against \
         nothing: {bed}"
    );
    assert!(
        canopy.clear < MOST_SKY,
        "the band above the ground is still background: nothing grew out of the baked set. \
         {canopy}"
    );
    assert!(
        canopy.clear > LEAST_SKY,
        "the band above the ground is solid, so what drew is a green rectangle rather than a \
         field of blades: {canopy}"
    );
    assert!(
        canopy.figure > MIN_FIGURE,
        "the band above the ground is flat, so what drew is not blades: {canopy}"
    );
    assert!(
        roots.clear < MOST_ROOT_SKY,
        "the lawn is as thin at the roots as it is at the tips, so what grew is not a lawn: \
         {roots}"
    );
    assert!(
        roots.mean[1] > LAWN_GREEN * roots.mean[0] && roots.mean[1] > LAWN_GREEN * roots.mean[2],
        "the blades are not green, and a strand's colour is a vertex attribute the file \
         carried — so the twenty-three floats did not come back: {roots}"
    );
}

/// The most of the canopy band that may still be background.
///
/// Measured rather than chosen, and the gap it sits in is narrow in absolute
/// terms and absolute in every other sense. The shipped lawn on this strip
/// leaves 92.2 % of the canopy band untouched, because a canopy seen side on is
/// mostly sky; a band with no lawn in it leaves **exactly** 100 %, not nearly —
/// the studio does not dither and the clear colour is the clear colour. So this
/// sits between the two at 98 %, and what it separates is "some grass reached
/// up here" from "nothing did".
#[cfg(feature = "strands")]
const MOST_SKY: f32 = 0.98;

/// The least of it that must still be background.
///
/// Below this the band is filled rather than figured, which is what a card or a
/// mesh with its widths blown up would draw.
#[cfg(feature = "strands")]
const LEAST_SKY: f32 = 0.05;

/// The most of the *root* band that may still be background.
///
/// A lawn is a canopy: what is at the bottom of it is nearly solid and what is
/// at the top is a scatter of tips, and a root band as empty as the canopy is a
/// handful of blades rather than a lawn. The shipped lawn measures 47.6 % here
/// against the canopy's 92.2 %, so this is placed well clear of the first and
/// well clear of the second.
#[cfg(feature = "strands")]
const MOST_ROOT_SKY: f32 = 0.75;

/// How far a lit blade's green lane must stand above its red and blue.
///
/// A ratio rather than a colour, so the studio can be relit without this
/// moving, and measured on both sides. The shipped lawn comes to 1.23 over red
/// in the root band and 3.2 over blue; a white or grey lawn in the same band
/// would come to about 1.0 over both, because a white key light moves every
/// lane by the same factor and the only thing left tilting the mean is the
/// background. Red is the binding one and this sits halfway between the two
/// readings.
///
/// What it says, once it holds, is that the *colour came out of the file*: a
/// strand carries its own root-to-tip gradient as a vertex attribute,
/// [`strand_material`](ashlar_bevy::strands::strand_material) binds white, and
/// there is nowhere else for green to have come from.
#[cfg(feature = "strands")]
const LAWN_GREEN: f32 = 1.12;

// --------------------------------------------------------------------------
// The surface quality and the terrain's four-way blend
// --------------------------------------------------------------------------

/// The studio with the brick drawn anti-tiled at `quality`, the lattice on or
/// off and parallax at `depth`, and both slabs turned away from the camera so
/// a parallax march has a slant to offset along.
fn quality_frame(
    what: &str,
    quality: ashlar_bevy::anti_tiling::SurfaceQuality,
    stochastic: bool,
    depth: f32,
) -> Frame {
    let mut library = library();
    let brick = library
        .materials
        .get_mut("test:brick")
        .expect("the studio library has its brick");
    brick.anti_tiling = Some(ashlar::AntiTiling {
        stochastic,
        rotate: true,
        ..ashlar::AntiTiling::default()
    });
    brick.parallax_depth = depth;
    let mut studio = Studio::open(Rig::plain());
    studio
        .app
        .insert_resource(quality)
        .add_plugins(ashlar_bevy::anti_tiling::AntiTilingPlugin)
        .insert_resource(Shell {
            meshed: mesh_building(
                &building(false).expect("the studio is a valid building"),
                &ManifoldMesher::default(),
            )
            .expect("the studio meshes"),
            library,
        })
        .add_systems(Startup, spawn)
        .add_systems(Update, |mut slabs: Query<&mut Transform, With<Mesh3d>>| {
            for mut slab in &mut slabs {
                slab.rotation = Quat::from_rotation_y(SLANT);
            }
        });
    let frame = studio.draw();
    let errors = studio.pipeline_errors();
    assert!(
        errors.is_empty(),
        "{what}: pipelines failed:\n{}",
        errors.join("\n")
    );
    frame
}

/// How far the slabs are turned from facing the camera, in radians.
const SLANT: f32 = 0.9;

/// The parallax depth the quality case asks for, in metres: deep enough that
/// the march moves the brick by several pixels at [`SLANT`].
const QUALITY_DEPTH: f32 = 0.08;

/// The largest difference between two frames in any lane, in eight-bit codes,
/// and the mean over every lane.
fn frame_difference(left: &Frame, right: &Frame) -> (u8, f32) {
    let mut largest = 0_u8;
    let mut sum = 0_u64;
    for (ours, theirs) in left.pixels.iter().zip(&right.pixels) {
        for lane in 0..3 {
            let difference = ours[lane].abs_diff(theirs[lane]);
            largest = largest.max(difference);
            sum += u64::from(difference);
        }
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "a sum of codes over a 256-pixel-square frame, far inside f32"
    )]
    let mean = sum as f32 / (left.pixels.len() * 3) as f32;
    (largest, mean)
}

/// `SurfaceQuality::HANDHELD` draws a material that asks for the lattice and
/// for parallax exactly as the full shader draws one that asks for neither.
///
/// The two controls say each feature moves this frame at all, so the equality
/// cannot pass because neither showed: the lattice on its own, and parallax on
/// its own, each against the material that asks for neither.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn the_handheld_quality_draws_a_surface_without_its_lattice_and_parallax() {
    use ashlar_bevy::anti_tiling::SurfaceQuality;

    let plain = quality_frame("neither, full", SurfaceQuality::FULL, false, 0.0);
    let lattice = quality_frame("lattice, full", SurfaceQuality::FULL, true, 0.0);
    let parallax = quality_frame("parallax, full", SurfaceQuality::FULL, false, QUALITY_DEPTH);
    let handheld = quality_frame(
        "both, handheld",
        SurfaceQuality::HANDHELD,
        true,
        QUALITY_DEPTH,
    );
    let (_, by_lattice) = frame_difference(&plain, &lattice);
    let (_, by_parallax) = frame_difference(&plain, &parallax);
    let (largest, mean) = frame_difference(&plain, &handheld);
    println!(
        "  the lattice moves the frame by {by_lattice:.3} codes, parallax by \
         {by_parallax:.3}; handheld against neither: largest {largest}, mean {mean:.4}"
    );
    assert!(
        by_lattice > 0.5,
        "the lattice does not move this frame, so the comparison below proves nothing"
    );
    assert!(
        by_parallax > 0.2,
        "parallax does not move this frame, so the comparison below proves nothing"
    );
    assert!(
        largest <= 1,
        "the handheld quality drew the lattice or the parallax: largest difference \
         {largest} codes, mean {mean:.4}"
    );
}

/// The splatted slab with the same four weights at every vertex and four plain
/// layers, red, green, blue and white, so the frame's colour says what share
/// of each layer the blend drew. Answers the slab's mean colour.
fn four_way_mean(weights: [u8; 4]) -> [f32; 3] {
    let root = std::path::Path::new(assets());
    let name = format!(
        "four_way_{}_{}_{}_{}",
        weights[0], weights[1], weights[2], weights[3]
    );
    let mut prop = build_splat_prop(3);
    let mesh = &mut prop.levels[0].pieces[0].mesh;
    let count = mesh.positions.len();
    mesh.attributes.insert(
        "ashlar:splat".to_owned(),
        ashlar::VertexData::U32(vec![u32::from_le_bytes(weights); count]),
    );
    let prop_path = root.join(format!("buildings/{name}.ashlar"));
    let library_path = root.join(format!("materials/{name}.materials.ron"));
    std::fs::create_dir_all(prop_path.parent().unwrap()).unwrap();
    std::fs::write(
        &prop_path,
        prop.write_cooked(&ashlar_content::mikktspace_tangents)
            .unwrap(),
    )
    .unwrap();
    let colours = [
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 1.0, 1.0],
    ];
    let mut materials: std::collections::BTreeMap<String, MaterialDefinition> = colours
        .iter()
        .enumerate()
        .map(|(index, colour)| {
            (
                format!("test:layer-{index}"),
                MaterialDefinition {
                    base_color: *colour,
                    roughness: 1.0,
                    surface: Surface::Plain,
                    ..MaterialDefinition::default()
                },
            )
        })
        .collect();
    materials.insert(
        "test:splat-terrain".to_owned(),
        MaterialDefinition {
            base_color: [1.0, 1.0, 1.0],
            roughness: 1.0,
            anti_tiling: Some(ashlar::AntiTiling {
                stochastic: false,
                macro_strength: 0.0,
                ..ashlar::AntiTiling::default()
            }),
            terrain_splat: Some(ashlar::TerrainSplat {
                layers: std::array::from_fn(|index| format!("test:layer-{index}")),
                height_sharpness: 0.05,
                triplanar_rock: false,
            }),
            ..MaterialDefinition::default()
        },
    );
    std::fs::create_dir_all(library_path.parent().unwrap()).unwrap();
    std::fs::write(
        &library_path,
        ron::to_string(&MaterialLibrary {
            materials: materials.into_iter().collect(),
        })
        .unwrap(),
    )
    .unwrap();
    let building = format!("buildings/{name}.ashlar");
    let library = format!("materials/{name}.materials.ron");
    let mut studio = Studio::open(Rig::plain());
    studio
        .app
        .add_plugins(ashlar_bevy::baked::AshlarPlugin::default())
        .add_systems(
            Startup,
            move |mut commands: Commands, server: Res<AssetServer>| {
                commands.spawn(ashlar_bevy::baked::AshlarBuilding {
                    building: server.load(building.clone()),
                    materials: server.load(library.clone()),
                });
            },
        );
    let frame = studio.draw();
    let errors = studio.pipeline_errors();
    let _ = std::fs::remove_file(&prop_path);
    let _ = std::fs::remove_file(&library_path);
    assert!(
        errors.is_empty(),
        "pipelines failed:\n{}",
        errors.join("\n")
    );
    let slab = frame.patch("four-way slab", [-1.2, -0.5], [1.2, 0.5]);
    println!("  weights {weights:?}: {slab}");
    assert!(slab.clear < 0.01, "nothing was drawn: {slab}");
    slab.mean
}

/// A terrain blends every layer that has weight, in proportion to it.
///
/// Four plain layers at fixed weights over the whole slab: red, green, blue and
/// white. White alone gives the lit level of a full share, and each case's
/// channel is that level times the share of the layers that carry the channel,
/// which is its own colour's weight and white's. The two near-ties differ by
/// one byte of weight moved between two layers and must both come out
/// neutral, which a blend that dropped a layer at a tie would not.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn a_four_way_terrain_blend_draws_every_layer_by_its_weight() {
    let white = four_way_mean([0, 0, 0, 255]);
    let level = white[0];
    assert!(
        level > 0.3 && (white[0] - white[2]).abs() < 0.01,
        "the white layer alone is not a lit white: {white:?}"
    );
    for weights in [
        [51, 51, 51, 102],
        [102, 77, 51, 25],
        [65, 63, 64, 63],
        [64, 65, 63, 63],
    ] {
        let mean = four_way_mean(weights);
        let total: f32 = weights.iter().map(|&weight| f32::from(weight)).sum();
        for channel in 0..3 {
            let share = (f32::from(weights[channel]) + f32::from(weights[3])) / total;
            let expected = level * share;
            assert!(
                (mean[channel] - expected).abs() < FOUR_WAY_SLACK,
                "weights {weights:?}: channel {channel} is {:.3}, where its share of \
                 {share:.3} of the white level {level:.3} is {expected:.3}",
                mean[channel]
            );
        }
    }
}

/// How far a four-way blend's channel may sit from its share of the white
/// level. The height blend at the terrain's sharpness and the shading leave
/// about a hundredth; a dropped layer moves a channel by a tenth or more.
const FOUR_WAY_SLACK: f32 = 0.03;

// --------------------------------------------------------------------------
// A swing, swayed by the surface shader
// --------------------------------------------------------------------------

/// One more frame, `after` updates from now, taken the way [`Studio::draw`]
/// takes its own: a screenshot of the target, read back.
fn capture_after(studio: &mut Studio, after: u32) -> Frame {
    for _ in 0..after {
        studio.app.update();
        studio.fail_on_refusal();
    }
    studio.app.world_mut().resource_mut::<Captured>().0 = None;
    let target = studio.app.world().resource::<Target>().0.clone();
    studio
        .app
        .world_mut()
        .spawn(Screenshot::image(target))
        .observe(
            |event: On<ScreenshotCaptured>, mut captured: ResMut<Captured>| {
                captured.0 = Some(event.image.clone());
            },
        );
    let mut frames = 0;
    while frames < FRAMES && studio.app.world().resource::<Captured>().0.is_none() {
        studio.app.update();
        studio.fail_on_refusal();
        frames += 1;
    }
    let captured = studio.app.world().resource::<Captured>().0.clone();
    Frame::of(&captured.unwrap_or_else(|| panic!("no frame came back in {frames} frames")))
}

/// The mean pixel column of the lit pixels between `left` and `right` metres
/// across and `low` and `high` metres up, or `None` where there are none.
fn lit_column(frame: &Frame, [left, right]: [f32; 2], low: f32, high: f32) -> Option<f32> {
    let [x0, y0, x1, y1] = pixels_of([left, low], [right, high]);
    let (mut sum, mut count) = (0.0_f32, 0.0_f32);
    for y in y0..y1 {
        for x in x0..x1 {
            let texel = frame.pixels[(y * SIDE + x) as usize];
            let linear = [texel[0], texel[1], texel[2]].map(linear_of);
            if luma(linear) > SWING_LIT {
                #[expect(clippy::cast_precision_loss, reason = "a column of a 256 px frame")]
                let column = x as f32;
                sum += column;
                count += 1.0;
            }
        }
    }
    (count > 0.0).then(|| sum / count)
}

/// The linear luminance above which a pixel is the white panel and not the
/// background. The panel's lit face is several times this; the clear colour
/// is a hundredth of it.
const SWING_LIT: f32 = 0.15;

/// Where the swing hangs from, metres above the frame's centre.
const SWING_PIVOT: f64 = 1.2;

/// Where each panel stands across the frame, metres from its centre: the
/// flexing one to the left, the rigid one to the right. A hem swings at most
/// about a third of a metre, so the two never meet.
const FLEX_AT: f32 = -0.9;
const RIGID_AT: f32 = 0.9;

/// Metres either side of a panel's rest column that its measurements look in.
const SWING_REACH: f32 = 0.6;

/// A white panel on a swing, hung `above` metres over its pivot and a metre
/// under it.
fn swing_panel(id: &str, above: f64, flex: bool) -> anyhow::Result<Part> {
    let joint = ashlar::Joint::swing("panel", Pose::at([0.0, SWING_PIVOT, 0.0]), 0.35);
    Ok(Part::builder(id)
        .element(
            Element::new(
                "panel",
                Geometry::cuboid([0.3, 1.0 + above, 0.1]).placed(Pose::at([
                    -0.15,
                    SWING_PIVOT - 1.0,
                    -0.05,
                ])),
                "white",
            )
            .on_joint("panel"),
        )
        .joint(if flex { joint.flexing() } else { joint })
        .build()?)
}

/// Two metre-tall white panels on swings, their rods along world Z so the
/// orthographic camera looks down the rods and sees each panel edge-on: what
/// the shader turns it by is then a sideways shift of the pixels in each row.
///
/// The flexing panel's weight is zero at its pivot, so its top barely moves
/// wherever the shader turns it about. The rigid one turns whole, and it runs
/// 0.2 m up past its pivot, so the row at the pivot's height cuts it in a
/// span centred on the pivot at any angle. That row holds still only when
/// the shader turns the panel about its pivot.
fn swing_building() -> anyhow::Result<Building> {
    // A quarter turn about Y: the rod (the frame's +X) runs along world -Z,
    // and the frame's +Z, the side a wind along it pushes the hem to, along
    // world +X.
    let turned = |x: f32| {
        Pose::at([f64::from(x), 0.0, 0.0]).rotated(ashlar::glam::DQuat::from_rotation_y(
            std::f64::consts::FRAC_PI_2,
        ))
    };
    Ok(Building::builder("test:swing")
        .part(swing_panel("test:flex", 0.0, true)?)
        .part(swing_panel("test:rigid", 0.2, false)?)
        .material("white", "test:white")
        .instance(Instance::new("flex", "test:flex").placed(turned(FLEX_AT)))
        .instance(Instance::new("rigid", "test:rigid").placed(turned(RIGID_AT)))
        .build()?)
}

#[test]
#[ignore = "needs a GPU: `just draw`"]
#[expect(
    clippy::too_many_lines,
    reason = "cooks the swing, then measures it still and in a wind"
)]
fn a_swinging_piece_turns_about_its_pivot_in_the_wind() {
    use ashlar_bevy::anti_tiling::AshlarWind;
    let root = std::path::Path::new(assets());
    let building_path = root.join("buildings/swing_studio.ashlar");
    let library_path = root.join("materials/swing_studio.materials.ron");
    std::fs::create_dir_all(building_path.parent().unwrap()).unwrap();
    std::fs::create_dir_all(library_path.parent().unwrap()).unwrap();
    let meshed = mesh_building(
        &swing_building().expect("the swing is a valid building"),
        &ManifoldMesher::default(),
    )
    .expect("the swing meshes");
    let baked = ashlar::BakedBuilding::new(
        meshed.building,
        vec![ashlar::BakedLevel {
            until: None,
            parts: meshed.parts,
            groups: meshed.groups,
        }],
        meshed.part_colliders,
        meshed.part_portals,
    );
    let bytes = baked
        .write_cooked(&ashlar_content::mikktspace_tangents)
        .expect("cooks the swing");
    std::fs::write(&building_path, bytes).unwrap();
    let library = MaterialLibrary {
        materials: std::collections::BTreeMap::from([(
            "test:white".to_owned(),
            MaterialDefinition {
                base_color: [0.9, 0.9, 0.9],
                surface: Surface::Plain,
                ..MaterialDefinition::default()
            },
        )]),
    };
    std::fs::write(&library_path, ron::to_string(&library).unwrap()).unwrap();

    let mut studio = Studio::open(Rig::plain());
    studio
        .app
        .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_secs_f64(1.0 / 60.0),
        ))
        .insert_resource(AshlarWind::still())
        .add_plugins(ashlar_bevy::baked::AshlarPlugin::default())
        .add_systems(
            Startup,
            |mut commands: Commands, server: Res<AssetServer>| {
                commands.spawn(ashlar_bevy::baked::AshlarBuilding {
                    building: server.load("buildings/swing_studio.ashlar"),
                    materials: server.load("materials/swing_studio.materials.ron"),
                });
            },
        );
    // Each panel's rows, measured only in its own strip of the frame. The hem:
    // the lowest tenth, a little above the rest bottom so a swing that lifts
    // it stays in the band. The middle: a tenth half-way down. The pivot row:
    // the one pixel row at the pivot's height, which only the rigid panel
    // reaches past.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a pivot height of a few decimals"
    )]
    let pivot = SWING_PIVOT as f32;
    let strip = |at: f32| [at - SWING_REACH, at + SWING_REACH];
    let row = |frame: &Frame, at: f32, low: f32, high: f32, what: &str| {
        lit_column(frame, strip(at), pivot + low, pivot + high)
            .unwrap_or_else(|| panic!("the {what} is drawn"))
    };
    let hem = |frame: &Frame, at: f32| row(frame, at, -0.95, -0.85, "hem");
    let middle = |frame: &Frame, at: f32| row(frame, at, -0.55, -0.45, "middle");
    let level = |frame: &Frame| row(frame, RIGID_AT, -0.008, 0.008, "pivot row");

    let still = studio.draw();
    let errors = studio.pipeline_errors();
    assert!(
        errors.is_empty(),
        "pipelines failed:\n{}",
        errors.join("\n")
    );
    let later = capture_after(&mut studio, 24);
    let rest = |frame: &Frame| {
        [
            hem(frame, FLEX_AT),
            middle(frame, FLEX_AT),
            hem(frame, RIGID_AT),
            level(frame),
        ]
    };
    let [flex_hem, flex_middle, rigid_hem, rigid_level] = rest(&still);
    println!(
        "\nstill: flex hem {flex_hem:.2}, middle {flex_middle:.2}; \
         rigid hem {rigid_hem:.2}, pivot row {rigid_level:.2}"
    );
    let names = [
        "flexing hem",
        "flexing middle",
        "rigid hem",
        "rigid pivot row",
    ];
    for ((now, then), what) in rest(&later).into_iter().zip(rest(&still)).zip(names) {
        assert!(
            (now - then).abs() < 0.5,
            "with no wind the {what} moved from {then} to {now}"
        );
    }

    // A wind along +X, broadside to the panels, at the default strength.
    studio.app.insert_resource(AshlarWind {
        direction: Vec2::X,
        ..AshlarWind::default()
    });
    let mut frames = Vec::new();
    for _ in 0..20 {
        frames.push(rest(&capture_after(&mut studio, 6)));
    }
    let column = |index: usize| {
        frames
            .iter()
            .map(|frame| frame[index])
            .collect::<Vec<f32>>()
    };
    let (flex_hems, flex_middles, rigid_hems, rigid_levels) =
        (column(0), column(1), column(2), column(3));
    println!("wind: flex hem      {flex_hems:.2?}");
    println!("wind: flex middle   {flex_middles:.2?}");
    println!("wind: rigid hem     {rigid_hems:.2?}");
    println!("wind: rigid pivot   {rigid_levels:.2?}");
    // Frames 0.4 s apart: four captures of six frames each at 1/60 s.
    let swing = |columns: &[f32]| {
        columns
            .windows(5)
            .map(|pair| (pair[4] - pair[0]).abs())
            .fold(0.0_f32, f32::max)
    };
    for (columns, what) in [(&flex_hems, "flexing"), (&rigid_hems, "rigid")] {
        let moved = swing(columns);
        assert!(
            moved > 3.0,
            "the {what} hem moved at most {moved:.2} px over 0.4 s"
        );
    }
    // The rigid panel turns about its pivot: the row at the pivot's height
    // keeps its column while the hem swings. Half a pixel is the centroid's
    // own step, a column entering or leaving the panel's six-pixel span in
    // that row; the true shift there is a tenth of a pixel. Turned about any
    // point a few centimetres off the pivot, the row moves with the hem.
    for (level, hem) in rigid_levels.iter().zip(&rigid_hems) {
        assert!(
            (level - rigid_level).abs() <= 0.5,
            "the rigid pivot row moved from {rigid_level} to {level} while its hem stood at {hem}"
        );
    }
    // The flexing panel bends: its hem moves most, its middle about half as
    // far.
    let farthest = |columns: &[f32], from: f32| {
        columns
            .iter()
            .map(|column| (column - from).abs())
            .fold(0.0_f32, f32::max)
    };
    let (hem_reach, middle_reach) = (
        farthest(&flex_hems, flex_hem),
        farthest(&flex_middles, flex_middle),
    );
    assert!(
        middle_reach < 0.75 * hem_reach && middle_reach > 0.25 * hem_reach,
        "the flexing middle reached {middle_reach:.2} px from rest where the hem reached \
         {hem_reach:.2}"
    );
    #[expect(clippy::cast_precision_loss, reason = "twenty frames")]
    let mean = |columns: &[f32]| columns.iter().sum::<f32>() / columns.len() as f32;
    for (columns, rest, what) in [
        (&flex_hems, flex_hem, "flexing"),
        (&rigid_hems, rigid_hem, "rigid"),
    ] {
        let mean = mean(columns);
        assert!(
            mean > rest,
            "on average the {what} hem stood at {mean:.2}, upwind of its rest at {rest:.2}"
        );
    }
    let _ = std::fs::remove_file(&building_path);
    let _ = std::fs::remove_file(&library_path);
}

// --------------------------------------------------------------------------
// Glazing: a pane drawn blended over what is behind it
// --------------------------------------------------------------------------

/// `library:window-glass` as a plain surface: the default library's glazed
/// definition with the smudge graph's mean colour and gloss as constants, so
/// the case needs no bake.
fn window_glass() -> MaterialDefinition {
    let stdlib = ashlar_material::stdlib::materials();
    let shipped = &stdlib.materials["library:window-glass"];
    assert!(shipped.glazing.is_some(), "window glass ships glazed");
    MaterialDefinition {
        base_color: [0.97, 0.97, 0.97],
        roughness: 0.08,
        metallic: 0.0,
        surface: Surface::Plain,
        ..shipped.clone()
    }
}

/// `library:glass` as a plain surface: the opaque facade convention, a dark
/// half-metal mirror, by the graph's own constants.
fn facade_glass() -> MaterialDefinition {
    MaterialDefinition {
        base_color: [0.04, 0.05, 0.05],
        roughness: 0.12,
        metallic: 0.5,
        surface: Surface::Plain,
        ..MaterialDefinition::default()
    }
}

fn plain_colour(base_color: [f32; 3]) -> MaterialDefinition {
    MaterialDefinition {
        base_color,
        roughness: 1.0,
        metallic: 0.0,
        surface: Surface::Plain,
        ..MaterialDefinition::default()
    }
}

/// Cook `building` and `materials` into the studio's asset root under `name`,
/// and hand back the two keys an [`ashlar_bevy::baked::AshlarBuilding`] loads.
fn cook_into_assets(
    name: &str,
    building: &Building,
    materials: Vec<(&str, MaterialDefinition)>,
) -> (String, String) {
    let meshed = mesh_building(building, &ManifoldMesher::default()).unwrap();
    let baked = ashlar::BakedBuilding::new(
        meshed.building.clone(),
        vec![ashlar::BakedLevel {
            until: None,
            parts: meshed.parts.clone(),
            groups: Vec::new(),
        }],
        meshed.part_colliders.clone(),
        meshed.part_portals.clone(),
    );
    let root = std::path::Path::new(assets());
    let building_key = format!("buildings/{name}.ashlar");
    let library_key = format!("materials/{name}.materials.ron");
    for (key, bytes) in [
        (
            &building_key,
            baked
                .write_cooked(&ashlar_content::mikktspace_tangents)
                .unwrap(),
        ),
        (
            &library_key,
            ron::to_string(&MaterialLibrary {
                materials: materials
                    .into_iter()
                    .map(|(key, definition)| (key.to_owned(), definition))
                    .collect(),
            })
            .unwrap()
            .into_bytes(),
        ),
    ] {
        let path = root.join(key);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    (building_key, library_key)
}

/// Spawn the cooked building `keys` names in `studio` through the plugin, as a
/// game does, draw it, and remove its files.
fn draw_cooked(what: &str, studio: &mut Studio, keys: (String, String)) -> Frame {
    let (building, library) = keys.clone();
    studio
        .app
        .add_plugins(ashlar_bevy::baked::AshlarPlugin::default())
        .add_systems(
            Startup,
            move |mut commands: Commands, server: Res<AssetServer>| {
                commands.spawn(ashlar_bevy::baked::AshlarBuilding {
                    building: server.load(building.clone()),
                    materials: server.load(library.clone()),
                });
            },
        );
    let frame = studio.draw();
    let errors = studio.pipeline_errors();
    assert!(
        errors.is_empty(),
        "{what}: pipelines failed:\n{}",
        errors.join("\n")
    );
    let root = std::path::Path::new(assets());
    let _ = std::fs::remove_file(root.join(&keys.0));
    let _ = std::fs::remove_file(root.join(&keys.1));
    frame
}

/// A coloured box across the whole studio a metre behind the panes' plane,
/// and a pane before its right half, turned to show the camera its back when
/// `from_behind`: the left half is the box seen bare, the right half the same
/// box seen through the pane.
fn pane_before_a_box(from_behind: bool) -> Building {
    let [width, height, _] = slab();
    let (width, height) = (f64::from(width), f64::from(height));
    let backdrop = Part::builder("test:backdrop")
        .element(Element::new(
            "box",
            Geometry::cuboid([3.8, height, 0.4]),
            "box",
        ))
        .build()
        .unwrap();
    // Centred on its own origin, so turning it keeps it where it stands.
    let pane = Part::builder("test:pane")
        .element(
            Element::new(
                "pane",
                Geometry::cuboid([width, height, 0.01]).placed(Pose::at([
                    -width / 2.0,
                    -height / 2.0,
                    -0.005,
                ])),
                "glass",
            )
            .standalone(),
        )
        .build()
        .unwrap();
    let turn = if from_behind {
        ashlar::glam::DQuat::from_rotation_y(std::f64::consts::PI)
    } else {
        ashlar::glam::DQuat::IDENTITY
    };
    Building::builder("test:glazed-studio")
        .part(backdrop)
        .part(pane)
        .material("box", "test:box")
        .material("glass", "test:glass")
        .instance(Instance::new("backdrop", "test:backdrop").placed(Pose::at([
            f64::from(LEFT),
            -height / 2.0,
            -1.4,
        ])))
        .instance(
            Instance::new("pane", "test:pane")
                .placed(Pose::at([f64::from(RIGHT) + width / 2.0, 0.0, 0.0]).rotated(turn)),
        )
        .build()
        .unwrap()
}

/// A glazed pane shows what is behind it, from either of its sides, and the
/// opaque facade glass does not.
///
/// A red box a metre behind a pane of `library:window-glass`, and beside the
/// pane the same box with nothing before it. Seen through the pane the box
/// keeps most of its red: the pane's own colour covers an eighth of the view
/// and its reflection adds a little. Then a green box, with the pane turned to
/// show its back: a pane is a closed box drawn one face at a time, and its
/// inner face is glass as its outer one is. Then the red box behind
/// `library:glass`, the half-metal mirror the windows wore before, which hides
/// it. Each on a camera that tonemaps in the mesh shader and on an HDR one:
/// the blend is the same in both.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn a_glazed_pane_shows_what_is_behind_it_from_both_sides() {
    for (rig, camera) in [(Rig::plain(), "plain"), (Rig::hdr(), "HDR")] {
        for (colour, from_behind, glass, glazed) in [
            ([0.85, 0.05, 0.05], false, window_glass(), true),
            ([0.05, 0.85, 0.05], true, window_glass(), true),
            ([0.85, 0.05, 0.05], false, facade_glass(), false),
        ] {
            let lane = usize::from(colour[0] <= colour[1]);
            let what = format!(
                "{} before a {} box, {}, {camera} camera",
                if glazed {
                    "window glass"
                } else {
                    "facade glass"
                },
                if lane == 0 { "red" } else { "green" },
                if from_behind {
                    "from behind"
                } else {
                    "from the front"
                },
            );
            let keys = cook_into_assets(
                "glazed_studio",
                &pane_before_a_box(from_behind),
                vec![("test:box", plain_colour(colour)), ("test:glass", glass)],
            );
            let mut studio = Studio::open(rig);
            let frame = draw_cooked(&what, &mut studio, keys);
            let (min, max) = patch_of(LEFT);
            let bare = frame.patch("the box, bare", min, max);
            let (min, max) = patch_of(RIGHT);
            let through = frame.patch("the box, through the pane", min, max);
            let (min, max) = SKY;
            let sky = frame.patch("sky", min, max);
            println!("\n{what}:\n  {bare}\n  {through}\n  {sky}");
            assert!(sky.clear > 0.99, "{what}: the framing moved: {sky}");
            assert!(
                bare.mean[lane] > MIN_LIT,
                "{what}: the bare box is not lit: {bare}"
            );
            let kept = through.mean[lane] / bare.mean[lane];
            if glazed {
                assert!(
                    kept >= 0.7,
                    "{what}: the pane keeps {kept:.3} of the box behind it: {through} against {bare}"
                );
                assert!(
                    kept <= 1.2,
                    "{what}: the pane is brighter than the box behind it: {through} against {bare}"
                );
            } else {
                assert!(
                    kept < 0.1,
                    "{what}: the opaque pane shows {kept:.3} of the box: {through} against {bare}"
                );
            }
        }
    }
}

/// A box room with a roof plate, a window in the plate and a glazed pane in
/// the window, and a floor the camera looks at square on.
///
/// The camera faces the floor through the roof, which only the key light sees
/// (it is moved onto [`UNSEEN`] once spawned), so the picture is the floor with
/// the roof's shadow on it and the window's patch of sun.
fn sunlit_room() -> Building {
    let floor = Part::builder("test:floor")
        .element(Element::new(
            "floor",
            Geometry::cuboid([3.8, 3.8, 0.2]),
            "floor",
        ))
        .build()
        .unwrap();
    let roof = Part::builder("test:roof")
        .element(Element::new(
            "roof",
            Geometry::cuboid([8.0, 8.0, 0.05])
                .subtract(Geometry::cuboid([1.2, 1.2, 0.2]).placed(Pose::at([3.4, 3.4, -0.075]))),
            "roof",
        ))
        .element(
            Element::new(
                "pane",
                Geometry::cuboid([1.2, 1.2, 0.01]).placed(Pose::at([3.4, 3.4, 0.02])),
                "glass",
            )
            .standalone(),
        )
        .build()
        .unwrap();
    Building::builder("test:sunlit-room")
        .part(floor)
        .part(roof)
        .material("floor", "test:floor")
        .material("roof", "test:roof")
        .material("glass", "test:glass")
        .instance(Instance::new("floor", "test:floor").placed(Pose::at([-1.9, -1.9, -0.2])))
        .instance(Instance::new("roof", "test:roof").placed(Pose::at([-4.0, -4.0, 0.8])))
        .build()
        .unwrap()
}

/// Move the roof and its pane onto the layer only the key light sees, and let
/// the key cast shadows there.
#[allow(clippy::needless_pass_by_value, reason = "Bevy system parameters")]
fn roof_out_of_view(
    mut commands: Commands,
    pieces: Query<
        (Entity, &ashlar_bevy::baked::AshlarPiece),
        Added<ashlar_bevy::baked::AshlarPiece>,
    >,
    mut lights: Query<(Entity, &mut DirectionalLight)>,
) {
    for (entity, piece) in &pieces {
        if !piece.label.contains("floor") {
            commands
                .entity(entity)
                .insert(bevy::camera::visibility::RenderLayers::layer(UNSEEN));
        }
    }
    for (entity, mut light) in &mut lights {
        if !light.shadow_maps_enabled {
            light.shadow_maps_enabled = true;
            commands
                .entity(entity)
                .insert(bevy::camera::visibility::RenderLayers::from_layers(&[
                    0, UNSEEN,
                ]));
        }
    }
}

/// A glazed pane lets the sun through onto the floor of the room behind it.
///
/// A pane is drawn blended, and Bevy draws a blended surface into the shadow
/// map as if it were solid, so the plugin spawns a glazed piece without a
/// shadow. The floor under the window takes the key whole, and the floor under
/// the roof the ambient alone.
#[test]
#[ignore = "needs a GPU: `just draw`"]
fn a_glazed_pane_lets_the_sun_onto_the_floor() {
    let what = "a room lit through its glazed window";
    let keys = cook_into_assets(
        "sunlit_room",
        &sunlit_room(),
        vec![
            ("test:floor", plain_colour([0.6, 0.6, 0.6])),
            ("test:roof", plain_colour([0.5, 0.5, 0.5])),
            ("test:glass", window_glass()),
        ],
    );
    let mut studio = Studio::open(Rig::plain());
    studio.app.add_systems(Update, roof_out_of_view);
    let frame = draw_cooked(what, &mut studio, keys);
    // The key comes from `(-3, 4, 6)`, so the window at the middle of a roof
    // 0.8 m before the floor throws its patch `(0.4, -0.53)` off the middle.
    let sun = frame.patch("floor in the window's sun", [0.15, -0.8], [0.65, -0.3]);
    let shade = frame.patch("floor under the roof", [-1.6, 1.0], [-1.1, 1.5]);
    println!("\n{what}:\n  {sun}\n  {shade}");
    assert!(
        shade.peak() > 0.0,
        "{what}: the shaded floor is not drawn: {shade}"
    );
    assert!(
        sun.mean[1] >= 5.0 * shade.mean[1],
        "{what}: the floor under the window is {:.2} times the shaded floor: {sun} against {shade}",
        sun.mean[1] / shade.mean[1].max(1e-6)
    );
}
