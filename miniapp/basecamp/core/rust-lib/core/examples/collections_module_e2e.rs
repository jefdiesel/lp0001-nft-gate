// SPDX-License-Identifier: MIT OR Apache-2.0
//! Headless local-chain e2e driver exercising Logos Pioneers Collections through BOTH
//! `logos_pioneers_core` (`PioneersCore`) and the `pioneers-cli` helper, plus local-chain
//! fee measurements (Init, 32 KiB & 256 KiB ChunkTech v2 uploads, Claim).
//!
//! Invoked by `tests/onchain/pioneers-collections-e2e.sh` on a fresh local LEZ v0.4.1 sequencer
//! in dev mode (`RISC0_DEV_MODE=1`). Never touches any public chain or external wallet.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use pioneers_core::config::NetworkConfig;
use pioneers_core::faucet;
use pioneers_core::sdk::Caller;
use pioneers_core::PioneersCore;
use serde_json::{json, Value};

fn parse(s: &str) -> Value {
    serde_json::from_str(s).unwrap_or_else(|e| panic!("invalid JSON ({e}): {s}"))
}

fn wait_for_job(
    core: &mut PioneersCore,
    job_id: &str,
    label: &str,
    max_secs: u64,
) -> (Value, Vec<String>) {
    let deadline = Instant::now() + Duration::from_secs(max_secs);
    let mut last_words = String::new();
    let mut seen_words: Vec<String> = Vec::new();
    loop {
        let j = parse(&core.job(job_id));
        assert_eq!(j["ok"], true, "{label}: job poll failed: {j}");
        let words = j["words"].as_str().unwrap_or("");
        if words != last_words {
            println!(
                "  [{label}] step={} words={words}",
                j["step"].as_str().unwrap_or("")
            );
            last_words = words.to_owned();
            seen_words.push(last_words.clone());
        }
        let state = j["state"].as_str().unwrap_or("");
        if state == "done" {
            return (j, seen_words);
        }
        if state == "failed" || state == "not_seen_yet" {
            panic!("{label} did not finish cleanly: {j}");
        }
        assert!(Instant::now() < deadline, "{label} timed out: {j}");
        std::thread::sleep(Duration::from_millis(600));
    }
}

fn wait_for_wallet_ready(core: &mut PioneersCore, label: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let st = parse(&core.status());
        if st["wallet_ready"].as_bool() == Some(true)
            && !st["accounts"]["public"].as_str().unwrap_or("").is_empty()
        {
            return st;
        }
        assert!(Instant::now() < deadline, "{label}: wallet not ready: {st}");
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn wait_for_public_balance(core: &mut PioneersCore, min_bal: u128, label: &str) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let st = parse(&core.status());
        let bal: u128 = st["balances"]["public"]
            .as_str()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        if bal >= min_bal {
            println!("  [{label}] public balance arrived: {bal}");
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{label}: timed out waiting for balance >= {min_bal}, last status={st}"
        );
        std::thread::sleep(Duration::from_millis(900));
    }
}

fn onboard_entrant(
    label: &str,
    data_dir: &Path,
    cfg: &NetworkConfig,
    helper: &Path,
    note: &str,
) -> (PioneersCore, String) {
    println!("\n=== Onboarding entrant {label} (drip -> claim Pioneer -> enter room) ===");
    let mut core = PioneersCore::with_config(
        data_dir.to_path_buf(),
        cfg.clone(),
        Some(helper.to_path_buf()),
    );
    let st = wait_for_wallet_ready(&mut core, label);
    let pub_acct = st["accounts"]["public"].as_str().unwrap().to_owned();
    println!("  [{label}] public={pub_acct}");

    let f = parse(&core.faucet(""));
    assert_eq!(f["ok"], true, "{label} pioneers faucet failed: {f}");
    wait_for_public_balance(&mut core, 20_000_000, label);

    let c_start = parse(&core.start(&Caller::Host, "claim", "{}"));
    assert_eq!(c_start["ok"], true, "{label} claim start failed: {c_start}");
    let c_id = c_start["job_id"].as_str().unwrap();
    let c_lbl = format!("{label}:claim");
    let (c_done, _) = wait_for_job(&mut core, c_id, &c_lbl, 180);
    println!("  [{label}] Pioneer claimed: {}", c_done["words"]);

    let enter_payload = json!({ "message": note, "username": "" }).to_string();
    let e_start = parse(&core.start(&Caller::Host, "enter", &enter_payload));
    assert_eq!(e_start["ok"], true, "{label} enter start failed: {e_start}");
    let e_id = e_start["job_id"].as_str().unwrap();
    let e_lbl = format!("{label}:enter");
    let (e_done, _) = wait_for_job(&mut core, e_id, &e_lbl, 180);
    let entry_num = e_done["result"]["entry_number"]
        .as_u64()
        .expect("enter job must return result.entry_number");
    println!(
        "  [{label}] entered room as #{entry_num} (tx={})",
        e_done["tx"]
    );
    (core, pub_acct)
}

