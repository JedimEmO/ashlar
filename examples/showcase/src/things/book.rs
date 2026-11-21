//! Books and what stands for them on a sci-fi shelf: `village:book`, `scifi:slate` and
//! `scifi:cartridge`.
//!
//! A village book is three solids. The cover is one sweep of a board's section, 2.5 mm by
//! the book's height with its corners rounded, along the U of the binding: back board,
//! rounded spine, front board. Its intrinsic U is the developed cover in metres and its V
//! runs up the outer face, so one transform maps the whole cover into its cell of the
//! `book-cloth` atlas, spine on the cell's middle, whichever way the book lies. The page
//! block is a sweep of its plan up the book's height, set back by the squares at head, tail
//! and fore-edge, its spine side round and its fore-edge hollow as a rounded back pulls it.
//! Its UVs are turned so the paper's leaf lines run along the fore-edge. A leather book
//! has raised bands across its spine, unioned into the cover.
//!
//! An open book lies on its back with both boards out, each half of the page block a sweep
//! whose top rises out of the gutter and falls to the fore-edge, and a few loose leaves
//! lifted off the right-hand half.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::manual_midpoint,
    clippy::unnecessary_literal_bound,
    reason = "solids are laid out in x, y, z, w, h and d and their middles as sums halved, as the drawings are; a family's names are literals"
)]

use std::f64::consts::{FRAC_PI_2, PI};

use ashlar::glam::{DQuat, DVec3};
use ashlar::{
    Collision, Element, FaceSlots, Geometry, Part, Pose, Socket, SocketSurface, UvMode,
    UvTransform, ValidationError,
};
use ashlar_things::{
    FLAT, Family, ParamRange, ParamSpec, REST, StateSpec, Thing, ThingClass, ThingRequest, UPRIGHT,
};

use super::{
    Params, coarse, cube, fine, intrinsic, meta, middle, perimeter, rounded, rounded_rect, union,
};

/// A board's thickness, metres.
const BOARD: f64 = 0.0025;
/// A limp vellum cover's thickness.
const LIMP: f64 = 0.0012;
/// How far the boards stand past the page block at head, tail and fore-edge.
const SQUARES: f64 = 0.003;
/// The corner radius of a board's section.
const BOARD_ROUND: f64 = 0.001;
/// The gap between the page block and the inside of a board.
const PAGE_GAP: f64 = 0.0003;

/// How far a raised band stands proud of the spine.
const BAND_PROUD: f64 = 0.0016;

/// A cover's ground colours: the first eight cells of the atlas are cloth, the last eight
/// leather.
const CLOTH_CELLS: u32 = 8;

/// `village:book`: a cloth, leather or limp vellum book, closed or open.
pub struct Book {
    class: ThingClass,
}

impl Book {
    /// The family.
    #[must_use]
    pub fn new() -> Self {
        Self {
            class: ThingClass::small(),
        }
    }
}

impl Book {
    /// The cover's atlas cell, height, width and thickness a request makes: what tells
    /// two books apart on a shelf.
    #[must_use]
    pub fn look(&self, request: &ThingRequest) -> (u32, [f64; 3]) {
        let shape = Shape::of(request, &Params::lenient(request, BOOK_PARAMS, self.id()));
        (shape.cell, [shape.height, shape.width, shape.thickness])
    }
}

impl Default for Book {
    fn default() -> Self {
        Self::new()
    }
}

const BOOK_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "height",
        range: ParamRange::Float([0.16, 0.34]),
        doc: "head to tail, metres",
    },
    ParamSpec {
        name: "width",
        range: ParamRange::Float([0.11, 0.25]),
        doc: "spine to fore-edge, metres; drawn as 0.68 to 0.80 of the height",
    },
    ParamSpec {
        name: "thickness",
        range: ParamRange::Float([0.012, 0.09]),
        doc: "across the spine, metres; drawn thin more often than thick",
    },
    ParamSpec {
        name: "cover",
        range: ParamRange::Choice(&["cloth", "leather", "limp"]),
        doc: "cloth 70 %, leather 25 %, limp vellum 5 %",
    },
    ParamSpec {
        name: "bands",
        range: ParamRange::Int([0, 5]),
        doc: "raised bands across a leather spine; 3 to 5 when drawn, none on cloth",
    },
    ParamSpec {
        name: "round",
        range: ParamRange::Float([0.0, 1.0]),
        doc: "how round the spine is; drawn 0.6 to 1",
    },
    ParamSpec {
        name: "cell",
        range: ParamRange::Int([0, 15]),
        doc: "the atlas cell of the cover: its colour and spine layout",
    },
    ParamSpec {
        name: "detail",
        range: ParamRange::Choice(&["full", "row"]),
        doc: "full, or row: a shelf book seen by its spine, under 160 triangles",
    },
];

const BOOK_STATES: &[StateSpec] = &[
    StateSpec {
        name: REST,
        values: &[UPRIGHT, FLAT],
        default: UPRIGHT,
    },
    StateSpec {
        name: "state",
        values: &["closed", "open"],
        default: "closed",
    },
    StateSpec {
        name: "opened",
        values: &[],
        default: "0.85",
    },
];

