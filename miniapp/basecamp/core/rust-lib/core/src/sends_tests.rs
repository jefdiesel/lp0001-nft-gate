// SPDX-License-Identifier: MIT OR Apache-2.0
//! Sending an NFT: the checks, the send against a fake chain and helper, and what each way a
//! send can end leaves behind.
#![cfg(unix)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::*;
use crate::finisher_tests::{temp_dir, wait_job};
use crate::sdk::Caller;
use crate::tests::{copy_data, spawn_http_server, test_cfg, wait_for_file, FakeServer};
use crate::PioneersCore;

const NFT: &str = "DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w";
const PAYER: &str = "2jArLiRtpxrmKvcww8GcK1N5pKSQYx7ddfU1XiuxePyD";
const NATIVE: &str = "11111111111111111111111111111111";

fn id(n: u8) -> String {
    bs58::encode([n; 32]).into_string()
}
const DEF: u8 = 1;
const CONFIG: u8 = 2;
const MINE: u8 = 3;
const FRIEND: u8 = 4;
const OTHER: u8 = 5;

/// NFT state by account (None: never opened) and nonces.
#[derive(Default)]
struct Chain {
    copies: HashMap<String, (String, bool)>,
    nonces: HashMap<String, u64>,
}
struct World {
    dir: PathBuf,
    chain: Arc<Mutex<Chain>>,
    rpc: FakeServer,
}

/// The helper writes `landed` (from, to) or `reverted` (from) when its mode does, and the chain
/// takes it in on its next read.
fn world(label: &str) -> World {
    let dir = temp_dir(label);
    let chain = Arc::new(Mutex::new(Chain::default()));
    {
        let mut c = chain.lock().unwrap();
        c.copies.insert(id(MINE), (id(DEF), true));
        c.copies.insert(id(FRIEND), (id(DEF), false));
        c.copies.insert(id(OTHER), (id(DEF), false));
    }
    let (on_chain, at) = (chain.clone(), dir.clone());
    let rpc = spawn_http_server(move |_, body| {
        let req: Value = serde_json::from_str(body).unwrap_or_default();
        if at.join("chain-down").exists() {
            return (500, "down".to_owned());
        }
        let mut chain = on_chain.lock().unwrap();
        let took = |name: &str| {
            let text = std::fs::read_to_string(at.join(name)).ok();
            let _ = std::fs::remove_file(at.join(name));
            text
        };
        if let Some(text) = took("landed") {
            let (from, to) = text.trim().split_once(' ').unwrap();
            chain.copies.get_mut(from).unwrap().1 = false;
            chain.copies.get_mut(to).unwrap().1 = true;
            *chain.nonces.entry(from.to_owned()).or_default() += 1;
        }
        if let Some(from) = took("reverted") {
            *chain.nonces.entry(from.trim().to_owned()).or_default() += 1;
        }
        let ok = |v: Value| (200, json!({ "result": v }).to_string());
        if req["method"] == "getFeeState" {
            return ok(json!({ "height": 1, "base_fee_exec": 8, "base_fee_stor": 8 }));
        }
        if req["method"] == "getAccount" {
            let n = chain
                .nonces
                .get(req["params"][0].as_str().unwrap())
                .copied();
            return ok(json!({ "nonce": n.unwrap_or(0), "data": { "actor_states": {} } }));
        }
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let p = &req["params"][0];
        let (account, program) = (text(&p["account_id"]), text(&p["program_account_id"]));
        let raw = if program == NATIVE && account == PAYER {
            let poor = at.join("poor").exists();
            Some(if poor { 5u128 } else { 50_000_000 }.to_le_bytes().to_vec())
        } else if program == NFT {
            chain.copies.get(&account).map(|(def, owned)| {
                let mut raw = vec![2u8];
                raw.extend(bs58::decode(def).into_vec().unwrap());
                raw.push(u8::from(*owned));
                raw
            })
        } else {
            None
        };
        ok(json!({ "data": { "actor_states": raw.map_or(json!({}), |r| json!({ program: r })) } }))
    });
    let helper = dir.join("fake-bin").join("pioneers");
    std::fs::create_dir_all(helper.parent().unwrap()).unwrap();
    let script = format!(
        r#"#!/bin/sh
d="{dir}"; sub=""; prev=""; from=""; to=""; wdir=""
if [ "$1" = "--version" ]; then echo "pioneers-cli $(cat "$d/version" 2>/dev/null || echo 0.6.0)"; exit 0; fi
for a in "$@"; do
  case "$prev" in app) sub="$a" ;; --from) from="$a" ;; --to) to="$a" ;; --wallet-dir) wdir="$a" ;; esac
  prev="$a"
