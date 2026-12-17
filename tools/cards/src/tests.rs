// SPDX-License-Identifier: MIT OR Apache-2.0
//! Unit tests for `pioneers-cards` (card text, UTF-8/CJK/emoji, hostile escaping,
//! first-line mark, balance guard, ChunkTech CID parsing, write-if-changed, and QML guard).

use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use crate::card::{
    build_card_text, escape_html, format_entry_number, render_card_html, render_index_html,
    sanitize_note, short_account, write_if_changed, PublishedCard, DEFAULT_FIRST_LINE,
    DEFAULT_FOOTER, MAX_NOTE_BYTES,
};
use crate::render::validate_png_bytes;
use crate::state::{CardsState, StoredCard};
use crate::store::{
    normalize_cid_uri, parse_balance_output, parse_chunk_put_cid, StoreError, MIN_WALLET_BALANCE,
};

const SAMPLE_ACTOR: &str = "22ueLGUvzMBkFiGR5efQKDxN9qYyouwZ6bu1PPsVtxBC";
const SAMPLE_CID: &str = "cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw";

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "pioneers-cards-test-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn card_text_empty_note_and_short_address() {
    let card = build_card_text(
        2,
        &format!("Public/{SAMPLE_ACTOR}"),
        None,
        None,
        21118,
        "",
        DEFAULT_FIRST_LINE,
        DEFAULT_FOOTER,
    );
    assert_eq!(card.number, 2);
    assert_eq!(card.number_text, "#0002");
    assert_eq!(card.actor, SAMPLE_ACTOR);
    assert_eq!(card.username, "");
    assert_eq!(card.lns_name, None);
    assert_eq!(card.display_name, "22ueLG…sVtxBC");
    assert_eq!(card.block, 21118);
    assert_eq!(card.block_text, "block 21118");
    assert_eq!(card.note, "");
    assert!(card.first_line);
    assert_eq!(card.first_line_label, "FIRST LINE");
    assert_eq!(card.footer, "Logos Pioneers · LEZ testnet");
}

#[test]
fn card_text_username_overrides_lns_and_first_line_boundary() {
    // Username wins over LNS reverse name.
    let c_user = build_card_text(
        1,
        SAMPLE_ACTOR,
        Some("pioneer-one"),
        Some("alice"),
        100,
        "hi",
        111,
        DEFAULT_FOOTER,
    );
    assert_eq!(c_user.username, "pioneer-one");
    assert_eq!(c_user.display_name, "pioneer-one");
    assert_eq!(c_user.lns_name.as_deref(), Some("alice"));
    assert!(c_user.first_line);
    assert_eq!(c_user.first_line_label, "FIRST LINE");

    // Without username, falls back to bare LNS name.
    let c111 = build_card_text(
        111,
        SAMPLE_ACTOR,
        None,
        Some("sub.alice"),
        200,
        "",
        111,
        DEFAULT_FOOTER,
    );
    assert_eq!(c111.number_text, "#0111");
    assert_eq!(c111.username, "");
    assert_eq!(c111.display_name, "sub.alice");
    assert!(c111.first_line);
    assert_eq!(c111.first_line_label, "FIRST LINE");

    let c112 = build_card_text(
        112,
        SAMPLE_ACTOR,
        None,
        Some("bob"),
        21118,
        "",
        111,
        DEFAULT_FOOTER,
    );
    assert_eq!(c112.number_text, "#0112");
    assert_eq!(c112.display_name, "bob");
    assert!(!c112.first_line);
    assert_eq!(c112.first_line_label, "");
}

