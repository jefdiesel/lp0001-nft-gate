// SPDX-License-Identifier: MIT OR Apache-2.0
//! Finisher NFT tests (0.7.2): mint v3 configs (the live Gauntlet Run Finishers bytes), the
//! intent's params, the referee's answers, and a whole claim against a stub referee, a fake
//! sequencer and a fake helper, including a retry that pays for nothing twice.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use crate::collections;
use crate::config::NetworkConfig;
use crate::finisher::{self, FinisherClaim, Plan, RefereeReply};
use crate::sdk::Caller;
use crate::tests::{spawn_http_server, test_cfg};
use crate::PioneersCore;

pub(crate) const MINT_V3: &str = "7k5RtUxNEGzSGVLJMJxdNbT3mTqpwx8jZDtkKbvzxbpx";
pub(crate) const NFT: &str = "DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w";
const ROOM: &str = "GpZ7aUR7bMARyUQgE5C3P4Jo8H1SQSMWN6BezRhphWrb";
pub(crate) const FIN_CONFIG: &str = "5rgtCwddmHHBQUGVx4urwegDGtBundP7Qca8y99LHHSX";
pub(crate) const FIN_DEF: &str = "8txFF6wdRoe529AWqUGbH6Z2cF3xeTJ2pNZ8SuUALeGz";
pub(crate) const REFEREE: &str = "2jArLiRtpxrmKvcww8GcK1N5pKSQYx7ddfU1XiuxePyD";
pub(crate) const PUB: &str = "BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH";
const PRIV: &str = "7hKAsv9WkB4Midctxxv5bppmyedBgM89FqGAuu1AZroi";
pub(crate) const HOLD: &str = "eeqJ2zdj2usZ7BZRFFoVnb4c5bwizaomERtu6kftE8G";
pub(crate) const GAME: &str = "fe1ceb2d5b6231c208f69ac7aabaf102";
pub(crate) const ROOT: &str = "zR9mLqx4kT2bTestRootList";
// The referee takes bare ChunkTech CIDs ("z…").
pub(crate) const REPLAY_CID: &str = "zz3MgqSM515M8ykdTyQxbbFNQeB5w2HksXo9RLDMspf56r2zK3nN5";

/// The Gauntlet Run Finishers config (mint v3) and its NFT definition, as read from the
/// official 0.4.1 testnet on 2026-12-24 (copy #1 printed).
const FIN_CONFIG_HEX: &str = "0309485618dafee71e5f935ca1ea405e402d360db13d66cf2ed8af4d1481bc314a28700963ecbf73865862f2f392eb032770b6ce136b28ff0a0909f14030b03ea57550e567bbf2def224e81f278d8b12023deead32bc5d7acec4accabb2caec6bb423b4ea0c56ca917f948ea58edbb6ef8a64f4d001a1c5baad6d576f091527f030000000000000000000000000000000019a93817fa9ad190ca897fbbeb45c5c4d520a2e910c081ad0d7ae445b40a99cc160000004761756e746c65742052756e2046696e6973686572733b0000006369643a2f2f7a7a334d6771534d353543537778504b6959336850423533345a5032636e6635534e714b567473736146757a50794e4a6956763970a186010000000000000000000000000001000000000000000119a93817fa9ad190ca897fbbeb45c5c4d520a2e910c081ad0d7ae445b40a99cc66000000466f722065766572796f6e652077686f2066696e6973686573204761756e746c65742052756e20286c6e733a2f2f6761756e746c657472756e2920696e204c4e532042726f777365722e20436f7079206e756d626572203d2066696e697368206f726465722e";
/// Mint v4 (0.8.1) and the Santa Run Completion collection, as read from the official 0.4.1
/// testnet on 2026-12-25: its config, NFT definition, the holding that owns copy #1, and that
/// copy's record (version 2, with the referee's note).
pub(crate) const MINT_V4: &str = "2FrbT6PkM9En9ZkYV8CYxVwNXRRqibEsKvnv1PmXngP9";
pub(crate) const CMP_CONFIG: &str = "7AqYKzSyprCQsza39wT2vbMsUthP7MDEvvWWuQyJKT7Y";
pub(crate) const CMP_DEF: &str = "GMXMrzxPGUChufZjTKQoCxQpPxHAGeMtqnhGnwow4sgo";
pub(crate) const CMP_HOLD_LIVE: &str = "AwtAn33aoRQbNjT4CMHc7djkzpJ6QUq1srjj4CjcJLUv";
const CMP_REC_LIVE: &str = "FoeenCGEUsYcKgqRmnJ3WHZd4TtdjTDXor98Caxm2GiR";
const CMP_CONFIG_HEX: &str = "03a7598b4f840e86622d1187d55bd1d1561aa41a3b00731d4ceb4f65d2ad1197c33a2a74677077eac01baf48e9f057986bc5d4210260f3da2843787e929e356543e4213f759d417d501cab42263075b0bc62ff0bff75d4ccb4200b8fd9575df9a4d2e00418de08687154fd278c671c88e8f9167c5027d0076729a62bd19a1ad97e0000000000000000000000000000000019a93817fa9ad190ca897fbbeb45c5c4d520a2e910c081ad0d7ae445b40a99cc1400000053616e74612052756e20436f6d706c6574696f6e3b0000006369643a2f2f7a7a334d6771534d3535794e433137474c6a76527a6d654572506b3761534c6a386876356e675762636b3332454b51785747455174a186010000000000000000000000000001000000000000000119a93817fa9ad190ca897fbbeb45c5c4d520a2e910c081ad0d7ae445b40a99cc97000000466f722066696e697368696e672053616e74612052756e20286c6e733a2f2f73616e746172756e29206f6e207468726565206c697665732c2077697468206e6f20436f6e74696e75652e204561636820636f7079206b6565707320697473206368617261637465722c2073636f726520616e642074696d652c20636865636b6564206279207265706c6179696e67207468652072756e2e";
const CMP_DEF_HEX: &str = "001400000053616e74612052756e20436f6d706c6574696f6ea1860100000000000000000000000000003b0000006369643a2f2f7a7a334d6771534d3535794e433137474c6a76527a6d654572506b3761534c6a386876356e675762636b3332454b517857474551742c000000326a41724c6952747078726d4b766377773847634b314e35704b535159783764646655315869757865507944";
const CMP_HOLD_HEX: &str = "02e4213f759d417d501cab42263075b0bc62ff0bff75d4ccb4200b8fd9575df9a401";
pub(crate) const CMP_REC_HEX: &str = "025bab3bbc00e98e821226539cedbc67ecd960b7617e85283df35dfe395331d3c393c8670a63790086c5c7fefe22ba5b2f90d3de245e5a61056c31657d29b198570100000000000000f10000007b2276223a312c2267616d65223a2273616e746172756e222c22636861726163746572223a22456c66222c2270696374757265223a226369643a2f2f7a7a334d6771534d354148326a696450616b79485574464234757a47707354367357766a5369624d576b526d57705353593261396b222c2273636f7265223a393937302c2274696d655f6d73223a3531323235302c226c69766573223a392c226c697665735f6c6f7374223a302c227265706c6179223a226369643a2f2f7a7a334d6771534d34796a534e6652727861584d5a784d57427a6b396e656761616d4a4b625379636169757a42384339317951426e227d";
const FIN_DEF_HEX: &str = "00160000004761756e746c65742052756e2046696e697368657273a1860100000000000000000000000000003b0000006369643a2f2f7a7a334d6771534d353543537778504b6959336850423533345a5032636e6635534e714b567473736146757a50794e4a69567639702c000000326a41724c6952747078726d4b766377773847634b314e35704b535159783764646655315869757865507944";

pub(crate) fn temp_dir(label: &str) -> PathBuf {
    static SEQ: AtomicUsize = AtomicUsize::new(1);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "pioneers-finisher-test-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(crate) fn v3_cfg(rpc: &str, faucet: &str) -> NetworkConfig {
    let mut cfg = test_cfg(rpc, faucet);
    cfg.mint_program_v3 = MINT_V3.to_owned();
    cfg.nft_program = NFT.to_owned();
    cfg.room_program = ROOM.to_owned();
    cfg
}

pub(crate) fn game() -> finisher::FinisherGame {
    finisher::FinisherGame {
        game_id: GAME.to_owned(),
        name: "gauntletrun".to_owned(),
        title: "Gauntlet Run".to_owned(),
        roots: vec![ROOT.to_owned()],
        collection: FIN_DEF.to_owned(),
        config: FIN_CONFIG.to_owned(),
        minted: 1,
        completion: None,
        finisher: None,
        min_pioneers: String::new(),
    }
}

pub(crate) fn replay_text(game_id: &str, root: &str, status: &str) -> String {
    json!({
        "format": "lns-game-replay/1",
        "game_id": game_id,
        "game_sha256": "ab".repeat(32),
        "root": root,
        "name": "gauntletrun",
        "look": 3,
        "engine": "lns-sim/1",
        "browser": "0.6.4",
        "rate": 60,
        "start": "hub",
        "steps": 120,
        "runs": [[2, 100], [6, 20]],
        "end": { "status": status, "key": "goal", "score": 10, "coins": 1, "lives": 3, "hash": "x" }
    })
    .to_string()
}

pub(crate) fn params(replay: &str) -> Value {
    json!({
        "version": "1",
        "game_root": format!("cid://{ROOT}"),
        "game_id": GAME,
        "name": "gauntletrun",
        "title": "Gauntlet Run",
        "replay": replay
    })
}

pub(crate) type Chain = Arc<Mutex<HashMap<(String, String), Vec<u8>>>>;

pub(crate) fn chain_with_finisher() -> Chain {
    let mut m = HashMap::new();
    m.insert(
        (FIN_CONFIG.to_owned(), MINT_V3.to_owned()),
        hex::decode(FIN_CONFIG_HEX).unwrap(),
    );
    m.insert(
        (FIN_DEF.to_owned(), NFT.to_owned()),
        hex::decode(FIN_DEF_HEX).unwrap(),
    );
    m.insert(
        (CMP_CONFIG.to_owned(), MINT_V4.to_owned()),
        hex::decode(CMP_CONFIG_HEX).unwrap(),
    );
    m.insert(
        (CMP_DEF.to_owned(), NFT.to_owned()),
        hex::decode(CMP_DEF_HEX).unwrap(),
    );
    // The room account's balance: 50,000,000 LEZ.
    let mut bal = 50_000_000u128.to_le_bytes().to_vec();
    bal.extend_from_slice(&[0u8; 16]);
    m.insert(
        (
            PUB.to_owned(),
            "11111111111111111111111111111111".to_owned(),
        ),
        bal,
    );
    Arc::new(Mutex::new(m))
}

pub(crate) fn view_of(
    chain: &Chain,
) -> impl FnMut(&str, &str) -> Result<Option<Vec<u8>>, String> + '_ {
    move |a: &str, p: &str| {
        Ok(chain
            .lock()
            .unwrap()
            .get(&(a.to_owned(), p.to_owned()))
            .cloned())
    }
}

// ── Mint v3 configs ──────────────────────────────────────────────────────────

#[test]
fn live_finisher_config_decodes_as_mint_v3() {
    let ms = collections::decode_mint_state(&hex::decode(FIN_CONFIG_HEX).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(ms.version, 3);
    assert_eq!(ms.name, "Gauntlet Run Finishers");
    assert_eq!(ms.supply, 100_001);
    assert_eq!(ms.minted, 1);
    assert_eq!(ms.price, 0);
    assert_eq!(ms.definition, FIN_DEF);
    assert_eq!(ms.minter.as_deref(), Some(REFEREE));
    assert_eq!(ms.treasury, REFEREE);
    assert!(ms
        .description
        .starts_with("For everyone who finishes Gauntlet Run"));
    assert_eq!(
        collections::config_pda(MINT_V3, &ms.salt, &ms.staging_bytes).unwrap(),
        FIN_CONFIG
    );
    // Trailing bytes and a bad minter tag are refused, never misread.
    let mut extra = hex::decode(FIN_CONFIG_HEX).unwrap();
    extra.push(0);
    assert!(collections::decode_mint_state(&extra).is_err());
    let mut bad = hex::decode(FIN_CONFIG_HEX).unwrap();
    let tag_at = bad.len() - 4 - 102 - 32 - 1;
    assert_eq!(bad[tag_at], 1);
    bad[tag_at] = 2;
    assert!(collections::decode_mint_state(&bad).is_err());
}

#[test]
fn finisher_game_verifies_without_a_room_entry_and_has_no_copy_cap() {
    let cfg = v3_cfg("http://127.0.0.1:9", "");
    let chain = chain_with_finisher();
    let col = collections::verify_finisher_game_with(&cfg, &game(), view_of(&chain)).unwrap();
    assert_eq!(col.config, FIN_CONFIG);
    assert_eq!(col.definition, FIN_DEF);
    assert_eq!(col.mint_program, MINT_V3);
    assert!(col.records_copies);
    assert_eq!(
        col.copies, 100_000,
        "over the 11,111 cap of faucet-paid collections"
    );
    assert_eq!(col.minter, REFEREE);
    assert!(col.description.contains("lns://gauntletrun"));
    let info = col.finisher.clone().unwrap();
    assert_eq!(
        (info.game_id.as_str(), info.title.as_str()),
        (GAME, "Gauntlet Run")
    );
    let shown = serde_json::to_value(&col).unwrap();
    assert_eq!(shown["finisher"]["title"], "Gauntlet Run");
    assert_eq!(shown["minter"], REFEREE);

    // The games list must name the config's own definition.
    let mut wrong = game();
    wrong.collection = PUB.to_owned();
    assert!(collections::verify_finisher_game_with(&cfg, &wrong, view_of(&chain)).is_err());
    // No mint v3 on this network: no Finisher collections.
    let mut off = cfg.clone();
    off.mint_program_v3 = String::new();
    assert!(collections::verify_finisher_game_with(&off, &game(), view_of(&chain)).is_err());
}

#[test]
fn a_listed_v3_collection_still_needs_its_creator_in_the_room() {
    let cfg = v3_cfg("http://127.0.0.1:9", "");
    let chain = chain_with_finisher();
    let err =
        collections::verify_collection_with(&cfg, FIN_CONFIG, "", view_of(&chain)).unwrap_err();
    assert!(err.contains("has not entered the room"), "{err}");
    let marker = collections::actor_marker_pda(ROOM, REFEREE).unwrap();
    let mut m = vec![1u8];
    m.extend_from_slice(&[0x51u8; 40]);
    chain.lock().unwrap().insert((marker, ROOM.to_owned()), m);
    let col = collections::verify_collection_with(&cfg, FIN_CONFIG, "", view_of(&chain)).unwrap();
    assert_eq!(
        col.minter, REFEREE,
        "listed, but with no Claim (it has a minter)"
    );
    assert!(col.finisher.is_none());
}

// ── The intent's params ──────────────────────────────────────────────────────

#[test]
fn finish_params_are_checked_before_anything_is_paid() {
    let good = replay_text(GAME, ROOT, "WON");
    let req = finisher::check_finish_params(&params(&good)).unwrap();
    assert_eq!(req.game_id, GAME);
    assert_eq!(req.root, format!("cid://{ROOT}"));
    assert_eq!(req.title, "Gauntlet Run");
    assert_eq!(req.replay_chars, good.chars().count() as u64);

    let refuse = |p: Value| finisher::check_finish_params(&p).unwrap_err();
    let mut p = params(&good);
    p["version"] = json!("2");
    assert!(refuse(p).contains("Update Logos Pioneers"));
    let mut p = params(&good);
    p["game_id"] = json!("abc");
    assert!(refuse(p).contains("game id"));
    // A run of another game, or another copy of it, than the params name.
    let e = refuse(params(&replay_text(
        "00112233445566778899aabbccddeeff",
        ROOT,
        "WON",
    )));
    assert!(e.contains("different game"), "{e}");
    let e = refuse(params(&replay_text(GAME, "zOtherRoot", "WON")));
    assert!(e.contains("different copy"), "{e}");
    let e = refuse(params(&replay_text(GAME, ROOT, "DEAD")));
    assert!(e.contains("did not finish"), "{e}");
    assert!(refuse(params("not json")).contains("isn't readable"));
    assert!(refuse(params(r#"{"format":"other"}"#)).contains("not a game run record"));
    // Over 65,536 characters: refused with a plain line.
    let long = format!(
        r#"{{"format":"lns-game-replay/1","game_id":"{GAME}","root":"{ROOT}","end":{{"status":"WON"}},"pad":"{}"}}"#,
        "a".repeat(finisher::MAX_REPLAY_CHARS)
    );
    let e = refuse(params(&long));
    assert!(e.contains("over the 65536"), "{e}");
    // Exactly at the limit is fine.
    let base = format!(
        r#"{{"format":"lns-game-replay/1","game_id":"{GAME}","root":"{ROOT}","end":{{"status":"WON"}},"pad":""}}"#
    );
    let at = base.replace(
        r#""pad":"""#,
        &format!(
            r#""pad":"{}""#,
            "a".repeat(finisher::MAX_REPLAY_CHARS - base.len())
        ),
    );
    assert_eq!(at.chars().count(), finisher::MAX_REPLAY_CHARS);
    assert!(finisher::check_finish_params(&params(&at)).is_ok());
}

#[test]
fn games_list_keeps_only_well_formed_entries() {
    let body = json!({ "games": [
        { "game_id": GAME, "name": "gauntletrun", "title": "Gauntlet Run", "roots": [ROOT, "bad root!"],
          "collection": FIN_DEF, "config": FIN_CONFIG, "minted": 3 },
        { "game_id": GAME, "roots": [ROOT], "collection": FIN_DEF, "config": FIN_CONFIG },
        { "game_id": "nothex", "roots": [ROOT], "collection": FIN_DEF, "config": FIN_CONFIG },
        { "game_id": "00112233445566778899aabbccddeeff", "roots": [], "collection": FIN_DEF, "config": FIN_CONFIG },
        { "game_id": "00112233445566778899aabbccddeef0", "roots": [ROOT], "collection": "x", "config": FIN_CONFIG }
    ]});
    let games = finisher::parse_games(&body, "");
    assert_eq!(games.len(), 1);
    assert_eq!(games[0].roots, vec![ROOT.to_owned()]);
    assert_eq!(games[0].minted, 3);
    assert_eq!(games[0].knows_root(&format!("cid://{ROOT}")), Some(ROOT));
    assert!(finisher::parse_games(&json!({}), "").is_empty());
}

#[test]
fn every_referee_answer_reads_as_one_plain_state() {
    let ok = finisher::parse_reply(
        200,
        r#"{"ok":true,"state":"verified","number":7,"collection":"8txFF6wdRoe529AWqUGbH6Z2cF3xeTJ2pNZ8SuUALeGz","message":"Verified"}"#,
    );
    assert_eq!(
        ok,
        RefereeReply::Accepted {
            state: "verified".to_owned(),
            number: Some(7),
            collection: FIN_DEF.to_owned(),
            message: "Verified".to_owned()
        }
    );
    assert_eq!(
        finisher::parse_reply(404, r#"{"ok":false,"code":"NOT_FOUND"}"#),
        RefereeReply::NotFound
    );
    match finisher::parse_reply(
        409,
        r#"{"ok":false,"code":"ALREADY_CLAIMED","message":"Already printed (#4)"}"#,
    ) {
        RefereeReply::Refused {
            code,
            message,
            status,
        } => {
            assert_eq!((code.as_str(), status), ("ALREADY_CLAIMED", 409));
            assert_eq!(
                finisher::refusal_words(&code, &message, None, false),
                "You already claimed this game's Finisher NFT (#4)."
            );
        }
        other => panic!("{other:?}"),
    }
    // An older faucet with no referee, a rate limit and a busy faucet without a code.
    for (status, code) in [
        (405, "UNAVAILABLE"),
        (404, "UNAVAILABLE"),
        (429, "RATE_LIMITED"),
        (503, "BUSY"),
    ] {
        match finisher::parse_reply(status, "<html>") {
            RefereeReply::Refused { code: c, .. } => assert_eq!(c, code, "{status}"),
            other => panic!("{status}: {other:?}"),
        }
    }
    assert!(matches!(
        finisher::parse_reply(0, ""),
        RefereeReply::NoAnswer(_)
    ));
    assert!(matches!(
        finisher::parse_reply(500, "oops"),
        RefereeReply::NoAnswer(_)
    ));
    assert!(matches!(
        finisher::parse_reply(200, r#"{"ok":true,"state":"odd"}"#),
        RefereeReply::NoAnswer(_)
    ));
    // Every code has its own plain sentence.
    let codes = [
        "BAD_REQUEST",
        "NOT_ALLOWED_GAME",
        "REPLAY_FETCH",
        "REPLAY_REFUSED",
        "NOT_WON",
        "ALREADY_CLAIMED",
        "REPLAY_USED",
        "USED_CONTINUE",
        "NO_HOLDING",
        "RATE_LIMITED",
        "BUSY",
        "UNAVAILABLE",
    ];
    let mut seen = std::collections::BTreeSet::new();
    for c in codes {
        let w = finisher::refusal_words(c, "", Some(3), false);
        assert!(!w.contains(c), "{c}: {w}");
        assert!(w.ends_with('.'), "{c}: {w}");
        assert!(seen.insert(w), "{c} shares its sentence");
    }
    assert_eq!(
        finisher::refusal_words("WHATEVER", "Ask again\u{7}", None, false),
        "The referee refused this claim: Ask again"
    );
    assert_eq!(
        finisher::accepted_words("Gauntlet Run", "verified", Some(12), false),
        "Verified. Your Finisher NFT #12 is on its way: see Logos Pioneers → Collections."
    );
}

#[test]
fn a_new_run_reuses_what_was_paid_for() {
    let req = finisher::check_finish_params(&params(&replay_text(GAME, ROOT, "WON"))).unwrap();
    assert_eq!(
        finisher::plan_claim(None, &req),
        Plan::Claim {
            reuse_replay: false,
            reuse_holding: false
        }
    );
    let stored = FinisherClaim {
        game_id: GAME.to_owned(),
        root: format!("cid://{ROOT}"),
        replay_sha256: "00".repeat(32),
        replay_cid: REPLAY_CID.to_owned(),
        holding: HOLD.to_owned(),
        holding_open: true,
        last_code: "BUSY".to_owned(),
        ..Default::default()
    };
    // A stored run of the same game copy and an open holding are both reused: nothing to pay.
    assert_eq!(
        finisher::plan_claim(Some(&stored), &req),
        Plan::Claim {
            reuse_replay: true,
            reuse_holding: true
        }
    );
    assert_eq!(finisher::estimate_costs(4000, true, true), (0, 0));
    // Santa Run's 16,815-byte run at base fees of 8 paid 504,000 to 513,000; the cap reserved
    // about 2.76M.
    let (ls, lh) = finisher::likely_costs(16_815, false, false, 8, 8);
    assert!((500_000..530_000).contains(&(ls + lh)), "{ls} + {lh}");
    let (cs, ch) = finisher::estimate_costs(16_815, false, false);
    assert!((2_700_000..2_800_000).contains(&(cs + ch)), "{cs} + {ch}");
    assert_eq!(finisher::likely_costs(16_815, true, true, 8, 8), (0, 0));
    assert_eq!(finisher::likely_costs(16_815, false, true, 8, 8).1, 0);
    assert_eq!(
        finisher::estimate_costs(4000, false, false),
        (760_000 + 24 * 4000, 1_600_000)
    );
    // A run the referee refused for good is never sent again; a new run is stored instead.
    let mut spent = stored.clone();
    spent.last_code = "NOT_WON".to_owned();
    spent.replay_sha256 = req.replay_sha256.clone();
    assert!(matches!(
        finisher::plan_claim(Some(&spent), &req),
        Plan::Spent(_)
    ));
    spent.replay_sha256 = "11".repeat(32);
    assert_eq!(
        finisher::plan_claim(Some(&spent), &req),
        Plan::Claim {
            reuse_replay: false,
            reuse_holding: true
        }
    );
    // Accepted already: nothing new.
    let mut done = stored;
    done.state = "landed".to_owned();
    assert!(matches!(
        finisher::plan_claim(Some(&done), &req),
        Plan::Accepted(_)
    ));
}

// ── A whole claim ────────────────────────────────────────────────────────────

pub(crate) struct Fixture {
    pub(crate) dir: PathBuf,
    helper: PathBuf,
    log: PathBuf,
    pub(crate) chain: Chain,
    rpc: crate::tests::FakeServer,
    faucet: crate::tests::FakeServer,
    pub(crate) posts: Arc<AtomicUsize>,
    faucet_claims: Arc<AtomicUsize>,
    /// What the referee answers to the next POST (0 = BUSY, then verified).
    pub(crate) referee_landed: Arc<Mutex<bool>>,
}

fn write_exec(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

pub(crate) fn fixture(label: &str) -> Fixture {
    let dir = temp_dir(label);
    let chain = chain_with_finisher();
    let chain_bg = chain.clone();
    // The fake helper's "hang-bump" run moves the nonce (a send it never announced).
    let bumped = dir.join("nonce-bumped");
    let rpc = spawn_http_server(move |_, body| {
        let req: Value = serde_json::from_str(body).unwrap_or_default();
        if req["method"] == "getFeeState" {
            return (
                200,
                json!({ "result": { "height": 1, "base_fee_exec": 8, "base_fee_stor": 8 } })
                    .to_string(),
            );
        }
        if req["method"] == "getAccount" {
            let n = 14 + usize::from(bumped.exists());
            return (
                200,
                json!({ "result": { "nonce": n, "balance": 50_000_000u64 } }).to_string(),
            );
        }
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
    let posts = Arc::new(AtomicUsize::new(0));
    let faucet_claims = Arc::new(AtomicUsize::new(0));
    let landed = Arc::new(Mutex::new(false));
    let (posts_bg, claims_bg, landed_bg) = (posts.clone(), faucet_claims.clone(), landed.clone());
    // A games list without the game (as just after the referee restarted), while this file exists.
    let unlisted = dir.join("games-unlisted");
    // The game also lists a Completion collection (0.8.1), as the referee's list_games does.
    let with_completion = dir.join("games-completion");
    // The referee finds Continue in the run (USED_CONTINUE), while this file exists.
    let continued = dir.join("referee-continue");
    // 0.9.0: the row's `finisher` collection ("<definition> <config>" in this file), its
    // `min_pioneers` (this file's text), and a referee that has seen the run (REPLAY_USED).
    let finisher_target = dir.join("games-finisher");
    let min_pioneers = dir.join("games-min-pioneers");
    let replay_used = dir.join("referee-replay-used");
    let faucet = spawn_http_server(move |path, body| {
        if path.ends_with("/finisher/games") && unlisted.exists() {
            return (200, json!({ "games": [] }).to_string());
        }
        if path.ends_with("/finisher/games") {
            let mut row = json!({
                "game_id": GAME, "name": "gauntletrun", "title": "Gauntlet Run",
                "roots": [ROOT], "collection": FIN_DEF, "config": FIN_CONFIG, "minted": 1
            });
            if with_completion.exists() {
                row["completion"] = json!({
                    "mint_program": MINT_V4, "collection": CMP_DEF, "config": CMP_CONFIG,
                    "rule": "three-lives"
                });
            }
            if let Ok(t) = std::fs::read_to_string(&finisher_target) {
                let ids: Vec<&str> = t.split_whitespace().collect();
                row["finisher"] = json!({
                    "mint_program": MINT_V4, "collection": ids.first(), "config": ids.get(1)
                });
            }
            if let Ok(m) = std::fs::read_to_string(&min_pioneers) {
                row["min_pioneers"] = json!(m.trim());
            }
            return (200, json!({ "games": [row] }).to_string());
        }
        if path.contains("/finisher/status") {
            let n = posts_bg.load(Ordering::Relaxed);
            if n < 2 {
                return (404, json!({ "ok": false, "code": "NOT_FOUND" }).to_string());
            }
            let state = if *landed_bg.lock().unwrap() {
                "landed"
            } else {
                "sent"
            };
            // The referee has no failed state: a print that keeps failing stays sent/verified with its reason.
            let message = if state == "sent" {
                "You finished Gauntlet Run: the referee is waiting for its funds."
            } else {
                "You finished Gauntlet Run: your Finisher NFT is copy #2."
            };
            return (200, json!({ "ok": true, "state": state, "number": 2, "collection": FIN_DEF, "message": message }).to_string());
        }
        if path.ends_with("/finisher") {
            let sent: Value = serde_json::from_str(body).unwrap_or_default();
            assert_eq!(sent["game_id"], GAME);
            assert_eq!(sent["root"], ROOT, "the root as the referee lists it");
            assert_eq!(sent["replay_cid"], REPLAY_CID);
            // The opened holding (a second one, for a Completion claim after a Finisher one).
            assert!(
                sent["account"] == HOLD || sent["account"] == CMP_HOLD_LIVE,
                "the opened holding: {sent}"
            );
            if replay_used.exists() {
                posts_bg.fetch_add(1, Ordering::Relaxed);
                return (
                    409,
                    json!({ "ok": false, "code": "REPLAY_USED", "message": "This run was already used." }).to_string(),
                );
            }
            if continued.exists() {
                posts_bg.fetch_add(1, Ordering::Relaxed);
                return (
                    422,
                    json!({ "ok": false, "code": "USED_CONTINUE", "message": "This run used Continue, so it earns the Finisher NFT, not the Completion NFT." }).to_string(),
                );
            }
            let n = posts_bg.fetch_add(1, Ordering::Relaxed);
            if n == 0 {
                return (
                    503,
                    json!({ "ok": false, "code": "BUSY", "message": "busy" }).to_string(),
                );
            }
            return (200, json!({ "ok": true, "state": "verified", "number": 2, "collection": FIN_DEF, "message": "ok" }).to_string());
        }
        if path.contains("claim") {
            claims_bg.fetch_add(1, Ordering::Relaxed);
        }
        (404, json!({ "ok": false }).to_string())
    });
    let log = dir.join("helper-runs.txt");
    let helper = dir.join("fake-bin").join("pioneers");
    write_exec(
        &helper,
        &format!(
            r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo 'pioneers-cli 0.3.3'; exit 0; fi
sub=""; prev=""; wdir=""; replay=""; pinned=""; then_holding=""
for a in "$@"; do
  if [ "$prev" = "app" ]; then sub="$a"; fi
  if [ "$prev" = "--wallet-dir" ]; then wdir="$a"; fi
  if [ "$a" = "--replay" ]; then replay="replay"; fi
  # Helper 0.3.3 (0.8.2): pinned fees, no simulation.
  if [ "$a" = "--no-simulate" ]; then pinned="no-simulate"; fi
  if [ "$a" = "--then-open-holding" ]; then then_holding="then-open-holding"; fi
  prev="$a"
done
mkdir -p "${{wdir:-/tmp}}"; touch "${{wdir:-/tmp}}/storage.json"
echo "$sub $replay $pinned $then_holding" >> "{log}"
mode=$(cat "{dir}/holding-mode" 2>/dev/null)
acct_mode=$(cat "{dir}/new-account-mode" 2>/dev/null)
chunk_mode=$(cat "{dir}/chunk-mode" 2>/dev/null)
# The two failures seen live (0.7.2) when a send is simulated without RISC Zero's prover 3.1.0:
# none at all, and an older one (its message spans several lines).
no_r0vm="Failed to execute program: No such file or directory (os error 2)"
old_r0vm="Failed to execute program: Your installation of the r0vm server is not compatible with your host's risc0-zkvm crate.
Do one of the following to fix this issue:

* Run cargo risczero install

risc0-zkvm version: 3.1.0
r0vm server version: 3.0.5"
revert="The transaction reverts when simulated and would still pay its fee, so it was not sent"
# Helper 0.3.3's own balance check before the first send (nothing went out), and a sent piece
# that reverted on chain (paid, not stored).
short="Not enough LEZ: Public/{PUB} holds 1000, and this claim's sends may reserve up to 2400000. No transaction went out."
# A helper that announces its sends (0.7.2); "hang-old" plays one from before.
[ "$mode" = "hang-old" ] || echo "SENDS_MARKED 1" >&2
case "$sub" in
  ensure-wallet) echo '{{"public":"{PUB}","private":"{PRIV}","created":false}}' ;;
  new-public-account)
    case "$acct_mode" in
      slow) sleep 1.5 ;;
      hang) exec sleep 30 ;;
    esac
    if [ -f "{dir}/holding-2" ]; then echo '{{"account":"Public/{hold2}"}}'; exit 0; fi
    echo '{{"account":"Public/{HOLD}"}}' ;;
  chunk-upload)
    case "$chunk_mode" in
      no-r0vm) echo "FAILED: ChunkTech piece 0 send failed: $revert: $no_r0vm" >&2; exit 1 ;;
      old-r0vm) echo "FAILED: ChunkTech piece 0 send failed: $revert: $old_r0vm" >&2; exit 1 ;;
      short) echo "FAILED: $short" >&2; exit 1 ;;
      reverted) echo "SENDING_TX {tx}" >&2; echo "FAILED: REVERTED in block 41 (tx {tx}): the chunk program refused the piece" >&2; exit 1 ;;
    esac
    echo '{{"cid":"cid://{REPLAY_CID}","stored_size":300,"pieces":1}}' ;;
  holding-open)
    case "$mode" in
      no-r0vm) echo "FAILED: $revert: $no_r0vm" >&2; exit 1 ;;
      old-r0vm) echo "FAILED: $revert: $old_r0vm" >&2; exit 1 ;;
      short) echo "FAILED: $short" >&2; exit 1 ;;
      hang|hang-old) exec sleep 30 ;;
      hang-bump) touch "{dir}/nonce-bumped"; exec sleep 30 ;;
      cut) echo "SENDING_TX {tx}" >&2; touch "{dir}/at"; while [ ! -e "{dir}/release" ]; do sleep 0.05; done; exit 1 ;;
      hang-sent) echo "SENDING_TX {tx}" >&2; exec sleep 30 ;;
      timeout) echo "FAILED: Nothing was sent: the chain could not be read (get_account_view: Request timeout). Try again in a minute." >&2; exit 1 ;;
    esac
    echo '{{"holding":"{HOLD}","opened":true,"owns_copy":false,"tx":"{tx}","block":40,"fee_paid":"1200000"}}' ;;
  *) echo "unknown subcommand: $sub" >&2; exit 1 ;;