/// A book's resolved shape.
#[derive(Clone, Copy, Debug)]
struct Shape {
    height: f64,
    width: f64,
    thickness: f64,
    board: f64,
    bands: u32,
    round: f64,
    cell: u32,
    row: bool,
    open: bool,
    opened: f64,
    flat: bool,
}

impl Shape {
    fn of(request: &ThingRequest, params: &Params) -> Self {
        let set = |name: &str| request.params.contains_key(name);
        let height = params.float("height");
        let width = if set("width") {
            params.float("width")
        } else {
            {
                // A tall book's ratio is drawn under the widest board, so no two clamp alike.
                let most = 0.80_f64.min(0.249 / height).max(0.681);
                (height * request.stream("width").range(0.68, most)).clamp(0.11, 0.25)
            }
        };
        let thickness = if set("thickness") {
            params.float("thickness")
        } else {
            let u = request.stream("thickness").unit();
            0.012 + (0.09 - 0.012) * u.powf(2.2)
        };
        let cover = if set("cover") {
            params.choice("cover").to_owned()
        } else {
            let u = request.stream("cover").unit();
            if u < 0.70 {
                "cloth"
            } else if u < 0.95 {
                "leather"
            } else {
                "limp"
            }
            .to_owned()
        };
        let leather = cover == "leather";
        let bands = if set("bands") {
            u32::try_from(params.int("bands")).unwrap_or(0)
        } else if leather {
            request.stream("bands").between(3, 5)
        } else {
            0
        };
        let round = if set("round") {
            params.float("round")
        } else {
            request.stream("round").range(0.6, 1.0)
        };
        let cell = u32::try_from(params.int("cell")).unwrap_or(0) % CLOTH_CELLS
            + if leather { CLOTH_CELLS } else { 0 };
        let open = request.state.get("state").is_some_and(|s| s == "open");
        let opened = request
            .state
            .get("opened")
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.85)
            .clamp(0.6, 1.0);
        let flat = request.state.get(REST).is_some_and(|s| s == FLAT);
        // A book lying in a stack shows its spine side on: a full round there reads as a
        // tube, so a drawn round is a third as deep, though never so shallow that the
        // board's sweep folds round the spine's tightest bend (its radius `rs * round²`
        // under half a board). One set by hand is kept.
        let round = if flat && !set("round") {
            let board = if cover == "limp" { LIMP } else { BOARD };
            let rs = (thickness - board) * 0.5;
            let least = (board / (2.0 * rs)).sqrt() * 1.3;
            (round * 0.35).max(least).min(round)
        } else {
            round
        };
        Self {
            height,
            width,
            thickness,
            board: if cover == "limp" { LIMP } else { BOARD },
            bands,
            round,
            cell,
            row: params.choice("detail") == "row",
            open,
            opened,
            flat,
        }
    }

    /// The pages' thickness between the boards.
    fn block(&self) -> f64 {
        (self.thickness - 2.0 * self.board).max(0.004)
    }

    /// How far an open book's boards rise off the table, radians.
    fn tilt(&self) -> f64 {
        (1.0 - self.opened) * 0.35
    }

    /// The spine's width when the book lies open.
    fn open_spine(&self) -> f64 {
        self.block() * 0.6 + 2.0 * self.board
    }

    fn footprint(&self) -> [f64; 3] {
        if self.open {
            let (s, c) = self.tilt().sin_cos();
            let reach = self.width * c + self.board;
            [
                2.0 * reach + self.open_spine(),
                self.board + self.block() * 0.5 + self.width * s + 0.016,
                self.height,
            ]
        } else {
            // Raised bands stand proud of the spine.
            let deep = self.width + if self.bands > 0 { BAND_PROUD } else { 0.0 };
            if self.flat {
                [self.height, self.thickness, deep]
            } else {
                [self.thickness, self.height, deep]
            }
        }
    }
}

impl Family for Book {
    fn id(&self) -> &str {
        "village:book"
    }

    fn kind(&self) -> &str {
        "book"
    }

    fn class(&self) -> &ThingClass {
        &self.class
    }

    fn params(&self) -> &[ParamSpec] {
        BOOK_PARAMS
    }

    fn states(&self) -> &[StateSpec] {
        BOOK_STATES
    }

    fn variants(&self) -> u32 {
        8
    }

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        Shape::of(request, &Params::lenient(request, BOOK_PARAMS, self.id())).footprint()
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, BOOK_PARAMS, self.id())?;
        let shape = Shape::of(request, &params);
        let [a, u, d] = shape.footprint();
        let mut part = Part::builder("village:book");
        let mut tags = vec!["paper"];
        if shape.open {
            tags.push("readable");
            for element in open_book(&shape, &self.class) {
                part = part.element(element);
            }
            let half = a * 0.25;
            for (id, x) in [("page-left", -half), ("page-right", half)] {
                part = part.socket(Socket::surface(
                    id,
                    Pose::at([x, u, d * 0.5]),
                    SocketSurface::new([a * 0.3, d * 0.6]).clear(0.3),
                ));
            }
        } else {
            for element in closed_book(&shape, &self.class) {
                part = part.element(element);
            }
        }
        Ok(Thing {
            part: part.build()?,
            meta: meta(
                self,
                &tags,
                [[-a * 0.5, 0.0, 0.0], [a * 0.5, u, d]],
                &[],
                request,
            ),
        })
    }
}

