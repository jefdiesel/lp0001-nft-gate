// SPDX-License-Identifier: MIT OR Apache-2.0
//! Claims from a random collection against a fake chain, drand relay and helper.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use super::*;
use crate::finisher_tests::{temp_dir, wait_job};
use crate::sdk::Caller;
use crate::tests::{spawn_http_server, test_cfg, FakeServer};
use crate::PioneersCore;

const MINT: &str = "A87cJcWrp5w4t5ttMogoz6b43TKdTnFGgcBfnAeUAjj2";
const NFT: &str = "DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w";
const PAYER: &str = "2jArLiRtpxrmKvcww8GcK1N5pKSQYx7ddfU1XiuxePyD";
const NATIVE: &str = "11111111111111111111111111111111";
const STAGING: [u8; 32] = [8; 32];
/// drand quicknet's round 1000, and the time of a block that draws with it.
const ROUND: &str = r#"{"round":1000,"signature":"b44679b9a59af2ec876b1a6b1ad52ea9b1615fc3982b19576350f93447cb1125e342b73a8dd2bacbe47e4b6b63ed5e39"}"#;
const BLOCK_MS: u64 = 1_692_806_334_000;

type Accounts = HashMap<(String, String), Vec<u8>>;

fn raw(id: &str) -> Vec<u8> {
    bs58::decode(id).into_vec().unwrap()
}
fn b58(b: &[u8]) -> String {
    bs58::encode(b).into_string()
}
fn holding(n: u8) -> String {
    b58(&[0xA0 + n; 32])
}

struct World {
    dir: PathBuf,
    salt: [u8; 32],
    chain: Arc<Mutex<Accounts>>,
    rpc: FakeServer,
}

fn drand() {
    static RELAY: OnceLock<FakeServer> = OnceLock::new();
    RELAY.get_or_init(|| {
        let server = spawn_http_server(|path, _| {
            if path.ends_with("/public/1000") {
                (200, ROUND.to_owned())
            } else {
                (404, "{}".to_owned())
            }
        });
        std::env::set_var("PIONEERS_DRAND_RELAYS", &server.url);
        server
    });
}

impl World {
    /// A collection of `copies`; its options are changed by `with` on (price, list, limit).
    fn new(label: &str, n: u8, price: u128, list: bool, limit: u32) -> Self {
        drand();
        let dir = temp_dir(label);
        let salt = [n; 32];
        let chain: Arc<Mutex<Accounts>> = Arc::default();
        let (on_chain, at) = (chain.clone(), dir.clone());
        let config = collections::config_pda(MINT, &salt, &STAGING).unwrap();
        let (cfg_id, definition) = (
            config.clone(),
            collections::definition_pda(MINT, &salt, &STAGING).unwrap(),
        );
        put_collection(&mut chain.lock().unwrap(), &salt, &[], price, list, limit);
        chain
            .lock()
            .unwrap()
            .insert((PAYER.to_owned(), NATIVE.to_owned()), {
                let mut b = 50_000_000u128.to_le_bytes().to_vec();
                b.extend([0; 16]);
                b
            });
        let rpc = spawn_http_server(move |_, body| {
            let req: Value = serde_json::from_str(body).unwrap_or_default();
            if let Ok(who) = std::fs::read_to_string(at.join("claimed")) {
                let _ = std::fs::remove_file(at.join("claimed"));
                let mut c = on_chain.lock().unwrap();
                let who = who.trim().to_owned();
                put_collection(&mut c, &salt, &[101], 0, false, 0);
                let mut rec = vec![2u8];
                rec.extend(raw(&cfg_id));
                rec.extend(raw(&who));
                rec.extend(1u64.to_le_bytes());
                rec.extend([0; 4]);
                let account = collections::copy_pda(MINT, &cfg_id, &who).unwrap();
                c.insert((account, MINT.to_owned()), rec);
                let mut copy = vec![2u8];
                copy.extend(raw(&definition));
                copy.push(1);
                c.insert((who, NFT.to_owned()), copy);
            }
            let result = match req["method"].as_str().unwrap_or_default() {
                "getFeeState" => json!({ "height": 1, "base_fee_exec": 8, "base_fee_stor": 8 }),
                "getAccount" => Value::Null,
                "getLastBlockId" => {
                    let tip = std::fs::read_to_string(at.join("tip")).unwrap_or_default();
                    json!(tip.trim().parse::<u64>().unwrap_or(200))
                }
                "getBlock"
                    if std::fs::read_to_string(at.join("block")).is_ok_and(|b| b == "none") =>
                {
                    Value::Null
                }
                "getBlock" => {
                    use base64::Engine as _;
                    let hash = std::fs::read_to_string(at.join("block"))
                        .ok()
                        .and_then(|b| b.parse::<u8>().ok())
                        .unwrap_or(0x5a);
                    let mut b = req["params"][0].as_u64().unwrap().to_le_bytes().to_vec();
                    b.extend([0; 32]);
                    b.extend([hash; 32]);
                    b.extend(BLOCK_MS.to_le_bytes());
                    b.extend([0; 300]);
                    json!(base64::engine::general_purpose::STANDARD.encode(b))
                }
                _ => {
                    let p = &req["params"][0];
                    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
                    let key = (text(&p["account_id"]), text(&p["program_account_id"]));
                    let states = match on_chain.lock().unwrap().get(&key) {
                        Some(raw) => json!({ key.1: raw }),
                        None => json!({}),
                    };
                    json!({ "data": { "actor_states": states } })
                }
            };
            (200, json!({ "result": result }).to_string())
        });
        let helper = dir.join("fake-bin").join("pioneers");
        std::fs::create_dir_all(helper.parent().unwrap()).unwrap();
        let script = format!(
            r#"#!/bin/sh
d="{dir}"; sub=""; prev=""; hold=""; wdir=""
for a in "$@"; do
  case "$prev" in app) sub="$a" ;; --holding) hold="$a" ;; --wallet-dir) wdir="$a" ;; esac
  prev="$a"
