// SPDX-License-Identifier: MIT OR Apache-2.0
//! A claimed piece as a picture file (core 0.10.1, docs/DRAW-READ.md), for any app: its PNG, the
//! same written into Downloads, and a post for X opened in the person's browser. A Basecamp app
//! can do neither itself. Nothing here posts, signs or pays.

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::{json, Value};

use crate::art::{self, ArtCache};
use crate::collections;
use crate::config::NetworkConfig;
use crate::draws;
use crate::parts;

/// A piece is made at most this many pixels a side.
const SIDE: u32 = 1_024;
/// The longest text for X, in characters.
pub const MAX_TEXT: usize = 400;
const X_POST: &str = "https://x.com/intent/post?text=";
const BETWEEN_SHARES: Duration = Duration::from_secs(3);
const BETWEEN_SAVES: Duration = Duration::from_secs(1);
/// How long the system's "open" may take to say that it can't.
const OPENS_WITHIN: Duration = Duration::from_secs(3);

const BAD_ROW: &str = "The row is a whole number from 0.";
const NOT_CLAIMED: &str = "Nobody has claimed this piece yet.";
const NO_SUCH_PIECE: &str = "This collection has no such piece.";
const UNSUPPORTED: &str = "Logos Pioneers can't make a picture file of this collection yet.";
const NO_FOLDER: &str = "Your Downloads folder wasn't found.";
const NOT_ALLOWED: &str = "This computer doesn't let Basecamp write to your Downloads folder. You can allow it in the system's privacy settings.";
const NOT_WRITTEN: &str = "The picture couldn't be written to your Downloads folder.";
const TOO_MANY: &str = "Your Downloads folder has too many pictures with this name.";
const NO_BROWSER: &str = "Your browser couldn't be opened.";
const ONE_MOMENT: &str = "One moment, then press it again.";

