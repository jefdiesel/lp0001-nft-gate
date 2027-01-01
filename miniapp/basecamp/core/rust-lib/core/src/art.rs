// SPDX-License-Identifier: MIT OR Apache-2.0
//! Verified ChunkTech collection art loader and pixel decoder for Basecamp `ui_qml`.
//!
//! Real Basecamp sandboxes `ui_qml` modules and refuses `data:` / network URLs on QML `Image`.
//! This module reads the collection's ChunkTech art directly from the configured LEZ sequencer
//! RPC (`getAccountView` + `getTransaction`), verifies every transaction hash, ChunkTech program,
//! Borsh instruction, Merkle root, zstd decompression cap (4 MiB unpacked), whole-file SHA-256,
//! and image magic (PNG/JPEG/GIF/WebP only), decodes to RGBA8, scales down nearest-neighbour to
//! at most `side` (default and max 480), and caches verified art per CID for the session.

use std::collections::HashMap;
use std::io::{Cursor, Read as _};

use base64::Engine as _;
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};

use crate::config::NetworkConfig;
use crate::rpc;

pub mod anim;

pub const DEFAULT_SIDE: u32 = 480;
pub const MAX_SIDE: u32 = 480;
pub const MAX_SOURCE_SIDE: u32 = 2048;
/// Largest side the app may ask for when showing a collection picture (the big view).
pub const COLLECTION_MAX_SIDE: u32 = 512;
/// Side for list thumbnails and add-form previews (boxes of 56 to 96 px); the big view asks for 512.
pub const COLLECTION_THUMB_SIDE: u32 = 160;
pub const COLLECTION_MAX_SOURCE_SIDE: u32 = 2048;
pub const COLLECTION_MAX_STORED_BYTES: u64 = 1024 * 1024;
/// The largest picture a faucet without per-byte create pricing pays for (its flat payout).
pub const COLLECTION_LEGACY_STORED_BYTES: u64 = 256 * 1024;
/// Decoded collection pictures kept per session, already reduced to [`COLLECTION_MAX_SIDE`].
const COLLECTION_CACHE_ENTRIES: usize = 48;

pub const MAX_UNPACKED_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_STORED_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_PIECES: u32 = 64;

pub const CHUNK_VERSION_1: u8 = 1;
pub const CHUNK_VERSION_2: u8 = 2;
pub const CHUNK_MAX_PIECE_V1: usize = 65_536;
pub const CHUNK_MAX_PIECE: usize = 458_752;
pub const CHUNK_ENCODING_NONE: u8 = 0;
pub const CHUNK_ENCODING_ZSTD: u8 = 1;
pub const CHUNK_MAX_FILENAME: usize = 256;
pub const CHUNK_MAX_MIME: usize = 128;

const CID_VERSION: u64 = 1;
const LEZ_CHUNK_CODEC: u64 = 0x300c01;
const SHA2_256_CODE: u64 = 0x12;
const CID_PREFIX: [u8; 7] = [0x01, 0x81, 0x98, 0xc0, 0x01, 0x12, 0x20];

const CHUNK_LEAF_DOMAIN: &[u8] = b"lez-chunk/leaf/v1";
const CHUNK_NODE_DOMAIN: &[u8] = b"lez-chunk/node/v1";

const ALLOWED_IMAGE_MIMES: &[&str] = &["image/png", "image/jpeg", "image/gif", "image/webp"];
/// Media type of a per-copy picture list on ChunkTech.
pub const ART_LIST_MIME: &str = "text/plain";

const NFT_MAX_NAME_LEN: usize = 64;
const NFT_MAX_URI_LEN: usize = 256;
const NFT_MAX_CREATORS_LEN: usize = 256;

const MAX_CACHE_ENTRIES: usize = 16;

#[derive(Debug, Clone)]
pub struct DecodedArt {
    pub cid: String,
    pub manifest_hash: String,
    pub mime: String,
    pub sha256: String,
    pub stored_size: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
struct ResolvedCid {
    cid: String,
    source: String,
    source_label: String,
}

#[derive(Debug, Default)]
pub struct ArtCache {
    resolved: HashMap<(String, String, String, String), ResolvedCid>,
    by_cid: HashMap<String, DecodedArt>,
    encoded: HashMap<(String, u32), Value>,
    /// Collection pictures reduced to at most [`COLLECTION_MAX_SIDE`], with the source size.
    /// Kept apart from `by_cid` so a 2048 px upload never sits in memory at full size.
    collection: HashMap<String, (DecodedArt, u32, u32)>,
    /// Per-copy picture lists (artlist.rs) by the list's canonical CID.
    lists: HashMap<String, Vec<String>>,
    /// The verified bytes of GIF pictures small enough to animate (anim.rs), by canonical CID:
    /// kept and dropped with `collection`, so at most 48 files of 256 KiB (12 MiB).
    gif_sources: HashMap<String, std::sync::Arc<Vec<u8>>>,
    /// The parts of the generative collections shown last (parts.rs), by canonical CID.
    kits: Vec<(String, std::sync::Arc<(crate::parts::Kit, DecodedArt)>)>,
}

impl ArtCache {
    pub fn clear(&mut self) {
        self.resolved.clear();
        self.by_cid.clear();
        self.encoded.clear();
        self.collection.clear();
        self.lists.clear();
        self.gif_sources.clear();
        self.kits.clear();
    }

    /// Keeps a verified GIF file's bytes for animating (only files within the animation cap).
    fn remember_gif(&mut self, canonical: &str, mime: &str, bytes: &[u8]) {
        if mime != "image/gif" || bytes.len() > anim::ANIM_MAX_FILE_BYTES {
            return;
        }
        if self.gif_sources.len() >= COLLECTION_CACHE_ENTRIES {
            self.gif_sources.clear();
        }
        self.gif_sources
            .insert(canonical.to_owned(), std::sync::Arc::new(bytes.to_vec()));
    }

    /// The bytes of a kept GIF picture (canonical CID), if any.
    pub fn gif_source(&self, canonical: &str) -> Option<std::sync::Arc<Vec<u8>>> {
        self.gif_sources.get(canonical).cloned()
    }
}

/// Parses the string `side` argument (Basecamp refuses integer arguments from QML).
/// Empty string defaults to [`DEFAULT_SIDE`] (480); values above [`MAX_SIDE`] clamp to 480.
pub fn parse_side_arg(side: &str) -> Result<u32, String> {
    let trimmed = side.trim();
    if trimmed.is_empty() {
        return Ok(DEFAULT_SIDE);
    }
    let parsed: u32 = trimmed.parse().map_err(|_| {
        format!("Invalid side parameter '{trimmed}': expected a positive integer (1..={MAX_SIDE}).")
    })?;
    if parsed == 0 {
        return Err(format!(
            "Invalid side parameter '0': expected a positive integer (1..={MAX_SIDE})."
        ));
    }
    Ok(parsed.min(MAX_SIDE))
}

/// Identifies a supported raster image strictly by its magic bytes (PNG, JPEG, GIF, WebP).
pub fn image_kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// Decodes a verified PNG, JPEG, GIF, or WebP image into RGBA8 pixels, enforcing
/// [`MAX_SOURCE_SIDE`] before allocating pixel buffers.
pub fn decode_image_rgba(bytes: &[u8]) -> Result<(&'static str, u32, u32, Vec<u8>), String> {
    let kind = image_kind(bytes).ok_or_else(|| {
        "The on-chain file is not a supported PNG, JPEG, GIF, or WebP image.".to_owned()
    })?;
    if kind == "image/png" {
        let (w, h, rgba) = decode_png(bytes)?;
        return Ok((kind, w, h, rgba));
    }
    let format = match kind {
        "image/jpeg" => image::ImageFormat::Jpeg,
        "image/gif" => image::ImageFormat::Gif,
        "image/webp" => image::ImageFormat::WebP,
        _ => return Err("Unsupported image format.".to_owned()),
    };
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::no_limits();
    limits.max_image_width = Some(MAX_SOURCE_SIDE);
    limits.max_image_height = Some(MAX_SOURCE_SIDE);
    limits.max_alloc = Some(u64::from(MAX_SOURCE_SIDE) * u64::from(MAX_SOURCE_SIDE) * 8);
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|_| format!("Could not decode {kind} image within size limits."))?;
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    if width == 0 || height == 0 || width > MAX_SOURCE_SIDE || height > MAX_SOURCE_SIDE {
        return Err(format!(
            "Image dimensions ({width}x{height}) are outside allowed bounds (1..={MAX_SOURCE_SIDE})."
        ));
    }
    Ok((kind, width, height, rgba.into_raw()))
}

