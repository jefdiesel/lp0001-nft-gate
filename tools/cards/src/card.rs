// SPDX-License-Identifier: MIT OR Apache-2.0
//! Pure card formatting, plain-text sanitization, HTML/JSON publishing, and write-if-changed helpers.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Maximum note length in UTF-8 bytes (matches `room_core::MAX_MESSAGE_BYTES`).
pub const MAX_NOTE_BYTES: usize = room_core::MAX_MESSAGE_BYTES;

/// Default footer shown on every rendered card and page.
pub const DEFAULT_FOOTER: &str = "Logos Pioneers · LEZ testnet";

/// Default first-line cutoff (`#1`–`#111` get the `"FIRST LINE"` mark).
pub const DEFAULT_FIRST_LINE: u64 = room_core::DEFAULT_FIRST_LINE;

/// Data prepared for rendering one Pioneer card (JSON payload passed to `Card.qml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardText {
    pub number: u64,
    #[serde(rename = "numberText")]
    pub number_text: String,
    pub actor: String,
    #[serde(default)]
    pub username: String,
    #[serde(rename = "lnsName")]
    pub lns_name: Option<String>,
    #[serde(rename = "displayName")]
    pub display_name: String,
    pub block: u64,
    #[serde(rename = "blockText")]
    pub block_text: String,
    pub note: String,
    #[serde(rename = "firstLine")]
    pub first_line: bool,
    #[serde(rename = "firstLineLabel")]
    pub first_line_label: String,
    pub footer: String,
}

/// Published card entry stored in `out/pioneers/cards.json` and rendered into HTML.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishedCard {
    pub number: u64,
    pub actor: String,
    pub username: String,
    pub name: String,
    pub block: u64,
    pub note: String,
    pub cid: String,
    pub png: String,
}

/// Strips a `Public/` or `Private/` prefix from an account identifier.
#[must_use]
pub fn strip_account_prefix(account: &str) -> &str {
    let trimmed = account.trim();
    trimmed
        .strip_prefix("Public/")
        .or_else(|| trimmed.strip_prefix("Private/"))
        .unwrap_or(trimmed)
}

/// Formats a bare base58 account ID as `XXXXXX…YYYYYY` (matching `pioneers_ui.mjs`).
#[must_use]
pub fn short_account(account: &str) -> String {
    let bare = strip_account_prefix(account);
    let chars: Vec<char> = bare.chars().collect();
    if chars.len() <= 14 {
        return bare.to_owned();
    }
    let head: String = chars[..6].iter().collect();
    let tail: String = chars[chars.len() - 6..].iter().collect();
    format!("{head}…{tail}")
}

/// Formats a Pioneer entry number with `#` and 4-digit zero padding (e.g. `#0001`, `#0112`, `#1111`).
#[must_use]
pub fn format_entry_number(number: u64) -> String {
    format!("#{number:04}")
}

/// Formats an unsigned integer with comma grouping (e.g. `1111` -> `"1,111"`).
#[must_use]
pub fn format_count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (idx, ch) in digits.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

/// Truncates `s` to at most `max_bytes` UTF-8 bytes without splitting a multi-byte character.
#[must_use]
pub fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Sanitizes an entry note as plain text (0..=140 UTF-8 bytes).
///
/// Preserves printable text (including HTML/script characters, quotes, emoji, CJK, and line breaks),
/// normalizes `\r\n`/`\r` to `\n`, turns tabs into single spaces, and drops non-newline control
/// characters so nothing can spoof markup or terminal control sequences.
#[must_use]
pub fn sanitize_note(raw: &str) -> String {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut clean = String::with_capacity(normalized.len().min(MAX_NOTE_BYTES));
    for ch in normalized.chars() {
        if ch == '\n' {
            clean.push('\n');
        } else if ch == '\t' {
            clean.push(' ');
        } else if !ch.is_control() {
            clean.push(ch);
        }
    }
    truncate_utf8_bytes(&clean, MAX_NOTE_BYTES).to_owned()
}

/// Sanitizes a bare LNS name as plain text (rejects empty/control-containing values).
#[must_use]
pub fn sanitize_bare_name(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim();
    if s.is_empty() || s.chars().any(char::is_control) {
        return None;
    }
    Some(s.to_owned())
}