/// The cover's map into its atlas cell: `length` of developed cover along U, `perimeter`
/// of the board's section and `face` of it the outer face, along V.
fn cell_map(cell: u32, length: f64, perimeter: f64, face: f64) -> UvTransform {
    let (column, row) = (f64::from(cell % 4), f64::from(cell / 4));
    UvTransform::IDENTITY
        .scaled([0.25 / length, 0.25 * perimeter / face])
        .shifted([column * 0.25, row * 0.25])
}

/// A box map that samples the plain ground of a cell: a stand-in seen from ten metres
/// shows the cover's colour and nothing else.
fn ground_map(cell: u32) -> UvTransform {
    let (column, row) = (f64::from(cell % 4), f64::from(cell / 4));
    UvTransform::IDENTITY
        .scaled([0.04, 0.04])
        .shifted([column * 0.25 + 0.05, row * 0.25 + 0.125])
}

/// The points of the cover's path, upright: back board at `-x` from the fore-edge (`z = 0`)
/// round the spine (toward `+z`) to the front board's fore-edge, `arc` segments round the
/// spine. The path runs down the middle of the boards.
///
/// With `groove`, each board dips a millimetre toward the pages just before the spine: the
/// joint a cased book's cloth is pressed into, which is what tells a spine from its boards
/// when both are one colour.
fn cover_path(shape: &Shape, arc: u32, groove: bool) -> Vec<[f64; 3]> {
    let t = shape.board;
    let rs = shape.thickness * 0.5 - t * 0.5;
    // The spine bulges `b` past where a flat spine would stand.
    let b = rs * shape.round.max(0.25);
    let zc = shape.width - b - t * 0.5;
    // The groove: 7 mm of board before the spine, sunk 1.1 mm at its middle.
    let groove = groove && zc > 0.04 && rs > 0.004;
    let (wide, deep) = (0.007, 0.0011);
    let mut path = vec![[-rs, 0.0, 0.0]];
    if groove {
        path.push([-rs, 0.0, zc - wide]);
        path.push([-rs + deep, 0.0, zc - wide * 0.5]);
    }
    for k in 0..=arc {
        let phi = PI * f64::from(k) / f64::from(arc);
        path.push([-rs * phi.cos(), 0.0, zc + b * phi.sin()]);
    }
    if groove {
        path.push([rs - deep, 0.0, zc - wide * 0.5]);
        path.push([rs, 0.0, zc - wide]);
    }
    path.push([rs, 0.0, 0.0]);
    path
}

/// The developed length of a polyline.
fn length(path: &[[f64; 3]]) -> f64 {
    path.windows(2)
        .map(|w| (DVec3::from_array(w[1]) - DVec3::from_array(w[0])).length())
        .sum()
}

/// The cover, upright: the board's rounded section swept along [`cover_path`].
fn cover(shape: &Shape, arc: u32, corner_segments: u32, groove: bool) -> (Geometry, UvTransform) {
    let t = shape.board;
    let r = BOARD_ROUND.min(t * 0.45);
    let section = rounded_rect([-t * 0.5, t * 0.5], [0.0, shape.height], r, corner_segments);
    let path = cover_path(shape, arc, groove);
    let map = cell_map(
        shape.cell,
        length(&path),
        perimeter(&section),
        shape.height - 2.0 * r,
    );
    (Geometry::sweep(section, path), map)
}

/// Raised bands across the spine, upright, sunk half a millimetre into the cover.
fn bands(shape: &Shape) -> Vec<Geometry> {
    let t = shape.board;
    let rs = shape.thickness * 0.5 - t * 0.5;
    let b = rs * shape.round.max(0.25);
    let zc = shape.width - b - t * 0.5;
    // The outer face of the spine.
    let (ax, bz) = (rs + t * 0.5, b + t * 0.5);
    let radius = 0.0015;
    let mut solids = Vec::new();
    let count = shape.bands;
    for k in 0..count {
        // Evenly between head and tail, a panel's height clear of each.
        let share = (f64::from(k) + 1.0) / (f64::from(count) + 1.0);
        let y = shape.height * (0.1 + 0.8 * share);
        // Across the round of the spine only, where the band stands out toward +z.
        let arc = 6;
        let path: Vec<[f64; 3]> = (0..=arc)
            .map(|j| {
                let phi = 0.4 + (PI - 0.8) * f64::from(j) / f64::from(arc);
                [-ax * phi.cos(), y, zc + bz * phi.sin()]
            })
            .collect();
        // A cord under the leather, worked down hard each side: flat on top with steep
        // flanks, so each band shows a lit edge and a shadowed one and not a soft swelling.
        let section = vec![
            [-0.0005, -radius * 2.0],
            [BAND_PROUD, -radius],
            [BAND_PROUD, radius],
            [-0.0005, radius * 2.0],
        ];
        solids.push(Geometry::sweep(section, path));
    }
    solids
}

