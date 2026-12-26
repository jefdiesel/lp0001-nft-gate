// SPDX-License-Identifier: MIT OR Apache-2.0
//! Animated GIF decoding and atlas tests (0.8.2). The test GIFs are made here with the `gif`
//! encoder, plus two small real pictures in `testdata/`: a 400 × 400 picture drawn 10 times
//! larger with uneven delays, and a 40 × 40 one at its true size. Both store only what changed
//! between frames (sub-rectangles with transparency).

use super::*;
use std::borrow::Cow;

const ICE_CAVE_400: &[u8] = include_bytes!("../testdata/anim-ice-cave-400.gif");
const TRUE_SIZE_40: &[u8] = include_bytes!("../testdata/anim-0001-40.gif");

/// Black, red, green, blue, white.
const PALETTE: [u8; 15] = [0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const CLEAR: [u8; 4] = [0, 0, 0, 0];

#[derive(Clone)]
struct F {
    rect: (u16, u16, u16, u16),
    px: Vec<u8>,
    delay: u16,
    dispose: gif::DisposalMethod,
    transparent: Option<u8>,
}

fn full(w: u16, h: u16, index: u8, delay: u16) -> F {
    F {
        rect: (0, 0, w, h),
        px: vec![index; usize::from(w) * usize::from(h)],
        delay,
        dispose: gif::DisposalMethod::Keep,
        transparent: None,
    }
}

fn gif_bytes(sw: u16, sh: u16, frames: &[F]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = gif::Encoder::new(&mut out, sw, sh, &PALETTE).unwrap();
        enc.set_repeat(gif::Repeat::Infinite).unwrap();
        for f in frames {
            let mut fr = gif::Frame::default();
            (fr.left, fr.top, fr.width, fr.height) = f.rect;
            fr.buffer = Cow::Owned(f.px.clone());
            fr.delay = f.delay;
            fr.dispose = f.dispose;
            fr.transparent = f.transparent;
            enc.write_frame(&fr).unwrap();
        }
    }
    out
}

fn px(anim: &GifAnimation, frame: usize, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * anim.width + x) * 4) as usize;
    anim.frames[frame][at..at + 4].try_into().unwrap()
}

/// Offsets of each image descriptor (0x2C) in a GIF made by `gif_bytes` (no local palettes).
fn descriptors(bytes: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut i = 13
        + if bytes[10] & 0x80 != 0 {
            3 << ((bytes[10] & 7) + 1)
        } else {
            0
        };
    while i < bytes.len() {
        match bytes[i] {
            0x21 => {
                i += 2;
                while bytes[i] != 0 {
                    i += usize::from(bytes[i]) + 1;
                }
                i += 1;
            }
            0x2C => {
                out.push(i);
                i += 10 + 1;
                while bytes[i] != 0 {
                    i += usize::from(bytes[i]) + 1;
                }
                i += 1;
            }
            _ => break,
        }
    }
    out
}