fn decode_png(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let limits = png::Limits {
        bytes: (MAX_SOURCE_SIDE as usize) * (MAX_SOURCE_SIDE as usize) * 8,
    };
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), limits);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|_| "Could not read PNG header.".to_owned())?;
    let (width, height) = (reader.info().width, reader.info().height);
    if width == 0 || height == 0 || width > MAX_SOURCE_SIDE || height > MAX_SOURCE_SIDE {
        return Err(format!(
            "PNG dimensions ({width}x{height}) are outside allowed bounds (1..={MAX_SOURCE_SIDE})."
        ));
    }
    let out_size = reader
        .output_buffer_size()
        .ok_or_else(|| "PNG output buffer size overflow.".to_owned())?;
    if out_size > (MAX_SOURCE_SIDE as usize) * (MAX_SOURCE_SIDE as usize) * 8 {
        return Err("PNG exceeds decoded memory limit.".to_owned());
    }
    let mut buffer = vec![0u8; out_size];
    let frame = reader
        .next_frame(&mut buffer)
        .map_err(|_| "Could not decode PNG frame.".to_owned())?;
    let data = &buffer[..frame.buffer_size()];
    let channels = match frame.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return Err("Indexed PNG did not expand to RGB/RGBA.".to_owned()),
    };
    if frame.bit_depth != png::BitDepth::Eight {
        return Err("Unsupported PNG bit depth.".to_owned());
    }
    let expected = (width as usize) * (height as usize) * 4;
    let mut rgba = Vec::with_capacity(expected);
    for row in data.chunks(frame.line_size).take(height as usize) {
        for pixel in row.chunks_exact(channels).take(width as usize) {
            match *pixel {
                [v] => rgba.extend_from_slice(&[v, v, v, 255]),
                [v, a] => rgba.extend_from_slice(&[v, v, v, a]),
                [r, g, b] => rgba.extend_from_slice(&[r, g, b, 255]),
                [r, g, b, a] => rgba.extend_from_slice(&[r, g, b, a]),
                _ => return Err("Unexpected PNG pixel layout.".to_owned()),
            }
        }
    }
    if rgba.len() != expected {
        return Err("Decoded PNG pixel count mismatch.".to_owned());
    }
    Ok((width, height, rgba))
}

/// Scales RGBA8 pixels down using nearest-neighbour so the longest side is at most `max_side`,
/// keeping aspect ratio and crisp edges (no blur). Images already fitting return unchanged.
pub fn scale_nearest_fit(
    width: u32,
    height: u32,
    rgba: &[u8],
    max_side: u32,
) -> (u32, u32, Vec<u8>) {
    let target = max_side.clamp(1, MAX_SIDE);
    let longest = width.max(height);
    if longest <= target {
        return (width, height, rgba.to_vec());
    }
    let scaled = |s: u32| (u64::from(s) * u64::from(target) / u64::from(longest)).max(1) as u32;
    let (out_w, out_h) = (scaled(width), scaled(height));
    let mut out = Vec::with_capacity((out_w as usize) * (out_h as usize) * 4);
    for y in 0..out_h {
        let src_y = (u64::from(y) * u64::from(height) / u64::from(out_h)) as usize;
        for x in 0..out_w {
            let src_x = (u64::from(x) * u64::from(width) / u64::from(out_w)) as usize;
            let at = (src_y * width as usize + src_x) * 4;
            out.extend_from_slice(&rgba[at..at + 4]);
        }
    }
    (out_w, out_h, out)
}

