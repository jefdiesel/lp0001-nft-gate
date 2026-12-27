// SPDX-License-Identifier: MIT OR Apache-2.0
//! Game NFTs with labelled rows (0.9.0), first for Parallel Shelf darts: a Finisher collection
//! under mint v3 or v4, a games row's `finisher` object (what 0.9 claims into, while 0.8.x keeps
//! the plain fields), note v2 rows, the referee's copies list version 2, the block a copy was
//! printed in, `min_pioneers`, and a claim whose game NFT moved to a new collection. The darts
//! and "Darts test v4" bytes were read from the official 0.4.1 testnet on 2026-12-26.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::collections::{self, BlockReads, HeldCopyRecord, PrintBlock};
use crate::finisher::{self, FinisherGame, FinisherTarget};
use crate::finisher_tests::{
    call, chain_with_finisher, fixture, params, replay_text, save, saved, start_and_wait, temp_dir,
    v3_cfg, view_of, with_nft, Chain, CMP_REC_HEX, FIN_CONFIG, FIN_DEF, GAME, HOLD, MINT_V3,
    MINT_V4, NFT, REFEREE, REPLAY_CID, ROOT,
};
use crate::tests::spawn_http_server;

/// Parallel Shelf Darts, the collection 0.9 claims into (mint v4) and the one 0.8.x does (mint v3).
const DARTS_V4_CFG: &str = "6Xfx2wrjHuifg4vRS2komV6xos58voJrJZ6bqPDdeY3n";
const DARTS_V4_DEF: &str = "E1zTKGY4YAiyuKW5Ss33aXFRsGWm9sQdW6ZS5svfG3Wd";
const DARTS_V3_CFG: &str = "7MTJ6y94KtdcJF9JNz8m3KVs9e5Xt9Uvq8VNHHJmgheD";
const DARTS_V3_DEF: &str = "3SwtdkTy1PksGWhNGv9bS5nXiGZiHYopGgFJ9fL2EuK5";
const DARTS_V4_CFG_HEX: &str = "03182ab9e2c1cb22c4a818a835760dbf8d7492573874b37751e7f457853f4b300bd892091a9a071342b34a9431d3b08c7013cdc2c11f73923220ebca8fa330a95bc168e4a5d448bd1f9a4ca56b6cb61bb32167ca1da7f599692ee4a27020a78b56ec76c5d778dac870017feee4e3c38a037b6d2df2c33002ad0374ff0f07df262d00000000000000000000000000000000487568a4f427ac7fc52d775f984e315638cf381d8cf07edb67469b53c32ab49914000000506172616c6c656c205368656c662044617274733b0000006369643a2f2f7a7a334d6771534d3477684e467456314472745a5051734a6e726d626d4b7358737367524d55464a634543586252596b5956504d64a186010000000000000000000000000000000000000000000119a93817fa9ad190ca897fbbeb45c5c4d520a2e910c081ad0d7ae445b40a99cc9a000000466f7220726561646572732077686f20626561742042616769726120617420646172747320696e20506172616c6c656c205368656c662e204561636820636f7079206b65657073206974732073636f726520616e642064617274732e20546865792061726520636f756e7465642c20627574206e6f74207365656e3a20697420676f6573206f6e2074686520706c61796572277320776f72642e";
const DARTS_V4_DEF_HEX: &str = "0014000000506172616c6c656c205368656c66204461727473a1860100000000000000000000000000003b0000006369643a2f2f7a7a334d6771534d3477684e467456314472745a5051734a6e726d626d4b7358737367524d55464a634543586252596b5956504d642c00000035737243363242465447665166387739455a74794e323468344276347176386f78455574684473786568736e";
const DARTS_V3_CFG_HEX: &str = "03a01b0899136e5e03ddde5db91b3906bef4ac219714b195c3ffb9cfb299dfeccbc9b599c930c42d9139ee34eca40268b8c5180df38f8e7ae5c335a4f1885f1918245cf56b1eca311a1bedc1f79f3db7ec70d939513e7ce1d656cc72d18d582de0edb6172839e0d6bbdfd209b92fd45e9f9b7b944ba5fb4c77b57cb0c52a8cd51100000000000000000000000000000000487568a4f427ac7fc52d775f984e315638cf381d8cf07edb67469b53c32ab49914000000506172616c6c656c205368656c662044617274733b0000006369643a2f2f7a7a334d6771534d3477684e467456314472745a5051734a6e726d626d4b7358737367524d55464a634543586252596b5956504d64a186010000000000000000000000000003000000000000000119a93817fa9ad190ca897fbbeb45c5c4d520a2e910c081ad0d7ae445b40a99cc7a000000466f7220726561646572732077686f20626561742042616769726120617420646172747320696e20506172616c6c656c205368656c662e205468652064617274732061726520636f756e7465642c20627574206e6f74207365656e3a20697420676f6573206f6e2074686520706c61796572277320776f72642e";
const DARTS_V3_DEF_HEX: &str = "0014000000506172616c6c656c205368656c66204461727473a1860100000000000000000000000000003b0000006369643a2f2f7a7a334d6771534d3477684e467456314472745a5051734a6e726d626d4b7358737367524d55464a634543586252596b5956504d642c00000035737243363242465447665166387739455a74794e323468344276347176386f78455574684473786568736e";
/// "Darts test v4": a small mint v4 test collection whose copy #1 has the referee's rows note
/// (printed in block 31575; its holding was opened in block 31574).
const TEST_V4_CFG: &str = "Hw3jcmPnda9XgoE5U9f5PfYrXp55mLpJJ6t1xSeiVn2g";
const TEST_V4_DEF: &str = "5yZc3sy78HLWjTDnxzqJ7wYYy8ELWWpbpWztFSuaMphf";
const TEST_HOLD: &str = "iru9UFgRbr1GQkcouM2n2yowpj4rjssWu3FSjPoQSB9";
const TEST_REC: &str = "868UjvfHKfdw35LGah4TteffEBzNgCBb6k8ekHf7k56Z";
const TEST_V4_CFG_HEX: &str = "03ac364865ed9b06669ce45939520a7822e69bcab13a995bb8570e0eb015ec4a37c3a653c02451860a992bcad165a1fbc94020ed3af3ca4ff26e74a8bfe383a67349ec23898ea0a2788409a71384445eca1a9b64c4f00b930f4353f83bb1fca9c208a03b994ef89b2b31e9a402162c3ce316da1bf741c8e295c7a6d71d0618455700000000000000000000000000000000487568a4f427ac7fc52d775f984e315638cf381d8cf07edb67469b53c32ab4990d000000446172747320746573742076343b0000006369643a2f2f7a7a334d6771534d3477684e467456314472745a5051734a6e726d626d4b7358737367524d55464a634543586252596b5956504d6415000000000000000000000000000000010000000000000001487568a4f427ac7fc52d775f984e315638cf381d8cf07edb67469b53c32ab49931000000412074657374206f6620506172616c6c656c205368656c662044617274732e204e6f7420666f7220636c61696d696e672e";
const TEST_V4_DEF_HEX: &str = "000d0000004461727473207465737420763415000000000000000000000000000000003b0000006369643a2f2f7a7a334d6771534d3477684e467456314472745a5051734a6e726d626d4b7358737367524d55464a634543586252596b5956504d642c00000035737243363242465447665166387739455a74794e323468344276347176386f78455574684473786568736e";
const TEST_HOLD_HEX: &str = "0249ec23898ea0a2788409a71384445eca1a9b64c4f00b930f4353f83bb1fca9c201";
const TEST_REC_HEX: &str = "02fb93725c9d63892ad95b6dce869b0a249eafd49420ca4e1bae57bc5793f7db850ab93bf67cfaebe4449610280ab7d04918e44aad9b5a68ef90282c519b8760080100000000000000d30000007b2276223a322c2267616d65223a227368656c666461727473222c22726f7773223a5b5b2247616d65222c22353031225d2c5b2253636f7265222c2235303120746f20313536225d2c5b224461727473222c2239225d5d2c2266726f6d223a3530312c226461727473223a392c2273636f7265223a3530312c226261676972615f73636f7265223a3135362c227265706c6179223a226369643a2f2f7a7a334d6771534d347741437656343541534a383754686572566b436b587351634d474e5546485152467a31417977666644485136227d";
/// That copy's note, byte for byte (the referee's darts_note).
const LIVE_NOTE: &str = r#"{"v":2,"game":"shelfdarts","rows":[["Game","501"],["Score","501 to 156"],["Darts","9"]],"from":501,"darts":9,"score":501,"bagira_score":156,"replay":"cid://zz3MgqSM4wACvV45ASJ87TherVkCkXsQcMGNUFHQRFz1AywffDHQ6"}"#;

