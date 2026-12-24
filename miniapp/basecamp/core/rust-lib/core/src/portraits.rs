// SPDX-License-Identifier: MIT OR Apache-2.0
//! Portraits (Logos Pioneers 0.8.0): original front-facing 24×24 pixel portraits, drawn here by
//! our own code from a seed, so they can become a collection with one picture per copy.
//!
//! - **Deterministic.** A portrait is fixed by `(seed, draw)`: SHA-256 of the seed text and the
//!   draw number picks one value of each of the six traits (integer weights, no floats, no
//!   system randomness), and the picture is a pure function of those six picks. The same seed
//!   always gives the same portraits, byte for byte.
//! - **No repeats.** A batch takes draws 0, 1, 2, … and skips any draw whose six picks match a
//!   portrait already in the batch, so no two portraits of a batch look the same. Replacing one
//!   takes the next draw that matches none of the batch.
//! - **Small pictures.** Layered drawing on a 24×24 grid (background, body, head, hair or hat, a
//!   dark outline round the figure, shading, then face and extras), scaled up 10× with no
//!   smoothing into a 240×240 indexed PNG of about 1 KB.
//!
//! The trait list, its weights and every drawing are our own (see docs/PORTRAITS.md).

use std::path::{Path, PathBuf};

use base64::Engine as _;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// Side of the drawing grid, in pixels.
pub const GRID: usize = 24;
/// Each grid pixel becomes SCALE×SCALE pixels in the PNG (nearest-neighbour, no smoothing).
pub const SCALE: u32 = 10;
/// Side of the PNG, in pixels.
pub const PNG_SIDE: u32 = GRID as u32 * SCALE;
/// Portraits in one batch: at most this many (the faucet pays for storing up to 100 pictures).
pub const MAX_COUNT: u32 = 100;
/// Longest seed, in characters.
pub const MAX_SEED_CHARS: usize = 32;
/// The highest draw number a replace may start after (a bound for hostile arguments).
pub const MAX_DRAW: u64 = 1_000_000;
/// Draws tried for one batch or one replacement before giving up (never reached in practice:
/// there are 604,800 trait mixes).
const MAX_SCAN: u64 = 20_000;
/// Folder (in the data folder) for portraits saved for a collection.
pub const SAVE_DIR: &str = "portraits";
/// Sum of the weights of every trait.
pub const WEIGHT_TOTAL: u32 = 1000;

const DOMAIN: &[u8] = b"logos-pioneers/portraits/v1";
const SAVE_DOMAIN: &[u8] = b"logos-pioneers/portraits/save/v1";

// ── Traits ───────────────────────────────────────────────────────────────────

/// One value of a trait and its weight (out of [`WEIGHT_TOTAL`]).
#[derive(Debug, Clone, Copy)]
pub struct TraitValue {
    pub name: &'static str,
    pub weight: u32,
}

/// A trait: its name and values, in pick order.
#[derive(Debug, Clone, Copy)]
pub struct TraitTable {
    pub name: &'static str,
    pub values: &'static [TraitValue],
}

const fn tv(name: &'static str, weight: u32) -> TraitValue {
    TraitValue { name, weight }
}

pub const KIND: usize = 0;
pub const BACKGROUND: usize = 1;
pub const HEADWEAR: usize = 2;
pub const EYES: usize = 3;
pub const MOUTH: usize = 4;
pub const ACCESSORY: usize = 5;

/// The six traits, in the order a draw picks them. Each table's weights add up to 1000.
pub const TRAITS: [TraitTable; 6] = [
    TraitTable {
        name: "Kind",
        values: &[
            tv("Light skin", 140),
            tv("Fair skin", 140),
            tv("Golden skin", 140),
            tv("Tan skin", 140),
            tv("Brown skin", 140),
            tv("Deep skin", 140),
            tv("Robot", 60),
            tv("Stone", 45),
            tv("Skeleton", 35),
            tv("Lantern spirit", 20),
        ],
    },
    TraitTable {
        name: "Background",
        values: &[
            tv("Slate", 150),
            tv("Moss", 130),
            tv("Brass", 120),
            tv("Dusk", 120),
            tv("Sky", 120),
            tv("Rose", 110),
            tv("Sand", 110),
            tv("Night sky", 60),
            tv("Sunrise", 50),
            tv("Signal grid", 30),
        ],
    },
    TraitTable {
        name: "Hair or hat",
        values: &[
            tv("Bare", 120),
            tv("Crop", 130),
            tv("Parted", 120),
            tv("Curls", 110),
            tv("Long locks", 110),
            tv("Top knot", 80),
            tv("Pioneer hat", 100),
            tv("Lamp helmet", 80),
            tv("Laurel", 60),
            tv("Sprout", 50),
            tv("Node crown", 25),
            tv("Head lantern", 15),
        ],
    },
    TraitTable {
        name: "Eyes",
        values: &[
            tv("Bright", 250),
            tv("Sleepy", 160),
            tv("Wide", 140),
            tv("Wink", 100),
            tv("Round specs", 130),
            tv("Monocle", 80),
            tv("Signal visor", 100),
            tv("Star eyes", 40),
        ],
    },
    TraitTable {
        name: "Mouth",
        values: &[
            tv("Calm", 230),
            tv("Grin", 200),
            tv("Smirk", 160),
            tv("Surprised", 130),
            tv("Whistle", 110),
            tv("Toothy grin", 100),
            tv("Tongue out", 70),
        ],
    },
    TraitTable {
        name: "Accessory",
        values: &[
            tv("None", 300),
            tv("Pioneer scarf", 130),
            tv("Freckles", 120),
            tv("Compass pendant", 100),
            tv("Node pin", 100),
            tv("Plaster", 80),
            tv("Firefly", 70),
            tv("Hand lantern", 60),
            tv("Feather", 40),
        ],
    },
];

/// The six picks of one portrait (an index into each [`TRAITS`] table).
pub type Picks = [usize; 6];

/// Percent with one decimal, from a weight out of 1000 ("14.0%").
pub fn percent_text(weight: u32) -> String {
    format!("{}.{}%", weight / 10, weight % 10)
}

/// The value picked by `r` (any u32) from a table by weight. Integer only.
fn pick(table: &TraitTable, r: u32) -> usize {
    let mut x = r % WEIGHT_TOTAL;
    for (i, v) in table.values.iter().enumerate() {
        if x < v.weight {
            return i;
        }
        x -= v.weight;
    }
    table.values.len() - 1
}

/// The six picks of draw `draw` of `seed` (a seed already checked by [`validate_seed`]).
pub fn picks_for(seed: &str, draw: u64) -> Picks {
    let mut h = Sha256::new();
    h.update(DOMAIN);
    h.update([0u8]);
    h.update((seed.len() as u64).to_le_bytes());
    h.update(seed.as_bytes());
    h.update(draw.to_le_bytes());
    let d = h.finalize();
    let mut out = [0usize; 6];
    for (i, slot) in out.iter_mut().enumerate() {
        let r = u32::from_le_bytes([d[i * 4], d[i * 4 + 1], d[i * 4 + 2], d[i * 4 + 3]]);
        *slot = pick(&TRAITS[i], r);
    }
    out
}

/// "3-0-6-1-2-0": the picks as one key (two portraits with one key look the same).
pub fn picks_key(p: &Picks) -> String {
    p.iter()
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join("-")
}

/// One portrait in about this many has this exact mix of six values (1000^6 over the product
/// of the six weights, rounded down).
pub fn one_in(p: &Picks) -> u128 {
    let mut prod: u128 = 1;
    for (i, &v) in p.iter().enumerate() {
        prod *= u128::from(TRAITS[i].values[v].weight);
    }
    let all = u128::from(WEIGHT_TOTAL).pow(6);
    all / prod.max(1)
}

/// Checks a seed: 1 to 32 characters after trimming, letters A–Z or a–z, digits, spaces, `-`,
/// `_` or `.` only. Returns the trimmed seed.
pub fn validate_seed(raw: &str) -> Result<String, String> {
    let seed = raw.trim();
    if seed.is_empty() {
        return Err("Enter a seed, or press Shuffle for a new one.".to_owned());
    }
    if seed.chars().count() > MAX_SEED_CHARS {
        return Err(format!("A seed is at most {MAX_SEED_CHARS} characters."));
    }
    if !seed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
    {
        return Err(
            "A seed can use letters, digits, spaces, dashes, dots and underscores only.".to_owned(),
        );
    }
    Ok(seed.to_owned())
}

/// Checks a portrait count given as text: a whole number from 1 to 100.
pub fn validate_count(raw: &str) -> Result<u32, String> {
    let t = raw.trim();
    let bad = || format!("Portraits: a whole number from 1 to {MAX_COUNT}.");
    if t.is_empty() || t.len() > 6 || !t.chars().all(|c| c.is_ascii_digit()) {
        return Err(bad());
    }
    let n: u32 = t.parse().map_err(|_| bad())?;
    if n == 0 || n > MAX_COUNT {
        return Err(bad());
    }
    Ok(n)
}