fn put_u16(bytes: &mut [u8], at: usize, v: u16) {
    bytes[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

#[test]
fn an_animated_gif_gives_its_frames_and_delays() {
    let bytes = gif_bytes(
        4,
        2,
        &[full(4, 2, 1, 0), full(4, 2, 2, 25), full(4, 2, 3, 1)],
    );
    let anim = decode_gif_animation(&bytes).expect("animated");
    assert_eq!((anim.width, anim.height), (4, 2));
    assert_eq!(anim.frames.len(), 3);
    assert_eq!(anim.source_frames, 3);
    // 0 and 10 ms mean "fast": 40 ms. 250 ms stays.
    assert_eq!(anim.delays_ms, vec![40, 250, 40]);
    assert_eq!(px(&anim, 0, 3, 1), RED);
    assert_eq!(px(&anim, 1, 0, 0), GREEN);
    assert_eq!(px(&anim, 2, 2, 1), BLUE);
    assert!(anim.frames.iter().all(|f| f.len() == 4 * 2 * 4));
}

#[test]
fn delta_frames_are_drawn_onto_the_previous_canvas() {
    // Frame 2 changes a 2 × 2 square at (1, 1); index 4 there is transparent: red shows through.
    let delta = F {
        rect: (1, 1, 2, 2),
        px: vec![2, 4, 4, 3],
        delay: 10,
        dispose: gif::DisposalMethod::Keep,
        transparent: Some(4),
    };
    let anim = decode_gif_animation(&gif_bytes(4, 4, &[full(4, 4, 1, 10), delta])).unwrap();
    assert_eq!(px(&anim, 1, 1, 1), GREEN);
    assert_eq!(px(&anim, 1, 2, 1), RED);
    assert_eq!(px(&anim, 1, 1, 2), RED);
    assert_eq!(px(&anim, 1, 2, 2), BLUE);
    for (x, y) in [(0, 0), (3, 0), (0, 3), (3, 3), (0, 1), (3, 2)] {
        assert_eq!(
            px(&anim, 1, x, y),
            RED,
            "outside the sub-rectangle at {x},{y}"
        );
    }
    assert!(
        anim.frames[1].chunks_exact(4).all(|p| p[3] == 255),
        "no holes"
    );
}

#[test]
fn disposal_methods_clear_and_restore() {
    let frame = |rect: (u16, u16, u16, u16), index: u8, dispose| F {
        px: vec![index; usize::from(rect.2) * usize::from(rect.3)],
        rect,
        delay: 10,
        dispose,
        transparent: None,
    };
    let frames = [
        frame((0, 0, 4, 4), 1, gif::DisposalMethod::Any),
        frame((0, 0, 2, 2), 2, gif::DisposalMethod::Background),
        frame((3, 3, 1, 1), 3, gif::DisposalMethod::Previous),
        frame((3, 0, 1, 1), 2, gif::DisposalMethod::Keep),
    ];
    let anim = decode_gif_animation(&gif_bytes(4, 4, &frames)).unwrap();
    assert_eq!(anim.frames.len(), 4);
    assert_eq!(px(&anim, 0, 0, 0), RED);
    assert_eq!(px(&anim, 1, 1, 1), GREEN);
    assert_eq!(px(&anim, 1, 2, 2), RED);
    // "Background" cleared frame 2's square to transparent before frame 3.
    assert_eq!(px(&anim, 2, 0, 0), CLEAR);
    assert_eq!(px(&anim, 2, 3, 3), BLUE);
    // "Previous" put back the canvas from before frame 3: no blue, the square still clear.
    assert_eq!(px(&anim, 3, 3, 3), RED);
    assert_eq!(px(&anim, 3, 1, 1), CLEAR);
    assert_eq!(px(&anim, 3, 3, 0), GREEN);
}

#[test]
fn identical_neighbouring_frames_join_and_keep_their_time() {
    let frames = [
        full(2, 2, 1, 10),
        full(2, 2, 1, 20),
        full(2, 2, 2, 5),
        full(2, 2, 1, 10),
    ];
    let anim = decode_gif_animation(&gif_bytes(2, 2, &frames)).unwrap();
    assert_eq!(anim.frames.len(), 3);
    assert_eq!(anim.source_frames, 4);
    assert_eq!(anim.delays_ms, vec![300, 50, 100]);
}

#[test]
fn stills_and_other_formats_are_not_animated() {
    assert!(decode_gif_animation(&gif_bytes(2, 2, &[full(2, 2, 1, 10)])).is_none());
    assert!(
        decode_gif_animation(&gif_bytes(2, 2, &[full(2, 2, 1, 10), full(2, 2, 1, 10)])).is_none()
    );
    let png = encode_png(2, 2, &RED.repeat(4)).unwrap();
    assert!(decode_gif_animation(&png).is_none());
    assert!(decode_gif_animation(&[0xff, 0xd8, 0xff, 0xe0, 0, 0]).is_none());
    assert!(decode_gif_animation(b"RIFF\0\0\0\0WEBPVP8L").is_none());
    assert!(decode_gif_animation(b"").is_none());
    assert!(decode_gif_animation(b"GIF89a").is_none());
}

#[test]
fn the_file_size_cap_is_enforced() {
    let mut bytes = gif_bytes(2, 2, &[full(2, 2, 1, 10), full(2, 2, 2, 10)]);
    // Bytes after the trailer are never read; only the size counts.
    bytes.resize(ANIM_MAX_FILE_BYTES, 0);
    assert!(decode_gif_animation(&bytes).is_some());
    bytes.push(0);
    assert!(decode_gif_animation(&bytes).is_none());
}

#[test]
fn the_screen_and_frame_side_caps_are_enforced() {
    let dot = |x: u16, index: u8| F {
        rect: (x, 0, 1, 1),
        px: vec![index],
        delay: 10,
        dispose: gif::DisposalMethod::Keep,
        transparent: None,
    };
    let two = [dot(0, 1), dot(0, 2)];
    assert!(decode_gif_animation(&gif_bytes(512, 512, &two)).is_some());
    assert!(decode_gif_animation(&gif_bytes(513, 1, &two)).is_none());
    assert!(decode_gif_animation(&gif_bytes(1, 513, &two)).is_none());
    // A huge logical screen is refused before any canvas is made.
    assert!(decode_gif_animation(&gif_bytes(65535, 65535, &two)).is_none());
}

#[test]
fn the_frame_count_and_total_pixel_caps_are_enforced() {
    assert_eq!(ANIM_MAX_TOTAL_PIXELS, 512 * 512 * 48);
    // 48 frames on the largest screen (each a new dot) is exactly the total-pixel cap.
    let frames: Vec<F> = (0..48u16)
        .map(|i| F {
            rect: (i, 0, 1, 1),
            px: vec![1 + (i % 3) as u8],
            delay: 4,
            dispose: gif::DisposalMethod::Keep,
            transparent: None,
        })
        .collect();
    let anim = decode_gif_animation(&gif_bytes(512, 512, &frames)).expect("48 frames");
    assert_eq!(anim.frames.len(), 48);
    let mut more = frames.clone();
    more.push(F {
        rect: (100, 0, 1, 1),
        ..frames[0].clone()
    });
    assert!(decode_gif_animation(&gif_bytes(512, 512, &more)).is_none());
}

#[test]
fn delays_are_clamped_to_at_least_40_ms() {
    let frames: Vec<F> = [0u16, 1, 3, 4, 5, 65535]
        .iter()
        .enumerate()
        .map(|(i, d)| full(1, 1, 1 + (i % 2) as u8, *d))
        .collect();
    let anim = decode_gif_animation(&gif_bytes(1, 1, &frames)).unwrap();
    assert_eq!(anim.delays_ms, vec![40, 40, 40, 40, 50, 655_350]);
}

#[test]
fn hostile_frames_never_crash_and_fall_back_to_the_still() {
    let base = gif_bytes(4, 4, &[full(4, 4, 1, 10), full(2, 2, 2, 10)]);
    let at = descriptors(&base);
    assert_eq!(at.len(), 2);
    // A frame outside the logical screen.
    let mut outside = base.clone();
    put_u16(&mut outside, at[1] + 1, 3);
    put_u16(&mut outside, at[1] + 3, 3);
    assert!(decode_gif_animation(&outside).is_none());
    // A frame claiming 60000 × 60000 pixels (with 4 pixels of data).
    let mut huge = base.clone();
    put_u16(&mut huge, at[1] + 5, 60000);
    put_u16(&mut huge, at[1] + 7, 60000);
    assert!(decode_gif_animation(&huge).is_none());
    // No colour table at all.
    let mut no_palette = base.clone();
    no_palette[10] &= 0x7f;
    assert!(decode_gif_animation(&no_palette).is_none());
    // Thousands of frames stop at the cap (fast: frames after 48 are never decoded).
    let many: Vec<F> = (0..5000)
        .map(|i| full(1, 1, 1 + (i % 2) as u8, 0))
        .collect();
    let started = std::time::Instant::now();
    assert!(decode_gif_animation(&gif_bytes(1, 1, &many)).is_none());
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn truncated_and_damaged_gifs_never_crash() {
    let bytes = gif_bytes(
        8,
        8,
        &[full(8, 8, 1, 10), full(4, 4, 2, 10), full(8, 8, 3, 10)],
    );
    for cut in 0..bytes.len() {
        if let Some(a) = decode_gif_animation(&bytes[..cut]) {
            assert!(a.frames.len() >= 2 && a.frames.len() == a.delays_ms.len());
        }
    }
    // Every byte flipped in turn, and random damage (a fixed seed).
    for i in 0..bytes.len() {
        let mut b = bytes.clone();
        b[i] ^= 0xa5;
        let _ = decode_gif_animation(&b);
    }
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..400 {
        let mut b = TRUE_SIZE_40.to_vec();
        for _ in 0..(1 + next() % 8) {
            let i = (next() % b.len() as u64) as usize;
            b[i] = next() as u8;
        }
        if let Some(a) = decode_gif_animation(&b) {
            assert!(a
                .frames
                .iter()
                .all(|f| f.len() == (a.width * a.height * 4) as usize));
            let _ = build_atlas(&a, 160, ATLAS_MAX_PIXELS_THUMB);
        }
    }
}

/// The `image` crate's own compositing of the same file, identical neighbours joined.
fn image_crate_frames(bytes: &[u8]) -> (Vec<Vec<u8>>, Vec<u32>) {
    use image::AnimationDecoder as _;
    let dec = image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).unwrap();
    let mut frames: Vec<Vec<u8>> = Vec::new();
    let mut delays: Vec<u32> = Vec::new();
    for f in dec.into_frames() {
        let f = f.unwrap();
        let (n, d) = f.delay().numer_denom_ms();
        let ms = (n / d.max(1)).max(ANIM_MIN_DELAY_MS);
        let buf = f.into_buffer().into_raw();
        if frames.last() == Some(&buf) {
            *delays.last_mut().unwrap() += ms;
        } else {
            frames.push(buf);
            delays.push(ms);
        }
    }
    (frames, delays)
}

#[test]
fn real_delta_frame_pictures_match_the_image_crate_with_no_holes() {
    for (name, bytes) in [
        ("ice cave 400", ICE_CAVE_400),
        ("true size 40", TRUE_SIZE_40),
    ] {
        let anim = decode_gif_animation(bytes).unwrap_or_else(|| panic!("{name}"));
        let (frames, delays) = image_crate_frames(bytes);
        assert_eq!(anim.frames.len(), frames.len(), "{name}");
        assert!(
            anim.frames == frames,
            "{name}: composited frames differ from image's"
        );
        assert_eq!(anim.delays_ms, delays, "{name}");
        for (i, f) in anim.frames.iter().enumerate() {
            assert!(
                f.chunks_exact(4).all(|p| p[3] == 255),
                "{name}: a hole in frame {i}"
            );
        }
        // The first frame is the still the app has always shown.
        let (_, w, h, still) = crate::art::decode_image_rgba(bytes).unwrap();
        assert_eq!((w, h), (anim.width, anim.height), "{name}");
        assert!(
            still == anim.frames[0],
            "{name}: the first frame is the still"
        );
    }
}

#[test]
fn each_frame_keeps_its_own_uneven_delay() {
    let anim = decode_gif_animation(ICE_CAVE_400).unwrap();
    let mut distinct = anim.delays_ms.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert!(distinct.len() > 1, "uneven delays: {:?}", anim.delays_ms);
    assert!(anim
        .delays_ms
        .iter()
        .all(|d| *d >= ANIM_MIN_DELAY_MS && d % 10 == 0));
    assert!(anim.frames.len() < 24, "stored once with longer delays");
}

#[test]
fn pixel_art_drawn_larger_shrinks_to_its_true_pixels() {
    let anim = decode_gif_animation(ICE_CAVE_400).unwrap();
    assert_eq!(pixel_block(&anim), 10);
    let atlas = build_atlas(&anim, 160, ATLAS_MAX_PIXELS_THUMB).unwrap();
    assert_eq!(
        (atlas.frame_width, atlas.frame_height, atlas.pixel),
        (40, 40, 10)
    );
    // The big view gets the same 40 × 40 frames: the app scales them, nearest-neighbour.
    let big = build_atlas(&anim, 512, ATLAS_MAX_PIXELS).unwrap();
    assert_eq!(big.png, atlas.png);
    for y in 0..40u32 {
        for x in 0..40u32 {
            let at = ((y * 40 + x) * 4) as usize;
            assert_eq!(&atlas.first[at..at + 4], &px(&anim, 0, x * 10, y * 10));
        }
    }
}

/// Decodes an atlas PNG back to RGBA.
fn atlas_pixels(atlas: &Atlas) -> Vec<u8> {
    let (mime, w, h, rgba) = crate::art::decode_image_rgba(&atlas.png).unwrap();
    assert_eq!((mime, w, h), ("image/png", atlas.width, atlas.height));
    rgba
}

fn cell(atlas: &Atlas, rgba: &[u8], i: u32) -> Vec<u8> {
    let (fw, fh) = (atlas.frame_width as usize, atlas.frame_height as usize);
    let (cx, cy) = (
        (i % atlas.cols) as usize * fw,
        (i / atlas.cols) as usize * fh,
    );
    let mut out = Vec::new();
    for y in 0..fh {
        let at = ((cy + y) * atlas.width as usize + cx) * 4;
        out.extend_from_slice(&rgba[at..at + fw * 4]);
    }
    out
}

#[test]
fn a_true_size_40_picture_passes_every_step() {
    let (mime, w, h, _) = crate::art::decode_image_rgba(TRUE_SIZE_40).unwrap();
    assert_eq!((mime, w, h), ("image/gif", 40, 40));
    let anim = decode_gif_animation(TRUE_SIZE_40).unwrap();
    assert_eq!(anim.source_frames, 24);
    for (side, budget) in [
        (160, ATLAS_MAX_PIXELS_THUMB),
        (512, ATLAS_MAX_PIXELS),
        (40, ATLAS_MAX_PIXELS_THUMB),
    ] {
        let atlas = build_atlas(&anim, side, budget).unwrap();
        assert_eq!(
            (atlas.frame_width, atlas.frame_height),
            (40, 40),
            "side {side}"
        );
        let n = anim.frames.len() as u32;
        assert_eq!(atlas.cols, (f64::from(n).sqrt().ceil()) as u32);
        assert!(atlas.cols * atlas.rows >= n && atlas.cols * (atlas.rows - 1) < n);
        let rgba = atlas_pixels(&atlas);
        for i in 0..n {
            let scaled = if atlas.pixel == 1 {
                anim.frames[i as usize].clone()
            } else {
                scale_nearest_to(
                    40,
                    40,
                    &anim.frames[i as usize],
                    40 / atlas.pixel,
                    40 / atlas.pixel,
                )
            };
            assert!(cell(&atlas, &rgba, i) == scaled, "frame {i} in the atlas");
        }
        let v = anim_value(&anim, &atlas);
        assert!(v["atlas"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,"));
        assert_eq!(v["delays_ms"].as_array().unwrap().len(), n as usize);
        assert_eq!(v["loop"], "forever");
    }
    // A smaller side shrinks the frames, nearest-neighbour.
    let small = build_atlas(&anim, 20, ATLAS_MAX_PIXELS_THUMB).unwrap();
    assert_eq!((small.frame_width, small.frame_height), (20, 20));
}

/// A delta-frame GIF of `frames`: the first whole, each later one only the bounding box of what
/// changed, unchanged pixels inside it transparent (index 255), never disposed.
fn delta_gif(w: u16, h: u16, frames: &[Vec<u8>], delays_cs: &[u16]) -> Vec<u8> {
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut index = |p: &[u8]| -> u8 {
        let c = [p[0], p[1], p[2]];
        match palette.iter().position(|q| *q == c) {
            Some(i) => i as u8,
            None => {
                palette.push(c);
                assert!(palette.len() < 255);
                (palette.len() - 1) as u8
            }
        }
    };
    let (wu, hu) = (usize::from(w), usize::from(h));
    let mut parts: Vec<F> = Vec::new();
    for (i, f) in frames.iter().enumerate() {
        let (mut x0, mut y0, mut x1, mut y1) = (0, 0, wu, hu);
        if i > 0 {
            let prev = &frames[i - 1];
            let changed =
                |x: usize, y: usize| f[(y * wu + x) * 4..][..4] != prev[(y * wu + x) * 4..][..4];
            let xs: Vec<usize> = (0..wu)
                .filter(|x| (0..hu).any(|y| changed(*x, y)))
                .collect();
            let ys: Vec<usize> = (0..hu)
                .filter(|y| (0..wu).any(|x| changed(x, *y)))
                .collect();
            (x0, x1) = (xs[0], xs[xs.len() - 1] + 1);
            (y0, y1) = (ys[0], ys[ys.len() - 1] + 1);
        }
        let mut px = Vec::new();
        for y in y0..y1 {
            for x in x0..x1 {
                let p = &f[(y * wu + x) * 4..][..4];
                let same = i > 0 && frames[i - 1][(y * wu + x) * 4..][..4] == *p;
                px.push(if same { 255 } else { index(p) });
            }
        }
        parts.push(F {
            rect: (x0 as u16, y0 as u16, (x1 - x0) as u16, (y1 - y0) as u16),
            px,
            delay: delays_cs[i],
            dispose: gif::DisposalMethod::Keep,
            transparent: (i > 0).then_some(255),
        });
    }
    let mut table: Vec<u8> = palette.iter().flatten().copied().collect();
    table.resize(256 * 3, 0);
    let mut out = Vec::new();
    {
        let mut enc = gif::Encoder::new(&mut out, w, h, &table).unwrap();
        enc.set_repeat(gif::Repeat::Infinite).unwrap();
        for f in &parts {
            let mut fr = gif::Frame::default();
            (fr.left, fr.top, fr.width, fr.height) = f.rect;
            fr.buffer = Cow::Owned(f.px.clone());
            fr.delay = f.delay;
            fr.dispose = f.dispose;
            fr.transparent = f.transparent;
            enc.write_frame(&fr).unwrap();
        }
    }
    out
}

#[test]
fn a_40_by_40_delta_frame_gif_made_from_the_big_one_round_trips() {
    let big = decode_gif_animation(ICE_CAVE_400).unwrap();
    let small: Vec<Vec<u8>> = big
        .frames
        .iter()
        .map(|f| scale_nearest_to(400, 400, f, 40, 40))
        .collect();
    let cs: Vec<u16> = big.delays_ms.iter().map(|d| (*d / 10) as u16).collect();
    let bytes = delta_gif(40, 40, &small, &cs);
    assert!(bytes.len() < 20_000, "{} bytes", bytes.len());
    let anim = decode_gif_animation(&bytes).unwrap();
    assert!(anim.frames == small);
    assert_eq!(anim.delays_ms, big.delays_ms);
    assert_eq!(pixel_block(&anim), 1);
    let atlas = build_atlas(&anim, 160, ATLAS_MAX_PIXELS_THUMB).unwrap();
    let from_big = build_atlas(&big, 160, ATLAS_MAX_PIXELS_THUMB).unwrap();
    assert_eq!(
        atlas.png, from_big.png,
        "drawn 10× larger or at true size: one atlas"
    );
    // Written out for the app's stub screens and the live check when asked.
    if let Ok(dir) = std::env::var("PIONEERS_ANIM_FIXTURE_DIR") {
        std::fs::write(format!("{dir}/ice-cave-santa-40.gif"), &bytes).unwrap();
    }
}

#[test]
fn atlases_stay_within_every_limit() {
    // 48 frames of 512 × 512 with thousands of colours: shrunk to fit the side, pixel and PNG
    // limits (a pattern, so the test stays fast).
    let frames: Vec<Vec<u8>> = (0..48u32)
        .map(|f| {
            (0..512 * 512u32)
                .flat_map(|i| [(i % 512) as u8, (i / 512) as u8, (f * 5) as u8, 255])
                .collect()
        })
        .collect();
    let anim = GifAnimation {
        width: 512,
        height: 512,
        delays_ms: vec![40; 48],
        frames,
        source_frames: 48,
    };
    for (side, budget) in [(512, ATLAS_MAX_PIXELS), (160, ATLAS_MAX_PIXELS_THUMB)] {
        let atlas = build_atlas(&anim, side, budget).expect("fits after shrinking");
        assert!(atlas.width <= ATLAS_MAX_SIDE && atlas.height <= ATLAS_MAX_SIDE);
        assert!(u64::from(atlas.width) * u64::from(atlas.height) <= budget);
        assert!(
            atlas.png.len() <= ATLAS_MAX_PNG_BYTES,
            "{}",
            atlas.png.len()
        );
        assert_eq!((atlas.cols, atlas.rows), (7, 7));
        assert!(atlas.frame_width <= side);
        // More than 256 colours: RGBA, and it reads back.
        let rgba = atlas_pixels(&atlas);
        assert_eq!(rgba.len(), (atlas.width * atlas.height * 4) as usize);
    }
}

#[test]
fn indexed_atlas_pngs_keep_transparency() {
    let mut rgba = RED.repeat(4);
    rgba[4..8].copy_from_slice(&CLEAR);
    let png = encode_png(2, 2, &rgba).unwrap();
    let (_, _, _, back) = crate::art::decode_image_rgba(&png).unwrap();
    assert_eq!(back, rgba);
    assert!(encode_png(2, 2, &rgba[..8]).is_none());
}
