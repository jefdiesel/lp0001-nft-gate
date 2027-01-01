// SPDX-License-Identifier: MIT OR Apache-2.0
//! Generative collections (core 0.10.0): one PNG, a cover with the parts and the table of copies
//! written inside (`nft-parts/v1`, made by nft-launcher's `lib/parts.mjs`). A copy is a row of the
//! table, and its picture is that row's parts, one over the other. `cid://FILE#row=N` is row N
//! (from 0). Drawn as nft-launcher draws it; `testdata/parts-v1.*` come from its own code.

use std::io::Read as _;

use base64::Engine as _;
use serde::Deserialize;
use serde_json::{json, Value};

const FORMAT: &str = "nft-parts/v1";
/// The chunk's keyword, then: compressed, deflate, no language, no translated keyword.
const HEAD: &[u8] = b"nft-parts\0\x01\0\0\0";
const MAX_JSON: u64 = 32 * 1024 * 1024;
const MAX_SIDE: u32 = 1_024;
const MAX_LAYERS: usize = 64;
const MAX_ROWS: usize = 1_000_000;
const MAX_TEXT: usize = 120;
/// All parts together, decoded.
const MAX_PIXELS: u64 = 48 * 1024 * 1024;

pub const NOT_PARTS: &str = "This picture has no parts in it.";
const BAD: &str = "The parts of this collection don't read.";

#[derive(Deserialize)]
struct RawLayer {
    name: String,
    values: Vec<String>,
    /// (value, the other trait it goes with or "", PNG in base64)
    pictures: Vec<(usize, String, String)>,
}

#[derive(Deserialize)]
struct RawKit {
    format: String,
    collection: String,
    width: u32,
    height: u32,
    layers: Vec<RawLayer>,
    rows: Vec<Vec<i32>>,
    #[serde(default)]
    names: Vec<String>,
}

#[derive(Debug)]
struct Layer {
    name: String,
    values: Vec<String>,
    pictures: Vec<(usize, String, Vec<u8>)>,
}

/// A collection's parts, its pictures decoded.
#[derive(Debug)]
pub struct Kit {
    collection: String,
    pub width: u32,
    pub height: u32,
    layers: Vec<Layer>,
    rows: Vec<Vec<i32>>,
    names: Vec<String>,
}

/// `cid://FILE#row=N` as (`cid://FILE`, N).
#[must_use]
pub fn split_row_ref(raw: &str) -> Option<(&str, u32)> {
    let (base, row) = raw.trim().rsplit_once("#row=")?;
    Some((base, row.parse().ok()?))
}

/// The text inside the PNG (None: it has none).
fn inside(png: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let mut at = 8;
    while let Some(head) = png.get(at..at + 8) {
        let len = u32::from_be_bytes(head[..4].try_into().expect("4")) as usize;
        let Some(data) = png.get(at + 8..at + 8 + len) else {
            return Ok(None);
        };
        if &head[4..] == b"iTXt" && data.starts_with(HEAD) {
            let mut out = Vec::new();
            flate2::read::ZlibDecoder::new(&data[HEAD.len()..])
                .take(MAX_JSON + 1)
                .read_to_end(&mut out)
                .map_err(|_| BAD.to_owned())?;
            if out.len() as u64 > MAX_JSON {
                return Err(BAD.to_owned());
            }
            return Ok(Some(out));
        }
        at += 12 + len;
    }
    Ok(None)
}

fn short(s: &str) -> bool {
    s.len() <= MAX_TEXT && !s.chars().any(char::is_control)
}