// ── Drawing ──────────────────────────────────────────────────────────────────

type Rgb = [u8; 3];

const OUTLINE: Rgb = [30, 26, 36];
const WHITE: Rgb = [244, 242, 234];
const BRASS: Rgb = [204, 158, 72];
const BRASS_DARK: Rgb = [140, 100, 44];
const GLOW: Rgb = [255, 218, 112];
const GLOW_CORE: Rgb = [255, 246, 206];
const TEAL: Rgb = [70, 206, 196];
const TEAL_DARK: Rgb = [34, 104, 110];

fn darken(c: Rgb) -> Rgb {
    [
        (u16::from(c[0]) * 3 / 4) as u8,
        (u16::from(c[1]) * 3 / 4) as u8,
        (u16::from(c[2]) * 3 / 4) as u8,
    ]
}

fn lighten(c: Rgb) -> Rgb {
    [
        c[0] + (255 - c[0]) / 4,
        c[1] + (255 - c[1]) / 4,
        c[2] + (255 - c[2]) / 4,
    ]
}

/// The colours of one kind: skin (or metal, bone, glass, stone) in three tones, and what the
/// face is drawn with.
#[derive(Clone, Copy)]
struct KindLook {
    base: Rgb,
    shade: Rgb,
    light: Rgb,
    /// Pupils, closed eyes.
    ink: Rgb,
    /// Eye whites (a skeleton's sockets, a robot's screen).
    white: Rgb,
    /// The mouth line.
    lip: Rgb,
    /// Draws brows, a nose and ears (people).
    human: bool,
}

const ROBOT: usize = 6;
const STONE: usize = 7;
const SKELETON: usize = 8;
const LANTERN: usize = 9;

fn kind_look(kind: usize) -> KindLook {
    let person = |base: Rgb, shade: Rgb, light: Rgb, lip: Rgb, ink: Rgb| KindLook {
        base,
        shade,
        light,
        ink,
        white: WHITE,
        lip,
        human: true,
    };
    match kind {
        0 => person(
            [247, 216, 190],
            [222, 180, 152],
            [252, 232, 214],
            [196, 116, 108],
            [50, 34, 30],
        ),
        1 => person(
            [236, 194, 160],
            [206, 158, 124],
            [246, 214, 186],
            [180, 104, 92],
            [50, 34, 30],
        ),
        2 => person(
            [224, 172, 122],
            [192, 138, 94],
            [236, 194, 150],
            [164, 92, 76],
            [48, 30, 24],
        ),
        3 => person(
            [198, 142, 100],
            [164, 110, 74],
            [214, 166, 124],
            [136, 74, 60],
            [44, 26, 20],
        ),
        4 => person(
            [152, 100, 66],
            [120, 76, 48],
            [176, 124, 86],
            [92, 48, 38],
            [30, 18, 14],
        ),
        5 => person(
            [100, 64, 44],
            [76, 46, 32],
            [124, 84, 60],
            [56, 30, 24],
            [22, 12, 10],
        ),
        ROBOT => KindLook {
            base: [150, 170, 182],
            shade: [110, 128, 142],
            light: [196, 212, 222],
            ink: [86, 240, 226],
            white: [36, 44, 58],
            lip: [86, 240, 226],
            human: false,
        },
        STONE => KindLook {
            base: [152, 152, 160],
            shade: [114, 114, 124],
            light: [186, 186, 194],
            ink: [46, 46, 56],
            white: [210, 210, 216],
            lip: [70, 70, 82],
            human: false,
        },
        SKELETON => KindLook {
            base: [232, 228, 210],
            shade: [186, 180, 160],
            light: [250, 248, 238],
            ink: [255, 206, 104],
            white: [44, 36, 44],
            lip: [72, 64, 72],
            human: false,
        },
        _ => KindLook {
            // Lantern spirit: warm glass in a brass frame.
            base: [252, 196, 96],
            shade: [226, 150, 64],
            light: [255, 236, 172],
            ink: [96, 50, 22],
            white: [255, 246, 206],
            lip: [124, 64, 28],
            human: false,
        },
    }
}

const HAIR: [Rgb; 5] = [
    [46, 36, 34],
    [94, 60, 38],
    [158, 76, 44],
    [226, 188, 112],
    [204, 204, 212],
];

/// Jacket colour for each background (chosen to stand out from it).
const CLOTHES: [Rgb; 10] = [
    [74, 104, 78],
    [76, 72, 118],
    [62, 78, 108],
    [124, 86, 56],
    [156, 72, 60],
    [52, 96, 102],
    [94, 66, 106],
    [174, 124, 66],
    [56, 72, 100],
    [184, 154, 102],
];

/// Hair colour: a fixed function of the other picks (so a mix always looks the same).
fn hair_colour(p: &Picks) -> Rgb {
    HAIR[(p[KIND] * 7 + p[BACKGROUND] * 3 + p[EYES] * 5 + p[MOUTH]) % HAIR.len()]
}

struct Canvas {
    px: [[Rgb; GRID]; GRID],
    fig: [[bool; GRID]; GRID],
}

impl Canvas {
    fn new() -> Self {
        Self {
            px: [[[0, 0, 0]; GRID]; GRID],
            fig: [[false; GRID]; GRID],
        }
    }

    fn inside(x: i32, y: i32) -> bool {
        (0..GRID as i32).contains(&x) && (0..GRID as i32).contains(&y)
    }

    /// Paints a pixel (no change to the figure).
    fn set(&mut self, x: i32, y: i32, c: Rgb) {
        if Self::inside(x, y) {
            self.px[y as usize][x as usize] = c;
        }
    }

    /// Paints a pixel that is part of the figure (the outline goes round these).
    fn fig(&mut self, x: i32, y: i32, c: Rgb) {
        if Self::inside(x, y) {
            self.px[y as usize][x as usize] = c;
            self.fig[y as usize][x as usize] = true;
        }
    }

    fn get(&self, x: i32, y: i32) -> Option<Rgb> {
        Self::inside(x, y).then(|| self.px[y as usize][x as usize])
    }

    fn is_fig(&self, x: i32, y: i32) -> bool {
        Self::inside(x, y) && self.fig[y as usize][x as usize]
    }

    /// Figure pixels x0..=x1 on row y.
    fn row(&mut self, y: i32, x0: i32, x1: i32, c: Rgb) {
        for x in x0..=x1 {
            self.fig(x, y, c);
        }
    }

    /// A centred figure row of half width `hw`: x from 12-hw to 11+hw.
    fn sym(&mut self, y: i32, hw: i32, c: Rgb) {
        self.row(y, 12 - hw, 11 + hw, c);
    }

    /// Paints (x, y) and its mirror (23-x, y).
    fn pair(&mut self, x: i32, y: i32, c: Rgb) {
        self.set(x, y, c);
        self.set(23 - x, y, c);
    }

    fn fig_pair(&mut self, x: i32, y: i32, c: Rgb) {
        self.fig(x, y, c);
        self.fig(23 - x, y, c);
    }

    /// A dark line round the figure: every background pixel that touches the figure.
    fn outline(&mut self) {
        let mut edge = [[false; GRID]; GRID];
        for y in 0..GRID as i32 {
            for x in 0..GRID as i32 {
                if self.is_fig(x, y) {
                    continue;
                }
                if self.is_fig(x - 1, y)
                    || self.is_fig(x + 1, y)
                    || self.is_fig(x, y - 1)
                    || self.is_fig(x, y + 1)
                {
                    edge[y as usize][x as usize] = true;
                }
            }
        }
        for (y, row) in edge.iter().enumerate() {
            for (x, &e) in row.iter().enumerate() {
                if e {
                    self.px[y][x] = OUTLINE;
                }
            }
        }
    }
}

fn draw_background(cv: &mut Canvas, bg: usize) {
    for y in 0..GRID as i32 {
        for x in 0..GRID as i32 {
            let c = match bg {
                0 => [120, 134, 152],
                1 => [128, 160, 118],
                2 => [214, 178, 98],
                3 => [150, 128, 178],
                4 => [138, 190, 222],
                5 => [222, 150, 160],
                6 => [228, 210, 170],
                7 => [34, 40, 74],
                8 => match y {
                    0..=7 => [250, 200, 124],
                    8..=15 => [242, 154, 122],
                    _ => [202, 112, 124],
                },
                _ => {
                    if x % 8 == 4 && y % 8 == 4 {
                        [132, 222, 204]
                    } else if x % 4 == 0 || y % 4 == 0 {
                        [62, 104, 108]
                    } else {
                        [40, 62, 70]
                    }
                }
            };
            cv.set(x, y, c);
        }
    }
    if bg == 7 {
        for (x, y) in [
            (2, 2),
            (20, 1),
            (5, 7),
            (21, 8),
            (1, 13),
            (22, 15),
            (16, 3),
            (8, 1),
        ] {
            cv.set(x, y, [240, 236, 196]);
        }
        cv.set(3, 4, [150, 156, 190]);
        cv.set(19, 5, [150, 156, 190]);
    }
}