/// Why it wasn't done: (state, words).
type Refused = (&'static str, String);

fn no(state: &'static str, words: &str) -> Refused {
    (state, words.to_owned())
}

fn answer(done: Result<Value, Refused>) -> Value {
    done.unwrap_or_else(|(state, error)| json!({ "ok": false, "state": state, "error": error }))
}

/// A row as text, from "0". Digits only: no sign, no spaces inside.
fn row_of(text: &str) -> Result<u32, Refused> {
    let t = text.trim();
    if t.is_empty() || !t.bytes().all(|b| b.is_ascii_digit()) {
        return Err(no("bad_request", BAD_ROW));
    }
    t.parse().map_err(|_| no("bad_request", BAD_ROW))
}

/// Where a claimed piece's picture is.
#[derive(Debug, PartialEq, Eq)]
struct Claimed {
    collection: String,
    uri: String,
}

/// The collection of a claimed row. Only what is on chain counts.
fn claimed(
    data_dir: &Path,
    cfg: &NetworkConfig,
    config: &str,
    row: u32,
) -> Result<Claimed, Refused> {
    let random = draws::piece_state(data_dir, cfg, config, row);
    let first = match random {
        Ok(draws::Piece::Claimed { name, uri }) => {
            return Ok(Claimed {
                collection: name,
                uri,
            })
        }
        Ok(draws::Piece::Unclaimed) => return Err(no("unclaimed", NOT_CLAIMED)),
        Ok(draws::Piece::None) => return Err(no("bad_request", NO_SUCH_PIECE)),
        Ok(draws::Piece::Later(state, words)) => return Err((state, words)),
        Err(e) => e,
    };
    // Not a random collection: one whose copies are numbered, row 0 its copy 1.
    let view = |a: &str, p: &str| collections::read_actor_state(&cfg.rpc, a, p);
    let Some(ms) = collections::edition_with(cfg, config, view).map_err(|e| ("failed", e))? else {
        return Err(if first == draws::NOT_FOUND || first == draws::OFF {
            no("unsupported", UNSUPPORTED)
        } else {
            ("bad_request", first)
        });
    };
    if u128::from(row) + 1 >= ms.supply {
        return Err(no("bad_request", NO_SUCH_PIECE));
    }
    if u64::from(row) >= ms.minted {
        return Err(no("unclaimed", NOT_CLAIMED));
    }
    Ok(Claimed {
        collection: ms.name,
        uri: ms.uri,
    })
}

/// A picture of at most [`SIDE`] a side: each pixel made the same whole number of pixels, or a
/// larger picture made smaller.
fn sized(width: u32, height: u32, rgba: &[u8]) -> (u32, u32, Vec<u8>) {
    let longest = width.max(height).max(1);
    if longest > SIDE {
        return art::scale_smooth_fit(width, height, rgba, SIDE);
    }
    let by = (SIDE / longest) as usize;
    let mut out = Vec::with_capacity(rgba.len() * by * by);
    for line in rgba.chunks_exact(width as usize * 4) {
        let wide: Vec<u8> = line.chunks_exact(4).flat_map(|p| p.repeat(by)).collect();
        for _ in 0..by {
            out.extend_from_slice(&wide);
        }
    }
    (width * by as u32, height * by as u32, out)
}

fn png_of(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, Refused> {
    let failed = |_| no("failed", "The picture couldn't be made.");
    let (w, h, pixels) = sized(width, height, rgba);
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::High);
    // Most lines are the line above: that leaves next to nothing to keep.
    encoder.set_filter(png::Filter::Up);
    let mut writer = encoder.write_header().map_err(failed)?;
    writer.write_image_data(&pixels).map_err(failed)?;
    writer.finish().map_err(failed)?;
    Ok(out)
}

/// (the PNG, the piece's name) of a claimed piece.
fn picture(
    data_dir: &Path,
    cfg: &NetworkConfig,
    cache: &mut ArtCache,
    config: &str,
    row: &str,
) -> Result<(Vec<u8>, String), Refused> {
    let row = row_of(row)?;
    let c = claimed(data_dir, cfg, config, row)?;
    if !c.uri.starts_with("cid://") {
        return Err(no("unsupported", UNSUPPORTED));
    }
    let (w, h, rgba, name) =
        art::piece_rgba(cfg, cache, &c.uri, row).map_err(|e| ("unreachable", e))?;
    let name = name.unwrap_or_else(|| parts::numbered(&c.collection, row));
    Ok((png_of(w, h, &rgba)?, name))
}

/// `piece_png(config, row)`.
pub fn piece_png(
    data_dir: &Path,
    cfg: &NetworkConfig,
    cache: &mut ArtCache,
    config: &str,
    row: &str,
) -> Value {
    answer(
        picture(data_dir, cfg, cache, config, row).map(|(png, name)| {
            json!({ "ok": true, "name": name, "bytes": png.len(),
            "png": base64::engine::general_purpose::STANDARD.encode(&png) })
        }),
    )
}

/// A name as a file name: letters and digits, the rest as single dashes ("Skulls #904" is
/// "Skulls-904"). The name is the collection maker's, so nothing else of it is used.
fn file_stem(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if out.chars().count() >= 50 {
            break;
        }
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() {
        "piece".to_owned()
    } else {
        out.to_owned()
    }
}

/// Writes `bytes` into `home`'s Downloads as a new file. A file that is there is never replaced;
/// the same picture under the same name is answered as it is.
fn save(home: &Path, name: &str, bytes: &[u8]) -> Result<Value, Refused> {
    let refused = |e: std::io::Error| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            no("refused", NOT_ALLOWED)
        } else {
            no("failed", NOT_WRITTEN)
        }
    };
    let folder = home.join("Downloads");
    std::fs::create_dir_all(&folder).map_err(refused)?;
    let stem = file_stem(name);
    for n in 1..1_000 {
        let file = if n == 1 {
            format!("{stem}.png")
        } else {
            format!("{stem}-{n}.png")
        };
        let path = folder.join(&file);
        let done = json!({ "ok": true, "file": file, "path": path.to_string_lossy() });
        let new = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path);
        match new {
            Ok(mut f) => {
                if let Err(e) = f.write_all(bytes) {
                    // Half a picture, made just now by this call.
                    drop(f);
                    let _ = std::fs::remove_file(&path);
                    return Err(refused(e));
                }
                return Ok(done);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let same = std::fs::metadata(&path)
                    .is_ok_and(|m| m.is_file() && m.len() == bytes.len() as u64)
                    && std::fs::read(&path).is_ok_and(|there| there == bytes);
                if same {
                    return Ok(done);
                }
            }
            Err(e) => return Err(refused(e)),
        }
    }
    Err(no("failed", TOO_MANY))
}