done
mkdir -p "${{wdir:-/tmp}}"; touch "${{wdir:-/tmp}}/storage.json"
echo "SENDS_MARKED 1" >&2
cut() {{ touch "$d/at"; while [ ! -e "$d/release" ]; do sleep 0.05; done; exit 1; }}
sending() {{ echo "SENDING_TX aa" >&2; echo "$from $to" >> "$d/sends"; }}
land() {{ echo "$from $to" > "$d/landing"; mv "$d/landing" "$d/landed"; }}
case "$sub" in
  ensure-wallet) echo '{{"public":"{PAYER}","private":"{PAYER}","created":false}}' ;;
  nft-send)
    case "$(cat "$d/mode" 2>/dev/null)" in
      cut-before) cut ;;
      cut-during) sending; cut ;;
      cut-after) sending; land; cut ;;
      unseen) sending; echo "NOT_SEEN_YET {hash}: sent, not in a block yet."; exit 3 ;;
      busy) echo "WALLET_BUSY another run has it" >&2; exit 4 ;;
      short) echo "FAILED: Not enough LEZ: it holds 5. No transaction went out." >&2; exit 1 ;;
      filled) echo "FAILED: That account already holds an NFT. One account holds one NFT, so it needs a new account." >&2; exit 1 ;;
      revert) sending; echo "$from" > "$d/reverted"; echo "FAILED: aa included in block 9 but REVERTED" >&2; exit 1 ;;
      lost) sending; land; echo "FAILED: read failed" >&2; exit 1 ;;
      gone-quiet) sending; echo "FAILED: read failed" >&2; exit 1 ;;
    esac
    sending; land
    echo '{{"tx":"aabb","block":40}}' ;;
esac
"#,
        dir = dir.display(),
        hash = "ab".repeat(32),
    );
    std::fs::write(&helper, script).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
    CollectionsLocalState {
        copies: vec![HeldCopyRecord {
            config: id(CONFIG),
            definition: id(DEF),
            name: "Orbit".to_owned(),
            uri: "cid://zPicture".to_owned(),
            holding: id(MINE),
            copy_number: 3,
            tx: "claimed".to_owned(),
            records_copies: true,
            ..Default::default()
        }],
        pending_create: None,
    }
    .save(&dir)
    .unwrap();
    World { dir, chain, rpc }
}

impl World {
    fn core_at(&self, dir: PathBuf) -> PioneersCore {
        let mut cfg = test_cfg(&self.rpc.url, "http://127.0.0.1:9");
        cfg.nft_program = NFT.to_owned();
        PioneersCore::with_config(dir, cfg, Some(self.dir.join("fake-bin").join("pioneers")))
    }
    fn core(&self) -> PioneersCore {
        self.core_at(self.dir.clone())
    }
    fn mode(&self, mode: &str) {
        std::fs::write(self.dir.join("mode"), mode).unwrap();
    }
    fn sends(&self) -> usize {
        let sends = std::fs::read_to_string(self.dir.join("sends")).unwrap_or_default();
        sends.lines().count()
    }
    fn holds(&self, n: u8) -> bool {
        // A read lets the chain take in what the helper sent.
        let _ = collections::read_actor_state(&self.rpc.url, &id(MINE), NFT);
        self.chain.lock().unwrap().copies[&id(n)].1
    }
    /// The app is killed while its helper stands still at `mode`, and opened again.
    fn killed(&self, mode: &str) -> PioneersCore {
        self.mode(mode);
        let mut core = self.core();
        assert_eq!(start(&mut core, FRIEND)["ok"], true);
        wait_for_file(&self.dir.join("at"));
        self.mode("");
        let copy = self.dir.join(format!("reopened-{}", now_ms()));
        copy_data(&self.dir, &copy);
        self.core_at(copy)
    }
}
impl Drop for World {
    /// The helper that stands still ends with the test.
    fn drop(&mut self) {
        let _ = std::fs::write(self.dir.join("release"), "1");
    }
}

