// SPDX-License-Identifier: MIT OR Apache-2.0
//! NFTs from a prompt: the quote, the claim against a fake chain and helper, and what each way a
//! claim can end leaves behind.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::*;
use crate::finisher_tests::{temp_dir, wait_job};
use crate::sdk::Caller;
use crate::tests::{spawn_http_server, test_cfg, FakeServer};
use crate::PioneersCore;

const MINT: &str = "2FrbT6PkM9En9ZkYV8CYxVwNXRRqibEsKvnv1PmXngP9";
const NFT: &str = "DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w";
const PAYER: &str = "2jArLiRtpxrmKvcww8GcK1N5pKSQYx7ddfU1XiuxePyD";
const NATIVE: &str = "11111111111111111111111111111111";
const SALT: [u8; 32] = [7; 32];
const STAGING: [u8; 32] = [8; 32];

type Chain = Arc<Mutex<HashMap<(String, String), Vec<u8>>>>;

fn b58(bytes: &[u8]) -> String {
    bs58::encode(bytes).into_string()
}
fn raw(id: &str) -> Vec<u8> {
    bs58::decode(id).into_vec().unwrap()
}
fn config() -> String {
    collections::config_pda(MINT, &SALT, &STAGING).unwrap()
}
fn definition() -> String {
    collections::definition_pda(MINT, &SALT, &STAGING).unwrap()
}
fn holding(n: u8) -> String {
    b58(&[0xA0 + n; 32])
}

/// Borsh of the collection's config (mint v3's layout) and its NFT definition.
fn collection(minted: u64, price: u128, minter: bool) -> (Vec<u8>, Vec<u8>) {
    let text = |out: &mut Vec<u8>, s: &str| {
        out.extend_from_slice(&(s.len() as u32).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
    };
    let mut c = vec![3u8];
    c.extend_from_slice(&SALT);
    c.extend_from_slice(&STAGING);
    c.extend_from_slice(&raw(&definition()));
    c.extend_from_slice(&raw(
        &collections::master_pda(MINT, &SALT, &STAGING).unwrap()
    ));
    c.extend_from_slice(&price.to_le_bytes());
    c.extend_from_slice(&raw(PAYER));
    text(&mut c, "Zombies");
    text(&mut c, "cid://zPicture");
    c.extend_from_slice(&4u128.to_le_bytes());
    c.extend_from_slice(&minted.to_le_bytes());
    if minter {
        c.push(1);
        c.extend_from_slice(&raw(PAYER));
    } else {
        c.push(0);
    }
    text(&mut c, "Type a zombie, own it.");
    let mut d = vec![0u8];
    text(&mut d, "Zombies");
    d.extend_from_slice(&4u128.to_le_bytes());
    d.push(0);
    text(&mut d, "cid://zPicture");
    text(&mut d, "maker");
    (c, d)
}

/// The words of `prompt` belong to `holder`'s copy `number`, as a landed claim leaves it.
fn put_copy(chain: &Chain, prompt: &str, holder: &str, number: u64) {
    let words = prompt_words(prompt);
    let mut rec = vec![1u8];
    rec.extend_from_slice(&raw(&config()));
    rec.extend_from_slice(&raw(holder));
    rec.extend_from_slice(&number.to_le_bytes());
    let mut copy = vec![2u8];
    copy.extend_from_slice(&raw(&definition()));
    copy.push(1);
    let words_account = collections::words_pda(MINT, &config(), &words).unwrap();
    let mut chain = chain.lock().unwrap();
    chain.insert((words_account, MINT.to_owned()), rec);
    chain.insert((holder.to_owned(), NFT.to_owned()), copy);
}

struct World {
    dir: std::path::PathBuf,
    chain: Chain,
    rpc: FakeServer,
}

/// A fake chain and a fake helper. The helper's `prompt-claim` writes `claimed` (its holding,
/// then its prompt) when its mode lands it, and the chain takes it in on its next read.
fn world(label: &str) -> World {
    let dir = temp_dir(label);
    let (c, d) = collection(0, 0, false);
    let chain: Chain = Arc::default();
    {
        let mut m = chain.lock().unwrap();
        m.insert((config(), MINT.to_owned()), c);
        m.insert((definition(), NFT.to_owned()), d);
        let mut balance = 50_000_000u128.to_le_bytes().to_vec();
        balance.extend_from_slice(&[0; 16]);
        m.insert((PAYER.to_owned(), NATIVE.to_owned()), balance);
    }
    let (on_chain, at) = (chain.clone(), dir.clone());
    let rpc = spawn_http_server(move |_, body| {
        let req: Value = serde_json::from_str(body).unwrap_or_default();
        if at.join("chain-down").exists() {
            return (500, "down".to_owned());
        }
        if let Ok(text) = std::fs::read_to_string(at.join("claimed")) {
            let _ = std::fs::remove_file(at.join("claimed"));
            let (who, prompt) = text.trim_end_matches('\n').split_once('\n').unwrap();
            put_copy(&on_chain, prompt, who, 5);
        }
        if req["method"] == "getFeeState" {
            let fees = json!({ "height": 1, "base_fee_exec": 8, "base_fee_stor": 8 });
            return (200, json!({ "result": fees }).to_string());
        }
        if req["method"] == "getAccount" {
            let used = std::fs::read_to_string(at.join("nonce")).ok();
            let used = used.and_then(|n| n.parse::<u64>().ok());
            let account = used.map(|n| json!({ "nonce": n, "data": { "actor_states": {} } }));
            return (200, json!({ "result": account }).to_string());
        }
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let p = &req["params"][0];
        let key = (text(&p["account_id"]), text(&p["program_account_id"]));
        let states = match on_chain.lock().unwrap().get(&key) {
            Some(raw) => json!({ key.1: raw }),
            None => json!({}),
        };
        (
            200,
            json!({ "result": { "data": { "actor_states": states } } }).to_string(),
        )
    });
    let helper = dir.join("fake-bin").join("pioneers");
    std::fs::create_dir_all(helper.parent().unwrap()).unwrap();
    let script = format!(
        r#"#!/bin/sh
d="{dir}"; sub=""; prev=""; hold=""; prompt=""; wdir=""
for a in "$@"; do
  case "$prev" in app) sub="$a" ;; --holding) hold="$a" ;; --wallet-dir) wdir="$a" ;; esac
  case "$a" in --prompt=*) prompt="${{a#--prompt=}}" ;; esac
  prev="$a"