/// True when the last one was at least `between` ago; it counts from now then.
fn due(last: &Mutex<Option<Instant>>, between: Duration) -> bool {
    let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|t| t.elapsed() < between) {
        return false;
    }
    *last = Some(Instant::now());
    true
}

/// `piece_save(config, row)`.
pub fn piece_save(
    data_dir: &Path,
    cfg: &NetworkConfig,
    cache: &mut ArtCache,
    config: &str,
    row: &str,
) -> Value {
    static LAST: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    answer(
        picture(data_dir, cfg, cache, config, row).and_then(|(png, name)| {
            let home = crate::prover::prover_home(cfg).ok_or_else(|| no("failed", NO_FOLDER))?;
            if !due(LAST.get_or_init(Default::default), BETWEEN_SAVES) {
                return Err(no("busy", ONE_MOMENT));
            }
            save(&home, &name, &png)
        }),
    )
}

/// X's own page for writing a post, with `text` in it: the host and path are fixed, and every
/// byte of the text that isn't a letter, a digit or one of `-._~` is written as %XX.
fn x_address(text: &str) -> Result<String, Refused> {
    let text = text.trim();
    if text.is_empty() {
        return Err(no("bad_request", "There is no text to share."));
    }
    if text.chars().count() > MAX_TEXT {
        return Err(no("bad_request", "The text is longer than 400 characters."));
    }
    if text.chars().any(char::is_control) {
        return Err(no(
            "bad_request",
            "The text has characters that can't be shared.",
        ));
    }
    let mut out = X_POST.to_owned();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    Ok(out)
}

/// Gives `address` to `program` as its one argument: no shell reads it. An opener that is still
/// running after a while has the address (some stay as long as the browser does).
fn open(program: &str, address: &str) -> Result<(), Refused> {
    let mut child = Command::new(program)
        .arg(address)
        // A packaged Basecamp's own libraries break the system's programs on Linux.
        .env_remove("LD_LIBRARY_PATH")
        .env_remove("LD_PRELOAD")
        .env_remove("DYLD_INSERT_LIBRARIES")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| no("failed", NO_BROWSER))?;
    let until = Instant::now() + OPENS_WITHIN;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) | Err(_) => return Err(no("failed", NO_BROWSER)),
            Ok(None) if Instant::now() >= until => {
                std::thread::spawn(move || child.wait());
                return Ok(());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

fn share_with(
    text: &str,
    last: &Mutex<Option<Instant>>,
    opens: impl FnOnce(&str) -> Result<(), Refused>,
) -> Value {
    answer(x_address(text).and_then(|address| {
        if !due(last, BETWEEN_SHARES) {
            return Err(no("busy", ONE_MOMENT));
        }
        opens(&address).map(|()| json!({ "ok": true }))
    }))
}

/// `share_x(text)`: opens X's page with the text in it. The person posts it there, or doesn't.
pub fn share_x(text: &str) -> Value {
    static LAST: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    let program = if cfg!(target_os = "macos") {
        "/usr/bin/open"
    } else {
        "xdg-open"
    };
    share_with(text, LAST.get_or_init(Default::default), |a| {
        open(program, a)
    })
}

#[cfg(test)]
#[path = "pieces_tests.rs"]
mod tests;