fn args(to: &str) -> String {
    json!({ "holding": id(MINE), "to": to }).to_string()
}
fn start(core: &mut PioneersCore, to: u8) -> Value {
    let to = format!("Public/{}", id(to));
    serde_json::from_str(&core.start(&Caller::Host, "nft_send", &args(&to))).unwrap()
}
fn sent(core: &mut PioneersCore, to: u8) -> Value {
    let started = start(core, to);
    wait_job(core, &started)
}
fn quoted(core: &mut PioneersCore, to: &str) -> Value {
    serde_json::from_str(&core.nft_send(&Caller::Host, "quote", &args(to))).unwrap()
}
fn state(core: &mut PioneersCore) -> Value {
    serde_json::from_str(&core.collections_state()).unwrap()
}
/// The saved send as if it had gone out `minutes` earlier.
fn age(core: &PioneersCore, minutes: u64) {
    let path = core.data_dir.join("nft-sends.json");
    let mut all: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    for k in ["sent_ms", "done_ms"] {
        if let Some(t) = all[0][k].as_u64().filter(|t| *t > 0) {
            all[0][k] = json!(t - minutes * 60_000);
        }
    }
    std::fs::write(&path, all.to_string()).unwrap();
}

#[test]
fn a_send_moves_the_nft_and_the_record_with_it() {
    let w = world("send-ok");
    let mut core = w.core();
    let q = quoted(&mut core, &format!(" Public/{} ", id(FRIEND)));
    assert_eq!(q["ok"], true, "{q}");
    assert_eq!(
        (&q["name"], &q["copy_number"]),
        (&json!("Orbit"), &json!(3))
    );
    assert_eq!(q["to"], id(FRIEND));
    assert_eq!(q["enough"], true);
    assert_eq!(q["link"], format!("nft:{NFT}/{}", id(DEF)));
    let (most, about) = costs(8, 8);
    assert_eq!(
        (&q["total"], &q["likely"]),
        (&json!(most.to_string()), &json!(about.to_string()))
    );
    assert_eq!(w.sends(), 0, "asking sends nothing");

    let job = sent(&mut core, FRIEND);
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(job["words"], "Sent. Orbit #3 is in its new account.");
    assert_eq!((&job["tx"], &job["block"]), (&json!("aabb"), &json!(40)));
    assert!(w.holds(FRIEND) && !w.holds(MINE));
    let st = state(&mut core);
    assert_eq!(st["copies"], json!([]), "{st}");
    let s = &st["sent_copies"][0];
    assert_eq!(
        (&s["to"], &s["copy_number"], &s["tx"]),
        (&json!(id(FRIEND)), &json!(3), &json!("aabb"))
    );
    // It is not sent twice.
    let job = sent(&mut core, OTHER);
    assert_eq!(
        (&job["state"], &job["words"]),
        (&json!("failed"), &json!(GONE)),
        "{job}"
    );
    assert_eq!(w.sends(), 1);
}

#[test]
fn everything_that_would_stop_it_is_said_before_anything_is_sent() {
    let w = world("send-refused");
    let mut core = w.core();
    {
        let mut c = w.chain.lock().unwrap();
        c.copies.insert(id(10), (id(DEF), true));
        c.copies.insert(id(11), (id(99), false));
        c.copies.insert(id(12), (id(99), true));
    }
    let _ = state(&mut core);
    let account = |n: u8| format!("Public/{}", id(n));
    for (to, code, words) in [
        (account(9), "not_ready", NOT_READY),
        (account(10), "full", ALREADY_FULL),
        (account(11), "other_collection", OTHER_COLLECTION),
        (account(12), "full", ALREADY_FULL),
        (account(MINE), "own", OWN_ACCOUNT),
        (
            format!("Private/{}", id(FRIEND)),
            "bad_account",
            PRIVATE_ACCOUNT,
        ),
        (format!("nft:{NFT}/{}", id(DEF)), "bad_account", LINK_PASTED),
        ("alice".to_owned(), "bad_account", BAD_ACCOUNT),
        ("Public/é".to_owned(), "bad_account", BAD_ACCOUNT),
        ("Public/".to_owned(), "bad_account", BAD_ACCOUNT),
    ] {
        let q = quoted(&mut core, &to);
        assert_eq!(
            (&q["ok"], &q["code"], &q["message"]),
            (&json!(false), &json!(code), &json!(words)),
            "{to}: {q}"
        );
        assert_eq!(q["link"], format!("nft:{NFT}/{}", id(DEF)), "{q}");
        let started: Value =
            serde_json::from_str(&core.start(&Caller::Host, "nft_send", &args(&to))).unwrap();
        let job = wait_job(&mut core, &started);
        assert_eq!(
            (&job["state"], &job["words"]),
            (&json!("failed"), &json!(words)),
            "{job}"
        );
    }
    let q: Value = serde_json::from_str(&core.nft_send(
        &Caller::Host,
        "quote",
        &json!({ "holding": id(77), "to": account(FRIEND) }).to_string(),
    ))
    .unwrap();
    assert_eq!(q["code"], "not_yours", "{q}");
    // The link alone, before anything is pasted.
    let q = quoted(&mut core, "");
    assert_eq!(
        (&q["ok"], &q["link"]),
        (&json!(true), &json!(format!("nft:{NFT}/{}", id(DEF))))
    );
    // The fee.
    std::fs::write(w.dir.join("poor"), "").unwrap();
    assert_eq!(quoted(&mut core, &account(FRIEND))["enough"], false);
    // The network.
    std::fs::write(w.dir.join("chain-down"), "").unwrap();
    assert_eq!(quoted(&mut core, &account(FRIEND))["code"], "no_chain");
    let job = sent(&mut core, FRIEND);
    assert_eq!(job["words"], NO_CHAIN, "{job}");
    assert_eq!(w.sends(), 0);
    assert!(
        !w.dir.join("nft-sends.json").exists(),
        "nothing is left behind"
    );
}