/// The page block, upright: its plan swept up the book between the squares, its spine
/// side following the inside of the spine and half a millimetre into it, its fore-edge
/// hollowed by the spine's roundness. Its UVs turn so the leaves run along the fore-edge.
fn pages(shape: &Shape, segments: u32) -> (Geometry, UvTransform) {
    let t = shape.board;
    let a = shape.thickness * 0.5 - t - PAGE_GAP;
    let rs = shape.thickness * 0.5 - t * 0.5;
    let b = rs * shape.round.max(0.25);
    let zc = shape.width - b - t * 0.5;
    let bp = (b - t * 0.5 + 0.0005).max(0.001);
    let hollow = shape.round * 0.002;
    let y = SQUARES;
    let mut outline: Vec<[f64; 3]> = Vec::new();
    // The fore-edge, from -x to +x, hollow in the middle.
    for k in 0..=segments {
        let s = -1.0 + 2.0 * f64::from(k) / f64::from(segments);
        outline.push([a * s, y, SQUARES + hollow * (1.0 - s * s)]);
    }
    // Round the spine from +x back to -x.
    for k in 0..=segments * 2 {
        let phi = PI * f64::from(k) / f64::from(segments * 2);
        outline.push([a * phi.cos(), y, zc + bp * phi.sin()]);
    }
    let around: Vec<[f64; 2]> = outline.iter().map(|p| [p[0], p[2]]).collect();
    let whole = perimeter(&around);
    let geometry = Geometry::sweep_section(outline, [0.0, shape.height - 2.0 * SQUARES, 0.0]);
    // V is the share of the outline from its first point, the fore-edge's -x corner; turned a
    // quarter so the paper's U runs across the leaves in metres, centred on a repeat.
    let map = UvTransform::IDENTITY
        .scaled([1.0, whole])
        .rotated(90.0)
        .shifted([0.05 + a, 0.0]);
    (geometry, map)
}

/// A closed book's elements, upright or lying on its back board.
fn closed_book(shape: &Shape, class: &ThingClass) -> Vec<Element> {
    let lie = if shape.flat {
        // Back board down, spine toward +Z: a quarter turn about Z, then up onto the table.
        Pose::at([shape.height * 0.5, shape.thickness * 0.5, 0.0])
            .rotated(DQuat::from_rotation_z(FRAC_PI_2))
    } else {
        Pose::default()
    };
    let laid = |geometry: Geometry| {
        let pose = lie.compose(geometry.pose);
        geometry.placed(pose)
    };
    let mut elements = Vec::new();
    // Level 0: the detailed cover, bands and pages; a shelf row's book is lighter: only its
    // spine and head show between its neighbours, and a house's shelves hold hundreds.
    // A banded spine spends its triangles on the bands, so its board is a little plainer.
    let (arc, corners, page_segments) = if shape.row {
        (4, 0, 2)
    } else if shape.bands > 0 {
        (8, 1, 6)
    } else {
        (10, 2, 6)
    };
    let (body, map) = cover(shape, arc, corners, !shape.row && shape.board >= BOARD);
    let mut body = union(std::iter::once(body).chain(bands(shape))).expect("a cover");
    if !shape.row && shape.bands == 0 {
        // Worn corners: what is left inside a slab whose head and tail corners at the
        // fore-edge are round. The slab stands a millimetre past head and tail and well past
        // the spine, so only those four corners are cut.
        let radius = 0.008;
        let (z0, z1) = (-0.002, shape.width + 0.01);
        let (y0, y1) = (-0.001, shape.height + 0.001);
        let across = shape.thickness + 0.004;
        let plan = ashlar::Profile2D::rounded_rect([z1 - z0, y1 - y0], radius, 3)
            .translated([(z0 + z1) * 0.5, (y0 + y1) * 0.5]);
        // The extrusion runs up its own Y; turn it so that runs along +X, its plan's first
        // axis along +Z and its second along +Y.
        let turn = DQuat::from_mat3(&ashlar::glam::DMat3::from_cols(
            DVec3::Z,
            DVec3::X,
            DVec3::Y,
        ));
        let slab = Geometry::extrude_profile(plan, across)
            .placed(Pose::at([-across * 0.5, 0.0, 0.0]).rotated(turn));
        body = body.intersect(slab);
    }
    let (block, page_map) = pages(shape, page_segments);
    elements.push(fine(
        intrinsic("cover", laid(body), "book_cover")
            .uv_transform(map)
            .collision(Collision::Bounds),
        class,
    ));
    elements.push(fine(
        intrinsic("pages", laid(block), "page_block").uv_transform(page_map),
        class,
    ));
    // Level 1: a lighter cover, no bands, a plainer block.
    let light = Shape { bands: 0, ..*shape };
    let (body, map) = cover(&light, 4, 0, false);
    let (block, page_map) = pages(&light, 2);
    elements.push(middle(
        intrinsic("cover-light", laid(body), "book_cover").uv_transform(map),
        class,
    ));
    elements.push(middle(
        intrinsic("pages-light", laid(block), "page_block").uv_transform(page_map),
        class,
    ));
    // Level 2: one box, its page faces in paper.
    let [a, u, d] = shape.footprint();
    let faces = if shape.flat {
        FaceSlots::new()
            .left("page_block")
            .right("page_block")
            .back("page_block")
    } else {
        FaceSlots::new()
            .top("page_block")
            .bottom("page_block")
            .back("page_block")
    };
    elements.push(coarse(
        Element::new(
            "stand-in",
            cube([-a * 0.5, 0.0, 0.0], [a * 0.5, u, d]),
            "book_cover",
        )
        .uv(UvMode::Box)
        .uv_transform(ground_map(shape.cell))
        .face_slots(faces),
        class,
    ));
    elements
}