done
mkdir -p "${{wdir:-/tmp}}"; touch "${{wdir:-/tmp}}/storage.json"
echo "$sub $hold $prompt" >> "$d/runs"
echo "SENDS_MARKED 1" >&2
cut() {{ touch "$d/at"; while [ ! -e "$d/release" ]; do sleep 0.05; done; exit 1; }}
sending() {{ echo "SENDING_TX aa" >&2; echo "$sub" >> "$d/sends"; }}
case "$sub" in
  ensure-wallet) echo '{{"public":"{PAYER}","private":"{PAYER}","created":false}}' ;;
  new-public-account)
    n=$(cat "$d/accounts" 2>/dev/null | wc -l | tr -d ' '); echo x >> "$d/accounts"
    case "$n" in 0) echo '{{"account":"Public/{h0}"}}' ;; *) echo '{{"account":"Public/{h1}"}}' ;; esac ;;
  prompt-claim)
    case "$(cat "$d/mode" 2>/dev/null)" in
      cut-before) cut ;;
      cut-during) sending; cut ;;
      cut-after) sending; printf '%s\n%s\n' "$hold" "$prompt" > "$d/claimed"; cut ;;
      other) printf '%s\n%s\n' "{other}" "$prompt" > "$d/claimed"; echo "FAILED: Someone already owns these words." >&2; exit 1 ;;
      unseen) echo "SENDING_TX aa" >&2; echo "NOT_SEEN_YET aabb: sent, not in a block yet. Do not resend."; exit 3 ;;
      busy) echo "WALLET_BUSY another run has it" >&2; exit 4 ;;
      short) echo "FAILED: Not enough LEZ: it holds 5. No transaction went out." >&2; exit 1 ;;
      revert) echo "SENDING_TX aa" >&2; echo "FAILED: REVERTED in block 9 (tx aa)" >&2; exit 1 ;;
      lost) echo "SENDING_TX aa" >&2; printf '%s\n%s\n' "$hold" "$prompt" > "$d/claimed"; echo "FAILED: read failed" >&2; exit 1 ;;
    esac
    sending
    printf '%s\n%s\n' "$hold" "$prompt" > "$d/claimed"
    echo '{{"tx":"aabb","block":40,"copy_number":5}}' ;;