/// Scales RGBA8 pixels down so the longest side is at most `max_side` with a Catmull-Rom filter,
/// which averages the source pixels: photos and fine detail stay smooth instead of breaking into
/// the jagged, aliased look of nearest-neighbour. Alpha is premultiplied while filtering, so
/// transparent areas don't bleed dark fringes. Pictures that already fit come back unchanged.
/// For collection pictures; the Pioneer art keeps [`scale_nearest_fit`] (pixel art, crisp edges).
pub fn scale_smooth_fit(
    width: u32,
    height: u32,
    rgba: &[u8],
    max_side: u32,
) -> (u32, u32, Vec<u8>) {
    let target = max_side.max(1);
    let longest = width.max(height);
    let expected = (width as usize) * (height as usize) * 4;
    if longest <= target || rgba.len() != expected {
        return (width, height, rgba.to_vec());
    }
    let scaled = |s: u32| (u64::from(s) * u64::from(target) / u64::from(longest)).max(1) as u32;
    let (out_w, out_h) = (scaled(width), scaled(height));
    let has_alpha = rgba.chunks_exact(4).any(|p| p[3] != 255);
    let mut src = rgba.to_vec();
    if has_alpha {
        for p in src.chunks_exact_mut(4) {
            let a = u16::from(p[3]);
            for c in &mut p[..3] {
                *c = ((u16::from(*c) * a + 127) / 255) as u8;
            }
        }
    }
    let Some(img) = image::RgbaImage::from_raw(width, height, src) else {
        return scale_nearest_fit(width, height, rgba, max_side);
    };
    let mut out =
        image::imageops::resize(&img, out_w, out_h, image::imageops::FilterType::CatmullRom)
            .into_raw();
    if has_alpha {
        for p in out.chunks_exact_mut(4) {
            let a = u16::from(p[3]);
            if a == 0 {
                p[..3].fill(0);
            } else if a < 255 {
                for c in &mut p[..3] {
                    *c = ((u16::from(*c) * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
    }
    (out_w, out_h, out)
}

// ── ChunkTech CIDv1 ──────────────────────────────────────────────────────────

fn decode_uvarint(bytes: &[u8], pos: &mut usize) -> Result<u64, String> {
    let mut value: u64 = 0;
    let mut shift: u32 = 0;
    while *pos < bytes.len() {
        let b = bytes[*pos];
        *pos += 1;
        if shift >= 63 {
            return Err("CID uvarint overflow".to_owned());
        }
        if shift > 0 && b == 0 {
            return Err("non-minimal CID uvarint".to_owned());
        }
        value |= u64::from(b & 0x7f) << shift;
        if (b & 0x80) == 0 {
            return Ok(value);
        }
        shift += 7;
    }
    Err("truncated CID uvarint".to_owned())
}

pub fn encode_cid(hash: &[u8; 32]) -> String {
    let mut raw = Vec::with_capacity(CID_PREFIX.len() + 32);
    raw.extend_from_slice(&CID_PREFIX);
    raw.extend_from_slice(hash);
    format!("z{}", bs58::encode(raw).into_string())
}

/// Decodes a ChunkTech CIDv1 (with or without `cid://`) into `(manifest_hash, canonical_cid)`.
pub fn decode_cid(cid: &str) -> Result<([u8; 32], String), String> {
    let mut trimmed = cid.trim();
    if trimmed
        .get(..6)
        .is_some_and(|p| p.eq_ignore_ascii_case("cid://"))
    {
        trimmed = trimmed[6..].trim();
    }
    let Some(b58) = trimmed.strip_prefix('z') else {
        return Err("Invalid ChunkTech CID: expected base58btc CID starting with 'z'.".to_owned());
    };
    if b58.is_empty() {
        return Err("Invalid ChunkTech CID: empty payload.".to_owned());
    }
    let raw = bs58::decode(b58)
        .into_vec()
        .map_err(|_| "Invalid ChunkTech CID: invalid base58btc encoding.".to_owned())?;
    let mut pos = 0;
    let ver = decode_uvarint(&raw, &mut pos)?;
    if ver != CID_VERSION {
        return Err(format!(
            "Invalid ChunkTech CID: expected CIDv1, got version {ver}."
        ));
    }
    let codec = decode_uvarint(&raw, &mut pos)?;
    if codec != LEZ_CHUNK_CODEC {
        return Err(format!(
            "Invalid ChunkTech CID: expected lez-chunk multicodec 0x{LEZ_CHUNK_CODEC:x}, got 0x{codec:x}."
        ));
    }
    let hash_code = decode_uvarint(&raw, &mut pos)?;
    if hash_code != SHA2_256_CODE {
        return Err(format!(
            "Invalid ChunkTech CID: expected sha2-256 multihash (0x12), got 0x{hash_code:x}."
        ));
    }
    let digest_len = decode_uvarint(&raw, &mut pos)?;
    if digest_len != 32 || raw.len().saturating_sub(pos) != 32 {
        return Err("Invalid ChunkTech CID: expected 32-byte sha2-256 digest.".to_owned());
    }
    let digest: [u8; 32] = raw[pos..pos + 32].try_into().expect("32 bytes");
    let canonical = encode_cid(&digest);
    Ok((digest, canonical))
}

// ── LEZ v0.4.1 PublicTransaction + ChunkTech Borsh parsing ───────────────────

fn read_slice<'a>(
    bytes: &'a [u8],
    pos: &mut usize,
    n: usize,
    label: &str,
) -> Result<&'a [u8], String> {
    let end = pos
        .checked_add(n)
        .ok_or_else(|| format!("Unreadable on-chain art ({label} overflow)."))?;
    let out = bytes
        .get(*pos..end)
        .ok_or_else(|| format!("Unreadable on-chain art (truncated {label})."))?;
    *pos = end;
    Ok(out)
}

fn read_u32(bytes: &[u8], pos: &mut usize, label: &str) -> Result<u32, String> {
    let b: [u8; 4] = read_slice(bytes, pos, 4, label)?
        .try_into()
        .expect("4 bytes");
    Ok(u32::from_le_bytes(b))
}

fn read_u64(bytes: &[u8], pos: &mut usize, label: &str) -> Result<u64, String> {
    let b: [u8; 8] = read_slice(bytes, pos, 8, label)?
        .try_into()
        .expect("8 bytes");
    Ok(u64::from_le_bytes(b))
}

/// Parses a Borsh-encoded LEZ v0.4.1 `LeeTransaction::Public(PublicTransaction)` and checks
/// `sha256(&tx_bytes[1..]) == expected_hash`. Returns `(program_b58, root_message)`.
pub fn parse_verified_public_tx(
    tx_bytes: &[u8],
    expected_hash: &[u8; 32],
) -> Result<(String, Vec<u8>), String> {
    if tx_bytes.len() < 2 || tx_bytes[0] != 0 {
        return Err("Transaction is not a LEZ public transaction.".to_owned());
    }
    let actual_hash: [u8; 32] = Sha256::digest(&tx_bytes[1..]).into();
    if actual_hash != *expected_hash {
        return Err("The RPC returned a different transaction than requested.".to_owned());
    }
    let mut pos = 1;
    let actor_count = read_u32(tx_bytes, &mut pos, "actors")? as usize;
    if actor_count > 4096 {
        return Err("Public transaction has too many actors.".to_owned());
    }
    for _ in 0..actor_count {
        let entry = read_slice(tx_bytes, &mut pos, 65, "actor")?;
        if entry[64] != 0 && entry[64] != 1 {
            return Err("Invalid actor authority tag in public transaction.".to_owned());
        }
    }
    let auth_count = read_u32(tx_bytes, &mut pos, "authorized accounts")? as usize;
    if auth_count > 4096 {
        return Err("Public transaction has too many authorized accounts.".to_owned());
    }
    read_slice(
        tx_bytes,
        &mut pos,
        auth_count.saturating_mul(32),
        "authorized accounts",
    )?;
    let promo_count = read_u32(tx_bytes, &mut pos, "promotions")? as usize;
    if promo_count > 4096 {
        return Err("Public transaction has too many promotions.".to_owned());
    }
    read_slice(
        tx_bytes,
        &mut pos,
        promo_count.saturating_mul(8),
        "promotions",
    )?;
    let priv_count = read_u32(tx_bytes, &mut pos, "private signers")? as usize;
    if priv_count > 4096 {
        return Err("Public transaction has too many private signers.".to_owned());
    }
    read_slice(
        tx_bytes,
        &mut pos,
        priv_count.saturating_mul(64),
        "private signers",
    )?;

    let root_actor = read_slice(tx_bytes, &mut pos, 64, "root actor")?;
    let program_b58 = bs58::encode(&root_actor[32..64]).into_string();
    let msg_len = read_u32(tx_bytes, &mut pos, "root message length")? as usize;
    let message = read_slice(tx_bytes, &mut pos, msg_len, "root message")?.to_vec();
    Ok((program_b58, message))
}

#[derive(Debug, Clone)]
struct ChunkManifest {
    root: [u8; 32],
    total_size: u64,
    piece_size: u32,
    total: u32,
    file_sha256: [u8; 32],
    mime: String,
    piece_txs: Vec<[u8; 32]>,
    encoding: u8,
    original_size: u64,
}

#[derive(Debug, Clone)]
struct ChunkPiece {
    root: [u8; 32],
    index: u32,
    total: u32,
    data: Vec<u8>,
}

fn parse_chunk_manifest(bytes: &[u8]) -> Result<ChunkManifest, String> {
    let mut pos = 0;
    let tag = read_slice(bytes, &mut pos, 1, "instruction tag")?[0];
    if tag != 1 {
        return Err("CID does not point to a ChunkTech manifest.".to_owned());
    }
    let version = read_slice(bytes, &mut pos, 1, "manifest version")?[0];
    let root: [u8; 32] = read_slice(bytes, &mut pos, 32, "manifest root")?
        .try_into()
        .expect("32 bytes");
    let total_size = read_u64(bytes, &mut pos, "total_size")?;
    let piece_size = read_u32(bytes, &mut pos, "piece_size")?;
    let total = read_u32(bytes, &mut pos, "total")?;
    let file_sha256: [u8; 32] = read_slice(bytes, &mut pos, 32, "file_sha256")?
        .try_into()
        .expect("32 bytes");

    let fn_len = read_u32(bytes, &mut pos, "filename length")? as usize;
    if fn_len > CHUNK_MAX_FILENAME {
        return Err("Manifest filename is too long.".to_owned());
    }
    let filename = std::str::from_utf8(read_slice(bytes, &mut pos, fn_len, "filename")?)
        .map_err(|_| "Manifest filename is not valid UTF-8.".to_owned())?;
    if filename.chars().any(char::is_control) {
        return Err("Manifest filename contains control characters.".to_owned());
    }

    let mime_len = read_u32(bytes, &mut pos, "mime length")? as usize;
    if mime_len > CHUNK_MAX_MIME {
        return Err("Manifest MIME type is too long.".to_owned());
    }
    let mime = std::str::from_utf8(read_slice(bytes, &mut pos, mime_len, "mime")?)
        .map_err(|_| "Manifest MIME type is not valid UTF-8.".to_owned())?;
    if mime.chars().any(char::is_control) {
        return Err("Manifest MIME type contains control characters.".to_owned());
    }
    // `text/plain` is a per-copy picture list (artlist.rs); it is never decoded as a picture.
    if !ALLOWED_IMAGE_MIMES.contains(&mime) && mime != ART_LIST_MIME {
        return Err(format!(
            "Unsupported art media type '{mime}'; only PNG, JPEG, GIF, and WebP images are allowed."
        ));
    }

    let tx_count = read_u32(bytes, &mut pos, "piece_txs length")? as usize;
    if tx_count > MAX_PIECES as usize {
        return Err(format!(
            "Art uses {tx_count} pieces, over the limit of {MAX_PIECES} pieces."
        ));
    }
    let mut piece_txs = Vec::with_capacity(tx_count);
    for _ in 0..tx_count {
        let h: [u8; 32] = read_slice(bytes, &mut pos, 32, "piece tx hash")?
            .try_into()
            .expect("32 bytes");
        piece_txs.push(h);
    }

    let (encoding, original_size) = if version == CHUNK_VERSION_2 {
        let enc = read_slice(bytes, &mut pos, 1, "encoding")?[0];
        let orig = read_u64(bytes, &mut pos, "original_size")?;
        (enc, orig)
    } else {
        (CHUNK_ENCODING_NONE, total_size)
    };
    if pos != bytes.len() {
        return Err("Manifest has trailing bytes.".to_owned());
    }

    let max_piece = match version {
        CHUNK_VERSION_1 => {
            if encoding != CHUNK_ENCODING_NONE || original_size != total_size {
                return Err("Invalid v1 manifest encoding.".to_owned());
            }
            CHUNK_MAX_PIECE_V1
        }
        CHUNK_VERSION_2 => {
            match encoding {
                CHUNK_ENCODING_NONE if original_size != total_size => {
                    return Err("v2 raw manifest original_size must equal total_size.".to_owned());
                }
                CHUNK_ENCODING_NONE | CHUNK_ENCODING_ZSTD => {}
                other => return Err(format!("Unsupported manifest encoding {other}.")),
            }
            CHUNK_MAX_PIECE
        }
        other => return Err(format!("Unsupported manifest version {other}.")),
    };

    if total_size == 0 || original_size == 0 {
        return Err("Empty ChunkTech file is refused.".to_owned());
    }
    if total_size > MAX_STORED_BYTES as u64 {
        return Err(format!(
            "Art stored size ({total_size} bytes) exceeds the 4 MiB limit."
        ));
    }
    if original_size > MAX_UNPACKED_BYTES as u64 {
        return Err(format!(
            "Art unpacked size ({original_size} bytes) exceeds the 4 MiB limit."
        ));
    }
    if piece_size == 0 || piece_size as usize > max_piece {
        return Err("Manifest has an invalid piece size.".to_owned());
    }
    if total == 0 || total > MAX_PIECES {
        return Err(format!(
            "Art uses {total} pieces, over the limit of {MAX_PIECES} pieces."
        ));
    }
    let expected_total = total_size.div_ceil(u64::from(piece_size));
    if expected_total != u64::from(total) || piece_txs.len() != total as usize {
        return Err("Manifest piece count does not match total_size / piece_size.".to_owned());
    }

    Ok(ChunkManifest {
        root,
        total_size,
        piece_size,
        total,
        file_sha256,
        mime: mime.to_owned(),
        piece_txs,
        encoding,
        original_size,
    })
}

fn parse_chunk_piece(bytes: &[u8]) -> Result<ChunkPiece, String> {
    let mut pos = 0;
    let tag = read_slice(bytes, &mut pos, 1, "piece tag")?[0];
    if tag != 0 {
        return Err("Expected a ChunkTech Piece instruction.".to_owned());
    }
    let root: [u8; 32] = read_slice(bytes, &mut pos, 32, "piece root")?
        .try_into()
        .expect("32 bytes");
    let index = read_u32(bytes, &mut pos, "piece index")?;
    let total = read_u32(bytes, &mut pos, "piece total")?;
    let data_len = read_u32(bytes, &mut pos, "piece data length")? as usize;
    if data_len == 0 || data_len > CHUNK_MAX_PIECE {
        return Err("Invalid piece data length.".to_owned());
    }
    let data = read_slice(bytes, &mut pos, data_len, "piece data")?.to_vec();
    if pos != bytes.len() {
        return Err("Piece instruction has trailing bytes.".to_owned());
    }
    Ok(ChunkPiece {
        root,
        index,
        total,
        data,
    })
}

fn leaf_hash(index: u32, data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(CHUNK_LEAF_DOMAIN);
    hasher.update(index.to_le_bytes());
    hasher.update(data);
    hasher.finalize().into()
}

fn node_hash(left: &[u8; 32], right: &[u8; 32]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(CHUNK_NODE_DOMAIN);
    hasher.update(left);
    hasher.update(right);
    hasher.finalize().into()
}

fn merkle_root(leaves: &[[u8; 32]]) -> Result<[u8; 32], String> {
    if leaves.is_empty() {
        return Err("Cannot compute Merkle root of zero pieces.".to_owned());
    }
    let mut level = leaves.to_vec();
    while level.len() > 1 {
        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        let mut i = 0;
        while i + 1 < level.len() {
            next.push(node_hash(&level[i], &level[i + 1]));
            i += 2;
        }
        if i < level.len() {
            next.push(level[i]);
        }
        level = next;
    }
    Ok(level[0])
}

fn zstd_decompress_capped(stored: &[u8], cap: u64) -> Result<Vec<u8>, String> {
    let mut cursor = Cursor::new(stored);
    let decoder = ruzstd::StreamingDecoder::new(&mut cursor)
        .map_err(|_| "Invalid zstd stream in ChunkTech art.".to_owned())?;
    let mut out = Vec::new();
    decoder
        .take(cap.saturating_add(1))
        .read_to_end(&mut out)
        .map_err(|_| "Could not decompress zstd ChunkTech art.".to_owned())?;
    if out.len() as u64 > cap {
        return Err(format!("Unpacked art exceeds the {cap}-byte limit."));
    }
    Ok(out)
}

fn decode_rpc_tx_bytes(result: Option<Value>, hash_hex: &str) -> Result<Vec<u8>, String> {
    let Some(val) = result else {
        return Err(format!(
            "Transaction {}… was not found on the chain.",
            &hash_hex[..12.min(hash_hex.len())]
        ));
    };
    let b64 = val
        .as_array()
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        .ok_or_else(|| "Unexpected getTransaction reply from LEZ RPC.".to_owned())?;
    base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|_| "Invalid base64 transaction data from LEZ RPC.".to_owned())
}

/// A ChunkTech file fetched and verified (Merkle root, sizes, SHA-256), not yet decoded.
#[derive(Debug, Clone)]
pub struct ChunkFile {
    pub cid: String,
    pub manifest_hash: String,
    pub sha256: String,
    pub stored_size: u64,
    pub bytes: Vec<u8>,
}

/// Fetches, verifies, decompresses, magic-checks, and decodes a ChunkTech image from an
/// injectable `getTransaction` lookup.
pub fn fetch_chunk_art_with<F>(
    cid: &str,
    allowed_programs: &[String],
    get_tx: F,
) -> Result<DecodedArt, String>
where
    F: FnMut(&str) -> Result<Option<Value>, String>,
{
    let file = fetch_chunk_file_with(cid, allowed_programs, get_tx)?;
    if crate::artlist::looks_like_art_list(&file.bytes) {
        return Err("That cid:// is a list of pictures, not one picture.".to_owned());
    }
    let (detected_mime, width, height, rgba) = decode_image_rgba(&file.bytes)?;
    Ok(DecodedArt {
        cid: file.cid,
        manifest_hash: file.manifest_hash,
        mime: detected_mime.to_owned(),
        sha256: file.sha256,
        stored_size: file.stored_size,
        width,
        height,
        rgba,
    })
}

/// Fetches and verifies any ChunkTech file (picture or art list) from an injectable
/// `getTransaction` lookup: Merkle root, piece order and sizes, decompression caps, SHA-256.
pub fn fetch_chunk_file_with<F>(
    cid: &str,
    allowed_programs: &[String],
    mut get_tx: F,
) -> Result<ChunkFile, String>
where
    F: FnMut(&str) -> Result<Option<Value>, String>,
{
    let (manifest_hash, canonical_cid) = decode_cid(cid)?;
    let manifest_hex = hex::encode(manifest_hash);
    let manifest_tx = decode_rpc_tx_bytes(get_tx(&manifest_hex)?, &manifest_hex)?;
    let (program, manifest_msg) = parse_verified_public_tx(&manifest_tx, &manifest_hash)?;
    if !allowed_programs.is_empty() && !allowed_programs.iter().any(|p| p == &program) {
        return Err(format!(
            "Manifest was sent to an unrecognized program ({program}), not a ChunkTech program on this network."
        ));
    }
    let manifest = parse_chunk_manifest(&manifest_msg)?;

    let piece_size = manifest.piece_size as usize;
    let last_idx = (manifest.total - 1) as usize;
    let expected_last_len = usize::try_from(
        manifest.total_size - u64::from(manifest.total - 1) * u64::from(manifest.piece_size),
    )
    .map_err(|_| "Piece length overflow.".to_owned())?;

    let mut leaves = Vec::with_capacity(manifest.piece_txs.len());
    let mut stored = Vec::with_capacity(manifest.total_size as usize);

    for (i, piece_hash) in manifest.piece_txs.iter().enumerate() {
        let piece_hex = hex::encode(piece_hash);
        let piece_tx = decode_rpc_tx_bytes(get_tx(&piece_hex)?, &piece_hex)?;
        let (piece_prog, piece_msg) = parse_verified_public_tx(&piece_tx, piece_hash)?;
        if piece_prog != program {
            return Err(format!(
                "Piece {i} was sent to program {piece_prog}, not the manifest's program {program}."
            ));
        }
        let piece = parse_chunk_piece(&piece_msg)?;
        if piece.root != manifest.root {
            return Err(format!(
                "Piece {i} root does not match manifest Merkle root."
            ));
        }
        if piece.index != i as u32 || piece.total != manifest.total {
            return Err(format!(
                "Piece {i} is out of order or has mismatched total."
            ));
        }
        let expected_len = if i == last_idx {
            expected_last_len
        } else {
            piece_size
        };
        if piece.data.len() != expected_len {
            return Err(format!(
                "Piece {i} length ({}) does not match expected ({expected_len}).",
                piece.data.len()
            ));
        }
        leaves.push(leaf_hash(i as u32, &piece.data));
        stored.extend_from_slice(&piece.data);
        if stored.len() > MAX_STORED_BYTES {
            return Err("Art stored size exceeds the 4 MiB limit.".to_owned());
        }
    }

    let computed_root = merkle_root(&leaves)?;
    if computed_root != manifest.root {
        return Err("Art failed Merkle root verification.".to_owned());
    }
    if stored.len() as u64 != manifest.total_size {
        return Err("Reassembled art size does not match manifest total_size.".to_owned());
    }

    let original = match manifest.encoding {
        CHUNK_ENCODING_NONE => stored,
        CHUNK_ENCODING_ZSTD => {
            let cap = manifest.original_size.min(MAX_UNPACKED_BYTES as u64);
            zstd_decompress_capped(&stored, cap)?
        }
        other => return Err(format!("Unsupported ChunkTech encoding {other}.")),
    };
    if original.len() as u64 != manifest.original_size {
        return Err("Unpacked art size does not match manifest original_size.".to_owned());
    }

    let computed_sha: [u8; 32] = Sha256::digest(&original).into();
    if computed_sha != manifest.file_sha256 {
        return Err("Art failed SHA-256 verification.".to_owned());
    }
    let _ = manifest.mime;

    Ok(ChunkFile {
        cid: canonical_cid,
        manifest_hash: manifest_hex,
        sha256: hex::encode(computed_sha),
        stored_size: manifest.total_size,
        bytes: original,
    })
}

// ── NFT Definition URI lookup (chain-first, pinned fallback) ─────────────────

fn extract_actor_state(account: &Value, program_b58: &str) -> Option<Vec<u8>> {
    let states = account.get("data")?.get("actor_states")?;
    if let Some(map) = states.as_object() {
        let entry = map.get(program_b58)?;
        return parse_byte_value(entry);
    }
    if let Some(arr) = states.as_array() {
        let prog_bytes = bs58::decode(program_b58).into_vec().ok()?;
        for pair in arr {
            let Some(items) = pair.as_array() else {
                continue;
            };
            if items.len() != 2 {
                continue;
            }
            let key_matches = items[0].as_str().is_some_and(|s| s == program_b58)
                || parse_byte_value(&items[0]).is_some_and(|b| b == prog_bytes);
            if key_matches {
                return parse_byte_value(&items[1]);
            }
        }
    }
    None
}

fn parse_byte_value(v: &Value) -> Option<Vec<u8>> {
    if let Some(arr) = v.as_array() {
        let mut out = Vec::with_capacity(arr.len());
        for item in arr {
            let n = item.as_u64()?;
            if n > 255 {
                return None;
            }
            out.push(n as u8);
        }
        return Some(out);
    }
    if let Some(s) = v.as_str() {
        if let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(s) {
            return Some(raw);
        }
        if let Ok(raw) = hex::decode(s.trim_start_matches("0x")) {
            return Some(raw);
        }
    }
    None
}

fn decode_nft_definition_uri(bytes: &[u8]) -> Result<Option<String>, String> {
    if bytes.is_empty() {
        return Ok(None);
    }
    let mut pos = 0;
    let tag = read_slice(bytes, &mut pos, 1, "definition tag")?[0];
    if tag != 0 {
        return Err("Account state is not an NFT collection definition.".to_owned());
    }
    let name_len = read_u32(bytes, &mut pos, "name length")? as usize;
    if name_len > NFT_MAX_NAME_LEN {
        return Err("NFT definition name is too long.".to_owned());
    }
    let _name = std::str::from_utf8(read_slice(bytes, &mut pos, name_len, "name")?)
        .map_err(|_| "NFT definition name is not valid UTF-8.".to_owned())?;
    read_slice(bytes, &mut pos, 16, "printable_supply")?;
    let std_tag = read_slice(bytes, &mut pos, 1, "metadata standard")?[0];
    if std_tag != 0 && std_tag != 1 {
        return Err("Unknown NFT metadata standard.".to_owned());
    }
    let uri_len = read_u32(bytes, &mut pos, "uri length")? as usize;
    if uri_len > NFT_MAX_URI_LEN {
        return Err("NFT metadata uri is too long.".to_owned());
    }
    let uri = std::str::from_utf8(read_slice(bytes, &mut pos, uri_len, "uri")?)
        .map_err(|_| "NFT metadata uri is not valid UTF-8.".to_owned())?
        .trim()
        .to_owned();
    let creators_len = read_u32(bytes, &mut pos, "creators length")? as usize;
    if creators_len > NFT_MAX_CREATORS_LEN {
        return Err("NFT metadata creators is too long.".to_owned());
    }
    let _creators = std::str::from_utf8(read_slice(bytes, &mut pos, creators_len, "creators")?)
        .map_err(|_| "NFT metadata creators is not valid UTF-8.".to_owned())?;
    if pos != bytes.len() {
        return Err("NFT definition has trailing bytes.".to_owned());
    }
    Ok(Some(uri))
}

fn is_valid_b58_id(text: &str) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty()
        && bs58::decode(trimmed)
            .into_vec()
            .is_ok_and(|v| v.len() == 32)
}

fn resolve_collection_cid(cfg: &NetworkConfig) -> Result<ResolvedCid, String> {
    let fallback = cfg.art_cid.trim().to_owned();
    let nft_prog = cfg.nft_program.trim();
    let collection = cfg.collection.trim();
    if is_valid_b58_id(nft_prog) && is_valid_b58_id(collection) {
        let params = json!([{ "account_id": collection, "program_account_id": nft_prog }]);
        if let Ok(account) = rpc::raw_rpc_call(&cfg.rpc, "getAccountView", params) {
            if let Some(state) = extract_actor_state(&account, nft_prog) {
                if let Ok(Some(uri)) = decode_nft_definition_uri(&state) {
                    if !uri.is_empty() && decode_cid(&uri).is_ok() {
                        return Ok(ResolvedCid {
                            cid: uri,
                            source: "chain".to_owned(),
                            source_label: "Collection definition URI on chain".to_owned(),
                        });
                    }
                    if !fallback.is_empty() {
                        let reason = if uri.is_empty() {
                            "Pinned art CID (collection URI on chain is empty)"
                        } else {
                            "Pinned art CID (collection URI is not a ChunkTech CID)"
                        };
                        return Ok(ResolvedCid {
                            cid: fallback,
                            source: "pinned".to_owned(),
                            source_label: reason.to_owned(),
                        });
                    }
                }
            }
        }
    }
    if fallback.is_empty() {
        return Err("No ChunkTech art CID is configured for this collection.".to_owned());
    }
    Ok(ResolvedCid {
        cid: fallback,
        source: "pinned".to_owned(),
        source_label: "Pinned art CID".to_owned(),
    })
}

/// Loads (or serves from the session cache) the verified collection art scaled to at most `side`,
/// returning the JSON `value` object `{width, height, rgba_b64, cid, manifest_hash, mime, sha256, source, source_label}`.
pub fn load_art_pixels(
    cfg: &NetworkConfig,
    cache: &mut ArtCache,
    side_arg: &str,
) -> Result<Value, String> {
    let max_side = parse_side_arg(side_arg)?;
    let rpc_url = cfg.rpc.trim();
    if rpc_url.is_empty() {
        return Err("No sequencer RPC URL is configured.".to_owned());
    }

    let resolve_key = (
        rpc_url.to_owned(),
        cfg.nft_program.trim().to_owned(),
        cfg.collection.trim().to_owned(),
        cfg.art_cid.trim().to_owned(),
    );

    let resolved = if let Some(hit) = cache.resolved.get(&resolve_key) {
        hit.clone()
    } else {
        resolve_collection_cid(cfg)?
    };

    let (_, canonical_cid) = decode_cid(&resolved.cid)?;

    if let Some(encoded) = cache.encoded.get(&(canonical_cid.clone(), max_side)) {
        return Ok(encoded.clone());
    }

    let art = if let Some(hit) = cache.by_cid.get(&canonical_cid) {
        hit.clone()
    } else {
        let fetched = fetch_chunk_art_with(&resolved.cid, &cfg.chunk_programs, |hash_hex| {
            let reply = rpc::raw_rpc_call(rpc_url, "getTransaction", json!([hash_hex]))?;
            Ok(if reply.is_null() { None } else { Some(reply) })
        })?;
        if cache.by_cid.len() >= MAX_CACHE_ENTRIES {
            cache.clear();
        }
        cache.by_cid.insert(canonical_cid.clone(), fetched.clone());
        cache.resolved.insert(resolve_key, resolved.clone());
        fetched
    };

    let (width, height, scaled_rgba) =
        scale_nearest_fit(art.width, art.height, &art.rgba, max_side);
    let rgba_b64 = base64::engine::general_purpose::STANDARD.encode(&scaled_rgba);
    let value = json!({
        "width": width,
        "height": height,
        "rgba_b64": rgba_b64,
        "cid": art.cid,
        "manifest_hash": art.manifest_hash,
        "mime": art.mime,
        "sha256": art.sha256,
        "source": resolved.source,
        "source_label": resolved.source_label
    });
    if cache.encoded.len() >= MAX_CACHE_ENTRIES * 4 {
        cache.encoded.clear();
    }
    cache
        .encoded
        .insert((canonical_cid, max_side), value.clone());
    Ok(value)
}

/// Parses a `side` argument for collection pictures (`1..=512`, default the thumbnail side).
pub fn parse_collection_side_arg(side: &str) -> Result<u32, String> {
    let trimmed = side.trim();
    if trimmed.is_empty() {
        return Ok(COLLECTION_THUMB_SIDE);
    }
    let parsed: u32 = trimmed.parse().map_err(|_| {
        format!(
            "Invalid side parameter '{trimmed}': expected a positive integer (1..={COLLECTION_MAX_SIDE})."
        )
    })?;
    if parsed == 0 {
        return Err(format!(
            "Invalid side parameter '0': expected a positive integer (1..={COLLECTION_MAX_SIDE})."
        ));
    }
    Ok(parsed.min(COLLECTION_MAX_SIDE))
}

/// Which list picture a reply came from: (list CID, copy number, pictures in the list).
type ListPick = Option<(String, u64, usize)>;

fn rpc_get_tx(rpc_url: &str) -> impl FnMut(&str) -> Result<Option<Value>, String> + '_ {
    move |hash_hex| {
        let reply = rpc::raw_rpc_call(rpc_url, "getTransaction", json!([hash_hex]))?;
        Ok(if reply.is_null() { None } else { Some(reply) })
    }
}