/// The outline of half an open page block, across from the gutter (`x = 0`) to the
/// fore-edge (`x = reach`), its bottom on `y = 0`: its top rises out of the gutter to the
/// block's height and falls a little toward the fore-edge.
fn half_block(reach: f64, height: f64, segments: u32) -> Vec<[f64; 2]> {
    let mut outline = vec![[reach, 0.0], [0.0, 0.0]];
    for k in 0..=segments {
        // Points crowd toward the gutter, where the leaves turn.
        let s = (f64::from(k) / f64::from(segments)).powf(1.6);
        // Out of the gutter on a quarter ellipse over the first fifth, then a long crown that
        // falls a fifth of the height to the fore-edge.
        let rise = (s / 0.22).min(1.0);
        let rise = (1.0 - (1.0 - rise).powi(2)).sqrt();
        let fall = 1.0 - 0.22 * ((s - 0.22).max(0.0) / 0.78).powf(1.5);
        let y = height * (0.12 + 0.88 * rise) * fall;
        outline.push([reach * s, y]);
    }
    outline
}

/// An open book, lying on its back, spine along `z`, spread across `x`.
#[allow(
    clippy::too_many_lines,
    reason = "the cover, both halves of the block, the leaves"
)]
fn open_book(shape: &Shape, class: &ThingClass) -> Vec<Element> {
    let t = shape.board;
    let half = shape.block() * 0.5;
    let spine = shape.open_spine();
    let tilt = shape.tilt();
    let [a, _, d] = shape.footprint();
    let length_z = shape.height;
    // The cover's path, in the XY plane at z = 0 then swept along +z by its section: left
    // fore-edge, left board up its tilt, the flat spine, the right board, its fore-edge.
    let (s, c) = tilt.sin_cos();
    let mid = t * 0.5;
    let inner = spine * 0.5;
    let path = vec![
        [-inner - shape.width * c, mid + shape.width * s, 0.0],
        [-inner, mid, 0.0],
        [inner, mid, 0.0],
        [inner + shape.width * c, mid + shape.width * s, 0.0],
    ];
    // The board's section: across its thickness (`y`) and along the book's height (`z`).
    // A path along +X makes the section's +x world +z... and its +y world +y; rotated here so
    // the section's x runs the book's height.
    let r = BOARD_ROUND.min(t * 0.45);
    let section: Vec<[f64; 2]> = rounded_rect([0.0, length_z], [-t * 0.5, t * 0.5], r, 2);
    let path_length = length(&path);
    let section_length = perimeter(&section);
    let body = Geometry::sweep(section, path.clone());
    let map = UvTransform::IDENTITY
        .scaled([
            0.25 / path_length,
            0.25 * section_length / (length_z - 2.0 * r),
        ])
        .shifted([
            f64::from(shape.cell % 4) * 0.25,
            f64::from(shape.cell / 4) * 0.25,
        ]);
    // The page block: two halves, each on its board, inside the squares.
    let reach = shape.width - SQUARES - 0.002;
    let block_side = |side: f64, segments: u32| -> Geometry {
        let outline = half_block(reach, half, segments);
        let placed: Vec<[f64; 3]> = outline
            .iter()
            .map(|p| [side * p[0], p[1], SQUARES])
            .collect();
        let mut solid = Geometry::sweep_section(placed, [0.0, 0.0, length_z - 2.0 * SQUARES]);
        // Sit on the board, its gutter at the spine's middle, turned with the board.
        let lift = Pose::at([side * (inner - 0.001), t - 0.0003, 0.0])
            .rotated(DQuat::from_rotation_z(side * tilt));
        let pose = lift.compose(solid.pose);
        solid = solid.placed(pose);
        solid
    };
    let paper = |segments: u32| -> Geometry {
        Geometry::union_all([block_side(-1.0, segments), block_side(1.0, segments)])
    };
    // A few leaves lifted off the right half, each a millimetre thick, curling over from the
    // gutter onto the block.
    let mut rng = ashlar_things::SplitMix64::new(shape.cell.into());
    let leaves: Vec<Geometry> = (0..3)
        .map(|k| {
            let rise = half + 0.006 + 0.006 * f64::from(k) + rng.range(0.0, 0.004);
            let lean = 0.55 + 0.12 * f64::from(k);
            let steps = 8;
            let mut top = Vec::new();
            let mut bottom = Vec::new();
            for j in 0..=steps {
                let s = f64::from(j) / f64::from(steps);
                // A quadratic from the gutter up over its crown down onto the block.
                let x = reach * lean * s;
                let y = half * 0.2 * (1.0 - s).powi(2)
                    + 2.0 * (1.0 - s) * s * rise
                    + s * s * (half * 0.86 + 0.0015);
                top.push([x, y + 0.0005]);
                bottom.push([x, y - 0.0005]);
            }
            bottom.reverse();
            let outline: Vec<[f64; 3]> = top
                .into_iter()
                .chain(bottom)
                .map(|p| [p[0] + 0.001, p[1], SQUARES + 0.002])
                .collect();
            let leaf =
                Geometry::sweep_section(outline, [0.0, 0.0, length_z - 2.0 * SQUARES - 0.004]);
            let lift =
                Pose::at([inner - 0.001, t - 0.0003, 0.0]).rotated(DQuat::from_rotation_z(tilt));
            let pose = lift.compose(leaf.pose);
            leaf.placed(pose)
        })
        .collect();
    let mut elements = vec![
        fine(
            intrinsic("cover", body.clone(), "book_cover")
                .uv_transform(map)
                .collision(Collision::Bounds),
            class,
        ),
        fine(
            Element::new(
                "pages",
                union(std::iter::once(paper(10)).chain(leaves)).expect("pages"),
                "page_block",
            )
            .uv(UvMode::Box),
            class,
        ),
        middle(
            intrinsic("cover-light", body, "book_cover").uv_transform(map),
            class,
        ),
        middle(
            Element::new("pages-light", paper(4), "page_block").uv(UvMode::Box),
            class,
        ),
    ];
    let [_, u, _] = shape.footprint();
    elements.push(coarse(
        Element::new(
            "stand-in",
            cube(
                [-a * 0.5 + 0.01, 0.0, 0.0],
                [a * 0.5 - 0.01, (u * 0.4).max(0.01), d],
            ),
            "page_block",
        )
        .uv(UvMode::Box)
        .face_slots(FaceSlots::new().bottom("book_cover")),
        class,
    ));
    elements
}