done
mkdir -p "${{wdir:-/tmp}}"; touch "${{wdir:-/tmp}}/storage.json"
echo "$sub $hold" >> "$d/runs"
echo "SENDS_MARKED 1" >&2
case "$sub" in
  ensure-wallet) echo '{{"public":"{PAYER}","private":"{PAYER}","created":false}}' ;;
  new-public-account) echo x >> "$d/accounts"
    case "$(wc -l < "$d/accounts" | tr -d ' ')" in 1) echo '{{"account":"Public/{h0}"}}' ;; *) echo '{{"account":"Public/{h1}"}}' ;; esac ;;
  draw-claim)
    case "$(cat "$d/mode" 2>/dev/null)" in
      short) echo "FAILED: Not enough LEZ: it holds 5. No transaction went out." >&2; exit 1 ;;
      unseen) echo "SENDING_TX aa" >&2; echo "NOT_SEEN_YET aabb: sent, not in a block yet. Do not resend."; exit 3 ;;
      revert) echo "SENDING_TX aa" >&2; echo "FAILED: REVERTED in block 9 (tx aa)" >&2; exit 1 ;;
    esac
    echo "SENDING_TX aa" >&2
    echo "$hold" > "$d/claimed"
    echo '{{"tx":"aabb","block":101,"copy_number":1}}' ;;
esac
"#,
            dir = dir.display(),
            h0 = holding(0),
            h1 = holding(1),
        );
        std::fs::write(&helper, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Self {
            dir,
            salt,
            chain,
            rpc,
        }
    }

    fn config(&self) -> String {
        collections::config_pda(MINT, &self.salt, &STAGING).unwrap()
    }

    fn core(&self) -> PioneersCore {
        let mut cfg = test_cfg(&self.rpc.url, "http://127.0.0.1:9");
        cfg.mint_program_v6 = MINT.to_owned();
        cfg.nft_program = NFT.to_owned();
        let helper = self.dir.join("fake-bin").join("pioneers");
        PioneersCore::with_config(self.dir.clone(), cfg, Some(helper))
    }

    fn mode(&self, mode: &str) {
        std::fs::write(self.dir.join("mode"), mode).unwrap();
    }

    fn quote(&self, core: &mut PioneersCore) -> Value {
        let ask = json!({ "version": "1", "config": self.config() }).to_string();
        serde_json::from_str(&core.mint(&Caller::Host, "quote", &ask)).unwrap()
    }

    fn claim(&self, core: &mut PioneersCore, again: bool) -> Value {
        let mut ask = json!({ "version": "1", "config": self.config() });
        if again {
            ask["again"] = json!(true);
        }
        let started = core.start(&Caller::Host, "prompt_claim", &ask.to_string());
        wait_job(core, &serde_json::from_str(&started).unwrap())
    }

    fn claims(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.join("runs"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.strip_prefix("draw-claim "))
            .map(str::to_owned)
            .collect()
    }
}

