//! One picture per copy (Pioneers 0.7.0): a collection's `uri` may point at a small text file on
//! ChunkTech, the **art list**, instead of at one picture:
//!
//! ```text
//! pioneers-art-list/v1
//! cid://zz…   <- copy #1 (also the collection's cover)
//! cid://zz…   <- copy #2
//! ```
//!
//! One `cid://` per line, in copy order, as many lines as the collection has copies. A `uri` that
//! is not an art list keeps the one-picture behaviour. A picture reference with a copy number is
//! written `cid://<list>#N` between the app and the core.

use crate::art::decode_cid;

pub const ART_LIST_MAGIC: &str = "pioneers-art-list/v1";
/// Pictures in one list. Collections allow 11,111 copies; per-copy pictures stop at 1,000 for now.
pub const MAX_ART_LIST_ENTRIES: usize = 1_000;
/// A list file's size cap: 1,000 lines of ~60 bytes fit with room to spare.
pub const MAX_ART_LIST_BYTES: usize = 128 * 1024;
/// Stored size cap for each picture of a per-copy collection.
pub const MAX_PER_COPY_PICTURE_STORED_BYTES: u64 = 256 * 1024;

/// True if `bytes` start like an art list (the magic line). Cheap: no full parse.
pub fn looks_like_art_list(bytes: &[u8]) -> bool {
    let magic = ART_LIST_MAGIC.as_bytes();
    bytes.len() > magic.len()
        && bytes.starts_with(magic)
        && matches!(bytes[magic.len()], b'\n' | b'\r')
}

/// Parses an art list into canonical `cid://…` entries. `expected` (the collection's copies)
/// must equal the number of entries when given. Accepts `\n` or `\r\n` line ends and one final
/// line end; refuses blank lines, a bad magic line, a bad cid, and lists over the caps.
pub fn parse_art_list(bytes: &[u8], expected: Option<u64>) -> Result<Vec<String>, String> {
    if bytes.len() > MAX_ART_LIST_BYTES {
        return Err(format!(
            "The picture list is {} bytes; the most is {MAX_ART_LIST_BYTES}.",
            bytes.len()
        ));
    }
    let text =
        std::str::from_utf8(bytes).map_err(|_| "The picture list is not text.".to_owned())?;
    let body = text
        .strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(text);
    let mut lines = body.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l));
    if lines.next() != Some(ART_LIST_MAGIC) {
        return Err(format!(
            "That is not a picture list (it must start with {ART_LIST_MAGIC})."
        ));
    }
    let mut out = Vec::new();
    for (i, line) in lines.enumerate() {
        let n = i + 1;
        if line.trim().is_empty() {
            return Err(format!("Line {n} of the picture list is empty."));
        }
        if out.len() >= MAX_ART_LIST_ENTRIES {
            return Err(format!(
                "The picture list has more than {MAX_ART_LIST_ENTRIES} pictures."
            ));
        }
        let (_, canonical) =
            decode_cid(line.trim()).map_err(|e| format!("Picture {n} in the list: {e}"))?;
        out.push(format!("cid://{canonical}"));
    }
    if out.is_empty() {
        return Err("The picture list has no pictures.".to_owned());
    }
    if let Some(want) = expected {
        if out.len() as u64 != want {
            return Err(format!(
                "The picture list has {} pictures but the collection has {want} copies.",
                out.len()
            ));
        }
    }
    Ok(out)
}

/// Builds the list file for `uris` (copy order). Each entry is checked and written canonically.
pub fn build_art_list(uris: &[String]) -> Result<String, String> {
    if uris.is_empty() {
        return Err("A picture list needs at least one picture.".to_owned());
    }
    if uris.len() > MAX_ART_LIST_ENTRIES {
        return Err(format!(
            "One picture per copy works for up to {MAX_ART_LIST_ENTRIES} copies."
        ));
    }
    let mut text = String::with_capacity(ART_LIST_MAGIC.len() + 1 + uris.len() * 64);
    text.push_str(ART_LIST_MAGIC);
    text.push('\n');
    for (i, u) in uris.iter().enumerate() {
        let (_, canonical) = decode_cid(u).map_err(|e| format!("Picture {}: {e}", i + 1))?;
        text.push_str("cid://");
        text.push_str(&canonical);
        text.push('\n');
    }
    if text.len() > MAX_ART_LIST_BYTES {
        return Err("The picture list would be too large.".to_owned());
    }
    Ok(text)
}

/// Splits `cid://X#N` into (`cid://X`, Some(N)). `#0` gives Some(0): a copy whose number isn't
/// known yet (a list shows no picture for it). No suffix, or one that isn't a whole number,
/// gives None.
pub fn split_copy_ref(raw: &str) -> (&str, Option<u64>) {
    let t = raw.trim();
    if let Some((base, num)) = t.rsplit_once('#') {
        return (base.trim(), num.trim().parse::<u64>().ok());
    }
    (t, None)
}

/// The entry for copy `copy` (1-based; None = the cover, line 1; 0 = number not known yet: none).
pub fn pick_entry(entries: &[String], copy: Option<u64>) -> Result<&String, String> {
    // Copy 0: the number isn't known yet. Never show copy #1's picture in its place.
    let n = match copy {
        None => 1,
        Some(0) => return Err("This copy's number isn't known yet.".to_owned()),
        Some(n) => n,
    };
    let idx = usize::try_from(n - 1).map_err(|_| "Copy number is too large.".to_owned())?;
    entries
        .get(idx)
        .ok_or_else(|| format!("The picture list has no picture for copy #{n}."))
}

/// Rough stored size of a list of `count` pictures (for the faucet's estimate before upload).
pub fn estimated_list_bytes(count: usize) -> u64 {
    (ART_LIST_MAGIC.len() as u64 + 1) + (count as u64) * 64
}