fn reduce_for_collection(fetched: DecodedArt) -> (DecodedArt, u32, u32) {
    let (src_w, src_h) = (fetched.width, fetched.height);
    let (w, h, rgba) = scale_smooth_fit(src_w, src_h, &fetched.rgba, COLLECTION_MAX_SIDE);
    (
        DecodedArt {
            width: w,
            height: h,
            rgba,
            ..fetched
        },
        src_w,
        src_h,
    )
}

fn remember_collection_picture(
    cache: &mut ArtCache,
    canonical: &str,
    pic: &(DecodedArt, u32, u32),
) {
    if cache.collection.len() >= COLLECTION_CACHE_ENTRIES {
        cache.collection.clear();
        // A GIF's bytes go with its picture, so a cached picture never loses its animation.
        cache.gif_sources.retain(|k, _| k == canonical);
    }
    cache.collection.insert(canonical.to_owned(), pic.clone());
}

/// The picture a reference shows, reduced to [`COLLECTION_MAX_SIDE`]: a one-picture CID is that
/// picture; a per-copy list (artlist.rs) shows entry N of `cid://LIST#N`, or entry 1 (the cover)
/// without `#N`. A `#N` on a one-picture CID is ignored. `get_tx` reads a transaction.
pub fn collection_picture_with<F>(
    chunk_programs: &[String],
    cache: &mut ArtCache,
    cid_ref: &str,
    mut get_tx: F,
) -> Result<((DecodedArt, u32, u32), ListPick), String>
where
    F: FnMut(&str) -> Result<Option<Value>, String>,
{
    let (base, copy) = crate::artlist::split_copy_ref(cid_ref);
    let (_, canonical) = decode_cid(base)?;
    if let Some(hit) = cache.collection.get(&canonical) {
        return Ok((hit.clone(), None));
    }
    let entries = if let Some(e) = cache.lists.get(&canonical) {
        e.clone()
    } else {
        let file = fetch_chunk_file_with(base, chunk_programs, &mut get_tx)?;
        if !crate::artlist::looks_like_art_list(&file.bytes) {
            let pic = decode_collection_file(cache, file)?;
            remember_collection_picture(cache, &canonical, &pic);
            return Ok((pic, None));
        }
        let e = crate::artlist::parse_art_list(&file.bytes, None)?;
        if cache.lists.len() >= MAX_CACHE_ENTRIES {
            cache.lists.clear();
        }
        cache.lists.insert(canonical.clone(), e.clone());
        e
    };
    let entry = crate::artlist::pick_entry(&entries, copy)?.clone();
    let n = copy.unwrap_or(1);
    let (_, entry_canonical) = decode_cid(&entry)?;
    let pick = Some((canonical, n, entries.len()));
    if let Some(hit) = cache.collection.get(&entry_canonical) {
        return Ok((hit.clone(), pick));
    }
    let file = fetch_chunk_file_with(&entry, chunk_programs, get_tx)?;
    if crate::artlist::looks_like_art_list(&file.bytes) {
        return Err("That cid:// is a list of pictures, not one picture.".to_owned());
    }
    let pic = decode_collection_file(cache, file)?;
    remember_collection_picture(cache, &entry_canonical, &pic);
    Ok((pic, pick))
}