/// Body: shoulders in a jacket (a V of the neck showing), and the neck.
fn draw_body(cv: &mut Canvas, kind: usize, look: &KindLook, jacket: Rgb) {
    let jshade = darken(jacket);
    let jlight = lighten(jacket);
    cv.sym(20, 6, jacket);
    cv.sym(21, 8, jacket);
    cv.sym(22, 9, jacket);
    cv.sym(23, 9, jacket);
    for y in 21..=23 {
        for x in 16..=20 {
            if cv.is_fig(x, y) {
                cv.fig(x, y, jshade);
            }
        }
    }
    cv.fig(17, 20, jshade);
    // Neck, and the V of the jacket.
    match kind {
        SKELETON => {
            for y in 18..=21 {
                cv.fig(11, y, look.base);
                cv.fig(12, y, look.shade);
            }
            cv.fig(10, 20, jacket);
            cv.fig(13, 20, jacket);
            cv.set(11, 19, look.shade);
        }
        LANTERN => {
            cv.row(18, 10, 13, BRASS_DARK);
            cv.row(19, 9, 14, BRASS);
            cv.fig(14, 19, BRASS_DARK);
            cv.row(20, 10, 13, jlight);
        }
        _ => {
            let neck = if kind == ROBOT { look.shade } else { look.base };
            cv.row(18, 10, 13, look.shade);
            cv.row(19, 10, 13, neck);
            cv.fig(13, 19, look.shade);
            cv.row(20, 10, 13, neck);
            cv.row(21, 11, 12, neck);
            cv.fig(13, 20, look.shade);
            if kind == ROBOT {
                cv.set(10, 19, look.light);
                cv.set(10, 20, look.light);
            }
        }
    }
    cv.fig(9, 20, jlight);
    cv.fig(14, 20, jlight);
    cv.fig(10, 21, jlight);
    cv.fig(13, 21, jlight);
}

const HUMAN_HEAD: [(i32, i32); 14] = [
    (4, 3),
    (5, 4),
    (6, 5),
    (7, 5),
    (8, 5),
    (9, 5),
    (10, 5),
    (11, 5),
    (12, 5),
    (13, 5),
    (14, 5),
    (15, 4),
    (16, 3),
    (17, 2),
];

const SKULL: [(i32, i32); 14] = [
    (4, 3),
    (5, 4),
    (6, 5),
    (7, 5),
    (8, 5),
    (9, 5),
    (10, 5),
    (11, 5),
    (12, 5),
    (13, 4),
    (14, 4),
    (15, 4),
    (16, 3),
    (17, 2),
];

/// Fills rows of a head (base), with the right edge in shade and a highlight top left.
fn fill_head(cv: &mut Canvas, rows: &[(i32, i32)], look: &KindLook) {
    for &(y, hw) in rows {
        cv.sym(y, hw, look.base);
        cv.fig(11 + hw, y, look.shade);
    }
}

fn draw_head(cv: &mut Canvas, kind: usize, look: &KindLook) {
    match kind {
        ROBOT => {
            let mut rows = Vec::new();
            for y in 4..=17 {
                rows.push((y, if y == 4 || y == 17 { 4 } else { 5 }));
            }
            fill_head(cv, &rows, look);
            cv.sym(17, 4, look.shade);
            cv.fig(8, 5, look.light);
            cv.fig(9, 5, look.light);
            cv.fig(8, 6, look.light);
            // Antenna and bulb.
            cv.fig(11, 3, look.shade);
            cv.fig(12, 3, look.shade);
            cv.fig(12, 2, look.shade);
            cv.fig(11, 1, look.ink);
            cv.fig(12, 1, look.ink);
            // Side bolts and two rivets.
            for y in 9..=12 {
                cv.fig_pair(6, y, look.shade);
            }
            cv.set(8, 16, look.shade);
            cv.set(15, 16, look.shade);
            // A seam under the eyes.
            for x in 8..=15 {
                cv.set(x, 12, look.shade);
            }
        }
        SKELETON => {
            fill_head(cv, &SKULL, look);
            cv.fig(8, 6, look.light);
            cv.fig(9, 5, look.light);
            // Sockets, nose hole and the jaw line.
            for y in 9..=10 {
                for x in 8..=10 {
                    cv.pair(x, y, look.white);
                }
            }
            cv.set(11, 12, look.white);
            cv.set(12, 12, look.white);
            cv.set(8, 13, look.shade);
            cv.set(15, 13, look.shade);
            for x in 9..=14 {
                cv.set(x, 16, look.shade);
            }
        }
        LANTERN => {
            // Handle, cap, glass in a frame, base.
            cv.row(1, 10, 13, BRASS);
            cv.fig(10, 2, BRASS);
            cv.fig(13, 2, BRASS_DARK);
            cv.row(3, 9, 14, BRASS);
            cv.row(4, 8, 15, BRASS);
            cv.fig(14, 3, BRASS_DARK);
            cv.fig(15, 4, BRASS_DARK);
            for y in 5..=15 {
                cv.sym(y, 5, look.base);
                cv.fig(7, y, BRASS);
                cv.fig(16, y, BRASS_DARK);
                cv.fig(15, y, look.shade);
                cv.fig(8, y, look.shade);
            }
            for y in 7..=13 {
                for x in 9..=14 {
                    cv.fig(x, y, look.light);
                }
            }
            cv.row(16, 8, 15, BRASS);
            cv.fig(15, 16, BRASS_DARK);
            cv.row(17, 9, 14, BRASS_DARK);
        }
        STONE => {
            let mut rows = Vec::new();
            for y in 4..=17 {
                rows.push((y, if y == 4 || y == 17 { 4 } else { 5 }));
            }
            fill_head(cv, &rows, look);
            cv.sym(17, 4, look.shade);
            cv.fig(8, 5, look.light);
            cv.fig(9, 5, look.light);
            cv.fig(8, 6, look.light);
            // Ears, a crack and a nose.
            cv.fig(6, 10, look.base);
            cv.fig(6, 11, look.shade);
            cv.fig(17, 10, look.shade);
            cv.fig(17, 11, look.shade);
            let crack = darken(look.shade);
            for (x, y) in [(14, 5), (13, 6), (13, 7), (14, 8)] {
                cv.set(x, y, crack);
            }
            cv.set(12, 11, look.shade);
            cv.set(11, 12, look.shade);
            cv.set(12, 12, look.shade);
        }
        _ => {
            fill_head(cv, &HUMAN_HEAD, look);
            cv.fig(10, 17, look.shade);
            cv.fig(11, 17, look.shade);
            cv.fig(12, 17, look.shade);
            cv.fig(13, 16, look.shade);
            cv.fig(8, 6, look.light);
            cv.fig(9, 5, look.light);
            cv.fig(8, 7, look.light);
            // Ears and a nose.
            cv.fig(6, 10, look.base);
            cv.fig(6, 11, look.shade);
            cv.fig(17, 10, look.shade);
            cv.fig(17, 11, look.shade);
            cv.set(12, 11, look.shade);
            cv.set(11, 12, look.shade);
            cv.set(12, 12, look.shade);
        }
    }
}