#[test]
fn another_app_can_neither_ask_nor_send() {
    let w = world("send-owner");
    let mut core = w.core();
    let app = Caller::App("chat_ui".to_owned());
    let to = format!("Public/{}", id(FRIEND));
    for r in [
        core.nft_send(&app, "quote", &args(&to)),
        core.start(&app, "nft_send", &args(&to)),
    ] {
        assert!(r.contains(crate::OWNER_ONLY_MESSAGE), "{r}");
    }
    assert_eq!(w.sends(), 0);
}

#[test]
fn a_send_that_never_went_out_leaves_the_nft_and_no_record() {
    for (mode, words) in [
        ("busy", wallet::HELPER_BUSY_WORDS),
        ("short", SHORT),
        ("filled", ALREADY_FULL),
    ] {
        let w = world("send-none");
        let mut core = w.core();
        w.mode(mode);
        let job = sent(&mut core, FRIEND);
        assert_eq!(
            (&job["state"], &job["words"]),
            (&json!("failed"), &json!(words)),
            "{mode}: {job}"
        );
        let st = state(&mut core);
        assert_eq!(st["copies"][0]["sending"], Value::Null, "{st}");
        // It can be sent at once.
        w.mode("");
        assert_eq!(sent(&mut core, FRIEND)["state"], "done");
        assert_eq!(w.sends(), 1);
    }
}

#[test]
fn a_refused_send_says_so_and_can_be_made_again() {
    let w = world("send-revert");
    let mut core = w.core();
    w.mode("revert");
    let job = sent(&mut core, FRIEND);
    assert_eq!(
        (&job["state"], &job["words"]),
        (&json!("failed"), &json!(REVERTED)),
        "{job}"
    );
    assert!(w.holds(MINE));
    w.mode("");
    assert_eq!(sent(&mut core, FRIEND)["state"], "done");
    assert!(w.holds(FRIEND));
}

#[test]
fn a_lost_answer_is_read_from_the_chain() {
    let w = world("send-lost");
    let mut core = w.core();
    w.mode("lost");
    let job = sent(&mut core, FRIEND);
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(state(&mut core)["sent_copies"][0]["to"], id(FRIEND));
}