/// Decodes one verified picture file for the collection views, reduced to
/// [`COLLECTION_MAX_SIDE`], and keeps a GIF's bytes for animating.
fn decode_collection_file(
    cache: &mut ArtCache,
    file: ChunkFile,
) -> Result<(DecodedArt, u32, u32), String> {
    let (mime, width, height, rgba) = decode_image_rgba(&file.bytes)?;
    cache.remember_gif(&file.cid, mime, &file.bytes);
    Ok(reduce_for_collection(DecodedArt {
        cid: file.cid,
        manifest_hash: file.manifest_hash,
        mime: mime.to_owned(),
        sha256: file.sha256,
        stored_size: file.stored_size,
        width,
        height,
        rgba,
    }))
}

/// The animation of a kept GIF picture for a reply of at most `max_side`: the `anim` object and
/// the first frame (width, height, RGBA) at the atlas's frame size, or None for a still picture
/// or one over a cap (the reply then shows the still as before).
pub fn collection_animation(
    cache: &ArtCache,
    canonical: &str,
    max_side: u32,
) -> Option<(Value, (u32, u32, Vec<u8>))> {
    let bytes = cache.gif_source(canonical)?;
    let decoded = anim::decode_gif_animation(&bytes)?;
    let budget = if max_side > COLLECTION_THUMB_SIDE {
        anim::ATLAS_MAX_PIXELS
    } else {
        anim::ATLAS_MAX_PIXELS_THUMB
    };
    let atlas = anim::build_atlas(&decoded, max_side, budget)?;
    let value = anim::anim_value(&decoded, &atlas);
    Some((value, (atlas.frame_width, atlas.frame_height, atlas.first)))
}