esac
"#,
        dir = dir.display(),
        h0 = holding(0),
        h1 = holding(1),
        other = holding(9),
    );
    std::fs::write(&helper, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    World { dir, chain, rpc }
}

impl World {
    fn core(&self) -> PioneersCore {
        let mut cfg = test_cfg(&self.rpc.url, "http://127.0.0.1:9");
        cfg.mint_program_v5 = MINT.to_owned();
        cfg.nft_program = NFT.to_owned();
        let helper = self.dir.join("fake-bin").join("pioneers");
        PioneersCore::with_config(self.dir.clone(), cfg, Some(helper))
    }
    fn mode(&self, mode: &str) {
        std::fs::write(self.dir.join("mode"), mode).unwrap();
    }
    fn claims(&self) -> Vec<String> {
        let runs = std::fs::read_to_string(self.dir.join("runs")).unwrap_or_default();
        runs.lines()
            .filter_map(|l| l.strip_prefix("prompt-claim "))
            .map(str::to_owned)
            .collect()
    }
}

// ── A claim cut off (0.8.3) ─────────────────────────────────────────────────
// The app is killed while its helper stands still at one point of the claim: what it had saved
// then is opened by a new core, as after a restart. `sends` counts what reached the network.

const MAYBE: &str =
    "This claim may still be on its way. If it arrives, it shows in Logos Pioneers → Collections.";

impl World {
    /// Starts a claim of `prompt`, kills the app at `mode` and opens it again.
    fn killed(&self, prompt: &str, mode: &str) -> PioneersCore {
        self.mode(mode);
        let mut core = self.core();
        let started = core.start(&Caller::Host, "prompt_claim", &asked(prompt));
        assert!(started.contains("\"ok\":true"), "{started}");
        crate::tests::wait_for_file(&self.dir.join("at"));
        self.mode("");
        self.reopened()
    }
    /// The data folder as it is now, in a new core.
    fn reopened(&self) -> PioneersCore {
        let copy = self.dir.join(format!("reopened-{}", crate::jobs::now_ms()));
        crate::tests::copy_data(&self.dir, &copy);
        let mut cfg = test_cfg(&self.rpc.url, "http://127.0.0.1:9");
        cfg.mint_program_v5 = MINT.to_owned();
        cfg.nft_program = NFT.to_owned();
        let helper = self.dir.join("fake-bin").join("pioneers");
        PioneersCore::with_config(copy, cfg, Some(helper))
    }
    fn sends(&self) -> usize {
        std::fs::read_to_string(self.dir.join("sends"))
            .unwrap_or_default()
            .lines()
            .count()
    }
}
impl Drop for World {
    /// The helper that stands still ends with the test.
    fn drop(&mut self) {
        let _ = std::fs::write(self.dir.join("release"), "1");
    }
}

/// The saved claim, changed as text: an older or a later time, or fields left out.
fn change_saved(core: &PioneersCore, change: impl Fn(&mut Value)) {
    let path = core.data_dir.join("prompt-mints.json");
    let mut all: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    change(&mut all[0]);
    std::fs::write(&path, all.to_string()).unwrap();
}
fn minutes_ago(n: u64) -> Value {
    json!(crate::jobs::now_ms() - n * 60_000)
}
fn again(prompt: &str) -> String {
    json!({ "version": "1", "config": config(), "prompt": prompt, "again": true }).to_string()
}