fn draw_headwear(cv: &mut Canvas, hw: usize, hair: Rgb, look: &KindLook) {
    let hs = darken(hair);
    let hl = lighten(hair);
    match hw {
        // Crop
        1 => {
            cv.row(3, 9, 14, hair);
            cv.row(4, 8, 15, hair);
            cv.row(5, 7, 16, hair);
            cv.fig_pair(7, 6, hair);
            cv.fig(10, 3, hl);
            cv.fig(11, 3, hl);
            cv.fig(14, 3, hs);
            cv.fig(15, 4, hs);
            cv.fig(16, 5, hs);
            cv.fig(16, 6, hs);
        }
        // Parted
        2 => {
            cv.row(2, 9, 14, hair);
            cv.row(3, 8, 15, hair);
            cv.row(4, 7, 16, hair);
            cv.row(5, 7, 9, hair);
            cv.row(5, 11, 16, hair);
            cv.fig(7, 6, hair);
            cv.row(6, 14, 16, hair);
            cv.fig_pair(7, 7, hair);
            cv.fig(9, 3, hl);
            cv.fig(10, 3, hl);
            cv.fig(10, 4, look.base);
            cv.fig(15, 3, hs);
            cv.fig(16, 4, hs);
            cv.fig(16, 5, hs);
            cv.fig(16, 7, hs);
        }
        // Curls
        3 => {
            cv.row(1, 9, 14, hair);
            cv.row(2, 7, 16, hair);
            cv.row(3, 6, 17, hair);
            cv.row(4, 5, 18, hair);
            for y in 5..=8 {
                let w = match y {
                    5 => 3,
                    6 => 2,
                    7 => 1,
                    _ => 0,
                };
                cv.row(y, 5, 5 + w, hair);
                cv.row(y, 18 - w, 18, hair);
            }
            for y in 1..=8 {
                for x in 5..=18 {
                    if cv.get(x, y) == Some(hair) {
                        if (x + 2 * y) % 4 == 0 {
                            cv.fig(x, y, hl);
                        } else if x >= 16 && (x + y) % 3 == 0 {
                            cv.fig(x, y, hs);
                        }
                    }
                }
            }
        }
        // Long locks
        4 => {
            cv.row(2, 9, 14, hair);
            cv.row(3, 8, 15, hair);
            cv.row(4, 7, 16, hair);
            cv.row(5, 6, 17, hair);
            for y in 6..=19 {
                cv.fig(6, y, hair);
                cv.fig(17, y, hs);
            }
            for y in 8..=18 {
                cv.fig(5, y, hair);
                cv.fig(18, y, hs);
            }
            for y in 6..=8 {
                cv.fig(7, y, hair);
                cv.fig(16, y, hs);
            }
            cv.fig(9, 2, hl);
            cv.fig(10, 2, hl);
            cv.fig(8, 3, hl);
        }
        // Top knot
        5 => {
            cv.row(3, 9, 14, hair);
            cv.row(4, 8, 15, hair);
            cv.row(5, 7, 16, hair);
            cv.fig_pair(7, 6, hair);
            cv.row(0, 11, 12, hair);
            cv.row(1, 10, 13, hair);
            cv.row(2, 11, 12, hs);
            cv.fig(11, 0, hl);
            cv.fig(10, 3, hl);
            cv.fig(16, 5, hs);
            cv.fig(13, 1, hs);
        }
        // Pioneer hat: a felt crown with a brass band and a wide brim.
        6 => {
            let felt = [164, 124, 78];
            let felt_dark = [124, 90, 56];
            let band = [92, 58, 42];
            cv.row(0, 9, 14, felt);
            cv.fig(11, 0, felt_dark);
            cv.fig(12, 0, felt_dark);
            cv.row(1, 8, 15, felt);
            cv.row(2, 8, 15, felt);
            cv.row(3, 8, 15, band);
            cv.fig(9, 3, BRASS);
            cv.fig(15, 1, felt_dark);
            cv.fig(15, 2, felt_dark);
            cv.row(4, 4, 19, felt);
            for x in 16..=19 {
                cv.fig(x, 4, felt_dark);
            }
            cv.fig_pair(4, 5, felt_dark);
            cv.fig(9, 1, lighten(felt));
            // The brim's shadow on the forehead.
            for x in 8..=15 {
                if cv.get(x, 5) == Some(look.base) || cv.get(x, 5) == Some(look.light) {
                    cv.set(x, 5, look.shade);
                }
            }
        }
        // Lamp helmet: a green helmet with a lamp at the front.
        7 => {
            let shell = [72, 112, 92];
            let shell_dark = [50, 82, 66];
            cv.row(1, 9, 14, shell);
            cv.row(2, 8, 15, shell);
            cv.row(3, 7, 16, shell);
            cv.row(4, 7, 16, shell);
            cv.row(5, 6, 17, shell_dark);
            cv.fig(15, 2, shell_dark);
            cv.fig(16, 3, shell_dark);
            cv.fig(16, 4, shell_dark);
            cv.fig(9, 1, lighten(shell));
            cv.fig(8, 2, lighten(shell));
            for y in 2..=3 {
                cv.fig(10, y, BRASS_DARK);
                cv.fig(13, y, BRASS_DARK);
                cv.fig(11, y, GLOW);
                cv.fig(12, y, GLOW);
            }
            cv.fig(11, 2, GLOW_CORE);
        }
        // Laurel: leaves round the crown of the head.
        8 => {
            let leaf = [104, 160, 72];
            let leaf_dark = [66, 110, 52];
            for (x, y) in [
                (9, 3),
                (11, 3),
                (12, 3),
                (14, 3),
                (7, 4),
                (8, 4),
                (6, 5),
                (7, 5),
                (6, 6),
                (6, 7),
            ] {
                let c = if (x + y) % 2 == 0 { leaf } else { leaf_dark };
                cv.fig(x, y, c);
                cv.fig(23 - x, y, if c == leaf { leaf_dark } else { leaf });
            }
        }
        // Sprout: a seedling growing from the top of the head.
        9 => {
            let leaf = [120, 192, 82];
            let stem = [66, 120, 52];
            cv.fig(12, 3, stem);
            cv.fig(12, 2, stem);
            cv.fig(10, 1, leaf);
            cv.fig(11, 1, leaf);
            cv.fig(11, 2, stem);
            cv.fig(13, 0, leaf);
            cv.fig(14, 0, leaf);
            cv.fig(13, 1, leaf);
            cv.fig(14, 1, stem);
        }
        // Node crown: a gold band with three points, each a teal node.
        10 => {
            let gold = [226, 186, 80];
            let gold_dark = [168, 130, 52];
            cv.row(3, 8, 15, gold);
            cv.fig(15, 3, gold_dark);
            cv.fig_pair(8, 2, gold);
            cv.fig(15, 2, gold_dark);
            cv.fig(11, 2, gold);
            cv.fig(12, 2, gold_dark);
            cv.fig_pair(8, 1, TEAL);
            cv.fig(11, 1, TEAL);
            cv.fig(12, 1, TEAL_DARK);
            cv.fig(11, 0, TEAL);
            cv.fig(12, 0, TEAL);
            cv.set(10, 3, TEAL);
            cv.set(13, 3, TEAL);
        }
        // Head lantern: a little lantern sitting on the head.
        11 => {
            cv.row(0, 11, 12, BRASS_DARK);
            cv.row(1, 10, 13, BRASS);
            for y in 2..=3 {
                cv.fig(10, y, BRASS);
                cv.fig(11, y, GLOW);
                cv.fig(12, y, GLOW);
                cv.fig(13, y, BRASS_DARK);
            }
            cv.fig(11, 2, GLOW_CORE);
            cv.row(4, 10, 13, BRASS_DARK);
        }
        // Bare
        _ => {}
    }
}

/// Extras that change the outline (drawn before it).
fn draw_extra_shape(cv: &mut Canvas, extra: usize) {
    match extra {
        // Pioneer scarf, with a tail.
        1 => {
            let scarf = [190, 64, 58];
            let scarf_dark = [146, 46, 44];
            cv.row(18, 9, 14, scarf);
            cv.row(19, 9, 14, scarf);
            cv.fig(14, 18, scarf_dark);
            cv.fig(14, 19, scarf_dark);
            cv.fig(13, 19, scarf_dark);
            cv.fig(13, 20, scarf);
            cv.fig(14, 20, scarf_dark);
            cv.fig(14, 21, scarf);
            cv.fig(10, 18, lighten(scarf));
        }
        // Hand lantern, held up beside the shoulder.
        7 => {
            cv.row(14, 3, 4, BRASS_DARK);
            cv.row(15, 2, 5, BRASS);
            for y in 16..=18 {
                cv.fig(2, y, BRASS);
                cv.fig(3, y, GLOW);
                cv.fig(4, y, GLOW);
                cv.fig(5, y, BRASS_DARK);
            }
            cv.fig(3, 17, GLOW_CORE);
            cv.row(19, 2, 5, BRASS_DARK);
        }
        // Feather, tucked above the right ear.
        8 => {
            let vane = [76, 150, 200];
            let vane_dark = [48, 104, 150];
            for (x, y) in [
                (19, 1),
                (19, 2),
                (18, 3),
                (18, 4),
                (18, 5),
                (17, 6),
                (17, 7),
            ] {
                cv.fig(x, y, vane);
            }
            for (x, y) in [(20, 1), (20, 2), (19, 3), (19, 4), (19, 5), (18, 6)] {
                cv.fig(x, y, vane_dark);
            }
            cv.fig(18, 4, WHITE);
        }
        _ => {}
    }
}