fn pair(l: &str, v: &str) -> (String, String) {
    (l.to_owned(), v.to_owned())
}

fn live_rows() -> Vec<(String, String)> {
    vec![
        pair("Game", "501"),
        pair("Score", "501 to 156"),
        pair("Darts", "9"),
    ]
}

/// A made-up account id.
fn fake(n: u8) -> String {
    bs58::encode([n; 32]).into_string()
}

fn map_view(
    m: &HashMap<(String, String), Vec<u8>>,
) -> impl FnMut(&str, &str) -> Result<Option<Vec<u8>>, String> + '_ {
    move |a: &str, p: &str| Ok(m.get(&(a.to_owned(), p.to_owned())).cloned())
}

fn live_map() -> HashMap<(String, String), Vec<u8>> {
    let mut m = HashMap::new();
    for (a, p, h) in [
        (DARTS_V4_CFG, MINT_V4, DARTS_V4_CFG_HEX),
        (DARTS_V4_DEF, NFT, DARTS_V4_DEF_HEX),
        (DARTS_V3_CFG, MINT_V3, DARTS_V3_CFG_HEX),
        (DARTS_V3_DEF, NFT, DARTS_V3_DEF_HEX),
        (TEST_V4_CFG, MINT_V4, TEST_V4_CFG_HEX),
        (TEST_V4_DEF, NFT, TEST_V4_DEF_HEX),
        (TEST_HOLD, NFT, TEST_HOLD_HEX),
        (TEST_REC, MINT_V4, TEST_REC_HEX),
    ] {
        m.insert((a.to_owned(), p.to_owned()), hex::decode(h).unwrap());
    }
    m
}

fn v4_net() -> crate::config::NetworkConfig {
    let mut cfg = v3_cfg("http://127.0.0.1:9", "");
    cfg.mint_program_v4 = MINT_V4.to_owned();
    cfg
}

/// The darts row as the referee lists it (plain fields: the v3 pair), with `finisher` if given.
fn darts_game(target: Option<(&str, &str)>) -> FinisherGame {
    FinisherGame {
        game_id: "5f0c2a9e7d3b4e61a8c4f2d19b6e0a37".to_owned(),
        name: "shelfdarts".to_owned(),
        title: "Parallel Shelf Darts".to_owned(),
        roots: vec![ROOT.to_owned()],
        collection: DARTS_V3_DEF.to_owned(),
        config: DARTS_V3_CFG.to_owned(),
        minted: 3,
        completion: None,
        finisher: target.map(|(collection, config)| FinisherTarget {
            collection: collection.to_owned(),
            config: config.to_owned(),
        }),
        min_pioneers: String::new(),
    }
}

fn note_bytes(rows: Value) -> Vec<u8> {
    json!({ "v": 2, "game": "shelfdarts", "rows": rows })
        .to_string()
        .into_bytes()
}

// ── Note v2 rows ─────────────────────────────────────────────────────────────

#[test]
fn the_live_darts_copy_reads_as_its_three_rows() {
    assert_eq!(
        collections::parse_note_rows(LIVE_NOTE.as_bytes()),
        live_rows()
    );
    assert!(
        collections::parse_completion_note(LIVE_NOTE.as_bytes()).is_none(),
        "a v2 note is no Completion note"
    );
    // The live copy record under mint v4: copy #1, and its note as written.
    assert_eq!(
        collections::copy_pda(MINT_V4, TEST_V4_CFG, TEST_HOLD).unwrap(),
        TEST_REC
    );
    let m = live_map();
    let (number, note) =
        collections::read_copy_record_with(MINT_V4, TEST_V4_CFG, TEST_HOLD, map_view(&m)).unwrap();
    assert_eq!(number, 1);
    assert_eq!(note, LIVE_NOTE.as_bytes());
    // As a held copy: its rows, no Completion note, and the rows in the held view.
    let rec = HeldCopyRecord {
        config: TEST_V4_CFG.to_owned(),
        definition: TEST_V4_DEF.to_owned(),
        name: "Darts test v4".to_owned(),
        holding: TEST_HOLD.to_owned(),
        copy_number: 1,
        block: 31575,
        mint_program: MINT_V4.to_owned(),
        records_copies: true,
        note_hex: hex::encode(&note),
        note_read: true,
        ..Default::default()
    };
    assert_eq!(rec.note_rows(), live_rows());
    assert!(rec.completion_note().is_none());
    let shown = collections::verify_held_copies_with(NFT, &[rec], map_view(&m));
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0]["verified_on_chain"], true, "{}", shown[0]);
    assert_eq!(
        shown[0]["rows"],
        json!([["Game", "501"], ["Score", "501 to 156"], ["Darts", "9"]])
    );
    assert_eq!(shown[0]["block"], 31575);
    assert!(shown[0]["completion"].is_null());
}