/// After the restart nothing is sent without a second yes, and that yes ends well.
fn asks_before_it_sends_again(w: &World, core: &mut PioneersCore, sent: usize) {
    let job = claimed(core, "skeleton king");
    assert_eq!(w.sends(), sent, "nothing more was sent");
    assert_eq!(job["result"]["answer"]["state"], WORKING, "{job}");
    assert_eq!(job["words"], MAYBE);
    let q = quoted(core, "skeleton king");
    assert_eq!(
        (&q["already"], &q["maybe_sent"], &q["message"]),
        (&json!(true), &json!(true), &json!(MAYBE)),
        "{q}"
    );
    let state: Value = serde_json::from_str(&core.collections_state()).unwrap();
    assert_eq!(
        state["sent_prompts"][0]["prompt"], "Skeleton king",
        "{state}"
    );
    assert_eq!(state["sent_prompts"][0]["maybe"], true, "{state}");
    // The second yes.
    let q: Value =
        serde_json::from_str(&core.mint(&Caller::Host, "quote", &again("skeleton king"))).unwrap();
    assert_eq!(
        (&q["ok"], &q["already"], &q["maybe_sent"]),
        (&json!(true), &Value::Null, &json!(true)),
        "{q}"
    );
    let started: Value =
        serde_json::from_str(&core.start(&Caller::Host, "prompt_claim", &again("skeleton king")))
            .unwrap();
    let job = wait_job(core, &started);
    assert_eq!(job["result"]["answer"]["state"], LANDED, "{job}");
    assert_eq!(w.sends(), sent + 1);
    let holders: std::collections::BTreeSet<_> = w.claims().into_iter().collect();
    assert_eq!(holders.len(), 1, "one account and one prompt: {holders:?}");
    let state: Value = serde_json::from_str(&core.collections_state()).unwrap();
    assert_eq!(state["sent_prompts"], json!([]), "{state}");
    assert_eq!(state["copies"].as_array().unwrap().len(), 1, "{state}");
}

#[test]
fn killed_before_the_send() {
    let w = world("mint-cut-before");
    let mut core = w.killed("Skeleton king", "cut-before");
    asks_before_it_sends_again(&w, &mut core, 0);
}

#[test]
fn killed_during_the_send() {
    let w = world("mint-cut-during");
    let mut core = w.killed("Skeleton king", "cut-during");
    asks_before_it_sends_again(&w, &mut core, 1);
}

#[test]
fn killed_after_the_send_before_the_answer() {
    let w = world("mint-cut-after");
    let mut core = w.killed("Skeleton king", "cut-after");
    // The chain has it: shown, and nothing is sent.
    let state: Value = serde_json::from_str(&core.collections_state()).unwrap();
    assert_eq!(state["copies"][0]["prompt"], "Skeleton king", "{state}");
    let waiting = state["sent_prompts"].as_array();
    assert!(waiting.is_none_or(Vec::is_empty), "{state}");
    let q = quoted(&mut core, "skeleton king");
    assert_eq!(q["answer"]["state"], LANDED, "{q}");
    assert_eq!(claimed(&mut core, "skeleton king")["state"], "done");
    assert_eq!(w.sends(), 1);
}

#[test]
fn killed_after_the_answer() {
    let w = world("mint-cut-answered");
    assert_eq!(claimed(&mut w.core(), "Skeleton king")["state"], "done");
    let mut core = w.reopened();
    let q = quoted(&mut core, "skeleton king");
    assert_eq!(q["answer"]["state"], LANDED, "{q}");
    assert_eq!(w.sends(), 1);
}

#[test]
fn a_mark_that_never_resolves_ends_by_itself() {
    let w = world("mint-mark-ends");
    let mut core = w.killed("Skeleton king", "cut-during");
    // Its account's number is used on chain and the words are free: it can't land any more.
    std::fs::write(w.dir.join("nonce"), "1").unwrap();
    assert_eq!(quoted(&mut core, "skeleton king")["already"], true);
    change_saved(&core, |m| m["sent_ms"] = minutes_ago(2));
    let q = quoted(&mut core, "skeleton king");
    assert_eq!(
        (&q["ok"], &q["already"], &q["maybe_sent"]),
        (&json!(true), &Value::Null, &json!(false)),
        "{q}"
    );
    // Never used: after ten minutes it can be claimed again, and the page still says it.
    std::fs::remove_file(w.dir.join("nonce")).unwrap();
    assert_eq!(quoted(&mut core, "skeleton king")["already"], true);
    change_saved(&core, |m| m["sent_ms"] = minutes_ago(11));
    let q = quoted(&mut core, "skeleton king");
    assert_eq!(
        (&q["ok"], &q["already"], &q["maybe_sent"]),
        (&json!(true), &Value::Null, &json!(true)),
        "{q}"
    );
    let state: Value = serde_json::from_str(&core.collections_state()).unwrap();
    assert_eq!(state["sent_prompts"], json!([]), "{state}");
    // The version before this one asks for no second yes: it must not be stuck either.
    let job = claimed(&mut core, "skeleton king");
    assert_eq!(job["result"]["answer"]["state"], LANDED, "{job}");
}