fn draw_eyes(cv: &mut Canvas, eyes: usize, look: &KindLook) {
    let open = |cv: &mut Canvas, left: bool, row: i32| {
        let (a, b) = if left { (8, 10) } else { (13, 15) };
        cv.set(a, row, look.white);
        cv.set(a + 1, row, look.ink);
        cv.set(b, row, look.white);
    };
    let closed = |cv: &mut Canvas, left: bool| {
        let (a, b) = if left { (8, 10) } else { (13, 15) };
        for x in a..=b {
            cv.set(x, 10, look.ink);
        }
        if look.human {
            cv.set(a, 9, look.shade);
            cv.set(b, 9, look.shade);
        }
    };
    let brows = |cv: &mut Canvas, y: i32| {
        if look.human {
            let brow = darken(look.shade);
            for x in 8..=10 {
                cv.pair(x, y, brow);
            }
        }
    };
    match eyes {
        // Sleepy
        1 => {
            closed(cv, true);
            closed(cv, false);
            brows(cv, 8);
        }
        // Wide
        2 => {
            for x in 8..=10 {
                cv.pair(x, 9, look.white);
            }
            open(cv, true, 10);
            open(cv, false, 10);
            brows(cv, 7);
            if !look.human {
                // A taller glow: a skeleton's sockets already fill the row above.
                cv.set(9, 9, look.ink);
                cv.set(14, 9, look.ink);
            }
        }
        // Wink
        3 => {
            open(cv, true, 10);
            closed(cv, false);
            brows(cv, 8);
        }
        // Round specs
        4 => {
            open(cv, true, 10);
            open(cv, false, 10);
            let frame = [196, 150, 62];
            for x in 8..=10 {
                cv.pair(x, 9, frame);
                cv.pair(x, 11, frame);
            }
            cv.pair(7, 10, frame);
            cv.pair(11, 10, frame);
        }
        // Monocle on the right eye, its chain down the cheek.
        5 => {
            open(cv, true, 10);
            open(cv, false, 10);
            brows(cv, 8);
            for x in 13..=15 {
                cv.set(x, 9, BRASS);
                cv.set(x, 11, BRASS);
            }
            cv.set(12, 10, BRASS);
            cv.set(16, 10, BRASS);
            for (x, y) in [(16, 12), (16, 13), (17, 14), (17, 15)] {
                cv.set(x, y, BRASS_DARK);
            }
        }
        // Signal visor: a lit band across the eyes.
        6 => {
            for x in 6..=17 {
                cv.set(x, 9, TEAL_DARK);
                cv.set(x, 10, [60, 196, 196]);
            }
            cv.set(13, 10, [220, 255, 248]);
            cv.set(14, 10, [150, 240, 232]);
        }
        // Star eyes
        7 => {
            let star = [255, 214, 80];
            for cx in [9, 14] {
                cv.set(cx, 9, star);
                cv.set(cx, 11, star);
                cv.set(cx - 1, 10, star);
                cv.set(cx + 1, 10, star);
                cv.set(cx, 10, [255, 250, 222]);
            }
        }
        // Bright
        _ => {
            open(cv, true, 10);
            open(cv, false, 10);
            brows(cv, 8);
        }
    }
}

fn draw_mouth(cv: &mut Canvas, mouth: usize, look: &KindLook) {
    let line = |cv: &mut Canvas| {
        for x in 10..=13 {
            cv.set(x, 14, look.lip);
        }
    };
    match mouth {
        // Grin
        1 => {
            line(cv);
            cv.set(9, 13, look.lip);
            cv.set(14, 13, look.lip);
        }
        // Smirk
        2 => {
            line(cv);
            cv.set(14, 13, look.lip);
        }
        // Surprised
        3 => {
            let o = darken(look.lip);
            for (x, y) in [(11, 14), (12, 14), (11, 15), (12, 15)] {
                cv.set(x, y, o);
            }
        }
        // Whistle
        4 => {
            cv.set(12, 14, darken(look.lip));
            cv.set(11, 14, look.lip);
            cv.set(13, 14, look.lip);
            cv.set(12, 13, look.lip);
            cv.set(12, 15, look.lip);
        }
        // Toothy grin
        5 => {
            cv.set(9, 13, look.lip);
            cv.set(14, 13, look.lip);
            cv.set(9, 14, look.lip);
            cv.set(14, 14, look.lip);
            for x in 10..=13 {
                cv.set(x, 14, WHITE);
                cv.set(x, 15, look.lip);
            }
        }
        // Tongue out
        6 => {
            line(cv);
            cv.set(12, 15, [226, 104, 120]);
            cv.set(13, 15, [196, 80, 100]);
        }
        // Calm
        _ => line(cv),
    }
}

/// Extras drawn over the finished figure (no change to the outline).
fn draw_extra_detail(cv: &mut Canvas, extra: usize, look: &KindLook) {
    match extra {
        // Freckles (clear of the mouth corners at 9/14, 13, which tell Grin and Smirk from Calm).
        2 => {
            let dot = darken(look.shade);
            for (x, y) in [(8, 12), (10, 12), (8, 13)] {
                cv.pair(x, y, dot);
            }
        }
        // Compass pendant on a cord.
        3 => {
            let cord = [70, 50, 40];
            cv.set(10, 20, cord);
            cv.set(13, 20, cord);
            cv.set(11, 21, BRASS);
            cv.set(12, 21, BRASS);
            cv.set(11, 22, BRASS_DARK);
            cv.set(12, 22, [214, 60, 54]);
        }
        // Node pin on the jacket.
        4 => {
            for (x, y) in [
                (15, 21),
                (16, 21),
                (17, 21),
                (15, 22),
                (17, 22),
                (15, 23),
                (16, 23),
                (17, 23),
            ] {
                cv.set(x, y, BRASS);
            }
            cv.set(16, 22, TEAL);
        }
        // Plaster on the cheek.
        5 => {
            let tape = [238, 216, 174];
            for (x, y) in [(14, 12), (15, 12), (15, 13), (16, 13)] {
                cv.set(x, y, tape);
            }
            cv.set(15, 12, [212, 186, 140]);
        }
        // Firefly: two glowing sparks in the air.
        6 => {
            let halo = [196, 226, 120];
            cv.set(3, 7, [240, 255, 150]);
            cv.set(2, 7, halo);
            cv.set(4, 7, halo);
            cv.set(3, 6, halo);
            cv.set(3, 8, halo);
            cv.set(20, 4, [240, 255, 150]);
        }
        _ => {}
    }
}

/// The 24×24 picture of `p` (rows top to bottom), opaque RGB.
fn render_grid(p: &Picks) -> [[Rgb; GRID]; GRID] {
    let look = kind_look(p[KIND]);
    let mut cv = Canvas::new();
    draw_background(&mut cv, p[BACKGROUND]);
    draw_body(
        &mut cv,
        p[KIND],
        &look,
        CLOTHES[p[BACKGROUND] % CLOTHES.len()],
    );
    draw_head(&mut cv, p[KIND], &look);
    draw_headwear(&mut cv, p[HEADWEAR], hair_colour(p), &look);
    draw_extra_shape(&mut cv, p[ACCESSORY]);
    cv.outline();
    draw_eyes(&mut cv, p[EYES], &look);
    draw_mouth(&mut cv, p[MOUTH], &look);
    draw_extra_detail(&mut cv, p[ACCESSORY], &look);
    cv.px
}

/// The 24×24 picture as RGBA8 (2,304 bytes, every pixel opaque).
pub fn render_rgba(p: &Picks) -> Vec<u8> {
    let grid = render_grid(p);
    let mut out = Vec::with_capacity(GRID * GRID * 4);
    for row in grid.iter() {
        for c in row.iter() {
            out.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    out
}

/// The picture as a 240×240 indexed PNG: each grid pixel a 10×10 block, palette in order of
/// first use, no filter, deflate at its highest level. Same picks, same bytes.
pub fn render_png(p: &Picks) -> Result<Vec<u8>, String> {
    let grid = render_grid(p);
    let mut palette: Vec<Rgb> = Vec::new();
    let mut idx = [[0u8; GRID]; GRID];
    for (y, row) in grid.iter().enumerate() {
        for (x, c) in row.iter().enumerate() {
            let i = match palette.iter().position(|q| q == c) {
                Some(i) => i,
                None => {
                    palette.push(*c);
                    palette.len() - 1
                }
            };
            idx[y][x] = u8::try_from(i).map_err(|_| "Too many colours.".to_owned())?;
        }
    }
    let side = PNG_SIDE as usize;
    let scale = SCALE as usize;
    let mut data = Vec::with_capacity(side * side);
    for y in 0..side {
        let row = &idx[y / scale];
        for x in 0..side {
            data.push(row[x / scale]);
        }
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, PNG_SIDE, PNG_SIDE);
        enc.set_color(png::ColorType::Indexed);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_palette(palette.concat());
        enc.set_compression(png::Compression::High);
        enc.set_filter(png::Filter::NoFilter);
        let mut w = enc
            .write_header()
            .map_err(|e| format!("Could not write the picture: {e}"))?;
        w.write_image_data(&data)
            .map_err(|e| format!("Could not write the picture: {e}"))?;
        w.finish()
            .map_err(|e| format!("Could not write the picture: {e}"))?;
    }
    Ok(out)
}

// ── Batches ──────────────────────────────────────────────────────────────────

/// One portrait of a batch.
#[derive(Debug, Clone)]
pub struct Portrait {
    pub draw: u64,
    pub picks: Picks,
    /// 24×24 RGBA8.
    pub rgba: Vec<u8>,
    /// The 240×240 PNG.
    pub png: Vec<u8>,
}

impl Portrait {
    pub fn make(seed: &str, draw: u64) -> Result<Self, String> {
        let picks = picks_for(seed, draw);
        Ok(Self {
            draw,
            picks,
            rgba: render_rgba(&picks),
            png: render_png(&picks)?,
        })
    }

    /// What the app shows: draw, key, traits with rarity, the 24×24 pixels, the PNG's size.
    pub fn to_json(&self) -> Value {
        let traits: Vec<Value> = self
            .picks
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let t = &TRAITS[i];
                json!({
                    "trait": t.name,
                    "value": t.values[v].name,
                    "weight": t.values[v].weight,
                    "percent": percent_text(t.values[v].weight)
                })
            })
            .collect();
        json!({
            "draw": self.draw,
            "key": picks_key(&self.picks),
            "traits": traits,
            "one_in": one_in(&self.picks).to_string(),
            "side": GRID,
            "rgba_b64": base64::engine::general_purpose::STANDARD.encode(&self.rgba),
            "png_bytes": self.png.len()
        })
    }
}