/// Loads, verifies (ChunkTech Merkle + SHA-256 + image magic), and decodes any `cid://` image
/// as RGBA8 pixels smoothly scaled to at most `min(side, 512)`. The decoded picture is kept per
/// CID for the session, reduced to 512 px; thumbnail-size replies are kept too. A per-copy list
/// shows its entry N for `cid://LIST#N` (its cover, entry 1, without `#N`).
pub fn load_cid_pixels(
    cfg: &NetworkConfig,
    cache: &mut ArtCache,
    cid_raw: &str,
    side_arg: &str,
) -> Result<Value, String> {
    let max_side = parse_collection_side_arg(side_arg)?;
    let rpc_url = cfg.rpc.trim();
    if rpc_url.is_empty() {
        return Err("No sequencer RPC URL is configured.".to_owned());
    }
    if let Some((base, row)) = crate::parts::split_row_ref(cid_raw) {
        return match load_piece_pixels(cfg, cache, base, row, max_side) {
            // No parts: a list of pictures (row N is its picture N + 1), or one for all copies.
            Err(e) if e == crate::parts::NOT_PARTS => load_cid_pixels(
                cfg,
                cache,
                &format!("{base}#{}", u64::from(row) + 1),
                side_arg,
            ),
            other => other,
        };
    }
    let (base, copy) = crate::artlist::split_copy_ref(cid_raw);
    let (_, canonical_cid) = decode_cid(base)?;
    let ref_key = match copy {
        Some(n) => format!("{canonical_cid}#{n}"),
        None => canonical_cid,
    };

    if let Some(encoded) = cache.encoded.get(&(ref_key.clone(), max_side)) {
        return Ok(encoded.clone());
    }

    let ((art, source_width, source_height), pick) =
        collection_picture_with(&cfg.chunk_programs, cache, cid_raw, rpc_get_tx(rpc_url))?;
    Ok(cid_pixels_value(
        cache,
        ref_key,
        max_side,
        &art,
        (source_width, source_height),
        pick,
    ))
}