fn run_helper_cmd(
    helper: &Path,
    rpc: &str,
    wallet_dir: &Path,
    password: &str,
    args: &[&str],
) -> Value {
    let out = Command::new(helper)
        .arg("--network")
        .arg("local")
        .arg("--sequencer")
        .arg(rpc)
        .args(args)
        .env("LEE_WALLET_HOME_DIR", wallet_dir)
        .env("LEE_WALLET_PASSWORD", password)
        .env("RISC0_DEV_MODE", "1")
        .output()
        .expect("spawn helper");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "helper {:?} failed (code {:?}):\nstdout: {stdout}\nstderr: {stderr}",
        args,
        out.status.code()
    );
    let line = stdout
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .expect("helper produced no stdout");
    parse(line)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        eprintln!("usage: collections_module_e2e <module-config.json> <pioneers-cli> <e2e-dir>");
        std::process::exit(2);
    }
    let cfg_path = PathBuf::from(&args[1]);
    let helper = PathBuf::from(&args[2]);
    let e2e_dir = PathBuf::from(&args[3]);

    let cfg: NetworkConfig =
        serde_json::from_str(&std::fs::read_to_string(&cfg_path).unwrap()).unwrap();
    let faucet_url = cfg.faucet_url.clone();
    let chunk_prog = cfg
        .chunk_programs
        .first()
        .cloned()
        .expect("chunk_programs[0]");

    let small_png = e2e_dir.join("small.png");
    let png_32k = e2e_dir.join("pic-32k.png");
    let png_256k = e2e_dir.join("pic-256k.png");

    // 1. Onboard entrants A, B, D into the room (cap 3). C does NOT enter.
    let dir_a = e2e_dir.join("data-a");
    let dir_b = e2e_dir.join("data-b");
    let dir_d = e2e_dir.join("data-d");
    let (mut core_a, acct_a) = onboard_entrant("A", &dir_a, &cfg, &helper, "Hello from A");
    let (mut core_b, acct_b) = onboard_entrant("B", &dir_b, &cfg, &helper, "Hello from B");
    let (mut core_d, acct_d) = onboard_entrant("D", &dir_d, &cfg, &helper, "Hello from D");

    let mut core_c =
        PioneersCore::with_config(e2e_dir.join("data-c"), cfg.clone(), Some(helper.clone()));
    let st_c = wait_for_wallet_ready(&mut core_c, "C");
    let acct_c = st_c["accounts"]["public"].as_str().unwrap().to_owned();
    println!("\n=== Non-entrant C ready (not in room): public={acct_c} ===");

    // 2. A adds Collection #1 (2 copies, small PNG) THROUGH logos_pioneers_core!
    println!("\n=== A adds Collection #1 (2 copies, small.png) via logos_pioneers_core ===");
    let prep = parse(&core_a.prepare_picture(small_png.to_str().unwrap()));
    assert_eq!(prep["ok"], true, "prepare_picture failed: {prep}");
    println!(
        "  prepare_picture ok: {}x{} stored={} bytes compressed={}",
        prep["source_width"], prep["source_height"], prep["stored_size"], prep["compressed"]
    );

    let create_args = json!({
        "name": "Local Sunset",
        "copies": 2,
        "picture_path": small_png.to_str().unwrap(),
        "pasted_cid": "",
        "resume": false
    })
    .to_string();
    let cr_start = parse(&core_a.start(&Caller::Host, "collection_create", &create_args));
    assert_eq!(
        cr_start["ok"], true,
        "A collection_create start failed: {cr_start}"
    );
    let cr_id = cr_start["job_id"].as_str().unwrap();
    let (cr_done, cr_words) = wait_for_job(&mut core_a, cr_id, "A:create-col-1", 240);
    assert!(
        cr_words
            .iter()
            .any(|w| w == "The faucet is busy; asking again…"),
        "expected busy-faucet retry notice during Collection #1 create, saw: {cr_words:?}"
    );
    let col1_cfg = cr_done["result"]["config"].as_str().unwrap().to_owned();
    let col1_uri = cr_done["result"]["uri"].as_str().unwrap().to_owned();
    println!("  Collection #1 listed: config={col1_cfg} uri={col1_uri}");

    // 3. GET /collections + core_b.collections_list() + core_b.cid_pixels() verify it on chain!
    let raw_list = faucet::get_collections(&faucet_url);
    assert_eq!(raw_list["ok"], true);
    assert_eq!(raw_list["collections"].as_array().unwrap().len(), 1);

    let verified_list = parse(&core_b.collections_list());
    assert_eq!(
        verified_list["ok"], true,
        "collections_list failed: {verified_list}"
    );
    assert_eq!(verified_list["dropped"], 0);
    let cols = verified_list["collections"].as_array().unwrap();
    assert_eq!(cols.len(), 1);
    assert_eq!(cols[0]["config"], col1_cfg);
    assert_eq!(cols[0]["name"], "Local Sunset");
    assert_eq!(cols[0]["copies"], 2);
    assert_eq!(cols[0]["minted"], 0);
    assert_eq!(cols[0]["creator"], acct_a);

    let px = parse(&core_b.cid_pixels(&col1_uri, "128"));
    assert_eq!(px["ok"], true, "cid_pixels failed: {px}");
    assert!(px["value"]["width"].as_u64().unwrap() <= 128);
    println!(
        "  core_b verified Collection #1 on chain & decoded {}x{} RGBA pixels",
        px["value"]["width"], px["value"]["height"]
    );

    // 4. B claims copy #1 THROUGH logos_pioneers_core!
    println!("\n=== B claims Copy #1 via logos_pioneers_core ===");
    let claim_arg = json!({ "config": col1_cfg }).to_string();
    let b_start = parse(&core_b.start(&Caller::Host, "collection_claim", &claim_arg));
    assert_eq!(b_start["ok"], true, "B claim start failed: {b_start}");
    let b_id = b_start["job_id"].as_str().unwrap();
    let (b_done, _) = wait_for_job(&mut core_b, b_id, "B:claim-1", 180);
    assert_eq!(b_done["result"]["copy_number"], 1);
    let b_holding = b_done["result"]["holding"].as_str().unwrap().to_owned();
    assert_ne!(b_holding, acct_b, "copy must be held in a fresh account");
    println!("  B holds copy #1 in fresh account {b_holding}");

    let b_state = parse(&core_b.collections_state());
    assert_eq!(b_state["ok"], true);
    let b_copies = b_state["copies"].as_array().unwrap();
    assert_eq!(b_copies.len(), 1);
    assert_eq!(b_copies[0]["holding"], b_holding);
    assert_eq!(b_copies[0]["verified_on_chain"], true);
    println!("  core_b.collections_state() re-verified Copy #1 on chain");

    // 5. B claims again -> faucet 409!
    println!("\n=== Faucet enforcement checks: B again (409), C not in room (403) ===");
    let b_again = faucet::post_claim(&faucet_url, &acct_b, &col1_cfg);
    assert_eq!(b_again["ok"], false);
    assert_eq!(
        b_again["status"], 409,
        "expected 409 for B second claim, got {b_again}"
    );
    println!(
        "  B second claim refused with HTTP 409: {}",
        b_again["error"]
    );

    // 6. C (not in room) claims -> faucet 403!
    let c_claim = faucet::post_claim(&faucet_url, &acct_c, &col1_cfg);
    assert_eq!(c_claim["ok"], false);
    assert_eq!(
        c_claim["status"], 403,
        "expected 403 for non-entrant C, got {c_claim}"
    );
    println!("  C claim refused with HTTP 403: {}", c_claim["error"]);

    // 7. D claims copy #2 -> holds copy #2 in a fresh account!
    println!("\n=== D claims Copy #2 via logos_pioneers_core ===");
    let d_start = parse(&core_d.start(&Caller::Host, "collection_claim", &claim_arg));
    assert_eq!(d_start["ok"], true, "D claim start failed: {d_start}");
    let d_id = d_start["job_id"].as_str().unwrap();
    let (d_done, _) = wait_for_job(&mut core_d, d_id, "D:claim-2", 180);
    assert_eq!(d_done["result"]["copy_number"], 2);
    let d_holding = d_done["result"]["holding"].as_str().unwrap().to_owned();
    assert_ne!(d_holding, acct_d);
    println!("  D holds copy #2 in fresh account {d_holding}");

    // 8. A claims after sold out -> faucet 410!
    println!("\n=== A claims sold-out collection -> expected HTTP 410 ===");
    let a_sold = faucet::post_claim(&faucet_url, &acct_a, &col1_cfg);
    assert_eq!(a_sold["ok"], false);
    assert_eq!(a_sold["status"], 410, "expected 410 sold out, got {a_sold}");
    println!(
        "  A sold-out claim refused with HTTP 410: {}",
        a_sold["error"]
    );

    // 9. Pasted cid:// creation path once (reusing col1_uri)!
    println!("\n=== A adds Collection #2 via pasted cid:// path ===");
    let vcid = parse(&core_a.verify_cid(&col1_uri));
    assert_eq!(vcid["ok"], true, "verify_cid failed: {vcid}");
    let paste_args = json!({
        "name": "Pasted Art Edition",
        "copies": 1,
        "picture_path": "",
        "pasted_cid": col1_uri,
        "resume": false
    })
    .to_string();
    let p_start = parse(&core_a.start(&Caller::Host, "collection_create", &paste_args));
    assert_eq!(
        p_start["ok"], true,
        "pasted cid create start failed: {p_start}"
    );
    let p_id = p_start["job_id"].as_str().unwrap();
    let (p_done, _) = wait_for_job(&mut core_a, p_id, "A:create-pasted", 180);
    let col2_cfg = p_done["result"]["config"].as_str().unwrap().to_owned();
    let list_after = parse(&core_b.collections_list());
    assert_eq!(list_after["collections"].as_array().unwrap().len(), 2);
    println!("  Collection #2 (pasted cid://) verified & listed: config={col2_cfg}");

    // The faucet pays what it lists: by size for one big picture, by picture for one per copy.
    println!("\n=== Faucet create payouts by size and by picture (D) ===");
    let big = faucet::post_create(&faucet_url, &acct_d, 900_000, 0, "");
    assert_eq!(big["amount"], "24900000", "{big}"); // 6M + 21 x 900,000
    let per_copy = faucet::post_create(&faucet_url, &acct_d, 100_000, 20, "");
    assert_eq!(per_copy["amount"], "28100000", "{per_copy}"); // 6M + 20 x 1M + 21 x 100,000

    // 10. Local-chain fee measurements (852 B, 32 KiB, 256 KiB uploads, Init alone, 2-signer & fallback Claim).
    println!("\n=== Local-chain fee measurements ===");
    let fee_wallet_dir = e2e_dir.join("fee-wallet");
    let fee_pass = "";

    let up_small = run_helper_cmd(
        &helper,
        &cfg.rpc,
        &fee_wallet_dir,
        fee_pass,
        &[
            "app",
            "chunk-upload",
            "--wallet-dir",
            fee_wallet_dir.to_str().unwrap(),
            "--file",
            small_png.to_str().unwrap(),
            "--chunk-program",
            &chunk_prog,
        ],
    );
    let o_sm = &up_small["original_size"];
    let s_sm = &up_small["stored_size"];
    let c_sm = &up_small["compressed"];
    let pf_sm = &up_small["piece_fee_paid"];
    let mf_sm = &up_small["manifest_fee_paid"];
    let tf_sm = &up_small["fee_paid"];
    println!(
        "FEE_MEASURE chunk_upload_852b original_size={o_sm} stored_size={s_sm} compressed={c_sm} piece_fee={pf_sm} manifest_fee={mf_sm} total_fee={tf_sm}"
    );

    let up32 = run_helper_cmd(
        &helper,
        &cfg.rpc,
        &fee_wallet_dir,
        fee_pass,
        &[
            "app",
            "chunk-upload",
            "--wallet-dir",
            fee_wallet_dir.to_str().unwrap(),
            "--file",
            png_32k.to_str().unwrap(),
            "--chunk-program",
            &chunk_prog,
        ],
    );
    let o32 = &up32["original_size"];
    let s32 = &up32["stored_size"];
    let c32 = &up32["compressed"];
    let pf32 = &up32["piece_fee_paid"];
    let mf32 = &up32["manifest_fee_paid"];
    let tf32 = &up32["fee_paid"];
    println!(
        "FEE_MEASURE chunk_upload_32k original_size={o32} stored_size={s32} compressed={c32} piece_fee={pf32} manifest_fee={mf32} total_fee={tf32}"
    );

    let up256 = run_helper_cmd(
        &helper,
        &cfg.rpc,
        &fee_wallet_dir,
        fee_pass,
        &[
            "app",
            "chunk-upload",
            "--wallet-dir",
            fee_wallet_dir.to_str().unwrap(),
            "--file",
            png_256k.to_str().unwrap(),
            "--chunk-program",
            &chunk_prog,
        ],
    );
    let o256 = &up256["original_size"];
    let s256 = &up256["stored_size"];
    let c256 = &up256["compressed"];
    let pf256 = &up256["piece_fee_paid"];
    let mf256 = &up256["manifest_fee_paid"];
    let tf256 = &up256["fee_paid"];
    println!(
        "FEE_MEASURE chunk_upload_256k original_size={o256} stored_size={s256} compressed={c256} piece_fee={pf256} manifest_fee={mf256} total_fee={tf256}"
    );

    let init_m = run_helper_cmd(
        &helper,
        &cfg.rpc,
        &fee_wallet_dir,
        fee_pass,
        &[
            "app",
            "collection-init",
            "--wallet-dir",
            fee_wallet_dir.to_str().unwrap(),
            "--mint-program",
            &cfg.mint_program,
            "--nft-program",
            &cfg.nft_program,
            "--name",
            "Fee Bench Collection",
            "--copies",
            "5",
            "--uri",
            up32["uri"].as_str().unwrap(),
        ],
    );
    println!(
        "FEE_MEASURE mint_init two_signer={} move_fee={} init_fee={} config={}",
        init_m["two_signer"], init_m["move_fee_paid"], init_m["fee_paid"], init_m["config"]
    );

    let claim_m = run_helper_cmd(
        &helper,
        &cfg.rpc,
        &fee_wallet_dir,
        fee_pass,
        &[
            "app",
            "collection-claim",
            "--wallet-dir",
            fee_wallet_dir.to_str().unwrap(),
            "--mint-program",
            &cfg.mint_program,
            "--nft-program",
            &cfg.nft_program,
            "--mint-config",
            init_m["config"].as_str().unwrap(),
        ],
    );
    println!(
        "FEE_MEASURE collection_claim two_signer={} move_fee={} claim_fee={} copy_number={}",
        claim_m["two_signer"],
        claim_m["move_fee_paid"],
        claim_m["fee_paid"],
        claim_m["copy_number"]
    );

    let claim_fb = run_helper_cmd(
        &helper,
        &cfg.rpc,
        &fee_wallet_dir,
        fee_pass,
        &[
            "app",
            "collection-claim",
            "--wallet-dir",
            fee_wallet_dir.to_str().unwrap(),
            "--mint-program",
            &cfg.mint_program,
            "--nft-program",
            &cfg.nft_program,
            "--mint-config",
            init_m["config"].as_str().unwrap(),
            "--force-fallback",
        ],
    );
    assert_eq!(claim_fb["two_signer"], false);
    println!(
        "FEE_MEASURE collection_claim_fallback two_signer={} move_fee={} claim_fee={} copy_number={}",
        claim_fb["two_signer"],
        claim_fb["move_fee_paid"],
        claim_fb["fee_paid"],
        claim_fb["copy_number"]
    );

    println!("\n=== ALL PIONEERS COLLECTIONS E2E CHECKS PASSED ===");
}