#[test]
fn note_rows_keep_six_good_rows_and_drop_each_bad_one() {
    let rows = |v: Value| collections::parse_note_rows(&note_bytes(v));
    // At most six: the first six that read.
    let eight: Vec<Value> = (1..=8)
        .map(|n| json!([format!("L{n}"), format!("{n}")]))
        .collect();
    let got = rows(json!(eight));
    assert_eq!(got.len(), collections::NOTE_MAX_ROWS);
    assert_eq!(got[5], pair("L6", "6"));
    // Labels of 1 to 24 characters, values of 1 to 48, counted as characters after cleaning.
    let ok_label = "é".repeat(24);
    let ok_value = "😀".repeat(48);
    assert_eq!(
        rows(json!([[ok_label, ok_value]])),
        vec![pair(&"é".repeat(24), &"😀".repeat(48))]
    );
    assert!(rows(json!([["L".repeat(25), "1"]])).is_empty(), "never cut");
    assert!(rows(json!([["Score", "9".repeat(49)]])).is_empty());
    assert!(rows(json!([["", "1"]])).is_empty());
    assert!(rows(json!([["   ", "1"]])).is_empty());
    assert!(rows(json!([["Darts", " \t "]])).is_empty());
    // Direction and control characters are taken out before the length is counted.
    assert_eq!(
        rows(json!([
            ["Sc\u{202E}ore", "501\u{2066} to 156"],
            ["Da\u{7}rts", "\n9\t"]
        ])),
        vec![pair("Score", "501 to 156"), pair("Darts", "9")]
    );
    assert!(rows(json!([["\u{202E}\u{2066}\u{200F}", "1"]])).is_empty());
    let padded = format!("{}{}", "L".repeat(24), "\u{202E}".repeat(10));
    assert_eq!(
        rows(json!([[padded, "1"]])),
        vec![pair(&"L".repeat(24), "1")]
    );
    // Each bad row on its own: the good ones stay, in order.
    let mixed = json!([
        ["Game", "501"],
        ["Darts", 9],
        ["a", "b", "c"],
        ["only"],
        { "label": "x", "value": "y" },
        null,
        [null, "1"],
        ["Score", "501 to 156"]
    ]);
    assert_eq!(
        rows(mixed),
        vec![pair("Game", "501"), pair("Score", "501 to 156")]
    );
    // Six bad rows then good ones: the good ones count (the limit is on rows that read).
    let mut late: Vec<Value> = (0..6).map(|_| json!(["", ""])).collect();
    late.push(json!(["Game", "301"]));
    assert_eq!(rows(json!(late)), vec![pair("Game", "301")]);
    // No row that reads, or no v2 note: no rows.
    assert!(rows(json!([["", ""]])).is_empty());
    assert!(rows(json!("Game 501")).is_empty());
    assert!(rows(json!({})).is_empty());
    let parse = collections::parse_note_rows;
    assert!(parse(br#"{"v":1,"rows":[["Game","501"]]}"#).is_empty());
    assert!(parse(br#"{"v":"2","rows":[["Game","501"]]}"#).is_empty());
    assert!(parse(br#"{"rows":[["Game","501"]]}"#).is_empty());
    assert!(parse(b"not json").is_empty());
    assert!(parse(b"").is_empty());
    assert!(parse(&[0xff, 0xfe, b'{']).is_empty());
    let mut long = note_bytes(json!([["Game", "501"]]));
    long.truncate(long.len() - 1);
    long.extend_from_slice(format!(r#","pad":"{}"}}"#, "x".repeat(1024)).as_bytes());
    assert!(long.len() > collections::MAX_COPY_NOTE_BYTES);
    assert!(parse(&long).is_empty(), "over 1,024 bytes");
}

#[test]
fn a_v1_completion_note_reads_as_before_and_has_no_rows() {
    let live = hex::decode(CMP_REC_HEX).unwrap();
    let note = &live[77..];
    assert!(collections::parse_completion_note(note).is_some());
    assert!(collections::parse_note_rows(note).is_empty());
    let rec = HeldCopyRecord {
        note_hex: hex::encode(note),
        note_read: true,
        holding: fake(1),
        ..Default::default()
    };
    assert!(rec.completion_note().is_some());
    assert!(rec.note_rows().is_empty());
    let shown =
        collections::verify_held_copies_with(NFT, &[rec], |_: &str, _: &str| Err("x".to_owned()));
    assert!(shown[0].get("rows").is_none(), "no rows key: {}", shown[0]);
    assert_eq!(shown[0]["completion"]["character"], "Elf");
}

// ── A Finisher collection under mint v3 or v4, and the row's `finisher` object ──

#[test]
fn a_finisher_collection_verifies_under_mint_v3_or_v4() {
    let cfg = v4_net();
    let m = live_map();
    // The plain pair: darts' mint v3 collection, as 0.8.x claims it.
    let old =
        collections::verify_finisher_game_with(&cfg, &darts_game(None), map_view(&m)).unwrap();
    assert_eq!(
        (old.config.as_str(), old.mint_program.as_str()),
        (DARTS_V3_CFG, MINT_V3)
    );
    let info = old.finisher.clone().unwrap();
    assert!(!info.noted && !info.completion && !info.earlier);
    // A plain pair under mint v4 verifies too, its copies noted.
    let mut v4_plain = darts_game(None);
    v4_plain.collection = DARTS_V4_DEF.to_owned();
    v4_plain.config = DARTS_V4_CFG.to_owned();
    let col = collections::verify_finisher_game_with(&cfg, &v4_plain, map_view(&m)).unwrap();
    assert_eq!(
        (col.config.as_str(), col.mint_program.as_str()),
        (DARTS_V4_CFG, MINT_V4)
    );
    assert_eq!(col.minter, REFEREE);
    assert_eq!(col.name, "Parallel Shelf Darts");
    assert_eq!(col.copies, 100_000);
    let info = col.finisher.clone().unwrap();
    assert!(info.noted && !info.completion);
    let shown = serde_json::to_value(&col).unwrap();
    assert_eq!(shown["finisher"]["noted"], true);
    assert!(serde_json::to_value(&old).unwrap()["finisher"]
        .get("noted")
        .is_none());
    // The live test collection too.
    let mut test = darts_game(None);
    test.collection = TEST_V4_DEF.to_owned();
    test.config = TEST_V4_CFG.to_owned();
    let t = collections::verify_finisher_game_with(&cfg, &test, map_view(&m)).unwrap();
    assert_eq!(t.mint_program, MINT_V4);
    // No mint v4 on this network: only a mint v3 config verifies.
    let mut v3_only = cfg.clone();
    v3_only.mint_program_v4 = String::new();
    assert!(collections::verify_finisher_game_with(&v3_only, &v4_plain, map_view(&m)).is_err());
    assert!(
        collections::verify_finisher_game_with(&v3_only, &darts_game(None), map_view(&m)).is_ok()
    );
    // The definition must still be the config's own, under either program.
    let mut wrong = v4_plain.clone();
    wrong.collection = DARTS_V3_DEF.to_owned();
    assert!(collections::verify_finisher_game_with(&cfg, &wrong, map_view(&m)).is_err());
    // A Completion collection stays mint v4 only: a v3 config is not one.
    let mut cmp = darts_game(None);
    cmp.completion = Some(finisher::CompletionGame {
        collection: DARTS_V3_DEF.to_owned(),
        config: DARTS_V3_CFG.to_owned(),
        ..Default::default()
    });
    assert!(collections::verify_completion_game_with(&cfg, &cmp, map_view(&m)).is_err());
}

#[test]
fn the_rows_finisher_object_counts_when_it_verifies_else_the_plain_fields_do() {
    let cfg = v4_net();
    let m = live_map();
    // Both: the `finisher` collection (mint v4) is the one claimed into.
    let both = darts_game(Some((DARTS_V4_DEF, DARTS_V4_CFG)));
    let col = collections::verify_finisher_game_with(&cfg, &both, map_view(&m)).unwrap();
    assert_eq!(
        (col.config.as_str(), col.definition.as_str()),
        (DARTS_V4_CFG, DARTS_V4_DEF)
    );
    assert_eq!(both.listed_finisher(), DARTS_V4_DEF);
    assert_eq!(both.listed_collection(false), Some(DARTS_V4_DEF));
    // A bad `finisher` object (not on chain, or another definition than its config's): the
    // plain fields count, never a broken claim.
    for bad in [
        darts_game(Some((DARTS_V4_DEF, &fake(9)))),
        darts_game(Some((&fake(8), DARTS_V4_CFG))),
        darts_game(Some((TEST_V4_DEF, DARTS_V4_CFG))),
    ] {
        let col = collections::verify_finisher_game_with(&cfg, &bad, map_view(&m)).unwrap();
        assert_eq!(col.config, DARTS_V3_CFG, "{:?}", bad.finisher);
    }
    // The chain not answering for the `finisher` collection is not read as a bad one.
    let flaky = |a: &str, p: &str| {
        if a == DARTS_V4_CFG {
            return Err("timeout".to_owned());
        }
        Ok(live_map().get(&(a.to_owned(), p.to_owned())).cloned())
    };
    assert!(collections::verify_finisher_game_with(&cfg, &both, flaky).is_err());
}

#[test]
fn games_rows_read_the_finisher_object_and_min_pioneers() {
    let row = |extra: Value| {
        let mut r = json!({
            "game_id": "5f0c2a9e7d3b4e61a8c4f2d19b6e0a37", "name": "shelfdarts",
            "title": "Parallel Shelf Darts", "roots": [ROOT],
            "collection": DARTS_V3_DEF, "config": DARTS_V3_CFG, "minted": 3
        });
        for (k, v) in extra.as_object().unwrap() {
            r[k] = v.clone();
        }
        finisher::parse_games(&json!({ "games": [r] }), MINT_V4)
    };
    // The referee's darts row: the plain v3 pair and the v4 `finisher` object.
    let g = row(
        json!({ "finisher": { "mint_program": MINT_V4, "collection": DARTS_V4_DEF, "config": DARTS_V4_CFG } }),
    );
    assert_eq!(g.len(), 1);
    assert_eq!(
        g[0].finisher,
        Some(FinisherTarget {
            collection: DARTS_V4_DEF.to_owned(),
            config: DARTS_V4_CFG.to_owned()
        })
    );
    assert_eq!(
        (g[0].collection.as_str(), g[0].config.as_str()),
        (DARTS_V3_DEF, DARTS_V3_CFG)
    );
    // Only the plain fields: as in 0.8.x.
    let g = row(json!({}));
    assert_eq!(g[0].finisher, None);
    assert_eq!(g[0].listed_finisher(), DARTS_V3_DEF);
    // A `finisher` object that can't be read is left out; the row stays.
    for bad in [
        json!("E1zT"),
        json!({ "collection": DARTS_V4_DEF }),
        json!({ "collection": "not base58!", "config": DARTS_V4_CFG }),
        json!({ "collection": DARTS_V3_DEF, "config": DARTS_V3_CFG }),
        json!({ "collection": DARTS_V4_DEF, "config": DARTS_V3_CFG }),
        json!({ "collection": DARTS_V4_DEF, "config": DARTS_V4_DEF }),
    ] {
        let g = row(json!({ "finisher": bad.clone() }));
        assert_eq!(g.len(), 1, "{bad}");
        assert_eq!(g[0].finisher, None, "{bad}");
    }
    // min_pioneers: a string of three whole numbers; anything else is ignored.
    assert_eq!(finisher::PIONEERS_APP_VERSION, "0.9.0");
    for (min, newer) in [
        ("0.9.0", false),
        ("0.8.9", false),
        ("0.1.0", false),
        ("0.9.1", true),
        ("0.10.0", true),
        ("1.0.0", true),
        ("0.9.10", true),
    ] {
        let g = row(json!({ "min_pioneers": min }));
        assert_eq!(g[0].min_pioneers, min);
        assert_eq!(g[0].needs_newer_app(), newer, "{min}");
    }
    for bad in [
        json!(10),
        json!("0.10"),
        json!("1.0.0.0"),
        json!("v1.0.0"),
        json!("1.0.0-rc1"),
        json!(""),
        json!("1..0"),
        json!("1000.0.0"),
        json!(null),
    ] {
        let g = row(json!({ "min_pioneers": bad.clone() }));
        assert_eq!(g.len(), 1, "{bad}");
        assert_eq!(g[0].min_pioneers, "", "{bad}");
        assert!(!g[0].needs_newer_app(), "{bad}");
    }
    assert_eq!(finisher::parse_app_version("0.10.2"), Some((0, 10, 2)));
    assert!(finisher::needs_newer_app("0.9.1", "0.9.0"));
    assert!(!finisher::needs_newer_app("0.9.0", "0.9.0"));
    assert!(!finisher::needs_newer_app("bad", "0.9.0"));
}

// ── The referee's copies list, version 2 ─────────────────────────────────────

const LIST_GAME: &str = "0123456789abcdef0123456789abcdef";

fn v2_body(copies: Vec<Value>) -> Value {
    json!({ "version": 2, "game": LIST_GAME, "collection": DARTS_V4_DEF, "nft": "finisher",
        "printed": 3, "copies": copies })
}

fn v2_row(number: u64, n: u8) -> Value {
    json!({ "number": number, "holding": fake(n), "rows": [["Game", "501"], ["Score", "501 to 156"], ["Darts", "9"]] })
}

#[test]
fn a_copies_list_version_2_reads_rows_and_blocks() {
    let mut first = v2_row(1, 1);
    first["block"] = json!(31575);
    let list = finisher::parse_copies(&v2_body(vec![first, v2_row(2, 2), v2_row(3, 3)]), LIST_GAME)
        .unwrap();
    assert_eq!(list.collection, DARTS_V4_DEF);
    assert_eq!(list.copies.len(), 3);
    assert_eq!(list.copies[0].rows, live_rows());
    assert_eq!(list.copies[0].block, 31575);
    assert_eq!(list.copies[1].block, 0);
    let view = list.copies[0].view();
    assert_eq!(
        view["rows"],
        json!([["Game", "501"], ["Score", "501 to 156"], ["Darts", "9"]])
    );
    assert_eq!(view["block"], "31575");
    assert_eq!(view["number"], "1");
    assert!(list.copies[1].view().get("block").is_none());
    // Each entry checked as a note is: no row that reads, a bad number or holding, a repeat.
    let mut no_rows = v2_row(2, 2);
    no_rows["rows"] = json!([["", ""]]);
    let mut bad_rows = v2_row(3, 3);
    bad_rows["rows"] = json!("Game 501");
    let list = finisher::parse_copies(
        &v2_body(vec![
            v2_row(1, 1),
            no_rows,
            bad_rows,
            v2_row(4, 4),
            v2_row(1, 5),
            v2_row(2, 1),
        ]),
        LIST_GAME,
    )
    .unwrap();
    assert_eq!(list.copies.len(), 1);
    assert_eq!(list.dropped, 5);
    // A block that isn't a block number is left out; the copy stays.
    for bad in [
        json!(0),
        json!(-4),
        json!("31575"),
        json!(1.5),
        json!(1_000_000_000_001u64),
        json!(null),
    ] {
        let mut c = v2_row(1, 1);
        c["block"] = bad.clone();
        let list = finisher::parse_copies(&v2_body(vec![c]), LIST_GAME).unwrap();
        assert_eq!((list.copies.len(), list.copies[0].block), (1, 0), "{bad}");
    }
    // Version 1 entries may give a block too.
    let mut v1 = json!({ "number": 1, "holding": fake(1), "character": "Elf",
        "picture": format!("cid://{}", crate::art::encode_cid(&[1; 32])), "score": 9000, "time_ms": 500000, "lives_lost": 0, "block": 48213 });
    let body = json!({ "version": 1, "game": LIST_GAME, "collection": DARTS_V4_DEF, "nft": "completion", "printed": 1, "copies": [v1.clone()] });
    let list = finisher::parse_copies(&body, LIST_GAME).unwrap();
    assert_eq!(list.copies[0].block, 48213);
    assert_eq!(list.copies[0].view()["block"], "48213");
    assert!(list.copies[0].view().get("rows").is_none());
    v1["block"] = json!("x");
    let body = json!({ "version": 1, "game": LIST_GAME, "collection": DARTS_V4_DEF, "nft": "completion", "printed": 1, "copies": [v1] });
    assert_eq!(
        finisher::parse_copies(&body, LIST_GAME).unwrap().copies[0].block,
        0
    );
    // A version and NFT that don't go together: not read at all.
    let mut odd = v2_body(vec![v2_row(1, 1)]);
    odd["nft"] = json!("completion");
    assert!(finisher::parse_copies(&odd, LIST_GAME).is_err());
    let mut odd = v2_body(vec![v2_row(1, 1)]);
    odd["version"] = json!(1);
    assert!(finisher::parse_copies(&odd, LIST_GAME).is_err());
    let mut odd = v2_body(vec![v2_row(1, 1)]);
    odd["version"] = json!(3);
    assert!(finisher::parse_copies(&odd, LIST_GAME).is_err());
}

// ── The block a copy was printed in ─────────────────────────────────────────

/// Blocks 31574 (its holding opened) and 31575 (its copy record written), as on the testnet.
struct FakeBlocks {
    tip: u64,
    record: [u8; 32],
    reads: Arc<std::sync::Mutex<Vec<u64>>>,
    fail_at: u64,
}

impl BlockReads for FakeBlocks {
    fn tx_block(&mut self, tx: &str) -> Result<Option<u64>, String> {
        Ok((tx == "ab".repeat(32)).then_some(31574))
    }
    fn tip(&mut self) -> Result<u64, String> {
        Ok(self.tip)
    }
    fn block(&mut self, n: u64) -> Result<Option<Vec<u8>>, String> {
        self.reads.lock().unwrap().push(n);
        if n == self.fail_at {
            return Err("timeout".to_owned());
        }
        let mut b = vec![7u8; 600];
        if n == 31575 {
            b.extend_from_slice(&self.record);
        }
        Ok(Some(b))
    }
}

fn test_record_id() -> [u8; 32] {
    bs58::decode(TEST_REC)
        .into_vec()
        .unwrap()
        .try_into()
        .unwrap()
}

fn held_test_copy() -> HeldCopyRecord {
    HeldCopyRecord {
        config: TEST_V4_CFG.to_owned(),
        definition: TEST_V4_DEF.to_owned(),
        name: "Darts test v4".to_owned(),
        holding: TEST_HOLD.to_owned(),
        copy_number: 1,
        mint_program: MINT_V4.to_owned(),
        records_copies: true,
        note_hex: hex::encode(LIVE_NOTE),
        note_read: true,
        ..Default::default()
    }
}

#[test]
fn the_print_block_is_the_first_block_from_its_holdings_that_names_its_record() {
    let record = test_record_id();
    let blocks = |tip: u64| FakeBlocks {
        tip,
        record,
        reads: Default::default(),
        fail_at: 0,
    };
    let find = |from: u64, tip: u64| {
        let mut b = blocks(tip);
        collections::find_print_block_with(&record, from, tip, |n| b.block(n))
    };
    assert_eq!(find(31574, 31579), Ok(PrintBlock::Found(31575)));
    assert_eq!(
        find(31576, 31576 + 400),
        Ok(PrintBlock::Absent),
        "never before its holding"
    );
    assert_eq!(
        find(31576, 31580),
        Ok(PrintBlock::Later),
        "the chain hasn't made all the blocks yet"
    );
    assert_eq!(find(0, 31580), Ok(PrintBlock::Absent));
    // At most PRINT_BLOCK_SCAN blocks are read, none past the tip.
    let mut b = blocks(40_000);
    let reads = b.reads.clone();
    let _ = collections::find_print_block_with(&record, 31576, 40_000, |n| b.block(n));
    assert_eq!(
        reads.lock().unwrap().len() as u64,
        collections::PRINT_BLOCK_SCAN
    );
    let mut b = FakeBlocks {
        tip: 40_000,
        record,
        reads: Default::default(),
        fail_at: 31574,
    };
    assert!(collections::find_print_block_with(&record, 31574, 40_000, |n| b.block(n)).is_err());

    // From a held copy: its holding's transaction gives the block to start from.
    let mut reads = blocks(31579);
    let rec = held_test_copy();
    assert_eq!(
        collections::print_block_for(&rec, &"ab".repeat(32), &mut reads),
        Ok(PrintBlock::Found(31575))
    );
    assert_eq!(
        collections::print_block_for(&rec, &"cd".repeat(32), &mut reads),
        Ok(PrintBlock::Later),
        "not seen yet"
    );
    assert_eq!(
        collections::print_block_for(&rec, "", &mut reads),
        Ok(PrintBlock::Absent)
    );
    let mut no_mint = rec.clone();
    no_mint.mint_program = String::new();
    assert_eq!(
        collections::print_block_for(&no_mint, &"ab".repeat(32), &mut reads),
        Ok(PrintBlock::Absent)
    );
}

#[test]
fn held_copies_get_their_print_block_once_from_the_chain_else_from_the_list() {
    let dir = temp_dir("darts-blocks");
    let record = test_record_id();
    let tx = "ab".repeat(32);
    // A referee-printed copy with its holding's transaction, one with none, and one of this
    // wallet's own claims (its block comes from its own transaction, as before).
    let mut own = held_test_copy();
    own.config = fake(40);
    own.holding = fake(41);
    own.tx = "ef".repeat(32);
    let mut no_anchor = held_test_copy();
    no_anchor.config = fake(42);
    no_anchor.holding = fake(43);
    collections::CollectionsLocalState::update(&dir, |st| {
        st.record_copy(HeldCopyRecord {
            holding_tx: tx.clone(),
            ..held_test_copy()
        });
        st.record_copy(no_anchor.clone());
        st.record_copy(own.clone());
    })
    .unwrap();
    let mut reads = FakeBlocks {
        tip: 31579,
        record,
        reads: Default::default(),
        fail_at: 0,
    };
    assert!(collections::fill_print_blocks_with(&dir, &mut reads));
    let st = collections::CollectionsLocalState::load(&dir);
    let got = |h: &str| st.copies.iter().find(|c| c.holding == h).unwrap().clone();
    let found = got(TEST_HOLD);
    assert_eq!((found.block, found.block_read), (31575, true));
    assert_eq!(
        got(&no_anchor.holding).block,
        0,
        "no transaction to start from"
    );
    assert_eq!(got(&own.holding).block, 0);
    // Read once: nothing more is read next time.
    let n = reads.reads.lock().unwrap().len();
    assert!(!collections::fill_print_blocks_with(&dir, &mut reads));
    assert_eq!(reads.reads.lock().unwrap().len(), n);
    // Recorded again (a claim landing twice): the block stays.
    collections::CollectionsLocalState::update(&dir, |st| st.record_copy(held_test_copy()))
        .unwrap();
    assert_eq!(
        collections::CollectionsLocalState::load(&dir)
            .copies
            .iter()
            .find(|c| c.holding == TEST_HOLD)
            .unwrap()
            .block,
        31575
    );

    // The referee's list fills a copy the chain can't: none with no transaction to start from.
    let listed = |holding: &str, block: u64| finisher::PrintedCopy {
        number: 1,
        holding: holding.to_owned(),
        rows: live_rows(),
        block,
        ..Default::default()
    };
    collections::fill_blocks_from_list(
        &dir,
        TEST_V4_DEF,
        &[
            listed(&no_anchor.holding, 31590),
            listed(TEST_HOLD, 99),
            listed(&own.holding, 98),
        ],
    );
    let st = collections::CollectionsLocalState::load(&dir);
    let got = |h: &str| st.copies.iter().find(|c| c.holding == h).unwrap().block;
    assert_eq!(got(&no_anchor.holding), 31590);
    assert_eq!(got(TEST_HOLD), 31575, "the chain's block stays");
    assert_eq!(
        got(&own.holding),
        0,
        "its own claim's block comes from its transaction"
    );
    // A list of another collection fills nothing.
    let mut other = held_test_copy();
    other.config = fake(44);
    other.definition = fake(45);
    other.holding = fake(46);
    collections::CollectionsLocalState::update(&dir, |st| st.record_copy(other.clone())).unwrap();
    collections::fill_blocks_from_list(&dir, TEST_V4_DEF, &[listed(&other.holding, 5)]);
    let st = collections::CollectionsLocalState::load(&dir);
    assert_eq!(
        st.copies
            .iter()
            .find(|c| c.holding == other.holding)
            .unwrap()
            .block,
        0
    );
    // The list's block shows at once, and the chain is still searched once: its block wins
    // (a referee can keep a block the testnet later replaced).
    let mut first = held_test_copy();
    first.config = fake(47);
    first.holding = fake(48);
    first.holding_tx = "cd".repeat(32);
    collections::CollectionsLocalState::update(&dir, |st| st.record_copy(first.clone())).unwrap();
    collections::fill_blocks_from_list(&dir, TEST_V4_DEF, &[listed(&first.holding, 7)]);
    let st = collections::CollectionsLocalState::load(&dir);
    let got = st
        .copies
        .iter()
        .find(|c| c.holding == first.holding)
        .unwrap();
    assert_eq!(got.block, 7);
    assert!(got.wants_print_block());
    // A claim's holding transaction is kept on its held copy, with no chain reads.
    let mut anchorless = held_test_copy();
    anchorless.config = fake(49);
    anchorless.holding = fake(50);
    collections::CollectionsLocalState::update(&dir, |st| st.record_copy(anchorless.clone()))
        .unwrap();
    crate::finisher::FinisherLocalState::update_claim(
        &dir,
        "00112233445566778899aabbccddeeff",
        |slot| {
            *slot = Some(finisher::FinisherClaim {
                game_id: "00112233445566778899aabbccddeeff".to_owned(),
                holding: fake(50),
                holding_tx: "ee".repeat(32),
                state: "landed".to_owned(),
                ..Default::default()
            });
        },
    )
    .unwrap();
    collections::keep_claim_holding_txs(&dir);
    let st = collections::CollectionsLocalState::load(&dir);
    assert_eq!(
        st.copies
            .iter()
            .find(|c| c.holding == fake(50))
            .unwrap()
            .holding_tx,
        "ee".repeat(32)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Live: reads the testnet (no writes). `cargo test -- --ignored live_` on a machine online.
#[test]
#[ignore]
fn live_testnet_print_block_and_v4_darts_verify() {
    let rpc = "https://testnet.lez.logos.co";
    let mut cfg = v4_net();
    cfg.rpc = rpc.to_owned();
    let view = |a: &str, p: &str| collections::read_actor_state(rpc, a, p);
    let col = collections::verify_finisher_game_with(
        &cfg,
        &darts_game(Some((DARTS_V4_DEF, DARTS_V4_CFG))),
        view,
    )
    .unwrap();
    assert_eq!(
        (col.config.as_str(), col.mint_program.as_str()),
        (DARTS_V4_CFG, MINT_V4)
    );
    let mut reads = collections::RpcBlockReads {
        rpc_url: rpc.to_owned(),
        within: std::time::Duration::from_secs(20),
    };
    let tip = reads.tip().unwrap();
    let found =
        collections::find_print_block_with(&test_record_id(), 31574, tip, |n| reads.block(n))
            .unwrap();
    assert_eq!(found, PrintBlock::Found(31575));
    // From a real holding transaction (darts copy #2's, opened in block 31552): getTransaction
    // gives its block, and the print is in that same block.
    let rec = HeldCopyRecord {
        config: DARTS_V3_CFG.to_owned(),
        definition: DARTS_V3_DEF.to_owned(),
        holding: "Fvh5eCsYpvNwV6uw1bPJZiTMAcx9fZo6XrdzKiGmtk5m".to_owned(),
        mint_program: MINT_V3.to_owned(),
        ..Default::default()
    };
    let tx = "6015fb12f68dfdf8ba5e93403e776addca59a2b1edfadb23543312ae1af870cd";
    assert_eq!(reads.tx_block(tx).unwrap(), Some(31552));
    assert_eq!(
        collections::print_block_for(&rec, tx, &mut reads).unwrap(),
        PrintBlock::Found(31552)
    );
    // Darts' mint v3 copies #1 to #3, from a block before each print.
    for (holding, block) in [
        ("8MGda9PLCN3m2Y6eyUFtYa7B4tbZoijg5niEKbD6r7yP", 31541),
        ("Fvh5eCsYpvNwV6uw1bPJZiTMAcx9fZo6XrdzKiGmtk5m", 31552),
        ("5ypTMPLhc9bWHdvTBLWaHQKzi2juNDmhXCGTYQea6gbm", 31559),
    ] {
        let rec: [u8; 32] =
            bs58::decode(collections::copy_pda(MINT_V3, DARTS_V3_CFG, holding).unwrap())
                .into_vec()
                .unwrap()
                .try_into()
                .unwrap();
        let got = collections::find_print_block_with(&rec, 31538, tip, |n| reads.block(n)).unwrap();
        assert_eq!(got, PrintBlock::Found(block), "{holding}");
    }
}

// ── Collections: a game's earlier Finisher collection ────────────────────────

#[cfg(unix)]
#[test]
fn a_games_earlier_collection_shows_only_when_a_copy_of_it_is_held() {
    let m = live_map();
    let chain: Chain = Arc::new(std::sync::Mutex::new(m.clone()));
    let chain_bg = chain.clone();
    let rpc = spawn_http_server(move |_, body| {
        let req: Value = serde_json::from_str(body).unwrap_or_default();
        let acct = req["params"][0]["account_id"]
            .as_str()
            .unwrap_or("")
            .to_owned();
        let prog = req["params"][0]["program_account_id"]
            .as_str()
            .unwrap_or("")
            .to_owned();
        let states = match chain_bg.lock().unwrap().get(&(acct, prog.clone())) {
            Some(raw) => json!({ prog: raw }),
            None => json!({}),
        };
        (
            200,
            json!({ "result": { "data": { "actor_states": states } } }).to_string(),
        )
    });
    let faucet = spawn_http_server(move |path, _| {
        if path.ends_with("/finisher/games") {
            return (200, json!({ "games": [{
                "game_id": "5f0c2a9e7d3b4e61a8c4f2d19b6e0a37", "name": "shelfdarts", "title": "Parallel Shelf Darts",
                "roots": [ROOT], "collection": DARTS_V3_DEF, "config": DARTS_V3_CFG, "minted": 3,
                "finisher": { "mint_program": MINT_V4, "collection": DARTS_V4_DEF, "config": DARTS_V4_CFG }
            }]}).to_string());
        }
        // The faucet's own list names the earlier collection too.
        (
            200,
            json!({ "collections": [{ "config": DARTS_V3_CFG }] }).to_string(),
        )
    });
    let mut cfg = v3_cfg(&rpc.url, "");
    cfg.mint_program_v4 = MINT_V4.to_owned();
    let budget = std::time::Duration::from_secs(15);
    let list = collections::fetch_and_verify_collections_held(
        &cfg,
        &faucet.url,
        true,
        budget,
        &BTreeSet::new(),
    );
    assert_eq!(list["ok"], true, "{list}");
    let cols = list["collections"].as_array().unwrap();
    assert_eq!(cols.len(), 1, "only the collection 0.9 claims into: {list}");
    assert_eq!(cols[0]["config"], DARTS_V4_CFG);
    assert_eq!(cols[0]["finisher"]["noted"], true);
    // Holding a copy of the earlier one: it shows, marked earlier, after the current one.
    let held: BTreeSet<String> = [DARTS_V3_CFG.to_owned()].into();
    let list =
        collections::fetch_and_verify_collections_held(&cfg, &faucet.url, true, budget, &held);
    let cols = list["collections"].as_array().unwrap();
    assert_eq!(cols.len(), 2, "{list}");
    assert_eq!(cols[0]["config"], DARTS_V4_CFG);
    assert_eq!(cols[1]["config"], DARTS_V3_CFG);
    assert_eq!(cols[1]["finisher"]["earlier"], true);
    assert!(cols[0]["finisher"].get("earlier").is_none());
}

// ── Claims: min_pioneers, and a game NFT that moved to a new collection ──────

fn sha(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

/// The fixture's game with darts' mint v4 collection as its row's `finisher` object (on chain).
fn with_v4_target(fx: &crate::finisher_tests::Fixture) {
    let mut chain = fx.chain.lock().unwrap();
    for (a, p, h) in [
        (DARTS_V4_CFG, MINT_V4, DARTS_V4_CFG_HEX),
        (DARTS_V4_DEF, NFT, DARTS_V4_DEF_HEX),
    ] {
        chain.insert((a.to_owned(), p.to_owned()), hex::decode(h).unwrap());
    }
    drop(chain);
    fx.write("games-finisher", &format!("{DARTS_V4_DEF} {DARTS_V4_CFG}"));
}

/// The referee printed darts copy #2 into the claim's holding, with the live copy's note.
fn print_v4_copy(fx: &crate::finisher_tests::Fixture, holding: &str) {
    let mut copy = vec![2u8];
    copy.extend_from_slice(&bs58::decode(DARTS_V4_DEF).into_vec().unwrap());
    copy.push(1);
    let mut rec = vec![2u8];
    rec.extend_from_slice(&bs58::decode(DARTS_V4_CFG).into_vec().unwrap());
    rec.extend_from_slice(&bs58::decode(holding).into_vec().unwrap());
    rec.extend_from_slice(&2u64.to_le_bytes());
    rec.extend_from_slice(&(LIVE_NOTE.len() as u32).to_le_bytes());
    rec.extend_from_slice(LIVE_NOTE.as_bytes());
    let mut chain = fx.chain.lock().unwrap();
    chain.insert((holding.to_owned(), NFT.to_owned()), copy);
    chain.insert(
        (
            collections::copy_pda(MINT_V4, DARTS_V4_CFG, holding).unwrap(),
            MINT_V4.to_owned(),
        ),
        rec,
    );
    *fx.referee_landed.lock().unwrap() = true;
}

#[cfg(unix)]
#[test]
fn a_game_that_needs_a_newer_app_is_not_offered_and_try_again_sends_nothing() {
    let fx = fixture("darts-min");
    let mut core = fx.core_v4();
    let run = replay_text(GAME, ROOT, "WON");
    fx.write("games-min-pioneers", "0.9.1");
    let q = call(&mut core, "quote", &params(&run));
    assert_eq!(q["ok"], false, "{q}");
    assert_eq!(q["message"], finisher::UPDATE_TO_CLAIM_WORDS);
    // A claim saved before (its record stored): Try again sends nothing either.
    save(&fx.dir, GAME, |c| {
        c.title = "Gauntlet Run".to_owned();
        c.root = format!("cid://{ROOT}");
        c.replay_cid = REPLAY_CID.to_owned();
        c.replay_sha256 = sha(&run);
        c.upload_started = true;
        c.state = "refused".to_owned();
        c.last_code = "BUSY".to_owned();
    });
    let job = start_and_wait(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(
        saved(&fx.dir, GAME).message,
        finisher::UPDATE_TO_CLAIM_WORDS
    );
    assert_eq!(
        fx.runs("chunk-upload") + fx.runs("holding-open") + fx.runs("new-public-account"),
        0
    );
    // The same game listed with an older, equal or unreadable min_pioneers: offered.
    for min in ["0.9.0", "0.8.3", "nine"] {
        fx.write("games-min-pioneers", min);
        let q = call(&mut core, "quote", &params(&run));
        assert_eq!(q["ok"], true, "{min}: {q}");
        assert_eq!(q["already"], false, "{min}: {q}");
    }
    // Shown in Collections as needing an update.
    let mut game = darts_game(None);
    game.min_pioneers = "0.9.1".to_owned();
    let col =
        collections::verify_finisher_game_with(&v4_net(), &game, map_view(&live_map())).unwrap();
    assert!(col.finisher.as_ref().unwrap().update_needed);
    assert_eq!(
        serde_json::to_value(&col).unwrap()["finisher"]["update_needed"],
        true
    );
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn a_claim_whose_holding_is_for_the_earlier_collection_opens_a_new_one_and_keeps_its_run() {
    let fx = fixture("darts-switch-a");
    let mut core = fx.core_v4();
    let run = replay_text(GAME, ROOT, "WON");
    let old_hold = fake(0x6d);
    // Paid under 0.8.x: the run record stored and a holding opened for the mint v3 collection;
    // the referee couldn't see the holding (NO_HOLDING). Then the game's row named mint v4.
    save(&fx.dir, GAME, |c| {
        c.title = "Gauntlet Run".to_owned();
        c.root = format!("cid://{ROOT}");
        c.config = FIN_CONFIG.to_owned();
        c.definition = FIN_DEF.to_owned();
        c.replay_cid = REPLAY_CID.to_owned();
        c.replay_sha256 = sha(&run);
        c.upload_started = true;
        c.holding = old_hold.clone();
        c.holding_open = true;
        c.holding_tx = "aa".repeat(32);
        c.submitted = true;
        c.state = "refused".to_owned();
        c.last_code = "NO_HOLDING".to_owned();
    });
    with_v4_target(&fx);
    // The sheet prices a new holding, the run record not again, and says why.
    let q = call(&mut core, "quote", &params(&run));
    assert_eq!(q["ok"], true, "{q}");
    assert_eq!(q["already"], false, "{q}");
    assert_eq!(q["reason"], finisher::REASON_NEW_HOLDING, "{q}");
    assert_eq!(q["collection"]["config"], DARTS_V4_CFG, "{q}");
    assert_eq!(q["costs"]["storage"], "0", "{q}");
    assert_ne!(q["costs"]["holding"], "0", "{q}");
    assert_eq!(q["reuse_holding"], false, "{q}");
    // Try again: a new holding for the listed collection, the stored run record kept.
    let job = start_and_wait(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    assert_eq!(job["result"]["code"], "BUSY", "{job}");
    let c = saved(&fx.dir, GAME);
    assert_eq!(
        (c.config.as_str(), c.definition.as_str()),
        (DARTS_V4_CFG, DARTS_V4_DEF)
    );
    assert_eq!(c.mint_program, MINT_V4);
    assert_eq!(c.holding, HOLD, "a new holding");
    assert_eq!(c.replay_cid, REPLAY_CID, "the stored run record");
    assert_eq!(fx.runs("chunk-upload"), 0, "never paid twice");
    assert_eq!(fx.runs("new-public-account"), 1);
    assert_eq!(fx.runs("holding-open"), 1);
    let job = start_and_wait(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    assert_eq!(job["state"], "done", "{job}");
    // Printed under mint v4: the copy's record and note are read under mint v4.
    print_v4_copy(&fx, HOLD);
    let st = call(&mut core, "status", &json!({ "game_id": GAME }));
    assert_eq!(st["claim"]["state"], "landed", "{st}");
    let held = collections::CollectionsLocalState::load(&fx.dir);
    let copy = held
        .copies
        .iter()
        .find(|h| h.config == DARTS_V4_CFG)
        .unwrap();
    assert_eq!((copy.copy_number, copy.mint_program.as_str()), (2, MINT_V4));
    assert_eq!(copy.note_rows(), live_rows());
    assert!(
        !copy.holding_tx.is_empty(),
        "where its print block is looked for from"
    );
    assert_eq!(fx.runs("holding-open"), 1, "opened once");
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn a_landed_v3_finisher_nft_lets_one_new_run_claim_the_listed_v4_one() {
    let fx = fixture("darts-switch-b");
    let mut core = fx.core_v4();
    let old_run = replay_text(GAME, ROOT, "WON");
    let old_hold = fake(0x6e);
    // Claimed under 0.8.x: Finisher NFT #4 of the mint v3 collection, landed and held.
    save(&fx.dir, GAME, |c| {
        c.title = "Gauntlet Run".to_owned();
        c.root = format!("cid://{ROOT}");
        c.state = "landed".to_owned();
        c.number = 4;
        c.config = FIN_CONFIG.to_owned();
        c.definition = FIN_DEF.to_owned();
        c.holding = old_hold.clone();
        c.holding_open = true;
        c.submitted = true;
        c.upload_started = true;
        c.replay_cid = REPLAY_CID.to_owned();
        c.replay_sha256 = sha(&old_run);
        c.holding_tx = "bb".repeat(32);
    });
    collections::CollectionsLocalState::update(&fx.dir, |st| {
        st.record_copy(HeldCopyRecord {
            config: FIN_CONFIG.to_owned(),
            definition: FIN_DEF.to_owned(),
            name: "Gauntlet Run Finishers".to_owned(),
            holding: old_hold.clone(),
            copy_number: 4,
            mint_program: MINT_V3.to_owned(),
            records_copies: true,
            ..Default::default()
        });
    })
    .unwrap();
    let mut old_copy = vec![2u8];
    old_copy.extend_from_slice(&bs58::decode(FIN_DEF).into_vec().unwrap());
    old_copy.push(1);
    fx.chain
        .lock()
        .unwrap()
        .insert((old_hold.clone(), NFT.to_owned()), old_copy);
    let new_run = old_run.replace("120", "121");

    // The row as 0.8.x reads it (no `finisher` object): the landed NFT stands, as before.
    let q = call(&mut core, "quote", &params(&new_run));
    assert_eq!(q["already"], true, "{q}");
    // The row names mint v4 now: one new winning run claims from it.
    with_v4_target(&fx);
    let q = call(&mut core, "quote", &params(&new_run));
    assert_eq!(q["ok"], true, "{q}");
    assert_eq!(q["already"], false, "{q}");
    assert_eq!(q["nft"], "finisher", "{q}");
    assert_eq!(q["reason"], finisher::REASON_MOVED, "{q}");
    assert_eq!(q["collection"]["config"], DARTS_V4_CFG, "{q}");
    // The run that earned the old copy is refused as already used, before anything is paid.
    let same = call(&mut core, "quote", &params(&old_run));
    assert_eq!(same["ok"], false, "{same}");
    assert_eq!(same["message"], finisher::RUN_EARNED_WORDS, "{same}");
    let job = start_and_wait(&mut core, &with_nft(&params(&new_run), "finisher"));
    assert_eq!(job["result"]["code"], "BUSY", "{job}");
    let c = saved(&fx.dir, GAME);
    assert_eq!(
        (c.config.as_str(), c.mint_program.as_str()),
        (DARTS_V4_CFG, MINT_V4)
    );
    assert_eq!(c.holding, HOLD, "a new holding");
    assert!(c.earned(&sha(&old_run)), "the old copy's run stays earned");
    let job = start_and_wait(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    assert_eq!(job["state"], "done", "{job}");
    print_v4_copy(&fx, HOLD);
    let st = call(&mut core, "status", &json!({ "game_id": GAME }));
    assert_eq!(st["claim"]["state"], "landed", "{st}");
    // Both copies are held: the old one stays in Your copies.
    let held = collections::CollectionsLocalState::load(&fx.dir);
    let old = held.copies.iter().find(|h| h.config == FIN_CONFIG).unwrap();
    assert_eq!(old.copy_number, 4);
    assert_eq!(
        old.holding_tx,
        "bb".repeat(32),
        "where the old copy's print block is looked for from"
    );
    assert!(held
        .copies
        .iter()
        .any(|h| h.config == DARTS_V4_CFG && h.copy_number == 2));
    // Once: a copy of the listed collection is final.
    let later = call(&mut core, "quote", &params(&new_run.replace("121", "122")));
    assert_eq!(later["already"], true, "{later}");
    assert_eq!(fx.runs("chunk-upload"), 1);
    assert_eq!(fx.runs("holding-open"), 1);
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn the_referee_refuses_a_run_it_already_paid_for_as_used() {
    let fx = fixture("darts-replay-used");
    let mut core = fx.core_v4();
    let old_hold = fake(0x6f);
    // A landed mint v3 copy whose run this wallet doesn't know (claimed elsewhere).
    save(&fx.dir, GAME, |c| {
        c.title = "Gauntlet Run".to_owned();
        c.root = format!("cid://{ROOT}");
        c.state = "landed".to_owned();
        c.number = 4;
        c.config = FIN_CONFIG.to_owned();
        c.definition = FIN_DEF.to_owned();
        c.holding = old_hold;
    });
    with_v4_target(&fx);
    fx.flag("referee-replay-used", true);
    let run = replay_text(GAME, ROOT, "WON");
    // The sheet asks first (and learns the listed collection); it offers the claim.
    let q = call(&mut core, "quote", &params(&run));
    assert_eq!(q["reason"], finisher::REASON_MOVED, "{q}");
    let job = start_and_wait(&mut core, &with_nft(&params(&run), "finisher"));
    assert_eq!(job["result"]["code"], "REPLAY_USED", "{job}");
    let words = finisher::refusal_words("REPLAY_USED", "", None, false);
    assert_eq!(saved(&fx.dir, GAME).message, words);
    assert_eq!(
        words,
        "This run was already used for a Finisher NFT. Finish the game again for a new run."
    );
    // Never sent again: the same run asked again is refused with the same words.
    let again = call(&mut core, "quote", &params(&run));
    assert_eq!(again["ok"], false, "{again}");
    assert_eq!(again["message"], words, "{again}");
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[test]
fn only_a_landed_nft_of_another_collection_counts_as_moved_for_either_kind() {
    let landed = finisher::FinisherClaim {
        game_id: GAME.to_owned(),
        state: "landed".to_owned(),
        definition: DARTS_V3_DEF.to_owned(),
        ..Default::default()
    };
    assert!(finisher::nft_moved(&landed, Some(DARTS_V4_DEF)));
    assert!(!finisher::nft_moved(&landed, Some(DARTS_V3_DEF)));
    assert!(!finisher::nft_moved(&landed, None));
    assert!(
        !finisher::completion_moved(&landed, Some(DARTS_V4_DEF)),
        "0.8.2's rule is for Completion NFTs"
    );
    // A claim with a bound holding, not accepted: its holding moved, not its NFT.
    let bound = finisher::FinisherClaim {
        state: "refused".to_owned(),
        holding: fake(3),
        holding_open: true,
        ..landed.clone()
    };
    assert!(bound.holding_moved(DARTS_V4_DEF));
    assert!(!bound.holding_moved(DARTS_V3_DEF));
    assert!(!bound.holding_moved(""));
    assert!(!landed.holding_moved(DARTS_V4_DEF), "accepted");
    let unbound = finisher::FinisherClaim {
        holding_open: false,
        ..bound.clone()
    };
    assert!(!unbound.holding_moved(DARTS_V4_DEF), "nothing bound");
    // The mint program a claim's copy is read under.
    let old = finisher::FinisherClaim::default();
    assert_eq!(old.mint_program(MINT_V3, MINT_V4), MINT_V3);
    let cmp = finisher::FinisherClaim {
        completion: true,
        ..Default::default()
    };
    assert_eq!(cmp.mint_program(MINT_V3, MINT_V4), MINT_V4);
    let checked = finisher::FinisherClaim {
        mint_program: MINT_V4.to_owned(),
        ..Default::default()
    };
    assert_eq!(checked.mint_program(MINT_V3, MINT_V4), MINT_V4);
    let _ = (chain_with_finisher(), view_of);
}

#[test]
fn the_chain_block_replaces_a_block_the_list_gave() {
    // A referee can keep a block the testnet later replaced (darts #1 and #2 were listed one
    // block late): the list's block shows until the chain is read once, then the chain's wins.
    let dir = temp_dir("darts-chain-wins");
    let record = test_record_id();
    let listed = |holding: &str, block: u64| finisher::PrintedCopy {
        number: 1,
        holding: holding.to_owned(),
        rows: live_rows(),
        block,
        ..Default::default()
    };
    collections::CollectionsLocalState::update(&dir, |st| {
        st.record_copy(HeldCopyRecord {
            holding_tx: "ab".repeat(32),
            ..held_test_copy()
        })
    })
    .unwrap();
    collections::fill_blocks_from_list(&dir, TEST_V4_DEF, &[listed(TEST_HOLD, 31576)]);
    let st = collections::CollectionsLocalState::load(&dir);
    let got = st.copies.iter().find(|c| c.holding == TEST_HOLD).unwrap();
    assert_eq!(got.block, 31576);
    assert!(got.wants_print_block());
    let mut reads = FakeBlocks {
        tip: 31579,
        record,
        reads: Default::default(),
        fail_at: 0,
    };
    assert!(collections::fill_print_blocks_with(&dir, &mut reads));
    let st = collections::CollectionsLocalState::load(&dir);
    let got = st.copies.iter().find(|c| c.holding == TEST_HOLD).unwrap();
    assert_eq!((got.block, got.block_read), (31575, true));
    assert!(!got.wants_print_block());
    // Read once: a later list can't move it back.
    collections::fill_blocks_from_list(&dir, TEST_V4_DEF, &[listed(TEST_HOLD, 31576)]);
    let st = collections::CollectionsLocalState::load(&dir);
    assert_eq!(
        st.copies
            .iter()
            .find(|c| c.holding == TEST_HOLD)
            .unwrap()
            .block,
        31575
    );
}

#[test]
fn the_held_copies_view_says_which_copies_still_wait_for_their_print_block() {
    // The app lists its copies again, quietly, while one waits (0.9.0): a referee-printed copy
    // whose holding transaction is known (its own, or its game claim's) and whose print block
    // the chain hasn't been asked for yet.
    let dir = temp_dir("darts-block-pending");
    let copy = |n: u8| HeldCopyRecord {
        config: fake(n),
        holding: fake(n + 1),
        ..held_test_copy()
    };
    collections::CollectionsLocalState::update(&dir, |st| {
        st.record_copy(HeldCopyRecord {
            holding_tx: "ab".repeat(32),
            ..held_test_copy()
        });
        // Its holding transaction is on the game claim (a claim saved before 0.9.0).
        st.record_copy(copy(50));
        // Read on chain once already (found or not).
        st.record_copy(HeldCopyRecord {
            holding_tx: "cd".repeat(32),
            block_read: true,
            ..copy(52)
        });
        // This wallet's own claim: its own transaction names the block.
        st.record_copy(HeldCopyRecord {
            tx: "ef".repeat(32),
            block: 31600,
            ..copy(54)
        });
        // No holding transaction known: nothing to look from, so nothing to wait for.
        st.record_copy(copy(56));
    })
    .unwrap();
    save(&dir, GAME, |c| {
        c.holding = fake(51);
        c.holding_tx = "12".repeat(32);
    });
    // No network: every copy shows unchecked, and no background look starts.
    let mut cfg = v4_net();
    cfg.rpc = String::new();
    let st = collections::load_verified_local_state(&dir, &cfg);
    let pending: Vec<(String, Value)> = st["copies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["holding"].as_str().unwrap().to_owned(),
                c["block_pending"].clone(),
            )
        })
        .collect();
    assert_eq!(
        pending,
        vec![
            (TEST_HOLD.to_owned(), json!(true)),
            (fake(51), json!(true)),
            (fake(53), json!(false)),
            (fake(55), json!(false)),
            (fake(57), json!(false)),
        ],
        "{st}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn a_new_run_after_the_move_opens_a_new_holding_and_pays_for_its_record() {
    let fx = fixture("darts-switch-a-new-run");
    let mut core = fx.core_v4();
    let stored = replay_text(GAME, ROOT, "WON");
    let old_hold = fake(0x6e);
    save(&fx.dir, GAME, |c| {
        c.title = "Gauntlet Run".to_owned();
        c.root = format!("cid://{ROOT}");
        c.config = FIN_CONFIG.to_owned();
        c.definition = FIN_DEF.to_owned();
        c.replay_cid = REPLAY_CID.to_owned();
        c.replay_sha256 = sha(&stored);
        c.upload_started = true;
        c.holding = old_hold.clone();
        c.holding_open = true;
        c.holding_tx = "aa".repeat(32);
        c.submitted = true;
        c.state = "refused".to_owned();
        // The stored run was refused as already used, so it can't go on: the next claim is a
        // new run's (an unspent stored run would go on instead, and keep its record).
        c.last_code = "REPLAY_USED".to_owned();
    });
    with_v4_target(&fx);
    // Another winning run of the same game: its record is new, so the sheet prices it and
    // doesn't say a stored record is kept.
    let mut other: Value = serde_json::from_str(&stored).unwrap();
    other["steps"] = json!(121);
    let other = other.to_string();
    assert_ne!(sha(&other), sha(&stored));
    let q = call(&mut core, "quote", &params(&other));
    assert_eq!(q["ok"], true, "{q}");
    assert_eq!(q["reason"], finisher::REASON_NEW_HOLDING_NEW_RUN, "{q}");
    assert_ne!(q["costs"]["storage"], "0", "{q}");
    assert_ne!(q["costs"]["holding"], "0", "{q}");
    assert!(!finisher::NEW_HOLDING_NEW_RUN_WORDS.contains("stored run record"));
    let _ = std::fs::remove_dir_all(&fx.dir);
}
