// SPDX-License-Identifier: MIT OR Apache-2.0
//! Animated GIF pictures (0.8.2). Every frame is decoded here, in Rust, never by Qt's GIF
//! decoder: each frame is drawn onto the logical screen at its offset, transparent pixels leave
//! what is under them, and each frame's disposal method is applied before the next one, as a
//! browser does. Identical neighbouring frames become one frame with their delays added. Pixel
//! art drawn N times larger is reduced to its true pixels, then the frames are packed on a grid
//! into one atlas PNG the app shows one frame at a time, nearest-neighbour.
//!
//! Every cap is checked before the pixels it limits are made. Anything that fails a cap or a
//! decode step gives `None`: the caller then shows the still first frame, as before 0.8.2.

use std::io::Cursor;
use std::num::NonZeroU64;

use base64::Engine as _;
use serde_json::{json, Value};

/// Largest GIF file animated (bytes, after ChunkTech's checks).
pub const ANIM_MAX_FILE_BYTES: usize = 256 * 1024;
/// Largest logical screen (and so frame) side animated, in pixels.
pub const ANIM_MAX_SIDE: u32 = 512;
/// Most frames a GIF may have to be animated (before identical neighbours are joined).
pub const ANIM_MAX_FRAMES: usize = 48;
/// Most composited pixels one animation may decode to (512 × 512 × 48).
pub const ANIM_MAX_TOTAL_PIXELS: u64 = 512 * 512 * 48;
/// Shortest frame delay: a GIF's 0 or 10 ms means "fast", shown at 40 ms.
pub const ANIM_MIN_DELAY_MS: u32 = 40;
/// Atlas side limit (GPU textures; Basecamp's SandboxImages takes up to 4096 px a side).
pub const ATLAS_MAX_SIDE: u32 = 4096;
/// Most atlas pixels for a thumbnail reply (4 MB once decoded) and for a big-view reply (16 MB).
pub const ATLAS_MAX_PIXELS_THUMB: u64 = 1024 * 1024;
pub const ATLAS_MAX_PIXELS: u64 = 2048 * 2048;
/// Largest atlas PNG (SandboxImages takes up to 6 MB a picture).
pub const ATLAS_MAX_PNG_BYTES: usize = 3 * 1024 * 1024;

/// A decoded animation: every frame composited onto the logical screen, RGBA8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GifAnimation {
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes each, at least two, no two neighbours alike.
    pub frames: Vec<Vec<u8>>,
    /// Each frame's delay in ms (at least [`ANIM_MIN_DELAY_MS`]; joined frames add theirs).
    pub delays_ms: Vec<u32>,
    /// Frames in the file.
    pub source_frames: usize,
}

/// An atlas ready for the app: frames of `frame_width × frame_height` on `cols × rows`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Atlas {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub cols: u32,
    pub rows: u32,
    pub frame_width: u32,
    pub frame_height: u32,
    /// The first frame at the atlas's frame size (the still shown while the atlas loads).
    pub first: Vec<u8>,
    /// How many source pixels make one atlas pixel a side (pixel art drawn larger), 1 if none.
    pub pixel: u32,
}

