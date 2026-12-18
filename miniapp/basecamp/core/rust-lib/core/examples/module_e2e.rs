// SPDX-License-Identifier: MIT OR Apache-2.0
//! Headless local-chain end-to-end driver THROUGH THE `logos_pioneers_core` MODULE API.
//!
//! Drives TWO fresh `PioneersCore` instances (`mod-wallet-1` and `mod-wallet-2`) via the exact
//! Names Wallet SDK 1.1 + `status` / `faucet` / `read` methods:
//!   fresh module wallet -> local `/faucet/pioneers` (25M) -> 429 repeat check ->
//!   SDK `request_access` + `approve_request` -> SDK `propose_private_call` (shield + 1-tx claim) ->
//!   SDK `request_membership_proof` (on-chain, separate approval) ->
//!   SDK `propose_call` (`Room::Act`) -> `#1` & `#2` -> `read("getAccountView", ...)` verifies both!

use std::path::PathBuf;
use std::time::{Duration, Instant};

use pioneers_core::config::{NetworkConfig, OWNER_APP};
use pioneers_core::sdk::Caller;
use pioneers_core::PioneersCore;
use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};

fn parse_env(raw: &str) -> Value {
    let v: Value = serde_json::from_str(raw).expect("valid JSON");
    assert_eq!(
        v["success"],
        true,
        "SDK call failed: {}",
        v["error"].as_str().unwrap_or(raw)
    );
    v["value"].clone()
}