/// Builds the plain-text card model for one room entry.
/// Display name priority: on-chain `username` (when set) -> bare LNS reverse name -> short address.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn build_card_text(
    number: u64,
    actor: &str,
    username: Option<&str>,
    lns_name: Option<&str>,
    block: u64,
    note: &str,
    first_line_cutoff: u64,
    footer: &str,
) -> CardText {
    let bare_actor = strip_account_prefix(actor).to_owned();
    let clean_username = sanitize_bare_name(username);
    let clean_lns = sanitize_bare_name(lns_name);
    let display_name = clean_username
        .clone()
        .or_else(|| clean_lns.clone())
        .unwrap_or_else(|| short_account(&bare_actor));
    let first_line = number >= 1 && number <= first_line_cutoff;
    let footer_text = if footer.trim().is_empty() {
        DEFAULT_FOOTER.to_owned()
    } else {
        footer.trim().to_owned()
    };
    CardText {
        number,
        number_text: format_entry_number(number),
        actor: bare_actor,
        username: clean_username.unwrap_or_default(),
        lns_name: clean_lns,
        display_name,
        block,
        block_text: format!("block {block}"),
        note: sanitize_note(note),
        first_line,
        first_line_label: if first_line {
            "FIRST LINE".to_owned()
        } else {
            String::new()
        },
        footer: footer_text,
    }
}

/// Escapes all HTML-significant characters so arbitrary text is always rendered as inert data.
#[must_use]
pub fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Normalizes an optional public base URL (no trailing slash).
#[must_use]
fn normalize_base_url(base_url: Option<&str>) -> Option<String> {
    let s = base_url?.trim().trim_end_matches('/');
    if s.is_empty() {
        None
    } else {
        Some(s.to_owned())
    }
}

/// Shared inline CSS matching Logos Pioneers' dark CRT room aesthetic (zero scripts, zero external assets).
const SHARED_CSS: &str = r#":root {
  --bg: #070c08;
  --panel: #0b140d;
  --panel-hi: #102816;
  --border: #1a4222;
  --border-hi: #39e75f;
  --green: #4af626;
  --ink: #d7ffdc;
  --note: #a8f7b0;
  --dim: #5da86a;
  --amber: #ffb84d;
  --amber-bg: #291d08;
  --mono: ui-monospace, "SFMono-Regular", Menlo, Monaco, Consolas, "Liberation Mono", monospace;
}
* { box-sizing: border-box; }
html, body {
  margin: 0;
  padding: 0;
  background-color: var(--bg);
  background-image:
    linear-gradient(180deg, rgba(74, 246, 38, 0.08) 0%, rgba(0, 0, 0, 0) 240px),
    repeating-linear-gradient(0deg, rgba(0, 0, 0, 0.16) 0px, rgba(0, 0, 0, 0.16) 1px, transparent 1px, transparent 4px);
  color: var(--ink);
  font-family: var(--mono);
  line-height: 1.5;
  min-height: 100vh;
}
a { color: var(--green); text-decoration: none; }
a:hover { text-decoration: underline; }
.wrap {
  max-width: 960px;
  margin: 0 auto;
  padding: 28px 20px 56px;
}
.topbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding-bottom: 14px;
  border-bottom: 1px solid var(--border);
  margin-bottom: 22px;
}
.title {
  margin: 0;
  font-size: 22px;
  color: var(--green);
  letter-spacing: 0.06em;
}
.subtitle {
  color: var(--dim);
  font-size: 13px;
  margin-top: 4px;
}
.badge {
  display: inline-block;
  padding: 3px 9px;
  border-radius: 3px;
  font-size: 12px;
  font-weight: 600;
  border: 1px solid #2a6e37;
  background: #0e2413;
  color: #9ef7a8;
  vertical-align: middle;
}
.badge-first {
  border-color: var(--border-hi);
  background: #123819;
  color: var(--green);
}
.badge-full {
  border-color: var(--amber);
  background: var(--amber-bg);
  color: var(--amber);
}
.list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.row {
  display: block;
  padding: 12px 14px;
  background: var(--panel);
  border: 1px solid #15361c;
  border-radius: 4px;
  color: var(--ink);
  transition: border-color 0.12s ease, background-color 0.12s ease;
}
.row:hover {
  text-decoration: none;
  border-color: var(--border-hi);
  background: var(--panel-hi);
}
.row-head {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 10px;
}
.num {
  color: var(--green);
  font-weight: 700;
}
.name {
  color: var(--ink);
  font-weight: 600;
}
.blk {
  color: var(--dim);
  font-size: 13px;
}
.cid-mini {
  margin-left: auto;
  color: var(--dim);
  font-size: 12px;
}
.row-note {
  margin: 6px 0 0;
  color: var(--note);
  white-space: pre-wrap;
  word-break: break-word;
}
.divider {
  display: flex;
  align-items: center;
  gap: 12px;
  margin: 10px 0;
  color: var(--amber);
  font-size: 13px;
  font-weight: 700;
  letter-spacing: 0.06em;
}
.divider::before, .divider::after {
  content: "";
  flex: 1;
  height: 1px;
  background: var(--amber);
}
.card-frame {
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 6px;
  padding: 12px;
  margin-bottom: 20px;
}
.card-frame img {
  display: block;
  width: 100%;
  height: auto;
  border-radius: 4px;
  border: 1px solid #15361c;
}
.facts {
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 6px;
  padding: 16px 18px;
}
.fact {
  display: grid;
  grid-template-columns: 150px 1fr;
  gap: 12px;
  padding: 8px 0;
  border-bottom: 1px solid #132e18;
}
.fact:last-child { border-bottom: none; }
.fact-k {
  color: var(--dim);
  font-size: 13px;
}
.fact-v {
  color: var(--ink);
  word-break: break-all;
}
.fact-note {
  color: var(--note);
  white-space: pre-wrap;
  word-break: break-word;
}
.hint {
  color: var(--dim);
  font-size: 12px;
  margin-top: 3px;
}
.empty {
  color: var(--dim);
  padding: 18px 0;
}
.footer {
  margin-top: 28px;
  padding-top: 14px;
  border-top: 1px solid var(--border);
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  gap: 10px;
  color: var(--dim);
  font-size: 12px;
}
@media (max-width: 640px) {
  .fact { grid-template-columns: 1fr; gap: 4px; }
  .cid-mini { margin-left: 0; }
}
"#;