/// The name of a collection's row: from its parts, or its number where the file has none. None:
/// the file can't be read now. A file's parts are read once for as long as the app is open.
pub fn piece_name(cfg: &NetworkConfig, uri: &str, collection: &str, row: u32) -> Option<String> {
    type Known = Vec<(String, Option<std::sync::Arc<crate::parts::Kit>>)>;
    static KNOWN: std::sync::Mutex<Known> = std::sync::Mutex::new(Vec::new());
    let (_, canonical) = decode_cid(uri).ok()?;
    let known = || KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let name = |kit: &Option<std::sync::Arc<crate::parts::Kit>>| match kit {
        Some(kit) => kit.name(row),
        None => crate::parts::numbered(collection, row),
    };
    if let Some((_, kit)) = known().iter().find(|(c, _)| *c == canonical) {
        return Some(name(kit));
    }
    let file = fetch_chunk_file_with(uri, &cfg.chunk_programs, rpc_get_tx(cfg.rpc.trim())).ok()?;
    let kit = match crate::parts::Kit::read(&file.bytes) {
        Ok(kit) => Some(std::sync::Arc::new(kit)),
        Err(e) if e == crate::parts::NOT_PARTS => None,
        Err(_) => return None,
    };
    let found = name(&kit);
    let mut known = known();
    known.truncate(3);
    known.insert(0, (canonical, kit));
    Some(found)
}

/// The parts of a generative collection, read once while it is among the last two shown.
fn kit_of(
    cfg: &NetworkConfig,
    cache: &mut ArtCache,
    base: &str,
    canonical: String,
) -> Result<std::sync::Arc<(crate::parts::Kit, DecodedArt)>, String> {
    let held = cache.kits.iter().find(|(c, _)| *c == canonical);
    if let Some((_, kit)) = held {
        return Ok(kit.clone());
    }
    let file = fetch_chunk_file_with(base, &cfg.chunk_programs, rpc_get_tx(cfg.rpc.trim()))?;
    let kit = crate::parts::Kit::read(&file.bytes)?;
    let about = DecodedArt {
        cid: file.cid,
        manifest_hash: file.manifest_hash,
        mime: "image/png".to_owned(),
        sha256: file.sha256,
        stored_size: file.stored_size,
        width: kit.width,
        height: kit.height,
        rgba: Vec::new(),
    };
    let kit = std::sync::Arc::new((kit, about));
    // Two at most: each may be some MB of pixels.
    cache.kits.truncate(1);
    cache.kits.insert(0, (canonical, kit.clone()));
    Ok(kit)
}

/// A piece's whole picture (width, height, RGBA), and its name where the file has parts: row N of
/// them, else picture N + 1 of a list, else the one picture all copies have.
pub(crate) fn piece_rgba(
    cfg: &NetworkConfig,
    cache: &mut ArtCache,
    uri: &str,
    row: u32,
) -> Result<(u32, u32, Vec<u8>, Option<String>), String> {
    let (_, canonical) = decode_cid(uri)?;
    match kit_of(cfg, cache, uri, canonical) {
        Ok(kit) => {
            let (kit, _) = &*kit;
            return Ok((kit.width, kit.height, kit.draw(row)?, Some(kit.name(row))));
        }
        Err(e) if e == crate::parts::NOT_PARTS => {}
        Err(e) => return Err(e),
    }
    let mut get_tx = rpc_get_tx(cfg.rpc.trim());
    let mut file = fetch_chunk_file_with(uri, &cfg.chunk_programs, &mut get_tx)?;
    if crate::artlist::looks_like_art_list(&file.bytes) {
        let entries = crate::artlist::parse_art_list(&file.bytes, None)?;
        let entry = crate::artlist::pick_entry(&entries, Some(u64::from(row) + 1))?;
        file = fetch_chunk_file_with(entry, &cfg.chunk_programs, &mut get_tx)?;
    }
    let (_, width, height, rgba) = decode_image_rgba(&file.bytes)?;
    Ok((width, height, rgba, None))
}

/// `cid_pixels` for `cid://FILE#row=N`: one copy of a generative collection (parts.rs), with
/// `piece`, what it is and its traits.
fn load_piece_pixels(
    cfg: &NetworkConfig,
    cache: &mut ArtCache,
    base: &str,
    row: u32,
    max_side: u32,
) -> Result<Value, String> {
    let (_, canonical) = decode_cid(base)?;
    let ref_key = format!("{canonical}#row={row}");
    if let Some(encoded) = cache.encoded.get(&(ref_key.clone(), max_side)) {
        return Ok(encoded.clone());
    }
    let kit = kit_of(cfg, cache, base, canonical)?;
    let (kit, about) = &*kit;
    let piece = kit.piece(row)?;
    let art = DecodedArt {
        rgba: kit.draw(row)?,
        ..about.clone()
    };
    let size = (kit.width, kit.height);
    let mut value = cid_pixels_value(cache, ref_key.clone(), max_side, &art, size, None);
    value["piece"] = piece;
    if let Some(kept) = cache.encoded.get_mut(&(ref_key, max_side)) {
        *kept = value.clone();
    }
    Ok(value)
}