// --- sci-fi ---------------------------------------------------------------------------

/// `scifi:slate`: a data slate, the sci-fi kit's book. A moulded body with rounded edges,
/// a screen in a recess, an optional rubber grip round its edge and three buttons.
pub struct Slate {
    class: ThingClass,
}

impl Slate {
    /// The family.
    #[must_use]
    pub fn new() -> Self {
        Self {
            class: ThingClass::small(),
        }
    }
}

impl Default for Slate {
    fn default() -> Self {
        Self::new()
    }
}

const SLATE_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "long",
        range: ParamRange::Float([0.16, 0.26]),
        doc: "the long side, metres",
    },
    ParamSpec {
        name: "short",
        range: ParamRange::Float([0.11, 0.18]),
        doc: "the short side, metres",
    },
    ParamSpec {
        name: "depth",
        range: ParamRange::Float([0.008, 0.014]),
        doc: "thickness, metres",
    },
    ParamSpec {
        name: "bezel",
        range: ParamRange::Float([0.006, 0.014]),
        doc: "the rim round the screen, metres",
    },
    ParamSpec {
        name: "grip",
        range: ParamRange::Bool,
        doc: "a rubber band round the edge",
    },
    ParamSpec {
        name: "cell",
        range: ParamRange::Int([0, 15]),
        doc: "which part of the screen's pattern it shows",
    },
];

const SLATE_STATES: &[StateSpec] = &[
    StateSpec {
        name: REST,
        values: &[UPRIGHT, FLAT],
        default: FLAT,
    },
    StateSpec {
        name: "screen",
        values: &["on", "off"],
        default: "on",
    },
];

impl Slate {
    fn dims(params: &Params) -> (f64, f64, f64) {
        (
            params.float("long"),
            params.float("short"),
            params.float("depth"),
        )
    }

    fn upright(request: &ThingRequest) -> bool {
        request.state.get(REST).is_some_and(|s| s == UPRIGHT)
    }
}

/// A turn that stands a flat thing (lying across `x`, up `y`, deep `z`) up on its long edge,
/// its face toward `-x`, its footprint's back edge on `z = 0`.
fn stand_on_edge(thickness: f64, long: f64) -> Pose {
    // A quarter turn about Z takes +y (the face) to -x; then the long side runs up y.
    Pose::at([thickness * 0.5, long * 0.5, 0.0]).rotated(DQuat::from_rotation_z(FRAC_PI_2))
}

impl Family for Slate {
    fn id(&self) -> &str {
        "scifi:slate"
    }

    fn kind(&self) -> &str {
        "book"
    }

    fn class(&self) -> &ThingClass {
        &self.class
    }

    fn params(&self) -> &[ParamSpec] {
        SLATE_PARAMS
    }

    fn states(&self) -> &[StateSpec] {
        SLATE_STATES
    }