/// Renders `out/pioneers/index.html` (the room, oldest first / newest last, each linking to its card page).
#[must_use]
pub fn render_index_html(
    cards: &[PublishedCard],
    cap: u64,
    first_line_cutoff: u64,
    footer: &str,
) -> String {
    let footer_text = if footer.trim().is_empty() {
        DEFAULT_FOOTER
    } else {
        footer.trim()
    };
    let total = cards.len() as u64;
    let is_full = cap > 0 && total >= cap;
    let badge_class = if is_full { "badge badge-full" } else { "badge" };
    let badge_text = if is_full {
        format!("FULL · {} / {}", format_count(total), format_count(cap))
    } else {
        format!("{} / {}", format_count(total), format_count(cap))
    };

    let mut rows = String::new();
    if cards.is_empty() {
        rows.push_str(
            "<p class=\"empty\">&gt; NO ENTRIES YET. STANDING BY FOR PIONEER #0001.</p>\n",
        );
    } else {
        for card in cards {
            let num_text = format_entry_number(card.number);
            let esc_name = escape_html(&card.name);
            let esc_cid_short = escape_html(&short_cid(&card.cid));
            let first_badge = if card.number >= 1 && card.number <= first_line_cutoff {
                " <span class=\"badge badge-first\">FIRST LINE</span>"
            } else {
                ""
            };
            rows.push_str(&format!(
                "<a class=\"row\" href=\"./{}/\">\n  <div class=\"row-head\"><span class=\"num\">{}</span><span class=\"name\">{}</span>{}<span class=\"blk\">block {}</span><span class=\"cid-mini\">{}</span></div>\n",
                card.number,
                escape_html(&num_text),
                esc_name,
                first_badge,
                card.block,
                esc_cid_short,
            ));
            if !card.note.is_empty() {
                rows.push_str(&format!(
                    "  <p class=\"row-note\">{}</p>\n",
                    escape_html(&card.note)
                ));
            }
            rows.push_str("</a>\n");

            if card.number == first_line_cutoff {
                rows.push_str(&format!(
                    "<div class=\"divider\">— the first {} —</div>\n",
                    first_line_cutoff
                ));
            }
        }
    }

    format!(
        "<!doctype html>\n\
<html lang=\"en\">\n\
<head>\n\
  <meta charset=\"utf-8\">\n\
  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
  <title>Logos Pioneers — The Room</title>\n\
  <meta name=\"description\" content=\"Logos Pioneers room entries and on-chain cards on LEZ testnet.\">\n\
  <style>\n{SHARED_CSS}  </style>\n\
</head>\n\
<body>\n\
  <main class=\"wrap\">\n\
    <header class=\"topbar\">\n\
      <div>\n\
        <h1 class=\"title\">&gt; THE ROOM</h1>\n\
        <div class=\"subtitle\">{} · oldest first, newest last</div>\n\
      </div>\n\
      <span class=\"{}\">{}</span>\n\
    </header>\n\
    <section class=\"list\" aria-label=\"Room entries\">\n\
{rows}    </section>\n\
    <footer class=\"footer\">\n\
      <span>{}</span>\n\
      <span><a href=\"./cards.json\">cards.json</a></span>\n\
    </footer>\n\
  </main>\n\
</body>\n\
</html>\n",
        escape_html(footer_text),
        badge_class,
        escape_html(&badge_text),
        escape_html(footer_text),
    )
}