#[test]
fn a_claim_that_surely_sent_nothing_leaves_no_mark() {
    let w = world("mint-no-mark");
    let mut core = w.core();
    for mode in ["short", "revert"] {
        w.mode(mode);
        assert_eq!(claimed(&mut core, "Skeleton king")["state"], "failed");
        let q = quoted(&mut core, "skeleton king");
        assert_eq!(
            (&q["ok"], &q["maybe_sent"]),
            (&json!(true), &json!(false)),
            "{mode}: {q}"
        );
    }
    // One that may be on its way keeps its mark when the second yes sends nothing.
    let mut core = w.killed("Skeleton king", "cut-during");
    w.mode("short");
    let started: Value =
        serde_json::from_str(&core.start(&Caller::Host, "prompt_claim", &again("skeleton king")))
            .unwrap();
    assert_eq!(wait_job(&mut core, &started)["error"], SHORT);
    assert_eq!(quoted(&mut core, "skeleton king")["maybe_sent"], true);
    // The same while the cut-off claim's own helper still has the wallet: said as it is.
    w.mode("busy");
    let started: Value =
        serde_json::from_str(&core.start(&Caller::Host, "prompt_claim", &again("skeleton king")))
            .unwrap();
    assert_eq!(
        wait_job(&mut core, &started)["error"],
        crate::wallet::HELPER_BUSY_WORDS
    );
    assert_eq!(quoted(&mut core, "skeleton king")["maybe_sent"], true);
    assert_eq!(w.sends(), 1);
}

#[test]
fn claims_saved_by_an_older_version_still_open() {
    let w = world("mint-old-file");
    let mut core = w.killed("Skeleton king", "cut-during");
    change_saved(&core, |m| {
        let m = m.as_object_mut().unwrap();
        m.remove("unsure");
        m.remove("holding_nonce");
        m["sent_ms"] = minutes_ago(3);
    });
    let q = quoted(&mut core, "skeleton king");
    assert_eq!(
        (&q["already"], &q["answer"]["state"]),
        (&json!(true), &json!(WORKING))
    );
    change_saved(&core, |m| m["sent_ms"] = json!(0));
    assert_eq!(quoted(&mut core, "skeleton king")["maybe_sent"], false);
}

fn asked(prompt: &str) -> String {
    json!({ "version": "1", "config": config(), "prompt": prompt }).to_string()
}
fn quoted(core: &mut PioneersCore, prompt: &str) -> Value {
    serde_json::from_str(&core.mint(&Caller::Host, "quote", &asked(prompt))).unwrap()
}
fn claimed(core: &mut PioneersCore, prompt: &str) -> Value {
    let started: Value =
        serde_json::from_str(&core.start(&Caller::Host, "prompt_claim", &asked(prompt))).unwrap();
    wait_job(core, &started)
}