#[test]
fn card_text_140_byte_emoji_and_cjk_boundary() {
    // Exact 140 bytes: 34 x 4-byte rocket emoji (136 B) + "星" (3 B) + "!" (1 B) = 140 B.
    let mut exact_140 = "🚀".repeat(34);
    exact_140.push('星');
    exact_140.push('!');
    assert_eq!(exact_140.len(), MAX_NOTE_BYTES);

    let card_exact = build_card_text(
        3,
        SAMPLE_ACTOR,
        None,
        None,
        500,
        &exact_140,
        111,
        DEFAULT_FOOTER,
    );
    assert_eq!(card_exact.note, exact_140);
    assert_eq!(card_exact.note.len(), 140);

    // Over 140 bytes with multi-byte CJK/emoji at boundary: must truncate cleanly on char boundary.
    let over = format!("{}日本語テスト🎉✨", "星".repeat(48)); // 48*3 = 144+ bytes
    assert!(over.len() > MAX_NOTE_BYTES);
    let sanitized = sanitize_note(&over);
    assert!(sanitized.len() <= MAX_NOTE_BYTES);
    // 140 / 3 = 46 CJK chars = 138 bytes (never splits a 3-byte char).
    assert_eq!(sanitized.len(), 138);
    assert_eq!(sanitized, "星".repeat(46));
}

#[test]
fn hostile_note_plain_text_and_escaped_in_html() {
    let hostile = "<script>alert(\"xss\")</script>\r\n'\"&<b>bold</b>\x00\x07\x1b[31m";
    let card_text = build_card_text(
        7,
        SAMPLE_ACTOR,
        None,
        None,
        999,
        hostile,
        111,
        DEFAULT_FOOTER,
    );

    // CardText stays plain text with \r\n normalized to \n and C0 controls stripped.
    assert_eq!(
        card_text.note,
        "<script>alert(\"xss\")</script>\n'\"&<b>bold</b>[31m"
    );
    assert!(!card_text.note.contains('\0'));
    assert!(!card_text.note.contains('\x1b'));

    let pub_card = PublishedCard {
        number: card_text.number,
        actor: card_text.actor.clone(),
        username: card_text.username.clone(),
        name: card_text.display_name.clone(),
        block: card_text.block,
        note: card_text.note.clone(),
        cid: SAMPLE_CID.to_owned(),
        png: "7/card.png".to_owned(),
    };

    let card_html = render_card_html(
        &pub_card,
        111,
        Some("https://pioneers.logos.co/"),
        DEFAULT_FOOTER,
    );
    // Zero raw <script> or <b> tags anywhere in HTML!
    assert!(!card_html.contains("<script"));
    assert!(!card_html.contains("<b>bold</b>"));
    // Properly escaped in body and OG/Twitter meta tags.
    assert!(card_html.contains("&lt;script&gt;alert(&quot;xss&quot;)&lt;/script&gt;"));
    assert!(card_html.contains("&#39;&quot;&amp;&lt;b&gt;bold&lt;/b&gt;"));
    // Required copy & OG/Twitter card tags.
    assert!(card_html.contains("name at the time of entry"));
    assert!(card_html.contains(SAMPLE_CID));
    assert!(card_html
        .contains("property=\"og:image\" content=\"https://pioneers.logos.co/7/card.png\""));
    assert!(card_html.contains("name=\"twitter:card\" content=\"summary_large_image\""));
    assert!(card_html
        .contains("name=\"twitter:image\" content=\"https://pioneers.logos.co/7/card.png\""));
    assert!(card_html.contains("FIRST LINE"));

    let index_html = render_index_html(&[pub_card], 1111, 111, DEFAULT_FOOTER);
    assert!(!index_html.contains("<script"));
    assert!(index_html.contains("&lt;script&gt;alert(&quot;xss&quot;)&lt;/script&gt;"));
    assert!(index_html.contains("href=\"./7/\""));
    assert!(index_html.contains("href=\"./cards.json\""));
}

