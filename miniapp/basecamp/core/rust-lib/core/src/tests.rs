// SPDX-License-Identifier: MIT OR Apache-2.0
//! Unit tests for `pioneers_core` (fake RPC server, fake faucet server, fake helper CLI).

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use crate::config::{validate_faucet_url, NetworkConfig, OWNER_APP};
use crate::lns;
use crate::sdk::Caller;
use crate::wallet;
use crate::PioneersCore;

const TEST_PUB: &str = "BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH";
const TEST_PRIV: &str = "7hKAsv9WkB4Midctxxv5bppmyedBgM89FqGAuu1AZroi";
const TEST_OTHER_PUB: &str = "eeqJ2zdj2usZ7BZRFFoVnb4c5bwizaomERtu6kftE8G";
const TEST_MINT: &str = "FAnREHctQDkcrUZfFY5Y8ZAWhuafeyb3Fq825RK1uwLn";
const TEST_ROOM: &str = "GpZ7aUR7bMARyUQgE5C3P4Jo8H1SQSMWN6BezRhphWrb";
const TEST_COL: &str = "B2e1gwSF9xviUUVPihGrt6ELmATiFnSMWp86RTbDijMH";
const TEST_NFT: &str = "DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w";
const TEST_GATE: &str = "2fKQb6UL9dNxw7Cd9kamsfQiTF6hPgdwWCzV4SaE31je";
const TEST_TX: &str = "a83aee10e7d635a1f277423573d8e2a1d6e160109b69740ae282b383537094c5";
const TEST_SLOT: &str = "438e21170ab72c8dbd30810db869705200a6bece732c585481340369e72f7dbf";

fn temp_dir(label: &str) -> PathBuf {
    static SEQ: AtomicUsize = AtomicUsize::new(1);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "pioneers-core-test-{}-{}-{n}",
        label,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct FakeServer {
    url: String,
    stop: Arc<AtomicBool>,
    hits: Arc<AtomicUsize>,
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(self.url.trim_start_matches("http://"));
    }
}