impl Kit {
    /// Reads and checks the parts inside a collection's file (already checked against its CID).
    pub fn read(png: &[u8]) -> Result<Self, String> {
        let text = inside(png)?.ok_or_else(|| NOT_PARTS.to_owned())?;
        let raw: RawKit = serde_json::from_slice(&text).map_err(|_| BAD.to_owned())?;
        let (w, h) = (raw.width, raw.height);
        let pictures: usize = raw.layers.iter().map(|l| l.pictures.len()).sum();
        let pixels = u64::from(w) * u64::from(h) * pictures as u64;
        let sizes = (1..=MAX_SIDE).contains(&w)
            && (1..=MAX_SIDE).contains(&h)
            && pixels <= MAX_PIXELS
            && (1..=MAX_LAYERS).contains(&raw.layers.len())
            && raw.rows.len() <= MAX_ROWS;
        let rows = raw.rows.iter().all(|row| {
            row.len() == raw.layers.len()
                && row
                    .iter()
                    .zip(&raw.layers)
                    .all(|(v, l)| *v == -1 || usize::try_from(*v).is_ok_and(|v| v < l.values.len()))
        });
        let texts = short(&raw.collection)
            && raw.names.iter().all(|n| short(n))
            && raw
                .layers
                .iter()
                .all(|l| short(&l.name) && l.values.iter().all(|v| short(v)));
        if raw.format != FORMAT || !sizes || !rows || !texts {
            return Err(BAD.to_owned());
        }
        let layers = raw
            .layers
            .into_iter()
            .map(|l| {
                let pictures = l
                    .pictures
                    .into_iter()
                    .map(|(value, when, b64)| {
                        let png = base64::engine::general_purpose::STANDARD
                            .decode(b64)
                            .map_err(|_| BAD.to_owned())?;
                        if crate::art::image_kind(&png) != Some("image/png") {
                            return Err(BAD.to_owned());
                        }
                        let (_, pw, ph, rgba) = crate::art::decode_image_rgba(&png)?;
                        if (pw, ph) != (w, h) {
                            return Err(BAD.to_owned());
                        }
                        Ok((value, when, rgba))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                Ok(Layer {
                    name: l.name,
                    values: l.values,
                    pictures,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Self {
            collection: raw.collection,
            width: w,
            height: h,
            layers,
            rows: raw.rows,
            names: raw.names,
        })
    }

    /// What every app calls a row: its own name, or "<collection> #<row + 1>".
    #[must_use]
    pub fn name(&self, row: u32) -> String {
        let own = self.names.get(row as usize).filter(|n| !n.is_empty());
        own.cloned()
            .unwrap_or_else(|| numbered(&self.collection, row))
    }

    /// (layer, value) of each trait a row has.
    fn traits(&self, row: u32) -> Result<Vec<(&str, &str)>, String> {
        let row = self
            .rows
            .get(row as usize)
            .ok_or_else(|| "This collection has no such piece.".to_owned())?;
        Ok(self
            .layers
            .iter()
            .zip(row)
            .filter_map(|(l, v)| {
                let value = l.values.get(usize::try_from(*v).ok()?)?;
                Some((l.name.as_str(), value.as_str()))
            })
            .collect())
    }

    /// A row's picture: width × height RGBA.
    pub fn draw(&self, row: u32) -> Result<Vec<u8>, String> {
        let traits = self.traits(row)?;
        let mut out = vec![0_u8; self.width as usize * self.height as usize * 4];
        for (layer, value) in self.layers.iter().zip(&self.rows[row as usize]) {
            let of_value = || {
                layer
                    .pictures
                    .iter()
                    .filter(|(v, _, _)| i32::try_from(*v) == Ok(*value))
            };
            // A picture made for another trait of this copy goes before the plain one.
            let special = of_value().find(|(_, when, _)| {
                !when.is_empty()
                    && traits
                        .iter()
                        .any(|(name, v)| *name != layer.name && v == when)
            });
            let plain = || of_value().filter(|(_, when, _)| when.is_empty()).last();
            if let Some((_, _, rgba)) = special.or_else(plain) {
                lay_over(&mut out, rgba);
            }
        }
        Ok(out)
    }

    /// What a row is: `{row, of, name, own_name, traits: [{name, value, share}]}`; share is "12 of 1,111".
    pub fn piece(&self, row: u32) -> Result<Value, String> {
        let traits: Vec<Value> = self
            .traits(row)?
            .into_iter()
            .map(|(name, value)| {
                let same = (0..self.rows.len())
                    .filter(|r| {
                        self.traits(*r as u32)
                            .is_ok_and(|t| t.contains(&(name, value)))
                    })
                    .count();
                let share = if self.rows.len() > 1 {
                    format!("{} of {}", grouped(same), grouped(self.rows.len()))
                } else {
                    String::new()
                };
                json!({ "name": name, "value": value, "share": share })
            })
            .collect();
        let own = self.names.get(row as usize).filter(|n| !n.is_empty());
        let name = self.name(row);
        Ok(
            json!({ "row": row, "name": name, "of": self.rows.len(), "own_name": own.is_some(), "traits": traits }),
        )
    }
}

/// A piece without a name of its own: "Skulls #128" for row 127.
#[must_use]
pub fn numbered(collection: &str, row: u32) -> String {
    format!("{collection} #{}", u64::from(row) + 1)
}

/// 1234567 as "1,234,567".
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Lays one picture over another, rounding as nft-launcher does.
fn lay_over(out: &mut [u8], top: &[u8]) {
    for (o, t) in out.chunks_exact_mut(4).zip(top.chunks_exact(4)) {
        let a = f64::from(t[3]);
        if t[3] == 0 {
            continue;
        }
        if t[3] == 255 || o[3] == 0 {
            o.copy_from_slice(t);
            continue;
        }
        let under = f64::from(o[3]) * (255.0 - a) / 255.0;
        let all = a + under;
        for k in 0..3 {
            o[k] = ((f64::from(t[k]) * a + f64::from(o[k]) * under) / all).round() as u8;
        }
        o[3] = all.round() as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest as _, Sha256};

    const FILE: &[u8] = include_bytes!("testdata/parts-v1.png");

    #[test]
    fn every_copy_is_drawn_as_the_launcher_draws_it() {
        let kit = Kit::read(FILE).unwrap();
        let wanted: Vec<Value> =
            serde_json::from_str(include_str!("testdata/parts-v1.json")).unwrap();
        for (n, w) in wanted.iter().enumerate() {
            let got = kit.draw(n as u32).unwrap();
            assert_eq!(hex::encode(Sha256::digest(&got)), w["sha256"], "row {n}");
            let piece = kit.piece(n as u32).unwrap();
            assert_eq!(
                (&piece["name"], &piece["traits"]),
                (&w["name"], &w["traits"])
            );
        }
        assert_eq!(wanted.len(), 5);
        assert!(kit.draw(5).is_err() && kit.piece(5).is_err());
        // The file is an ordinary picture too: its cover.
        assert!(crate::art::decode_image_rgba(FILE).is_ok());
    }

    #[test]
    fn a_file_that_is_cut_or_changed_never_panics() {
        for cut in 0..FILE.len() {
            let _ = Kit::read(&FILE[..cut]);
        }
        for at in 0..FILE.len() {
            let mut f = FILE.to_vec();
            f[at] ^= 0x41;
            if let Ok(kit) = Kit::read(&f) {
                let _ = kit.draw(0);
            }
        }
        let plain = include_bytes!("testdata/anim-0001-40.gif");
        assert_eq!(Kit::read(plain).unwrap_err(), NOT_PARTS);
    }

    #[test]
    fn a_row_is_named_in_the_address() {
        assert_eq!(split_row_ref("cid://abc#row=0"), Some(("cid://abc", 0)));
        assert_eq!(split_row_ref("cid://abc#7"), None);
        assert_eq!(split_row_ref("cid://abc#row=-1"), None);
        assert_eq!(split_row_ref("cid://abc"), None);
    }
}