    fn variants(&self) -> u32 {
        8
    }

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let (long, short, depth) = Self::dims(&Params::lenient(request, SLATE_PARAMS, self.id()));
        if Self::upright(request) {
            [depth, long, short]
        } else {
            [long, depth, short]
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "body, screen, grip and buttons at three levels"
    )]
    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, SLATE_PARAMS, self.id())?;
        let (long, short, depth) = Self::dims(&params);
        let bezel = params.float("bezel");
        let grip = params.flag("grip");
        let on = request.state.get("screen").is_none_or(|s| s == "on");
        let cell = u32::try_from(params.int("cell")).unwrap_or(0);
        let class = &self.class;
        // Built lying flat: long across x, depth up y, short deep z.
        let band = if grip { 0.0025 } else { 0.0 };
        let body_min = [-long * 0.5 + band, 0.0, band];
        let body_max = [long * 0.5 - band, depth, short - band];
        let recess = 0.0006;
        let screen_min = [body_min[0] + bezel, depth - recess, body_min[2] + bezel];
        let screen_max = [body_max[0] - bezel, depth + 0.001, body_max[2] - bezel];
        let body = rounded(body_min, body_max, 0.002, 2).subtract(cube(screen_min, screen_max));
        // The panel, half a millimetre thick, in the bottom of the recess.
        let panel = cube(
            [
                screen_min[0] + 0.0004,
                depth - recess - 0.0001,
                screen_min[2] + 0.0004,
            ],
            [
                screen_max[0] - 0.0004,
                depth - recess + 0.0002,
                screen_max[2] - 0.0004,
            ],
        );
        // Three buttons on the right of the bezel, standing a millimetre proud.
        let buttons: Vec<Geometry> = (0..3)
            .map(|k| {
                let z = body_min[2] + (body_max[2] - body_min[2]) * (0.35 + 0.15 * f64::from(k));
                Geometry::cylinder(0.0018, 0.0012, 16).placed(Pose::at([
                    body_max[0] - (bezel * 0.5).max(0.004),
                    depth - 0.0006,
                    z,
                ]))
            })
            .collect();
        let screen_slot = if on { "screen" } else { "rubber" };
        let screen_map = UvTransform::IDENTITY
            .shifted([f64::from(cell % 4) * 0.016, f64::from(cell / 4) * 0.016]);
        let mut fine_parts = vec![
            Element::new("body", body, "case")
                .uv(UvMode::Box)
                .collision(Collision::Bounds),
            Element::new("screen", panel.clone(), screen_slot)
                .uv(UvMode::Box)
                .uv_transform(screen_map),
            Element::new("buttons", union(buttons).expect("buttons"), "rubber").uv(UvMode::Box),
        ];
        if grip {
            // A band round the edge at mid-depth: a closed sweep of a rounded section.
            let r = 0.004;
            let (x0, x1) = (-long * 0.5 + band * 0.5, long * 0.5 - band * 0.5);
            let (z0, z1) = (band * 0.5, short - band * 0.5);
            let path: Vec<[f64; 3]> = rounded_rect([x0, x1], [z0, z1], r, 3)
                .into_iter()
                .map(|p| [p[0], depth * 0.5, p[1]])
                .collect();
            // The path runs anticlockwise seen from above, so the section's +x is inward;
            // its inner face is sunk half a millimetre into the body.
            let section = rounded_rect(
                [-band * 0.5, band * 0.5 + 0.0005],
                [-depth * 0.35, depth * 0.35],
                0.0008,
                2,
            );
            fine_parts.push(
                Element::new("grip", Geometry::sweep_closed(section, path), "rubber")
                    .uv(UvMode::Intrinsic),
            );
        }
        let light = vec![
            Element::new(
                "body-light",
                rounded(body_min, body_max, 0.002, 1).subtract(cube(screen_min, screen_max)),
                "case",
            )
            .uv(UvMode::Box),
            Element::new("screen-light", panel, screen_slot)
                .uv(UvMode::Box)
                .uv_transform(screen_map),
        ];
        let stand = vec![
            Element::new(
                "stand-in",
                cube([-long * 0.5, 0.0, 0.0], [long * 0.5, depth, short]),
                "case",
            )
            .uv(UvMode::Box)
            .face_slots(FaceSlots::new().top(screen_slot)),
        ];
        let lie = if Self::upright(request) {
            stand_on_edge(depth, long)
        } else {
            Pose::default()
        };
        let mut part = Part::builder("scifi:slate");
        let laid = |element: Element| {
            let pose = lie.compose(element.geometry.pose);
            let geometry = element.geometry.clone().placed(pose);
            Element {
                geometry,
                ..element
            }
        };
        for element in fine_parts {
            part = part.element(fine(laid(element), class));
        }
        for element in light {
            part = part.element(middle(laid(element), class));
        }
        for element in stand {
            part = part.element(coarse(laid(element), class));
        }
        let [a, u, d] = self.footprint(request);
        Ok(Thing {
            part: part.build()?,
            meta: meta(
                self,
                &["electronic", "readable"],
                [[-a * 0.5, 0.0, 0.0], [a * 0.5, u, d]],
                &[],
                request,
            ),
        })
    }
}

/// `scifi:cartridge`: a data cartridge, the sci-fi kit's book in a row. A moulded block
/// with a label recess on its spine, ribs on its sides and a status light.
pub struct Cartridge {
    class: ThingClass,
}

impl Cartridge {
    /// The family.
    #[must_use]
    pub fn new() -> Self {
        Self {
            class: ThingClass::small(),
        }
    }
}

impl Default for Cartridge {
    fn default() -> Self {
        Self::new()
    }
}