fn spawn_http_server<F>(handler: F) -> FakeServer
where
    F: Fn(&str, &str) -> (u16, String) + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let hits = Arc::new(AtomicUsize::new(0));
    let stop_bg = stop.clone();
    let hits_bg = hits.clone();
    let handler = Arc::new(handler);

    std::thread::spawn(move || {
        for stream in listener.incoming() {
            if stop_bg.load(Ordering::Relaxed) {
                break;
            }
            let Ok(mut stream) = stream else { break };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
            let mut raw = Vec::new();
            let mut chunk = [0u8; 4096];
            let mut header_end: Option<usize> = None;
            let mut content_len: usize = 0;
            loop {
                match stream.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        raw.extend_from_slice(&chunk[..n]);
                        if header_end.is_none() {
                            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                                header_end = Some(pos + 4);
                                let hdrs = String::from_utf8_lossy(&raw[..pos]);
                                for line in hdrs.lines() {
                                    if let Some((k, v)) = line.split_once(':') {
                                        if k.trim().eq_ignore_ascii_case("content-length") {
                                            content_len = v.trim().parse().unwrap_or(0);
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(end) = header_end {
                            if raw.len() >= end + content_len {
                                break;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            if raw.is_empty() {
                continue;
            }
            let end = header_end.unwrap_or(raw.len());
            let hdrs = String::from_utf8_lossy(&raw[..end]).to_string();
            let first = hdrs.lines().next().unwrap_or("");
            let path = first.split_whitespace().nth(1).unwrap_or("/");
            let body_bytes = &raw[end..raw.len().min(end + content_len)];
            let body = String::from_utf8_lossy(body_bytes).to_string();
            hits_bg.fetch_add(1, Ordering::Relaxed);
            let (code, resp_body) = handler(path, &body);
            let status_text = match code {
                200 => "OK",
                400 => "Bad Request",
                429 => "Too Many Requests",
                _ => "Error",
            };
            let reply = format!(
                "HTTP/1.1 {code} {status_text}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                resp_body.len()
            );
            let _ = stream.write_all(reply.as_bytes());
        }
    });

    FakeServer {
        url: format!("http://{addr}"),
        stop,
        hits,
    }
}

fn write_exec(path: &Path, content: &str) {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).unwrap();
    }
    std::fs::write(path, content).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// Writes a fake `pioneers` helper script + optional fake `r0vm` sibling.
fn write_fake_helper(dir: &Path, with_r0vm: bool, mode: &str) -> PathBuf {
    let bin = dir.join("fake-bin");
    let helper = bin.join("pioneers");
    let count_file = dir.join("claim-invocations.txt");
    let script = format!(
        r#"#!/bin/sh
set -eu
mode="{mode}"
count_file="{count_file}"
wdir=""
sub=""
prev=""
for a in "$@"; do
  if [ "$prev" = "--wallet-dir" ]; then wdir="$a"; fi
  if [ "$prev" = "app" ]; then sub="$a"; fi
  prev="$a"
done
mkdir -p "${{wdir:-/tmp}}"
touch "${{wdir:-/tmp}}/storage.json"
case "$sub" in
  ensure-wallet)
    echo '{{"public":"{TEST_PUB}","private":"{TEST_PRIV}","created":true}}'
    ;;
  status)
    holds=false
    [ -f "$wdir/holds" ] && holds=true
    entered=false
    num=null
    if [ -f "$wdir/entered" ]; then entered=true; num=1; fi
    pub_bal=40000000
    priv_bal=0
    [ -f "$wdir/shielded" ] && priv_bal=25000000
    echo "{{\"public\":\"{TEST_PUB}\",\"private\":\"{TEST_PRIV}\",\"public_balance\":\"$pub_bal\",\"private_balance\":\"$priv_bal\",\"pending_private_native\":\"0\",\"holds_nft\":$holds,\"holding_checked\":true,\"room\":{{\"initialized\":true,\"total\":1,\"cap\":1111,\"first_line\":111,\"full\":false,\"entered\":$entered,\"entry_number\":$num,\"entry_message\":\"\",\"entry_block_time_ms\":0,\"entry_block_id\":0}}}}"
    ;;
  shield)
    touch "$wdir/shielded"
    echo '{{"tx":"{TEST_TX}","block":10,"amount":"25000000","public_fee_paid":"1200000","private_before":"0","private_after":"25000000","dry_run_reserve":"1500000"}}'
    ;;
  claim)
    echo 1 >> "$count_file"
    if [ "$mode" = "not_seen_yet" ]; then
      echo "NOT_SEEN_YET {TEST_TX}: sent, not in a block yet. Do not resend."
      exit 3
    fi
    if [ "$mode" = "closed" ]; then
      echo "FAILED: Claims are closed for this Logos Pioneers collection." >&2
      exit 1
    fi
    if [ "$mode" = "leak_pass" ]; then
      echo "FAILED: password was $LEE_WALLET_PASSWORD" >&2
      exit 1
    fi
    touch "$wdir/holds"
    echo '{{"tx":"{TEST_TX}","block":15,"price":"0","treasury_delta":"0","pay_net_debit":"6340488","refund_pending":"3962805","new_nft_pending":0,"holds_nft":true,"dry_run_fee":"6340488","dry_run_reserve":"10303293"}}'
    ;;
  prove)
    echo '{{"tx":"{TEST_TX}","block":20,"slot":"{TEST_SLOT}","slot_pda":"{TEST_GATE}","actor":"{TEST_PUB}","nonce":0,"not_before":1000,"expires_at":4600000,"pay_net_debit":"6100000","refund_pending":"3900000","dry_run_fee":"6100000","dry_run_reserve":"10000000"}}'
    ;;
  enter)
    touch "$wdir/entered"
    echo '{{"tx":"{TEST_TX}","block":25,"number":1,"actor":"{TEST_PUB}","slot":"{TEST_SLOT}","block_time_ms":2000,"message":"Hello Pioneers","fee_paid":"1448648"}}'
    ;;
  *)
    echo "unknown subcommand: $sub" >&2
    exit 1
    ;;
esac
"#,
        count_file = count_file.display()
    );
    write_exec(&helper, &script);
    if with_r0vm {
        write_exec(&bin.join("r0vm"), "#!/bin/sh\necho 'r0vm 3.1.0'\n");
    }
    helper
}

fn test_cfg(rpc_url: &str, faucet_url: &str) -> NetworkConfig {
    NetworkConfig {
        rpc: rpc_url.to_owned(),
        faucet_url: faucet_url.to_owned(),
        mint_program: TEST_MINT.to_owned(),
        mint_salt: "01".repeat(32),
        mint_staging: TEST_PUB.to_owned(),
        room_program: TEST_ROOM.to_owned(),
        room_state: TEST_ROOM.to_owned(),
        collection: TEST_COL.to_owned(),
        nft_program: TEST_NFT.to_owned(),
        gate: TEST_GATE.to_owned(),
        cli_network: "local".to_owned(),
        ..NetworkConfig::default()
    }
}