#[test]
fn a_send_not_seen_yet_holds_back_another_until_the_chain_answers() {
    for mode in ["unseen", "gone-quiet"] {
        let w = world("send-unseen");
        let mut core = w.core();
        w.mode(mode);
        let job = sent(&mut core, FRIEND);
        let words = if mode == "unseen" {
            ON_ITS_WAY
        } else {
            MAYBE_SENT
        };
        assert_eq!(
            (&job["state"], &job["words"]),
            (&json!("not_seen_yet"), &json!(words)),
            "{job}"
        );
        w.mode("");
        let st = state(&mut core);
        assert_eq!(st["copies"][0]["sending"]["to"], id(FRIEND), "{st}");
        // Neither another send nor a claim of the collection goes ahead.
        let second = sent(&mut core, OTHER);
        assert_eq!(
            (&second["state"], &second["words"]),
            (&json!("failed"), &json!(words)),
            "{second}"
        );
        assert_eq!(
            quoted(&mut core, &format!("Public/{}", id(OTHER)))["code"],
            "sending"
        );
        assert_eq!(w.sends(), 1);
        // It lands after all.
        std::fs::write(w.dir.join("landed"), format!("{} {}", id(MINE), id(FRIEND))).unwrap();
        let later: Value = serde_json::from_str(&core.job(job["id"].as_str().unwrap())).unwrap();
        assert_eq!(later["state"], "done", "{later}");
        assert_eq!(state(&mut core)["copies"], json!([]));
    }
}

#[test]
fn a_send_whose_number_is_used_without_the_nft_leaving_is_over() {
    let w = world("send-over");
    let mut core = w.core();
    w.mode("unseen");
    let job = sent(&mut core, FRIEND);
    w.mode("");
    std::fs::write(w.dir.join("reverted"), id(MINE)).unwrap();
    // Not within the first minute: a node may be behind.
    assert!(!state(&mut core)["copies"][0]["sending"].is_null());
    age(&core, 2);
    assert!(state(&mut core)["copies"][0]["sending"].is_null());
    let later: Value = serde_json::from_str(&core.job(job["id"].as_str().unwrap())).unwrap();
    assert_eq!(
        (&later["state"], &later["words"]),
        (&json!("failed"), &json!(FAILED)),
        "{later}"
    );
    assert_eq!(sent(&mut core, FRIEND)["state"], "done");
}

/// Its number is unused, so it may land yet: a second send then takes the same number, and only
/// one of the two can. Whichever does is told right.
#[test]
fn after_a_while_it_may_be_sent_again_and_the_one_that_landed_is_told() {
    let w = world("send-again");
    let mut core = w.core();
    w.mode("unseen");
    let _ = sent(&mut core, FRIEND);
    age(&core, 11);
    let q = quoted(&mut core, &format!("Public/{}", id(OTHER)));
    assert_eq!(
        (&q["ok"], &q["earlier"]),
        (&json!(true), &json!(true)),
        "{q}"
    );
    let job = sent(&mut core, OTHER);
    assert_eq!(job["state"], "not_seen_yet", "{job}");
    std::fs::write(w.dir.join("landed"), format!("{} {}", id(MINE), id(FRIEND))).unwrap();
    let s = state(&mut core)["sent_copies"][0].clone();
    assert_eq!(
        (&s["to"], &s["tx"]),
        (&json!(id(FRIEND)), &json!("")),
        "{s}"
    );
}

#[test]
fn killed_around_the_send() {
    // Before anything went out, and after: nobody knows, so nothing is sent again.
    for (mode, sends) in [("cut-before", 0), ("cut-during", 1)] {
        let w = world(mode);
        let mut core = w.killed(mode);
        assert_eq!(w.sends(), sends);
        let st = state(&mut core);
        assert_eq!(st["copies"][0]["sending"]["message"], MAYBE_SENT, "{st}");
        assert_eq!(sent(&mut core, FRIEND)["words"], MAYBE_SENT);
        assert_eq!(w.sends(), sends, "nothing more was sent");
        age(&core, 11);
        assert_eq!(sent(&mut core, FRIEND)["state"], "done");
    }
    // It had landed: told as sent, and nothing is sent again.
    let w = world("cut-after");
    let mut core = w.killed("cut-after");
    let st = state(&mut core);
    assert_eq!(
        (&st["copies"], &st["sent_copies"][0]["to"]),
        (&json!([]), &json!(id(FRIEND))),
        "{st}"
    );
    assert_eq!(sent(&mut core, OTHER)["words"], GONE);
    assert_eq!(w.sends(), 1);
}

/// The job of a killed app is followed on, and ends as the chain says.
#[test]
fn the_job_of_a_killed_app_ends_as_the_chain_says() {
    let w = world("send-job");
    let core = w.killed("cut-during");
    let jobs: Value =
        serde_json::from_slice(&std::fs::read(core.data_dir.join("jobs.json")).unwrap()).unwrap();
    let id_of = jobs.as_object().unwrap().keys().next().unwrap().clone();
    let mut core = core;
    let job: Value = serde_json::from_str(&core.job(&id_of)).unwrap();
    assert_eq!(
        (&job["state"], &job["words"]),
        (&json!("not_seen_yet"), &json!(MAYBE_SENT)),
        "{job}"
    );
    std::fs::write(w.dir.join("landed"), format!("{} {}", id(MINE), id(FRIEND))).unwrap();
    let job: Value = serde_json::from_str(&core.job(&id_of)).unwrap();
    assert_eq!(job["state"], "done", "{job}");
}