/// Decodes an animated GIF: `None` for a still GIF (one frame, or frames all alike), anything
/// that isn't a GIF, and any GIF over a cap or that fails to decode.
pub fn decode_gif_animation(bytes: &[u8]) -> Option<GifAnimation> {
    if bytes.len() > ANIM_MAX_FILE_BYTES
        || !(bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"))
    {
        return None;
    }
    let mut opts = gif::DecodeOptions::new();
    opts.set_color_output(gif::ColorOutput::Indexed);
    // One indexed frame buffer: never more than the largest screen.
    opts.set_memory_limit(gif::MemoryLimit::Bytes(NonZeroU64::new(
        u64::from(ANIM_MAX_SIDE) * u64::from(ANIM_MAX_SIDE),
    )?));
    // A frame reaching past the logical screen is an error (the still is shown).
    opts.check_frame_consistency(true);
    let mut dec = opts.read_info(Cursor::new(bytes)).ok()?;
    let (width, height) = (u32::from(dec.width()), u32::from(dec.height()));
    if width == 0 || height == 0 || width > ANIM_MAX_SIDE || height > ANIM_MAX_SIDE {
        return None;
    }
    let (w, h) = (width as usize, height as usize);
    let screen = u64::from(width) * u64::from(height);
    let mut canvas = vec![0u8; w * h * 4];
    let mut frames: Vec<Vec<u8>> = Vec::new();
    let mut delays_ms: Vec<u32> = Vec::new();
    let mut source_frames = 0usize;
    let mut indices: Vec<u8> = Vec::new();
    loop {
        let (left, top, fw, fh, transparent, dispose, delay_cs) = match dec.next_frame_info() {
            Ok(Some(f)) => (
                usize::from(f.left),
                usize::from(f.top),
                usize::from(f.width),
                usize::from(f.height),
                f.transparent,
                f.dispose,
                f.delay,
            ),
            Ok(None) => break,
            Err(_) => return None,
        };
        source_frames += 1;
        if source_frames > ANIM_MAX_FRAMES
            || (source_frames as u64).saturating_mul(screen) > ANIM_MAX_TOTAL_PIXELS
        {
            return None;
        }
        // The decoder checks this too (check_frame_consistency); never index past the screen.
        if left + fw > w || top + fh > h {
            return None;
        }
        let need = dec.buffer_size();
        if need != fw * fh {
            return None;
        }
        indices.clear();
        indices.resize(need, 0);
        if need > 0 && dec.read_into_buffer(&mut indices).is_err() {
            return None;
        }
        let palette = dec.palette().ok()?.to_vec();
        // "Restore to previous" puts back the screen as it was before this frame.
        let saved = (dispose == gif::DisposalMethod::Previous).then(|| canvas.clone());
        for y in 0..fh {
            let row = (top + y) * w + left;
            for x in 0..fw {
                let index = indices[y * fw + x];
                if transparent == Some(index) {
                    continue;
                }
                let p = usize::from(index) * 3;
                // An index past the palette draws nothing (as transparent).
                let Some(rgb) = palette.get(p..p + 3) else {
                    continue;
                };
                let at = (row + x) * 4;
                canvas[at..at + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            }
        }
        let delay = (u32::from(delay_cs) * 10).max(ANIM_MIN_DELAY_MS);
        match (frames.last(), delays_ms.last_mut()) {
            (Some(last), Some(d)) if *last == canvas => *d = d.saturating_add(delay),
            _ => {
                frames.push(canvas.clone());
                delays_ms.push(delay);
            }
        }
        match dispose {
            gif::DisposalMethod::Background => {
                // Browsers clear to transparent, not to the background colour.
                for y in top..top + fh {
                    canvas[(y * w + left) * 4..(y * w + left + fw) * 4].fill(0);
                }
            }
            gif::DisposalMethod::Previous => {
                if let Some(s) = saved {
                    canvas = s;
                }
            }
            gif::DisposalMethod::Any | gif::DisposalMethod::Keep => {}
        }
    }
    if frames.len() < 2 {
        return None;
    }
    Some(GifAnimation {
        width,
        height,
        frames,
        delays_ms,
        source_frames,
    })
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// The side of the square blocks every frame is made of (pixel art drawn `k` times larger has
/// `k`), aligned to the top-left corner; 1 when there are none.
pub fn pixel_block(anim: &GifAnimation) -> u32 {
    let (w, h) = (anim.width as usize, anim.height as usize);
    let mut g = gcd(anim.width, anim.height);
    for f in &anim.frames {
        for y in 0..h {
            if g == 1 {
                return 1;
            }
            let row = &f[y * w * 4..(y + 1) * w * 4];
            if y > 0 && row != &f[(y - 1) * w * 4..y * w * 4] {
                g = gcd(g, y as u32);
            }
            for x in 1..w {
                if row[x * 4..x * 4 + 4] != row[(x - 1) * 4..x * 4] {
                    g = gcd(g, x as u32);
                }
            }
        }
    }
    g.max(1)
}

/// Nearest-neighbour scaling to exactly `dw × dh` (sharp edges, no blending).
fn scale_nearest_to(sw: u32, sh: u32, rgba: &[u8], dw: u32, dh: u32) -> Vec<u8> {
    let (sw_u, dw_u) = (sw as usize, dw as usize);
    let mut out = Vec::with_capacity(dw_u * dh as usize * 4);
    for y in 0..dh {
        let sy = (u64::from(y) * u64::from(sh) / u64::from(dh)) as usize;
        for x in 0..dw {
            let sx = (u64::from(x) * u64::from(sw) / u64::from(dw)) as usize;
            let at = (sy * sw_u + sx) * 4;
            out.extend_from_slice(&rgba[at..at + 4]);
        }
    }
    debug_assert_eq!(out.len(), dw_u * dh as usize * 4);
    out
}

/// Packs the frames into an atlas PNG: pixel-art blocks reduced to true pixels, frames fitted
/// nearest-neighbour into `max_side`, and halved until the atlas is within `max_pixels`,
/// [`ATLAS_MAX_SIDE`] and [`ATLAS_MAX_PNG_BYTES`]. `None` when it can't fit.
pub fn build_atlas(anim: &GifAnimation, max_side: u32, max_pixels: u64) -> Option<Atlas> {
    let n = anim.frames.len() as u32;
    if n < 2 || anim.delays_ms.len() != anim.frames.len() {
        return None;
    }
    let k = pixel_block(anim);
    let (bw, bh) = (anim.width / k, anim.height / k);
    let base: Vec<Vec<u8>> = if k == 1 {
        anim.frames.clone()
    } else {
        anim.frames
            .iter()
            .map(|f| scale_nearest_to(anim.width, anim.height, f, bw, bh))
            .collect()
    };
    let cols = (f64::from(n).sqrt().ceil() as u32).max(1);
    let rows = n.div_ceil(cols);
    // One scale meets every limit: the side asked for, the pixel budget (every grid cell) and
    // the texture side; never larger than the true pixels.
    let longest = f64::from(bw.max(bh));
    let side = f64::from(max_side.clamp(1, ANIM_MAX_SIDE));
    let budget = max_pixels.min(u64::from(ATLAS_MAX_SIDE) * u64::from(ATLAS_MAX_SIDE));
    let cells = f64::from(bw) * f64::from(bh) * f64::from(cols * rows);
    let widest = f64::from((bw * cols).max(bh * rows));
    let mut scale = (side / longest)
        .min((budget as f64 / cells).sqrt())
        .min(f64::from(ATLAS_MAX_SIDE) / widest)
        .min(1.0);
    for _ in 0..6 {
        // (+ a hair: 400 × 0.4 must give 160, not 159.)
        let fw = ((f64::from(bw) * scale + 1e-9).floor() as u32).clamp(1, bw);
        let fh = ((f64::from(bh) * scale + 1e-9).floor() as u32).clamp(1, bh);
        let (aw, ah) = (fw * cols, fh * rows);
        if aw > ATLAS_MAX_SIDE || ah > ATLAS_MAX_SIDE || u64::from(aw) * u64::from(ah) > budget {
            return None;
        }
        let frames: Vec<Vec<u8>> = if (fw, fh) == (bw, bh) {
            base.clone()
        } else {
            base.iter()
                .map(|f| scale_nearest_to(bw, bh, f, fw, fh))
                .collect()
        };
        let mut atlas = vec![0u8; aw as usize * ah as usize * 4];
        for (i, f) in frames.iter().enumerate() {
            let (cx, cy) = ((i as u32 % cols) * fw, (i as u32 / cols) * fh);
            for y in 0..fh as usize {
                let src = &f[y * fw as usize * 4..(y + 1) * fw as usize * 4];
                let at = ((cy as usize + y) * aw as usize + cx as usize) * 4;
                atlas[at..at + src.len()].copy_from_slice(src);
            }
        }
        let png = encode_png(aw, ah, &atlas)?;
        if png.len() > ATLAS_MAX_PNG_BYTES {
            scale *= 0.7;
            continue;
        }
        return Some(Atlas {
            png,
            width: aw,
            height: ah,
            cols,
            rows,
            frame_width: fw,
            frame_height: fh,
            first: frames[0].clone(),
            pixel: k,
        });
    }
    None
}

/// PNG of RGBA8 pixels: indexed (with transparency) when at most 256 colours, else RGBA.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    if rgba.len() != width as usize * height as usize * 4 {
        return None;
    }
    let mut colours: Vec<[u8; 4]> = Vec::new();
    let mut lookup: std::collections::HashMap<[u8; 4], u8> = std::collections::HashMap::new();
    let mut indexed: Option<Vec<u8>> = Some(Vec::with_capacity(rgba.len() / 4));
    for p in rgba.chunks_exact(4) {
        let c = [p[0], p[1], p[2], p[3]];
        let Some(out) = indexed.as_mut() else { break };
        let i = match lookup.get(&c) {
            Some(i) => *i,
            None if colours.len() < 256 => {
                let i = colours.len() as u8;
                colours.push(c);
                lookup.insert(c, i);
                i
            }
            None => {
                indexed = None;
                break;
            }
        };
        out.push(i);
    }
    let mut png_bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_bytes, width, height);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Balanced);
        let data = if let Some(ix) = indexed {
            enc.set_color(png::ColorType::Indexed);
            enc.set_palette(
                colours
                    .iter()
                    .flat_map(|c| [c[0], c[1], c[2]])
                    .collect::<Vec<u8>>(),
            );
            if colours.iter().any(|c| c[3] != 255) {
                enc.set_trns(colours.iter().map(|c| c[3]).collect::<Vec<u8>>());
            }
            ix
        } else {
            enc.set_color(png::ColorType::Rgba);
            rgba.to_vec()
        };
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(&data).ok()?;
        writer.finish().ok()?;
    }
    Some(png_bytes)
}

/// The `anim` object of a picture reply: the atlas as a PNG data URL (for Basecamp's
/// SandboxImages), its grid, the frame size and every frame's delay. Loops forever.
pub fn anim_value(anim: &GifAnimation, atlas: &Atlas) -> Value {
    let b64 = base64::engine::general_purpose::STANDARD.encode(&atlas.png);
    json!({
        "atlas": format!("data:image/png;base64,{b64}"),
        "atlas_width": atlas.width,
        "atlas_height": atlas.height,
        "cols": atlas.cols,
        "rows": atlas.rows,
        "frame_width": atlas.frame_width,
        "frame_height": atlas.frame_height,
        "frames": anim.frames.len(),
        "delays_ms": anim.delays_ms,
        "source_frames": anim.source_frames,
        "pixel": atlas.pixel,
        "loop": "forever"
    })
}

#[cfg(test)]
#[path = "anim_tests.rs"]
mod tests;