#[test]
fn index_html_orders_newest_last_and_shows_first_line_divider() {
    let cards = vec![
        PublishedCard {
            number: 1,
            actor: SAMPLE_ACTOR.to_owned(),
            username: "alice".to_owned(),
            name: "alice".to_owned(),
            block: 100,
            note: "first".to_owned(),
            cid: SAMPLE_CID.to_owned(),
            png: "1/card.png".to_owned(),
        },
        PublishedCard {
            number: 111,
            actor: SAMPLE_ACTOR.to_owned(),
            username: String::new(),
            name: "bob".to_owned(),
            block: 200,
            note: String::new(),
            cid: SAMPLE_CID.to_owned(),
            png: "111/card.png".to_owned(),
        },
        PublishedCard {
            number: 112,
            actor: SAMPLE_ACTOR.to_owned(),
            username: String::new(),
            name: short_account(SAMPLE_ACTOR),
            block: 21118,
            note: "after the line".to_owned(),
            cid: SAMPLE_CID.to_owned(),
            png: "112/card.png".to_owned(),
        },
    ];

    let html = render_index_html(&cards, 1111, 111, DEFAULT_FOOTER);
    let pos_1 = html.find("href=\"./1/\"").expect("link #1");
    let pos_111 = html.find("href=\"./111/\"").expect("link #111");
    let pos_div = html.find("— the first 111 —").expect("first-line divider");
    let pos_112 = html.find("href=\"./112/\"").expect("link #112");
    assert!(pos_1 < pos_111 && pos_111 < pos_div && pos_div < pos_112);

    // Card #112 page must NOT show FIRST LINE badge.
    let page_112 = render_card_html(&cards[2], 111, None, DEFAULT_FOOTER);
    assert!(!page_112.contains("class=\"badge badge-first\""));
    assert!(!page_112.contains("FIRST LINE"));
    assert!(page_112.contains("property=\"og:image\" content=\"./card.png\""));
}