#[test]
fn an_nft_that_comes_back_is_shown_and_can_be_sent_again() {
    let w = world("send-back");
    let mut core = w.core();
    assert_eq!(sent(&mut core, FRIEND)["state"], "done");
    assert!(w.holds(FRIEND));
    // The collection was claimed again since, so the first copy's record gave way.
    CollectionsLocalState::update(&w.dir, |st| st.copies[0].holding = id(OTHER)).unwrap();
    {
        let mut c = w.chain.lock().unwrap();
        c.copies.get_mut(&id(OTHER)).unwrap().1 = true;
        c.copies.get_mut(&id(FRIEND)).unwrap().1 = false;
        c.copies.get_mut(&id(MINE)).unwrap().1 = true;
    }
    assert_eq!(
        state(&mut core)["copies"].as_array().unwrap().len(),
        1,
        "a node may be behind"
    );
    age(&core, 2);
    let st = state(&mut core);
    assert_eq!(st["sent_copies"], json!([]), "{st}");
    let shown: Vec<_> = st["copies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["holding"].clone())
        .collect();
    assert_eq!(shown, [json!(id(OTHER)), json!(id(MINE))], "{st}");
    assert_eq!(sent(&mut core, FRIEND)["state"], "done");
}

#[test]
fn an_older_helper_is_asked_to_be_updated_and_nothing_is_sent() {
    let w = world("send-old-helper");
    let bin = crate::prover::bin_dir(&w.dir);
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::copy(
        w.dir.join("fake-bin").join("pioneers"),
        bin.join("pioneers"),
    )
    .unwrap();
    std::fs::write(w.dir.join("version"), "0.5.1").unwrap();
    let mut cfg = test_cfg(&w.rpc.url, "http://127.0.0.1:9");
    cfg.nft_program = NFT.to_owned();
    let mut core = PioneersCore::with_config(w.dir.clone(), cfg, None);
    let q = quoted(&mut core, &format!("Public/{}", id(FRIEND)));
    assert_eq!(
        (&q["code"], &q["message"]),
        (&json!("helper"), &json!(HELPER)),
        "{q}"
    );
    let started = start(&mut core, FRIEND);
    assert_eq!(started["error"], HELPER, "{started}");
    assert_eq!(w.sends(), 0);
    assert_eq!(state(&mut core)["copies"].as_array().unwrap().len(), 1);
}

#[test]
fn a_damaged_file_is_never_written_over() {
    let w = world("send-damaged");
    let mut core = w.core();
    std::fs::write(w.dir.join("nft-sends.json"), "{half").unwrap();
    assert_eq!(sent(&mut core, FRIEND)["state"], "failed");
    assert_eq!(w.sends(), 0);
    assert_eq!(
        std::fs::read_to_string(w.dir.join("nft-sends.json")).unwrap(),
        "{half"
    );
}

/// A random collection's copy is sent by the name everyone sees, never by the claim's number.
#[test]
fn a_drawn_copy_is_sent_by_its_pieces_name() {
    let dir = temp_dir("send-drawn");
    let mut mint = crate::drawn::DrawnMint {
        name: "Skulls".into(),
        config: id(CONFIG),
        definition: id(DEF),
        holding: id(MINE),
        number: 7,
        landed: true,
        piece: "Skulls #254".into(),
        piece_row: Some(253),
        ..Default::default()
    };
    let write = |m: &crate::drawn::DrawnMint| {
        std::fs::write(
            dir.join("drawn-mints.json"),
            serde_json::to_vec(&json!([m])).unwrap(),
        )
        .unwrap();
        copy_in(&dir, &id(MINE)).unwrap().0
    };
    let copy = write(&mint);
    assert_eq!(title(&copy), "Skulls #254");
    assert_eq!(copy.copy_number, 0);
    // Not drawn yet: the collection's name alone.
    mint.piece = String::new();
    mint.piece_row = None;
    assert_eq!(title(&write(&mint)), "Skulls");
}