/// The first `count` draws of `seed` whose trait mixes all differ, and the last draw looked at.
pub fn generate(seed: &str, count: u32) -> Result<(Vec<Portrait>, u64), String> {
    let seed = validate_seed(seed)?;
    if count == 0 || count > MAX_COUNT {
        return Err(format!("Portraits: a whole number from 1 to {MAX_COUNT}."));
    }
    let mut out: Vec<Portrait> = Vec::with_capacity(count as usize);
    let mut seen: Vec<Picks> = Vec::with_capacity(count as usize);
    let mut draw: u64 = 0;
    loop {
        if draw >= MAX_SCAN {
            return Err("Could not find enough different portraits for this seed.".to_owned());
        }
        let picks = picks_for(&seed, draw);
        if !seen.contains(&picks) {
            seen.push(picks);
            out.push(Portrait::make(&seed, draw)?);
            if out.len() as u32 == count {
                return Ok((out, draw));
            }
        }
        draw += 1;
    }
}

/// The next draw after `after` whose mix matches none of the `keep` draws (the batch shown,
/// including the portrait being replaced).
pub fn replacement(seed: &str, after: u64, keep: &[u64]) -> Result<Portrait, String> {
    let seed = validate_seed(seed)?;
    if after > MAX_DRAW {
        return Err("That draw number is out of range.".to_owned());
    }
    if keep.len() > MAX_COUNT as usize {
        return Err(format!("A batch has at most {MAX_COUNT} portraits."));
    }
    if keep.iter().any(|&d| d > MAX_DRAW + MAX_SCAN) {
        return Err("That draw number is out of range.".to_owned());
    }
    let taken: Vec<Picks> = keep.iter().map(|&d| picks_for(&seed, d)).collect();
    for draw in after + 1..=after + MAX_SCAN {
        let picks = picks_for(&seed, draw);
        if !taken.contains(&picks) {
            return Portrait::make(&seed, draw);
        }
    }
    Err("Could not find a different portrait for this seed.".to_owned())
}

/// How many of the portraits have each value of each trait: for every trait (in order), the
/// values that occur, most common first (ties in table order).
pub fn trait_counts(picks: &[Picks]) -> Vec<(&'static str, Vec<(&'static str, usize)>)> {
    let mut out = Vec::new();
    for (i, t) in TRAITS.iter().enumerate() {
        let mut counts: Vec<(usize, usize)> = (0..t.values.len())
            .map(|v| (v, picks.iter().filter(|p| p[i] == v).count()))
            .filter(|&(_, n)| n > 0)
            .collect();
        // Stable: equal counts keep table order.
        counts.sort_by(|a, b| b.1.cmp(&a.1));
        out.push((
            t.name,
            counts
                .into_iter()
                .map(|(v, n)| (t.values[v].name, n))
                .collect(),
        ));
    }
    out
}

/// "Portraits K7QH-2MXA": a name for the collection (at most 64 bytes: the seed is at most 32).
pub fn suggested_name(seed: &str) -> String {
    format!("Portraits {}", seed.trim())
}

/// The trait counts in words, for the collection form.
pub fn description(seed: &str, picks: &[Picks]) -> String {
    let mut parts = vec![format!(
        "{} portrait{} from seed {}, drawn by Logos Pioneers.",
        picks.len(),
        if picks.len() == 1 { "" } else { "s" },
        seed.trim()
    )];
    for (name, values) in trait_counts(picks) {
        let list: Vec<String> = values.iter().map(|(v, n)| format!("{v} {n}")).collect();
        parts.push(format!("{name}: {}.", list.join(", ")));
    }
    parts.join(" ")
}

/// The rarity table: every trait, every value, its weight and percent.
pub fn rarity_table() -> Value {
    let traits: Vec<Value> = TRAITS
        .iter()
        .map(|t| {
            json!({
                "trait": t.name,
                "values": t.values.iter().map(|v| json!({
                    "value": v.name,
                    "weight": v.weight,
                    "percent": percent_text(v.weight)
                })).collect::<Vec<_>>()
            })
        })
        .collect();
    json!({ "weight_total": WEIGHT_TOTAL, "traits": traits })
}

/// Parses a JSON list of draw numbers (as numbers or digit strings).
pub fn parse_draws(v: &Value) -> Result<Vec<u64>, String> {
    let arr = v
        .as_array()
        .ok_or_else(|| "Give the portraits as a list of draw numbers.".to_owned())?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let d = item
            .as_u64()
            .or_else(|| item.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
            .ok_or_else(|| "Each portrait is a draw number.".to_owned())?;
        if d > MAX_DRAW + MAX_SCAN {
            return Err("That draw number is out of range.".to_owned());
        }
        out.push(d);
    }
    Ok(out)
}

/// Writes the portraits `draws` of `seed` (copy order) as PNG files for a collection, in a
/// folder of their own under `<data_dir>/portraits/`, and returns their paths with the name,
/// description and trait counts to offer. Other saved folders are removed unless the
/// unfinished collection (`keep_paths`) still reads from them.
pub fn save(
    data_dir: &Path,
    seed: &str,
    draws: &[u64],
    keep_paths: &[String],
) -> Result<Value, String> {
    let seed = validate_seed(seed)?;
    if draws.is_empty() || draws.len() > MAX_COUNT as usize {
        return Err(format!(
            "A collection from Portraits has 1 to {MAX_COUNT} pictures."
        ));
    }
    let mut picks: Vec<Picks> = Vec::with_capacity(draws.len());
    for (i, &d) in draws.iter().enumerate() {
        if d > MAX_DRAW + MAX_SCAN {
            return Err("That draw number is out of range.".to_owned());
        }
        if draws[..i].contains(&d) {
            return Err(format!("Portrait {} is listed twice.", i + 1));
        }
        let p = picks_for(&seed, d);
        if picks.contains(&p) {
            return Err(format!(
                "Portrait {} looks the same as another one. Replace it first.",
                i + 1
            ));
        }
        picks.push(p);
    }
    let mut h = Sha256::new();
    h.update(SAVE_DOMAIN);
    h.update((seed.len() as u64).to_le_bytes());
    h.update(seed.as_bytes());
    for d in draws {
        h.update(d.to_le_bytes());
    }
    let id = hex::encode(&h.finalize()[..8]);
    let root = data_dir.join(SAVE_DIR);
    crate::config::ensure_private_dir(&root)
        .map_err(|e| format!("Could not make the portraits folder: {e}"))?;
    let folder = root.join(&id);
    crate::config::ensure_private_dir(&folder)
        .map_err(|e| format!("Could not make the portraits folder: {e}"))?;
    let mut paths = Vec::with_capacity(draws.len());
    let mut sizes = Vec::with_capacity(draws.len());
    let mut total: u64 = 0;
    for (i, &d) in draws.iter().enumerate() {
        let p = Portrait::make(&seed, d)?;
        let path = folder.join(format!("portrait-{:03}.png", i + 1));
        let same = std::fs::read(&path).map(|b| b == p.png).unwrap_or(false);
        if !same {
            crate::config::write_private_atomic(&path, &p.png)?;
        }
        total += p.png.len() as u64;
        sizes.push(p.png.len());
        paths.push(path.display().to_string());
    }
    clean_saved(&root, &folder, keep_paths);
    let mut out = summary(&seed, &picks);
    out["ok"] = json!(true);
    out["folder"] = json!(folder.display().to_string());
    out["paths"] = json!(paths);
    out["sizes"] = json!(sizes);
    out["total_bytes"] = json!(total);
    Ok(out)
}

/// What a saved set offers the collection form: the seed, a name, the description and the
/// trait counts.
pub fn summary(seed: &str, picks: &[Picks]) -> Value {
    let counts: Vec<Value> = trait_counts(picks)
        .into_iter()
        .map(|(name, values)| {
            json!({
                "trait": name,
                "values": values.into_iter().map(|(v, n)| json!({ "value": v, "count": n })).collect::<Vec<_>>()
            })
        })
        .collect();
    json!({
        "seed": seed,
        "name": suggested_name(seed),
        "description": description(seed, picks),
        "counts": counts
    })
}