fn put_collection(
    c: &mut Accounts,
    salt: &[u8; 32],
    blocks: &[u64],
    price: u128,
    list: bool,
    limit: u32,
) {
    let config = collections::config_pda(MINT, salt, &STAGING).unwrap();
    let definition = collections::definition_pda(MINT, salt, &STAGING).unwrap();
    let text = |b: &mut Vec<u8>, s: &str| {
        b.extend((s.len() as u32).to_le_bytes());
        b.extend(s.as_bytes());
    };
    let mut b = vec![6u8];
    b.extend(salt);
    b.extend(STAGING);
    b.extend(raw(&definition));
    b.extend(raw(&collections::master_pda(MINT, salt, &STAGING).unwrap()));
    b.extend(price.to_le_bytes());
    b.extend(raw(PAYER));
    text(&mut b, "Skulls");
    text(&mut b, "cid://zPicture");
    b.extend(8u128.to_le_bytes());
    b.extend((blocks.len() as u64).to_le_bytes());
    text(&mut b, "Bones.");
    if list {
        b.push(1);
        b.extend([9; 32]);
    } else {
        b.push(0);
    }
    b.extend(limit.to_le_bytes());
    c.insert((config.clone(), MINT.to_owned()), b);
    let mut d = vec![0u8];
    text(&mut d, "Skulls");
    d.extend(8u128.to_le_bytes());
    d.push(0);
    text(&mut d, "cid://zPicture");
    text(&mut d, "maker");
    c.insert((definition, NFT.to_owned()), d);
    if !blocks.is_empty() {
        let mut p = vec![1u8];
        p.extend(raw(&config));
        p.extend(0u32.to_le_bytes());
        p.extend((blocks.len() as u32).to_le_bytes());
        blocks.iter().for_each(|id| p.extend(id.to_le_bytes()));
        c.insert(
            (v6::draws_pda(MINT, &config, 0).unwrap(), MINT.to_owned()),
            p,
        );
    }
}