esac
"#,
            log = log.display(),
            dir = dir.display(),
            hold2 = CMP_HOLD_LIVE,
            tx = "cd".repeat(32),
        ),
    );
    write_exec(
        &dir.join("fake-bin").join("r0vm"),
        "#!/bin/sh\necho 'r0vm 3.1.0'\n",
    );
    Fixture {
        dir,
        helper,
        log,
        chain,
        rpc,
        faucet,
        posts,
        faucet_claims,
        referee_landed: landed,
    }
}

impl Fixture {
    fn core(&self) -> PioneersCore {
        let faucet = format!("{}/faucet/pioneers", self.faucet.url);
        PioneersCore::with_config(
            self.dir.clone(),
            v3_cfg(&self.rpc.url, &faucet),
            Some(self.helper.clone()),
        )
    }

    /// How the fake helper's `holding-open` behaves next ("" = it opens the holding).
    fn holding_mode(&self, mode: &str) {
        std::fs::write(self.dir.join("holding-mode"), mode).unwrap();
    }

    /// How the fake helper's `new-public-account` behaves next ("" = at once, "slow", "hang").
    fn new_account_mode(&self, mode: &str) {
        std::fs::write(self.dir.join("new-account-mode"), mode).unwrap();
    }

    /// How the fake helper's `chunk-upload` behaves next ("" = it stores the run record,
    /// "no-r0vm" / "old-r0vm" = a send's simulation fails for want of the prover, "short" = its
    /// balance check refuses before any send, "reverted" = a sent piece reverted).
    fn chunk_mode(&self, mode: &str) {
        std::fs::write(self.dir.join("chunk-mode"), mode).unwrap();
    }

    /// Takes RISC Zero's prover away (the fake r0vm beside the helper), or puts it back.
    fn r0vm_installed(&self, installed: bool) {
        let r0vm = self.dir.join("fake-bin").join("r0vm");
        if installed {
            write_exec(&r0vm, "#!/bin/sh\necho 'r0vm 3.1.0'\n");
        } else {
            let _ = std::fs::remove_file(r0vm);
        }
    }

    /// Whether the referee's games list leaves the game out (a 200 answer without it).
    fn game_unlisted(&self, unlisted: bool) {
        let flag = self.dir.join("games-unlisted");
        if unlisted {
            std::fs::write(flag, "1").unwrap();
        } else {
            let _ = std::fs::remove_file(flag);
        }
    }

    /// The same data folder with the referee unreachable (nothing listens there).
    fn core_referee_down(&self) -> PioneersCore {
        PioneersCore::with_config(
            self.dir.clone(),
            v3_cfg(&self.rpc.url, "http://127.0.0.1:9/faucet/pioneers"),
            Some(self.helper.clone()),
        )
    }

    /// The holding is open (empty) for the Finisher collection on chain.
    pub(crate) fn open_holding_on_chain(&self) {
        let mut empty = vec![2u8];
        empty.extend_from_slice(&bs58::decode(FIN_DEF).into_vec().unwrap());
        empty.push(0);
        self.chain
            .lock()
            .unwrap()
            .insert((HOLD.to_owned(), NFT.to_owned()), empty);
    }

    pub(crate) fn runs(&self, what: &str) -> usize {
        self.run_lines(what).len()
    }

    /// The fake helper's runs of `what`, each with the flags it was given (0.8.2).
    fn run_lines(&self, what: &str) -> Vec<String> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .filter(|l| l.starts_with(what))
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect()
    }

    /// A core with mint v4 on (0.8.1 Completion NFTs).
    pub(crate) fn core_v4(&self) -> PioneersCore {
        let faucet = format!("{}/faucet/pioneers", self.faucet.url);
        let mut cfg = v3_cfg(&self.rpc.url, &faucet);
        cfg.mint_program_v4 = MINT_V4.to_owned();
        PioneersCore::with_config(self.dir.clone(), cfg, Some(self.helper.clone()))
    }

    pub(crate) fn flag(&self, name: &str, on: bool) {
        let path = self.dir.join(name);
        if on {
            std::fs::write(path, "1").unwrap();
        } else {
            let _ = std::fs::remove_file(path);
        }
    }

    /// The referee printed Completion copy #2 into the holding, with the live copy's note.
    fn print_completion_copy(&self) {
        let mut copy = vec![2u8];
        copy.extend_from_slice(&bs58::decode(CMP_DEF).into_vec().unwrap());
        copy.push(1);
        let live = hex::decode(CMP_REC_HEX).unwrap();
        let mut rec = vec![2u8];
        rec.extend_from_slice(&bs58::decode(CMP_CONFIG).into_vec().unwrap());
        rec.extend_from_slice(&bs58::decode(HOLD).into_vec().unwrap());
        rec.extend_from_slice(&2u64.to_le_bytes());
        rec.extend_from_slice(&live[73..]);
        let mut chain = self.chain.lock().unwrap();
        chain.insert((HOLD.to_owned(), NFT.to_owned()), copy);
        chain.insert(
            (
                collections::copy_pda(MINT_V4, CMP_CONFIG, HOLD).unwrap(),
                MINT_V4.to_owned(),
            ),
            rec,
        );
        *self.referee_landed.lock().unwrap() = true;
    }

    /// The referee printed the live Completion copy #1 into the second holding: the very bytes
    /// read from the testnet.
    fn print_live_completion_copy(&self) {
        let mut chain = self.chain.lock().unwrap();
        chain.insert(
            (CMP_HOLD_LIVE.to_owned(), NFT.to_owned()),
            hex::decode(CMP_HOLD_HEX).unwrap(),
        );
        chain.insert(
            (CMP_REC_LIVE.to_owned(), MINT_V4.to_owned()),
            hex::decode(CMP_REC_HEX).unwrap(),
        );
        *self.referee_landed.lock().unwrap() = true;
    }

    /// Writes a fixture file the fake referee reads (0.9.0: `games-finisher`, `games-min-pioneers`).
    pub(crate) fn write(&self, name: &str, text: &str) {
        std::fs::write(self.dir.join(name), text).unwrap();
    }

    /// The referee printed copy #2 into the holding.
    pub(crate) fn print_copy(&self) {
        let mut copy = vec![2u8];
        copy.extend_from_slice(&bs58::decode(FIN_DEF).into_vec().unwrap());
        copy.push(1);
        let mut rec = vec![1u8];
        rec.extend_from_slice(&bs58::decode(FIN_CONFIG).into_vec().unwrap());
        rec.extend_from_slice(&bs58::decode(HOLD).into_vec().unwrap());
        rec.extend_from_slice(&2u64.to_le_bytes());
        let mut chain = self.chain.lock().unwrap();
        chain.insert((HOLD.to_owned(), NFT.to_owned()), copy);
        chain.insert(
            (
                collections::copy_pda(MINT_V3, FIN_CONFIG, HOLD).unwrap(),
                MINT_V3.to_owned(),
            ),
            rec,
        );
        *self.referee_landed.lock().unwrap() = true;
    }
}

pub(crate) fn call(core: &mut PioneersCore, op: &str, args: &Value) -> Value {
    serde_json::from_str(&core.finisher(&Caller::Host, op, &args.to_string())).unwrap()
}