fn wait_for_job(core: &mut PioneersCore, id: &str) -> Value {
    for _ in 0..100 {
        let v: Value = serde_json::from_str(&core.job(id)).unwrap();
        if v["state"].as_str() != Some("running") {
            return v;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("job {id} did not finish in time");
}

fn wait_for_sdk_request(core: &mut PioneersCore, caller: &Caller, id: &str) -> Value {
    for _ in 0..100 {
        let v: Value = serde_json::from_str(&core.request_status(caller, id)).unwrap();
        let st = v["value"]["state"].as_str().unwrap_or("");
        if st != "running" {
            return v;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("sdk request {id} did not finish in time");
}

fn wait_for_proof_request(core: &mut PioneersCore, caller: &Caller, id: &str) -> Value {
    for _ in 0..100 {
        let v: Value = serde_json::from_str(&core.membership_proof_status(caller, id)).unwrap();
        let st = v["value"]["state"].as_str().unwrap_or("");
        if st != "running" {
            return v;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("proof request {id} did not finish in time");
}

#[test]
fn first_run_wallet_creation_and_status_json_never_leak_secrets() {
    let dir = temp_dir("first-run");
    let helper = write_fake_helper(&dir, true, "ok");
    let mut core = PioneersCore::with_config(
        dir.clone(),
        test_cfg("http://127.0.0.1:9", ""),
        Some(helper),
    );

    let raw = core.status();
    let st: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(st["ok"], true);
    assert_eq!(st["wallet_ready"], true);
    assert_eq!(st["accounts"]["public"], TEST_PUB);
    assert_eq!(st["accounts"]["private"], TEST_PRIV);
    assert_eq!(st["balances"]["public"], "40000000");
    assert_eq!(st["prover"]["ready"], true);
    assert_eq!(st["prover"]["r0vm_version"], "r0vm 3.1.0");
    assert_eq!(st["faucet_url"], "");

    // Password file exists with 0600 permissions and is NEVER present in status output.
    let pass_path = wallet::password_path(&dir);
    assert!(pass_path.exists());
    let pass = std::fs::read_to_string(&pass_path).unwrap();
    assert_eq!(pass.trim().len(), 64);
    assert!(!raw.contains(pass.trim()));
    assert!(!raw.contains("mnemonic"));
    assert!(!raw.contains("recovery"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&pass_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "wallet.pass must be mode 0600");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn faucet_handles_ok_refused_down_bad_scheme_and_custom_account() {
    let dir = temp_dir("faucet");
    let helper = write_fake_helper(&dir, true, "ok");
    let last_body = Arc::new(Mutex::new(String::new()));
    let last_body_bg = last_body.clone();
    let srv = spawn_http_server(move |path, body| {
        *last_body_bg.lock().unwrap() = body.to_owned();
        if path == "/ok" {
            let parsed: Value = serde_json::from_str(body).unwrap_or_default();
            let acct = parsed["account"].as_str().unwrap_or("");
            (
                200,
                json!({ "account": acct, "amount": "30000000", "tx": TEST_TX }).to_string(),
            )
        } else {
            (
                429,
                json!({ "error": "this account was funded in the last day" }).to_string(),
            )
        }
    });

    let mut core = PioneersCore::with_config(
        dir.clone(),
        test_cfg("http://127.0.0.1:9", &format!("{}/ok", srv.url)),
        Some(helper),
    );

    // 1. OK (default built-in public account)
    let ok: Value = serde_json::from_str(&core.faucet("")).unwrap();
    assert_eq!(ok["ok"], true);
    assert_eq!(ok["account"], TEST_PUB);
    assert_eq!(ok["amount"], "30000000");
    assert_eq!(ok["tx"], TEST_TX);

    // 2. OK with explicit JSON {url, account} (for active Names Wallet account!)
    let ok_other: Value = serde_json::from_str(&core.faucet(
        &json!({ "url": format!("{}/ok", srv.url), "account": format!("Public/{TEST_OTHER_PUB}") })
            .to_string(),
    ))
    .unwrap();
    assert_eq!(ok_other["ok"], true);
    assert_eq!(ok_other["account"], TEST_OTHER_PUB);
    assert!(last_body.lock().unwrap().contains(TEST_OTHER_PUB));

    // 3. Refused (HTTP 429)
    let refused: Value = serde_json::from_str(&core.faucet(&format!("{}/limit", srv.url))).unwrap();
    assert_eq!(refused["ok"], false);
    assert_eq!(refused["refused"], true);
    assert_eq!(refused["status"], 429);
    assert!(refused["error"]
        .as_str()
        .unwrap()
        .contains("funded in the last day"));

    // 4. Down (closed loopback port)
    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let dead_port = closed.local_addr().unwrap().port();
    drop(closed);
    let down: Value =
        serde_json::from_str(&core.faucet(&format!("http://127.0.0.1:{dead_port}/faucet")))
            .unwrap();
    assert_eq!(down["ok"], false);
    assert_eq!(down["unreachable"], true);

    // 5. Bad URL schemes refused
    for bad in [
        "http://example.com/faucet",
        "ftp://127.0.0.1/faucet",
        "file:///etc/passwd",
        "javascript:alert(1)",
    ] {
        assert!(validate_faucet_url(bad).is_err(), "must reject {bad}");
        let res: Value = serde_json::from_str(&core.faucet(bad)).unwrap();
        assert_eq!(res["ok"], false, "faucet must reject {bad}");
    }

    // 6. set_faucet_url normalizes base URL -> /faucet/pioneers, persists, and resets
    let set_ok: Value =
        serde_json::from_str(&core.set_faucet_url("https://lez.itsremi.app")).unwrap();
    assert_eq!(set_ok["ok"], true);
    assert_eq!(set_ok["custom"], true);
    assert_eq!(
        set_ok["faucet_url"],
        "https://lez.itsremi.app/faucet/pioneers"
    );
    let set_bad: Value =
        serde_json::from_str(&core.set_faucet_url("http://evil.example.org/faucet")).unwrap();
    assert_eq!(set_bad["ok"], false);
    let reset: Value = serde_json::from_str(&core.set_faucet_url("")).unwrap();
    assert_eq!(reset["ok"], true);
    assert_eq!(reset["custom"], false);

    // 7. Single-shield plan fits cleanly inside one 25M Pioneers faucet drip
    let shield_25m =
        wallet::plan_shield_amount(25_000_000, 0, 10_500_000, 9_000_000, 2_000_000, 6_000_000)
            .unwrap();
    assert_eq!(shield_25m, 15_500_000);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn read_allowlist_forwards_five_methods_and_refuses_others() {
    let dir = temp_dir("rpc");
    let srv = spawn_http_server(|_path, body| {
        let req: Value = serde_json::from_str(body).unwrap_or_default();
        let method = req["method"].as_str().unwrap_or("");
        (
            200,
            json!({ "jsonrpc": "2.0", "id": 1, "result": { "echo": method } }).to_string(),
        )
    });

    let mut core = PioneersCore::with_config(dir.clone(), test_cfg(&srv.url, ""), None);

    for allowed in [
        "getTransaction",
        "getAccountView",
        "getAccount",
        "getLastBlockId",
        "getBlock",
    ] {
        let res: Value = serde_json::from_str(&core.read(allowed, "[]")).unwrap();
        assert_eq!(res["ok"], true, "method {allowed} must succeed");
        assert_eq!(res["result"]["echo"], allowed);
    }
    let hits_before = srv.hits.load(Ordering::Relaxed);
    for forbidden in [
        "sendTransaction",
        "send_transaction",
        "getAccountBalance",
        "admin_shutdown",
        "",
    ] {
        let res: Value = serde_json::from_str(&core.read(forbidden, "[]")).unwrap();
        assert_eq!(res["ok"], false, "method {forbidden} must be refused");
    }
    assert_eq!(
        srv.hits.load(Ordering::Relaxed),
        hits_before,
        "refused RPC methods must never hit the sequencer"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn job_state_machine_handles_not_seen_yet_without_blind_resend() {
    let dir = temp_dir("nsy");
    let helper = write_fake_helper(&dir, true, "not_seen_yet");
    let landed = Arc::new(AtomicBool::new(false));
    let landed_bg = landed.clone();
    let srv = spawn_http_server(move |_path, body| {
        let req: Value = serde_json::from_str(body).unwrap_or_default();
        if req["method"] == "getTransaction" && landed_bg.load(Ordering::Relaxed) {
            (
                200,
                json!({ "jsonrpc": "2.0", "id": 1, "result": ["AAAA", 77] }).to_string(),
            )
        } else {
            (
                200,
                json!({ "jsonrpc": "2.0", "id": 1, "result": Value::Null }).to_string(),
            )
        }
    });

    let mut core = PioneersCore::with_config(dir.clone(), test_cfg(&srv.url, ""), Some(helper));

    // Start claim -> helper exits 3 (NOT_SEEN_YET)
    let started: Value = serde_json::from_str(&core.start("claim", "{}")).unwrap();
    assert_eq!(started["ok"], true);
    let jid = started["job_id"].as_str().unwrap().to_owned();

    let polled = wait_for_job(&mut core, &jid);
    assert_eq!(polled["state"], "not_seen_yet");
    assert_eq!(polled["tx"], TEST_TX);
    assert!(polled["error"].is_null());

    // Calling start("claim") again MUST reuse the original not_seen_yet job and NEVER re-invoke claim!
    let again: Value = serde_json::from_str(&core.start("claim", "{}")).unwrap();
    assert_eq!(again["ok"], true);
    assert_eq!(again["job_id"], jid);
    assert_eq!(again["reused_not_seen_yet"], true);
    let invocations = std::fs::read_to_string(dir.join("claim-invocations.txt"))
        .unwrap()
        .lines()
        .count();
    assert_eq!(
        invocations, 1,
        "must never blindly resend a not_seen_yet tx"
    );

    // Once the sequencer includes the original tx hash, polling job(id) promotes it to done!
    landed.store(true, Ordering::Relaxed);
    let settled: Value = serde_json::from_str(&core.job(&jid)).unwrap();
    assert_eq!(settled["state"], "done");
    assert_eq!(settled["block"], 77);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn prover_missing_reports_plainly_and_refuses_proving_without_hanging() {
    // Only test when RISC0_DEV_MODE is not set in the outer environment, or verify explicitly.
    if std::env::var("RISC0_DEV_MODE").as_deref() == Ok("1") {
        return;
    }
    let dir = temp_dir("no-prover");
    // Helper present, NO r0vm sibling!
    let helper = write_fake_helper(&dir, false, "ok");
    let mut core = PioneersCore::with_config(
        dir.clone(),
        test_cfg("http://127.0.0.1:9", ""),
        Some(helper),
    );

    let st: Value = serde_json::from_str(&core.status()).unwrap();
    assert_eq!(st["prover"]["ready"], false);
    assert_eq!(st["prover"]["helper_installed"], true);
    assert_eq!(st["prover"]["r0vm_installed"], false);
    assert!(st["prover"]["message"].as_str().unwrap().contains("r0vm"));

    let res: Value = serde_json::from_str(&core.start("claim", "{}")).unwrap();
    assert_eq!(res["ok"], false);
    assert_eq!(res["prover_missing"], true);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn error_output_redacts_password_if_helper_echoes_it() {
    let dir = temp_dir("redact");
    let helper = write_fake_helper(&dir, true, "leak_pass");
    let mut core = PioneersCore::with_config(
        dir.clone(),
        test_cfg("http://127.0.0.1:9", ""),
        Some(helper),
    );
    let _ = core.status();
    let pass = std::fs::read_to_string(wallet::password_path(&dir))
        .unwrap()
        .trim()
        .to_owned();
    let started: Value = serde_json::from_str(&core.start("claim", "{}")).unwrap();
    let jid = started["job_id"].as_str().unwrap();
    let done = wait_for_job(&mut core, jid);
    assert_eq!(done["state"], "failed");
    assert!(!done.to_string().contains(&pass));
    assert!(done["error"].as_str().unwrap().contains("[redacted]"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sdk_full_flow_caller_isolation_and_standalone_membership_proof() {
    let dir = temp_dir("sdk");
    let helper = write_fake_helper(&dir, true, "ok");
    let mut core = PioneersCore::with_config(
        dir.clone(),
        test_cfg("http://127.0.0.1:9", ""),
        Some(helper),
    );

    let owner = Caller::App(OWNER_APP.to_owned());
    let stranger = Caller::App("other_app".to_owned());

    // 1. get_config advertises Names Wallet SDK 1.1
    let cfg: Value = serde_json::from_str(&core.get_config()).unwrap();
    assert_eq!(cfg["success"], true);
    assert_eq!(cfg["value"]["wallet_sdk"]["name"], "names-wallet");
    assert_eq!(cfg["value"]["wallet_sdk"]["version"], "1.1");
    assert_eq!(cfg["value"]["wallet_sdk"]["app"], OWNER_APP);

    // 2. Non-owner cannot view or approve pending requests
    let denied: Value = serde_json::from_str(&core.pending_requests(&stranger)).unwrap();
    assert_eq!(denied["success"], false);

    // 3. Standalone membership proof requires ZERO account access!
    let proof_req_json = json!({
        "program": TEST_NFT,
        "collection": TEST_COL,
        "purpose": "Enter Logos Pioneers room",
        "onchain": {
            "consumer": TEST_ROOM,
            "actor": TEST_PUB,
            "submission_id": "a3b5bd391edabe0df1106a66dcdf16fac02f7e5c59e32c6405b4509239746daa"
        },
        "ttl": 3600000
    })
    .to_string();
    let pre_proof: Value =
        serde_json::from_str(&core.request_membership_proof(&stranger, &proof_req_json)).unwrap();
    assert_eq!(pre_proof["success"], true);
    let stranger_proof_id = pre_proof["value"]["request"].as_str().unwrap().to_owned();
    assert_eq!(pre_proof["value"]["status"]["state"], "awaiting-approval");
    // Cancel stranger's proof; owner cannot read stranger's status as if owner created it
    let cancelled: Value =
        serde_json::from_str(&core.cancel_membership_proof(&stranger, &stranger_proof_id)).unwrap();
    assert_eq!(cancelled["success"], true);
    assert_eq!(cancelled["value"]["state"], "cancelled");

    // 4. Owner app connects via SDK request_access -> approve_request -> granted_accounts + balances
    let acc_req: Value =
        serde_json::from_str(&core.request_access(&owner, "Claim and enter Logos Pioneers"))
            .unwrap();
    assert_eq!(acc_req["success"], true);
    assert_eq!(acc_req["value"]["state"], "pending");
    let acc_req_id = acc_req["value"]["request"].as_str().unwrap().to_owned();

    // Stranger cannot read owner's request
    let snoop: Value = serde_json::from_str(&core.request_status(&stranger, &acc_req_id)).unwrap();
    assert_eq!(snoop["success"], false);

    let approved: Value =
        serde_json::from_str(&core.approve_request(&owner, &acc_req_id, "")).unwrap();
    assert_eq!(approved["success"], true);
    assert_eq!(approved["value"]["state"], "approved");

    let granted: Value = serde_json::from_str(&core.granted_accounts(&owner)).unwrap();
    assert_eq!(granted["value"]["connected"], true);
    assert_eq!(granted["value"]["accounts"].as_array().unwrap().len(), 2);

    let bals: Value = serde_json::from_str(&core.account_balances(&owner)).unwrap();
    assert_eq!(bals["success"], true);
    assert_eq!(bals["value"][0]["balance"], "40000000");

    // 5. Claim via SDK propose_private_call -> approve_request -> done
    let priv_call = json!({
        "programs": [TEST_MINT, TEST_NFT, TEST_ROOM],
        "action": "pioneers_claim"
    })
    .to_string();
    let claim_req: Value = serde_json::from_str(&core.propose_private_call(
        &owner,
        &format!("Private/{TEST_PRIV}"),
        &priv_call,
        "Claim a free Logos Pioneers NFT",
    ))
    .unwrap();
    assert_eq!(claim_req["success"], true);
    let claim_id = claim_req["value"]["request"].as_str().unwrap().to_owned();
    let _ = core.approve_request(&owner, &claim_id, "");
    let claim_done = wait_for_sdk_request(&mut core, &owner, &claim_id);
    assert_eq!(claim_done["value"]["state"], "done");
    assert_eq!(claim_done["value"]["tx"], TEST_TX);

    // 6. LP-0001 NFT list returns opaque Private/~handle (never raw private ID)
    let nft_req: Value =
        serde_json::from_str(&core.request_nft_access(&owner, "Check Logos Pioneers NFT")).unwrap();
    let nft_req_id = nft_req["value"]["request"].as_str().unwrap().to_owned();
    let _ = core.approve_request(&owner, &nft_req_id, "");
    let nfts: Value = serde_json::from_str(&core.granted_nfts(&owner)).unwrap();
    assert_eq!(nfts["success"], true);
    assert!(!nfts.to_string().contains(TEST_PRIV));
    assert!(nfts["value"]["nfts"][0]["account"]
        .as_str()
        .unwrap()
        .starts_with("Private/~"));
    let mem: Value =
        serde_json::from_str(&core.nft_membership(&owner, TEST_NFT, TEST_COL)).unwrap();
    assert_eq!(mem["value"]["member"], true);
    assert_eq!(mem["value"]["count"], 1);

    // 7. Separate membership proof request -> approve -> ready with slot (no accounts/balances!)
    let proof_req: Value =
        serde_json::from_str(&core.request_membership_proof(&owner, &proof_req_json)).unwrap();
    let proof_id = proof_req["value"]["request"].as_str().unwrap().to_owned();
    let _ = core.approve_request(&owner, &proof_id, "");
    let proof_done = wait_for_proof_request(&mut core, &owner, &proof_id);
    assert_eq!(proof_done["value"]["state"], "done");
    assert_eq!(proof_done["value"]["status"]["state"], "ready");
    assert_eq!(proof_done["value"]["status"]["proof"]["slot"], TEST_SLOT);
    assert!(!proof_done.to_string().contains(TEST_PRIV));

    // 8. Room entry via SDK propose_call (Borsh RoomMessage::Act hex) -> approve -> #1
    let mut act_bytes = vec![0u8];
    act_bytes.extend_from_slice(&hex::decode(TEST_SLOT).unwrap());
    let msg = "Hello Pioneers";
    act_bytes.extend_from_slice(&(msg.len() as u32).to_le_bytes());
    act_bytes.extend_from_slice(msg.as_bytes());
    let act_hex = hex::encode(act_bytes);

    let enter_req: Value = serde_json::from_str(&core.propose_call(
        &owner,
        TEST_ROOM,
        "[]",
        &act_hex,
        "Enter the Logos Pioneers room",
    ))
    .unwrap();
    assert_eq!(enter_req["success"], true);
    let enter_id = enter_req["value"]["request"].as_str().unwrap().to_owned();
    let _ = core.approve_request(&owner, &enter_id, "");
    let enter_done = wait_for_sdk_request(&mut core, &owner, &enter_id);
    assert_eq!(enter_done["value"]["state"], "done");
    assert_eq!(enter_done["value"]["result"]["number"], 1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn empty_note_room_act_decodes_and_validates() {
    let mut act_bytes = vec![0u8];
    act_bytes.extend_from_slice(&hex::decode(TEST_SLOT).unwrap());
    act_bytes.extend_from_slice(&0u32.to_le_bytes());
    let (slot, msg) = wallet::decode_room_act_hex(&hex::encode(act_bytes)).unwrap();
    assert_eq!(slot, TEST_SLOT);
    assert_eq!(msg, "");

    assert!(wallet::validate_room_message("").is_ok());
    assert!(wallet::validate_room_message(&"a".repeat(140)).is_ok());
    assert!(wallet::validate_room_message(&"a".repeat(141)).is_err());
    assert!(wallet::validate_room_message("bad\nline").is_err());
}

#[test]
fn lns_reverse_lookup_confirms_holder_and_profile_rejects_spoof_expired_and_private() {
    use aes_gcm::{
        aead::{Aead, KeyInit, Payload},
        Aes256Gcm, Nonce,
    };

    lns::clear_reverse_cache_for_test();

    let registry: [u8; 32] = [0x42; 32];
    let registry_b58 = lns::account_text(&registry);

    let alice_acct: [u8; 32] = [0xA1; 32];
    let bob_acct: [u8; 32] = [0xB2; 32];
    let spoof_acct: [u8; 32] = [0xC3; 32];
    let expired_acct: [u8; 32] = [0xD4; 32];

    let encode_primary = |name: &str| -> Vec<u8> {
        let mut out = vec![8u8];
        out.extend_from_slice(&(name.len() as u32).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out
    };

    // 1. "alice" held directly via owner_tag on v8 permanent record.
    let alice_derived = lns::derive("alice");
    let alice_slot = lns::slot_id("alice", &alice_derived.id);
    let alice_rec_addr = lns::record_address(&registry, &alice_slot);
    let mut alice_rec = vec![8u8];
    alice_rec.extend_from_slice(&lns::owner_tag(&alice_slot, &alice_acct));
    alice_rec.extend_from_slice(&u64::MAX.to_le_bytes()); // NEVER expires
    alice_rec.extend_from_slice(&0u32.to_le_bytes()); // empty sealed profile
    alice_rec.push(0u8); // claimed=false
    alice_rec.push(0u8); // tier 0
    alice_rec.extend_from_slice(&[0u8; 32]); // generation

    // 2. "bob" held by someone else, but sealed profile publishes bob_acct.
    let bob_derived = lns::derive("bob");
    let bob_slot = lns::slot_id("bob", &bob_derived.id);
    let bob_rec_addr = lns::record_address(&registry, &bob_slot);
    let mut plain = Vec::new();
    plain.extend_from_slice(&(3u32).to_le_bytes());
    plain.extend_from_slice(b"bob");
    plain.push(1u8); // Some(account)
    plain.extend_from_slice(&bob_acct);
    plain.push(0u8); // None npk
    plain.extend_from_slice(&0u32.to_le_bytes()); // empty vpk
    plain.extend_from_slice(&0u32.to_le_bytes()); // 0 texts
    plain.resize(256, 0);
    let nonce = [7u8; 12];
    let ct = Aes256Gcm::new_from_slice(&bob_derived.key)
        .unwrap()
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: &plain,
                aad: b"logos-names/v5/record",
            },
        )
        .unwrap();
    let sealed_bob = [nonce.as_slice(), &ct].concat();
    let mut bob_rec = vec![8u8];
    bob_rec.extend_from_slice(&[0xEE; 32]); // different owner_tag
    bob_rec.extend_from_slice(&u64::MAX.to_le_bytes());
    bob_rec.extend_from_slice(&(sealed_bob.len() as u32).to_le_bytes());
    bob_rec.extend_from_slice(&sealed_bob);
    bob_rec.push(0u8);
    bob_rec.push(0u8);
    bob_rec.extend_from_slice(&[0u8; 32]);

    // 3. "oldname" expired long ago (past 30-day grace).
    let old_derived = lns::derive("oldname");
    let old_slot = lns::slot_id("oldname", &old_derived.id);
    let old_rec_addr = lns::record_address(&registry, &old_slot);
    let mut old_rec = vec![8u8];
    old_rec.extend_from_slice(&lns::owner_tag(&old_slot, &expired_acct));
    old_rec.extend_from_slice(&1_000u64.to_le_bytes()); // expired in 1970
    old_rec.extend_from_slice(&0u32.to_le_bytes());
    old_rec.push(0u8);
    old_rec.push(1u8);
    old_rec.extend_from_slice(&[0u8; 32]);

    let mut states: std::collections::HashMap<String, Vec<u8>> = std::collections::HashMap::new();
    states.insert(lns::account_text(&alice_acct), encode_primary("alice"));
    states.insert(lns::account_text(&alice_rec_addr), alice_rec);
    states.insert(lns::account_text(&bob_acct), encode_primary("bob"));
    states.insert(lns::account_text(&bob_rec_addr), bob_rec);
    states.insert(lns::account_text(&spoof_acct), encode_primary("alice"));
    states.insert(lns::account_text(&expired_acct), encode_primary("oldname"));
    states.insert(lns::account_text(&old_rec_addr), old_rec);

    let reg_srv = registry_b58.clone();

    let server = spawn_http_server(move |_path, body| {
        let req: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        let acct = req["params"][0]["account_id"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let prog = req["params"][0]["program_account_id"]
            .as_str()
            .unwrap_or_default();
        if prog == reg_srv {
            if let Some(bytes) = states.get(&acct) {
                let mut map = serde_json::Map::new();
                map.insert(reg_srv.clone(), json!(bytes));
                return (
                    200,
                    json!({
                        "jsonrpc": "2.0",
                        "id": 1,
                        "result": { "data": { "actor_states": map } }
                    })
                    .to_string(),
                );
            }
        }
        (
            200,
            json!({ "jsonrpc": "2.0", "id": 1, "result": null }).to_string(),
        )
    });

    let dir = temp_dir("lns-reverse");
    let mut cfg = test_cfg(&server.url, "");
    cfg.lns_registry = registry_b58;
    let mut core = PioneersCore::with_config(dir.clone(), cfg, None);

    // Holder-confirmed reverse lookup.
    let r_alice: Value =
        serde_json::from_str(&core.reverse(&format!("Public/{}", lns::account_text(&alice_acct))))
            .unwrap();
    assert_eq!(r_alice["success"], true);
    assert_eq!(r_alice["value"]["name"], "alice");
    assert_eq!(r_alice["value"]["display"], "alice");
    let hits_after_alice = server.hits.load(Ordering::Relaxed);
    assert_eq!(hits_after_alice, 2);

    // Session cache hit: zero extra RPC calls.
    let r_alice_cached: Value =
        serde_json::from_str(&core.reverse(&lns::account_text(&alice_acct))).unwrap();
    assert_eq!(r_alice_cached["value"]["name"], "alice");
    assert_eq!(server.hits.load(Ordering::Relaxed), hits_after_alice);

    // Profile-confirmed reverse lookup (different owner_tag, sealed profile publishes account).
    let r_bob: Value = serde_json::from_str(&core.reverse(&lns::account_text(&bob_acct))).unwrap();
    assert_eq!(r_bob["success"], true);
    assert_eq!(r_bob["value"]["name"], "bob");

    // Spoofed reverse claim rejected -> value: null.
    let r_spoof: Value =
        serde_json::from_str(&core.reverse(&lns::account_text(&spoof_acct))).unwrap();
    assert_eq!(r_spoof["success"], true);
    assert!(r_spoof["value"].is_null());

    // Expired past grace rejected -> value: null.
    let r_old: Value =
        serde_json::from_str(&core.reverse(&lns::account_text(&expired_acct))).unwrap();
    assert_eq!(r_old["success"], true);
    assert!(r_old["value"].is_null());

    // Private account refused WITHOUT making any RPC call.
    let hits_before_priv = server.hits.load(Ordering::Relaxed);
    let r_priv: Value =
        serde_json::from_str(&core.reverse(&format!("Private/{TEST_PRIV}"))).unwrap();
    assert_eq!(r_priv["success"], false);
    assert_eq!(server.hits.load(Ordering::Relaxed), hits_before_priv);

    let _ = std::fs::remove_dir_all(&dir);
}