/// Removes saved folders other than `current`, except any an unfinished collection reads from.
fn clean_saved(root: &Path, current: &Path, keep_paths: &[String]) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path: PathBuf = entry.path();
        if path == current || !path.is_dir() {
            continue;
        }
        let in_use = keep_paths.iter().any(|k| Path::new(k).starts_with(&path));
        if !in_use {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

/// Seed of the stub fixture (`qml/stub_portraits.mjs`).
pub const STUB_SEED: &str = "LANTERN-24";
/// Portraits in the stub fixture: 12 for the grid and one more for Replace.
pub const STUB_COUNT: u32 = 13;

/// The stub fixture file: the first [`STUB_COUNT`] portraits of [`STUB_SEED`], exactly as
/// `portraits_generate` returns them, and the rarity table.
pub fn stub_fixture_mjs() -> String {
    let (batch, _) = generate(STUB_SEED, STUB_COUNT).expect("stub batch");
    let mut s = String::new();
    s.push_str("// SPDX-License-Identifier: MIT OR Apache-2.0\n");
    s.push_str("// Generated by `cargo run --example portraits_dump -- fixture <this file>` from the core's\n");
    s.push_str("// portraits.rs (do not edit by hand): the first 13 portraits of seed LANTERN-24 exactly as\n");
    s.push_str("// portraits_generate returns them (12 for the grid, one more for Replace), what portraits_save\n");
    s.push_str(
        "// says of the first 12 (name, description, trait counts, sizes) and the rarity table.\n",
    );
    s.push_str("// StubModule.mjs answers the Portraits calls from it; a core unit test checks it still matches.\n\n");
    s.push_str(&format!(
        "export var STUB_PORTRAITS_SEED = {}\n",
        json!(STUB_SEED)
    ));
    s.push_str("export var STUB_PORTRAITS = [\n");
    for (i, p) in batch.iter().enumerate() {
        s.push_str("    ");
        s.push_str(&p.to_json().to_string());
        s.push_str(if i + 1 < batch.len() { ",\n" } else { "\n" });
    }
    s.push_str("]\n");
    let first: Vec<Picks> = batch.iter().take(12).map(|p| p.picks).collect();
    let mut saved = summary(STUB_SEED, &first);
    saved["sizes"] = json!(batch
        .iter()
        .take(12)
        .map(|p| p.png.len())
        .collect::<Vec<_>>());
    s.push_str(&format!("export var STUB_SAVE_12 = {saved}\n"));
    s.push_str(&format!("export var STUB_RARITY = {}\n", rarity_table()));
    s
}

/// The rarity table as Markdown (docs/PORTRAITS.md carries this exact block).
pub fn rarity_markdown() -> String {
    let mut s = String::from("| Trait | Value | Weight | Chance |\n|---|---|---:|---:|\n");
    for t in TRAITS.iter() {
        for v in t.values.iter() {
            s.push_str(&format!(
                "| {} | {} | {} | {} |\n",
                t.name,
                v.name,
                v.weight,
                percent_text(v.weight)
            ));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha_hex(b: &[u8]) -> String {
        hex::encode(Sha256::digest(b))
    }

    #[test]
    fn every_trait_table_adds_up_to_1000_and_names_are_unique() {
        for t in TRAITS.iter() {
            let sum: u32 = t.values.iter().map(|v| v.weight).sum();
            assert_eq!(sum, WEIGHT_TOTAL, "{}", t.name);
            for (i, v) in t.values.iter().enumerate() {
                assert!(v.weight > 0, "{} {}", t.name, v.name);
                assert!(
                    !t.values[..i].iter().any(|w| w.name == v.name),
                    "{} {}",
                    t.name,
                    v.name
                );
            }
        }
        let mixes: u64 = TRAITS.iter().map(|t| t.values.len() as u64).product();
        assert_eq!(mixes, 604_800);
    }

    #[test]
    fn our_own_names_only() {
        // The trait set is ours: none of these words, in any trait or value.
        let banned = ["ape", "zombie", "alien", "cigarette", "vape", "pipe"];
        for t in TRAITS.iter() {
            for v in t.values.iter() {
                let low = format!("{} {}", t.name, v.name).to_lowercase();
                for b in banned {
                    assert!(!low.contains(b), "{low} contains {b}");
                }
            }
        }
    }

    #[test]
    fn same_seed_same_bytes() {
        let (a, last_a) = generate("LANTERN-24", 12).unwrap();
        let (b, last_b) = generate("LANTERN-24", 12).unwrap();
        assert_eq!(last_a, last_b);
        assert_eq!(a.len(), 12);
        for (x, y) in a.iter().zip(b.iter()) {
            assert_eq!(x.draw, y.draw);
            assert_eq!(x.picks, y.picks);
            assert_eq!(x.png, y.png);
            assert_eq!(x.rgba, y.rgba);
        }
        // Another seed gives other portraits.
        let (c, _) = generate("LANTERN-25", 12).unwrap();
        assert!(a.iter().zip(c.iter()).any(|(x, y)| x.png != y.png));
        // A seed is trimmed first.
        let (d, _) = generate("  LANTERN-24 ", 12).unwrap();
        assert_eq!(a[0].png, d[0].png);
    }

    #[test]
    fn golden_bytes_do_not_move() {
        // Pinned: a dependency or drawing change that alters a published portrait shows here.
        let p = Portrait::make("LANTERN-24", 0).unwrap();
        assert_eq!(picks_key(&p.picks), GOLDEN_KEY);
        assert_eq!(sha_hex(&p.rgba), GOLDEN_RGBA_SHA256);
        assert_eq!(sha_hex(&p.png), GOLDEN_PNG_SHA256);
    }

    const GOLDEN_KEY: &str = "4-8-2-4-1-7";
    const GOLDEN_RGBA_SHA256: &str =
        "93897041355c8add20e3216a4e761da22ae1bf076d3d27364086451ef85c45e8";
    const GOLDEN_PNG_SHA256: &str =
        "d1f6c60f155f60fc98d6acbfb216ec4177c10e1f1e7f4b906b669823aa3d1e99";

    #[test]
    fn a_batch_never_repeats_a_mix() {
        for seed in ["a", "LANTERN-24", "pioneer 0001", "x.y_z-9"] {
            let (batch, last) = generate(seed, MAX_COUNT).unwrap();
            assert_eq!(batch.len(), MAX_COUNT as usize);
            for (i, p) in batch.iter().enumerate() {
                assert!(
                    !batch[..i].iter().any(|q| q.picks == p.picks),
                    "{seed}: draw {} repeats",
                    p.draw
                );
                assert!(!batch[..i].iter().any(|q| q.png == p.png));
            }
            assert!(batch.windows(2).all(|w| w[0].draw < w[1].draw));
            assert_eq!(batch.last().unwrap().draw, last);
        }
    }

    #[test]
    fn a_batch_skips_a_repeated_mix() {
        // Find a seed whose early draws repeat a mix, then check the batch skipped it.
        let mut found = false;
        'seeds: for s in 0..4000u32 {
            let seed = format!("dup{s}");
            let mut seen: Vec<Picks> = Vec::new();
            for d in 0..100u64 {
                let p = picks_for(&seed, d);
                if seen.contains(&p) {
                    let (batch, _) = generate(&seed, 100).unwrap();
                    assert!(!batch.iter().any(|x| x.draw == d), "{seed} kept draw {d}");
                    found = true;
                    break 'seeds;
                }
                seen.push(p);
            }
        }
        assert!(found, "no seed with a repeat in its first 100 draws");
    }

    #[test]
    fn pngs_are_valid_small_and_read_by_the_app_decoder() {
        let (batch, _) = generate("LANTERN-24", MAX_COUNT).unwrap();
        let mut max = 0;
        let mut total = 0;
        for p in &batch {
            assert!(p
                .png
                .starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]));
            assert_eq!(crate::art::image_kind(&p.png), Some("image/png"));
            let (mime, w, h, rgba) = crate::art::decode_image_rgba(&p.png).unwrap();
            assert_eq!(mime, "image/png");
            assert_eq!((w, h), (PNG_SIDE, PNG_SIDE));
            // Each 10×10 block is the grid pixel: no smoothing.
            for y in 0..PNG_SIDE as usize {
                for x in 0..PNG_SIDE as usize {
                    let g = ((y / 10) * GRID + x / 10) * 4;
                    let o = (y * PNG_SIDE as usize + x) * 4;
                    assert_eq!(&rgba[o..o + 4], &p.rgba[g..g + 4]);
                }
            }
            max = max.max(p.png.len());
            total += p.png.len();
            // Far under the 256 KiB a per-copy picture may store.
            assert!(
                p.png.len() < 4096,
                "draw {} is {} bytes",
                p.draw,
                p.png.len()
            );
            assert_eq!(p.rgba.len(), GRID * GRID * 4);
            assert!(p.rgba.chunks_exact(4).all(|c| c[3] == 255));
        }
        eprintln!(
            "portraits: {} pictures, typical {} bytes, largest {max}",
            batch.len(),
            total / batch.len()
        );
    }

    #[test]
    fn the_app_preview_reads_a_saved_portrait() {
        let dir = std::env::temp_dir().join(format!("pio-portraits-prev-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let v = save(&dir, "LANTERN-24", &[0, 1, 2], &[]).unwrap();
        let first = v["paths"][0].as_str().unwrap();
        let prev = crate::art::preview_local_picture(first, 160).unwrap();
        assert_eq!(prev["mime"], "image/png");
        assert_eq!(prev["source_width"], PNG_SIDE);
        assert_eq!(prev["width"], 160);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn count_limits() {
        assert!(generate("s", 0).is_err());
        assert!(generate("s", MAX_COUNT + 1).is_err());
        assert_eq!(generate("s", 1).unwrap().0.len(), 1);
        assert_eq!(validate_count("12"), Ok(12));
        assert_eq!(validate_count(" 100 "), Ok(100));
        for bad in [
            "",
            "0",
            "101",
            "-1",
            "1.5",
            "12a",
            "1e2",
            "99999999999",
            "٣",
        ] {
            assert!(validate_count(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn bad_seeds_are_refused() {
        assert!(validate_seed("").is_err());
        assert!(validate_seed("   ").is_err());
        assert!(validate_seed(&"a".repeat(MAX_SEED_CHARS + 1)).is_err());
        assert!(validate_seed(&"a".repeat(MAX_SEED_CHARS)).is_ok());
        for bad in [
            "a\nb",
            "tab\there",
            "café",
            "a/b",
            "a\"b",
            "<b>",
            "a\u{202e}b",
            "x\0",
        ] {
            assert!(validate_seed(bad).is_err(), "{bad:?}");
            assert!(generate(bad, 3).is_err(), "{bad:?}");
        }
        assert_eq!(validate_seed("  K7QH-2MXA ").unwrap(), "K7QH-2MXA");
        // A seed fits a collection name with room to spare.
        let name = suggested_name(&"z".repeat(MAX_SEED_CHARS));
        assert!(crate::collections::validate_collection_name(&name).is_ok());
    }

    #[test]
    fn replace_finds_a_new_mix_after_the_last_draw() {
        let (batch, last) = generate("LANTERN-24", 12).unwrap();
        let keep: Vec<u64> = batch.iter().map(|p| p.draw).collect();
        let r = replacement("LANTERN-24", last, &keep).unwrap();
        assert!(r.draw > last);
        assert!(!batch.iter().any(|p| p.picks == r.picks));
        // Deterministic too.
        let r2 = replacement("LANTERN-24", last, &keep).unwrap();
        assert_eq!(r.png, r2.png);
        // Out of range and oversized arguments are refused.
        assert!(replacement("LANTERN-24", MAX_DRAW + 1, &keep).is_err());
        assert!(replacement("LANTERN-24", last, &vec![0; 101]).is_err());
        assert!(replacement("", last, &keep).is_err());
    }

    #[test]
    fn save_writes_numbered_files_and_keeps_an_unfinished_collections_folder() {
        let dir = std::env::temp_dir().join(format!("pio-portraits-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (batch, _) = generate("LANTERN-24", 12).unwrap();
        let draws: Vec<u64> = batch.iter().map(|p| p.draw).collect();
        let a = save(&dir, "LANTERN-24", &draws, &[]).unwrap();
        let paths: Vec<String> = a["paths"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_str().unwrap().to_owned())
            .collect();
        assert_eq!(paths.len(), 12);
        assert!(paths[0].ends_with("/portrait-001.png"));
        assert!(paths[11].ends_with("/portrait-012.png"));
        for (p, b) in paths.iter().zip(batch.iter()) {
            assert_eq!(std::fs::read(p).unwrap(), b.png);
            assert!(crate::art::decode_local_path(p).is_ok());
        }
        assert_eq!(a["name"], "Portraits LANTERN-24");
        let desc = a["description"].as_str().unwrap();
        assert!(
            desc.starts_with("12 portraits from seed LANTERN-24"),
            "{desc}"
        );
        assert!(desc.contains("Kind: "), "{desc}");
        let counted: u64 = a["counts"][0]["values"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["count"].as_u64().unwrap())
            .sum();
        assert_eq!(counted, 12);
        // Saving the same set again writes the same files.
        let again = save(&dir, "LANTERN-24", &draws, &[]).unwrap();
        assert_eq!(again["paths"], a["paths"]);
        // A new set removes the old folder, unless an unfinished collection reads from it.
        let b = save(&dir, "LANTERN-24", &draws[..5], &[paths[0].clone()]).unwrap();
        assert!(std::path::Path::new(&paths[0]).exists());
        let c = save(&dir, "LANTERN-24", &draws[..4], &[]).unwrap();
        assert!(!std::path::Path::new(&paths[0]).exists());
        assert!(!std::path::Path::new(b["paths"][0].as_str().unwrap()).exists());
        assert!(std::path::Path::new(c["paths"][0].as_str().unwrap()).exists());
        // Refusals: nothing, too many, a draw twice, a repeated mix, a bad seed.
        assert!(save(&dir, "LANTERN-24", &[], &[]).is_err());
        assert!(save(&dir, "LANTERN-24", &vec![0; 101], &[]).is_err());
        assert!(save(&dir, "LANTERN-24", &[3, 3], &[]).is_err());
        assert!(save(&dir, "bad\nseed", &[0], &[]).is_err());
        assert!(save(&dir, "LANTERN-24", &[MAX_DRAW + MAX_SCAN + 1], &[]).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rarity_table_lists_every_value() {
        let t = rarity_table();
        assert_eq!(t["traits"].as_array().unwrap().len(), 6);
        assert_eq!(t["traits"][0]["values"][9]["value"], "Lantern spirit");
        assert_eq!(t["traits"][0]["values"][9]["percent"], "2.0%");
        assert_eq!(percent_text(15), "1.5%");
        assert_eq!(percent_text(300), "30.0%");
    }

    /// The committed stub fixture (when the qml folder is beside the core, as in the repo).
    #[test]
    fn stub_fixture_matches_the_generator() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../qml/stub_portraits.mjs");
        match std::fs::read_to_string(&path) {
            Ok(text) => assert!(
                text == stub_fixture_mjs(),
                "qml/stub_portraits.mjs is out of date: run cargo run --example portraits_dump -- fixture <it>"
            ),
            Err(_) => eprintln!("no {} here; skipped", path.display()),
        }
    }

    /// docs/PORTRAITS.md publishes the rarity table: it must be this one.
    #[test]
    fn published_rarity_table_matches() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../../docs/PORTRAITS.md");
        match std::fs::read_to_string(&path) {
            Ok(text) => assert!(
                text.contains(&rarity_markdown()),
                "docs/PORTRAITS.md has another rarity table:\n{}",
                rarity_markdown()
            ),
            Err(_) => eprintln!("no {} here; skipped", path.display()),
        }
    }

    #[test]
    fn one_in_is_the_product_of_the_weights() {
        let p: Picks = [9, 9, 11, 7, 6, 8];
        // 1000^6 / (20 * 30 * 15 * 40 * 70 * 40)
        assert_eq!(
            one_in(&p),
            1_000_000_000_000_000_000 / (20 * 30 * 15 * 40 * 70 * 40)
        );
    }

    #[test]
    fn every_mix_draws_a_different_picture() {
        // "No two in a set look the same" rests on this: two different mixes never give the
        // same pixels (no trait hides another completely). All 604,800 mixes are drawn.
        use std::collections::hash_map::DefaultHasher;
        use std::collections::HashMap;
        use std::hash::{Hash, Hasher};
        let sizes: Vec<usize> = TRAITS.iter().map(|t| t.values.len()).collect();
        let total: usize = sizes.iter().product();
        let mut by_hash: HashMap<u64, Picks> = HashMap::with_capacity(total);
        for n in 0..total {
            let mut p = [0usize; 6];
            let mut rest = n;
            for (i, size) in sizes.iter().enumerate() {
                p[i] = rest % size;
                rest /= size;
            }
            let grid = render_grid(&p);
            let mut h = DefaultHasher::new();
            grid.hash(&mut h);
            if let Some(other) = by_hash.insert(h.finish(), p) {
                assert_ne!(
                    render_grid(&other),
                    grid,
                    "{} and {} draw the same picture",
                    picks_key(&other),
                    picks_key(&p)
                );
            }
        }
        assert_eq!(by_hash.len(), total);
    }

    #[test]
    fn sets_of_100_have_100_different_files() {
        for s in 0..40u32 {
            let seed = format!("set{s}");
            let (batch, _) = generate(&seed, 100).unwrap();
            let mut files: Vec<&Vec<u8>> = batch.iter().map(|x| &x.png).collect();
            files.sort();
            files.dedup();
            assert_eq!(files.len(), 100, "{seed}");
        }
    }
}
