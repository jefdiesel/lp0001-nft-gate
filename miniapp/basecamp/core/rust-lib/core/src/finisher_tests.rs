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

const MINT_V3: &str = "7k5RtUxNEGzSGVLJMJxdNbT3mTqpwx8jZDtkKbvzxbpx";
const NFT: &str = "DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w";
const ROOM: &str = "GpZ7aUR7bMARyUQgE5C3P4Jo8H1SQSMWN6BezRhphWrb";
const FIN_CONFIG: &str = "5rgtCwddmHHBQUGVx4urwegDGtBundP7Qca8y99LHHSX";
const FIN_DEF: &str = "8txFF6wdRoe529AWqUGbH6Z2cF3xeTJ2pNZ8SuUALeGz";
const REFEREE: &str = "2jArLiRtpxrmKvcww8GcK1N5pKSQYx7ddfU1XiuxePyD";
const PUB: &str = "BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH";
const PRIV: &str = "7hKAsv9WkB4Midctxxv5bppmyedBgM89FqGAuu1AZroi";
const HOLD: &str = "eeqJ2zdj2usZ7BZRFFoVnb4c5bwizaomERtu6kftE8G";
const GAME: &str = "fe1ceb2d5b6231c208f69ac7aabaf102";
const ROOT: &str = "zR9mLqx4kT2bTestRootList";
// The referee takes bare ChunkTech CIDs ("z…").
const REPLAY_CID: &str = "zz3MgqSM515M8ykdTyQxbbFNQeB5w2HksXo9RLDMspf56r2zK3nN5";

/// The Gauntlet Run Finishers config (mint v3) and its NFT definition, as read from the
/// official 0.4.1 testnet on 2026-12-24 (copy #1 printed).
const FIN_CONFIG_HEX: &str = "0309485618dafee71e5f935ca1ea405e402d360db13d66cf2ed8af4d1481bc314a28700963ecbf73865862f2f392eb032770b6ce136b28ff0a0909f14030b03ea57550e567bbf2def224e81f278d8b12023deead32bc5d7acec4accabb2caec6bb423b4ea0c56ca917f948ea58edbb6ef8a64f4d001a1c5baad6d576f091527f030000000000000000000000000000000019a93817fa9ad190ca897fbbeb45c5c4d520a2e910c081ad0d7ae445b40a99cc160000004761756e746c65742052756e2046696e6973686572733b0000006369643a2f2f7a7a334d6771534d353543537778504b6959336850423533345a5032636e6635534e714b567473736146757a50794e4a6956763970a186010000000000000000000000000001000000000000000119a93817fa9ad190ca897fbbeb45c5c4d520a2e910c081ad0d7ae445b40a99cc66000000466f722065766572796f6e652077686f2066696e6973686573204761756e746c65742052756e20286c6e733a2f2f6761756e746c657472756e2920696e204c4e532042726f777365722e20436f7079206e756d626572203d2066696e697368206f726465722e";
const FIN_DEF_HEX: &str = "00160000004761756e746c65742052756e2046696e697368657273a1860100000000000000000000000000003b0000006369643a2f2f7a7a334d6771534d353543537778504b6959336850423533345a5032636e6635534e714b567473736146757a50794e4a69567639702c000000326a41724c6952747078726d4b766377773847634b314e35704b535159783764646655315869757865507944";