/// `status` answers at once (core 0.3.2); wait until its background sync has read the wallet
/// after its last transaction.
fn status_synced(core: &mut PioneersCore) -> Value {
    for _ in 0..600 {
        let v: Value = serde_json::from_str(&core.status()).unwrap();
        if v["wallet_ready"] == true && v["sync"]["fresh"] == true && v["sync"]["running"] == false
        {
            return v;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    panic!("status did not sync within 5 minutes");
}

fn wait_sdk_done(core: &mut PioneersCore, caller: &Caller, req_id: &str, label: &str) -> Value {
    let start = Instant::now();
    loop {
        let v = parse_env(&core.request_status(caller, req_id));
        let st = v["state"].as_str().unwrap_or("");
        if st != "running" && st != "pending" {
            assert_eq!(st, "done", "{label} ended in state '{st}': {v}");
            return v;
        }
        assert!(
            start.elapsed() < Duration::from_secs(180),
            "{label} timed out in state '{st}': {v}"
        );
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn wait_proof_ready(core: &mut PioneersCore, caller: &Caller, req_id: &str) -> Value {
    let start = Instant::now();
    loop {
        let v = parse_env(&core.membership_proof_status(caller, req_id));
        let st = v["status"]["state"].as_str().unwrap_or("");
        if st == "ready" {
            return v;
        }
        if matches!(st, "failed" | "rejected" | "cancelled" | "expired") {
            panic!("membership proof ended in '{st}': {v}");
        }
        assert!(
            start.elapsed() < Duration::from_secs(180),
            "membership proof timed out in '{st}': {v}"
        );
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn encode_room_act_hex(slot_hex: &str, message: &str, username: &str) -> String {
    let mut out = vec![0u8];
    out.extend_from_slice(&hex::decode(slot_hex).expect("slot hex"));
    let msg_bytes = message.as_bytes();
    out.extend_from_slice(&(msg_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(msg_bytes);
    let user_bytes = username.as_bytes();
    out.extend_from_slice(&(user_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(user_bytes);
    hex::encode(out)
}

fn pda_b58(program_b58: &str, seed: &[u8; 32]) -> String {
    let prog = bs58::decode(program_b58).into_vec().expect("prog b58");
    let mut h = Sha256::new();
    h.update(b"/LEE/v0.2/AccountId/PDA/\x00\x00\x00\x00\x00\x00\x00\x00");
    h.update(&prog);
    h.update(seed);
    bs58::encode(h.finalize()).into_string()
}

fn room_state_pda(room_program: &str) -> String {
    let seed: [u8; 32] = Sha256::digest(b"lp0001/pioneers/room/state/v1").into();
    pda_b58(room_program, &seed)
}

fn entry_pda(room_program: &str, number: u64) -> String {
    let mut h = Sha256::new();
    h.update(b"lp0001/pioneers/room/entry/v1:");
    h.update(number.to_le_bytes());
    let seed: [u8; 32] = h.finalize().into();
    pda_b58(room_program, &seed)
}

fn decode_entry_message(account_view: &Value, room_program: &str) -> (u64, String, u64, String) {
    let arr = account_view["data"]["actor_states"][room_program]
        .as_array()
        .expect("entry actor_state bytes");
    let bytes: Vec<u8> = arr
        .iter()
        .map(|v| v.as_u64().expect("byte") as u8)
        .collect();
    assert_eq!(bytes[0], 2, "EntryRecord version 2");
    let number = u64::from_le_bytes(bytes[1..9].try_into().unwrap());
    let actor = bs58::encode(&bytes[9..41]).into_string();
    let block_id = u64::from_le_bytes(bytes[81..89].try_into().unwrap());
    let msg_len = u32::from_le_bytes(bytes[89..93].try_into().unwrap()) as usize;
    let message = String::from_utf8(bytes[93..93 + msg_len].to_vec()).expect("utf8 message");
    (number, actor, block_id, message)
}

fn run_pioneer(
    label: &str,
    data_dir: PathBuf,
    cfg: &NetworkConfig,
    helper: PathBuf,
    message: &str,
    expected_number: u64,
) -> (String, u64) {
    println!(
        "\n=== {label}: fresh logos_pioneers_core wallet ({}) ===",
        data_dir.display()
    );
    let mut core = PioneersCore::with_config(data_dir, cfg.clone(), Some(helper));
    let owner = Caller::App(OWNER_APP.to_owned());

    // 1. status() creates the wallet in the background on first call (zero funds)
    let st0 = status_synced(&mut core);
    assert_eq!(st0["ok"], true);
    assert_eq!(st0["wallet_ready"], true);
    assert_eq!(st0["balances"]["public"], "0");
    assert_eq!(st0["balances"]["private"], "0");
    assert_eq!(st0["holding"]["holds_nft"], false);
    let pub_acct = st0["accounts"]["public"].as_str().unwrap().to_owned();
    let priv_acct = st0["accounts"]["private"].as_str().unwrap().to_owned();
    println!("[{label}] wallet created: public={pub_acct} private={priv_acct} (0 LEZ)");

    // 2. SDK get_config -> request_access -> approve_request -> granted_accounts
    let sdk_cfg = parse_env(&core.get_config());
    assert_eq!(sdk_cfg["wallet_sdk"]["name"], "names-wallet");
    assert_eq!(sdk_cfg["wallet_sdk"]["version"], "1.1");
    assert_eq!(sdk_cfg["wallet_sdk"]["app"], OWNER_APP);

    let acc_req = parse_env(&core.request_access(&owner, "Logos Pioneers e2e"));
    let acc_req_id = acc_req["request"].as_str().unwrap();
    let acc_ok = parse_env(&core.approve_request(&owner, acc_req_id, ""));
    assert_eq!(acc_ok["state"], "approved");
    let granted = parse_env(&core.granted_accounts(&owner));
    assert_eq!(granted["connected"], true);

    // 3. Faucet claim (POST /faucet/pioneers) -> 25M once; second request refused (429)
    let f1: Value = serde_json::from_str(&core.faucet("")).unwrap();
    assert_eq!(f1["ok"], true, "faucet failed: {f1}");
    let faucet_amt = f1["amount"].as_str().unwrap();
    let faucet_tx = f1["tx"].as_str().unwrap();
    println!("[{label}] faucet OK: amount={faucet_amt} tx={faucet_tx}");

    let f2: Value = serde_json::from_str(&core.faucet("")).unwrap();
    assert_eq!(f2["ok"], false);
    assert_eq!(f2["status"], 429);
    println!("[{label}] faucet repeat refused (429): {}", f2["error"]);

    // Verify public balance arrived via SDK account_balances (answers from the last sync and
    // starts the next one, so ask until it shows)
    let mut bals = Value::Null;
    let mut pub_bal_after_faucet = String::new();
    for _ in 0..360 {
        bals = parse_env(&core.account_balances(&owner));
        pub_bal_after_faucet = bals[0]["balance"].as_str().unwrap_or("0").to_owned();
        if pub_bal_after_faucet == faucet_amt {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    assert_eq!(pub_bal_after_faucet, faucet_amt);
    println!(
        "[{label}] SDK account_balances: public={pub_bal_after_faucet} private={}",
        bals[1]["balance"]
    );

    // 4. Claim via SDK propose_private_call -> approve_request -> wait done
    let claim_call = json!({
        "programs": [cfg.mint_program, cfg.nft_program],
        "action": "pioneers_claim",
        "collection": cfg.collection
    })
    .to_string();
    let claim_req = parse_env(&core.propose_private_call(
        &owner,
        &format!("Private/{priv_acct}"),
        &claim_call,
        "Claim a free Logos Pioneers NFT",
    ));
    let claim_id = claim_req["request"].as_str().unwrap().to_owned();
    let _ = parse_env(&core.approve_request(&owner, &claim_id, ""));
    let claim_done = wait_sdk_done(&mut core, &owner, &claim_id, "claim");
    let shield_info = &claim_done["result"]["shield"];
    let claim_info = &claim_done["result"]["claim"];
    println!(
        "[{label}] shield OK: tx={} block={} amount={} public_fee_paid={} dry_run_reserve={}",
        shield_info["tx"],
        shield_info["block"],
        shield_info["amount"],
        shield_info["public_fee_paid"],
        shield_info["dry_run_reserve"]
    );
    println!(
        "[{label}] claim OK: tx={} block={} pay_net_debit={} refund_pending={} dry_run_reserve={} holds_nft={}",
        claim_info["tx"],
        claim_info["block"],
        claim_info["pay_net_debit"],
        claim_info["refund_pending"],
        claim_info["dry_run_reserve"],
        claim_info["holds_nft"]
    );

    // 5. Separate membership proof via SDK request_membership_proof (on-chain!) -> approve -> ready
    let proof_req_json = json!({
        "program": cfg.nft_program,
        "collection": cfg.collection,
        "purpose": "Enter the Logos Pioneers room",
        "onchain": {
            "consumer": cfg.room_program,
            "actor": pub_acct,
            "submission_id": cfg.submission_id,
            "message": message
        },
        "ttl": 3600000
    })
    .to_string();
    let proof_req = parse_env(&core.request_membership_proof(&owner, &proof_req_json));
    let proof_id = proof_req["request"].as_str().unwrap().to_owned();
    assert_eq!(proof_req["status"]["state"], "awaiting-approval");
    let _ = parse_env(&core.approve_request(&owner, &proof_id, ""));
    let proof_ready = wait_proof_ready(&mut core, &owner, &proof_id);
    let proof_obj = &proof_ready["status"]["proof"];
    let slot_hex = proof_obj["slot"].as_str().unwrap().to_owned();
    println!(
        "[{label}] prove OK: tx={} block={} slot={slot_hex} pay_net_debit={} refund_pending={} dry_run_reserve={}",
        proof_obj["tx_hash"],
        proof_obj["block"],
        proof_obj["pay_net_debit"],
        proof_obj["refund_pending"],
        proof_obj["dry_run_reserve"]
    );

    // 6. Room enter via SDK propose_call (Room::Act) -> approve -> done (#N)
    let act_hex = encode_room_act_hex(&slot_hex, message, "");
    let enter_req = parse_env(&core.propose_call(
        &owner,
        &cfg.room_program,
        "[]",
        &act_hex,
        "Enter the Logos Pioneers room",
    ));
    let enter_id = enter_req["request"].as_str().unwrap().to_owned();
    let _ = parse_env(&core.approve_request(&owner, &enter_id, ""));
    let enter_done = wait_sdk_done(&mut core, &owner, &enter_id, "enter");
    let number = enter_done["result"]["number"].as_u64().unwrap();
    assert_eq!(number, expected_number);
    println!(
        "[{label}] enter OK: #{} tx={} block={} fee_paid={} message={:?}",
        number,
        enter_done["result"]["tx"],
        enter_done["result"]["block"],
        enter_done["result"]["fee_paid"],
        enter_done["result"]["message"]
    );

    // Final balances & cost sum
    let st_end = status_synced(&mut core);
    let pub_end: u128 = st_end["balances"]["public"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let priv_end: u128 = st_end["balances"]["private"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let pending_end: u128 = st_end["balances"]["pending_private_native"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let drip: u128 = faucet_amt.parse().unwrap();
    let net_spent_incl_pending = drip.saturating_sub(pub_end + priv_end + pending_end);
    let net_spent_settled = drip.saturating_sub(pub_end + priv_end);
    println!(
        "[{label}] FINAL balances: public={pub_end} private={priv_end} pending_refund={pending_end} | total_net_spent={net_spent_incl_pending} (before sweeping pending refunds: {net_spent_settled}) | entry_number={}",
        st_end["room"]["entry_number"]
    );
    assert_eq!(st_end["room"]["entered"], true);
    assert_eq!(st_end["room"]["entry_number"], expected_number);

    (pub_acct, number)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    assert!(
        args.len() >= 4,
        "usage: module_e2e <config.json> <pioneers-cli-bin> <work-dir>"
    );
    let cfg: NetworkConfig =
        serde_json::from_str(&std::fs::read_to_string(&args[1]).expect("read cfg"))
            .expect("parse cfg");
    let helper = PathBuf::from(&args[2]);
    let work_dir = PathBuf::from(&args[3]);

    let msg1 = "First Pioneer via logos_pioneers_core!";
    let msg2 = ""; // empty note allowed under rules v2!

    let (pub1, n1) = run_pioneer(
        "Pioneer-1",
        work_dir.join("mod-wallet-1"),
        &cfg,
        helper.clone(),
        msg1,
        1,
    );
    let (pub2, n2) = run_pioneer(
        "Pioneer-2",
        work_dir.join("mod-wallet-2"),
        &cfg,
        helper.clone(),
        msg2,
        2,
    );

    // 7. Verify room list through `module.read("getAccountView", ...)` (the QML transport!)
    println!("\n=== Verifying room list via logos_pioneers_core.read('getAccountView', ...) ===");
    let mut reader =
        PioneersCore::with_config(work_dir.join("mod-wallet-1"), cfg.clone(), Some(helper));

    // Confirm allowlist refuses sendTransaction
    let bad: Value = serde_json::from_str(&reader.read("sendTransaction", "[]")).unwrap();
    assert_eq!(bad["ok"], false);

    let state_pda = room_state_pda(&cfg.room_program);
    let state_reply: Value = serde_json::from_str(&reader.read(
        "getAccountView",
        &json!([{ "account_id": state_pda, "program_account_id": cfg.room_program }]).to_string(),
    ))
    .unwrap();
    assert_eq!(state_reply["ok"], true);
    let state_bytes: Vec<u8> = state_reply["result"]["data"]["actor_states"][&cfg.room_program]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u8)
        .collect();
    let total = u64::from_le_bytes(state_bytes[1..9].try_into().unwrap());
    let cap = u64::from_le_bytes(state_bytes[9..17].try_into().unwrap());
    let first_line = u64::from_le_bytes(state_bytes[17..25].try_into().unwrap());
    assert_eq!(total, 2, "room total should be 2");
    assert_eq!(cap, 1111, "room cap should default to 1111");
    assert_eq!(first_line, 111, "room first_line should default to 111");

    let e1_pda = entry_pda(&cfg.room_program, 1);
    let e1_reply: Value = serde_json::from_str(&reader.read(
        "getAccountView",
        &json!([{ "account_id": e1_pda, "program_account_id": cfg.room_program }]).to_string(),
    ))
    .unwrap();
    assert_eq!(e1_reply["ok"], true);
    let (r_n1, r_a1, r_b1, r_m1) = decode_entry_message(&e1_reply["result"], &cfg.room_program);
    assert_eq!(
        (r_n1, r_a1.as_str(), r_m1.as_str()),
        (n1, pub1.as_str(), msg1)
    );
    assert!(r_b1 > 0, "entry #1 should record clock block_id > 0");

    let e2_pda = entry_pda(&cfg.room_program, 2);
    let e2_reply: Value = serde_json::from_str(&reader.read(
        "getAccountView",
        &json!([{ "account_id": e2_pda, "program_account_id": cfg.room_program }]).to_string(),
    ))
    .unwrap();
    assert_eq!(e2_reply["ok"], true);
    let (r_n2, r_a2, r_b2, r_m2) = decode_entry_message(&e2_reply["result"], &cfg.room_program);
    assert_eq!(
        (r_n2, r_a2.as_str(), r_m2.as_str()),
        (n2, pub2.as_str(), msg2)
    );
    assert!(r_b2 > 0, "entry #2 should record clock block_id > 0");

    // Verify read-only reverse() works cleanly on local chain (no LNS name -> value: null)
    let rev1: Value = serde_json::from_str(&reader.reverse(&pub1)).unwrap();
    assert_eq!(rev1["success"], true);
    assert!(rev1["value"].is_null());

    println!("  room_list total={total}/{cap} first_line={first_line}:");
    println!("    #{r_n1} actor={r_a1} block={r_b1} message={r_m1:?}");
    println!("    #{r_n2} actor={r_a2} block={r_b2} message={r_m2:?}");
    println!("\n=== MODULE E2E PASSED (2 fresh wallets through logos_pioneers_core API) ===");
}