#[test]
fn a_claim_lands_and_is_drawn() {
    let w = World::new("drawn-land", 21, 0, false, 0);
    let mut core = w.core();
    let q = w.quote(&mut core);
    assert_eq!(
        (&q["ok"], &q["random"], &q["enough"]),
        (&json!(true), &json!(true), &json!(true)),
        "{q}"
    );
    assert_eq!(q["collection"]["copies"], 7);
    let job = w.claim(&mut core, false);
    let a = &job["result"]["answer"];
    // The row, dealt by hand from the same block and round.
    let signature: Value = serde_json::from_str(ROUND).unwrap();
    let signature: [u8; 48] = hex::decode(signature["signature"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    let row = v6::Deal::new(&w.config(), 7)
        .unwrap()
        .row(&[0x5a; 32], &signature)
        .unwrap();
    assert_eq!(a["state"], LANDED, "{job}");
    assert_eq!((&a["number"], &a["row"]), (&json!(1), &json!(row)), "{a}");
    let name = format!("Skulls #{}", row + 1);
    assert_eq!(a["piece"], name);
    assert_eq!(a["message"], format!("You got {name}."));
    let sent = load(&w.dir)[0].copy_to_send();
    assert_eq!((sent.name, sent.copy_number), (name.clone(), 0));
    let state: Value = serde_json::from_str(&core.collections_state()).unwrap();
    assert_eq!(state["copies"][0]["row"], row, "{state}");
    assert_eq!(state["copies"][0]["draw"], "drawn");
    assert_eq!(state["copies"][0]["piece"], name);
    let one: Value = serde_json::from_str(&core.draw_row(&w.config(), "1")).unwrap();
    assert_eq!((&one["row"], &one["state"]), (&json!(row), &json!("drawn")));
    let all: Value = serde_json::from_str(&core.draws(&w.config())).unwrap();
    assert_eq!(
        (&all["rows"], &all["state"]),
        (&json!([row]), &json!("complete")),
        "{all}"
    );
    let two: Value = serde_json::from_str(&core.draw_row(&w.config(), "2")).unwrap();
    assert_eq!(
        (&two["row"], &two["state"]),
        (&Value::Null, &json!("unclaimed"))
    );
    // The next ask is for another one, into an account of its own.
    assert_eq!(w.quote(&mut core)["already"], Value::Null);
}

#[test]
fn a_claim_nobody_saw_land_is_never_made_twice() {
    let w = World::new("drawn-unseen", 22, 0, false, 0);
    let mut core = w.core();
    w.mode("unseen");
    let job = w.claim(&mut core, false);
    assert_eq!(job["result"]["answer"]["state"], WORKING, "{job}");
    assert_eq!(job["result"]["answer"]["row"], Value::Null);
    // Asked again: nothing is sent without a second yes.
    let job = w.claim(&mut core, false);
    assert_eq!(job["result"]["answer"]["state"], WORKING);
    assert_eq!(w.claims().len(), 1);
    let state: Value = serde_json::from_str(&core.collections_state()).unwrap();
    assert_eq!(state["sent_prompts"][0]["prompt"], "Skulls", "{state}");
    // The second yes uses the same account.
    w.mode("");
    let job = w.claim(&mut core, true);
    assert_eq!(job["result"]["answer"]["state"], LANDED, "{job}");
    assert_eq!(w.claims(), vec![holding(0), holding(0)]);
}

#[test]
fn an_unseen_claim_that_landed_is_found() {
    let w = World::new("drawn-found", 23, 0, false, 0);
    let mut core = w.core();
    w.mode("unseen");
    w.claim(&mut core, false);
    std::fs::write(w.dir.join("claimed"), holding(0)).unwrap();
    w.quote(&mut core);
    let state: Value = serde_json::from_str(&core.collections_state()).unwrap();
    assert_eq!(state["copies"][0]["copy_number"], 1, "{state}");
    assert_eq!(state["sent_prompts"], json!([]));
    assert_eq!(w.claims().len(), 1);
}

#[test]
fn a_claim_that_fails_can_be_tried_again() {
    let w = World::new("drawn-fail", 24, 0, false, 0);
    let mut core = w.core();
    for (mode, words) in [("short", SHORT), ("revert", FAILED)] {
        w.mode(mode);
        let job = w.claim(&mut core, false);
        assert_eq!(job["state"], "failed", "{job}");
        assert_eq!(job["result"]["answer"]["message"], words);
        assert_eq!(w.quote(&mut core)["maybe_sent"], false);
    }
    w.mode("");
    assert_eq!(
        w.claim(&mut core, false)["result"]["answer"]["state"],
        LANDED
    );
}

#[test]
fn options_this_version_cant_claim_are_refused_before_anything_is_sent() {
    for (n, price, list, limit, words) in [
        (25, 5, false, 0, HAS_PRICE),
        (26, 0, true, 0, HAS_LIST),
        (27, 0, false, 2, HAS_LIMIT),
    ] {
        let w = World::new("drawn-options", n, price, list, limit);
        let mut core = w.core();
        let q = w.quote(&mut core);
        assert_eq!(q["message"], words, "{q}");
        assert_eq!(q["answer"]["state"], REFUSED);
        let job = w.claim(&mut core, false);
        assert_eq!(job["result"]["answer"]["message"], words, "{job}");
        assert!(w.claims().is_empty());
    }
    let w = World::new("drawn-none", 28, 0, false, 0);
    w.chain.lock().unwrap().clear();
    assert_eq!(w.quote(&mut w.core())["message"], draws::NOT_FOUND);
}

/// The testnet, 2027-01-01: the block with a claim was replaced after its piece had been told.
#[test]
fn a_piece_follows_its_replaced_block() {
    let w = World::new("drawn-replaced", 29, 0, false, 0);
    let mut core = w.core();
    let signature: Value = serde_json::from_str(ROUND).unwrap();
    let signature: [u8; 48] = hex::decode(signature["signature"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    let deal = |hash: u8, n: usize| {
        let mut d = v6::Deal::new(&w.config(), 7).unwrap();
        let rows: Vec<u32> = (0..n)
            .map(|_| d.row(&[hash; 32], &signature).unwrap())
            .collect();
        rows[n - 1]
    };
    let block = |b: &str| {
        std::fs::write(w.dir.join("block"), b).unwrap();
        // A finished read is good for 4 seconds.
        std::thread::sleep(Duration::from_millis(4_100));
    };
    let state = |core: &mut PioneersCore| -> Value {
        serde_json::from_str(&core.collections_state()).unwrap()
    };
    let ask = json!({ "config": w.config(), "holding": holding(0) }).to_string();
    let claimed = |core: &mut PioneersCore| -> Value {
        serde_json::from_str(&core.mint(&Caller::Host, "claimed", &ask)).unwrap()
    };
    let job = w.claim(&mut core, false);
    let first = deal(0x5a, 1);
    assert_eq!(job["result"]["answer"]["row"], first, "{job}");
    assert_eq!(claimed(&mut core)["answer"]["row"], first);
    assert_eq!(claimed(&mut core)["settled"], false);

    // Replaced: the sheet, the list, the file and a send all say the new one.
    let other = (1..90).find(|h| deal(*h, 1) != first).unwrap();
    let (row, name) = (deal(other, 1), format!("Skulls #{}", deal(other, 1) + 1));
    block(&other.to_string());
    let now = claimed(&mut core);
    assert_eq!(
        (&now["answer"]["row"], &now["answer"]["piece"]),
        (&json!(row), &json!(name)),
        "{now}"
    );
    assert_eq!(now["answer"]["message"], format!("You got {name}."));
    let saved = load(&w.dir)[0].clone();
    assert_eq!(saved.piece, name);
    assert_eq!(saved.copy_to_send().name, name);
    let c = &state(&mut core)["copies"][0];
    assert_eq!((&c["row"], &c["piece"]), (&json!(row), &json!(name)), "{c}");
    let old: Value =
        serde_json::from_str(&core.piece_png(&w.config(), &first.to_string())).unwrap();
    assert_eq!(old["state"], "unclaimed", "{old}");

    // The block and the claim in it are gone for now: it is being drawn, not lost.
    let (record, copy) = {
        let mut c = w.chain.lock().unwrap();
        let account = collections::copy_pda(MINT, &w.config(), &holding(0)).unwrap();
        put_collection(&mut c, &w.salt, &[], 0, false, 0);
        (
            c.remove(&(account, MINT.to_owned())).unwrap(),
            c.remove(&(holding(0), NFT.to_owned())).unwrap(),
        )
    };
    // First only a server that is behind: what was shown stays.
    std::fs::write(w.dir.join("tip"), "100").unwrap();
    block(&other.to_string());
    let c = &state(&mut core)["copies"][0];
    assert_eq!((&c["row"], &c["piece"]), (&json!(row), &json!(name)), "{c}");
    assert_eq!(c["unchecked"], true);
    std::fs::write(w.dir.join("tip"), "200").unwrap();
    block("none");
    let s = state(&mut core);
    let c = &s["copies"][0];
    assert_eq!(
        (&c["row"], &c["draw"], &c["piece"]),
        (&Value::Null, &json!("drawing"), &Value::Null),
        "{s}"
    );
    assert_eq!(load(&w.dir)[0].piece, "");
    assert_eq!(claimed(&mut core)["answer"]["row"], Value::Null);

    // Back in another block, as the second claim.
    {
        let mut c = w.chain.lock().unwrap();
        let account = collections::copy_pda(MINT, &w.config(), &holding(0)).unwrap();
        put_collection(&mut c, &w.salt, &[101, 102], 0, false, 0);
        let mut record = record;
        record[65..73].copy_from_slice(&2u64.to_le_bytes());
        c.insert((account, MINT.to_owned()), record);
        c.insert((holding(0), NFT.to_owned()), copy);
    }
    block("90");
    let s = state(&mut core);
    let c = &s["copies"][0];
    assert_eq!(
        (&c["copy_number"], &c["row"], &c["block"]),
        (&json!(2), &json!(deal(90, 2)), &json!(102)),
        "{s}"
    );
    let m = load(&w.dir)[0].clone();
    let name = format!("Skulls #{}", deal(90, 2) + 1);
    assert_eq!((m.number, &m.piece, m.gone_ms), (2, &name, 0));

    // Sent to somebody: its record stays on chain, and it isn't listed.
    w.chain
        .lock()
        .unwrap()
        .remove(&(holding(0), NFT.to_owned()));
    assert_eq!(state(&mut core)["copies"], json!([]));
}