const CARTRIDGE_PARAMS: &[ParamSpec] = &[
    ParamSpec {
        name: "height",
        range: ParamRange::Float([0.095, 0.105]),
        doc: "standing height, metres",
    },
    ParamSpec {
        name: "ribs",
        range: ParamRange::Int([3, 6]),
        doc: "grip ribs on each side",
    },
    ParamSpec {
        name: "lit",
        range: ParamRange::Bool,
        doc: "whether its light is on",
    },
];

const CARTRIDGE_STATES: &[StateSpec] = &[StateSpec {
    name: REST,
    values: &[UPRIGHT, FLAT],
    default: UPRIGHT,
}];

/// A cartridge's thickness and depth.
const CARTRIDGE: [f64; 2] = [0.018, 0.070];

impl Family for Cartridge {
    fn id(&self) -> &str {
        "scifi:cartridge"
    }

    fn kind(&self) -> &str {
        "book"
    }

    fn class(&self) -> &ThingClass {
        &self.class
    }

    fn params(&self) -> &[ParamSpec] {
        CARTRIDGE_PARAMS
    }

    fn states(&self) -> &[StateSpec] {
        CARTRIDGE_STATES
    }

    fn variants(&self) -> u32 {
        4
    }

    fn footprint(&self, request: &ThingRequest) -> [f64; 3] {
        let height = Params::lenient(request, CARTRIDGE_PARAMS, self.id()).float("height");
        let [t, d] = CARTRIDGE;
        if request.state.get(REST).is_some_and(|s| s == FLAT) {
            [height, t, d]
        } else {
            [t, height, d]
        }
    }

    fn make(&self, request: &ThingRequest) -> Result<Thing, ValidationError> {
        let params = Params::of(request, CARTRIDGE_PARAMS, self.id())?;
        let h = params.float("height");
        let ribs = u32::try_from(params.int("ribs")).unwrap_or(3);
        let lit = params.flag("lit");
        let [t, d] = CARTRIDGE;
        let class = &self.class;
        let rib = 0.0008;
        // Upright: thickness across x, height up y, depth along z, its spine (+z) out.
        let body_min = [-t * 0.5 + rib, 0.0, 0.0];
        let body_max = [t * 0.5 - rib, h, d];
        let label_min = [-t * 0.5 + 0.003, h * 0.22, d - 0.0008];
        let label_max = [t * 0.5 - 0.003, h * 0.86, d + 0.001];
        let body = rounded(body_min, body_max, 0.002, 2).subtract(cube(label_min, label_max));
        let ribbed: Vec<Geometry> = (0..ribs)
            .flat_map(|k| {
                let z = d * 0.12 + 0.006 * f64::from(k);
                [-1.0, 1.0].map(|side: f64| {
                    let x0 = if side < 0.0 {
                        -t * 0.5
                    } else {
                        t * 0.5 - rib - 0.0005
                    };
                    cube([x0, h * 0.18, z], [x0 + rib + 0.0005, h * 0.82, z + 0.0025])
                })
            })
            .collect();
        let body = union(std::iter::once(body).chain(ribbed)).expect("a body");
        let label = cube(
            [
                label_min[0] + 0.0004,
                label_min[1] + 0.0004,
                d - 0.0008 - 0.0004,
            ],
            [label_max[0] - 0.0004, label_max[1] - 0.0004, d - 0.0002],
        );
        let led = cube(
            [-0.0025, h * 0.90, d - 0.0012],
            [0.0025, h * 0.93, d + 0.0006],
        );
        let lie = if request.state.get(REST).is_some_and(|s| s == FLAT) {
            Pose::at([h * 0.5, t * 0.5, 0.0]).rotated(DQuat::from_rotation_z(FRAC_PI_2))
        } else {
            Pose::default()
        };
        let laid = |element: Element| {
            let pose = lie.compose(element.geometry.pose);
            let geometry = element.geometry.clone().placed(pose);
            Element {
                geometry,
                ..element
            }
        };
        let elements = [
            fine(
                Element::new("body", body, "case")
                    .uv(UvMode::Box)
                    .collision(Collision::Bounds),
                class,
            ),
            fine(Element::new("label", label, "label").uv(UvMode::Box), class),
            fine(
                Element::new("light", led, if lit { "status_green" } else { "rubber" })
                    .uv(UvMode::Box),
                class,
            ),
            middle(
                Element::new("body-light", rounded(body_min, body_max, 0.002, 1), "case")
                    .uv(UvMode::Box),
                class,
            ),
            coarse(
                Element::new(
                    "stand-in",
                    cube([-t * 0.5, 0.0, 0.0], [t * 0.5, h, d]),
                    "case",
                )
                .uv(UvMode::Box),
                class,
            ),
        ];
        let mut part = Part::builder("scifi:cartridge");
        for element in elements {
            part = part.element(laid(element));
        }
        let [a, u, dd] = self.footprint(request);
        Ok(Thing {
            part: part.build()?,
            meta: meta(
                self,
                &["electronic"],
                [[-a * 0.5, 0.0, 0.0], [a * 0.5, u, dd]],
                &[],
                request,
            ),
        })
    }
}
