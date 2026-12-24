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
case "$sub" in
  ensure-wallet) echo '{{"public":"{PUB}","private":"{PRIV}","created":false}}' ;;
  new-public-account) echo '{{"account":"Public/{HOLD}"}}' ;;
  chunk-upload) echo '{{"cid":"cid://{REPLAY_CID}","stored_size":300,"pieces":1}}' ;;
  holding-open) echo '{{"holding":"{HOLD}","opened":true,"owns_copy":false,"tx":"{tx}","block":40,"fee_paid":"1200000"}}' ;;
  *) echo "unknown subcommand: $sub" >&2; exit 1 ;;
esac
"#,
            log = log.display(),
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