#[test]
fn write_if_changed_preserves_mtime_when_identical() {
    let dir = temp_test_dir("write-if-changed");
    let file = dir.join("nested").join("index.html");

    assert!(write_if_changed(&file, b"hello").unwrap());
    let mtime1 = fs::metadata(&file).unwrap().modified().unwrap();

    // Sleep slightly so any unwanted rewrite would visibly bump mtime.
    thread::sleep(Duration::from_millis(25));
    assert!(!write_if_changed(&file, b"hello").unwrap());
    let mtime2 = fs::metadata(&file).unwrap().modified().unwrap();
    assert_eq!(mtime1, mtime2);

    assert!(write_if_changed(&file, b"hello world").unwrap());
    assert_eq!(fs::read(&file).unwrap(), b"hello world");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn balance_parser_and_low_balance_guard() {
    let sample = "\
public accounts (seen on chain):
  Public/FirstAcct1111111111111111111111111111111  5000000
  Public/DefaultAcct22222222222222222222222222222  42500000  (default)
private accounts (only this wallet sees them):
  Private/PrivAcct3333333333333333333333333333333  10000000
private total: 10000000
";
    // Prefers (default) when requested_from is None.
    let (acct, bal) = parse_balance_output(sample, None).unwrap();
    assert_eq!(acct, "DefaultAcct22222222222222222222222222222");
    assert_eq!(bal, 42_500_000);
    assert!(bal >= MIN_WALLET_BALANCE);

    // Explicit --from picks the requested account (which is below 20M).
    let (acct2, bal2) = parse_balance_output(
        sample,
        Some("Public/FirstAcct1111111111111111111111111111111"),
    )
    .unwrap();
    assert_eq!(acct2, "FirstAcct1111111111111111111111111111111");
    assert_eq!(bal2, 5_000_000);
    assert!(bal2 < MIN_WALLET_BALANCE);

    let low = StoreError::LowBalance {
        account: acct2,
        balance: bal2,
        minimum: MIN_WALLET_BALANCE,
    };
    let msg = low.to_string();
    assert!(msg.contains("5,000,000"));
    assert!(msg.contains("20,000,000"));

    // Without (default), picks the highest-balance public account (e.g. funded /0 over empty root /).
    let no_default = "\
public accounts (seen on chain):
  Public/RootEmpty1111111111111111111111111111111  0
  Public/FundedChild22222222222222222222222222222  100000000
";
    let (best_acct, best_bal) = parse_balance_output(no_default, None).unwrap();
    assert_eq!(best_acct, "FundedChild22222222222222222222222222222");
    assert_eq!(best_bal, 100_000_000);

    // Unreadable balance is rejected.
    let unknown = "public accounts (seen on chain):\n  Public/Foo111111111111111111111111111111111  unknown  (default)\n";
    assert!(parse_balance_output(unknown, None).is_err());
}

#[test]
fn chunk_put_json_cid_parsing() {
    let stdout = r#"{"event":"piece","index":0,"total":1,"tx":"abcd","block":50}
{"event":"manifest","tx":"ef01","block":52,"resumed":false}
{"event":"done","cid":"zz3MgqSM4vX3EyFF5LsxrtXcTXiUGKcb6R8rq4yZJmBQWk6PiHmsk","fee":"791432"}
"#;
    assert_eq!(
        parse_chunk_put_cid(stdout).unwrap(),
        "cid://zz3MgqSM4vX3EyFF5LsxrtXcTXiUGKcb6R8rq4yZJmBQWk6PiHmsk"
    );
    assert_eq!(
        normalize_cid_uri("cid://zz3MgqSM4vX3EyFF5LsxrtXcTXiUGKcb6R8rq4yZJmBQWk6PiHmsk"),
        "cid://zz3MgqSM4vX3EyFF5LsxrtXcTXiUGKcb6R8rq4yZJmBQWk6PiHmsk"
    );
    assert!(parse_chunk_put_cid("{\"event\":\"piece\"}\n").is_err());
}

#[test]
fn state_tracks_missing_entries_and_partial_failures() {
    let dir = temp_test_dir("state");
    let path = dir.join(".cards-state.json");

    let mut st = CardsState::empty("RoomProg11111111111111111111111111111111111", 3, 111);
    st.entries.insert(
        1,
        StoredCard {
            number: 1,
            actor: SAMPLE_ACTOR.to_owned(),
            username: "alice".to_owned(),
            lns_name: Some("alice".to_owned()),
            name: "alice".to_owned(),
            block: 100,
            note: "hello".to_owned(),
            first_line: true,
            cid: SAMPLE_CID.to_owned(),
            png_sha256: "00".repeat(32),
        },
    );
    // Entry #2 failed on run 1, entry #3 succeeded.
    st.entries.insert(
        3,
        StoredCard {
            number: 3,
            actor: SAMPLE_ACTOR.to_owned(),
            username: String::new(),
            lns_name: None,
            name: short_account(SAMPLE_ACTOR),
            block: 120,
            note: String::new(),
            first_line: true,
            cid: SAMPLE_CID.to_owned(),
            png_sha256: "11".repeat(32),
        },
    );
    assert!(st.save(&path).unwrap());
    assert!(!st.save(&path).unwrap()); // unchanged second save

    let reloaded = CardsState::load(&path).unwrap().unwrap();
    assert_eq!(reloaded.missing_entries(3), vec![2]);
    let published = reloaded.published_cards();
    assert_eq!(published.len(), 2);
    assert_eq!(published[0].number, 1);
    assert_eq!(published[0].png, "1/card.png");
    assert_eq!(published[1].number, 3);
    assert_eq!(published[1].png, "3/card.png");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn qml_card_template_uses_only_plain_text_and_basic_qt_modules() {
    let qml_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Card.qml");
    let src = fs::read_to_string(&qml_path).expect("read Card.qml");

    // Must import ONLY QtQuick and QtQuick.Window (no QtQuick.Effects, Controls, Layouts, shaders).
    let imports: Vec<&str> = src
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("import "))
        .collect();
    assert_eq!(imports, vec!["import QtQuick", "import QtQuick.Window"]);
    assert!(!src.contains("ShaderEffect"));
    assert!(!src.contains("Text.RichText"));
    assert!(!src.contains("Text.StyledText"));
    assert!(!src.contains("Text.AutoText"));

    // Every `Text {` block in non-comment QML code must set `textFormat: Text.PlainText`.
    let code_lines: Vec<&str> = src
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with("//"))
        .collect();
    let text_blocks = code_lines.iter().filter(|l| **l == "Text {").count();
    let plain_formats = code_lines
        .iter()
        .filter(|l| **l == "textFormat: Text.PlainText")
        .count();
    assert!(
        text_blocks >= 8,
        "expected card Text elements, got {text_blocks}"
    );
    assert_eq!(
        text_blocks, plain_formats,
        "every Text block in Card.qml must set textFormat: Text.PlainText"
    );

    // Quick sanity check on helper formatting & PNG validation.
    assert_eq!(format_entry_number(1), "#0001");
    assert_eq!(format_entry_number(112), "#0112");
    assert_eq!(escape_html("<>&\"'"), "&lt;&gt;&amp;&quot;&#39;");
    assert!(validate_png_bytes(b"not a png").is_err());
}