#[test]
fn a_wallet_claims_many_and_each_keeps_its_prompt() {
    let w = world("mint-many");
    let mut core = w.core();
    let q = quoted(&mut core, "Pink mohawk, 3D glasses!");
    assert_eq!(q["ok"], true, "{q}");
    assert_eq!(q["words"], "pink mohawk threed glasses");
    assert_eq!(
        (&q["collection"]["name"], &q["collection"]["copies"]),
        (&json!("Zombies"), &json!(3))
    );
    assert_eq!((&q["account"], &q["enough"]), (&json!(PAYER), &json!(true)));

    let job = claimed(&mut core, "Pink mohawk, 3D glasses!");
    assert_eq!(job["state"], "done", "{job}");
    let a = &job["result"]["answer"];
    assert_eq!(
        (&a["ok"], &a["state"], &a["number"]),
        (&json!(true), &json!(LANDED), &json!(5))
    );
    assert_eq!(
        (&a["prompt"], &a["holding"]),
        (&json!("Pink mohawk, 3D glasses!"), &json!(holding(0)))
    );
    assert_eq!(a["message"], "You own Zombies #5.");

    // The same words again, however typed: already this wallet's, and nothing is sent.
    let q = quoted(&mut core, "pink MOHAWK 3-d glasses");
    assert_eq!(
        (&q["already"], &q["answer"]["state"]),
        (&json!(true), &json!(LANDED))
    );
    assert_eq!(q["answer"]["prompt"], "Pink mohawk, 3D glasses!");
    assert_eq!(
        claimed(&mut core, "pink mohawk 3d glasses")["state"],
        "done"
    );
    assert_eq!(w.claims().len(), 1);

    // Other words of the same collection go to an account of their own.
    let second = claimed(&mut core, "-skeleton 'king'");
    assert_eq!(
        second["result"]["answer"]["holding"],
        json!(holding(1)),
        "{second}"
    );
    assert_eq!(w.claims()[1], format!("{} -skeleton 'king'", holding(1)));

    let copies = copies_with(&w.dir, &w.core().cfg, |a, p| {
        Ok(w.chain
            .lock()
            .unwrap()
            .get(&(a.to_owned(), p.to_owned()))
            .cloned())
    });
    let prompts: Vec<_> = copies
        .iter()
        .map(|c| c["prompt"].as_str().unwrap())
        .collect();
    assert_eq!(prompts, ["Pink mohawk, 3D glasses!", "-skeleton 'king'"]);
    // One that was sent on to somebody is not shown as held.
    w.chain
        .lock()
        .unwrap()
        .get_mut(&(holding(0), NFT.to_owned()))
        .unwrap()[33] = 0;
    let state: Value = serde_json::from_str(&w.core().collections_state()).unwrap();
    assert_eq!(state["copies"].as_array().unwrap().len(), 1, "{state}");
}

#[test]
fn a_request_that_cannot_be_claimed_ends_before_anything_is_sent() {
    let w = world("mint-refused");
    let mut core = w.core();
    let ends = |core: &mut PioneersCore, prompt: &str| {
        let q = quoted(core, prompt);
        assert_eq!(q["ok"], false, "{q}");
        assert_eq!(q["message"], q["answer"]["message"]);
        (
            q["answer"]["state"].as_str().unwrap().to_owned(),
            q["message"].as_str().unwrap().to_owned(),
        )
    };
    for bad in ["", "789", "caf\u{e9}", &"a".repeat(121)] {
        assert_eq!(ends(&mut core, bad), (REFUSED.into(), PROMPT_WORDS.into()));
    }
    put_copy(&w.chain, "skeleton king", &holding(9), 2);
    assert_eq!(
        ends(&mut core, "Skeleton king!"),
        (STATE_TAKEN.into(), TAKEN.into())
    );
    let job = claimed(&mut core, "skeleton king");
    assert_eq!(
        (&job["state"], &job["result"]["answer"]["state"]),
        (&json!("failed"), &json!(STATE_TAKEN))
    );

    let set = |c: (Vec<u8>, Vec<u8>)| {
        w.chain
            .lock()
            .unwrap()
            .insert((config(), MINT.to_owned()), c.0)
    };
    set(collection(3, 0, false));
    assert_eq!(ends(&mut core, "a").1, SOLD_OUT);
    set(collection(0, 0, true));
    assert_eq!(ends(&mut core, "a").1, collections::MINTER_COLLECTION_WORDS);
    set(collection(0, 9, false));
    assert!(ends(&mut core, "a").1.contains("not free"));
    w.chain.lock().unwrap().remove(&(config(), MINT.to_owned()));
    assert!(ends(&mut core, "a").1.contains("not found"));
    std::fs::write(w.dir.join("chain-down"), "1").unwrap();
    assert_eq!(ends(&mut core, "a").1, NO_CHAIN);
    assert!(w.claims().is_empty());

    // Only this app's own page and Basecamp may ask or claim.
    let other = Caller::App("some_app".to_owned());
    assert!(core
        .mint(&other, "quote", &asked("a"))
        .contains("\"ok\":false"));
    assert!(core
        .start(&other, "prompt_claim", &asked("a"))
        .contains("\"ok\":false"));
}