pub(crate) fn wait_job(core: &mut PioneersCore, started: &Value) -> Value {
    assert_eq!(started["ok"], true, "{started}");
    let id = started["job_id"].as_str().unwrap().to_owned();
    for _ in 0..400 {
        let v: Value = serde_json::from_str(&core.job(&id)).unwrap();
        if v["state"].as_str() != Some("running") {
            return v;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("job {id} did not finish");
}

#[cfg(unix)]
#[test]
fn a_finisher_claim_runs_end_to_end_and_a_retry_pays_nothing_twice() {
    let fx = fixture("e2e");
    let mut core = fx.core();
    let run = replay_text(GAME, ROOT, "WON");

    // The sheet: the costs, from the main Pioneers account, before anything is paid.
    let quote = call(&mut core, "quote", &params(&run));
    assert_eq!(quote["ok"], true, "{quote}");
    assert_eq!(quote["already"], false);
    assert_eq!(quote["title"], "Gauntlet Run");
    assert!(
        quote["left_answer"].is_null(),
        "nothing paid yet: leaving is \"cancelled\""
    );
    assert_eq!(quote["account"], PUB);
    assert_eq!(quote["balance"], "50000000");
    assert_eq!(quote["enough"], true);
    let storage = 760_000 + 24 * run.len() as u128;
    assert_eq!(quote["costs"]["storage"], storage.to_string());
    assert_eq!(quote["costs"]["holding"], "1600000");
    assert_eq!(quote["costs"]["total"], (storage + 1_600_000).to_string());
    // "about X (at most Y)": the cap stays, the likely cost is the measured use at base fee 8.
    assert_eq!(quote["costs"]["at_most"], quote["costs"]["total"]);
    let (ls, lh) = finisher::likely_costs(run.len() as u64, false, false, 8, 8);
    assert_eq!(quote["costs"]["likely_storage"], ls.to_string());
    assert_eq!(quote["costs"]["likely_holding"], lh.to_string());
    assert_eq!(quote["costs"]["likely_total"], (ls + lh).to_string());
    assert_eq!(quote["costs"]["base_fee_exec"], 8);
    assert!(ls + lh < storage + 1_600_000);
    assert_eq!(quote["collection"]["copies"], 100_000);
    assert_eq!(
        fx.runs("chunk-upload") + fx.runs("holding-open"),
        0,
        "a quote pays nothing"
    );

    // Approved: the run is stored, the holding opened, the referee asked. It is busy.
    let started: Value = serde_json::from_str(&core.start(
        &Caller::Host,
        "finisher_claim",
        &params(&run).to_string(),
    ))
    .unwrap();
    let job = wait_job(&mut core, &started);
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(job["result"]["code"], "BUSY", "{job}");
    assert_eq!(job["result"]["can_retry"], true, "{job}");
    assert_eq!(job["result"]["replay_cid"], REPLAY_CID, "{job}");
    // Paid for already: LNS Browser hears "working", never a refusal.
    assert_eq!(job["result"]["answer"]["ok"], true, "{job}");
    assert_eq!(job["result"]["answer"]["state"], "working", "{job}");
    assert_eq!(fx.runs("chunk-upload replay"), 1);
    assert_eq!(fx.runs("new-public-account"), 1);
    assert_eq!(fx.runs("holding-open"), 1);
    let claims = call(&mut core, "claims", &json!({}));
    assert_eq!(claims["claims"][0]["holding_open"], true, "{claims}");
    assert_eq!(claims["claims"][0]["can_retry"], true, "{claims}");

    // The same run handed over again costs nothing: both are reused.
    let again = call(&mut core, "quote", &params(&run));
    assert_eq!(again["costs"]["total"], "0", "{again}");
    assert_eq!(again["reuse_replay"], true);

    // Try again: nothing stored or opened a second time; the referee accepts.
    let started: Value = serde_json::from_str(&core.start(
        &Caller::Host,
        "finisher_claim",
        &json!({ "game_id": GAME, "resume": "true" }).to_string(),
    ))
    .unwrap();
    let job = wait_job(&mut core, &started);
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(job["result"]["state"], "verified", "{job}");
    assert_eq!(job["result"]["number"], 2, "{job}");
    assert_eq!(
        job["words"],
        "Verified. Your Finisher NFT #2 is on its way: see Logos Pioneers → Collections."
    );
    assert_eq!(fx.runs("chunk-upload"), 1, "stored once");
    assert_eq!(fx.runs("holding-open"), 1, "opened once");
    assert_eq!(fx.runs("new-public-account"), 1);
    assert_eq!(fx.posts.load(Ordering::Relaxed), 2);

    // Polling: the referee says sent, the chain has nothing yet.
    let st = call(&mut core, "status", &json!({ "game_id": GAME }));
    assert_eq!(st["claim"]["state"], "sent", "{st}");
    assert_eq!(
        st["claim"]["note"], "You finished Gauntlet Run: the referee is waiting for its funds.",
        "the referee's own words while it is on its way: {st}"
    );
    // Printed: the copy is checked on chain and shows under "Your copies".
    fx.print_copy();
    let st = call(&mut core, "status", &json!({ "game_id": GAME }));
    assert_eq!(st["claim"]["state"], "landed", "{st}");
    assert_eq!(st["claim"]["number"], 2, "{st}");
    assert_eq!(st["claim"]["note"], "", "{st}");
    let held: Value = serde_json::from_str(&core.collections_state()).unwrap();
    let copy = &held["copies"][0];
    assert_eq!(copy["config"], FIN_CONFIG, "{held}");
    assert_eq!(copy["holding"], HOLD);
    assert_eq!(copy["copy_number"], 2);
    assert_eq!(copy["verified_on_chain"], true);

    // Another finished run later: already held, nothing to pay or send.
    let later = call(
        &mut core,
        "quote",
        &params(&replay_text(GAME, ROOT, "WON").replace("120", "121")),
    );
    assert_eq!(later["ok"], true, "{later}");
    assert_eq!(later["already"], true, "{later}");
    assert_eq!(
        later["message"],
        "You already claimed this game's Finisher NFT (#2)."
    );
    assert_eq!(later["answer"]["state"], "landed", "{later}");
    assert_eq!(later["answer"]["number"], "2", "{later}");
    let refused: Value = serde_json::from_str(&core.start(
        &Caller::Host,
        "finisher_claim",
        &params(&run).to_string(),
    ))
    .unwrap();
    assert!(refused["already"].is_object(), "{refused}");
    assert_eq!(fx.posts.load(Ordering::Relaxed), 2, "no third ask");

    // Only the owner app may claim.
    let other = Caller::App("someone_else".to_owned());
    let denied: Value =
        serde_json::from_str(&core.finisher(&other, "quote", &params(&run).to_string())).unwrap();
    assert_eq!(denied["ok"], false, "{denied}");
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn a_quote_refuses_plainly_before_anything_is_paid() {
    let fx = fixture("quote-refusals");
    let mut core = fx.core();
    // A game the referee doesn't list.
    let other_game = "00112233445566778899aabbccddeeff";
    let mut p = params(&replay_text(other_game, ROOT, "WON"));
    p["game_id"] = json!(other_game);
    let q = call(&mut core, "quote", &p);
    assert_eq!(
        (q["ok"].clone(), q["message"].clone()),
        (json!(false), json!(finisher::NOT_A_GAME_WORDS))
    );
    // A copy of the game the referee doesn't know.
    let mut p = params(&replay_text(GAME, "zUnknownRoot", "WON"));
    p["game_root"] = json!("zUnknownRoot");
    let q = call(&mut core, "quote", &p);
    assert_eq!(q["message"], finisher::WRONG_ROOT_WORDS, "{q}");
    // Too long.
    let long = format!(
        r#"{{"format":"lns-game-replay/1","game_id":"{GAME}","root":"{ROOT}","end":{{"status":"WON"}},"pad":"{}"}}"#,
        "a".repeat(finisher::MAX_REPLAY_CHARS)
    );
    let q = call(&mut core, "quote", &params(&long));
    assert_eq!(q["ok"], false);
    assert!(q["message"].as_str().unwrap().contains("65536"), "{q}");
    // Mint v3 not set on this network.
    let faucet = format!("{}/faucet/pioneers", fx.faucet.url);
    let mut cfg = v3_cfg(&fx.rpc.url, &faucet);
    cfg.mint_program_v3 = String::new();
    let mut off = PioneersCore::with_config(fx.dir.clone(), cfg, Some(fx.helper.clone()));
    let q = call(&mut off, "quote", &params(&replay_text(GAME, ROOT, "WON")));
    assert_eq!(q["message"], crate::jobs::FINISHER_OFF_WORDS);
    // Pioneers just opened and its helper isn't in place yet: the app asks again shortly.
    let fresh = fx.dir.join("no-helper-yet");
    std::fs::create_dir_all(&fresh).unwrap();
    let mut early = PioneersCore::with_config(fresh, v3_cfg(&fx.rpc.url, &faucet), None);
    let q = call(
        &mut early,
        "quote",
        &params(&replay_text(GAME, ROOT, "WON")),
    );
    assert_eq!(
        (q["ok"].clone(), q["retry_soon"].clone()),
        (json!(false), json!(true)),
        "{q}"
    );
    assert_eq!(fx.runs("chunk-upload") + fx.runs("holding-open"), 0);
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn the_finisher_collection_lists_with_no_claim_and_a_claim_of_it_is_refused() {
    let fx = fixture("list-and-refuse");
    let faucet = format!("{}/faucet/pioneers", fx.faucet.url);
    let cfg = v3_cfg(&fx.rpc.url, &faucet);
    // The faucet's /collections answers 404 in this stub, so give it a list route of its own.
    let list_faucet = spawn_http_server(move |path, _| {
        if path.ends_with("/finisher/games") {
            return (
                200,
                json!({ "games": [{
                    "game_id": GAME, "name": "gauntletrun", "title": "Gauntlet Run",
                    "roots": [ROOT], "collection": FIN_DEF, "config": FIN_CONFIG, "minted": 1
                }]})
                .to_string(),
            );
        }
        (
            200,
            json!({ "collections": [{ "config": FIN_CONFIG }] }).to_string(),
        )
    });
    let list = collections::fetch_and_verify_collections(&cfg, &list_faucet.url);
    assert_eq!(list["ok"], true, "{list}");
    assert_eq!(list["finisher_games"], 1, "{list}");
    let cols = list["collections"].as_array().unwrap();
    assert_eq!(cols.len(), 1, "listed in both lists, shown once: {list}");
    assert_eq!(cols[0]["finisher"]["title"], "Gauntlet Run");
    assert_eq!(cols[0]["copies"], 100_000);
    // An older faucet (no games route): the list still works, with no Finisher collections.
    let old_faucet = spawn_http_server(move |path, _| {
        if path.contains("/finisher") {
            return (405, "Method Not Allowed".to_owned());
        }
        (200, json!({ "collections": [] }).to_string())
    });
    let list = collections::fetch_and_verify_collections(&cfg, &old_faucet.url);
    assert_eq!(list["ok"], true, "{list}");
    assert_eq!(list["finisher_games"], 0);

    // A claim of a collection with a minter is refused before the faucet is asked.
    let marker = collections::actor_marker_pda(ROOM, REFEREE).unwrap();
    let mut m = vec![1u8];
    m.extend_from_slice(&[0x51u8; 40]);
    fx.chain
        .lock()
        .unwrap()
        .insert((marker, ROOM.to_owned()), m);
    let mut core = fx.core();
    let started: Value = serde_json::from_str(&core.start(
        &Caller::Host,
        "collection_claim",
        &json!({ "config": FIN_CONFIG }).to_string(),
    ))
    .unwrap();
    let job = wait_job(&mut core, &started);
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(job["error"], collections::MINTER_COLLECTION_WORDS, "{job}");
    assert_eq!(
        fx.faucet_claims.load(Ordering::Relaxed),
        0,
        "the faucet was not asked"
    );
    let _ = std::fs::remove_dir_all(&fx.dir);
}

// ── The answer contract and a hung step (0.7.2, after the first live claim) ──

/// Words a person may read: none of the app's insides.
fn assert_plain(words: &str) {
    for inside in [
        "helper",
        "status None",
        "exited",
        "Some(",
        "None",
        "rpc",
        "RPC",
    ] {
        assert!(!words.contains(inside), "{inside:?} in {words:?}");
    }
}

pub(crate) fn start(core: &mut PioneersCore, args: &Value) -> Value {
    serde_json::from_str(&core.start(&Caller::Host, "finisher_claim", &args.to_string())).unwrap()
}

/// Short Finisher step limits, so a hung step is stopped within the test's wait.
fn quick_limits(core: &mut PioneersCore) {
    // The holding's limit covers the new account and the reads too (0.7.2): room for a loaded
    // machine running every test at once.
    core.jobs.set_step_limits(crate::jobs::StepLimits {
        holding_open: Duration::from_millis(6000),
        upload_base: Duration::from_millis(1500),
        upload_per_piece: Duration::from_millis(500),
        tx_wait: Duration::from_millis(500),
    });
}

#[test]
fn every_answer_has_a_state_and_turns_working_once_anything_was_started() {
    let check = |v: &Value| {
        for k in ["state", "message", "replay_cid", "number"] {
            assert!(v[k].is_string(), "{k} is a string: {v}");
        }
        assert!(v["ok"].is_boolean(), "{v}");
    };
    // Nothing started: a refusal.
    let mut c = FinisherClaim {
        game_id: GAME.to_owned(),
        ..Default::default()
    };
    let a = finisher::claim_answer(&c, finisher::GAMES_UNREACHABLE_WORDS);
    check(&a);
    assert_eq!(
        (a["ok"].clone(), a["state"].clone()),
        (json!(false), json!("refused"))
    );
    assert_eq!(a["number"], "");
    // The upload started: never a refusal again, and the words say where it goes on.
    c.upload_started = true;
    let a = finisher::claim_answer(&c, crate::jobs::UPLOAD_NO_ANSWER_WORDS);
    check(&a);
    assert_eq!(
        (a["ok"].clone(), a["state"].clone()),
        (json!(true), json!("working"))
    );
    assert!(
        a["message"]
            .as_str()
            .unwrap()
            .contains("Logos Pioneers → Collections"),
        "{a}"
    );
    // A referee refusal after paying (a run it says was not a win) is still ok: true, working.
    let mut paid = c.clone();
    paid.replay_cid = REPLAY_CID.to_owned();
    paid.holding = HOLD.to_owned();
    paid.holding_open = true;
    paid.submitted = true;
    paid.last_code = "NOT_WON".to_owned();
    let words = finisher::refusal_words("NOT_WON", "", None, false);
    let a = finisher::claim_answer(&paid, &words);
    assert_eq!(
        (a["ok"].clone(), a["state"].clone()),
        (json!(true), json!("working")),
        "{a}"
    );
    assert_eq!(a["replay_cid"], REPLAY_CID);
    // Accepted: its own state and the copy number, as a string.
    paid.state = "verified".to_owned();
    paid.number = 2;
    let a = finisher::claim_answer(&paid, "Verified.");
    check(&a);
    assert_eq!(
        (a["ok"].clone(), a["state"].clone(), a["number"].clone()),
        (json!(true), json!("verified"), json!("2"))
    );
    for s in ["sent", "landed"] {
        paid.state = s.to_owned();
        assert_eq!(finisher::claim_answer(&paid, "x")["state"], s);
    }
    let r = finisher::refused_answer(finisher::NOT_A_GAME_WORDS);
    assert_eq!(
        (r["ok"].clone(), r["state"].clone()),
        (json!(false), json!("refused"))
    );
}

#[test]
fn the_run_records_root_must_be_listed_exactly() {
    let g = game();
    assert_eq!(g.replay_root_refusal(ROOT), None);
    assert_eq!(
        g.replay_root_refusal(&format!("cid://{ROOT}")),
        Some(finisher::REPLAY_ROOT_FORM_WORDS)
    );
    assert_eq!(
        g.replay_root_refusal(&format!(" {ROOT}")),
        Some(finisher::REPLAY_ROOT_FORM_WORDS)
    );
    assert_eq!(
        g.replay_root_refusal("zSomeOtherRoot"),
        Some(finisher::WRONG_ROOT_WORDS)
    );
    assert_plain(finisher::REPLAY_ROOT_FORM_WORDS);
    assert!(finisher::REPLAY_ROOT_FORM_WORDS.contains("Nothing was paid"));
}

#[cfg(unix)]
#[test]
fn a_cid_form_or_unlisted_root_is_refused_before_anything_is_paid() {
    let fx = fixture("root-exact");
    let mut core = fx.core();
    // The run names its game copy as cid://… (the game_root param may): refused at the sheet.
    let cid_run = replay_text(GAME, &format!("cid://{ROOT}"), "WON");
    let q = call(&mut core, "quote", &params(&cid_run));
    assert_eq!(q["ok"], false, "{q}");
    assert_eq!(q["message"], finisher::REPLAY_ROOT_FORM_WORDS);
    assert_eq!(
        (q["answer"]["ok"].clone(), q["answer"]["state"].clone()),
        (json!(false), json!("refused"))
    );
    // Started anyway (skipping the sheet): refused by the job before the upload.
    let started = start(&mut core, &params(&cid_run));
    let job = wait_job(&mut core, &started);
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(job["error"], finisher::REPLAY_ROOT_FORM_WORDS, "{job}");
    assert_eq!(job["result"]["answer"]["ok"], false, "{job}");
    // An unlisted root.
    let mut p = params(&replay_text(GAME, "zUnlistedRoot", "WON"));
    p["game_root"] = json!("zUnlistedRoot");
    let q = call(&mut core, "quote", &p);
    assert_eq!(q["message"], finisher::WRONG_ROOT_WORDS, "{q}");
    assert_eq!(q["answer"]["state"], "refused");
    assert_eq!(
        fx.runs("chunk-upload") + fx.runs("holding-open") + fx.runs("new-public-account"),
        0,
        "nothing paid"
    );
    assert_eq!(fx.posts.load(Ordering::Relaxed), 0);
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn a_hung_holding_open_is_stopped_and_try_again_pays_nothing_twice() {
    let fx = fixture("hung-holding");
    let mut core = fx.core();
    quick_limits(&mut core);
    let run = replay_text(GAME, ROOT, "WON");
    fx.holding_mode("hang");
    let t0 = std::time::Instant::now();
    let started = start(&mut core, &params(&run));
    assert_eq!(started["ok"], true, "{started}");

    // While it runs, the same game asked again starts nothing new.
    std::thread::sleep(Duration::from_millis(400));
    let q = call(&mut core, "quote", &params(&run));
    assert_eq!(q["already"], true, "{q}");
    assert_eq!(q["message"], finisher::ALREADY_WORKING_WORDS);
    assert_eq!(
        (q["answer"]["ok"].clone(), q["answer"]["state"].clone()),
        (json!(true), json!("working"))
    );
    let again = start(&mut core, &params(&run));
    assert_eq!(again["reused_running"], true, "{again}");
    assert_eq!(again["job_id"], started["job_id"]);
    assert_eq!(again["answer"]["state"], "working");
    assert_eq!(again["answer"]["message"], finisher::ALREADY_WORKING_WORDS);
    // The game id in any letter case is the same game.
    let mut upper = params(&run);
    upper["game_id"] = json!(GAME.to_ascii_uppercase());
    assert_eq!(start(&mut core, &upper)["reused_running"], true);

    // Stopped at its limit, with plain words that are true: nothing went out (no send, and the
    // nonce did not move).
    let job = wait_job(&mut core, &started);
    assert!(t0.elapsed() < Duration::from_secs(9), "{:?}", t0.elapsed());
    assert_eq!(job["state"], "failed", "{job}");
    let words = job["error"].as_str().unwrap();
    assert_eq!(words, crate::jobs::HOLDING_NO_ANSWER_UNPAID_WORDS);
    assert_plain(words);
    // The run record was paid for already: the answer is ok: true, still working.
    let answer = &job["result"]["answer"];
    assert_eq!(
        (answer["ok"].clone(), answer["state"].clone()),
        (json!(true), json!("working")),
        "{job}"
    );
    assert_eq!(answer["replay_cid"], REPLAY_CID);
    assert_plain(answer["message"].as_str().unwrap());
    assert_eq!(job["result"]["can_retry"], true, "{job}");
    assert_eq!((fx.runs("chunk-upload"), fx.runs("holding-open")), (1, 1));

    // Try again: the run record is not stored twice; the holding opens; the referee is asked.
    fx.holding_mode("");
    let started = start(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    let job = wait_job(&mut core, &started);
    assert_eq!(fx.runs("chunk-upload"), 1, "stored once");
    assert_eq!(fx.runs("holding-open"), 2);
    assert_eq!(fx.runs("new-public-account"), 1, "the same holding");
    assert_eq!(job["result"]["code"], "BUSY", "{job}");
    assert_eq!(job["result"]["answer"]["state"], "working");
    let started = start(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    let job = wait_job(&mut core, &started);
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(job["result"]["answer"]["state"], "verified");
    assert_eq!(job["result"]["answer"]["number"], "2");
    assert_eq!(fx.runs("holding-open"), 2, "opened once, never paid twice");
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn a_stopped_step_that_may_have_sent_never_says_nothing_was_paid() {
    let fx = fixture("hung-sent");
    let mut core = fx.core();
    quick_limits(&mut core);
    let run = replay_text(GAME, ROOT, "WON");
    // Sent, then no answer: it may still land.
    fx.holding_mode("hang-sent");
    let started = start(&mut core, &params(&run));
    let job = wait_job(&mut core, &started);
    assert_eq!(
        job["error"],
        crate::jobs::HOLDING_NO_ANSWER_MAYBE_WORDS,
        "{job}"
    );
    assert!(!job["error"].as_str().unwrap().contains("Nothing was paid"));
    // No send line, but the nonce moved: maybe.
    fx.holding_mode("hang-bump");
    let started = start(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    let job = wait_job(&mut core, &started);
    assert_eq!(
        job["error"],
        crate::jobs::HOLDING_NO_ANSWER_MAYBE_WORDS,
        "{job}"
    );
    // A helper from before 0.7.2 (it doesn't announce its sends): no proof, so maybe.
    fx.holding_mode("hang-old");
    let started = start(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    let job = wait_job(&mut core, &started);
    assert_eq!(
        job["error"],
        crate::jobs::HOLDING_NO_ANSWER_MAYBE_WORDS,
        "{job}"
    );
    // The chain could not be read at all and nothing went out this time, but an earlier send may
    // still land: never "nothing was paid" (0.7.2).
    fx.holding_mode("timeout");
    let started = start(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    let job = wait_job(&mut core, &started);
    assert_eq!(
        job["error"],
        crate::jobs::HOLDING_NO_ANSWER_MAYBE_WORDS,
        "{job}"
    );
    assert!(saved(&fx.dir, GAME).holding_maybe_sent);
    // With no earlier send, the helper's own "nothing was sent" is told plainly.
    let fresh = fixture("hung-sent-fresh");
    let mut fresh_core = fresh.core();
    quick_limits(&mut fresh_core);
    fresh.holding_mode("timeout");
    let started = start(&mut fresh_core, &params(&run));
    let job = wait_job(&mut fresh_core, &started);
    assert_eq!(
        job["error"],
        crate::jobs::HOLDING_NO_ANSWER_UNPAID_WORDS,
        "{job}"
    );
    assert_plain(job["error"].as_str().unwrap());
    // The sheet may say so of this step; LNS Browser's answer never says nothing was paid once
    // the run record was.
    let answer = job["result"]["answer"]["message"].as_str().unwrap();
    assert_eq!(job["result"]["answer"]["state"], "working", "{job}");
    assert!(!answer.contains("Nothing was paid"), "{answer}");
    let _ = std::fs::remove_dir_all(&fresh.dir);
    // It went through after all: the holding is open on chain, so the claim carries on.
    fx.holding_mode("hang-sent");
    fx.open_holding_on_chain();
    let started = start(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    let job = wait_job(&mut core, &started);
    assert_eq!(
        job["result"]["code"], "BUSY",
        "the referee was asked: {job}"
    );
    let claims = call(&mut core, "claims", &json!({}));
    assert_eq!(claims["claims"][0]["holding_open"], true, "{claims}");
    assert_eq!(fx.runs("chunk-upload"), 1);
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
/// A game claim killed while its holding was being opened (0.8.3): it is known as maybe sent, and
/// says so instead of nothing.
#[cfg(unix)]
#[test]
fn a_holding_open_cut_off_by_a_kill_is_known_after_the_restart() {
    let fx = fixture("cut-holding");
    fx.holding_mode("cut");
    let run = replay_text(GAME, ROOT, "WON");
    let mut core = fx.core();
    let started = start(&mut core, &params(&run));
    assert_eq!(started["ok"], true, "{started}");
    crate::tests::wait_for_file(&fx.dir.join("at"));
    fx.holding_mode("");
    let copy = fx.dir.join("reopened-1");
    crate::tests::copy_data(&fx.dir, &copy);
    let faucet = format!("{}/faucet/pioneers", fx.faucet.url);
    let cfg = v3_cfg(&fx.rpc.url, &faucet);
    let mut core = PioneersCore::with_config(copy.clone(), cfg, Some(fx.helper.clone()));
    let c = saved(&copy, GAME);
    assert!(c.holding_maybe_sent && !c.holding_open, "{c:?}");
    let claims = call(&mut core, "claims", &json!({}));
    let words = claims["claims"][0]["message"].as_str().unwrap();
    assert!(words.contains("It may still go through"), "{claims}");
    assert_eq!(claims["claims"][0]["can_retry"], true, "{claims}");
    // Try again goes on with the same holding.
    let started = start(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    let _ = wait_job(&mut core, &started);
    let c = saved(&copy, GAME);
    assert!(c.holding_open && !c.holding_maybe_sent, "{c:?}");
    assert_eq!(c.holding, HOLD);
    let _ = std::fs::write(fx.dir.join("release"), "1");
}

#[test]
fn a_game_already_held_answers_landed_with_its_number_and_pays_nothing() {
    let fx = fixture("held");
    let mut core = fx.core();
    let run = replay_text(GAME, ROOT, "WON");
    // Copy #2 is under "Your copies" already (claimed by an earlier version, say), and no
    // claim is saved.
    let _ = crate::collections::CollectionsLocalState::update(&fx.dir, |st| {
        st.record_copy(crate::collections::HeldCopyRecord {
            config: FIN_CONFIG.to_owned(),
            definition: FIN_DEF.to_owned(),
            name: "Gauntlet Run Finishers".to_owned(),
            uri: String::new(),
            holding: HOLD.to_owned(),
            copy_number: 2,
            tx: String::new(),
            block: 0,
            mint_program: MINT_V3.to_owned(),
            records_copies: true,
            ..Default::default()
        })
    });
    let q = call(&mut core, "quote", &params(&run));
    assert_eq!(q["already"], true, "{q}");
    assert_eq!(q["title"], "Gauntlet Run", "named by the referee: {q}");
    assert_eq!(
        q["message"],
        "You already claimed this game's Finisher NFT (#2)."
    );
    let a = &q["answer"];
    assert_eq!(
        (a["ok"].clone(), a["state"].clone(), a["number"].clone()),
        (json!(true), json!("landed"), json!("2")),
        "{q}"
    );
    // And a start (no sheet) says the same and sends nothing.
    let s = start(&mut core, &params(&run));
    assert_eq!(s["answer"]["state"], "landed", "{s}");
    assert_eq!(
        fx.runs("chunk-upload") + fx.runs("holding-open") + fx.runs("new-public-account"),
        0
    );
    assert_eq!(fx.posts.load(Ordering::Relaxed), 0);
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn the_same_run_asked_again_after_it_was_paid_for_is_never_answered_refused() {
    let fx = fixture("same-run");
    let mut core = fx.core();
    let run = replay_text(GAME, ROOT, "WON");
    let req = finisher::check_finish_params(&params(&run)).unwrap();
    // The referee refused this run after it was stored and the holding opened.
    let words = finisher::refusal_words("NOT_WON", "", None, false);
    crate::finisher::FinisherLocalState::update_claim(&fx.dir, GAME, |slot| {
        *slot = Some(FinisherClaim {
            game_id: GAME.to_owned(),
            root: format!("cid://{ROOT}"),
            replay_root: ROOT.to_owned(),
            replay_sha256: req.replay_sha256.clone(),
            replay_cid: REPLAY_CID.to_owned(),
            upload_started: true,
            holding: HOLD.to_owned(),
            holding_open: true,
            submitted: true,
            last_code: "NOT_WON".to_owned(),
            message: words.clone(),
            ..Default::default()
        })
    })
    .unwrap();
    let q = call(&mut core, "quote", &params(&run));
    assert_eq!(q["ok"], false, "the sheet shows the refusal: {q}");
    assert_eq!(
        (q["answer"]["ok"].clone(), q["answer"]["state"].clone()),
        (json!(true), json!("working")),
        "{q}"
    );
    let s = start(&mut core, &params(&run));
    assert_eq!(s["answer"]["state"], "working", "{s}");
    assert_eq!(
        fx.runs("chunk-upload") + fx.runs("holding-open"),
        0,
        "never sent again"
    );

    // Landed already: answered from the saved claim, even with the referee unreachable.
    crate::finisher::FinisherLocalState::update_claim(&fx.dir, GAME, |slot| {
        let c = slot.as_mut().unwrap();
        c.state = "landed".to_owned();
        c.number = 2;
        c.last_code = String::new();
    })
    .unwrap();
    let mut offline = PioneersCore::with_config(
        fx.dir.clone(),
        v3_cfg(&fx.rpc.url, "http://127.0.0.1:9/faucet/pioneers"),
        Some(fx.helper.clone()),
    );
    let q = call(&mut offline, "quote", &params(&run));
    assert_eq!(q["already"], true, "{q}");
    assert_eq!(
        (q["answer"]["state"].clone(), q["answer"]["number"].clone()),
        (json!("landed"), json!("2")),
        "{q}"
    );
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn a_claim_the_referee_lost_is_sent_again_and_never_on_its_way_for_ever() {
    let fx = fixture("lost");
    let mut core = fx.core();
    let run = replay_text(GAME, ROOT, "WON");
    let req = finisher::check_finish_params(&params(&run)).unwrap();
    std::fs::create_dir_all(finisher::replay_path(&fx.dir, GAME).parent().unwrap()).unwrap();
    std::fs::write(finisher::replay_path(&fx.dir, GAME), &run).unwrap();
    // Verified earlier; the referee's status now answers 404 (this stub: until two posts).
    crate::finisher::FinisherLocalState::update_claim(&fx.dir, GAME, |slot| {
        *slot = Some(FinisherClaim {
            game_id: GAME.to_owned(),
            title: "Gauntlet Run".to_owned(),
            root: format!("cid://{ROOT}"),
            replay_root: ROOT.to_owned(),
            replay_sha256: req.replay_sha256.clone(),
            replay_cid: REPLAY_CID.to_owned(),
            upload_started: true,
            holding: HOLD.to_owned(),
            holding_open: true,
            submitted: true,
            state: "verified".to_owned(),
            number: 2,
            config: FIN_CONFIG.to_owned(),
            definition: FIN_DEF.to_owned(),
            ..Default::default()
        })
    })
    .unwrap();
    let set_verified = |resubmitted_ms: u64| {
        crate::finisher::FinisherLocalState::update_claim(&fx.dir, GAME, |slot| {
            let c = slot.as_mut().unwrap();
            c.state = "verified".to_owned();
            c.number = 2;
            c.last_code = String::new();
            c.resubmitted_ms = resubmitted_ms;
        })
        .unwrap();
    };
    // A repeated request only asks: the claim is marked lost (no POST from the quote), and the
    // sheet offers it again at no cost (the run record and the holding are paid for).
    let q = call(&mut core, "quote", &params(&run));
    assert_eq!(
        fx.posts.load(Ordering::Relaxed),
        0,
        "the quote never sends: {q}"
    );
    assert_eq!(q["already"], false, "no longer on its way: {q}");
    assert_eq!(q["costs"]["total"], "0", "both already paid for: {q}");
    // Leaving this sheet answers "working": something was paid already.
    assert_eq!(q["left_answer"]["ok"], true, "{q}");
    assert_eq!(q["left_answer"]["state"], "working", "{q}");
    assert_eq!(
        q["left_answer"]["message"],
        finisher::LEFT_PAID_WORDS,
        "{q}"
    );
    let claims = call(&mut core, "claims", &json!({}));
    assert_eq!(
        claims["claims"][0]["message"],
        finisher::CLAIM_LOST_WORDS,
        "{claims}"
    );
    assert_eq!(claims["claims"][0]["can_retry"], true, "{claims}");

    // A status check sends the same run record and holding again, in the background; the
    // referee is busy: Try again.
    set_verified(0);
    let st = call(&mut core, "status", &json!({ "game_id": GAME }));
    assert_eq!(st["ok"], true, "{st}");
    let mut c = Value::Null;
    for _ in 0..200 {
        c = call(&mut core, "claims", &json!({}))["claims"][0].clone();
        if c["code"] == "BUSY" {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(fx.posts.load(Ordering::Relaxed), 1, "sent again once: {c}");
    assert_eq!(c["state"], "", "no longer on its way: {c}");
    assert_eq!(c["can_retry"], true, "{c}");
    // Sent again only once every few minutes.
    let recent = crate::finisher::FinisherLocalState::load(&fx.dir)
        .get(GAME)
        .unwrap()
        .resubmitted_ms;
    assert!(recent > 0);
    set_verified(recent);
    let _ = call(&mut core, "status", &json!({ "game_id": GAME }));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        fx.posts.load(Ordering::Relaxed),
        1,
        "not sent again so soon"
    );
    // Lost again with no recent resend: marked, then Try again.
    crate::finisher::FinisherLocalState::update_claim(&fx.dir, GAME, |slot| {
        let c = slot.as_mut().unwrap();
        c.state = String::new();
        c.last_code = "BUSY".to_owned();
    })
    .unwrap();
    // Try again: nothing stored or opened again; the referee accepts.
    let started = start(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    let job = wait_job(&mut core, &started);
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(job["result"]["answer"]["state"], "verified");
    assert_eq!(
        fx.runs("chunk-upload") + fx.runs("holding-open") + fx.runs("new-public-account"),
        0,
        "nothing paid again"
    );
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[test]
fn titles_lose_direction_controls() {
    assert_eq!(
        finisher::clean_text("Gauntlet\u{202E}nuR\u{202C} Run\u{2066}", 64),
        "GauntletnuR Run"
    );
    let mut p = params(&replay_text(GAME, ROOT, "WON"));
    p["title"] = json!("\u{200F}Evil\u{202E}title");
    let req = finisher::check_finish_params(&p).unwrap();
    assert_eq!(req.title, "Eviltitle");
}

// ── After the second headless test (0.7.2c) ─────────────────────────────────

const OTHER_GAME: &str = "00112233445566778899aabbccddeeff";
const THIRD_GAME: &str = "aabbccddeeff00112233445566778899";

/// A saved claim for `game`, changed by `change`.
pub(crate) fn save(dir: &Path, game: &str, change: impl FnOnce(&mut FinisherClaim)) {
    crate::finisher::FinisherLocalState::update_claim(dir, game, |slot| {
        let c = slot.get_or_insert_with(|| FinisherClaim {
            game_id: game.to_owned(),
            ..Default::default()
        });
        change(c);
    })
    .unwrap();
}

pub(crate) fn saved(dir: &Path, game: &str) -> FinisherClaim {
    crate::finisher::FinisherLocalState::load(dir)
        .get(game)
        .cloned()
        .unwrap()
}

/// The claims list row for `game`.
fn row(core: &mut PioneersCore, game: &str) -> Value {
    let claims = call(core, "claims", &json!({}));
    claims["claims"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["game_id"] == game)
        .cloned()
        .unwrap_or(Value::Null)
}

fn ok_state(a: &Value) -> (Value, Value) {
    (a["ok"].clone(), a["state"].clone())
}

#[cfg(unix)]
#[test]
fn a_different_run_of_a_partly_paid_game_is_never_answered_refused() {
    let fx = fixture("other-run");
    let mut core = fx.core();
    let run_a = replay_text(GAME, ROOT, "WON");
    let run_b = run_a.replace("120", "121");
    let a = finisher::check_finish_params(&params(&run_a)).unwrap();
    // Run A's record is stored and paid for; opening the holding failed before anything was sent.
    save(&fx.dir, GAME, |c| {
        c.root = format!("cid://{ROOT}");
        c.replay_root = ROOT.to_owned();
        c.replay_sha256 = a.replay_sha256.clone();
        c.replay_cid = REPLAY_CID.to_owned();
        c.upload_started = true;
        c.holding = HOLD.to_owned();
        c.message = crate::jobs::HOLDING_NO_ANSWER_UNPAID_WORDS.to_owned();
    });
    // A different run of the same game: the stored record is reused, and leaving the sheet is
    // "working" (it was "cancelled, nothing was sent or paid").
    // A run B that can't be read: refused, but still "working" for LNS Browser.
    let mut bad = params(&run_b);
    bad["replay"] = json!("not a run record");
    let q = call(&mut core, "quote", &bad);
    assert_eq!(q["ok"], false, "{q}");
    assert_eq!(
        ok_state(&q["answer"]),
        (json!(true), json!("working")),
        "{q}"
    );
    let q = call(&mut core, "quote", &params(&run_b));
    assert_eq!(q["reuse_replay"], true, "{q}");
    assert_eq!(
        ok_state(&q["left_answer"]),
        (json!(true), json!("working")),
        "{q}"
    );
    assert_eq!(q["left_answer"]["message"], finisher::LEFT_PAID_WORDS);
    assert!(!q["left_answer"]["message"]
        .as_str()
        .unwrap()
        .contains("Nothing was"));
    // The referee down: the quote's refusal is still "working".
    let mut down = fx.core_referee_down();
    let q = call(&mut down, "quote", &params(&run_b));
    assert_eq!(q["ok"], false, "{q}");
    assert_eq!(
        ok_state(&q["answer"]),
        (json!(true), json!("working")),
        "{q}"
    );
    // Claimed with the referee down: it stops before paying anything new, still "working".
    let started = start(&mut down, &params(&run_b));
    let job = wait_job(&mut down, &started);
    assert_eq!(job["error"], finisher::GAMES_UNREACHABLE_WORDS, "{job}");
    assert_eq!(
        ok_state(&job["result"]["answer"]),
        (json!(true), json!("working")),
        "{job}"
    );

    // Run A's upload was only started (its record never stored), and run B replaced it: what A
    // paid for still counts, so B failing before paying is "working" too.
    let _ = std::fs::remove_file(fx.dir.join(finisher::STATE_FILE));
    save(&fx.dir, GAME, |c| {
        c.root = format!("cid://{ROOT}");
        c.replay_root = ROOT.to_owned();
        c.replay_sha256 = a.replay_sha256.clone();
        c.upload_started = true;
    });
    let q = call(&mut core, "quote", &params(&run_b));
    assert_eq!(q["reuse_replay"], false, "{q}");
    assert_eq!(q["left_answer"]["state"], "working", "{q}");
    let started = start(&mut down, &params(&run_b));
    let job = wait_job(&mut down, &started);
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(
        ok_state(&job["result"]["answer"]),
        (json!(true), json!("working")),
        "{job}"
    );
    let c = saved(&fx.dir, GAME);
    assert!(c.paid_earlier && !c.upload_started, "{c:?}");
    assert_eq!(row(&mut core, GAME)["answer"]["state"], "working");
    assert_eq!(
        fx.runs("chunk-upload") + fx.runs("holding-open"),
        0,
        "nothing sent"
    );
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn while_busy_a_landed_or_paid_game_still_gets_its_own_answer() {
    let fx = fixture("busy-answers");
    let mut core = fx.core();
    quick_limits(&mut core);
    save(&fx.dir, OTHER_GAME, |c| {
        c.title = "Sky Run".to_owned();
        c.state = "landed".to_owned();
        c.number = 3;
        c.replay_cid = REPLAY_CID.to_owned();
        c.holding_open = true;
        c.submitted = true;
    });
    save(&fx.dir, THIRD_GAME, |c| {
        c.replay_cid = REPLAY_CID.to_owned();
        c.upload_started = true;
        c.last_code = "BUSY".to_owned();
    });
    // The claims list carries each game's own answer (read with no network).
    let landed = row(&mut core, OTHER_GAME)["answer"].clone();
    assert_eq!(
        (
            landed["ok"].clone(),
            landed["state"].clone(),
            landed["number"].clone()
        ),
        (json!(true), json!("landed"), json!("3")),
        "{landed}"
    );
    let paid = row(&mut core, THIRD_GAME)["answer"].clone();
    assert_eq!(ok_state(&paid), (json!(true), json!("working")), "{paid}");
    // Another game's claim runs (its holding hangs): a start for these is not "refused".
    fx.holding_mode("hang");
    let running = start(&mut core, &params(&replay_text(GAME, ROOT, "WON")));
    assert_eq!(running["ok"], true, "{running}");
    std::thread::sleep(Duration::from_millis(300));
    assert!(core.jobs.running_finisher_job().is_some(), "the claim runs");
    let ask = |core: &mut PioneersCore, game: &str| {
        let mut p = params(&replay_text(game, ROOT, "WON"));
        p["game_id"] = json!(game);
        start(core, &p)
    };
    let l = ask(&mut core, OTHER_GAME);
    assert!(l["busy_job"].is_string(), "{l}");
    assert_eq!(
        (l["answer"]["state"].clone(), l["answer"]["number"].clone()),
        (json!("landed"), json!("3")),
        "{l}"
    );
    let p = ask(&mut core, THIRD_GAME);
    assert_eq!(
        ok_state(&p["answer"]),
        (json!(true), json!("working")),
        "{p}"
    );
    // Nothing paid for this one: told to wait.
    let n = ask(&mut core, "0123456789abcdef0123456789abcdef");
    assert_eq!(
        ok_state(&n["answer"]),
        (json!(false), json!("refused")),
        "{n}"
    );
    assert_eq!(n["error"], finisher::ANOTHER_CLAIM_WORDS);
    let _ = wait_job(&mut core, &running);
    let _ = std::fs::remove_dir_all(&fx.dir);
}

/// A referee that lost every claim: its status says "not found", and a claim sent again gets
/// no clear answer. `posts` counts the claims sent to it.
fn losing_referee(posts: Arc<AtomicUsize>) -> crate::tests::FakeServer {
    spawn_http_server(move |path, _| {
        if path.ends_with("/finisher/games") {
            return (
                200,
                json!({ "games": [{
                    "game_id": GAME, "name": "gauntletrun", "title": "Gauntlet Run",
                    "roots": [ROOT], "collection": FIN_DEF, "config": FIN_CONFIG, "minted": 1
                }]})
                .to_string(),
            );
        }
        if path.contains("/finisher/status") {
            return (404, json!({ "ok": false, "code": "NOT_FOUND" }).to_string());
        }
        if path.ends_with("/finisher") {
            posts.fetch_add(1, Ordering::Relaxed);
            return (500, "Internal Server Error".to_owned());
        }
        (404, json!({ "ok": false }).to_string())
    })
}

#[cfg(unix)]
#[test]
fn a_lost_claim_the_referee_never_takes_back_ends_with_try_again() {
    let fx = fixture("lost-unreachable");
    let run = replay_text(GAME, ROOT, "WON");
    let req = finisher::check_finish_params(&params(&run)).unwrap();
    std::fs::create_dir_all(finisher::replay_path(&fx.dir, GAME).parent().unwrap()).unwrap();
    std::fs::write(finisher::replay_path(&fx.dir, GAME), &run).unwrap();
    let verified = |c: &mut FinisherClaim| {
        c.title = "Gauntlet Run".to_owned();
        c.root = format!("cid://{ROOT}");
        c.replay_root = ROOT.to_owned();
        c.replay_sha256 = req.replay_sha256.clone();
        c.replay_cid = REPLAY_CID.to_owned();
        c.upload_started = true;
        c.holding = HOLD.to_owned();
        c.holding_open = true;
        c.submitted = true;
        c.state = "verified".to_owned();
        c.number = 2;
        c.last_code = String::new();
        c.config = FIN_CONFIG.to_owned();
        c.definition = FIN_DEF.to_owned();
    };
    save(&fx.dir, GAME, verified);
    let lost_posts = Arc::new(AtomicUsize::new(0));
    let referee = losing_referee(lost_posts.clone());
    let mut core = PioneersCore::with_config(
        fx.dir.clone(),
        v3_cfg(&fx.rpc.url, &format!("{}/faucet/pioneers", referee.url)),
        Some(fx.helper.clone()),
    );
    // Lost: sent again (no clear answer), and shown as being sent again, not "on its way".
    let st = call(&mut core, "status", &json!({ "game_id": GAME }));
    assert_eq!(st["claim"]["state"], "verified", "{st}");
    assert_eq!(st["claim"]["lost"], true, "{st}");
    for _ in 0..200 {
        if lost_posts.load(Ordering::Relaxed) > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(lost_posts.load(Ordering::Relaxed), 1, "sent again once");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(saved(&fx.dir, GAME).state, "verified");
    // Sent again for GIVE_UP_AFTER with no referee taking it: it stops, says so, offers Try again.
    let back = crate::jobs::now_ms() - finisher::GIVE_UP_AFTER.as_millis() as u64 - 1000;
    save(&fx.dir, GAME, |c| c.lost_ms = back);
    let st = call(&mut core, "status", &json!({ "game_id": GAME }));
    let c = &st["claim"];
    assert_eq!(c["state"], "", "{st}");
    assert_eq!(c["message"], finisher::REFEREE_UNREACHABLE_WORDS, "{st}");
    assert_eq!(c["can_retry"], true, "{st}");
    assert_eq!(
        ok_state(&c["answer"]),
        (json!(true), json!("working")),
        "{st}"
    );
    assert_plain(finisher::REFEREE_UNREACHABLE_WORDS);

    // Check now with the referee down, on a claim still on its way: it says the referee couldn't
    // be reached (it stays accepted: the referee may still print it).
    save(&fx.dir, GAME, verified);
    let mut down = fx.core_referee_down();
    let st = call(&mut down, "status", &json!({ "game_id": GAME }));
    assert_eq!(st["claim"]["state"], "verified", "{st}");
    assert_eq!(st["claim"]["unreachable"], true, "{st}");
    // Lost long ago and the referee down now: given up the same way.
    save(&fx.dir, GAME, |c| c.lost_ms = back);
    let st = call(&mut down, "status", &json!({ "game_id": GAME }));
    assert_eq!(
        st["claim"]["message"],
        finisher::REFEREE_UNREACHABLE_WORDS,
        "{st}"
    );
    assert_eq!(st["claim"]["can_retry"], true, "{st}");

    // Try again with the referee back: the stored record and the open holding are sent again,
    // and nothing is stored, opened or paid again.
    fx.posts.store(1, Ordering::Relaxed);
    let mut up = fx.core();
    let started = start(&mut up, &json!({ "game_id": GAME, "resume": "true" }));
    let job = wait_job(&mut up, &started);
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(job["result"]["answer"]["state"], "verified", "{job}");
    let c = saved(&fx.dir, GAME);
    assert_eq!((c.lost_ms, c.unreachable_ms), (0, 0), "{c:?}");
    assert_eq!(
        fx.runs("chunk-upload") + fx.runs("holding-open") + fx.runs("new-public-account"),
        0,
        "nothing paid again"
    );
    let _ = std::fs::remove_dir_all(&fx.dir);
}

/// [`wait_job`], also giving how long the job took from its holding step on.
fn wait_job_timing_holding(core: &mut PioneersCore, started: &Value) -> (Value, Duration) {
    assert_eq!(started["ok"], true, "{started}");
    let id = started["job_id"].as_str().unwrap().to_owned();
    let mut holding_at: Option<std::time::Instant> = None;
    for _ in 0..800 {
        let v: Value = serde_json::from_str(&core.job(&id)).unwrap();
        if holding_at.is_none() && v["step"] == "holding" {
            holding_at = Some(std::time::Instant::now());
        }
        if v["state"].as_str() != Some("running") {
            let at = holding_at.expect("the job reached its holding step");
            return (v, at.elapsed());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("job {id} did not finish");
}

#[cfg(unix)]
#[test]
fn the_whole_holding_step_keeps_within_its_limit() {
    let fx = fixture("holding-total");
    let mut core = fx.core();
    core.jobs.set_step_limits(crate::jobs::StepLimits {
        holding_open: Duration::from_millis(3000),
        upload_base: Duration::from_millis(1500),
        upload_per_piece: Duration::from_millis(500),
        tx_wait: Duration::from_millis(500),
    });
    let run = replay_text(GAME, ROOT, "WON");
    // A slow new account (1.5 s of the 3), then a send that never answers: one limit for the whole
    // step (it was one for the send alone: 1.5 s + 3 s + the reads).
    fx.new_account_mode("slow");
    fx.holding_mode("hang");
    let started = start(&mut core, &params(&run));
    let (job, took) = wait_job_timing_holding(&mut core, &started);
    assert!(took < Duration::from_millis(3900), "{took:?}");
    assert_eq!(
        job["error"],
        crate::jobs::HOLDING_NO_ANSWER_UNPAID_WORDS,
        "{job}"
    );
    assert_eq!(job["result"]["answer"]["state"], "working", "{job}");
    // A new account that never comes: stopped at the limit, nothing sent.
    let _ = std::fs::remove_file(fx.dir.join(finisher::STATE_FILE));
    fx.new_account_mode("hang");
    let started = start(&mut core, &params(&run));
    let (job, took) = wait_job_timing_holding(&mut core, &started);
    assert!(took < Duration::from_millis(3900), "{took:?}");
    assert_eq!(job["error"], crate::jobs::NEW_ACCOUNT_FAILED_WORDS, "{job}");
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn a_claim_is_named_by_the_referee_even_after_an_early_failure() {
    let fx = fixture("named");
    let mut core = fx.core();
    let mut p = params(&replay_text(GAME, ROOT, "WON"));
    p["title"] = json!("<b>Bold</b><img src='x'>evil");
    p["name"] = json!("evilname");
    let q = call(&mut core, "quote", &p);
    assert_eq!(q["title"], "Gauntlet Run", "{q}");
    // Claimed, and the referee is down before anything is paid.
    let mut down = fx.core_referee_down();
    let started = start(&mut down, &p);
    let job = wait_job(&mut down, &started);
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(
        ok_state(&job["result"]["answer"]),
        (json!(false), json!("refused"))
    );
    let r = row(&mut core, GAME);
    assert_eq!(r["title"], "Gauntlet Run", "{r}");
    assert_eq!(r["name"], "gauntletrun", "{r}");
    // A refusal once the game is known names it too (the sheet's headline).
    let mut cid = params(&replay_text(GAME, &format!("cid://{ROOT}"), "WON"));
    cid["title"] = json!("evil");
    let q = call(&mut core, "quote", &cid);
    assert_eq!(
        (q["ok"].clone(), q["title"].clone()),
        (json!(false), json!("Gauntlet Run"))
    );
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[test]
fn failure_words_say_nothing_is_paid_twice_once_and_bad_request_has_try_again() {
    let paid = FinisherClaim {
        game_id: GAME.to_owned(),
        replay_cid: REPLAY_CID.to_owned(),
        upload_started: true,
        holding: HOLD.to_owned(),
        ..Default::default()
    };
    for words in [
        crate::jobs::UPLOAD_NO_ANSWER_WORDS,
        crate::jobs::UPLOAD_NOT_SEEN_WORDS,
        crate::jobs::UPLOAD_SHORT_WORDS,
        crate::jobs::UPLOAD_FAILED_WORDS,
        crate::jobs::UPLOAD_NO_ADDRESS_WORDS,
        crate::jobs::HOLDING_NO_ANSWER_UNPAID_WORDS,
        crate::jobs::HOLDING_NO_ANSWER_MAYBE_WORDS,
        crate::jobs::HOLDING_NOT_SEEN_WORDS,
        crate::jobs::HOLDING_SHORT_WORDS,
        crate::jobs::HOLDING_SHORT_MAYBE_WORDS,
        crate::jobs::HOLDING_FAILED_WORDS,
        crate::jobs::HOLDING_FAILED_MAYBE_WORDS,
        crate::jobs::NEW_ACCOUNT_FAILED_WORDS,
        finisher::NO_ANSWER_WORDS,
        finisher::CLAIM_LOST_WORDS,
        finisher::REFEREE_UNREACHABLE_WORDS,
    ] {
        let a = finisher::claim_answer(&paid, words);
        let m = a["message"].as_str().unwrap();
        let said = m.matches("paid twice").count()
            + m.matches("paid for twice").count()
            + m.matches("paid again").count();
        assert_eq!(said, 1, "{m}");
        assert!(m.contains("Logos Pioneers → Collections"), "{m}");
        assert_eq!(a["state"], "working");
    }
    // BAD_REQUEST after paying: its words say Try again, and the row has it.
    let mut bad = paid.clone();
    bad.holding_open = true;
    bad.submitted = true;
    bad.last_code = "BAD_REQUEST".to_owned();
    let words = finisher::refusal_words("BAD_REQUEST", "", None, false);
    assert!(words.contains("Try again"), "{words}");
    assert_eq!(finisher::claim_view(&bad)["can_retry"], true);
    let m = finisher::claim_answer(&bad, &words)["message"].clone();
    assert_eq!(m.as_str().unwrap().matches("twice").count(), 1, "{m}");
}

// ── Second round (0.7.2) ─────────────────────────────────────────────────────

#[cfg(unix)]
#[test]
fn a_games_list_without_the_game_never_ends_a_paid_claim_for_good() {
    let fx = fixture("unlisted");
    let mut core = fx.core();
    let run = replay_text(GAME, ROOT, "WON");
    let req = finisher::check_finish_params(&params(&run)).unwrap();
    // The referee's list was read once (the sheet), then the run record was stored.
    assert_eq!(call(&mut core, "quote", &params(&run))["ok"], true);
    save(&fx.dir, GAME, |c| {
        c.root = format!("cid://{ROOT}");
        c.replay_root = ROOT.to_owned();
        c.replay_sha256 = req.replay_sha256.clone();
        c.replay_cid = REPLAY_CID.to_owned();
        c.upload_started = true;
    });
    // One list without the game (as just after the referee restarted): Try again later, never
    // "this game doesn't give a Finisher NFT" for good.
    fx.game_unlisted(true);
    let started = start(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    let job = wait_job(&mut core, &started);
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(job["error"], finisher::GAME_NOT_LISTED_WORDS, "{job}");
    assert_eq!(job["result"]["code"], "", "{job}");
    assert_eq!(job["result"]["can_retry"], true, "{job}");
    assert_eq!(
        ok_state(&job["result"]["answer"]),
        (json!(true), json!("working")),
        "{job}"
    );
    assert_plain(finisher::GAME_NOT_LISTED_WORDS);
    let c = saved(&fx.dir, GAME);
    assert!(!finisher::replay_is_spent(&c.last_code), "{c:?}");
    assert_eq!(c.replay_cid, REPLAY_CID);
    // The short list forgets no game's name.
    assert_eq!(
        finisher::remembered_game_name(&fx.dir, GAME).map(|(_, t)| t),
        Some("Gauntlet Run".to_owned())
    );
    // Asked again meanwhile: the same plain words, still "working", and the game is named.
    let q = call(&mut core, "quote", &params(&run));
    assert_eq!(q["ok"], false, "{q}");
    assert_eq!(q["message"], finisher::GAME_NOT_LISTED_WORDS, "{q}");
    assert_eq!(
        ok_state(&q["answer"]),
        (json!(true), json!("working")),
        "{q}"
    );
    assert_eq!(q["title"], "Gauntlet Run", "{q}");
    // Listed again: the stored run record is reused and the referee is asked.
    fx.game_unlisted(false);
    let q = call(&mut core, "quote", &params(&run));
    assert_eq!(q["reuse_replay"], true, "{q}");
    let started = start(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    let job = wait_job(&mut core, &started);
    assert_eq!(
        job["result"]["code"], "BUSY",
        "the referee was asked: {job}"
    );
    assert_eq!(fx.runs("chunk-upload"), 0, "never stored twice");
    // A game nothing was paid for, not on the list: refused plainly as before.
    let mut other = params(&replay_text(OTHER_GAME, ROOT, "WON"));
    other["game_id"] = json!(OTHER_GAME);
    let q = call(&mut core, "quote", &other);
    assert_eq!(q["message"], finisher::NOT_A_GAME_WORDS, "{q}");
    assert_eq!(ok_state(&q["answer"]), (json!(false), json!("refused")));
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn a_new_run_handed_over_during_an_unconfirmed_upload_finishes_that_upload() {
    let fx = fixture("earlier-upload");
    let mut core = fx.core();
    let run_a = replay_text(GAME, ROOT, "WON");
    let run_b = run_a.replace("120", "121");
    let a = finisher::check_finish_params(&params(&run_a)).unwrap();
    // Run A's upload went out and was never confirmed: its record and progress are on disk.
    let file = finisher::replay_path(&fx.dir, GAME);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, &run_a).unwrap();
    let progress = finisher::upload_progress_path(&fx.dir, GAME);
    std::fs::write(&progress, r#"{"piece_txs":[]}"#).unwrap();
    save(&fx.dir, GAME, |c| {
        c.root = format!("cid://{ROOT}");
        c.replay_root = ROOT.to_owned();
        c.replay_sha256 = a.replay_sha256.clone();
        c.replay_chars = a.replay_chars;
        c.upload_started = true;
        c.message = crate::jobs::UPLOAD_NO_ANSWER_WORDS.to_owned();
    });
    // Run B's sheet: storing costs what finishing A's record costs, never a second record.
    let q = call(&mut core, "quote", &params(&run_b));
    assert_eq!(q["ok"], true, "{q}");
    assert_eq!(q["reuse_replay"], false, "{q}");
    assert_eq!(q["finish_earlier"], true, "{q}");
    assert_eq!(q["replay_bytes"], run_a.len(), "{q}");
    assert_eq!(ok_state(&q["left_answer"]), (json!(true), json!("working")));
    // Claimed with the referee down: A's record and upload progress are kept.
    let mut down = fx.core_referee_down();
    let started = start(&mut down, &params(&run_b));
    let job = wait_job(&mut down, &started);
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), run_a);
    assert!(progress.is_file(), "A's upload progress kept");
    let c = saved(&fx.dir, GAME);
    assert_eq!(c.replay_sha256, a.replay_sha256);
    assert!(c.upload_started, "{c:?}");
    // Try again: A's upload goes on, once, and the referee is asked.
    let started = start(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    let job = wait_job(&mut core, &started);
    assert_eq!(job["result"]["code"], "BUSY", "{job}");
    assert_eq!(fx.runs("chunk-upload"), 1, "one record stored");
    // Without A's record on disk there is nothing to finish: B is stored as before.
    let mut other = saved(&fx.dir, GAME);
    other.replay_cid = String::new();
    other.replay_sha256 = "11".repeat(32);
    assert!(finisher::finishes_earlier_upload(
        &other,
        &finisher::check_finish_params(&params(&run_b)).unwrap()
    ));
    assert!(!finisher::stored_run_is(&fx.dir, &other));
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn a_copy_printed_after_its_claim_was_marked_lost_is_found_on_chain() {
    let lost_claim = |dir: &Path, run: &str| {
        let req = finisher::check_finish_params(&params(run)).unwrap();
        save(dir, GAME, |c| {
            c.title = "Gauntlet Run".to_owned();
            c.root = format!("cid://{ROOT}");
            c.replay_root = ROOT.to_owned();
            c.replay_sha256 = req.replay_sha256.clone();
            c.replay_cid = REPLAY_CID.to_owned();
            c.upload_started = true;
            c.holding = HOLD.to_owned();
            c.holding_open = true;
            c.submitted = true;
            c.config = FIN_CONFIG.to_owned();
            c.definition = FIN_DEF.to_owned();
            c.message = finisher::CLAIM_LOST_WORDS.to_owned();
            c.lost_ms = 1;
        });
    };
    let run = replay_text(GAME, ROOT, "WON");
    // Try again from Collections: the referee has no record of it (its status is 404), but the
    // copy is in the holding on chain. Landed, nobody asked, nothing paid.
    let fx = fixture("lost-printed-job");
    let mut core = fx.core();
    lost_claim(&fx.dir, &run);
    fx.print_copy();
    let started = start(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    let job = wait_job(&mut core, &started);
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(
        (
            job["result"]["answer"]["state"].clone(),
            job["result"]["answer"]["number"].clone()
        ),
        (json!("landed"), json!("2")),
        "{job}"
    );
    assert_eq!(
        fx.posts.load(Ordering::Relaxed),
        0,
        "the referee was not asked"
    );
    assert_eq!(fx.runs("holding-open") + fx.runs("chunk-upload"), 0);
    let _ = std::fs::remove_dir_all(&fx.dir);
    // The run handed over again: the sheet says landed, with its number.
    let fx = fixture("lost-printed-quote");
    let mut core = fx.core();
    lost_claim(&fx.dir, &run);
    fx.print_copy();
    let q = call(&mut core, "quote", &params(&run));
    assert_eq!(q["already"], true, "{q}");
    assert_eq!(
        (q["answer"]["state"].clone(), q["answer"]["number"].clone()),
        (json!("landed"), json!("2")),
        "{q}"
    );
    assert_eq!(fx.posts.load(Ordering::Relaxed), 0);
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[test]
fn answers_after_paying_never_say_nothing_was_paid_and_a_spent_claim_gives_its_reason() {
    let mut paid = FinisherClaim {
        game_id: GAME.to_owned(),
        replay_cid: REPLAY_CID.to_owned(),
        upload_started: true,
        holding: HOLD.to_owned(),
        last_code: "BUSY".to_owned(),
        ..Default::default()
    };
    for words in [
        crate::jobs::HOLDING_NO_ANSWER_UNPAID_WORDS,
        crate::jobs::HOLDING_FAILED_WORDS,
        crate::jobs::HOLDING_SHORT_WORDS,
        finisher::REPLAY_ROOT_FORM_WORDS,
    ] {
        let a = finisher::claim_answer(&paid, words);
        let m = a["message"].as_str().unwrap();
        assert_eq!(ok_state(&a), (json!(true), json!("working")), "{a}");
        assert!(!m.contains("Nothing was paid"), "{m}");
        assert!(!m.contains("  ") && !m.starts_with(' '), "{m:?}");
        assert!(m.contains("Logos Pioneers → Collections"), "{m}");
    }
    // Nothing paid: the refusal keeps its words.
    let none = FinisherClaim {
        game_id: GAME.to_owned(),
        ..Default::default()
    };
    assert_eq!(
        finisher::claim_answer(&none, finisher::REPLAY_ROOT_FORM_WORDS)["message"],
        finisher::REPLAY_ROOT_FORM_WORDS
    );
    // Waiting with Try again in Collections: "go on from Collections".
    assert_eq!(
        finisher::saved_answer(&paid).unwrap()["message"],
        finisher::LEFT_PAID_WORDS
    );
    // Refused for good after paying (no Try again there): its own reason, still "working".
    paid.holding_open = true;
    paid.submitted = true;
    paid.last_code = "NOT_WON".to_owned();
    paid.message = finisher::refusal_words("NOT_WON", "", None, false);
    assert!(!finisher::can_retry(&paid));
    let a = finisher::saved_answer(&paid).unwrap();
    assert_eq!(ok_state(&a), (json!(true), json!("working")), "{a}");
    assert_eq!(a["message"], paid.message.as_str(), "{a}");
    assert_ne!(a["message"], finisher::LEFT_PAID_WORDS);
}

#[cfg(unix)]
#[test]
fn a_refused_sheet_names_the_game_when_it_is_known() {
    let fx = fixture("named-refusal");
    let mut core = fx.core();
    let run = replay_text(GAME, ROOT, "WON");
    // The referee's list was read once (any sheet).
    assert_eq!(call(&mut core, "quote", &params(&run))["ok"], true);
    let mut bad = params(&run);
    bad["replay"] = json!("not a run record");
    let q = call(&mut core, "quote", &bad);
    assert_eq!(q["ok"], false, "{q}");
    assert_eq!(q["title"], "Gauntlet Run", "{q}");
    // The claims list carries the names too, for a sheet refused before its quote.
    let claims = call(&mut core, "claims", &json!({}));
    assert_eq!(claims["titles"][GAME], "Gauntlet Run", "{claims}");
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn leaving_a_new_run_of_a_game_refused_for_good_says_how_to_claim_with_it() {
    let fx = fixture("left-new-run");
    let mut core = fx.core();
    let run_a = replay_text(GAME, ROOT, "WON");
    let run_b = run_a.replace("120", "121");
    let a = finisher::check_finish_params(&params(&run_a)).unwrap();
    // Run A was stored, sent and refused for good: its row has no Try again.
    save(&fx.dir, GAME, |c| {
        c.root = format!("cid://{ROOT}");
        c.replay_root = ROOT.to_owned();
        c.replay_sha256 = a.replay_sha256.clone();
        c.replay_cid = REPLAY_CID.to_owned();
        c.upload_started = true;
        c.holding = HOLD.to_owned();
        c.holding_open = true;
        c.submitted = true;
        c.last_code = "NOT_WON".to_owned();
        c.message = finisher::refusal_words("NOT_WON", "", None, false);
    });
    let q = call(&mut core, "quote", &params(&run_b));
    assert_eq!(q["ok"], true, "run B can still be claimed: {q}");
    assert_eq!(
        ok_state(&q["left_answer"]),
        (json!(true), json!("working")),
        "{q}"
    );
    assert_eq!(
        q["left_answer"]["message"],
        finisher::LEFT_NEW_RUN_WORDS,
        "{q}"
    );
    assert_plain(finisher::LEFT_NEW_RUN_WORDS);
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[test]
fn remembered_game_names_are_merged_and_kept_small() {
    let dir = temp_dir("games-names");
    let named = |id: String, title: &str| finisher::FinisherGame {
        game_id: id,
        name: title.to_ascii_lowercase(),
        title: title.to_owned(),
        ..game()
    };
    finisher::remember_game_names(&dir, &[game()]);
    // A later list without the game forgets no name.
    finisher::remember_game_names(&dir, &[named(OTHER_GAME.to_owned(), "Sky Run")]);
    assert_eq!(
        finisher::remembered_game_name(&dir, GAME).map(|(_, t)| t),
        Some("Gauntlet Run".to_owned())
    );
    assert_eq!(finisher::remembered_titles(&dir)[OTHER_GAME], "Sky Run");
    // Lists of ever new games never grow it past its limit, and the newest list is kept whole.
    for round in 0..12u32 {
        let list: Vec<_> = (0..50u32)
            .map(|i| named(format!("{:08x}{:024x}", round, i), "Game"))
            .collect();
        finisher::remember_game_names(&dir, &list);
        let titles = finisher::remembered_titles(&dir);
        assert!(titles.len() <= 200, "{}", titles.len());
        assert!(list.iter().all(|g| titles.contains_key(&g.game_id)));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// ── A game claim needs no proving tools (0.8.2) ──────────────────────────────

/// A run of the helper's `chunk-upload` for a game claim, as the fake helper logs it.
const PINNED_UPLOAD: &str = "chunk-upload replay no-simulate then-open-holding";
const PINNED_HOLDING: &str = "holding-open no-simulate";

#[cfg(unix)]
#[test]
fn a_game_claim_without_the_proving_tools_goes_through_with_pinned_fees() {
    let fx = fixture("no-prover");
    let mut core = fx.core();
    let run = replay_text(GAME, ROOT, "WON");
    // No r0vm anywhere the app looks: the claim neither asks for it nor waits for it.
    fx.r0vm_installed(false);
    let quote = call(&mut core, "quote", &params(&run));
    assert_eq!(quote["ok"], true, "{quote}");
    assert!(quote.get("prover_missing").is_none(), "{quote}");

    let started = start(&mut core, &params(&run));
    let job = wait_job(&mut core, &started);
    // Stored, opened and handed to the referee (busy the first time).
    assert_eq!(job["result"]["code"], "BUSY", "{job}");
    assert!(job["result"].get("prover_missing").is_none(), "{job}");
    assert_eq!(
        (fx.run_lines("chunk-upload"), fx.run_lines("holding-open")),
        (
            vec![PINNED_UPLOAD.to_owned()],
            vec![PINNED_HOLDING.to_owned()]
        ),
        "both sends with pinned fees, the holding's reserve checked before the first piece"
    );
    let r = row(&mut core, GAME);
    assert!(!r["message"].as_str().unwrap().contains("proving"), "{r}");

    // Try again ends it, still without the tools, and sends nothing twice.
    let started = start(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    let job = wait_job(&mut core, &started);
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(job["result"]["answer"]["state"], "verified", "{job}");
    assert_eq!((fx.runs("chunk-upload"), fx.runs("holding-open")), (1, 1));
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn a_holding_opened_already_is_not_counted_in_the_uploads_balance_check() {
    let fx = fixture("pinned-held");
    let mut core = fx.core();
    let run = replay_text(GAME, ROOT, "WON");
    save(&fx.dir, GAME, |c| {
        c.holding = HOLD.to_owned();
        c.holding_open = true;
    });
    fx.open_holding_on_chain();
    let started = start(&mut core, &params(&run));
    let job = wait_job(&mut core, &started);
    assert_eq!(job["result"]["code"], "BUSY", "{job}");
    assert_eq!(
        fx.run_lines("chunk-upload"),
        vec!["chunk-upload replay no-simulate".to_owned()]
    );
    assert_eq!(fx.runs("holding-open"), 0, "already open");
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn an_older_bundled_helper_is_never_used_for_a_game_claim() {
    if std::env::var_os("PIONEERS_HELPER_BIN").is_some_and(|p| !p.is_empty()) {
        eprintln!("skipped: PIONEERS_HELPER_BIN is set");
        return;
    }
    let fx = fixture("old-helper");
    let run = replay_text(GAME, ROOT, "WON");
    // Pioneers 0.8.1's helper (0.3.2), bundled where the app finds it: it would simulate.
    let bundled = fx.dir.join("bin").join("pioneers");
    let script = std::fs::read_to_string(&fx.helper)
        .unwrap()
        .replace("pioneers-cli 0.3.3", "pioneers-cli 0.3.2");
    write_exec(&bundled, &script);
    let faucet = format!("{}/faucet/pioneers", fx.faucet.url);
    let mut core = PioneersCore::with_config(fx.dir.clone(), v3_cfg(&fx.rpc.url, &faucet), None);
    let quote = call(&mut core, "quote", &params(&run));
    assert_eq!(quote["ok"], false, "{quote}");
    assert_eq!(quote["retry_soon"], true, "{quote}");
    assert_eq!(
        quote["message"],
        crate::prover::PINNED_HELPER_MESSAGE,
        "{quote}"
    );
    let refused = start(&mut core, &params(&run));
    assert_eq!(refused["ok"], false, "{refused}");
    assert_eq!(refused["error"], crate::prover::PINNED_HELPER_MESSAGE);
    assert_eq!(refused["answer"]["state"], "refused", "{refused}");
    assert_plain(crate::prover::PINNED_HELPER_MESSAGE);
    assert_eq!(fx.runs("chunk-upload") + fx.runs("holding-open"), 0);

    // The 0.8.2 helper in its place (a new file, so its version is read again): the claim goes on.
    std::fs::remove_file(&bundled).unwrap();
    write_exec(
        &bundled,
        &format!(
            "{}\n# 0.8.2\n",
            script.replace("pioneers-cli 0.3.2", "pioneers-cli 0.3.3")
        ),
    );
    let mut core = PioneersCore::with_config(fx.dir.clone(), v3_cfg(&fx.rpc.url, &faucet), None);
    let started = start(&mut core, &params(&run));
    let job = wait_job(&mut core, &started);
    assert_eq!(job["result"]["code"], "BUSY", "{job}");
    assert_eq!(fx.run_lines("chunk-upload"), vec![PINNED_UPLOAD.to_owned()]);
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn a_balance_short_for_the_claims_sends_is_refused_before_any_send() {
    let fx = fixture("pinned-short");
    let mut core = fx.core();
    let run = replay_text(GAME, ROOT, "WON");
    fx.chunk_mode("short");
    let started = start(&mut core, &params(&run));
    let job = wait_job(&mut core, &started);
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(
        job["error"],
        crate::jobs::UPLOAD_SHORT_UNPAID_WORDS,
        "{job}"
    );
    assert_plain(crate::jobs::UPLOAD_SHORT_UNPAID_WORDS);
    // Nothing went out: nothing paid, so LNS Browser hears "refused" and the row offers Try again.
    let answer = &job["result"]["answer"];
    assert_eq!(ok_state(answer), (json!(false), json!("refused")), "{job}");
    assert_eq!(job["result"]["can_retry"], true, "{job}");
    let c = saved(&fx.dir, GAME);
    assert!(!finisher::anything_started(&c), "{c:?}");
    assert_eq!(
        (fx.runs("new-public-account"), fx.runs("holding-open")),
        (0, 0),
        "no holding made or opened"
    );
    // The holding's own check refuses the same way: nothing paid for it.
    fx.chunk_mode("");
    fx.holding_mode("short");
    let started = start(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    let job = wait_job(&mut core, &started);
    assert_eq!(job["error"], crate::jobs::HOLDING_SHORT_WORDS, "{job}");
    assert!(!saved(&fx.dir, GAME).holding_maybe_sent);
    // With test LEZ: Try again goes on, and the run record is stored once.
    fx.holding_mode("");
    let started = start(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    let job = wait_job(&mut core, &started);
    assert_eq!(job["result"]["code"], "BUSY", "{job}");
    assert_eq!((fx.runs("chunk-upload"), fx.runs("holding-open")), (2, 2));
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn a_reverted_send_stops_the_upload_and_is_not_marked_stored() {
    let fx = fixture("pinned-reverted");
    let mut core = fx.core();
    quick_limits(&mut core);
    let run = replay_text(GAME, ROOT, "WON");
    fx.chunk_mode("reverted");
    let started = start(&mut core, &params(&run));
    let job = wait_job(&mut core, &started);
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(job["error"], crate::jobs::UPLOAD_FAILED_WORDS, "{job}");
    // A send went out (and was paid): "working", with no address saved and nothing after it.
    assert_eq!(job["result"]["answer"]["state"], "working", "{job}");
    let c = saved(&fx.dir, GAME);
    assert!(c.upload_started, "{c:?}");
    assert!(c.replay_cid.is_empty(), "not stored: {c:?}");
    assert_eq!(
        (fx.runs("new-public-account"), fx.runs("holding-open")),
        (0, 0)
    );
    // Try again stores it (the helper checks on chain what landed first).
    fx.chunk_mode("");
    let started = start(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    let job = wait_job(&mut core, &started);
    assert_eq!(job["result"]["code"], "BUSY", "{job}");
    assert_eq!(fx.runs("chunk-upload"), 2);
    assert_eq!(saved(&fx.dir, GAME).replay_cid, REPLAY_CID);
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn a_helper_failure_naming_r0vm_gets_ordinary_words_not_the_proving_tools() {
    // A game claim's sends are not simulated (0.8.2), so a failure that names r0vm anyway gets
    // the step's own words and Try again, never a request to install the tools.
    let fx = fixture("helper-r0vm-words");
    let mut core = fx.core();
    quick_limits(&mut core);
    let run = replay_text(GAME, ROOT, "WON");
    for mode in ["no-r0vm", "old-r0vm"] {
        fx.chunk_mode(mode);
        let started = start(&mut core, &params(&run));
        let job = wait_job(&mut core, &started);
        assert_eq!(
            job["error"],
            crate::jobs::UPLOAD_FAILED_WORDS,
            "{mode}: {job}"
        );
        assert_eq!(job["result"]["can_retry"], true, "{job}");
        assert!(job["result"].get("prover_missing").is_none(), "{job}");
    }
    fx.chunk_mode("");
    for mode in ["no-r0vm", "old-r0vm"] {
        fx.holding_mode(mode);
        let started = start(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
        let job = wait_job(&mut core, &started);
        assert_eq!(
            job["error"],
            crate::jobs::HOLDING_FAILED_WORDS,
            "{mode}: {job}"
        );
        assert!(!saved(&fx.dir, GAME).holding_maybe_sent);
    }
    assert_eq!(
        fx.runs("chunk-upload"),
        3,
        "stored once after the two failures"
    );
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[test]
fn prover_failures_in_a_game_claim_keep_the_steps_own_words() {
    use crate::jobs::{holding_failure_words, upload_failure_words, HoldingAfter};
    use crate::wallet::CliError;
    let none = CliError::Failed("ChunkTech piece 0 send failed: The transaction reverts when simulated and would still pay its fee, so it was not sent: Failed to execute program: No such file or directory (os error 2)".to_owned());
    let old_last_line = CliError::Failed("r0vm server version: 3.0.5".to_owned());
    for e in [&none, &old_last_line] {
        assert_eq!(
            upload_failure_words(e, false),
            crate::jobs::UPLOAD_FAILED_WORDS
        );
        assert_eq!(
            holding_failure_words(e, false, HoldingAfter::NothingPaid),
            crate::jobs::HOLDING_FAILED_WORDS
        );
        assert_eq!(
            holding_failure_words(e, false, HoldingAfter::Unknown),
            crate::jobs::HOLDING_FAILED_MAYBE_WORDS
        );
        assert_eq!(
            upload_failure_words(e, true),
            crate::jobs::UPLOAD_NO_ANSWER_WORDS
        );
    }
    // The helper's own shortfall words are "short", never "unreachable".
    let short = CliError::Failed("Not enough LEZ: Public/x holds 1, and this claim's sends may reserve up to 2. No transaction went out.".to_owned());
    assert_eq!(
        upload_failure_words(&short, false),
        crate::jobs::UPLOAD_SHORT_WORDS
    );
    assert_eq!(
        holding_failure_words(&short, false, HoldingAfter::NothingPaid),
        crate::jobs::HOLDING_SHORT_WORDS
    );
}

#[test]
fn a_claim_saved_by_0_8_1_for_want_of_the_tools_shows_that_they_are_not_needed() {
    let mut c = FinisherClaim {
        game_id: GAME.to_owned(),
        message: finisher::OLD_PROVER_WORDS[0].to_owned(),
        ..Default::default()
    };
    let v = finisher::claim_view(&c);
    assert_eq!(v["message"], finisher::TOOLS_NOT_NEEDED_WORDS, "{v}");
    assert_eq!(v["can_retry"], true, "{v}");
    c.upload_started = true;
    c.replay_cid = REPLAY_CID.to_owned();
    for old in finisher::OLD_PROVER_WORDS {
        c.message = old.to_owned();
        let v = finisher::claim_view(&c);
        assert_eq!(v["message"], finisher::TOOLS_NOT_NEEDED_PAID_WORDS, "{v}");
    }
    for w in [
        finisher::TOOLS_NOT_NEEDED_WORDS,
        finisher::TOOLS_NOT_NEEDED_PAID_WORDS,
    ] {
        assert_plain(w);
        assert!(w.contains("Try again"), "{w}");
    }
    assert_eq!(
        finisher::TOOLS_NOT_NEEDED_PAID_WORDS
            .matches("paid twice")
            .count(),
        1
    );
    // Other words are shown as saved.
    c.message = crate::jobs::UPLOAD_FAILED_WORDS.to_owned();
    assert_eq!(
        finisher::claim_view(&c)["message"],
        crate::jobs::UPLOAD_FAILED_WORDS
    );
}

// ── Completion NFTs (0.8.1) ──────────────────────────────────────────────────

const SANTA_CLEAN: &str = include_str!("testdata/santarun-clean.replay.json");
const SANTA_CONTINUED: &str = include_str!("testdata/santarun-continued.replay.json");
const NOTE_PICTURE: &str = "cid://zz3MgqSM5AH2jidPakyHUtFB4uzGpsT6sWvjSibMWkRmWpSSY2a9k";
const NOTE_REPLAY: &str = "cid://zz3MgqSM4yjSNfRrxaXMZxMWBzk9negaamJKbSycaiuzB8C91yQBn";

/// A won run whose `runs` are `runs`.
fn replay_with_runs(runs: Value) -> String {
    let mut v: Value = serde_json::from_str(&replay_text(GAME, ROOT, "WON")).unwrap();
    v["runs"] = runs;
    v.to_string()
}

/// A won run of the game that used Continue once (514 = continue in this level, with a move).
fn continued_run() -> String {
    replay_with_runs(json!([[2, 100], [514, 1], [6, 20]]))
}

fn game_with_completion() -> finisher::FinisherGame {
    let mut g = game();
    g.completion = Some(finisher::CompletionGame {
        collection: CMP_DEF.to_owned(),
        config: CMP_CONFIG.to_owned(),
        rule: "three-lives".to_owned(),
    });
    g
}

fn v4_cfg() -> NetworkConfig {
    let mut cfg = v3_cfg("", "");
    cfg.mint_program_v4 = MINT_V4.to_owned();
    cfg
}

/// Starts a claim and waits for its job.
pub(crate) fn start_and_wait(core: &mut PioneersCore, args: &Value) -> Value {
    let started = start(core, args);
    wait_job(core, &started)
}

pub(crate) fn with_nft(p: &Value, nft: &str) -> Value {
    let mut p = p.clone();
    p["nft"] = json!(nft);
    p
}

#[test]
fn live_completion_config_holding_and_copy_record_decode() {
    // The config: mint v3's layout and version byte, under the mint v4 program.
    let ms = collections::decode_mint_state(&hex::decode(CMP_CONFIG_HEX).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(ms.version, 3);
    assert_eq!(ms.name, "Santa Run Completion");
    assert_eq!(ms.minter.as_deref(), Some(REFEREE));
    assert_eq!(ms.treasury, REFEREE);
    assert_eq!(ms.price, 0);
    assert_eq!(ms.supply, 100_001);
    assert_eq!(ms.minted, 1);
    assert_eq!(
        ms.description,
        "For finishing Santa Run (lns://santarun) on three lives, with no Continue. Each copy keeps its character, score and time, checked by replaying the run."
    );

    // Checked on chain as the game's Completion collection.
    let chain = chain_with_finisher();
    let col = collections::verify_completion_game_with(
        &v4_cfg(),
        &game_with_completion(),
        view_of(&chain),
    )
    .unwrap();
    assert_eq!(col.config, CMP_CONFIG);
    assert_eq!(col.definition, CMP_DEF);
    assert_eq!(col.mint_program, MINT_V4);
    assert_eq!(col.minter, REFEREE);
    assert!(col.records_copies);
    assert_eq!(col.copies, 100_000);
    assert_eq!(
        col.uri,
        "cid://zz3MgqSM55yNC17GLjvRzmeErPk7aSLj8hv5ngWbck32EKQxWGEQt"
    );
    let info = col.finisher.as_ref().unwrap();
    assert!(info.completion);
    assert_eq!(info.game_id, GAME);
    // Its Finisher collection is checked under mint v3, as in 0.8.0.
    let fin =
        collections::verify_finisher_game_with(&v4_cfg(), &game_with_completion(), view_of(&chain))
            .unwrap();
    assert_eq!(fin.config, FIN_CONFIG);
    assert!(!fin.finisher.unwrap().completion);
    // Mint v4 off, or no Completion collection on the game: none.
    assert!(collections::verify_completion_game_with(
        &v3_cfg("", ""),
        &game_with_completion(),
        view_of(&chain)
    )
    .is_err());
    assert!(collections::verify_completion_game_with(&v4_cfg(), &game(), view_of(&chain)).is_err());
    // The same bytes under mint v3 are not that config (its PDAs are mint v4's).
    let mut moved = chain.lock().unwrap().clone();
    moved.insert(
        (CMP_CONFIG.to_owned(), MINT_V3.to_owned()),
        hex::decode(CMP_CONFIG_HEX).unwrap(),
    );
    let moved = Arc::new(Mutex::new(moved));
    let mut as_v3 = game();
    as_v3.collection = CMP_DEF.to_owned();
    as_v3.config = CMP_CONFIG.to_owned();
    assert!(collections::verify_finisher_game_with(&v4_cfg(), &as_v3, view_of(&moved)).is_err());

    // The holding that owns copy #1, and that copy's record (version 2, with its note).
    let copy = collections::decode_nft_copy(&hex::decode(CMP_HOLD_HEX).unwrap())
        .unwrap()
        .unwrap();
    assert!(copy.owned);
    assert_eq!(copy.definition_id, CMP_DEF);
    assert_eq!(
        collections::copy_pda(MINT_V4, CMP_CONFIG, CMP_HOLD_LIVE).unwrap(),
        CMP_REC_LIVE
    );
    let rec = hex::decode(CMP_REC_HEX).unwrap();
    let (number, note) =
        collections::decode_copy_record_with_note(&rec, CMP_CONFIG, CMP_HOLD_LIVE).unwrap();
    assert_eq!(number, 1);
    assert_eq!(note.len(), 241);
    assert_eq!(
        collections::decode_copy_record(&rec, CMP_CONFIG, CMP_HOLD_LIVE),
        Some(1)
    );
    assert_eq!(
        collections::decode_copy_record(&rec, CMP_CONFIG, HOLD),
        None,
        "another holding"
    );
    assert_eq!(
        collections::decode_copy_record(&rec, FIN_CONFIG, CMP_HOLD_LIVE),
        None
    );
    let mut view = view_of(&chain);
    chain
        .lock()
        .unwrap()
        .insert((CMP_REC_LIVE.to_owned(), MINT_V4.to_owned()), rec.clone());
    assert_eq!(
        collections::read_copy_record_with(MINT_V4, CMP_CONFIG, CMP_HOLD_LIVE, &mut view),
        Some((1, note.clone()))
    );

    // The note: Elf, 9,970 points in 8:32.25, no lives lost.
    let n = collections::parse_completion_note(&note).unwrap();
    assert_eq!(n.game, "santarun");
    assert_eq!(n.character, "Elf");
    assert_eq!(n.picture, NOTE_PICTURE);
    assert_eq!(n.score, 9970);
    assert_eq!(n.time_ms, 512_250);
    assert_eq!(n.lives, Some(9));
    assert_eq!(n.lives_lost, 0);
    assert_eq!(n.replay, NOTE_REPLAY);
    let shown = n.view();
    assert_eq!(shown["character"], "Elf");
    assert_eq!(shown["score"], "9970");
    assert_eq!(shown["time"], "8:32.25");
    assert_eq!(shown["lives_lost"], "0");
    assert_eq!(shown["picture"], NOTE_PICTURE);

    // A mint v3 record (version 1) still reads, with no note.
    let mut v1 = vec![1u8];
    v1.extend_from_slice(&bs58::decode(FIN_CONFIG).into_vec().unwrap());
    v1.extend_from_slice(&bs58::decode(HOLD).into_vec().unwrap());
    v1.extend_from_slice(&2u64.to_le_bytes());
    assert_eq!(
        collections::decode_copy_record_with_note(&v1, FIN_CONFIG, HOLD),
        Some((2, Vec::new()))
    );
}

#[test]
fn mint_v4_is_on_for_the_official_testnet_only_and_off_when_unset() {
    let cfg = NetworkConfig::default();
    assert_eq!(cfg.mint_program_v4, MINT_V4);
    assert_eq!(cfg.mint_program_v3, MINT_V3);
    assert_ne!(cfg.mint_program_v4, cfg.mint_program_v3);
    // A network saved without it has it off.
    let mut saved = serde_json::to_value(&cfg).unwrap();
    saved.as_object_mut().unwrap().remove("mint_program_v4");
    let back: NetworkConfig = serde_json::from_value(saved).unwrap();
    assert_eq!(back.mint_program_v4, "");
    // Off: no game offers a Completion NFT, and its collection is not checked.
    let off = finisher::parse_games(
        &json!({ "games": [{ "game_id": GAME, "roots": [ROOT], "collection": FIN_DEF, "config": FIN_CONFIG,
            "completion": { "mint_program": MINT_V4, "collection": CMP_DEF, "config": CMP_CONFIG } }]}),
        &back.mint_program_v4,
    );
    assert!(off[0].completion.is_none());
}

#[test]
fn run_times_read_as_minutes_seconds_and_hundredths() {
    for (ms, words) in [
        (0, "0:00.00"),
        (9, "0:00.00"),
        (10, "0:00.01"),
        (59_999, "0:59.99"),
        (60_000, "1:00.00"),
        (512_250, "8:32.25"),
        (512_259, "8:32.25"),
        (7_200_000, "120:00.00"),
    ] {
        assert_eq!(collections::run_time_words(ms), words, "{ms}");
    }
}

/// The live note, changed by `change`, as bytes.
fn note_bytes(change: impl FnOnce(&mut Value)) -> Vec<u8> {
    let rec = hex::decode(CMP_REC_HEX).unwrap();
    let mut v: Value = serde_json::from_slice(&rec[77..]).unwrap();
    change(&mut v);
    v.to_string().into_bytes()
}

#[test]
fn hostile_completion_notes_show_no_game_lines() {
    let parse = collections::parse_completion_note;
    assert!(parse(&note_bytes(|_| {})).is_some());
    // Wrong or missing version.
    for v in [
        json!(2),
        json!(0),
        json!("1"),
        json!(1.5),
        json!(null),
        json!(true),
    ] {
        assert!(
            parse(&note_bytes(|n| n["v"] = v.clone())).is_none(),
            "v {v}"
        );
    }
    assert!(parse(&note_bytes(|n| {
        n.as_object_mut().unwrap().remove("v");
    }))
    .is_none());
    // Each field the app shows is required.
    for field in ["character", "picture", "score", "time_ms", "lives_lost"] {
        assert!(
            parse(&note_bytes(|n| {
                n.as_object_mut().unwrap().remove(field);
            }))
            .is_none(),
            "{field}"
        );
    }
    // Huge, negative, fractional or written-out numbers.
    for (field, v) in [
        ("score", json!(2_147_483_648u64)),
        ("score", json!(u64::MAX)),
        ("score", json!(-1)),
        ("score", json!(9970.5)),
        ("score", json!(1e30)),
        ("score", json!("9970")),
        ("time_ms", json!(7_200_001)),
        ("time_ms", json!(-5)),
        ("lives_lost", json!(100_001)),
        ("lives_lost", json!(0.5)),
        ("lives", json!(1e300)),
        ("lives", json!("9")),
    ] {
        assert!(
            parse(&note_bytes(|n| n[field] = v.clone())).is_none(),
            "{field} {v}"
        );
    }
    let big = br#"{"v":1,"character":"Elf","picture":"cid://zz3MgqSM5AH2jidPakyHUtFB4uzGpsT6sWvjSibMWkRmWpSSY2a9k","score":123456789012345678901234567890,"time_ms":1,"lives_lost":0}"#;
    assert!(parse(big).is_none(), "a score past u64");
    // Bad CIDs.
    for cid in [
        json!(""),
        json!("cid://"),
        json!("cid://0OIl+/="),
        json!("zz3MgqSM5AH2jidPakyHUtFB4uzGpsT6sWvjSibMWkRmWpSSY2a9k"),
        json!("https://example.com/elf.png"),
        json!(format!("cid://{}", "z".repeat(200))),
        json!(7),
    ] {
        assert!(
            parse(&note_bytes(|n| n["picture"] = cid.clone())).is_none(),
            "picture {cid}"
        );
        assert!(
            parse(&note_bytes(|n| n["replay"] = cid.clone())).is_none(),
            "replay {cid}"
        );
    }
    // Text: direction and control characters go; one with nothing left, or too long, is none.
    let n = parse(&note_bytes(|n| {
        n["character"] = json!("E\u{202E}l\u{2066}f\u{7}")
    }))
    .unwrap();
    assert_eq!(n.character, "Elf", "{n:?}");
    assert!(parse(&note_bytes(|n| n["character"] = json!("\u{202E}\u{200F}"))).is_none());
    assert!(parse(&note_bytes(|n| n["character"] = json!("x".repeat(41)))).is_none());
    assert!(parse(&note_bytes(|n| n["character"] = json!(["Elf"]))).is_none());
    assert!(parse(&note_bytes(|n| n["game"] = json!("g".repeat(65)))).is_none());
    // Not a note at all.
    for bad in [
        &b""[..],
        b"not json",
        b"{\"v\":1",
        b"[1,2,3]",
        b"\"Elf\"",
        b"\xff\xfe{}",
        b"null",
    ] {
        assert!(parse(bad).is_none(), "{bad:?}");
    }
    // Over 1,024 bytes.
    let long = note_bytes(|n| n["pad"] = json!("x".repeat(1024)));
    assert!(long.len() > collections::MAX_COPY_NOTE_BYTES);
    assert!(parse(&long).is_none());

    // Records whose note length lies, or is over the cap.
    let rec = hex::decode(CMP_REC_HEX).unwrap();
    let dec = |b: &[u8]| collections::decode_copy_record_with_note(b, CMP_CONFIG, CMP_HOLD_LIVE);
    assert!(dec(&rec[..rec.len() - 1]).is_none(), "cut short");
    let mut longer = rec.clone();
    longer.push(b' ');
    assert!(dec(&longer).is_none(), "a byte past its note");
    let mut over = rec[..73].to_vec();
    over.extend_from_slice(&1025u32.to_le_bytes());
    over.extend_from_slice(&[b' '; 1025]);
    assert!(dec(&over).is_none(), "a note over 1,024 bytes");
    let mut lying = rec[..73].to_vec();
    lying.extend_from_slice(&u32::MAX.to_le_bytes());
    assert!(dec(&lying).is_none());
    assert!(dec(&rec[..75]).is_none(), "no whole length");
    let mut v3 = rec.clone();
    v3[0] = 3;
    assert!(dec(&v3).is_none(), "an unknown record version");
    let mut v1_long = rec.clone();
    v1_long[0] = 1;
    assert!(dec(&v1_long).is_none(), "version 1 has no note");
    // A copy with a note that fails shows its collection's picture and no game lines.
    let rec_view = crate::collections::HeldCopyRecord {
        note_hex: hex::encode(note_bytes(|n| n["score"] = json!(-1))),
        note_read: true,
        ..Default::default()
    };
    assert!(rec_view.completion_note().is_none());
    let rec_view = crate::collections::HeldCopyRecord {
        note_hex: "zz".to_owned(),
        note_read: true,
        ..Default::default()
    };
    assert!(rec_view.completion_note().is_none());
}

#[test]
fn games_list_reads_a_completion_only_under_the_networks_mint_v4() {
    let body = |c: Value| {
        json!({ "games": [{
            "game_id": GAME, "name": "gauntletrun", "title": "Gauntlet Run", "roots": [ROOT],
            "collection": FIN_DEF, "config": FIN_CONFIG, "minted": 3, "completion": c
        }]})
    };
    let good = json!({ "mint_program": MINT_V4, "collection": CMP_DEF, "config": CMP_CONFIG, "rule": "three-lives" });
    let games = finisher::parse_games(&body(good.clone()), MINT_V4);
    assert_eq!(games.len(), 1);
    assert_eq!(
        games[0].completion,
        Some(finisher::CompletionGame {
            collection: CMP_DEF.to_owned(),
            config: CMP_CONFIG.to_owned(),
            rule: "three-lives".to_owned()
        })
    );
    // Without one (an older referee) the game is as in 0.8.0.
    let plain = finisher::parse_games(
        &json!({ "games": [{ "game_id": GAME, "roots": [ROOT], "collection": FIN_DEF, "config": FIN_CONFIG }]}),
        MINT_V4,
    );
    assert_eq!(plain.len(), 1);
    assert!(plain[0].completion.is_none());
    // Ignored, the game kept: mint v4 off, another program, ids that don't parse or are the
    // Finisher's own, a completion that isn't an object.
    let mut ignored = vec![
        (good.clone(), ""),
        (good.clone(), "not-an-id"),
        (good.clone(), MINT_V3),
    ];
    for (k, v) in [
        ("mint_program", json!(MINT_V3)),
        ("mint_program", json!("")),
        ("mint_program", json!(null)),
        ("collection", json!("x")),
        ("collection", json!(FIN_DEF)),
        ("collection", json!(CMP_CONFIG)),
        ("config", json!(FIN_CONFIG)),
        ("config", json!(FIN_DEF)),
        ("config", json!(7)),
    ] {
        let mut c = good.clone();
        c[k] = v;
        ignored.push((c, MINT_V4));
    }
    for c in [json!("x"), json!([good.clone()]), json!(null), json!(true)] {
        ignored.push((c, MINT_V4));
    }
    for (c, v4) in ignored {
        let games = finisher::parse_games(&body(c.clone()), v4);
        assert_eq!(games.len(), 1, "{c} {v4}");
        assert!(games[0].completion.is_none(), "{c} {v4}");
    }
    // Direction characters in the rule go.
    let mut odd = good.clone();
    odd["rule"] = json!("three\u{202E}-lives");
    assert_eq!(
        finisher::parse_games(&body(odd), MINT_V4)[0]
            .completion
            .as_ref()
            .unwrap()
            .rule,
        "three-lives"
    );
}

#[test]
fn a_run_with_continue_never_counts_as_one_without() {
    use finisher::run_has_no_continue as no_continue;
    assert!(no_continue(&json!({ "runs": [[2, 100], [6, 20], [0, 3]] })));
    assert!(
        no_continue(&json!({ "runs": [[256, 1], [258, 1], [2.0, 4]] })),
        "256 is not a continue"
    );
    for c in [512, 513, 514, 1536, 2047] {
        assert!(
            !no_continue(&json!({ "runs": [[2, 10], [c, 1], [0, 3]] })),
            "{c}"
        );
    }
    // A start over from level 1 (1024) is clean, as for the referee; it never clears a Continue,
    // before it or after it.
    for c in [1024, 1026, 1025] {
        assert!(
            no_continue(&json!({ "runs": [[2, 10], [c, 1], [0, 3]] })),
            "{c}"
        );
    }
    assert!(!no_continue(
        &json!({ "runs": [[2, 10], [512, 1], [0, 3], [1024, 1], [2, 5]] })
    ));
    assert!(!no_continue(
        &json!({ "runs": [[2, 10], [1024, 1], [0, 3], [512, 1], [2, 5]] })
    ));
    assert!(
        !no_continue(&json!({ "runs": [[514.0, 1]] })),
        "514.0 is 514"
    );
    // A list that can't be read counts as one with Continue.
    for runs in [
        json!(null),
        json!([]),
        json!("2,100"),
        json!([[2]]),
        json!([[2, 1, 3]]),
        json!([["2", 1]]),
        json!([[-1, 1]]),
        json!([[2048, 1]]),
        json!([[2.5, 1]]),
        json!([[1e30, 1]]),
        json!([2, 1]),
    ] {
        assert!(!no_continue(&json!({ "runs": runs })), "{runs}");
    }
    assert!(!no_continue(&json!({})));
    assert!(!finisher::replay_text_has_no_continue("not json"));

    // The requests.
    let clean = finisher::check_finish_params(&params(&replay_text(GAME, ROOT, "WON"))).unwrap();
    assert!(clean.clean_run);
    let cont = finisher::check_finish_params(&params(&continued_run())).unwrap();
    assert!(!cont.clean_run);

    // Santa Run as recorded, cut off long before the win (public test data must not be a run
    // the referee would print for): once without Continue, once with it. Cut off, the run
    // can't be claimed; marked as won, it hands over like a finished one.
    let santa = |replay: &str| {
        let run: Value = serde_json::from_str(replay).unwrap();
        json!({
            "version": "1",
            "game_root": format!("cid://{}", run["root"].as_str().unwrap()),
            "game_id": run["game_id"],
            "name": "santarun",
            "title": "Santa Run",
            "replay": replay
        })
    };
    let won = |replay: &str| {
        let mut run: Value = serde_json::from_str(replay).unwrap();
        assert!(
            run.get("end").is_none(),
            "the test runs stop before the win"
        );
        run["end"] = json!({ "status": "WON" });
        run.to_string()
    };
    let cut = finisher::check_finish_params(&santa(SANTA_CLEAN)).unwrap_err();
    assert!(cut.contains("did not finish"), "{cut}");
    let req = finisher::check_finish_params(&santa(&won(SANTA_CLEAN))).unwrap();
    assert!(req.clean_run, "the clean Santa Run");
    let req = finisher::check_finish_params(&santa(&won(SANTA_CONTINUED))).unwrap();
    assert!(!req.clean_run, "the Santa Run with Continue");
    assert!(finisher::replay_text_has_no_continue(SANTA_CLEAN));
    assert!(!finisher::replay_text_has_no_continue(SANTA_CONTINUED));
}

#[test]
fn which_nft_a_run_is_claimed_for() {
    use finisher::{choose_kind, KindChoice};
    let clean = finisher::check_finish_params(&params(&replay_text(GAME, ROOT, "WON"))).unwrap();
    let cont = finisher::check_finish_params(&params(&continued_run())).unwrap();
    let claim = |completion, reason| KindChoice::Claim {
        completion,
        reason,
        fresh: false,
    };

    // Nothing saved: the run decides.
    assert_eq!(
        choose_kind(true, None, &clean, false, false),
        claim(true, finisher::REASON_COMPLETION)
    );
    assert_eq!(
        choose_kind(true, None, &cont, false, false),
        claim(false, finisher::REASON_CONTINUE)
    );
    assert_eq!(
        choose_kind(false, None, &clean, false, false),
        claim(false, finisher::REASON_NONE)
    );
    assert_eq!(
        choose_kind(false, None, &cont, false, false),
        claim(false, finisher::REASON_NONE)
    );

    // A landed Finisher NFT: a new run without Continue earns the Completion NFT, in a new claim.
    let landed = FinisherClaim {
        game_id: GAME.to_owned(),
        state: "landed".to_owned(),
        number: 2,
        holding: HOLD.to_owned(),
        holding_open: true,
        submitted: true,
        replay_sha256: "ab".repeat(32),
        ..Default::default()
    };
    assert_eq!(
        choose_kind(true, Some(&landed), &clean, false, false),
        KindChoice::Claim {
            completion: true,
            reason: finisher::REASON_UPGRADE,
            fresh: true
        }
    );
    // Not its own run, not a run with Continue, not with no Completion collection.
    let mut own = landed.clone();
    own.replay_sha256 = clean.replay_sha256.clone();
    assert_eq!(
        choose_kind(true, Some(&own), &clean, false, false),
        KindChoice::Already
    );
    let mut earned = landed.clone();
    earned.earned_runs = vec![clean.replay_sha256.clone()];
    assert_eq!(
        choose_kind(true, Some(&earned), &clean, false, false),
        KindChoice::Already
    );
    assert_eq!(
        choose_kind(true, Some(&landed), &cont, false, false),
        KindChoice::Already
    );
    assert_eq!(
        choose_kind(false, Some(&landed), &clean, false, false),
        KindChoice::Already
    );
    // A landed Completion NFT is final; one on its way answers by itself.
    let mut done = landed.clone();
    done.completion = true;
    assert_eq!(
        choose_kind(true, Some(&done), &clean, false, false),
        KindChoice::Already
    );
    let mut on_way = landed.clone();
    on_way.state = "verified".to_owned();
    assert_eq!(
        choose_kind(true, Some(&on_way), &clean, false, false),
        KindChoice::Already
    );

    // A holding opened (or maybe opened) for the Finisher NFT keeps the claim on it.
    let bound = FinisherClaim {
        game_id: GAME.to_owned(),
        holding: HOLD.to_owned(),
        holding_open: true,
        ..Default::default()
    };
    assert_eq!(
        choose_kind(true, Some(&bound), &clean, false, false),
        claim(false, finisher::REASON_EARLIER_FINISHER)
    );
    assert_eq!(
        choose_kind(true, Some(&bound), &cont, false, false),
        claim(false, finisher::REASON_CONTINUE)
    );
    let mut maybe = bound.clone();
    maybe.holding_open = false;
    maybe.holding_maybe_sent = true;
    assert!(maybe.holding_bound());
    assert_eq!(
        choose_kind(true, Some(&maybe), &clean, false, false),
        claim(false, finisher::REASON_EARLIER_FINISHER)
    );
    // One for the Completion NFT takes only a run without Continue.
    let mut bound_c = bound.clone();
    bound_c.completion = true;
    assert_eq!(
        choose_kind(true, Some(&bound_c), &clean, false, false),
        claim(true, finisher::REASON_COMPLETION)
    );
    assert_eq!(
        choose_kind(true, Some(&bound_c), &cont, false, false),
        KindChoice::Refuse(finisher::CONTINUE_WAITS_WORDS.to_owned())
    );
    assert_eq!(
        choose_kind(true, Some(&bound_c), &cont, true, true),
        claim(true, finisher::REASON_EARLIER_CLEAN),
        "its stored run without Continue goes on"
    );
    assert_eq!(
        choose_kind(true, Some(&bound_c), &clean, true, false),
        KindChoice::Refuse(finisher::CONTINUE_WAITS_WORDS.to_owned()),
        "the run that would be sent is the stored one, with Continue"
    );
    assert_eq!(
        choose_kind(false, Some(&bound_c), &clean, false, false),
        KindChoice::Refuse(finisher::COMPLETION_NOT_LISTED_WORDS.to_owned())
    );

    // Nothing bound (a holding made but never opened, or none): the run that is sent decides.
    let loose = FinisherClaim {
        game_id: GAME.to_owned(),
        holding: HOLD.to_owned(),
        completion: true,
        ..Default::default()
    };
    assert!(!loose.holding_bound());
    assert_eq!(
        choose_kind(true, Some(&loose), &cont, false, false),
        claim(false, finisher::REASON_CONTINUE)
    );
    assert_eq!(
        choose_kind(true, Some(&loose), &clean, true, false),
        claim(false, finisher::REASON_STORED_EARLIER)
    );
    assert_eq!(
        choose_kind(true, Some(&loose), &cont, true, true),
        claim(true, finisher::REASON_EARLIER_CLEAN)
    );
    // A run that earned this game an NFT here never goes again.
    let mut after = loose.clone();
    after.earned_runs = vec![clean.replay_sha256.clone()];
    assert_eq!(
        choose_kind(true, Some(&after), &clean, false, false),
        KindChoice::Refuse(finisher::RUN_EARNED_WORDS.to_owned())
    );

    // The new claim keeps the game's names and the runs that earned an NFT, nothing paid.
    let mut named = landed.clone();
    named.name = "gauntletrun".to_owned();
    named.title = "Gauntlet Run".to_owned();
    named.earned_runs = (0..20).map(|i| format!("{i:064}")).collect();
    let fresh = finisher::fresh_after_landed(&named);
    assert_eq!(fresh.title, "Gauntlet Run");
    assert!(!finisher::anything_started(&fresh));
    assert!(fresh.holding.is_empty() && fresh.state.is_empty() && !fresh.completion);
    assert_eq!(fresh.earned_runs.len(), 16, "capped");
    assert_eq!(fresh.earned_runs.last().unwrap(), &landed.replay_sha256);
    assert!(fresh.earned(&landed.replay_sha256));
}

#[test]
fn completion_words_name_the_completion_nft_and_finisher_words_stay() {
    assert_eq!(
        finisher::refusal_words("ALREADY_CLAIMED", "", Some(1), true),
        "You already claimed this game's Completion NFT (#1)."
    );
    assert_eq!(
        finisher::refusal_words("ALREADY_CLAIMED", "", Some(1), false),
        "You already claimed this game's Finisher NFT (#1)."
    );
    assert_eq!(
        finisher::refusal_words("USED_CONTINUE", "Continue was used", None, true),
        finisher::USED_CONTINUE_WORDS
    );
    assert_eq!(
        finisher::refusal_words("USED_CONTINUE", "", None, false),
        finisher::USED_CONTINUE_WORDS
    );
    assert!(finisher::replay_is_spent("USED_CONTINUE"));
    assert!(finisher::USED_CONTINUE_WORDS.contains("Nothing more was paid"));
    assert!(finisher::USED_CONTINUE_WORDS.contains("holding is kept"));
    assert!(finisher::refusal_words("NOT_WON", "", None, true).contains("a Completion NFT"));
    assert_eq!(
        finisher::refusal_words("NOT_WON", "", None, false),
        "The referee replayed your run and it did not finish the game, so it can't earn a Finisher NFT. Finish the whole game in LNS Browser and claim again."
    );
    assert_eq!(
        finisher::refusal_words("REPLAY_USED", "", None, false),
        "This run was already used for a Finisher NFT. Finish the game again for a new run."
    );
    assert_eq!(
        finisher::refusal_words("REPLAY_USED", "", None, true),
        "This run was already used for an NFT. Finish the game again for a new run."
    );
    assert_eq!(
        finisher::accepted_words("Santa Run", "verified", Some(1), true),
        "Verified. Your Completion NFT #1 is on its way: see Logos Pioneers → Collections."
    );
    assert_eq!(
        finisher::accepted_words("Santa Run", "landed", Some(1), true),
        "Your Completion NFT #1 for Santa Run is in Logos Pioneers → Collections."
    );
    for words in [
        finisher::USED_CONTINUE_WORDS,
        finisher::CONTINUE_WAITS_WORDS,
        finisher::COMPLETION_NOT_LISTED_WORDS,
        finisher::RUN_EARNED_WORDS,
        finisher::CLAIM_CHANGED_WORDS,
        finisher::COMPLETION_OFF_WORDS,
        crate::jobs::COMPLETION_CHECK_WORDS,
    ] {
        assert_plain(words);
        assert!(words.ends_with('.'), "{words}");
    }
    // A Completion claim's view says so; a 0.8.0 one is a Finisher claim.
    let mut c = FinisherClaim {
        game_id: GAME.to_owned(),
        ..Default::default()
    };
    assert_eq!(finisher::claim_view(&c)["nft"], "Finisher");
    c.completion = true;
    assert_eq!(finisher::claim_view(&c)["nft"], "Completion");
    assert_eq!(finisher::claim_view(&c)["completion"], true);
}

#[test]
fn claims_saved_by_080_load_as_finisher_claims() {
    let dir = temp_dir("compat080");
    // As 0.8.0 wrote them: no completion, clean_run or earned_runs.
    let saved_080 = json!({ "claims": [
        {
            "game_id": GAME, "root": ROOT, "name": "gauntletrun", "title": "Gauntlet Run",
            "config": FIN_CONFIG, "definition": FIN_DEF, "collection_name": "Gauntlet Run Finishers",
            "uri": "", "replay_root": ROOT, "replay_sha256": "ab".repeat(32), "replay_chars": 300,
            "replay_cid": REPLAY_CID, "upload_started": true, "paid_earlier": false,
            "holding": HOLD, "holding_open": true, "holding_tx": "cd".repeat(32),
            "submitted": true, "state": "landed", "number": 2, "last_code": "", "message": "",
            "note": "", "updated_ms": 1766570000000u64
        },
        { "game_id": OTHER_GAME, "root": ROOT, "holding": HOLD, "holding_maybe_sent": true }
    ]});
    std::fs::write(
        dir.join(finisher::STATE_FILE),
        serde_json::to_string_pretty(&saved_080).unwrap(),
    )
    .unwrap();
    let st = finisher::FinisherLocalState::load(&dir);
    let c = st.get(GAME).unwrap();
    assert_eq!(c.state, "landed");
    assert!(!c.completion);
    assert_eq!(c.clean_run, None);
    assert!(c.earned_runs.is_empty());
    assert_eq!(finisher::claim_view(c)["nft"], "Finisher");
    let pending = st.get(OTHER_GAME).unwrap();
    assert!(!pending.completion);
    assert!(
        pending.holding_bound(),
        "a holding that may have been opened stays its own"
    );
    // Its run, read from its file when it matters (none here): it may have used Continue.
    assert!(!finisher::stored_run_clean(&dir, pending));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn a_completion_claim_runs_end_to_end_and_shows_the_runs_note() {
    let fx = fixture("cmp-e2e");
    fx.flag("games-completion", true);
    let mut core = fx.core_v4();
    let run = replay_text(GAME, ROOT, "WON");

    // A run without Continue: the sheet offers the Completion NFT, before anything is paid.
    let quote = call(&mut core, "quote", &params(&run));
    assert_eq!(quote["ok"], true, "{quote}");
    assert_eq!(quote["already"], false, "{quote}");
    assert_eq!(quote["nft"], "completion", "{quote}");
    assert_eq!(quote["completion"], true);
    assert_eq!(quote["reason"], "completion");
    assert_eq!(quote["collection"]["config"], CMP_CONFIG);
    assert_eq!(quote["collection"]["name"], "Santa Run Completion");
    assert!(quote["collection"]["description"]
        .as_str()
        .unwrap()
        .contains("with no Continue"));
    assert_eq!(
        fx.runs("chunk-upload") + fx.runs("holding-open"),
        0,
        "a quote pays nothing"
    );

    // Approved for the Completion NFT: stored, opened for the Completion collection, asked.
    let job = start_and_wait(&mut core, &with_nft(&params(&run), "completion"));
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(job["result"]["code"], "BUSY", "{job}");
    let c = saved(&fx.dir, GAME);
    assert!(c.completion);
    assert_eq!(c.clean_run, Some(true));
    assert_eq!(c.config, CMP_CONFIG);
    assert_eq!(c.definition, CMP_DEF);
    assert_eq!(row(&mut core, GAME)["nft"], "Completion");
    let job = start_and_wait(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(
        job["words"],
        "Verified. Your Completion NFT #2 is on its way: see Logos Pioneers → Collections."
    );
    assert_eq!(fx.runs("chunk-upload"), 1);
    assert_eq!(fx.runs("holding-open"), 1);

    // Printed: checked on chain under mint v4, with the referee's note.
    fx.print_completion_copy();
    let st = call(&mut core, "status", &json!({ "game_id": GAME }));
    assert_eq!(st["claim"]["state"], "landed", "{st}");
    assert_eq!(st["claim"]["nft"], "Completion", "{st}");
    let held: Value = serde_json::from_str(&core.collections_state()).unwrap();
    let copy = &held["copies"][0];
    assert_eq!(copy["config"], CMP_CONFIG, "{held}");
    assert_eq!(copy["copy_number"], 2);
    assert_eq!(copy["verified_on_chain"], true, "{held}");
    assert_eq!(copy["completion"]["character"], "Elf", "{held}");
    assert_eq!(copy["completion"]["score"], "9970");
    assert_eq!(copy["completion"]["time"], "8:32.25");
    assert_eq!(copy["completion"]["lives_lost"], "0");
    assert_eq!(copy["completion"]["picture"], NOTE_PICTURE);
    assert!(
        copy.get("note_hex").is_none(),
        "the bytes stay in the core: {copy}"
    );

    // Another run: already held, nothing paid.
    let later = call(&mut core, "quote", &params(&run.replace("120", "121")));
    assert_eq!(later["already"], true, "{later}");
    assert_eq!(
        later["message"],
        "You already claimed this game's Completion NFT (#2)."
    );
    let later = call(&mut core, "quote", &params(&continued_run()));
    assert_eq!(
        later["already"], true,
        "a landed Completion NFT is final: {later}"
    );
    assert_eq!(fx.runs("chunk-upload"), 1);
    let _ = std::fs::remove_dir_all(&fx.dir);
}

/// A game's first Completion collection, made-up ids (0.8.2: Santa Run's Completion NFT moved
/// to a new collection).
const OLD_CMP_DEF: &str = "2GfWxto3yDb8f6WiYyQuWguDcG31HdrW8hYHqdGRtvVJ";
const OLD_CMP_CONFIG: &str = "4Qpi7xogNu2baVE3rSaME9p6p65eWyavyFiVE16jKeb1";
const OLD_CMP_HOLD: &str = "CY2h9HMhStcnSpJpSLu66LgRivypiN8GpGVpbq46K7Cd";

#[cfg(unix)]
#[test]
fn a_completion_nft_of_a_moved_collection_doesnt_block_the_new_one_and_stays_held() {
    let fx = fixture("cmp-moved");
    fx.flag("games-completion", true);
    let mut core = fx.core_v4();
    // A copy of the game's old Completion collection, landed and held.
    save(&fx.dir, GAME, |c| {
        c.title = "Gauntlet Run".to_owned();
        c.state = "landed".to_owned();
        c.completion = true;
        c.number = 4;
        c.config = OLD_CMP_CONFIG.to_owned();
        c.definition = OLD_CMP_DEF.to_owned();
        c.holding = OLD_CMP_HOLD.to_owned();
        c.holding_open = true;
        c.submitted = true;
        c.upload_started = true;
        c.replay_cid = REPLAY_CID.to_owned();
        c.replay_sha256 = "11".repeat(32);
    });
    crate::collections::CollectionsLocalState::update(&fx.dir, |st| {
        st.record_copy(crate::collections::HeldCopyRecord {
            config: OLD_CMP_CONFIG.to_owned(),
            definition: OLD_CMP_DEF.to_owned(),
            name: "Santa Run Completion".to_owned(),
            holding: OLD_CMP_HOLD.to_owned(),
            copy_number: 4,
            mint_program: MINT_V4.to_owned(),
            records_copies: true,
            ..Default::default()
        });
    })
    .unwrap();
    // The old copy is on chain: copy #4 in its holding.
    let mut old_copy = vec![2u8];
    old_copy.extend_from_slice(&bs58::decode(OLD_CMP_DEF).into_vec().unwrap());
    old_copy.push(1);
    fx.chain
        .lock()
        .unwrap()
        .insert((OLD_CMP_HOLD.to_owned(), NFT.to_owned()), old_copy);
    let run = replay_text(GAME, ROOT, "WON");

    // The game lists another Completion collection now: the old copy doesn't count for it.
    let quote = call(&mut core, "quote", &params(&run));
    assert_eq!(quote["ok"], true, "{quote}");
    assert_eq!(quote["already"], false, "{quote}");
    assert_eq!(quote["nft"], "completion", "{quote}");
    assert_eq!(
        quote["reason"], "completion",
        "not the upgrade words: {quote}"
    );
    assert_eq!(quote["collection"]["config"], CMP_CONFIG);
    // A run with Continue is offered the Finisher NFT (no held Completion NFT of this game).
    let cont = call(&mut core, "quote", &params(&continued_run()));
    assert_eq!(cont["already"], false, "{cont}");
    assert_eq!(cont["nft"], "finisher", "{cont}");

    // Claimed: a new holding, opened for the listed collection.
    let job = start_and_wait(&mut core, &with_nft(&params(&run), "completion"));
    assert_eq!(job["result"]["code"], "BUSY", "{job}");
    let c = saved(&fx.dir, GAME);
    assert_eq!(
        (c.config.as_str(), c.definition.as_str()),
        (CMP_CONFIG, CMP_DEF)
    );
    assert_eq!(c.holding, HOLD, "a new holding");
    assert!(
        c.earned("11".repeat(32).as_str()),
        "the old copy's run stays earned"
    );
    let job = start_and_wait(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    assert_eq!(job["state"], "done", "{job}");
    fx.print_completion_copy();
    let st = call(&mut core, "status", &json!({ "game_id": GAME }));
    assert_eq!(st["claim"]["state"], "landed", "{st}");

    // Both copies are held, checked on chain: the old one stays in Your copies.
    let held: Value = serde_json::from_str(&core.collections_state()).unwrap();
    let copies = held["copies"].as_array().unwrap();
    let old = copies
        .iter()
        .find(|c| c["config"] == OLD_CMP_CONFIG)
        .unwrap_or_else(|| panic!("the old copy is listed: {held}"));
    assert_eq!(old["copy_number"], 4, "{held}");
    assert_eq!(old["verified_on_chain"], true, "{held}");
    let new = copies.iter().find(|c| c["config"] == CMP_CONFIG);
    assert_eq!(new.unwrap()["copy_number"], 2, "{held}");
    // A landed copy of the listed collection is final, as before.
    let later = call(&mut core, "quote", &params(&run.replace("120", "121")));
    assert_eq!(later["already"], true, "{later}");
    assert_eq!(fx.runs("chunk-upload"), 1);
    let _ = std::fs::remove_dir_all(&fx.dir);
}

/// A Finisher NFT copy's holding, made up.
const FIN_HELD_HOLD: &str = "9F74TjpF9PEe23WvDSo6VoA4nNfZAkm3AnK47NU69eKS";

#[cfg(unix)]
#[test]
fn a_held_finisher_nft_after_a_moved_completion_nft_gets_its_own_record() {
    let fx = fixture("cmp-moved-fin");
    fx.flag("games-completion", true);
    let mut core = fx.core_v4();
    // Landed: a copy of the game's old Completion collection (its claim on file), and the
    // game's Finisher NFT #7 under Your copies.
    save(&fx.dir, GAME, |c| {
        c.title = "Gauntlet Run".to_owned();
        c.state = "landed".to_owned();
        c.completion = true;
        c.number = 4;
        c.config = OLD_CMP_CONFIG.to_owned();
        c.definition = OLD_CMP_DEF.to_owned();
        c.collection_name = "Gauntlet Run Completion".to_owned();
        c.holding = OLD_CMP_HOLD.to_owned();
        c.holding_open = true;
        c.submitted = true;
        c.upload_started = true;
        c.replay_cid = REPLAY_CID.to_owned();
        c.replay_sha256 = "11".repeat(32);
    });
    crate::collections::CollectionsLocalState::update(&fx.dir, |st| {
        st.record_copy(crate::collections::HeldCopyRecord {
            config: OLD_CMP_CONFIG.to_owned(),
            definition: OLD_CMP_DEF.to_owned(),
            name: "Gauntlet Run Completion".to_owned(),
            holding: OLD_CMP_HOLD.to_owned(),
            copy_number: 4,
            ..Default::default()
        });
        st.record_copy(crate::collections::HeldCopyRecord {
            config: FIN_CONFIG.to_owned(),
            definition: FIN_DEF.to_owned(),
            name: "Gauntlet Run Finishers".to_owned(),
            holding: FIN_HELD_HOLD.to_owned(),
            copy_number: 7,
            ..Default::default()
        });
    })
    .unwrap();

    // A run with Continue earns the Finisher NFT, which is held: nothing to pay, and the claim's
    // record becomes that copy's, not the old Completion NFT's holding with the Finisher's number.
    let cont = call(&mut core, "quote", &params(&continued_run()));
    assert_eq!(cont["already"], true, "{cont}");
    assert_eq!(
        cont["message"], "You already claimed this game's Finisher NFT (#7).",
        "{cont}"
    );
    let c = saved(&fx.dir, GAME);
    assert_eq!(
        (
            c.completion,
            c.number,
            c.config.as_str(),
            c.definition.as_str(),
            c.holding.as_str(),
            c.collection_name.as_str()
        ),
        (
            false,
            7,
            FIN_CONFIG,
            FIN_DEF,
            FIN_HELD_HOLD,
            "Gauntlet Run Finishers"
        )
    );
    assert!(
        c.earned("11".repeat(32).as_str()),
        "the old copy's run stays earned"
    );
    let held = crate::collections::CollectionsLocalState::load(&fx.dir);
    assert!(
        held.copies
            .iter()
            .any(|h| h.config == OLD_CMP_CONFIG && h.copy_number == 4),
        "the old Completion NFT stays in Your copies"
    );

    // A run without Continue still earns the listed Completion NFT.
    let clean = call(&mut core, "quote", &params(&replay_text(GAME, ROOT, "WON")));
    assert_eq!(clean["already"], false, "{clean}");
    assert_eq!(clean["nft"], "completion", "{clean}");
    assert_eq!(clean["collection"]["config"], CMP_CONFIG, "{clean}");
    assert_eq!(fx.runs("chunk-upload") + fx.runs("holding-open"), 0);
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[test]
fn only_a_landed_completion_nft_of_another_collection_counts_as_moved() {
    let c = FinisherClaim {
        game_id: GAME.to_owned(),
        state: "landed".to_owned(),
        completion: true,
        definition: OLD_CMP_DEF.to_owned(),
        ..Default::default()
    };
    assert!(finisher::completion_moved(&c, Some(CMP_DEF)));
    assert!(
        !finisher::completion_moved(&c, Some(OLD_CMP_DEF)),
        "the same one"
    );
    assert!(!finisher::completion_moved(&c, None), "none listed now");
    assert!(!finisher::completion_moved(&c, Some("")));
    let finisher_nft = FinisherClaim {
        completion: false,
        ..c.clone()
    };
    assert!(!finisher::completion_moved(&finisher_nft, Some(CMP_DEF)));
    let on_its_way = FinisherClaim {
        state: "sent".to_owned(),
        ..c.clone()
    };
    assert!(!finisher::completion_moved(&on_its_way, Some(CMP_DEF)));
    let unknown = FinisherClaim {
        definition: String::new(),
        ..c
    };
    assert!(!finisher::completion_moved(&unknown, Some(CMP_DEF)));
}

#[cfg(unix)]
#[test]
fn a_run_with_continue_earns_the_finisher_nft_and_one_run_never_earns_both() {
    let fx = fixture("cmp-continue");
    fx.flag("games-completion", true);
    let mut core = fx.core_v4();
    let cont = continued_run();

    // Continue: the Finisher NFT, and the sheet says why.
    let quote = call(&mut core, "quote", &params(&cont));
    assert_eq!(quote["nft"], "finisher", "{quote}");
    assert_eq!(quote["reason"], "continue");
    assert_eq!(quote["collection"]["config"], FIN_CONFIG);
    // Asked for the Completion NFT anyway: refused, nothing paid or sent.
    let refused = start(&mut core, &with_nft(&params(&cont), "completion"));
    assert_eq!(refused["ok"], false, "{refused}");
    assert_eq!(refused["error"], finisher::CLAIM_CHANGED_WORDS);
    assert_eq!(
        ok_state(&refused["answer"]),
        (json!(false), json!("refused"))
    );
    assert_eq!(fx.runs("chunk-upload") + fx.runs("new-public-account"), 0);

    // The Finisher NFT lands.
    let job = start_and_wait(&mut core, &with_nft(&params(&cont), "finisher"));
    assert_eq!(job["result"]["code"], "BUSY", "{job}");
    assert!(!saved(&fx.dir, GAME).completion);
    let job = start_and_wait(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    assert_eq!(job["state"], "done", "{job}");
    fx.print_copy();
    let st = call(&mut core, "status", &json!({ "game_id": GAME }));
    assert_eq!(st["claim"]["state"], "landed", "{st}");

    // The same run again: already, never the Completion NFT too.
    let again = call(&mut core, "quote", &params(&cont));
    assert_eq!(again["already"], true, "{again}");
    assert_eq!(
        again["message"],
        "You already claimed this game's Finisher NFT (#2)."
    );
    let again = start(&mut core, &with_nft(&params(&cont), "completion"));
    assert!(again["already"].is_object(), "{again}");

    // A new run without Continue: the Completion NFT, in a new claim with its own holding.
    let clean = replay_text(GAME, ROOT, "WON");
    let up = call(&mut core, "quote", &params(&clean));
    assert_eq!(up["already"], false, "{up}");
    assert_eq!(up["nft"], "completion", "{up}");
    assert_eq!(up["reason"], "upgrade");
    assert_eq!(up["reuse_holding"], false);
    assert_eq!(up["costs"]["holding"], "1600000", "a new holding: {up}");
    // Leaving that sheet answers with the Finisher NFT LNS Browser was told of.
    assert_eq!(up["left_answer"]["state"], "landed", "{up}");
    assert_eq!(up["left_answer"]["ok"], true);
    fx.flag("holding-2", true);
    let job = start_and_wait(&mut core, &with_nft(&params(&clean), "completion"));
    assert_eq!(job["state"], "done", "{job}");
    let c = saved(&fx.dir, GAME);
    assert!(c.completion);
    assert_eq!(c.holding, CMP_HOLD_LIVE);
    assert_eq!(c.earned_runs.len(), 1, "the Finisher's run is kept: {c:?}");
    assert_eq!(fx.runs("new-public-account"), 2);
    assert_eq!(fx.runs("holding-open"), 2);
    fx.print_live_completion_copy();
    let st = call(&mut core, "status", &json!({ "game_id": GAME }));
    assert_eq!(st["claim"]["state"], "landed", "{st}");
    assert_eq!(st["claim"]["number"], 1, "the live copy #1: {st}");
    let held: Value = serde_json::from_str(&core.collections_state()).unwrap();
    let copies = held["copies"].as_array().unwrap();
    assert_eq!(copies.len(), 2, "both NFTs: {held}");
    let cmp = copies.iter().find(|c| c["config"] == CMP_CONFIG).unwrap();
    assert_eq!(cmp["holding"], CMP_HOLD_LIVE);
    assert_eq!(cmp["completion"]["time"], "8:32.25", "{cmp}");
    let fin = copies.iter().find(|c| c["config"] == FIN_CONFIG).unwrap();
    assert!(fin["completion"].is_null(), "{fin}");

    // The first run once more, and the new one: both are done.
    for run in [&cont, &clean] {
        let q = call(&mut core, "quote", &params(run));
        assert_eq!(q["already"], true, "{q}");
    }
    let posts = fx.posts.load(Ordering::Relaxed);
    let again = start(&mut core, &with_nft(&params(&clean), "completion"));
    assert!(again["already"].is_object(), "{again}");
    assert_eq!(fx.posts.load(Ordering::Relaxed), posts, "never asked again");
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[cfg(unix)]
#[test]
fn continue_found_by_the_referee_pays_nothing_more_and_keeps_the_holding() {
    let fx = fixture("cmp-used-continue");
    fx.flag("games-completion", true);
    fx.flag("referee-continue", true);
    let mut core = fx.core_v4();
    let run = replay_text(GAME, ROOT, "WON");
    let job = start_and_wait(&mut core, &with_nft(&params(&run), "completion"));
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(job["result"]["code"], "USED_CONTINUE", "{job}");
    assert_eq!(job["error"], finisher::USED_CONTINUE_WORDS, "{job}");
    // Paid for: never "refused" to LNS Browser; no Try again for this run.
    assert_eq!(
        ok_state(&job["result"]["answer"]),
        (json!(true), json!("working"))
    );
    assert_eq!(job["result"]["can_retry"], false, "{job}");
    let c = saved(&fx.dir, GAME);
    assert!(c.completion && c.holding_open);

    // The same run again: its refusal, nothing sent.
    let again = call(&mut core, "quote", &params(&run));
    assert_eq!(again["ok"], false, "{again}");
    assert_eq!(again["message"], finisher::USED_CONTINUE_WORDS);
    assert_eq!(again["answer"]["ok"], true, "paid for: {again}");
    // A run with Continue can't go on with this holding.
    let cont = call(&mut core, "quote", &params(&continued_run()));
    assert_eq!(cont["ok"], false, "{cont}");
    assert_eq!(cont["message"], finisher::CONTINUE_WAITS_WORDS);
    assert_eq!(cont["answer"]["ok"], true, "{cont}");
    let refused = start(&mut core, &with_nft(&params(&continued_run()), "finisher"));
    assert_eq!(refused["ok"], false, "{refused}");
    assert_eq!(refused["error"], finisher::CLAIM_CHANGED_WORDS);
    assert_eq!(refused["answer"]["ok"], true, "{refused}");

    // A new run without Continue goes on with the holding: only its record is paid for.
    fx.flag("referee-continue", false);
    let clean = run.replace("120", "122");
    let q = call(&mut core, "quote", &params(&clean));
    assert_eq!(q["nft"], "completion", "{q}");
    assert_eq!(q["costs"]["holding"], "0", "{q}");
    assert_eq!(q["reuse_holding"], true);
    let job = start_and_wait(&mut core, &with_nft(&params(&clean), "completion"));
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(fx.runs("chunk-upload"), 2);
    assert_eq!(fx.runs("new-public-account"), 1);
    assert_eq!(fx.runs("holding-open"), 1, "opened once");
    let _ = std::fs::remove_dir_all(&fx.dir);
}

#[test]
fn the_live_santa_run_row_lists_its_completion_nft() {
    // GET https://lez.itsremi.app/faucet/pioneers/finisher/games, 2026-12-25 (Santa Run's row).
    let live = r#"{"games": [{"game_id": "dfb2ccd1339fafc10196520a6a6b31a4", "name": "santarun", "title": "Santa Run", "roots": ["zz3MgqSM57PweTLYCumxpZFEA2osLwpd5NpugVF5413CVxDNznaZC"], "collection": "r5ZgjoemqKexyehEA8FxJUuG3yByHAP7Rqhz7YKi29g", "config": "9yjzHJBrrmurM22tvVG7NGAZYsh28yxd1zKhaHDDf5vX", "minted": 0, "completion": {"mint_program": "2FrbT6PkM9En9ZkYV8CYxVwNXRRqibEsKvnv1PmXngP9", "collection": "GMXMrzxPGUChufZjTKQoCxQpPxHAGeMtqnhGnwow4sgo", "config": "7AqYKzSyprCQsza39wT2vbMsUthP7MDEvvWWuQyJKT7Y", "rule": "three-lives"}}]}"#;
    let body: Value = serde_json::from_str(live).unwrap();
    let games = finisher::parse_games(&body, MINT_V4);
    assert_eq!(games.len(), 1);
    let g = &games[0];
    assert_eq!(g.title, "Santa Run");
    assert_eq!(g.collection, "r5ZgjoemqKexyehEA8FxJUuG3yByHAP7Rqhz7YKi29g");
    let c = g.completion.as_ref().unwrap();
    assert_eq!(c.collection, CMP_DEF);
    assert_eq!(c.config, CMP_CONFIG);
    assert_eq!(c.rule, "three-lives");
    // An app with mint v4 off reads the same row as a Finisher game only.
    assert!(finisher::parse_games(&body, "")[0].completion.is_none());
    // The real run records hand over for it.
    let run: Value = serde_json::from_str(SANTA_CLEAN).unwrap();
    assert_eq!(run["game_id"], g.game_id.as_str());
    assert_eq!(
        g.knows_root(run["root"].as_str().unwrap()),
        Some(g.roots[0].as_str())
    );
}

#[cfg(unix)]
#[test]
fn an_upgrade_stopped_before_paying_never_offers_a_second_finisher_nft() {
    let fx = fixture("cmp-upgrade-stopped");
    fx.flag("games-completion", true);
    let mut core = fx.core_v4();
    let cont = continued_run();
    let job = start_and_wait(&mut core, &with_nft(&params(&cont), "finisher"));
    assert_eq!(job["result"]["code"], "BUSY", "{job}");
    let job = start_and_wait(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    assert_eq!(job["state"], "done", "{job}");
    fx.print_copy();
    let st = call(&mut core, "status", &json!({ "game_id": GAME }));
    assert_eq!(st["claim"]["state"], "landed", "{st}");
    let paid = (fx.runs("chunk-upload"), fx.runs("new-public-account"));

    // The Completion NFT is started for a clean run, then stops before anything is paid
    // (the referee's list no longer shows it): the game's slot now holds that new claim.
    fx.flag("games-completion", false);
    let clean = replay_text(GAME, ROOT, "WON");
    let job = start_and_wait(&mut core, &with_nft(&params(&clean), "completion"));
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(job["error"], finisher::COMPLETION_NOT_LISTED_WORDS, "{job}");
    assert_eq!(
        (fx.runs("chunk-upload"), fx.runs("new-public-account")),
        paid
    );
    assert!(saved(&fx.dir, GAME).completion);

    // Another run with Continue: the Finisher NFT is held, so it answers "already" and opens
    // no second holding.
    fx.flag("games-completion", true);
    let cont2 = replay_with_runs(json!([[2, 90], [514, 1], [6, 25]]));
    let q = call(&mut core, "quote", &params(&cont2));
    assert_eq!(q["already"], true, "{q}");
    assert_eq!(
        q["message"],
        "You already claimed this game's Finisher NFT (#2)."
    );
    let again = start(&mut core, &with_nft(&params(&cont2), "finisher"));
    assert!(again["already"].is_object(), "{again}");
    assert_eq!(
        (fx.runs("chunk-upload"), fx.runs("new-public-account")),
        paid
    );
    let c = saved(&fx.dir, GAME);
    assert!(!c.completion && c.accepted(), "{c:?}");
    // The run that earned it is still known; the stopped clean run never earned anything, so
    // it is still offered the Completion NFT.
    use sha2::Digest;
    let cont_sha = hex::encode(sha2::Sha256::digest(cont.as_bytes()));
    assert!(c.earned(&cont_sha), "{c:?}");
    let q = call(&mut core, "quote", &params(&cont));
    assert_eq!(q["already"], true, "{q}");
    let q = call(&mut core, "quote", &params(&clean));
    assert_eq!(q["already"], false, "{q}");
    assert_eq!(
        (q["nft"].clone(), q["reason"].clone()),
        (json!("completion"), json!("upgrade"))
    );
    let _ = std::fs::remove_dir_all(&fx.dir);
}

// ── The referee's list of printed copies (0.8.1) ──────────────────────────────
// Made-up ids, pictures and runs: only the shape is the live answer's.

const COPIES_GAME: &str = "0123456789abcdef0123456789abcdef";

fn fake_id(n: u8) -> String {
    bs58::encode([n; 32]).into_string()
}

fn fake_cid(n: u8) -> String {
    format!("cid://{}", crate::art::encode_cid(&[n; 32]))
}

fn copy_row(number: u64, n: u8) -> Value {
    json!({ "number": number, "holding": fake_id(n), "character": "Elf", "picture": fake_cid(n),
        "score": 9000 + number, "time_ms": 500_000 + number * 1_250, "lives_lost": number % 2 })
}

fn changed(mut v: Value, change: impl FnOnce(&mut Value)) -> Value {
    change(&mut v);
    v
}

fn copies_body(copies: Vec<Value>) -> Value {
    json!({ "version": 1, "game": COPIES_GAME, "collection": fake_id(0x5c), "nft": "completion",
        "printed": 5, "copies": copies })
}

#[test]
fn printed_copies_keep_only_well_formed_entries() {
    let max = finisher::parse_copies(
        &copies_body(vec![changed(copy_row(5, 0x25), |c| {
            c["score"] = json!(collections::NOTE_MAX_SCORE);
            c["time_ms"] = json!(collections::NOTE_MAX_TIME_MS);
            c["lives_lost"] = json!(collections::NOTE_MAX_LIVES);
        })]),
        COPIES_GAME,
    )
    .unwrap();
    assert_eq!(max.copies.len(), 1, "the caps themselves are fine");
    assert_eq!(max.copies[0].view()["time"], "120:00.00");

    let mut rows = vec![
        copy_row(1, 0x21),
        changed(copy_row(2, 0x22), |c| {
            c["character"] = json!("Mrs.\u{202E} Claus\u{7}")
        }),
    ];
    let bad: Vec<(&str, Value)> = vec![
        ("number 0", json!(0)),
        ("number past printed", json!(6)),
        ("number negative", json!(-1)),
        ("number fractional", json!(2.5)),
        ("number as text", json!("3")),
    ]
    .into_iter()
    .map(|(w, v)| (w, changed(copy_row(3, 0x23), |c| c["number"] = v)))
    .collect();
    let mut hostile = bad;
    for (what, field, v) in [
        (
            "prefixed holding",
            "holding",
            json!(format!("Public/{}", fake_id(0x23))),
        ),
        ("short holding", "holding", json!("abc")),
        (
            "holding of 45",
            "holding",
            json!(format!("{}2", fake_id(0x23))),
        ),
        (
            "holding outside base58",
            "holding",
            json!(format!("0OIl{}", &fake_id(0x23)[4..])),
        ),
        ("holding of 33 bytes", "holding", json!("z".repeat(44))),
        ("holding as a number", "holding", json!(7)),
        ("empty character", "character", json!("")),
        (
            "direction-only character",
            "character",
            json!("\u{202E}\u{200F}"),
        ),
        ("long character", "character", json!("E".repeat(41))),
        (
            "bare picture",
            "picture",
            json!(fake_cid(0x23).trim_start_matches("cid://")),
        ),
        (
            "web picture",
            "picture",
            json!("https://example.com/elf.png"),
        ),
        ("bad picture", "picture", json!("cid://0OIl+/=")),
        (
            "long picture",
            "picture",
            json!(format!("cid://{}", "z".repeat(200))),
        ),
        (
            "score past the cap",
            "score",
            json!(collections::NOTE_MAX_SCORE + 1),
        ),
        ("negative score", "score", json!(-5)),
        ("fractional score", "score", json!(9000.5)),
        ("score as text", "score", json!("9000")),
        ("huge score", "score", json!(1e30)),
        (
            "time past the cap",
            "time_ms",
            json!(collections::NOTE_MAX_TIME_MS + 1),
        ),
        (
            "lives lost past the cap",
            "lives_lost",
            json!(collections::NOTE_MAX_LIVES + 1),
        ),
    ] {
        hostile.push((what, changed(copy_row(3, 0x23), |c| c[field] = v)));
    }
    for field in [
        "number",
        "holding",
        "character",
        "picture",
        "score",
        "time_ms",
        "lives_lost",
    ] {
        hostile.push((
            field,
            changed(copy_row(3, 0x23), |c| {
                c.as_object_mut().unwrap().remove(field);
            }),
        ));
    }
    hostile.push(("same number", copy_row(1, 0x29)));
    hostile.push(("same holding", copy_row(4, 0x21)));
    for v in [json!(7), json!(null), json!("copy"), json!([1, 2])] {
        hostile.push(("not an object", v));
    }
    let count = hostile.len();
    for (what, v) in hostile {
        let one = finisher::parse_copies(
            &copies_body(vec![copy_row(1, 0x21), v.clone()]),
            COPIES_GAME,
        )
        .unwrap();
        assert_eq!((one.copies.len(), one.dropped), (1, 1), "{what}: {v}");
        rows.push(v);
    }
    let list = finisher::parse_copies(&copies_body(rows), COPIES_GAME).unwrap();
    assert_eq!(list.dropped, count, "{list:?}");
    assert_eq!(list.printed, 5);
    assert_eq!(list.collection, fake_id(0x5c));
    assert_eq!(
        list.copies.iter().map(|c| c.number).collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert_eq!(
        list.copies[1].character, "Mrs. Claus",
        "direction and control characters go"
    );
    assert_eq!(list.copies[0].picture, fake_cid(0x21));
    let shown = list.copies[0].view();
    assert_eq!(
        shown,
        json!({ "number": "1", "holding": fake_id(0x21), "character": "Elf", "picture": fake_cid(0x21),
            "score": "9001", "time": "8:21.25", "time_ms": "501250", "lives_lost": "1" })
    );
}

#[test]
fn a_copies_list_that_fails_a_check_as_a_whole_is_not_read() {
    let good = copies_body(vec![copy_row(1, 0x21)]);
    assert!(finisher::parse_copies(&good, COPIES_GAME).is_ok());
    let mut cases: Vec<(&str, Value)> = Vec::new();
    for (what, field, v) in [
        ("version 2", "version", json!(2)),
        ("version as text", "version", json!("1")),
        ("version 1.5", "version", json!(1.5)),
        (
            "another game",
            "game",
            json!("00112233445566778899aabbccddeeff"),
        ),
        (
            "the game in capitals",
            "game",
            json!(COPIES_GAME.to_uppercase()),
        ),
        ("a Finisher list", "nft", json!("finisher")),
        (
            "prefixed collection",
            "collection",
            json!(format!("Public/{}", fake_id(0x5c))),
        ),
        ("short collection", "collection", json!("abc")),
        ("collection as a number", "collection", json!(5)),
        (
            "printed past the cap",
            "printed",
            json!(finisher::MAX_PRINTED + 1),
        ),
        ("printed negative", "printed", json!(-1)),
        ("printed as text", "printed", json!("5")),
        (
            "copies not a list",
            "copies",
            json!({ "1": copy_row(1, 0x21) }),
        ),
    ] {
        cases.push((what, changed(good.clone(), |b| b[field] = v)));
    }
    for field in ["version", "game", "nft", "collection", "printed", "copies"] {
        cases.push((
            field,
            changed(good.clone(), |b| {
                b.as_object_mut().unwrap().remove(field);
            }),
        ));
    }
    let too_many: Vec<Value> = (0..=finisher::MAX_LISTED_COPIES)
        .map(|i| copy_row(1, (i % 200) as u8))
        .collect();
    cases.push((
        "over 1,000 copies",
        changed(copies_body(too_many), |b| b["printed"] = json!(5000)),
    ));
    cases.push(("a list", json!([good.clone()])));
    cases.push(("text", json!("copies")));
    for (what, body) in cases {
        assert!(
            finisher::parse_copies(&body, COPIES_GAME).is_err(),
            "{what}"
        );
    }
    // Exactly 1,000 entries and the most printed are read.
    let thousand: Vec<Value> = (1..=finisher::MAX_LISTED_COPIES as u64)
        .map(|i| {
            changed(copy_row(i, 0x21), |c| {
                c["holding"] = json!(bs58::encode(i.to_le_bytes().repeat(4)).into_string())
            })
        })
        .collect();
    let list = finisher::parse_copies(
        &changed(copies_body(thousand), |b| {
            b["printed"] = json!(finisher::MAX_PRINTED)
        }),
        COPIES_GAME,
    )
    .unwrap();
    assert_eq!((list.copies.len(), list.dropped), (1000, 0));
    // None printed yet: an empty list.
    let empty = finisher::parse_copies(
        &changed(copies_body(vec![]), |b| b["printed"] = json!(0)),
        COPIES_GAME,
    )
    .unwrap();
    assert!(empty.copies.is_empty());
    // A copy can't be numbered when none were printed.
    let none = finisher::parse_copies(
        &changed(copies_body(vec![copy_row(1, 0x21)]), |b| {
            b["printed"] = json!(0)
        }),
        COPIES_GAME,
    )
    .unwrap();
    assert_eq!((none.copies.len(), none.dropped), (0, 1));
}

#[test]
fn the_copies_op_asks_the_referee_and_answers_in_plain_words() {
    const MISSING: &str = "11111111111111111111111111111111";
    const BROKEN: &str = "22222222222222222222222222222222";
    const DOWN: &str = "33333333333333333333333333333333";
    let asked: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    let body = copies_body(vec![
        copy_row(1, 0x21),
        copy_row(2, 0x22),
        copy_row(9, 0x23),
    ]);
    let referee = spawn_http_server(move |path, _| {
        seen.lock().unwrap().push(path.to_owned());
        if path.ends_with(&format!("/finisher/copies?game={COPIES_GAME}")) {
            return (200, body.to_string());
        }
        if path.ends_with(&format!("?game={MISSING}")) {
            return (404, json!({ "error": "no such game" }).to_string());
        }
        if path.ends_with(&format!("?game={BROKEN}")) {
            return (200, "{\"version\":1,".to_owned());
        }
        if path.ends_with(&format!("?game={DOWN}")) {
            return (503, "busy".to_owned());
        }
        (500, String::new())
    });
    let dir = temp_dir("copies-op");
    let faucet = format!("{}/faucet/pioneers", referee.url);
    let mut core =
        PioneersCore::with_config(dir.clone(), test_cfg("http://127.0.0.1:9", &faucet), None);

    // The game id is asked for in lowercase, at the referee's own route.
    let ok = call(
        &mut core,
        "copies",
        &json!({ "game_id": COPIES_GAME.to_uppercase() }),
    );
    assert_eq!(ok["ok"], true, "{ok}");
    assert_eq!(
        asked.lock().unwrap().clone(),
        vec![format!(
            "/faucet/pioneers/finisher/copies?game={COPIES_GAME}"
        )]
    );
    assert_eq!(ok["game_id"], COPIES_GAME);
    assert_eq!(ok["collection"], fake_id(0x5c));
    assert_eq!(ok["printed"], "5");
    assert_eq!(ok["dropped"], "1", "copy #9 of 5 printed is left out");
    let copies = ok["copies"].as_array().unwrap();
    assert_eq!(copies.len(), 2);
    assert_eq!(copies[1]["number"], "2");
    assert_eq!(copies[1]["time"], "8:22.50");
    assert_eq!(copies[1]["score"], "9002");
    assert!(ok.get("none").is_none());

    // None listed for the game (or an older referee): an empty list, not an error.
    let none = call(&mut core, "copies", &json!({ "game_id": MISSING }));
    assert_eq!(
        none,
        json!({ "ok": true, "game_id": MISSING, "copies": [], "none": true })
    );
    // An answer that can't be read, and a referee that is down: plain words, ok false.
    let broken = call(&mut core, "copies", &json!({ "game_id": BROKEN }));
    assert_eq!(
        broken,
        json!({ "ok": false, "message": finisher::COPIES_UNREADABLE_WORDS })
    );
    let down = call(&mut core, "copies", &json!({ "game_id": DOWN }));
    assert_eq!(
        down,
        json!({ "ok": false, "message": finisher::COPIES_UNREACHABLE_WORDS })
    );
    let mut away = PioneersCore::with_config(
        dir.clone(),
        test_cfg("http://127.0.0.1:9", "http://127.0.0.1:9/faucet/pioneers"),
        None,
    );
    let unreachable = call(&mut away, "copies", &json!({ "game_id": COPIES_GAME }));
    assert_eq!(unreachable["message"], finisher::COPIES_UNREACHABLE_WORDS);

    // A bad game id is never sent anywhere.
    let before = asked.lock().unwrap().len();
    for bad in [
        json!({}),
        json!({ "game_id": "nothex" }),
        json!({ "game_id": format!("{COPIES_GAME}0") }),
        json!({ "game_id": "0123456789abcdef0123456789abcde/" }),
        json!({ "game_id": 7 }),
    ] {
        let r = call(&mut core, "copies", &bad);
        assert_eq!(
            r,
            json!({ "ok": false, "message": finisher::COPIES_BAD_GAME_WORDS }),
            "{bad}"
        );
    }
    assert_eq!(asked.lock().unwrap().len(), before);
    // No faucet set up: its own words.
    let mut unset =
        PioneersCore::with_config(dir.clone(), test_cfg("http://127.0.0.1:9", ""), None);
    let r = call(&mut unset, "copies", &json!({ "game_id": COPIES_GAME }));
    assert_eq!(
        r,
        json!({ "ok": false, "message": "The faucet isn't set up yet." })
    );
    // Another app can't ask.
    let other: Value = serde_json::from_str(&core.finisher(
        &Caller::App("someone_else".to_owned()),
        "copies",
        &json!({ "game_id": COPIES_GAME }).to_string(),
    ))
    .unwrap();
    assert_eq!(other["ok"], false);
    // The unknown-op words name the new op.
    let unknown = call(&mut core, "nope", &json!({}));
    assert!(
        unknown["error"]
            .as_str()
            .unwrap()
            .contains("balance, or copies"),
        "{unknown}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