/// Builds (and, for thumbnail sides, keeps) the `cid_pixels` reply of a decoded collection
/// picture: the still smoothly scaled to `max_side`, or for an animated GIF (0.8.2) its `anim`
/// atlas and the first frame at the atlas's frame size, nearest-neighbour.
pub(crate) fn cid_pixels_value(
    cache: &mut ArtCache,
    ref_key: String,
    max_side: u32,
    art: &DecodedArt,
    (source_width, source_height): (u32, u32),
    pick: ListPick,
) -> Value {
    let animation = collection_animation(cache, &art.cid, max_side);
    let (width, height, scaled_rgba) = match &animation {
        Some((_, first)) => first.clone(),
        None => scale_smooth_fit(art.width, art.height, &art.rgba, max_side),
    };
    let rgba_b64 = base64::engine::general_purpose::STANDARD.encode(&scaled_rgba);
    let mut value = json!({
        "width": width,
        "height": height,
        "source_width": source_width,
        "source_height": source_height,
        "stored_size": art.stored_size,
        "rgba_b64": rgba_b64,
        "cid": art.cid,
        "uri": format!("cid://{}", art.cid),
        "manifest_hash": art.manifest_hash,
        "mime": art.mime,
        "sha256": art.sha256
    });
    if let (Some((list_cid, n, count)), Some(obj)) = (pick, value.as_object_mut()) {
        obj.insert(
            "list".to_owned(),
            json!({ "cid": list_cid, "copy": n, "count": count }),
        );
    }
    if let (Some((anim_json, _)), Some(obj)) = (animation, value.as_object_mut()) {
        obj.insert("anim".to_owned(), anim_json);
    }
    // Big-view replies (up to 512 px, ~1.4 MB of base64) are rebuilt from the reduced copy
    // instead of kept.
    if max_side > COLLECTION_THUMB_SIDE {
        return value;
    }
    if cache.encoded.len() >= MAX_CACHE_ENTRIES * 8 {
        cache.encoded.clear();
    }
    cache.encoded.insert((ref_key, max_side), value.clone());
    value
}

/// Verifies a pasted `cid://` on chain: a valid ChunkTech v1/v2 image with strict magic
/// (PNG/JPEG/GIF/WebP). A pasted picture is already stored, so the upload limits
/// ([`COLLECTION_MAX_STORED_BYTES`], [`COLLECTION_MAX_SOURCE_SIDE`]) do not apply; the fetch's own
/// caps ([`MAX_STORED_BYTES`], [`MAX_SOURCE_SIDE`]) do, as for every viewer. Returns preview
/// pixels (<= [`COLLECTION_THUMB_SIDE`], smoothly scaled) and the canonical `cid://...` URI.
/// Also takes an LNS name (`alice`, `@alice`, `lns:alice`): its `cid` text record is used, and the
/// reply says which name it came from (`"name"`).
pub fn verify_pasted_cid_on_chain(cfg: &NetworkConfig, cid_raw: &str) -> Result<Value, String> {
    let rpc_url = cfg.rpc.trim();
    if rpc_url.is_empty() {
        return Err("No sequencer RPC URL is configured.".to_owned());
    }
    let (cid_text, from_name) = match crate::lns::name_from_input(cid_raw) {
        Some(label) => {
            let value = crate::lns::forward_text(rpc_url, &cfg.lns_registry, &label, "cid")?
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
                .ok_or_else(|| format!("The LNS name {label} has no cid record."))?;
            (value, Some(label))
        }
        None => (cid_raw.trim().to_owned(), None),
    };
    let mut out = verify_pasted_cid_with(&cid_text, &cfg.chunk_programs, |hash_hex| {
        let reply = rpc::raw_rpc_call(rpc_url, "getTransaction", json!([hash_hex]))?;
        Ok(if reply.is_null() { None } else { Some(reply) })
    })
    .map_err(|e| match &from_name {
        Some(label) => format!("{label}'s cid record: {e}"),
        None => e,
    })?;
    if let (Some(label), Some(obj)) = (from_name, out.as_object_mut()) {
        obj.insert("name".to_owned(), json!(label));
    }
    Ok(out)
}

/// [`verify_pasted_cid_on_chain`] with the transaction fetch passed in (tests).
pub fn verify_pasted_cid_with<F>(
    cid_raw: &str,
    chunk_programs: &[String],
    fetch_tx: F,
) -> Result<Value, String>
where
    F: FnMut(&str) -> Result<Option<Value>, String>,
{
    let art = fetch_chunk_art_with(cid_raw, chunk_programs, fetch_tx)?;
    if art.width == 0 || art.height == 0 {
        return Err("That on-chain picture has no pixels.".to_owned());
    }
    let (width, height, scaled_rgba) =
        scale_smooth_fit(art.width, art.height, &art.rgba, COLLECTION_THUMB_SIDE);
    let rgba_b64 = base64::engine::general_purpose::STANDARD.encode(&scaled_rgba);
    Ok(json!({
        "cid": art.cid,
        "uri": format!("cid://{}", art.cid),
        "mime": art.mime,
        "stored_size": art.stored_size,
        "width": width,
        "height": height,
        "source_width": art.width,
        "source_height": art.height,
        "rgba_b64": rgba_b64
    }))
}

/// Decodes a local path or `file://` URL from a QML `FileDialog`.
pub fn decode_local_path(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Choose a picture file (PNG, JPEG, GIF, or WebP).".to_owned());
    }
    let path = if let Some(rest) = trimmed.strip_prefix("file://localhost/") {
        format!("/{}", percent_decode(rest))
    } else if let Some(rest) = trimmed.strip_prefix("file://") {
        percent_decode(rest)
    } else {
        trimmed.to_owned()
    };
    if !path.starts_with('/') {
        return Err("Give the picture's full path (starting with /).".to_owned());
    }
    if path.contains('\0') {
        return Err("The picture path contains an invalid character.".to_owned());
    }
    Ok(path)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex_str, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Validates a local picture file (magic bytes, <= [`COLLECTION_MAX_SOURCE_SIDE`] px a side) and
/// returns a smoothly scaled RGBA8 preview of at most `max_side` (<= [`COLLECTION_MAX_SIDE`]) px.
pub fn preview_local_picture(raw_path: &str, max_side: u32) -> Result<Value, String> {
    let path_str = decode_local_path(raw_path)?;
    let path = std::path::Path::new(&path_str);
    let meta = std::fs::metadata(path).map_err(|e| format!("Cannot read picture: {e}"))?;
    if !meta.is_file() {
        return Err("Choose an image file, not a folder or special file.".to_owned());
    }
    let size = meta.len();
    if size == 0 {
        return Err("That picture file is empty.".to_owned());
    }
    if size > 2 * 1024 * 1024 {
        return Err("That picture file is over 2 MiB; choose a smaller picture.".to_owned());
    }
    let filename = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "File name must be valid UTF-8.".to_owned())?
        .to_owned();
    if filename.len() > CHUNK_MAX_FILENAME || filename.chars().any(char::is_control) {
        return Err("File name is too long or contains control characters.".to_owned());
    }
    let data = std::fs::read(path).map_err(|e| format!("Cannot read picture: {e}"))?;
    // `decode_image_rgba` words this refusal for files read from the chain.
    if image_kind(&data).is_none() {
        return Err("That file is not a PNG, JPEG, GIF, or WebP picture.".to_owned());
    }
    let (mime, src_w, src_h, rgba) = decode_image_rgba(&data)?;
    if src_w == 0
        || src_h == 0
        || src_w > COLLECTION_MAX_SOURCE_SIDE
        || src_h > COLLECTION_MAX_SOURCE_SIDE
    {
        return Err(format!(
            "Picture dimensions ({src_w}x{src_h}) must be 1 to {COLLECTION_MAX_SOURCE_SIDE} pixels per side."
        ));
    }
    let clamped = max_side.clamp(1, COLLECTION_MAX_SIDE);
    let (width, height, scaled) = scale_smooth_fit(src_w, src_h, &rgba, clamped);
    let rgba_b64 = base64::engine::general_purpose::STANDARD.encode(&scaled);
    Ok(json!({
        "path": path_str,
        "filename": filename,
        "mime": mime,
        "size": size,
        "width": width,
        "height": height,
        "source_width": src_w,
        "source_height": src_h,
        "rgba_b64": rgba_b64
    }))
}