#[test]
fn a_claim_is_never_lost_or_sent_twice() {
    let w = world("mint-ends");
    let mut core = w.core();
    // Somebody else's claim of the words lands first.
    w.mode("other");
    let job = claimed(&mut core, "first");
    assert_eq!(
        (&job["error"], &job["result"]["answer"]["state"]),
        (&json!(TAKEN), &json!(STATE_TAKEN))
    );

    // Short of LEZ, or reverted: a new try uses the same account.
    w.mode("short");
    assert_eq!(claimed(&mut core, "second")["error"], SHORT);
    w.mode("revert");
    assert_eq!(claimed(&mut core, "second")["error"], FAILED);
    // The helper's answer is lost, but the chain has the copy.
    w.mode("lost");
    assert_eq!(
        claimed(&mut core, "second")["result"]["answer"]["state"],
        LANDED
    );
    let used: std::collections::BTreeSet<_> = w.claims()[1..]
        .iter()
        .map(|l| l.split(' ').next().unwrap().to_owned())
        .collect();
    assert_eq!(used.len(), 1, "{used:?}");

    // Sent and not seen: asked again it is on its way, nothing more is sent, and once it is in a
    // block it shows among the copies with the prompt it was sent with.
    w.mode("unseen");
    let job = claimed(&mut core, "Third one");
    assert_eq!(
        (&job["state"], &job["result"]["answer"]["state"]),
        (&json!("done"), &json!(WORKING))
    );
    let sent = w.claims().len();
    let q = quoted(&mut core, "third ONE");
    assert_eq!(
        (&q["already"], &q["answer"]["state"]),
        (&json!(true), &json!(WORKING))
    );
    assert_eq!(
        claimed(&mut core, "third ONE")["result"]["answer"]["state"],
        WORKING
    );
    assert_eq!(w.claims().len(), sent);
    let m = load(&w.dir)
        .into_iter()
        .find(|m| m.words == "third one")
        .unwrap();
    put_copy(&w.chain, "third one", &m.holding, 7);
    let state: Value = serde_json::from_str(&core.collections_state()).unwrap();
    let shown = state["copies"].as_array().unwrap();
    let third = shown.iter().find(|c| c["copy_number"] == 7).unwrap();
    assert_eq!(third["prompt"], "Third one");
}

#[test]
fn a_saved_list_that_cannot_be_read_is_never_written_over() {
    let w = world("mint-broken");
    std::fs::write(file(&w.dir), "not json").unwrap();
    let job = claimed(&mut w.core(), "king");
    assert_eq!(job["state"], "failed");
    assert!(w.claims().is_empty());
    assert_eq!(std::fs::read_to_string(file(&w.dir)).unwrap(), "not json");
}

/// 200,000 made-up prompts: the mint program and the Zombies app must reach the same number.
#[test]
fn made_up_prompts_have_the_same_words_in_the_app_and_the_program() {
    const PIECES: &[u8] = b"3d-_ '0123DdAaz9b~!";
    let (mut seed, mut sum) = (0x5eed_u64, 0xcbf2_9ce4_8422_2325_u64);
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as usize
    };
    for _ in 0..200_000 {
        let length = next() % 121;
        let any = next() % 2 == 0;
        let prompt: Vec<u8> = (0..length)
            .map(|_| {
                if any {
                    b' ' + (next() % 95) as u8
                } else {
                    PIECES[next() % PIECES.len()]
                }
            })
            .collect();
        for b in prompt_words(std::str::from_utf8(&prompt).unwrap())
            .as_bytes()
            .iter()
            .chain(b"\n")
        {
            sum = (sum ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3);
        }
    }
    assert_eq!(sum, 12_916_928_278_140_373_366);
}

/// Sent away (0.9.0): the words stay with the account it was made into, so the asking app is
/// told that, and never that the person still owns it.
#[test]
fn the_words_of_a_copy_sent_away_stay_taken() {
    let w = world("mint-sent-away");
    let mut core = w.core();
    assert_eq!(claimed(&mut core, "Skeleton king")["state"], "done");
    let mut empty = vec![2u8];
    empty.extend_from_slice(&raw(&definition()));
    empty.push(0);
    w.chain
        .lock()
        .unwrap()
        .insert((holding(0), NFT.to_owned()), empty);
    let q = quoted(&mut core, "Skeleton king");
    assert_eq!(
        (&q["ok"], &q["message"]),
        (&json!(false), &json!(SENT_AWAY)),
        "{q}"
    );
    assert_eq!(q["answer"]["state"], STATE_TAKEN, "{q}");
    let state: Value = serde_json::from_str(&core.collections_state()).unwrap();
    assert_eq!(state["copies"], json!([]), "{state}");
}
