// SPDX-License-Identifier: MIT OR Apache-2.0
//! Offscreen Qt QML card renderer driver (`tools/cards/render.sh` + `Card.qml`).

use std::fs;
use std::path::Path;
use std::process::Command;

use serde::Serialize;

use crate::card::CardText;

/// PNG file magic header (`\x89PNG\r\n\x1a\n`).
const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

#[derive(Serialize)]
struct RenderPayload<'a> {
    #[serde(flatten)]
    card: &'a CardText,
    #[serde(rename = "artPath")]
    art_path: String,
    #[serde(rename = "outPath")]
    out_path: String,
}

/// Validates that `bytes` starts with the PNG signature and has at least an IHDR chunk.
pub fn validate_png_bytes(bytes: &[u8]) -> Result<(u32, u32), String> {
    if bytes.len() < 24 || &bytes[..8] != PNG_MAGIC || &bytes[12..16] != b"IHDR" {
        return Err("rendered output is not a valid PNG image".to_owned());
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if width == 0 || height == 0 {
        return Err("rendered PNG has zero dimensions".to_owned());
    }
    Ok((width, height))
}

/// Renders one card to `out_png` via `render_script` (`tools/cards/render.sh`) and returns the PNG bytes.
pub fn render_card_png(
    render_script: &Path,
    art_png: &Path,
    work_dir: &Path,
    card: &CardText,
    out_png: &Path,
) -> Result<Vec<u8>, String> {
    if !render_script.exists() {
        return Err(format!(
            "render script not found: {}",
            render_script.display()
        ));
    }
    if !art_png.exists() {
        return Err(format!(
            "Logos Pioneers art PNG not found: {}",
            art_png.display()
        ));
    }
    fs::create_dir_all(work_dir)
        .map_err(|e| format!("create work dir {}: {e}", work_dir.display()))?;
    if let Some(parent) = out_png.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("create png dir {}: {e}", parent.display()))?;
    }

    let abs_art = fs::canonicalize(art_png)
        .map_err(|e| format!("canonicalize {}: {e}", art_png.display()))?;
    let tmp_png = work_dir.join(format!("card-{}.{}.png", card.number, std::process::id()));
    let tmp_json = work_dir.join(format!("card-{}.{}.json", card.number, std::process::id()));
    let abs_work = fs::canonicalize(work_dir)
        .map_err(|e| format!("canonicalize {}: {e}", work_dir.display()))?;
    let abs_tmp_png = abs_work.join(
        tmp_png
            .file_name()
            .ok_or_else(|| "invalid temp png path".to_owned())?,
    );
    let abs_tmp_json = abs_work.join(
        tmp_json
            .file_name()
            .ok_or_else(|| "invalid temp json path".to_owned())?,
    );

    let payload = RenderPayload {
        card,
        art_path: abs_art.to_string_lossy().into_owned(),
        out_path: abs_tmp_png.to_string_lossy().into_owned(),
    };
    let json_bytes = serde_json::to_vec_pretty(&payload)
        .map_err(|e| format!("serialize render payload: {e}"))?;
    fs::write(&abs_tmp_json, &json_bytes)
        .map_err(|e| format!("write {}: {e}", abs_tmp_json.display()))?;

    let output = Command::new(render_script)
        .arg(&abs_tmp_json)
        .output()
        .map_err(|e| format!("spawn {}: {e}", render_script.display()));

    let _ = fs::remove_file(&abs_tmp_json);

    let output = match output {
        Ok(o) => o,
        Err(e) => {
            let _ = fs::remove_file(&abs_tmp_png);
            return Err(e);
        }
    };

    if !output.status.success() {
        let _ = fs::remove_file(&abs_tmp_png);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(format!(
            "Qt card render failed (exit {:?}): {}{}",
            output.status.code(),
            stderr.trim(),
            if stdout.trim().is_empty() {
                String::new()
            } else {
                format!(" | stdout: {}", stdout.trim())
            }
        ));
    }

    let png_bytes = fs::read(&abs_tmp_png).map_err(|e| {
        format!(
            "render succeeded but output PNG missing at {}: {e}",
            abs_tmp_png.display()
        )
    })?;
    let _ = fs::remove_file(&abs_tmp_png);

    let (w, h) = validate_png_bytes(&png_bytes)?;
    if w != 1200 || h != 630 {
        return Err(format!(
            "unexpected rendered PNG dimensions: {w}x{h} (expected 1200x630)"
        ));
    }

    crate::card::write_if_changed(out_png, &png_bytes)?;
    Ok(png_bytes)
}