/// Renders `out/pioneers/<number>/index.html` with Open Graph + Twitter card tags and escaped plain text.
#[must_use]
pub fn render_card_html(
    card: &PublishedCard,
    first_line_cutoff: u64,
    base_url: Option<&str>,
    footer: &str,
) -> String {
    let footer_text = if footer.trim().is_empty() {
        DEFAULT_FOOTER
    } else {
        footer.trim()
    };
    let num_text = format_entry_number(card.number);
    let title = format!("Logos Pioneer {num_text} — {}", card.name);
    let description = if card.note.is_empty() {
        format!(
            "Pioneer {num_text} · {} · block {} · {footer_text}",
            card.name, card.block
        )
    } else {
        // Collapse newlines for meta description while keeping full plain-text meaning.
        let single_line = card.note.replace('\n', " ");
        format!(
            "Pioneer {num_text} ({}, block {}): {single_line}",
            card.name, card.block
        )
    };
    let alt = format!(
        "Logos Pioneer {num_text} — {} (block {})",
        card.name, card.block
    );

    let norm_base = normalize_base_url(base_url);
    let image_url = match &norm_base {
        Some(b) => format!("{b}/{}/card.png", card.number),
        None => "./card.png".to_owned(),
    };
    let og_url_meta = match &norm_base {
        Some(b) => format!(
            "  <meta property=\"og:url\" content=\"{}/{}/\">\n",
            escape_html(b),
            card.number
        ),
        None => String::new(),
    };

    let is_first_line = card.number >= 1 && card.number <= first_line_cutoff;
    let first_badge = if is_first_line {
        " <span class=\"badge badge-first\">FIRST LINE</span>"
    } else {
        ""
    };

    let note_html = if card.note.is_empty() {
        "<span class=\"blk\">(no note)</span>".to_owned()
    } else {
        format!(
            "<span class=\"fact-note\">{}</span>",
            escape_html(&card.note)
        )
    };

    format!(
        "<!doctype html>\n\
<html lang=\"en\">\n\
<head>\n\
  <meta charset=\"utf-8\">\n\
  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
  <title>{} | Logos Pioneers</title>\n\
  <meta name=\"description\" content=\"{}\">\n\
  <meta property=\"og:type\" content=\"website\">\n\
  <meta property=\"og:title\" content=\"{}\">\n\
  <meta property=\"og:description\" content=\"{}\">\n\
{og_url_meta}  <meta property=\"og:image\" content=\"{}\">\n\
  <meta property=\"og:image:type\" content=\"image/png\">\n\
  <meta property=\"og:image:width\" content=\"1200\">\n\
  <meta property=\"og:image:height\" content=\"630\">\n\
  <meta property=\"og:image:alt\" content=\"{}\">\n\
  <meta name=\"twitter:card\" content=\"summary_large_image\">\n\
  <meta name=\"twitter:title\" content=\"{}\">\n\
  <meta name=\"twitter:description\" content=\"{}\">\n\
  <meta name=\"twitter:image\" content=\"{}\">\n\
  <style>\n{SHARED_CSS}  </style>\n\
</head>\n\
<body>\n\
  <main class=\"wrap\">\n\
    <header class=\"topbar\">\n\
      <div>\n\
        <h1 class=\"title\">&gt; PIONEER {}{}</h1>\n\
        <div class=\"subtitle\"><a href=\"../\">&larr; Back to the room</a></div>\n\
      </div>\n\
      <a class=\"badge\" href=\"./card.png\">card.png</a>\n\
    </header>\n\
    <div class=\"card-frame\">\n\
      <img src=\"./card.png\" width=\"1200\" height=\"630\" alt=\"{}\">\n\
    </div>\n\
    <section class=\"facts\" aria-label=\"Entry details\">\n\
      <div class=\"fact\">\n\
        <div class=\"fact-k\">Number</div>\n\
        <div class=\"fact-v\">{}</div>\n\
      </div>\n\
      <div class=\"fact\">\n\
        <div class=\"fact-k\">Name</div>\n\
        <div class=\"fact-v\">{}<div class=\"hint\">name at the time of entry</div></div>\n\
      </div>\n\
      <div class=\"fact\">\n\
        <div class=\"fact-k\">Account</div>\n\
        <div class=\"fact-v\">{}</div>\n\
      </div>\n\
      <div class=\"fact\">\n\
        <div class=\"fact-k\">Block</div>\n\
        <div class=\"fact-v\">block {}</div>\n\
      </div>\n\
      <div class=\"fact\">\n\
        <div class=\"fact-k\">Note</div>\n\
        <div class=\"fact-v\">{}</div>\n\
      </div>\n\
      <div class=\"fact\">\n\
        <div class=\"fact-k\">Stored on LEZ</div>\n\
        <div class=\"fact-v\">{}</div>\n\
      </div>\n\
    </section>\n\
    <footer class=\"footer\">\n\
      <span>{}</span>\n\
      <span><a href=\"../cards.json\">cards.json</a></span>\n\
    </footer>\n\
  </main>\n\
</body>\n\
</html>\n",
        escape_html(&title),
        escape_html(&description),
        escape_html(&title),
        escape_html(&description),
        escape_html(&image_url),
        escape_html(&alt),
        escape_html(&title),
        escape_html(&description),
        escape_html(&image_url),
        escape_html(&num_text),
        first_badge,
        escape_html(&alt),
        escape_html(&num_text),
        escape_html(&card.name),
        escape_html(&card.actor),
        card.block,
        note_html,
        escape_html(&card.cid),
        escape_html(footer_text),
    )
}

/// Shortens a `cid://...` string for compact display in the index row.
#[must_use]
pub fn short_cid(cid: &str) -> String {
    let trimmed = cid.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 24 {
        return trimmed.to_owned();
    }
    let head: String = chars[..14].iter().collect();
    let tail: String = chars[chars.len() - 6..].iter().collect();
    format!("{head}…{tail}")
}

/// Computes lowercase hex SHA-256 of `bytes`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Writes `bytes` to `path` only when the file does not exist or its bytes differ.
/// Returns `Ok(true)` if the file was written, `Ok(false)` if it was already identical.
pub fn write_if_changed(path: &Path, bytes: &[u8]) -> Result<bool, String> {
    if let Ok(existing) = fs::read(path) {
        if existing == bytes {
            return Ok(false);
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create dir {}: {e}", parent.display()))?;
    }
    let tmp_name = format!(
        ".{}.tmp.{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
        std::process::id()
    );
    let tmp_path = path.with_file_name(tmp_name);
    fs::write(&tmp_path, bytes).map_err(|e| format!("write temp {}: {e}", tmp_path.display()))?;
    fs::rename(&tmp_path, path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("rename {} -> {}: {e}", tmp_path.display(), path.display())
    })?;
    Ok(true)
}