fn temp_dir(label: &str) -> PathBuf {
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

fn v3_cfg(rpc: &str, faucet: &str) -> NetworkConfig {
    let mut cfg = test_cfg(rpc, faucet);
    cfg.mint_program_v3 = MINT_V3.to_owned();
    cfg.nft_program = NFT.to_owned();
    cfg.room_program = ROOM.to_owned();
    cfg
}

fn game() -> finisher::FinisherGame {
    finisher::FinisherGame {
        game_id: GAME.to_owned(),
        name: "gauntletrun".to_owned(),
        title: "Gauntlet Run".to_owned(),
        roots: vec![ROOT.to_owned()],
        collection: FIN_DEF.to_owned(),
        config: FIN_CONFIG.to_owned(),
        minted: 1,
    }
}

fn replay_text(game_id: &str, root: &str, status: &str) -> String {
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

fn params(replay: &str) -> Value {
    json!({
        "version": "1",
        "game_root": format!("cid://{ROOT}"),
        "game_id": GAME,
        "name": "gauntletrun",
        "title": "Gauntlet Run",
        "replay": replay
    })
}

type Chain = Arc<Mutex<HashMap<(String, String), Vec<u8>>>>;

fn chain_with_finisher() -> Chain {
    let mut m = HashMap::new();
    m.insert(
        (FIN_CONFIG.to_owned(), MINT_V3.to_owned()),
        hex::decode(FIN_CONFIG_HEX).unwrap(),
    );
    m.insert(
        (FIN_DEF.to_owned(), NFT.to_owned()),
        hex::decode(FIN_DEF_HEX).unwrap(),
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

fn view_of(chain: &Chain) -> impl FnMut(&str, &str) -> Result<Option<Vec<u8>>, String> + '_ {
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
    let games = finisher::parse_games(&body);
    assert_eq!(games.len(), 1);
    assert_eq!(games[0].roots, vec![ROOT.to_owned()]);
    assert_eq!(games[0].minted, 3);
    assert_eq!(games[0].knows_root(&format!("cid://{ROOT}")), Some(ROOT));
    assert!(finisher::parse_games(&json!({})).is_empty());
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
                finisher::refusal_words(&code, &message, None),
                "You already have this game's Finisher NFT (#4)."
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
        "NO_HOLDING",
        "RATE_LIMITED",
        "BUSY",
        "UNAVAILABLE",
    ];
    let mut seen = std::collections::BTreeSet::new();
    for c in codes {
        let w = finisher::refusal_words(c, "", Some(3));
        assert!(!w.contains(c), "{c}: {w}");
        assert!(w.ends_with('.'), "{c}: {w}");
        assert!(seen.insert(w), "{c} shares its sentence");
    }
    assert_eq!(
        finisher::refusal_words("WHATEVER", "Ask again\u{7}", None),
        "The referee refused this claim: Ask again"
    );
    assert_eq!(
        finisher::accepted_words("Gauntlet Run", "verified", Some(12)),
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
    assert_eq!(
        finisher::estimate_costs(4000, false, false),
        (3_000_000 + 21 * 4000, 2_000_000)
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

struct Fixture {
    dir: PathBuf,
    helper: PathBuf,
    log: PathBuf,
    chain: Chain,
    rpc: crate::tests::FakeServer,
    faucet: crate::tests::FakeServer,
    posts: Arc<AtomicUsize>,
    faucet_claims: Arc<AtomicUsize>,
    /// What the referee answers to the next POST (0 = BUSY, then verified).
    referee_landed: Arc<Mutex<bool>>,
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

fn fixture(label: &str) -> Fixture {
    let dir = temp_dir(label);
    let chain = chain_with_finisher();
    let chain_bg = chain.clone();
    // The fake helper's "hang-bump" run moves the nonce (a send it never announced).
    let bumped = dir.join("nonce-bumped");
    let rpc = spawn_http_server(move |_, body| {
        let req: Value = serde_json::from_str(body).unwrap_or_default();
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
    let faucet = spawn_http_server(move |path, body| {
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
            assert_eq!(sent["account"], HOLD, "the opened holding");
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
if [ "$1" = "--version" ]; then echo 'pioneers-cli 0.3.1'; exit 0; fi
sub=""; prev=""; wdir=""; replay=""
for a in "$@"; do
  if [ "$prev" = "app" ]; then sub="$a"; fi
  if [ "$prev" = "--wallet-dir" ]; then wdir="$a"; fi
  if [ "$a" = "--replay" ]; then replay="replay"; fi
  prev="$a"
done
mkdir -p "${{wdir:-/tmp}}"; touch "${{wdir:-/tmp}}/storage.json"
echo "$sub $replay" >> "{log}"
mode=$(cat "{dir}/holding-mode" 2>/dev/null)
# A helper that announces its sends (0.7.2); "hang-old" plays one from before.
[ "$mode" = "hang-old" ] || echo "SENDS_MARKED 1" >&2
case "$sub" in
  ensure-wallet) echo '{{"public":"{PUB}","private":"{PRIV}","created":false}}' ;;
  new-public-account) echo '{{"account":"Public/{HOLD}"}}' ;;
  chunk-upload) echo '{{"cid":"cid://{REPLAY_CID}","stored_size":300,"pieces":1}}' ;;
  holding-open)
    case "$mode" in
      hang|hang-old) exec sleep 30 ;;
      hang-bump) touch "{dir}/nonce-bumped"; exec sleep 30 ;;
      hang-sent) echo "SENDING_TX {tx}" >&2; exec sleep 30 ;;
      timeout) echo "FAILED: Nothing was sent: the chain could not be read (get_account_view: Request timeout). Try again in a minute." >&2; exit 1 ;;
    esac
    echo '{{"holding":"{HOLD}","opened":true,"owns_copy":false,"tx":"{tx}","block":40,"fee_paid":"1200000"}}' ;;
  *) echo "unknown subcommand: $sub" >&2; exit 1 ;;
esac
"#,
            log = log.display(),
            dir = dir.display(),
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

    /// The holding is open (empty) for the Finisher collection on chain.
    fn open_holding_on_chain(&self) {
        let mut empty = vec![2u8];
        empty.extend_from_slice(&bs58::decode(FIN_DEF).into_vec().unwrap());
        empty.push(0);
        self.chain
            .lock()
            .unwrap()
            .insert((HOLD.to_owned(), NFT.to_owned()), empty);
    }

    fn runs(&self, what: &str) -> usize {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .filter(|l| l.starts_with(what))
            .count()
    }

    /// The referee printed copy #2 into the holding.
    fn print_copy(&self) {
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

fn call(core: &mut PioneersCore, op: &str, args: &Value) -> Value {
    serde_json::from_str(&core.finisher(&Caller::Host, op, &args.to_string())).unwrap()
}

fn wait_job(core: &mut PioneersCore, started: &Value) -> Value {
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
    let storage = 3_000_000 + 21 * run.len() as u128;
    assert_eq!(quote["costs"]["storage"], storage.to_string());
    assert_eq!(quote["costs"]["holding"], "2000000");
    assert_eq!(quote["costs"]["total"], (storage + 2_000_000).to_string());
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
        "You already have this game's Finisher NFT (#2)."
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

fn start(core: &mut PioneersCore, args: &Value) -> Value {
    serde_json::from_str(&core.start(&Caller::Host, "finisher_claim", &args.to_string())).unwrap()
}

/// Short Finisher step limits, so a hung step is stopped within the test's wait.
fn quick_limits(core: &mut PioneersCore) {
    core.jobs.set_step_limits(crate::jobs::StepLimits {
        holding_open: Duration::from_millis(1500),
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
    let words = finisher::refusal_words("NOT_WON", "", None);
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
    // The chain could not be read at all: the helper's own "nothing was sent" is told plainly.
    fx.holding_mode("timeout");
    let started = start(&mut core, &json!({ "game_id": GAME, "resume": "true" }));
    let job = wait_job(&mut core, &started);
    assert_eq!(
        job["error"],
        crate::jobs::HOLDING_NO_ANSWER_UNPAID_WORDS,
        "{job}"
    );
    assert_plain(job["error"].as_str().unwrap());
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
        })
    });
    let q = call(&mut core, "quote", &params(&run));
    assert_eq!(q["already"], true, "{q}");
    assert_eq!(
        q["message"],
        "You already have this game's Finisher NFT (#2)."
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
    let words = finisher::refusal_words("NOT_WON", "", None);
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
