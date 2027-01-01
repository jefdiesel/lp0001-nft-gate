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

pub(crate) struct FakeServer {
    pub(crate) url: String,
    stop: Arc<AtomicBool>,
    hits: Arc<AtomicUsize>,
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(self.url.trim_start_matches("http://"));
    }
}

pub(crate) fn spawn_http_server<F>(handler: F) -> FakeServer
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
    let overlap_file = dir.join("helper-overlap.txt");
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
# Two helper runs on one wallet at once would race on its storage: record any overlap.
if [ -n "$wdir" ]; then
  if ! mkdir "$wdir/.helper-running" 2>/dev/null; then echo "$sub" >> "{overlap_file}"; fi
  trap 'rmdir "$wdir/.helper-running" 2>/dev/null || true' EXIT
fi
# "slow": the status read syncs for 2 s (a day of blocks), transactions take 0.5 s.
if [ "$mode" = "slow" ]; then
  case "$sub" in status) sleep 2 ;; shield|claim|prove|enter) sleep 0.5 ;; esac
fi
touch "${{wdir:-/tmp}}/storage.json"
case "$sub" in
  ensure-wallet)
    echo '{{"public":"{TEST_PUB}","private":"{TEST_PRIV}","created":true}}'
    ;;
  status)
    if [ "$mode" = "offline" ]; then
      echo "FAILED: Could not reach the network to check your account." >&2
      exit 1
    fi
    holds=false
    [ -f "$wdir/holds" ] && holds=true
    entered=false
    num=null
    if [ -f "$wdir/entered" ]; then entered=true; num=1; fi
    full=false
    [ -f "$wdir/full" ] && full=true
    pub_bal=40000000
    priv_bal=0
    [ -f "$wdir/shielded" ] && priv_bal=25000000
    echo "{{\"public\":\"{TEST_PUB}\",\"private\":\"{TEST_PRIV}\",\"public_balance\":\"$pub_bal\",\"private_balance\":\"$priv_bal\",\"pending_private_native\":\"0\",\"holds_nft\":$holds,\"holding_checked\":true,\"room\":{{\"initialized\":true,\"total\":1,\"cap\":1111,\"first_line\":111,\"full\":$full,\"entered\":$entered,\"entry_number\":$num,\"entry_message\":\"\",\"entry_block_time_ms\":0,\"entry_block_id\":0}}}}"
    ;;
  shield)
    if [ "$mode" = "shield_not_seen" ]; then
      echo "NOT_SEEN_YET {TEST_TX}: sent, not in a block yet. Do not resend."
      exit 3
    fi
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
    # An app's off-chain proof (helper 0.4.0): records its arguments, one per line, and binds
    # the pass to what the test wrote in offchain-binding.
    case " $* " in *" --offchain "*)
      printf '%s\n' "$@" > "$wdir/offchain-args"
      if [ -f "$wdir/offchain-fail" ]; then cat "$wdir/offchain-fail" >&2; exit 1; fi
      b=$(cat "$wdir/offchain-binding" 2>/dev/null || echo 00)
      # Helper 0.4.0: the proof's slot, window and binding, then the send mark, on stderr just
      # before it is sent; "prove-waits" keeps it at work after that (its block, the wallet).
      # "prove-no-mark": a helper from before the SENDING_PROOF line.
      echo "SENDS_MARKED 1" >&2
      [ -f "$wdir/prove-no-mark" ] || echo "SENDING_PROOF {{\"slot\":\"{TEST_SLOT}\",\"slot_pda\":\"{TEST_GATE}\",\"not_before\":1200000,\"expires_at\":4800000,\"binding\":\"$b\"}}" >&2
      echo "SENDING_TX {TEST_TX}" >&2
      while [ -f "$wdir/prove-waits" ]; do sleep 0.05; done
      echo "{{\"tx\":\"{TEST_TX}\",\"block\":30,\"slot\":\"{TEST_SLOT}\",\"slot_pda\":\"{TEST_GATE}\",\"binding\":\"$b\",\"caller_identity\":\"x\",\"not_before\":1200000,\"expires_at\":4800000,\"pay_net_debit\":\"4600000\",\"refund_pending\":\"0\",\"dry_run_fee\":\"4600000\",\"dry_run_reserve\":\"9000000\"}}"
      exit 0
      ;;
    esac
    if [ "$mode" = "prove_not_seen" ] || [ -f "$wdir/sent-proof" ]; then
      echo "NOT_SEEN_YET {TEST_TX}: sent, not in a block yet. Do not resend."
      if [ -f "$wdir/sent-proof" ]; then cat "$wdir/sent-proof"; fi
      exit 3
    fi
    echo '{{"tx":"{TEST_TX}","block":20,"slot":"{TEST_SLOT}","slot_pda":"{TEST_GATE}","actor":"{TEST_PUB}","nonce":0,"not_before":1000,"expires_at":4600000,"pay_net_debit":"6100000","refund_pending":"3900000","dry_run_fee":"6100000","dry_run_reserve":"10000000"}}'
    ;;
  enter)
    echo "SENDS_MARKED 1" >&2
    echo "SENDING_TX {TEST_TX}" >&2
    if [ -f "$wdir/enter-refused" ]; then echo "SEND_REFUSED {TEST_TX}" >&2; echo "Failed to get data from sequencer" >&2; exit 1; fi
    if [ -f "$wdir/enter-lost" ]; then echo "Failed to get data from sequencer" >&2; exit 1; fi
    if [ -f "$wdir/enter-waits" ]; then sleep 3; fi
    touch "$wdir/entered"
    echo '{{"tx":"{TEST_TX}","block":25,"number":1,"actor":"{TEST_PUB}","slot":"{TEST_SLOT}","block_time_ms":2000,"message":"Hello Pioneers","fee_paid":"1448648"}}'
    ;;
  *)
    echo "unknown subcommand: $sub" >&2
    exit 1
    ;;
esac
"#,
        count_file = count_file.display(),
        overlap_file = overlap_file.display()
    );
    write_exec(&helper, &script);
    if with_r0vm {
        write_exec(&bin.join("r0vm"), "#!/bin/sh\necho 'r0vm 3.1.0'\n");
    }
    helper
}

pub(crate) fn test_cfg(rpc_url: &str, faucet_url: &str) -> NetworkConfig {
    NetworkConfig {
        rpc: rpc_url.to_owned(),
        faucet_url: faucet_url.to_owned(),
        mint_program: TEST_MINT.to_owned(),
        // Tests start with mint v2 unset (0.6.3 behaviour) and set it where they need it.
        mint_program_v2: String::new(),
        // Mint v3 likewise (0.7.2 Finisher collections).
        mint_program_v3: String::new(),
        // Mint v4 likewise (0.8.1 Completion collections).
        mint_program_v4: String::new(),
        mint_program_v5: String::new(),
        mint_program_v6: String::new(),
        mint_salt: "01".repeat(32),
        mint_staging: TEST_PUB.to_owned(),
        room_program: TEST_ROOM.to_owned(),
        room_state: TEST_ROOM.to_owned(),
        collection: TEST_COL.to_owned(),
        nft_program: TEST_NFT.to_owned(),
        gate: TEST_GATE.to_owned(),
        cli_network: "local".to_owned(),
        // Never the real $HOME: no shared or Names Wallet r0vm leaks into tests.
        prover_home: std::env::temp_dir()
            .join(format!("pioneers-core-test-no-home-{}", std::process::id()))
            .display()
            .to_string(),
        ..NetworkConfig::default()
    }
}

fn wait_for_job(core: &mut PioneersCore, id: &str) -> Value {
    // 5 s: the suite runs fake helpers in parallel, and a loaded build box needed more than 2.5.
    for _ in 0..200 {
        let v: Value = serde_json::from_str(&core.job(id)).unwrap();
        if v["state"].as_str() != Some("running") {
            return v;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("job {id} did not finish in time");
}

/// Calls `status` (which answers at once) until its background sync has read the wallet after
/// its last transaction.
fn status_synced(core: &mut PioneersCore) -> Value {
    for _ in 0..400 {
        let v: Value = serde_json::from_str(&core.status()).unwrap();
        if v["wallet_ready"] == true && v["sync"]["fresh"] == true && v["sync"]["running"] == false
        {
            return v;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("status did not sync in time");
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

    let st = status_synced(&mut core);
    let raw = st.to_string();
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
        serde_json::from_str(&core.set_faucet_url(&Caller::Host, "https://lez.itsremi.app"))
            .unwrap();
    assert_eq!(set_ok["ok"], true);
    assert_eq!(set_ok["custom"], true);
    assert_eq!(
        set_ok["faucet_url"],
        "https://lez.itsremi.app/faucet/pioneers"
    );
    let set_bad: Value =
        serde_json::from_str(&core.set_faucet_url(&Caller::Host, "http://evil.example.org/faucet"))
            .unwrap();
    assert_eq!(set_bad["ok"], false);
    let reset: Value = serde_json::from_str(&core.set_faucet_url(&Caller::Host, "")).unwrap();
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
    let started: Value = serde_json::from_str(&core.start(&Caller::Host, "claim", "{}")).unwrap();
    assert_eq!(started["ok"], true);
    let jid = started["job_id"].as_str().unwrap().to_owned();

    let polled = wait_for_job(&mut core, &jid);
    assert_eq!(polled["state"], "not_seen_yet");
    assert_eq!(polled["tx"], TEST_TX);
    assert!(polled["error"].is_null());

    // Calling start("claim") again MUST reuse the original not_seen_yet job and NEVER re-invoke claim!
    let again: Value = serde_json::from_str(&core.start(&Caller::Host, "claim", "{}")).unwrap();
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

    let st = status_synced(&mut core);
    assert_eq!(st["prover"]["ready"], false);
    assert_eq!(st["prover"]["helper_installed"], true);
    assert_eq!(st["prover"]["r0vm_installed"], false);
    assert!(st["prover"]["message"].as_str().unwrap().contains("r0vm"));

    let res: Value = serde_json::from_str(&core.start(&Caller::Host, "claim", "{}")).unwrap();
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
    let _ = status_synced(&mut core);
    let pass = std::fs::read_to_string(wallet::password_path(&dir))
        .unwrap()
        .trim()
        .to_owned();
    let started: Value = serde_json::from_str(&core.start(&Caller::Host, "claim", "{}")).unwrap();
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

    let _ = status_synced(&mut core);
    let bals: Value = serde_json::from_str(&core.account_balances(&owner)).unwrap();
    assert_eq!(bals["success"], true);
    assert_eq!(bals["value"][0]["balance"], "40000000");
    assert_eq!(bals["value"][0]["updating"], false);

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
    // The claim made the cached status stale: "not held" is not an answer until it syncs again.
    let stale: Value = serde_json::from_str(&core.granted_nfts(&owner)).unwrap();
    assert!(stale["success"] == true || stale["busy"] == true, "{stale}");
    let _ = status_synced(&mut core);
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

    // 8. Room entry via SDK propose_call (Borsh RoomMessage::Act v3 hex) -> approve -> #1
    let mut act_bytes = vec![0u8];
    act_bytes.extend_from_slice(&hex::decode(TEST_SLOT).unwrap());
    let msg = "Hello Pioneers";
    act_bytes.extend_from_slice(&(msg.len() as u32).to_le_bytes());
    act_bytes.extend_from_slice(msg.as_bytes());
    let uname = "alice";
    act_bytes.extend_from_slice(&(uname.len() as u32).to_le_bytes());
    act_bytes.extend_from_slice(uname.as_bytes());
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
    // Verify approval sheet shows "Username: alice".
    let pending: Value = serde_json::from_str(&core.pending_requests(&owner)).unwrap();
    let call_sheet = pending["value"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == enter_id)
        .unwrap()["sheet"]
        .clone();
    assert_eq!(call_sheet["username"], "alice");
    assert!(call_sheet["what_becomes_public"]
        .as_array()
        .unwrap()
        .iter()
        .any(|line| line.as_str() == Some("Username: alice")));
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
    act_bytes.extend_from_slice(&0u32.to_le_bytes());
    let (slot, msg, user) = wallet::decode_room_act_hex(&hex::encode(act_bytes)).unwrap();
    assert_eq!(slot, TEST_SLOT);
    assert_eq!(msg, "");
    assert_eq!(user, "");

    // Valid username in Act v3.
    let mut act_with_user = vec![0u8];
    act_with_user.extend_from_slice(&hex::decode(TEST_SLOT).unwrap());
    act_with_user.extend_from_slice(&0u32.to_le_bytes());
    act_with_user.extend_from_slice(&5u32.to_le_bytes());
    act_with_user.extend_from_slice(b"alice");
    let (_, _, user2) = wallet::decode_room_act_hex(&hex::encode(act_with_user)).unwrap();
    assert_eq!(user2, "alice");

    // Uppercase username in raw Act wire payload is refused.
    let mut act_bad_user = vec![0u8];
    act_bad_user.extend_from_slice(&hex::decode(TEST_SLOT).unwrap());
    act_bad_user.extend_from_slice(&0u32.to_le_bytes());
    act_bad_user.extend_from_slice(&5u32.to_le_bytes());
    act_bad_user.extend_from_slice(b"Alice");
    assert!(wallet::decode_room_act_hex(&hex::encode(act_bad_user)).is_err());

    assert!(wallet::validate_room_message("").is_ok());
    assert!(wallet::validate_room_message(&"a".repeat(140)).is_ok());
    assert!(wallet::validate_room_message(&"a".repeat(141)).is_err());
    assert!(wallet::validate_room_message("bad\nline").is_err());

    assert!(wallet::validate_room_username("").is_ok());
    assert!(wallet::validate_room_username("alice-1").is_ok());
    assert!(wallet::validate_room_username("Alice").is_err());
    assert!(wallet::validate_room_username("-alice").is_err());
    assert!(wallet::validate_room_username("alice-").is_err());
    assert!(wallet::validate_room_username("a--b").is_err());
    assert!(wallet::validate_room_username(&"a".repeat(33)).is_err());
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

fn build_synthetic_public_tx(program_b58: &str, message: &[u8]) -> (String, String) {
    use base64::Engine as _;
    use sha2::{Digest as _, Sha256};

    let prog_bytes = bs58::decode(program_b58).into_vec().unwrap();
    assert_eq!(prog_bytes.len(), 32);

    let mut tx = Vec::new();
    tx.push(0u8); // LeeTransaction::Public
    tx.extend_from_slice(&0u32.to_le_bytes()); // actors
    tx.extend_from_slice(&0u32.to_le_bytes()); // authorized_accounts
    tx.extend_from_slice(&0u32.to_le_bytes()); // promotions
    tx.extend_from_slice(&0u32.to_le_bytes()); // private_signers
    tx.extend_from_slice(&[0u8; 32]); // root.to.account_id
    tx.extend_from_slice(&prog_bytes); // root.to.program_account_id
    tx.extend_from_slice(&(message.len() as u32).to_le_bytes());
    tx.extend_from_slice(message);

    let hash: [u8; 32] = Sha256::digest(&tx[1..]).into();
    let b64 = base64::engine::general_purpose::STANDARD.encode(&tx);
    (hex::encode(hash), b64)
}

fn build_synthetic_piece_msg(root: &[u8; 32], index: u32, total: u32, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(0u8); // Piece tag
    out.extend_from_slice(root);
    out.extend_from_slice(&index.to_le_bytes());
    out.extend_from_slice(&total.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    out
}

#[allow(clippy::too_many_arguments)]
fn build_synthetic_v2_manifest_msg(
    root: &[u8; 32],
    total_size: u64,
    piece_size: u32,
    total: u32,
    file_sha256: &[u8; 32],
    filename: &str,
    mime: &str,
    piece_txs: &[[u8; 32]],
    encoding: u8,
    original_size: u64,
) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(1u8); // Manifest tag
    out.push(2u8); // version 2
    out.extend_from_slice(root);
    out.extend_from_slice(&total_size.to_le_bytes());
    out.extend_from_slice(&piece_size.to_le_bytes());
    out.extend_from_slice(&total.to_le_bytes());
    out.extend_from_slice(file_sha256);
    out.extend_from_slice(&(filename.len() as u32).to_le_bytes());
    out.extend_from_slice(filename.as_bytes());
    out.extend_from_slice(&(mime.len() as u32).to_le_bytes());
    out.extend_from_slice(mime.as_bytes());
    out.extend_from_slice(&(piece_txs.len() as u32).to_le_bytes());
    for h in piece_txs {
        out.extend_from_slice(h);
    }
    out.push(encoding);
    out.extend_from_slice(&original_size.to_le_bytes());
    out
}

fn synthetic_leaf_hash(index: u32, data: &[u8]) -> [u8; 32] {
    use sha2::{Digest as _, Sha256};
    let mut h = Sha256::new();
    h.update(b"lez-chunk/leaf/v1");
    h.update(index.to_le_bytes());
    h.update(data);
    h.finalize().into()
}

fn encode_tiny_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(rgba)
        .unwrap();
    bytes
}

fn encode_nft_definition(name: &str, uri: &str) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(0u8); // State::Definition
    out.extend_from_slice(&(name.len() as u32).to_le_bytes());
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(&11112u128.to_le_bytes());
    out.push(0u8); // Simple
    out.extend_from_slice(&(uri.len() as u32).to_le_bytes());
    out.extend_from_slice(uri.as_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // creators
    out
}

#[test]
fn art_pixels_loads_real_fixtures_scales_and_caches() {
    use base64::Engine as _;

    let fixtures_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("..")
        .join("test")
        .join("fixtures");
    let manifest_fx: Value = serde_json::from_str(
        &std::fs::read_to_string(fixtures_dir.join("v2-zstd-manifest.json")).unwrap(),
    )
    .unwrap();
    let piece_fx: Value = serde_json::from_str(
        &std::fs::read_to_string(fixtures_dir.join("v2-zstd-piece-0.json")).unwrap(),
    )
    .unwrap();

    let manifest_hash = manifest_fx["hash"].as_str().unwrap().to_owned();
    let manifest_res = manifest_fx["result"].clone();
    let piece_hash = piece_fx["hash"].as_str().unwrap().to_owned();
    let piece_res = piece_fx["result"].clone();

    let real_cid = "cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw";
    let def_bytes = encode_nft_definition("Logos Pioneers", real_cid);

    let server = spawn_http_server(move |_path, body| {
        let req: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        let method = req["method"].as_str().unwrap_or("");
        if method == "getAccountView" {
            let mut map = serde_json::Map::new();
            map.insert(TEST_NFT.to_owned(), json!(def_bytes));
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
        if method == "getTransaction" {
            let h = req["params"][0].as_str().unwrap_or("");
            let res = if h == manifest_hash {
                manifest_res.clone()
            } else if h == piece_hash {
                piece_res.clone()
            } else {
                Value::Null
            };
            return (
                200,
                json!({ "jsonrpc": "2.0", "id": 1, "result": res }).to_string(),
            );
        }
        (
            200,
            json!({ "jsonrpc": "2.0", "id": 1, "result": null }).to_string(),
        )
    });

    let dir = temp_dir("art-real-fixture");
    let cfg = test_cfg(&server.url, "");
    let mut core = PioneersCore::with_config(dir.clone(), cfg, None);

    // 1. First load at side=240: reads definition + manifest + piece (3 RPC calls).
    let r240: Value = serde_json::from_str(&core.art_pixels("240")).unwrap();
    assert_eq!(r240["success"], true, "unexpected error: {r240}");
    assert!(r240["error"].is_null());
    let val = &r240["value"];
    assert_eq!(val["width"], 240);
    assert_eq!(val["height"], 240);
    assert_eq!(val["mime"], "image/png");
    assert_eq!(val["source"], "chain");
    assert_eq!(
        val["sha256"],
        "2e0db54149523ab75e4cd3f55d0a5fc8420e6934c5e6a250c856ef77c6b5b836"
    );
    let rgba = base64::engine::general_purpose::STANDARD
        .decode(val["rgba_b64"].as_str().unwrap())
        .unwrap();
    assert_eq!(rgba.len(), 240 * 240 * 4);
    assert!(rgba.iter().any(|&b| b != 0), "pixels must be non-empty");
    let unique_colors: std::collections::HashSet<&[u8]> = rgba.chunks_exact(4).collect();
    assert!(
        unique_colors.len() >= 10,
        "real art should have multiple colours, got {}",
        unique_colors.len()
    );
    assert!(rgba.chunks_exact(4).all(|px| px[3] == 255));
    let hits_after_first = server.hits.load(Ordering::Relaxed);
    assert_eq!(hits_after_first, 3);

    // 2. Repeat call at same side hits session cache: zero extra RPC calls.
    let r240_again: Value = serde_json::from_str(&core.art_pixels("240")).unwrap();
    assert_eq!(r240_again["success"], true);
    assert_eq!(r240_again["value"]["rgba_b64"], val["rgba_b64"]);
    assert_eq!(server.hits.load(Ordering::Relaxed), hits_after_first);

    // 3. Default side ("") and clamped side ("999") both return 480x480 from cached verified art (0 RPC).
    let r_default: Value = serde_json::from_str(&core.art_pixels("")).unwrap();
    assert_eq!(r_default["success"], true);
    assert_eq!(r_default["value"]["width"], 480);
    assert_eq!(r_default["value"]["height"], 480);
    let rgba480 = base64::engine::general_purpose::STANDARD
        .decode(r_default["value"]["rgba_b64"].as_str().unwrap())
        .unwrap();
    assert_eq!(rgba480.len(), 480 * 480 * 4);
    assert_eq!(server.hits.load(Ordering::Relaxed), hits_after_first);

    let r_clamped: Value = serde_json::from_str(&core.art_pixels("999")).unwrap();
    assert_eq!(r_clamped["success"], true);
    assert_eq!(r_clamped["value"]["width"], 480);
    assert_eq!(r_clamped["value"]["height"], 480);
    assert_eq!(server.hits.load(Ordering::Relaxed), hits_after_first);

    // 4. Invalid side args refused cleanly.
    for bad in ["0", "-5", "abc"] {
        let r_bad: Value = serde_json::from_str(&core.art_pixels(bad)).unwrap();
        assert_eq!(r_bad["success"], false, "expected refusal for side='{bad}'");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn art_pixels_refuses_bad_merkle_bad_sha_not_image_and_oversize() {
    use crate::art::{encode_cid, fetch_chunk_art_with, MAX_UNPACKED_BYTES};
    use crate::config::DEFAULT_CHUNK_PROGRAMS;
    use sha2::{Digest as _, Sha256};

    let chunk_prog = DEFAULT_CHUNK_PROGRAMS[0].to_owned();
    let allowed = vec![chunk_prog.clone()];
    let valid_png = encode_tiny_png(4, 4, &[255, 0, 0, 255].repeat(16));

    let make_case = |file_bytes: &[u8],
                     mime: &str,
                     corrupt_merkle: bool,
                     corrupt_sha: bool,
                     override_orig_size: Option<u64>,
                     program: &str| {
        let mut root = synthetic_leaf_hash(0, file_bytes);
        if corrupt_merkle {
            root[0] ^= 0xff;
        }
        let mut sha: [u8; 32] = Sha256::digest(file_bytes).into();
        if corrupt_sha {
            sha[0] ^= 0xff;
        }
        let piece_msg = build_synthetic_piece_msg(&root, 0, 1, file_bytes);
        let (piece_hex, piece_b64) = build_synthetic_public_tx(program, &piece_msg);
        let piece_hash: [u8; 32] = hex::decode(&piece_hex).unwrap().try_into().unwrap();
        let orig_size = override_orig_size.unwrap_or(file_bytes.len() as u64);
        let enc = if override_orig_size.is_some() {
            1u8
        } else {
            0u8
        };
        let manifest_msg = build_synthetic_v2_manifest_msg(
            &root,
            file_bytes.len() as u64,
            file_bytes.len() as u32,
            1,
            &sha,
            "art.png",
            mime,
            &[piece_hash],
            enc,
            orig_size,
        );
        let (manifest_hex, manifest_b64) = build_synthetic_public_tx(program, &manifest_msg);
        let manifest_hash: [u8; 32] = hex::decode(&manifest_hex).unwrap().try_into().unwrap();
        let cid = encode_cid(&manifest_hash);
        let mut map = std::collections::HashMap::new();
        map.insert(manifest_hex, json!([manifest_b64, 1]));
        map.insert(piece_hex, json!([piece_b64, 1]));
        (cid, map)
    };

    // Baseline valid synthetic PNG succeeds.
    let (ok_cid, ok_map) = make_case(&valid_png, "image/png", false, false, None, &chunk_prog);
    let ok_art = fetch_chunk_art_with(&ok_cid, &allowed, |h| Ok(ok_map.get(h).cloned())).unwrap();
    assert_eq!((ok_art.width, ok_art.height), (4, 4));
    assert_eq!(ok_art.rgba.len(), 4 * 4 * 4);

    // 1. Bad Merkle root -> refused.
    let (merkle_cid, merkle_map) =
        make_case(&valid_png, "image/png", true, false, None, &chunk_prog);
    let err_merkle =
        fetch_chunk_art_with(&merkle_cid, &allowed, |h| Ok(merkle_map.get(h).cloned()))
            .unwrap_err();
    assert!(
        err_merkle.to_ascii_lowercase().contains("merkle"),
        "expected merkle error, got: {err_merkle}"
    );

    // 2. Bad SHA-256 -> refused.
    let (sha_cid, sha_map) = make_case(&valid_png, "image/png", false, true, None, &chunk_prog);
    let err_sha =
        fetch_chunk_art_with(&sha_cid, &allowed, |h| Ok(sha_map.get(h).cloned())).unwrap_err();
    assert!(
        err_sha.to_ascii_lowercase().contains("sha-256"),
        "expected sha-256 error, got: {err_sha}"
    );

    // 3. Not an image (SVG bytes disguised as image/png) -> magic check refuses.
    let svg_bytes = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>";
    let (svg_cid, svg_map) = make_case(svg_bytes, "image/png", false, false, None, &chunk_prog);
    let err_svg =
        fetch_chunk_art_with(&svg_cid, &allowed, |h| Ok(svg_map.get(h).cloned())).unwrap_err();
    assert!(
        err_svg.to_ascii_lowercase().contains("not a supported"),
        "expected magic refusal, got: {err_svg}"
    );

    // 4. Oversize (> 4 MiB unpacked declared in manifest) -> refused before decompression.
    let (big_cid, big_map) = make_case(
        &valid_png,
        "image/png",
        false,
        false,
        Some((MAX_UNPACKED_BYTES as u64) + 1),
        &chunk_prog,
    );
    let err_big =
        fetch_chunk_art_with(&big_cid, &allowed, |h| Ok(big_map.get(h).cloned())).unwrap_err();
    assert!(
        err_big.contains("4 MiB"),
        "expected 4 MiB oversize refusal, got: {err_big}"
    );

    // 5. Oversize image dimensions (3000x3000 PNG) -> refused from header before allocating pixels.
    let mut big_dim_png = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut big_dim_png, 3000, 3000);
        enc.set_color(png::ColorType::Grayscale);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()
            .unwrap()
            .write_image_data(&vec![0u8; 3000 * 3000])
            .unwrap();
    }
    let err_dim = crate::art::decode_image_rgba(&big_dim_png).unwrap_err();
    assert!(
        err_dim
            .to_ascii_lowercase()
            .contains("outside allowed bounds"),
        "expected dimension refusal, got: {err_dim}"
    );

    // 6. Unrecognized ChunkTech program -> refused.
    let (wrong_prog_cid, wrong_prog_map) =
        make_case(&valid_png, "image/png", false, false, None, TEST_MINT);
    let err_prog = fetch_chunk_art_with(&wrong_prog_cid, &allowed, |h| {
        Ok(wrong_prog_map.get(h).cloned())
    })
    .unwrap_err();
    assert!(
        err_prog
            .to_ascii_lowercase()
            .contains("unrecognized program"),
        "expected program refusal, got: {err_prog}"
    );
}

#[test]
fn username_check_validates_reads_room_marker_and_lns_status() {
    let dir = temp_dir("username-check");
    let registry: [u8; 32] = [0x44; 32];
    let registry_b58 = lns::account_text(&registry);
    let holder_acct: [u8; 32] = [0x55; 32];

    // Room marker for "alice" taken by Pioneer #12.
    let alice_marker_pda = wallet::username_marker_pda_b58(TEST_ROOM, "alice").unwrap();
    let mut alice_marker = vec![1u8]; // version = 1
    alice_marker.extend_from_slice(&12u64.to_le_bytes());
    alice_marker.extend_from_slice(&holder_acct);

    // LNS active record for "satoshi" (held by someone else).
    let satoshi_d = lns::derive("satoshi");
    let satoshi_slot = lns::slot_id("satoshi", &satoshi_d.id);
    let satoshi_rec_addr = lns::record_address(&registry, &satoshi_slot);
    let mut satoshi_rec = vec![8u8];
    satoshi_rec.extend_from_slice(&lns::owner_tag(&satoshi_slot, &holder_acct));
    satoshi_rec.extend_from_slice(&u64::MAX.to_le_bytes());
    satoshi_rec.extend_from_slice(&0u32.to_le_bytes());
    satoshi_rec.push(0u8);
    satoshi_rec.push(1u8);
    satoshi_rec.extend_from_slice(&[0u8; 32]);

    // LNS expired record for "staleone" (past 30-day grace -> Free).
    let stale_d = lns::derive("staleone");
    let stale_slot = lns::slot_id("staleone", &stale_d.id);
    let stale_rec_addr = lns::record_address(&registry, &stale_slot);
    let mut stale_rec = vec![8u8];
    stale_rec.extend_from_slice(&lns::owner_tag(&stale_slot, &holder_acct));
    stale_rec.extend_from_slice(&1_000u64.to_le_bytes());
    stale_rec.extend_from_slice(&0u32.to_le_bytes());
    stale_rec.push(0u8);
    stale_rec.push(2u8);
    stale_rec.extend_from_slice(&[0u8; 32]);

    let mut room_states: std::collections::HashMap<String, Vec<u8>> =
        std::collections::HashMap::new();
    room_states.insert(alice_marker_pda, alice_marker);

    let mut lns_states: std::collections::HashMap<String, Vec<u8>> =
        std::collections::HashMap::new();
    lns_states.insert(lns::account_text(&satoshi_rec_addr), satoshi_rec);
    lns_states.insert(lns::account_text(&stale_rec_addr), stale_rec);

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
        if prog == TEST_ROOM {
            if let Some(bytes) = room_states.get(&acct) {
                let mut map = serde_json::Map::new();
                map.insert(TEST_ROOM.to_owned(), json!(bytes));
                return (
                    200,
                    json!({ "jsonrpc": "2.0", "id": 1, "result": { "data": { "actor_states": map } } })
                        .to_string(),
                );
            }
        } else if prog == reg_srv {
            if let Some(bytes) = lns_states.get(&acct) {
                let mut map = serde_json::Map::new();
                map.insert(reg_srv.clone(), json!(bytes));
                return (
                    200,
                    json!({ "jsonrpc": "2.0", "id": 1, "result": { "data": { "actor_states": map } } })
                        .to_string(),
                );
            }
        }
        (
            200,
            json!({ "jsonrpc": "2.0", "id": 1, "result": null }).to_string(),
        )
    });

    let mut cfg = test_cfg(&server.url, "");
    cfg.lns_registry = registry_b58;
    let mut core = PioneersCore::with_config(dir.clone(), cfg, None);

    // 1. Invalid names refused without RPC.
    for bad in [
        "",
        "a--b",
        "-alice",
        "alice-",
        "alice.lez",
        "a_b",
        &"a".repeat(33),
    ] {
        let r: Value = serde_json::from_str(&core.username_check(bad)).unwrap();
        assert_eq!(r["valid"], false, "expected invalid for {bad:?}");
        assert!(!r["error"].as_str().unwrap_or_default().is_empty());
        assert_eq!(r["taken"], false);
        assert!(r["taken_by"].is_null());
    }

    // 2. Taken in room (trims & lowercases " Alice " -> "alice", taken by Pioneer #12).
    let taken: Value = serde_json::from_str(&core.username_check("  Alice  ")).unwrap();
    assert_eq!(taken["valid"], true);
    assert_eq!(taken["name"], "alice");
    assert_eq!(taken["taken"], true);
    assert_eq!(taken["taken_by"], 12);
    assert_eq!(taken["value"]["taken"], true);
    assert_eq!(taken["value"]["taken_by"], 12);

    // 3. 1-4 char name free in room -> LNS locked.
    let short: Value = serde_json::from_str(&core.username_check("neo")).unwrap();
    assert_eq!(short["valid"], true);
    assert_eq!(short["taken"], false);
    assert_eq!(short["lns"]["status"], "locked");

    // 4. 5+ char name free in room & free in LNS.
    let free: Value = serde_json::from_str(&core.username_check("novapioneer")).unwrap();
    assert_eq!(free["valid"], true);
    assert_eq!(free["taken"], false);
    assert_eq!(free["lns"]["status"], "free");

    // 5. 5+ char name expired in LNS -> treated as free.
    let stale: Value = serde_json::from_str(&core.username_check("staleone")).unwrap();
    assert_eq!(stale["valid"], true);
    assert_eq!(stale["taken"], false);
    assert_eq!(stale["lns"]["status"], "free");

    // 6. 5+ char name free in room & held in LNS -> lns.status == "taken".
    let held: Value = serde_json::from_str(&core.username_check("satoshi")).unwrap();
    assert_eq!(held["valid"], true);
    assert_eq!(held["taken"], false);
    assert_eq!(held["lns"]["status"], "taken");

    // 7. Membership proof request with username puts "Username: novapioneer" on approval sheet.
    let owner = Caller::App("logos_pioneers".to_owned());
    let proof_json = json!({
        "program": TEST_NFT,
        "collection": TEST_COL,
        "purpose": "Enter the Logos Pioneers room",
        "onchain": {
            "consumer": TEST_ROOM,
            "actor": TEST_PUB,
            "submission_id": crate::config::DEFAULT_SUBMISSION_ID,
            "message": "Hi",
            "username": "novapioneer"
        },
        "ttl": 3600000
    })
    .to_string();
    let pr: Value =
        serde_json::from_str(&core.request_membership_proof(&owner, &proof_json)).unwrap();
    assert_eq!(pr["success"], true);
    let pid = pr["value"]["request"].as_str().unwrap();
    let pending: Value = serde_json::from_str(&core.pending_requests(&owner)).unwrap();
    let sheet = pending["value"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == pid)
        .unwrap()["sheet"]
        .clone();
    assert_eq!(sheet["username"], "novapioneer");
    assert!(sheet["what_becomes_public"]
        .as_array()
        .unwrap()
        .iter()
        .any(|line| line.as_str() == Some("Username: novapioneer")));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn default_tool_downloads_pin_mac_and_linux() {
    use crate::config::{is_valid_sha256, MODULE_VERSION};

    assert_eq!(MODULE_VERSION, "0.7.0");
    let cfg = NetworkConfig::default();

    let mac = &cfg.tools.darwin_arm64;
    assert_eq!(
        mac.helper_url,
        "https://github.com/jefdiesel/lp0001-nft-gate/releases/download/pioneers-tools-2/pioneers-darwin-arm64"
    );
    assert_eq!(
        mac.helper_sha256,
        "84925078e8d1edb56aae37359ed2b4af912a50e5d4cac1a9147fc4cb2db095ea"
    );
    assert_eq!(
        mac.prover_url,
        "https://github.com/risc0/risc0/releases/download/v3.1.0/cargo-risczero-aarch64-apple-darwin.tgz"
    );
    assert_eq!(
        mac.prover_sha256,
        "3b50b0393b8e4158e7129add4cfe0cbc536e994b5abc6a3a435e1e6b841c0990"
    );
    assert!(mac.is_ready_to_install());
    assert!(mac.is_prover_ready_to_install());

    let linux = &cfg.tools.linux_x86_64;
    assert_eq!(
        linux.helper_url,
        "https://github.com/jefdiesel/lp0001-nft-gate/releases/download/pioneers-tools-2/pioneers-linux-x86_64"
    );
    assert_eq!(
        linux.prover_url,
        "https://github.com/risc0/risc0/releases/download/v3.1.0/cargo-risczero-x86_64-unknown-linux-gnu.tgz"
    );
    assert_eq!(
        linux.prover_sha256,
        "415ca205d4408f5d768b9e4d623f2aac6b869329a6cf965f0c57a88a6dbb5871"
    );
    assert!(is_valid_sha256(&linux.prover_sha256));
    // Linux helper built by .github/workflows/tools.yml (run 50145860502), gate image id checked there.
    assert_eq!(
        linux.helper_sha256,
        "3488bd9d2d1ecdfe0935f9139da5545577bfa72997d6e99d32c7815d481dc6f1"
    );
    assert!(linux.is_ready_to_install());
    assert!(linux.is_prover_ready_to_install());
    assert!(!is_valid_sha256("LINUX_HELPER_SHA256_TODO"));

    assert!(!is_valid_sha256(""));
    assert!(!is_valid_sha256("ABCD"));
    assert!(!is_valid_sha256(
        "785AAF827D0D5DBFC24BAAC00299FAA2D6B365E35D50040799EBAEDB693E45E7"
    ));
}

#[test]
fn installer_script_installs_from_local_files_and_rejects_bad_checksums() {
    use crate::config::{current_platform_key, PlatformTools};
    use crate::prover::{
        bin_dir, inspect_prover, is_executable, shared_r0vm_path, INSTALLER_SCRIPT,
    };
    use sha2::{Digest, Sha256};
    use std::process::Command;

    let Some(plat_key) = current_platform_key() else {
        return;
    };

    // The helper as the package ships it: qml/bundled/pioneers.
    let stage = temp_dir("install-stage");
    let bundled_dir = stage.join("bundled");
    std::fs::create_dir_all(&bundled_dir).unwrap();
    let helper_src = bundled_dir.join("pioneers");
    std::fs::write(&helper_src, "#!/bin/sh\necho 'pioneers-cli 0.3.0'\n").unwrap();

    // Build a local .tgz with `cargo-risczero` and `r0vm` at archive root, matching RISC Zero v3.1.0.
    let pkg_root = stage.join("pkg");
    std::fs::create_dir_all(&pkg_root).unwrap();
    std::fs::write(
        pkg_root.join("cargo-risczero"),
        "#!/bin/sh\necho cargo-risczero\n",
    )
    .unwrap();
    std::fs::write(
        pkg_root.join("r0vm"),
        "#!/bin/sh\necho 'risc0-r0vm 3.1.0'\n",
    )
    .unwrap();
    let tgz_src = stage.join("cargo-risczero-test.tgz");
    let tar_status = Command::new("tar")
        .args([
            "-czf",
            tgz_src.to_str().unwrap(),
            "-C",
            pkg_root.to_str().unwrap(),
            "cargo-risczero",
            "r0vm",
        ])
        .status()
        .unwrap();
    assert!(tar_status.success());

    let sha_of = |p: &Path| -> String {
        let bytes = std::fs::read(p).unwrap();
        hex::encode(Sha256::digest(&bytes))
    };
    let helper_sha = sha_of(&helper_src);
    let tgz_sha = sha_of(&tgz_src);
    let helper_url = format!("file://{}", helper_src.display());
    let prover_url = format!("file://{}", tgz_src.display());
    let bundled_args = |sha: &str| {
        json!({ "bundled_helper": { "path": helper_src.display().to_string(), "sha256": sha } })
            .to_string()
    };

    // 1. Success via PioneersCore::start("install", ...): the bundled helper goes to
    //    <data_dir>/bin, r0vm is downloaded into the shared folder (none on this "computer").
    let data_ok = temp_dir("install-ok");
    let home_ok = temp_dir("install-ok-home");
    let mut cfg_ok = test_cfg("http://127.0.0.1:9", "");
    cfg_ok.prover_home = home_ok.display().to_string();
    let good_plat = PlatformTools {
        helper_url: String::new(),
        helper_sha256: String::new(),
        prover_url: prover_url.clone(),
        prover_sha256: tgz_sha.clone(),
    };
    cfg_ok.tools.darwin_arm64 = good_plat.clone();
    cfg_ok.tools.linux_x86_64 = good_plat;
    let mut core_ok = PioneersCore::with_config(data_ok.clone(), cfg_ok.clone(), None);
    let started: Value =
        serde_json::from_str(&core_ok.start(&Caller::Host, "install", &bundled_args(&helper_sha)))
            .unwrap();
    assert_eq!(started["ok"], true, "start install failed: {started}");
    let done = wait_for_job(&mut core_ok, started["job_id"].as_str().unwrap());
    assert_eq!(done["state"], "done", "install job failed: {done}");
    assert_eq!(done["result"]["prover"]["how"], "downloaded", "{done}");

    let installed_helper = bin_dir(&data_ok).join("pioneers");
    let shared = shared_r0vm_path(&home_ok);
    assert!(is_executable(&installed_helper));
    assert_eq!(sha_of(&installed_helper), helper_sha);
    assert!(is_executable(&shared));
    assert!(
        !bin_dir(&data_ok).join("r0vm").exists(),
        "r0vm goes to the shared folder only"
    );
    let pinfo = inspect_prover(&data_ok, &cfg_ok, None);
    assert!(pinfo.ready);
    assert!(pinfo.install_configured);
    assert_eq!(pinfo.r0vm_version.as_deref(), Some("risc0-r0vm 3.1.0"));
    assert_eq!(pinfo.r0vm_path.as_deref(), Some(shared.to_str().unwrap()));
    let leftovers: Vec<_> = std::fs::read_dir(shared.parent().unwrap())
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n != "r0vm")
        .collect();
    assert!(leftovers.is_empty(), "temporary files left: {leftovers:?}");

    // 2. A bundled helper that doesn't match its checksum fails closed: nothing installed.
    let data_bad_h = temp_dir("install-bad-helper");
    let home_bad_h = temp_dir("install-bad-helper-home");
    let mut cfg_bad_h = cfg_ok.clone();
    cfg_bad_h.prover_home = home_bad_h.display().to_string();
    let mut core_bad_h = PioneersCore::with_config(data_bad_h.clone(), cfg_bad_h, None);
    let s_bh: Value = serde_json::from_str(&core_bad_h.start(
        &Caller::Host,
        "install",
        &bundled_args(&"0".repeat(64)),
    ))
    .unwrap();
    assert_eq!(s_bh["ok"], true);
    let d_bh = wait_for_job(&mut core_bad_h, s_bh["job_id"].as_str().unwrap());
    assert_eq!(d_bh["state"], "failed");
    assert_eq!(
        d_bh["error"].as_str(),
        Some(crate::prover::BUNDLED_HELPER_MISMATCH)
    );
    assert!(!bin_dir(&data_bad_h).join("pioneers").exists());
    assert!(!shared_r0vm_path(&home_bad_h).exists());

    // 3. Checksum mismatch on prover .tgz fails closed (exit 7) and does not install r0vm. The
    //    download comes from the network config only: a `tools` argument with the right
    //    checksum (or any other URL) is ignored since 0.7.1, so it can't swap the prover.
    let data_bad_p = temp_dir("install-bad-prover");
    let home_bad_p = temp_dir("install-bad-prover-home");
    let mut cfg_bad_p = cfg_ok.clone();
    cfg_bad_p.prover_home = home_bad_p.display().to_string();
    cfg_bad_p.tools.darwin_arm64.prover_sha256 = "f".repeat(64);
    cfg_bad_p.tools.linux_x86_64.prover_sha256 = "f".repeat(64);
    let mut core_bad_p = PioneersCore::with_config(data_bad_p.clone(), cfg_bad_p, None);
    let args_bad_p = json!({
        "bundled_helper": { "path": helper_src.display().to_string(), "sha256": helper_sha },
        "tools": {
            plat_key: {
                "prover_url": prover_url,
                "prover_sha256": tgz_sha
            }
        }
    })
    .to_string();
    let s_bp: Value =
        serde_json::from_str(&core_bad_p.start(&Caller::Host, "install", &args_bad_p)).unwrap();
    assert_eq!(s_bp["ok"], true);
    let d_bp = wait_for_job(&mut core_bad_p, s_bp["job_id"].as_str().unwrap());
    assert_eq!(d_bp["state"], "failed");
    assert!(d_bp["error"]
        .as_str()
        .unwrap_or("")
        .contains("Checksum mismatch for r0vm archive"));
    assert!(!shared_r0vm_path(&home_bad_p).exists());
    assert!(!bin_dir(&data_bad_p).join("r0vm").exists());

    // 4. Empty or placeholder SHA-256 is refused upfront by core (prover and bundled helper) AND
    //    directly by INSTALLER_SCRIPT.
    let data_empty = temp_dir("install-empty-sha");
    let mut cfg_empty = cfg_ok.clone();
    cfg_empty.tools.darwin_arm64.prover_sha256 = String::new();
    cfg_empty.tools.linux_x86_64.prover_sha256 = String::new();
    let mut core_empty = PioneersCore::with_config(data_empty.clone(), cfg_empty, None);
    let args_empty = json!({
        "bundled_helper": { "path": helper_src.display().to_string(), "sha256": helper_sha },
        "tools": { plat_key: { "prover_url": prover_url, "prover_sha256": tgz_sha } }
    })
    .to_string();
    let s_empty: Value =
        serde_json::from_str(&core_empty.start(&Caller::Host, "install", &args_empty)).unwrap();
    assert_eq!(s_empty["ok"], false, "{s_empty}");
    let _ = std::fs::remove_dir_all(&data_empty);
    for bad in ["", "@HELPER_SHA256@", "ABCD"] {
        let s_bad: Value =
            serde_json::from_str(&core_bad_h.start(&Caller::Host, "install", &bundled_args(bad)))
                .unwrap();
        assert_eq!(
            s_bad["ok"], false,
            "bundled sha {bad:?} must be refused upfront"
        );
    }
    let s_only: Value =
        serde_json::from_str(&core_bad_h.start(&Caller::Host, "install", "{\"helper_only\":true}"))
            .unwrap();
    assert_eq!(s_only["ok"], false);
    assert_eq!(
        s_only["error"].as_str(),
        Some(crate::prover::NO_BUNDLED_HELPER)
    );

    let script_path = stage.join("install.sh");
    std::fs::write(&script_path, INSTALLER_SCRIPT).unwrap();
    for bad in ["", "LINUX_HELPER_SHA256_TODO", "ABCD"] {
        let out_dir = temp_dir("install-direct-bad");
        let out = Command::new("/bin/sh")
            .arg(&script_path)
            .env_clear()
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .env("PIONEERS_INSTALL_DIR", &out_dir)
            .env("PIONEERS_HELPER_URL_DARWIN_ARM64", &helper_url)
            .env("PIONEERS_HELPER_SHA256_DARWIN_ARM64", bad)
            .env("PIONEERS_PROVER_URL_DARWIN_ARM64", &prover_url)
            .env("PIONEERS_PROVER_SHA256_DARWIN_ARM64", &tgz_sha)
            .env("PIONEERS_HELPER_URL_LINUX_X86_64", &helper_url)
            .env("PIONEERS_HELPER_SHA256_LINUX_X86_64", bad)
            .env("PIONEERS_PROVER_URL_LINUX_X86_64", &prover_url)
            .env("PIONEERS_PROVER_SHA256_LINUX_X86_64", &tgz_sha)
            .output()
            .unwrap();
        assert!(!out.status.success(), "must fail closed for sha={bad:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("Missing or invalid SHA-256"),
            "unexpected stderr: {stderr}"
        );
        assert!(!out_dir.join("pioneers").exists());
        assert!(!out_dir.join("r0vm").exists());
        let _ = std::fs::remove_dir_all(&out_dir);
    }

    // 5. The script never replaces a link at the r0vm path (a guard wrapper), even when the link
    //    gives the wrong version, and two installers writing one folder at once both finish with
    //    one good r0vm and no temporary files.
    let link_dir = temp_dir("install-direct-link");
    let wrong = stage.join("wrong-r0vm");
    write_executable_script(&wrong, "#!/bin/sh\necho 'risc0-r0vm 3.0.5'\n");
    std::os::unix::fs::symlink(&wrong, link_dir.join("r0vm")).unwrap();
    let run_script = |dir: &Path| {
        Command::new("/bin/sh")
            .arg(&script_path)
            .env_clear()
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .env("PIONEERS_INSTALL_DIR", dir)
            .env("PIONEERS_PROVER_URL_DARWIN_ARM64", &prover_url)
            .env("PIONEERS_PROVER_SHA256_DARWIN_ARM64", &tgz_sha)
            .env("PIONEERS_PROVER_URL_LINUX_X86_64", &prover_url)
            .env("PIONEERS_PROVER_SHA256_LINUX_X86_64", &tgz_sha)
            .output()
            .unwrap()
    };
    let out_link = run_script(&link_dir);
    assert!(!out_link.status.success());
    assert!(String::from_utf8_lossy(&out_link.stderr).contains("is a link"));
    assert_eq!(std::fs::read_link(link_dir.join("r0vm")).unwrap(), wrong);

    let race_dir = temp_dir("install-direct-race");
    let (a, b) = std::thread::scope(|sc| {
        let ha = sc.spawn(|| run_script(&race_dir));
        let hb = sc.spawn(|| run_script(&race_dir));
        (ha.join().unwrap(), hb.join().unwrap())
    });
    assert!(a.status.success(), "{}", String::from_utf8_lossy(&a.stderr));
    assert!(b.status.success(), "{}", String::from_utf8_lossy(&b.stderr));
    assert!(crate::prover::r0vm_version_ok(&race_dir.join("r0vm")));
    let names: Vec<_> = std::fs::read_dir(&race_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        vec!["r0vm".to_owned()],
        "only r0vm is left: {names:?}"
    );

    for d in [
        &stage,
        &data_ok,
        &home_ok,
        &data_bad_h,
        &home_bad_h,
        &data_bad_p,
        &home_bad_p,
        &link_dir,
        &race_dir,
    ] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// The app's view of the wallet must not wait for the helper: Basecamp runs this module's calls
/// one at a time, and a sync after a day away took about 3 minutes (2026-12-18).
#[test]
fn status_answers_at_once_while_a_slow_sync_runs() {
    use std::time::Instant;
    let dir = temp_dir("slow-sync");
    let helper = write_fake_helper(&dir, true, "slow");
    let cfg = test_cfg("http://127.0.0.1:9", "");
    let mut core = PioneersCore::with_config(dir.clone(), cfg.clone(), Some(helper.clone()));
    let quick_status = |core: &mut PioneersCore| -> Value {
        let t = Instant::now();
        let v: Value = serde_json::from_str(&core.status()).unwrap();
        assert!(
            t.elapsed() < Duration::from_millis(1500),
            "status took {:?}",
            t.elapsed()
        );
        v
    };

    // First open: no wallet yet. The network answer comes from the config, at once.
    let st = quick_status(&mut core);
    assert_eq!(st["network"]["deployed"], true);
    assert_eq!(st["sync"]["running"], true);
    assert_eq!(st["sync"]["known"], false);
    assert_eq!(st["holding"]["checked"], false);

    // The wallet is made quickly; its addresses show while the slow status read still runs.
    let mut st = st;
    for _ in 0..200 {
        if st["wallet_ready"] == true {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
        st = quick_status(&mut core);
    }
    assert_eq!(st["wallet_ready"], true);
    assert_eq!(st["accounts"]["public"], TEST_PUB);
    assert_eq!(st["accounts"]["private"], TEST_PRIV);
    assert_eq!(st["sync"]["running"], true);
    assert_eq!(st["sync"]["known"], false);

    let synced = status_synced(&mut core);
    assert_eq!(synced["balances"]["public"], "40000000");
    assert_eq!(synced["holding"]["checked"], true);
    assert!(synced["sync"]["synced_at_ms"].as_u64().unwrap() > 0);

    // A transaction makes the stored status stale; the next status still answers at once, with
    // the last known balances, and syncs again in the background.
    crate::sync::mark_changed(&dir);
    let st = quick_status(&mut core);
    assert_eq!(st["sync"]["known"], true);
    assert_eq!(st["sync"]["fresh"], false);
    assert_eq!(st["sync"]["running"], true);
    assert_eq!(st["balances"]["public"], "40000000");

    // After a restart the stored status (status.json) is there before any sync.
    let mut again = PioneersCore::with_config(dir.clone(), cfg, Some(helper));
    let st = quick_status(&mut again);
    assert_eq!(st["sync"]["known"], true);
    assert_eq!(st["balances"]["public"], "40000000");
    assert_eq!(status_synced(&mut core)["sync"]["fresh"], true);

    let _ = std::fs::remove_dir_all(&dir);
}

/// The app tells an error from before a Refresh press from the answer to it by `finished_ms`.
#[test]
fn a_failed_sync_says_when_it_ended() {
    let dir = temp_dir("failed-sync");
    let helper = write_fake_helper(&dir, true, "offline");
    let cfg = test_cfg("http://127.0.0.1:9", "");
    let mut core = PioneersCore::with_config(dir.clone(), cfg, Some(helper));
    let before = crate::jobs::now_ms();
    let first: Value = serde_json::from_str(&core.status()).unwrap();
    assert_eq!(first["sync"]["running"], true);
    assert_eq!(first["sync"]["finished_ms"], 0);
    let mut st = first;
    for _ in 0..400 {
        if st["sync"]["running"] == false {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
        st = serde_json::from_str(&core.status()).unwrap();
    }
    assert!(st["sync"]["error"].as_str().unwrap().contains("network"));
    assert_eq!(st["sync"]["known"], false);
    let ended = st["sync"]["finished_ms"].as_u64().unwrap();
    assert!(ended >= before && ended <= crate::jobs::now_ms());

    let _ = std::fs::remove_dir_all(&dir);
}

/// Background syncs, claim jobs and SDK runs share one wallet: only one helper runs on it at a
/// time, and a status read before a claim never counts as fresh after it.
#[test]
fn one_helper_at_a_time_per_wallet() {
    use std::time::Instant;
    let dir = temp_dir("one-helper");
    let helper = write_fake_helper(&dir, true, "slow");
    let cfg = test_cfg("http://127.0.0.1:9", "");
    let mut core = PioneersCore::with_config(dir.clone(), cfg.clone(), Some(helper.clone()));
    let _ = status_synced(&mut core);

    // A claim job (status read, shield, claim) while the app polls status and another thread
    // reads the wallet status the way SDK runs do.
    let started: Value = serde_json::from_str(&core.start(&Caller::Host, "claim", "{}")).unwrap();
    let jid = started["job_id"].as_str().unwrap().to_owned();
    let (d2, c2, h2) = (dir.clone(), cfg.clone(), helper.clone());
    let side = std::thread::spawn(move || wallet::read_wallet_status(&d2, &c2, Some(&h2)));
    let mut done = Value::Null;
    for _ in 0..600 {
        let t = Instant::now();
        let _ = core.status();
        assert!(
            t.elapsed() < Duration::from_millis(1500),
            "status took {:?}",
            t.elapsed()
        );
        let v: Value = serde_json::from_str(&core.job(&jid)).unwrap();
        if v["state"] != "running" {
            done = v;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(done["state"], "done", "{done}");
    assert!(side.join().unwrap().is_ok());

    // Right after the claim, the stored status (read before it) is not fresh.
    let st: Value = serde_json::from_str(&core.status()).unwrap();
    assert_eq!(st["sync"]["fresh"], false);
    let st = status_synced(&mut core);
    assert_eq!(st["holding"]["holds_nft"], true);

    let overlap = std::fs::read_to_string(dir.join("helper-overlap.txt")).unwrap_or_default();
    assert!(overlap.is_empty(), "two helper runs at once: {overlap}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn post_copied_is_remembered_per_account_across_restarts() {
    let dir = temp_dir("post-copied");
    let cfg = test_cfg("http://127.0.0.1:9/rpc", "http://127.0.0.1:9/faucet");
    let acct = "6CJWHQ1SYQm1G3k2WSzvCmGTAKWxdLQ48LwoSXqCuvqf";
    {
        let mut core = PioneersCore::with_config(dir.clone(), cfg.clone(), None);
        let st: Value = serde_json::from_str(&core.status()).unwrap();
        assert_eq!(st["post_copied"], json!([]));
        let ok: Value = serde_json::from_str(&core.mark_post_copied(&Caller::Host, acct)).unwrap();
        assert_eq!(ok["ok"], true);
        // Twice is fine and keeps one entry.
        let again: Value =
            serde_json::from_str(&core.mark_post_copied(&Caller::Host, acct)).unwrap();
        assert_eq!(again["ok"], true);
        for bad in ["", "  ", "a b", "x\"y", "<script>"] {
            let res: Value =
                serde_json::from_str(&core.mark_post_copied(&Caller::Host, bad)).unwrap();
            assert_eq!(res["ok"], false, "must refuse {bad:?}");
        }
    }
    // A new core on the same data dir (an app restart) still knows.
    let mut core = PioneersCore::with_config(dir.clone(), cfg.clone(), None);
    let st: Value = serde_json::from_str(&core.status()).unwrap();
    assert_eq!(st["post_copied"], json!([acct]));
    // The list stays small: the oldest go first.
    for i in 0..(crate::config::POST_COPIED_MAX + 5) {
        let _ = core.mark_post_copied(&Caller::Host, &format!("acct{i}"));
    }
    let st: Value = serde_json::from_str(&core.status()).unwrap();
    let list = st["post_copied"].as_array().unwrap();
    assert_eq!(list.len(), crate::config::POST_COPIED_MAX);
    assert_eq!(
        list.last().unwrap(),
        &json!(format!("acct{}", crate::config::POST_COPIED_MAX + 4))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn encode_test_mint_state(
    salt: [u8; 32],
    staging_b58: &str,
    def_b58: &str,
    master_b58: &str,
    price: u128,
    treasury_b58: &str,
    name: &str,
    uri: &str,
    supply: u128,
    minted: u64,
) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(1u8);
    out.extend_from_slice(&salt);
    out.extend_from_slice(&bs58::decode(staging_b58).into_vec().unwrap());
    out.extend_from_slice(&bs58::decode(def_b58).into_vec().unwrap());
    out.extend_from_slice(&bs58::decode(master_b58).into_vec().unwrap());
    out.extend_from_slice(&price.to_le_bytes());
    out.extend_from_slice(&bs58::decode(treasury_b58).into_vec().unwrap());
    out.extend_from_slice(&(name.len() as u32).to_le_bytes());
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(&(uri.len() as u32).to_le_bytes());
    out.extend_from_slice(uri.as_bytes());
    out.extend_from_slice(&supply.to_le_bytes());
    out.extend_from_slice(&minted.to_le_bytes());
    out
}

fn encode_test_nft_def(name: &str, supply: u128, uri: &str) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(0u8);
    out.extend_from_slice(&(name.len() as u32).to_le_bytes());
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(&supply.to_le_bytes());
    out.push(0u8);
    out.extend_from_slice(&(uri.len() as u32).to_le_bytes());
    out.extend_from_slice(uri.as_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out
}

fn encode_test_nft_copy(def_b58: &str, owned: bool) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(2u8);
    out.extend_from_slice(&bs58::decode(def_b58).into_vec().unwrap());
    out.push(u8::from(owned));
    out
}

#[test]
fn collections_pdas_and_verification_drop_bad_entries_and_cap_200() {
    use crate::collections;

    let mint_prog = bs58::encode([0x11u8; 32]).into_string();
    let room_prog = bs58::encode([0x22u8; 32]).into_string();
    let nft_prog = bs58::encode([0xAAu8; 32]).into_string();
    let staging_bytes = [0x33u8; 32];
    let staging = bs58::encode(staging_bytes).into_string();
    let creator_in = bs58::encode([0xA1u8; 32]).into_string();
    let creator_out = bs58::encode([0xC3u8; 32]).into_string();

    // Pin against committed vectors/pioneers-vectors.json
    let salt = [0x77u8; 32];
    assert_eq!(
        collections::config_pda(&mint_prog, &salt, &staging_bytes).unwrap(),
        "6zUL7Z7LoFk6cNXqVHY25pVrDzazwx5ugrSUFJU2CdoS"
    );
    assert_eq!(
        collections::definition_pda(&mint_prog, &salt, &staging_bytes).unwrap(),
        "D5S7r7ujRS4CEGHnaQCoxnAwSUVqdnjdvrUzGju8oy9m"
    );
    assert_eq!(
        collections::master_pda(&mint_prog, &salt, &staging_bytes).unwrap(),
        "Gx5gJVfuep7gRyArixhXcpzG3jmHrDrrHNuqbQNRz6dF"
    );
    assert_eq!(
        collections::actor_marker_pda(&room_prog, &creator_in).unwrap(),
        "Etv9jNGLgtjznwn9WjEkic8xEc2eTy8zzQq5WC4MbmYX"
    );

    let mut cfg = test_cfg("http://127.0.0.1:9", "http://127.0.0.1:9/faucet/pioneers");
    cfg.mint_program = mint_prog.clone();
    cfg.room_program = room_prog.clone();
    cfg.nft_program = nft_prog.clone();
    cfg.mint_config = bs58::encode([0xFEu8; 32]).into_string();
    cfg.collection = bs58::encode([0xFDu8; 32]).into_string();

    let good_cfg = collections::config_pda(&mint_prog, &salt, &staging_bytes).unwrap();
    let good_def = collections::definition_pda(&mint_prog, &salt, &staging_bytes).unwrap();
    let good_master = collections::master_pda(&mint_prog, &salt, &staging_bytes).unwrap();
    let marker_in = collections::actor_marker_pda(&room_prog, &creator_in).unwrap();

    // Bad entry 1: creator not in room
    let salt2 = [0x78u8; 32];
    let out_cfg = collections::config_pda(&mint_prog, &salt2, &staging_bytes).unwrap();
    let out_def = collections::definition_pda(&mint_prog, &salt2, &staging_bytes).unwrap();
    let out_master = collections::master_pda(&mint_prog, &salt2, &staging_bytes).unwrap();

    // Bad entry 2: price != 0
    let salt3 = [0x79u8; 32];
    let paid_cfg = collections::config_pda(&mint_prog, &salt3, &staging_bytes).unwrap();
    let paid_def = collections::definition_pda(&mint_prog, &salt3, &staging_bytes).unwrap();
    let paid_master = collections::master_pda(&mint_prog, &salt3, &staging_bytes).unwrap();

    let mut store: std::collections::HashMap<(String, String), Vec<u8>> =
        std::collections::HashMap::new();
    let mut marker = vec![1u8];
    marker.extend_from_slice(&[0x51u8; 32]);
    marker.extend_from_slice(&1_797_500_012_345u64.to_le_bytes());
    store.insert((marker_in, room_prog.clone()), marker);

    let uri = "cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw";
    store.insert(
        (good_cfg.clone(), mint_prog.clone()),
        encode_test_mint_state(
            salt,
            &staging,
            &good_def,
            &good_master,
            0,
            &creator_in,
            "Sunset Cats",
            uri,
            5,
            1,
        ),
    );
    store.insert(
        (good_def.clone(), nft_prog.clone()),
        encode_test_nft_def("Sunset Cats", 5, uri),
    );

    store.insert(
        (out_cfg.clone(), mint_prog.clone()),
        encode_test_mint_state(
            salt2,
            &staging,
            &out_def,
            &out_master,
            0,
            &creator_out,
            "Outsider",
            uri,
            3,
            0,
        ),
    );
    store.insert(
        (out_def.clone(), nft_prog.clone()),
        encode_test_nft_def("Outsider", 3, uri),
    );

    store.insert(
        (paid_cfg.clone(), mint_prog.clone()),
        encode_test_mint_state(
            salt3,
            &staging,
            &paid_def,
            &paid_master,
            100,
            &creator_in,
            "Paid",
            uri,
            3,
            0,
        ),
    );
    store.insert(
        (paid_def.clone(), nft_prog.clone()),
        encode_test_nft_def("Paid", 3, uri),
    );

    // The faucet appends, so the newest entries are last; the 200 cap keeps the newest.
    let mut raw_entries: Vec<Value> = (0..205).map(|_| json!({ "config": "bad" })).collect();
    raw_entries.extend([
        json!({ "config": good_cfg, "listed_at": "2026-12-20T00:00:00Z" }),
        json!({ "config": good_cfg, "listed_at": "2026-12-20T00:00:00Z" }), // dup
        json!({ "config": out_cfg, "listed_at": "2026-12-20T00:00:00Z" }),  // creator not in room
        json!({ "config": paid_cfg, "listed_at": "2026-12-20T00:00:00Z" }), // price != 0
        json!({ "config": "not-base58!", "listed_at": "" }),
        json!({ "config": cfg.mint_config, "listed_at": "" }), // Pioneers excluded
    ]);

    let collections::ListCheck {
        verified,
        dropped,
        unreachable,
    } = collections::verify_listed_entries_with(&cfg, &raw_entries, |a, p| {
        Ok(store.get(&(a.to_owned(), p.to_owned())).cloned())
    });
    assert_eq!(unreachable, 0);
    assert_eq!(verified.len(), 1);
    assert_eq!(verified[0].name, "Sunset Cats");
    assert_eq!(verified[0].copies, 4);
    assert_eq!(verified[0].minted, 1);
    assert!(!verified[0].sold_out);
    assert_eq!(dropped, raw_entries.len() - 1);

    // Held copies on-chain verification
    let holding_ok = bs58::encode([0x44u8; 32]).into_string();
    let holding_missing = bs58::encode([0x45u8; 32]).into_string();
    store.insert(
        (holding_ok.clone(), nft_prog.clone()),
        encode_test_nft_copy(&good_def, true),
    );
    let recs = vec![
        collections::HeldCopyRecord {
            config: good_cfg.clone(),
            definition: good_def.clone(),
            name: "Sunset Cats".to_owned(),
            uri: uri.to_owned(),
            holding: holding_ok.clone(),
            copy_number: 1,
            tx: "aa".repeat(32),
            block: 10,
            ..Default::default()
        },
        collections::HeldCopyRecord {
            config: out_cfg,
            definition: out_def,
            name: "Missing".to_owned(),
            uri: uri.to_owned(),
            holding: holding_missing,
            copy_number: 1,
            tx: "bb".repeat(32),
            block: 11,
            ..Default::default()
        },
    ];
    let verified_copies = collections::verify_held_copies_with(&nft_prog, &recs, |a, p| {
        Ok(store.get(&(a.to_owned(), p.to_owned())).cloned())
    });
    assert_eq!(verified_copies.len(), 1);
    assert_eq!(verified_copies[0]["holding"], holding_ok);
}

#[test]
fn collections_faucet_routes_and_cid_pixels_work() {
    let f_srv = spawn_http_server(|path, _body| match path {
        "/faucet/pioneers/collections" => (
            200,
            json!({
                "collections": [],
                "create_amount": "8000000",
                "claim_amount": "2000000",
                "creates_per_account": "3"
            })
            .to_string(),
        ),
        "/faucet/pioneers/create" => (
            200,
            json!({
                "account": "Bswb3UyeD1pUTaGiE6WvqwFpJZsQSEY1xhJePCDTHdvp",
                "amount": "8000000",
                "tx": "11".repeat(32)
            })
            .to_string(),
        ),
        "/faucet/pioneers/claim" => (403, json!({ "error": "Enter the room first." }).to_string()),
        _ => (404, json!({ "error": "not found" }).to_string()),
    });

    let base = format!("{}/faucet/pioneers", f_srv.url);
    let list = crate::faucet::get_collections(&base);
    assert_eq!(list["ok"], true);
    assert_eq!(list["create_amount"], "8000000");

    let actor = "Bswb3UyeD1pUTaGiE6WvqwFpJZsQSEY1xhJePCDTHdvp";
    let cfg_id = "6zUL7Z7LoFk6cNXqVHY25pVrDzazwx5ugrSUFJU2CdoS";
    let cr = crate::faucet::post_create(&base, actor, 300_000, 0, "");
    assert_eq!(cr["ok"], true);
    assert_eq!(cr["amount"], "8000000");

    let cl = crate::faucet::post_claim(&base, actor, cfg_id);
    assert_eq!(cl["ok"], false);
    assert_eq!(cl["status"], 403);
    assert_eq!(cl["error"], "Enter the room first.");

    // cid_pixels: smooth scaling, sides up to 512, thumbnails by default
    let fixtures_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("..")
        .join("test")
        .join("fixtures");
    let manifest_fx: Value = serde_json::from_str(
        &std::fs::read_to_string(fixtures_dir.join("v2-zstd-manifest.json")).unwrap(),
    )
    .unwrap();
    let piece_fx: Value = serde_json::from_str(
        &std::fs::read_to_string(fixtures_dir.join("v2-zstd-piece-0.json")).unwrap(),
    )
    .unwrap();
    let manifest_hash = manifest_fx["hash"].as_str().unwrap().to_owned();
    let manifest_res = manifest_fx["result"].clone();
    let piece_hash = piece_fx["hash"].as_str().unwrap().to_owned();
    let piece_res = piece_fx["result"].clone();

    let rpc_srv = spawn_http_server(move |_path, body| {
        let req: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        let h = req["params"][0].as_str().unwrap_or("");
        let res = if h == manifest_hash {
            manifest_res.clone()
        } else if h == piece_hash {
            piece_res.clone()
        } else {
            Value::Null
        };
        (
            200,
            json!({ "jsonrpc": "2.0", "id": 1, "result": res }).to_string(),
        )
    });

    let dir = temp_dir("col-cid-pixels");
    let cfg = test_cfg(&rpc_srv.url, &base);
    let mut core = PioneersCore::with_config(dir.clone(), cfg, None);
    let cid = "cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw";
    let fits = |side: u64, src: u64| side.min(src);
    let res: Value = serde_json::from_str(&core.cid_pixels(cid, "256")).unwrap();
    assert_eq!(res["ok"], true, "unexpected error: {res}");
    let src_w = res["value"]["source_width"].as_u64().unwrap();
    let src_h = res["value"]["source_height"].as_u64().unwrap();
    let longest = src_w.max(src_h);
    assert_eq!(
        res["value"]["width"]
            .as_u64()
            .unwrap()
            .max(res["value"]["height"].as_u64().unwrap()),
        fits(256, longest)
    );
    // Over 512 clamps to 512; empty = thumbnail side.
    let big: Value = serde_json::from_str(&core.cid_pixels(cid, "4096")).unwrap();
    let big_longest = big["value"]["width"]
        .as_u64()
        .unwrap()
        .max(big["value"]["height"].as_u64().unwrap());
    assert_eq!(big_longest, fits(512, longest));
    let thumb: Value = serde_json::from_str(&core.cid_pixels(cid, "")).unwrap();
    let thumb_longest = thumb["value"]["width"]
        .as_u64()
        .unwrap()
        .max(thumb["value"]["height"].as_u64().unwrap());
    assert_eq!(thumb_longest, fits(160, longest));
    assert_eq!(thumb["value"]["source_width"].as_u64(), Some(src_w));

    let verified: Value = serde_json::from_str(&core.verify_cid(cid)).unwrap();
    assert_eq!(
        verified["ok"], true,
        "unexpected verify_cid error: {verified}"
    );
    assert_eq!(
        verified["width"]
            .as_u64()
            .unwrap()
            .max(verified["height"].as_u64().unwrap()),
        fits(160, longest)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn collections_pending_create_persists_and_clears() {
    use crate::collections::{CollectionsLocalState, PendingCreateState};

    let dir = temp_dir("col-pending");
    let mut st = CollectionsLocalState::load(&dir);
    assert!(st.pending_create.is_none());
    st.pending_create = Some(PendingCreateState {
        name: "My Art".to_owned(),
        copies: 10,
        picture_path: "/tmp/a.png".to_owned(),
        pasted_cid: String::new(),
        step: "init".to_owned(),
        faucet_tx: Some("11".repeat(32)),
        cid: Some("zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw".to_owned()),
        uri: Some("cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw".to_owned()),
        piece_txs: std::collections::BTreeMap::new(),
        staging: None,
        salt: None,
        config: None,
        definition: None,
        master: None,
        init_tx: None,
        funds_target: None,
        ..Default::default()
    });
    st.save(&dir).unwrap();

    let cfg = test_cfg("http://127.0.0.1:9", "http://127.0.0.1:9/faucet/pioneers");
    let mut core = PioneersCore::with_config(dir.clone(), cfg, None);
    let read: Value = serde_json::from_str(&core.collections_state()).unwrap();
    assert_eq!(read["ok"], true);
    assert_eq!(read["pending_create"]["step"], "init");
    assert_eq!(read["pending_create"]["name"], "My Art");

    let cleared: Value = serde_json::from_str(&core.clear_pending_create(&Caller::Host)).unwrap();
    assert_eq!(cleared["ok"], true);
    let after: Value = serde_json::from_str(&core.collections_state()).unwrap();
    assert!(after["pending_create"].is_null());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn one_unfinished_create_at_a_time_and_discard_clears_its_uploads() {
    use crate::collections::{
        merge_copy_numbers, CollectionsLocalState, HeldCopyRecord, PendingCreateState,
        CREATE_UPLOAD_DIR,
    };

    let dir = temp_dir("col-one-create");
    let first = PendingCreateState {
        name: "First".to_owned(),
        copies: 3,
        step: "upload".to_owned(),
        ..Default::default()
    };
    assert_eq!(
        CollectionsLocalState::start_pending_create(&dir, first),
        Ok(true)
    );
    // A second create is refused and the first is untouched.
    let second = PendingCreateState {
        name: "Second".to_owned(),
        copies: 5,
        step: "faucet".to_owned(),
        ..Default::default()
    };
    assert_eq!(
        CollectionsLocalState::start_pending_create(&dir, second),
        Ok(false)
    );
    let st = CollectionsLocalState::load(&dir);
    assert_eq!(
        st.pending_create.as_ref().map(|p| p.name.as_str()),
        Some("First")
    );

    // A held copy recorded meanwhile survives the create's own saves (one writer, under a lock).
    CollectionsLocalState::update(&dir, |st| {
        st.record_copy(HeldCopyRecord {
            config: "cfgA".to_owned(),
            holding: "holdA".to_owned(),
            records_copies: true,
            ..Default::default()
        })
    })
    .unwrap();
    let mut p = st.pending_create.clone().unwrap();
    p.picture_uris.insert(0, "cid://zA".to_owned());
    CollectionsLocalState::set_pending_create(&dir, Some(p)).unwrap();
    let st = CollectionsLocalState::load(&dir);
    assert_eq!(st.copies.len(), 1);
    assert_eq!(st.pending_create.unwrap().picture_uris.len(), 1);

    // The list's copy-number fill writes back only the numbers it found.
    let mut on_disk = CollectionsLocalState::load(&dir).copies;
    let found = vec![HeldCopyRecord {
        config: "cfgA".to_owned(),
        holding: "holdA".to_owned(),
        copy_number: 7,
        ..Default::default()
    }];
    merge_copy_numbers(&mut on_disk, &found);
    assert_eq!(on_disk[0].copy_number, 7);
    let other = vec![HeldCopyRecord {
        config: "cfgB".to_owned(),
        holding: "holdA".to_owned(),
        copy_number: 9,
        ..Default::default()
    }];
    let mut again = CollectionsLocalState::load(&dir).copies;
    merge_copy_numbers(&mut again, &other);
    assert_eq!(again[0].copy_number, 0);

    // Discard clears the create and its upload progress files, and keeps the held copy.
    let uploads = dir.join(CREATE_UPLOAD_DIR);
    std::fs::create_dir_all(&uploads).unwrap();
    std::fs::write(uploads.join("picture-00000.json"), b"{}").unwrap();
    CollectionsLocalState::set_pending_create(&dir, None).unwrap();
    assert!(!uploads.exists());
    let st = CollectionsLocalState::load(&dir);
    assert!(st.pending_create.is_none());
    assert_eq!(st.copies.len(), 1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn create_stops_before_storing_when_the_payout_falls_short() {
    use crate::jobs::create_funds_short;
    assert_eq!(create_funds_short(20_000_000, 20_000_000), None);
    assert_eq!(create_funds_short(20_000_000, 25_000_000), None);
    let words = create_funds_short(40_000_000, 15_000_000).unwrap();
    assert!(words.contains("15,000,000 LEZ"), "{words}");
    assert!(words.contains("40,000,000 LEZ"), "{words}");
    assert!(words.contains("Add 25,000,000 LEZ more"), "{words}");
    assert!(words.contains("press Resume"), "{words}");
}

#[test]
fn faucet_busy_detection_and_retry_branches() {
    use crate::faucet::is_busy_response;
    use crate::jobs::{
        call_faucet_with_busy_retry, ensure_collection_funds, FaucetFundOutcome,
        FAUCET_BUSY_MAX_WAIT, FAUCET_BUSY_RETRY_DELAY,
    };
    use std::time::Duration;

    assert!(is_busy_response(&json!({ "ok": false, "status": 503 })));
    assert!(is_busy_response(&json!({ "ok": false, "busy": true })));
    assert!(is_busy_response(&json!({
        "ok": false,
        "status": 500,
        "error": "the faucet is busy sending; try again in a minute"
    })));
    assert!(!is_busy_response(&json!({ "ok": true, "status": 200 })));
    assert!(!is_busy_response(&json!({
        "ok": false,
        "status": 403,
        "error": "Enter the room first."
    })));

    // 1. Busy once (503 + busy:true), then succeeds on retry after 15s wait.
    let mut attempts = 0usize;
    let mut busy_notices = 0usize;
    let mut sleeps: Vec<Duration> = Vec::new();
    let res = call_faucet_with_busy_retry(
        FAUCET_BUSY_RETRY_DELAY,
        FAUCET_BUSY_MAX_WAIT,
        || {
            attempts += 1;
            if attempts == 1 {
                json!({
                    "ok": false,
                    "refused": true,
                    "status": 503,
                    "busy": true,
                    "error": "the faucet is busy sending; try again in a minute"
                })
            } else {
                json!({ "ok": true, "tx": "aa".repeat(32), "amount": "5000000" })
            }
        },
        || busy_notices += 1,
        |d| sleeps.push(d),
    );
    assert_eq!(res["ok"], true);
    assert_eq!(attempts, 2);
    assert_eq!(busy_notices, 1);
    assert_eq!(sleeps, vec![Duration::from_secs(15)]);

    // 2. Always busy stops after 4 minutes (16 sleeps of 15s) and returns faucet message.
    let mut attempts2 = 0usize;
    let mut sleeps2: Vec<Duration> = Vec::new();
    let res2 = call_faucet_with_busy_retry(
        FAUCET_BUSY_RETRY_DELAY,
        FAUCET_BUSY_MAX_WAIT,
        || {
            attempts2 += 1;
            json!({
                "ok": false,
                "refused": true,
                "status": 503,
                "busy": true,
                "error": "the faucet is busy sending; try again in a minute"
            })
        },
        || {},
        |d| sleeps2.push(d),
    );
    assert_eq!(res2["ok"], false);
    assert_eq!(
        res2["error"],
        "the faucet is busy sending; try again in a minute"
    );
    assert_eq!(sleeps2.len(), 16);
    assert_eq!(attempts2, 17);

    // 3. Non-busy status (403) fails immediately with 0 retries.
    let mut attempts3 = 0usize;
    let mut sleeps3: Vec<Duration> = Vec::new();
    let out3 = ensure_collection_funds(
        5_000_000,
        FAUCET_BUSY_RETRY_DELAY,
        FAUCET_BUSY_MAX_WAIT,
        "fallback",
        || 1_000_000,
        || {
            attempts3 += 1;
            json!({ "ok": false, "status": 403, "error": "Enter the room first." })
        },
        || {},
        |d| sleeps3.push(d),
    );
    assert_eq!(attempts3, 1);
    assert!(sleeps3.is_empty());
    assert!(matches!(
        out3,
        FaucetFundOutcome::Failed { ref error, .. } if error == "Enter the room first."
    ));
}

#[test]
fn collection_funding_skips_faucet_when_funded_and_handles_409_429() {
    use crate::jobs::{
        ensure_collection_funds, FaucetFundOutcome, FAUCET_BUSY_MAX_WAIT, FAUCET_BUSY_RETRY_DELAY,
    };

    // 1. Balance >= required_amount skips the faucet call completely.
    let mut calls = 0usize;
    let skip_claim = ensure_collection_funds(
        5_000_000,
        FAUCET_BUSY_RETRY_DELAY,
        FAUCET_BUSY_MAX_WAIT,
        "fallback",
        || 5_000_000,
        || {
            calls += 1;
            json!({ "ok": true, "tx": "bb".repeat(32), "amount": "5000000" })
        },
        || {},
        |_| {},
    );
    assert_eq!(calls, 0);
    assert_eq!(
        skip_claim,
        FaucetFundOutcome::SkippedAlreadyFunded { balance: 5_000_000 }
    );

    let skip_create = ensure_collection_funds(
        15_000_000,
        FAUCET_BUSY_RETRY_DELAY,
        FAUCET_BUSY_MAX_WAIT,
        "fallback",
        || 18_500_000,
        || {
            calls += 1;
            json!({ "ok": true, "tx": "cc".repeat(32), "amount": "15000000" })
        },
        || {},
        |_| {},
    );
    assert_eq!(calls, 0);
    assert_eq!(
        skip_create,
        FaucetFundOutcome::SkippedAlreadyFunded {
            balance: 18_500_000
        }
    );

    // 2. 409 (already paid) + balance now >= required_amount -> proceeds!
    let mut reads_409 = 0usize;
    let out_409_ok = ensure_collection_funds(
        5_000_000,
        FAUCET_BUSY_RETRY_DELAY,
        FAUCET_BUSY_MAX_WAIT,
        "fallback",
        || {
            reads_409 += 1;
            if reads_409 == 1 {
                1_000_000
            } else {
                6_000_000
            }
        },
        || json!({ "ok": false, "status": 409, "error": "Already paid for this collection." }),
        || {},
        |_| {},
    );
    assert_eq!(
        out_409_ok,
        FaucetFundOutcome::ProceededAfterRefusal {
            status: 409,
            balance: 6_000_000
        }
    );

    // 3. 409 + balance < required_amount -> fails with faucet's message.
    let out_409_fail = ensure_collection_funds(
        5_000_000,
        FAUCET_BUSY_RETRY_DELAY,
        FAUCET_BUSY_MAX_WAIT,
        "fallback",
        || 1_000_000,
        || json!({ "ok": false, "status": 409, "error": "Already paid for this collection." }),
        || {},
        |_| {},
    );
    assert!(matches!(
        out_409_fail,
        FaucetFundOutcome::Failed { ref error, .. } if error == "Already paid for this collection."
    ));

    // 4. 429 (limit) + balance now >= required_amount -> proceeds!
    let mut reads_429 = 0usize;
    let out_429_ok = ensure_collection_funds(
        15_000_000,
        FAUCET_BUSY_RETRY_DELAY,
        FAUCET_BUSY_MAX_WAIT,
        "fallback",
        || {
            reads_429 += 1;
            if reads_429 == 1 {
                2_000_000
            } else {
                15_000_000
            }
        },
        || json!({ "ok": false, "status": 429, "error": "Create limit reached." }),
        || {},
        |_| {},
    );
    assert_eq!(
        out_429_ok,
        FaucetFundOutcome::ProceededAfterRefusal {
            status: 429,
            balance: 15_000_000
        }
    );

    // 5. 429 + balance < required_amount -> fails with faucet's message.
    let out_429_fail = ensure_collection_funds(
        15_000_000,
        FAUCET_BUSY_RETRY_DELAY,
        FAUCET_BUSY_MAX_WAIT,
        "fallback",
        || 2_000_000,
        || json!({ "ok": false, "status": 429, "error": "Create limit reached." }),
        || {},
        |_| {},
    );
    assert!(matches!(
        out_429_fail,
        FaucetFundOutcome::Failed { ref error, .. } if error == "Create limit reached."
    ));
}

#[cfg(unix)]
fn write_executable_script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[test]
fn helper_version_check_outdated_env_override_and_action_refusal() {
    use crate::prover::{
        bin_dir, inspect_prover, inspect_prover_with_env, HELPER_OUTDATED_MESSAGE,
        MIN_HELPER_VERSION,
    };

    assert_eq!(MIN_HELPER_VERSION, "0.2.0");

    let cfg = test_cfg("http://127.0.0.1:9", "");
    let r0vm_script = "#!/bin/sh\necho 'risc0-r0vm 3.1.0'\n";

    // 1. Fake helper printing `pioneers-cli 0.1.0` -> outdated, status reports helper_outdated,
    //    and all helper-requiring actions fail at once with the exact message.
    let dir_old = temp_dir("helper-old-010");
    write_executable_script(
        &bin_dir(&dir_old).join("pioneers"),
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then\n  echo 'pioneers-cli 0.1.0'\n  exit 0\nfi\necho '{\"public\":\"BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH\",\"public_initial_key\":\"0011\",\"private\":\"7hKAsv9WkB4Midctxxv5bppmyedBgM89FqGAuu1AZroi\",\"public_balance\":\"2050000\",\"private_balance\":\"4900000\",\"pending_private_native\":\"0\",\"holds_nft\":true,\"holding_checked\":true,\"room\":{\"initialized\":true,\"entered\":true,\"entry_number\":1}}'\n",
    );
    write_executable_script(&bin_dir(&dir_old).join("r0vm"), r0vm_script);

    let info_old = inspect_prover(&dir_old, &cfg, None);
    assert!(info_old.helper_installed);
    assert!(info_old.helper_outdated);
    assert!(!info_old.ready);
    assert_eq!(
        info_old.helper_version.as_deref(),
        Some("pioneers-cli 0.1.0")
    );
    assert_eq!(info_old.message, HELPER_OUTDATED_MESSAGE);

    let mut core_old = PioneersCore::with_config(dir_old.clone(), cfg.clone(), None);
    let st_old: Value = serde_json::from_str(&core_old.status()).unwrap();
    assert_eq!(st_old["helper_outdated"], true);
    assert_eq!(st_old["prover"]["helper_outdated"], true);
    assert_eq!(st_old["prover"]["helper_installed"], true);
    assert_eq!(st_old["prover"]["ready"], false);

    // Status read still works for Your Pioneer tab with the older helper.
    let read_ok = wallet::read_wallet_status(&dir_old, &cfg, None).unwrap();
    assert_eq!(read_ok["holds_nft"], true);
    assert_eq!(read_ok["room"]["entered"], true);

    // Every action that needs the helper fails at once with HELPER_OUTDATED_MESSAGE.
    for (op, args) in [
        ("claim", "{}"),
        ("enter", "{\"message\":\"hi\",\"username\":\"\"}"),
        (
            "collection_create",
            "{\"name\":\"Art\",\"copies\":2,\"pasted_cid\":\"cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw\"}",
        ),
        (
            "collection_claim",
            "{\"config\":\"BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH\"}",
        ),
    ] {
        let res: Value = serde_json::from_str(&core_old.start(&Caller::Host, op, args)).unwrap();
        assert_eq!(res["ok"], false, "op={op} must fail");
        assert_eq!(res["helper_outdated"], true, "op={op} helper_outdated");
        assert_eq!(
            res["error"].as_str(),
            Some(HELPER_OUTDATED_MESSAGE),
            "op={op} error"
        );
    }
    let prep: Value = serde_json::from_str(&core_old.prepare_picture("/tmp/nope.png")).unwrap();
    assert_eq!(prep["ok"], false);
    assert_eq!(prep["helper_outdated"], true);
    assert_eq!(prep["error"].as_str(), Some(HELPER_OUTDATED_MESSAGE));

    // 2. Fake helper printing nothing -> outdated.
    let dir_empty = temp_dir("helper-empty-ver");
    write_executable_script(&bin_dir(&dir_empty).join("pioneers"), "#!/bin/sh\nexit 0\n");
    write_executable_script(&bin_dir(&dir_empty).join("r0vm"), r0vm_script);

    let info_empty = inspect_prover(&dir_empty, &cfg, None);
    assert!(info_empty.helper_installed);
    assert!(info_empty.helper_outdated);
    assert!(!info_empty.ready);
    assert_eq!(info_empty.helper_version, None);
    assert_eq!(info_empty.message, HELPER_OUTDATED_MESSAGE);

    // 3. Fake helper printing `pioneers-cli 0.2.0` -> NOT outdated, ready!
    let dir_new = temp_dir("helper-new-020");
    write_executable_script(
        &bin_dir(&dir_new).join("pioneers"),
        "#!/bin/sh\necho 'pioneers-cli 0.2.0'\n",
    );
    write_executable_script(&bin_dir(&dir_new).join("r0vm"), r0vm_script);

    let info_new = inspect_prover(&dir_new, &cfg, None);
    assert!(info_new.helper_installed);
    assert!(!info_new.helper_outdated);
    assert!(info_new.ready);
    assert_eq!(
        info_new.helper_version.as_deref(),
        Some("pioneers-cli 0.2.0")
    );

    // 4. Explicit override and PIONEERS_HELPER_BIN dev/test paths are NEVER outdated,
    //    even if the script prints 0.1.0 or nothing.
    let old_path = bin_dir(&dir_old).join("pioneers");
    let info_override = inspect_prover(&dir_empty, &cfg, Some(&old_path));
    assert!(info_override.helper_installed);
    assert!(!info_override.helper_outdated);
    assert!(info_override.ready);

    let empty_path = bin_dir(&dir_empty).join("pioneers");
    let info_env =
        inspect_prover_with_env(&dir_empty, &cfg, None, Some(empty_path.to_str().unwrap()));
    assert!(info_env.helper_installed);
    assert!(!info_env.helper_outdated);
    assert!(info_env.ready);

    let _ = std::fs::remove_dir_all(&dir_old);
    let _ = std::fs::remove_dir_all(&dir_empty);
    let _ = std::fs::remove_dir_all(&dir_new);
}

#[cfg(unix)]
#[test]
fn install_replaces_existing_outdated_helper_and_adopts_valid_r0vm() {
    use crate::config::{current_platform_key, PlatformTools};
    use crate::prover::{bin_dir, inspect_prover, shared_r0vm_path};
    use sha2::{Digest, Sha256};

    if current_platform_key().is_none() {
        return;
    }

    let stage = temp_dir("update-stage");
    let new_helper_src = stage.join("pioneers");
    std::fs::write(&new_helper_src, "#!/bin/sh\necho 'pioneers-cli 0.3.0'\n").unwrap();
    let new_helper_sha = hex::encode(Sha256::digest(std::fs::read(&new_helper_src).unwrap()));

    // An upgraded 0.6.x data_dir: outdated 0.1.0 helper + valid r0vm 3.1.0 beside it.
    let data = temp_dir("update-data");
    let home = temp_dir("update-home");
    let helper_dest = bin_dir(&data).join("pioneers");
    let r0vm_dest = bin_dir(&data).join("r0vm");
    write_executable_script(&helper_dest, "#!/bin/sh\necho 'pioneers-cli 0.1.0'\n");
    write_executable_script(
        &r0vm_dest,
        "#!/bin/sh\n# keep-existing-r0vm-marker\necho 'risc0-r0vm 3.1.0'\n",
    );

    let mut cfg = test_cfg("http://127.0.0.1:9", "");
    cfg.prover_home = home.display().to_string();
    // Point prover_url at a non-existent file so any attempted r0vm re-download would fail!
    let plat = PlatformTools {
        helper_url: String::new(),
        helper_sha256: String::new(),
        prover_url: "file:///nonexistent/must-not-redownload-r0vm.tgz".to_owned(),
        prover_sha256: "a".repeat(64),
    };
    cfg.tools.darwin_arm64 = plat.clone();
    cfg.tools.linux_x86_64 = plat;

    let before = inspect_prover(&data, &cfg, None);
    assert!(before.helper_outdated);
    assert!(!before.ready);

    let mut core = PioneersCore::with_config(data.clone(), cfg.clone(), None);
    let args = json!({
        "bundled_helper": { "path": new_helper_src.display().to_string(), "sha256": new_helper_sha }
    })
    .to_string();
    let started: Value =
        serde_json::from_str(&core.start(&Caller::Host, "install", &args)).unwrap();
    assert_eq!(started["ok"], true, "start install failed: {started}");
    let done = wait_for_job(&mut core, started["job_id"].as_str().unwrap());
    assert_eq!(done["state"], "done", "update install failed: {done}");
    assert_eq!(done["words"], "Proving tools updated.");
    assert!(
        done["result"]["prover"]["how"]
            .as_str()
            .unwrap_or("")
            .starts_with("copied from"),
        "expected the existing r0vm to be copied into the shared folder: {done}"
    );

    // The old r0vm stays untouched; the shared folder got the same file; the helper was replaced
    // in one step, the old one kept as a backup.
    let r0vm_body = std::fs::read_to_string(&r0vm_dest).unwrap();
    assert!(r0vm_body.contains("# keep-existing-r0vm-marker"));
    let shared = shared_r0vm_path(&home);
    assert_eq!(std::fs::read_to_string(&shared).unwrap(), r0vm_body);
    assert!(bin_dir(&data).join("pioneers.0.1.0-bak").is_file());

    let after = inspect_prover(&data, &cfg, None);
    assert!(after.helper_installed);
    assert!(!after.helper_outdated);
    assert!(after.ready);
    assert_eq!(after.helper_version.as_deref(), Some("pioneers-cli 0.3.0"));
    assert_eq!(after.r0vm_version.as_deref(), Some("risc0-r0vm 3.1.0"));
    assert_eq!(after.r0vm_path.as_deref(), Some(shared.to_str().unwrap()));

    let _ = std::fs::remove_dir_all(&stage);
    let _ = std::fs::remove_dir_all(&data);
    let _ = std::fs::remove_dir_all(&home);
}

/// The shared prover (0.7.0): lookup order shared → Names Wallet → beside the helper / data bin;
/// a wrong-version or silent r0vm counts as missing; RISC0_SERVER_PATH still wins.
#[cfg(unix)]
#[test]
fn shared_prover_lookup_order_names_reuse_and_wrong_version() {
    use crate::prover::{bin_dir, find_r0vm_with, names_r0vm_path, shared_r0vm_path};

    let home = temp_dir("lookup-home");
    let data = temp_dir("lookup-data");
    let good = "#!/bin/sh\necho 'risc0-r0vm 3.1.0'\n";
    let own = bin_dir(&data).join("r0vm");
    let names = names_r0vm_path(&home);
    let shared = shared_r0vm_path(&home);
    let find = || find_r0vm_with(None, Some(&home), &data, None);

    assert_eq!(find(), None);
    write_executable_script(&own, good);
    assert_eq!(
        find(),
        Some(own.clone()),
        "an old install beside the helper still works"
    );
    write_executable_script(&names, good);
    assert_eq!(find(), Some(names.clone()), "Names Wallet's r0vm is reused");
    write_executable_script(&shared, good);
    assert_eq!(
        find(),
        Some(shared.clone()),
        "the shared folder comes first"
    );

    // Wrong versions and silent binaries count as missing.
    write_executable_script(&shared, "#!/bin/sh\necho 'risc0-r0vm 3.0.5' # older\n");
    assert_eq!(find(), Some(names.clone()));
    write_executable_script(&names, "#!/bin/sh\necho 'risc0-r0vm 3.1.01'\n");
    assert_eq!(find(), Some(own.clone()));
    write_executable_script(&own, "#!/bin/sh\nexit 0\n");
    assert_eq!(find(), None);
    write_executable_script(&own, "#!/bin/sh\necho 'risc0-r0vm 3.1.0'; exit 1\n");
    assert_eq!(find(), None, "a failing --version is missing");

    // No home folder: only the app's own places.
    write_executable_script(&own, good);
    assert_eq!(find_r0vm_with(None, None, &data, None), Some(own.clone()));

    // RISC0_SERVER_PATH must answer as r0vm 3.1.0 too (0.7.0): a stub that exits 1, or says
    // anything else, is not ready, with a plain reason.
    use crate::prover::{r0vm_problem, r0vm_rejected_with};
    let dev = data.join("dev-r0vm");
    let empty_home = temp_dir("lookup-empty-home");
    let empty_data = temp_dir("lookup-empty-data");
    let named =
        |p: &Path| find_r0vm_with(Some(p.as_os_str()), Some(&empty_home), &empty_data, None);
    for (script, says) in [
        (
            "#!/bin/sh\necho 'r0vm 3.1.0'\nexit 1\n",
            "didn't answer --version",
        ),
        ("#!/bin/sh\nexit 1\n", "didn't answer --version"),
        ("#!/bin/sh\necho anything\n", "not r0vm 3.1.0"),
        (
            "#!/bin/sh\necho 'r0vm 3.1.0 but not really'\n",
            "not r0vm 3.1.0",
        ),
        ("#!/bin/sh\necho 'cargo 3.1.0'\n", "not r0vm 3.1.0"),
    ] {
        write_executable_script(&dev, script);
        assert_eq!(named(&dev), None, "{script}");
        let why = r0vm_problem(&dev).unwrap();
        assert!(why.contains(says), "{script}: {why}");
        let rejected =
            r0vm_rejected_with(Some(dev.as_os_str()), Some(&empty_home), &empty_data, None);
        assert_eq!(rejected.as_deref(), Some(why.as_str()));
    }
    for good_line in ["r0vm 3.1.0", "risc0-r0vm 3.1.0", "3.1.0"] {
        write_executable_script(&dev, &format!("#!/bin/sh\necho '{good_line}'\n"));
        assert_eq!(named(&dev), Some(dev.clone()), "{good_line}");
        assert_eq!(r0vm_problem(&dev), None);
    }
    assert_eq!(
        r0vm_rejected_with(None, Some(&empty_home), &empty_data, None),
        None,
        "nothing there: just not installed"
    );
    // Readiness says why: the outside 0.8.2 test's stub that exits 1 is not ready.
    if !prover_env_set() {
        let stub_home = temp_dir("lookup-stub-home");
        let stub_data = temp_dir("lookup-stub-data");
        write_executable_script(
            &shared_r0vm_path(&stub_home),
            "#!/bin/sh\necho 'r0vm 3.1.0'\nexit 1\n",
        );
        write_executable_script(
            &bin_dir(&stub_data).join("pioneers"),
            "#!/bin/sh\necho 'pioneers-cli 0.4.0'\n",
        );
        let mut stub_cfg = test_cfg("http://127.0.0.1:9", "");
        stub_cfg.prover_home = stub_home.display().to_string();
        let info = crate::prover::inspect_prover(&stub_data, &stub_cfg, None);
        assert!(!info.ready, "{}", info.message);
        assert!(!info.r0vm_installed);
        assert!(
            info.message.contains("isn't ready")
                && info.message.contains("didn't answer --version"),
            "{}",
            info.message
        );
        let _ = std::fs::remove_dir_all(&stub_home);
        let _ = std::fs::remove_dir_all(&stub_data);
    }

    // A status from the core reports the shared path once it's good again.
    write_executable_script(&shared, good);
    let mut cfg = test_cfg("http://127.0.0.1:9", "");
    cfg.prover_home = home.display().to_string();
    write_executable_script(
        &bin_dir(&data).join("pioneers"),
        "#!/bin/sh\necho 'pioneers-cli 0.3.0'\n",
    );
    let info = crate::prover::inspect_prover(&data, &cfg, None);
    assert!(info.ready);
    assert_eq!(info.r0vm_path.as_deref(), Some(shared.to_str().unwrap()));

    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&data);
}

/// "Install proving tools" fills the shared folder from what's there: links win (a guard
/// wrapper), never towards `r0vm.real`; a link already at the shared path is never replaced.
#[cfg(unix)]
#[test]
fn shared_prover_adopts_the_guard_link_and_never_replaces_links() {
    use crate::prover::{
        adopt_shared_r0vm, bin_dir, names_r0vm_path, shared_r0vm_path, SharedProver,
    };
    use std::os::unix::fs::symlink;

    let good = "#!/bin/sh\necho 'risc0-r0vm 3.1.0'\n";

    // The Mini: the app's r0vm links to the guard wrapper; Names Wallet has a plain file.
    let home = temp_dir("adopt-home");
    let data = temp_dir("adopt-data");
    let guard_dir = home.join(".risc0/extensions/v3.1.0-cargo-risczero-aarch64-apple-darwin");
    let guard = guard_dir.join("r0vm");
    write_executable_script(&guard, good);
    write_executable_script(&guard_dir.join("r0vm.real"), good);
    std::fs::create_dir_all(bin_dir(&data)).unwrap();
    symlink(&guard, bin_dir(&data).join("r0vm")).unwrap();
    write_executable_script(&names_r0vm_path(&home), good);

    assert_eq!(
        adopt_shared_r0vm(&home, &data, None),
        Ok(SharedProver::Linked(guard.clone()))
    );
    let shared = shared_r0vm_path(&home);
    assert!(std::fs::symlink_metadata(&shared)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(std::fs::read_link(&shared).unwrap(), guard);
    assert_eq!(
        std::fs::read_link(bin_dir(&data).join("r0vm")).unwrap(),
        guard
    );
    assert_eq!(
        adopt_shared_r0vm(&home, &data, None),
        Ok(SharedProver::Kept)
    );

    // Links to r0vm.real (directly or through another link) are never used.
    let home2 = temp_dir("adopt-real-home");
    let data2 = temp_dir("adopt-real-data");
    let real = home2.join("ext/r0vm.real");
    write_executable_script(&real, good);
    std::fs::create_dir_all(bin_dir(&data2)).unwrap();
    symlink(&real, bin_dir(&data2).join("r0vm")).unwrap();
    assert_eq!(
        adopt_shared_r0vm(&home2, &data2, None),
        Ok(SharedProver::NeedsDownload)
    );
    let hop = home2.join("hop");
    symlink(&real, &hop).unwrap();
    std::fs::remove_file(bin_dir(&data2).join("r0vm")).unwrap();
    symlink(&hop, bin_dir(&data2).join("r0vm")).unwrap();
    assert_eq!(
        adopt_shared_r0vm(&home2, &data2, None),
        Ok(SharedProver::NeedsDownload)
    );
    assert!(std::fs::symlink_metadata(shared_r0vm_path(&home2)).is_err());

    // A link already at the shared path that gives the wrong version is left alone.
    let home3 = temp_dir("adopt-badlink-home");
    let data3 = temp_dir("adopt-badlink-data");
    let wrong = home3.join("wrong-r0vm");
    write_executable_script(&wrong, "#!/bin/sh\necho 'risc0-r0vm 3.0.5'\n");
    let shared3 = shared_r0vm_path(&home3);
    std::fs::create_dir_all(shared3.parent().unwrap()).unwrap();
    symlink(&wrong, &shared3).unwrap();
    write_executable_script(&bin_dir(&data3).join("r0vm"), good);
    let err = adopt_shared_r0vm(&home3, &data3, None).unwrap_err();
    assert!(err.contains("is a link"), "{err}");
    assert_eq!(std::fs::read_link(&shared3).unwrap(), wrong);

    for d in [&home, &data, &home2, &data2, &home3, &data3] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// The helper inside the package: checksum first, at least 0.3.0, a new file renamed over the old
/// one (kept as a backup), the same file or a newer one kept, a link never replaced.
#[cfg(unix)]
#[test]
fn bundled_helper_install_checks_and_keeps() {
    use crate::prover::{
        bin_dir, install_bundled_helper, shared_r0vm_path, BUNDLED_HELPER_MISMATCH,
        NO_BUNDLED_HELPER,
    };
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::PermissionsExt;

    let sha_of = |p: &Path| hex::encode(Sha256::digest(std::fs::read(p).unwrap()));
    let stage = temp_dir("bundled-stage");
    let src = stage.join("pioneers");
    std::fs::write(&src, "#!/bin/sh\necho 'pioneers-cli 0.3.0'\n").unwrap();
    let sha = sha_of(&src);

    // Wrong checksum, wrong file name: nothing installed.
    let data = temp_dir("bundled-data");
    assert_eq!(
        install_bundled_helper(&data, &src, &"0".repeat(64)),
        Err(BUNDLED_HELPER_MISMATCH.to_owned())
    );
    let other = stage.join("pioneers-cli");
    std::fs::copy(&src, &other).unwrap();
    assert_eq!(
        install_bundled_helper(&data, &other, &sha),
        Err(NO_BUNDLED_HELPER.to_owned())
    );
    let dest = bin_dir(&data).join("pioneers");
    assert!(!dest.exists());

    // Fresh: installed, same bytes, mode 755 (the package may not keep the exec bit).
    let v = install_bundled_helper(&data, &src, &sha).unwrap();
    assert_eq!(v["installed"], true, "{v}");
    assert_eq!(sha_of(&dest), sha);
    assert_eq!(
        std::fs::metadata(&dest).unwrap().permissions().mode() & 0o777,
        0o755
    );
    // Same file again: kept.
    let again = install_bundled_helper(&data, &src, &sha).unwrap();
    assert_eq!(again["installed"], false);
    assert_eq!(again["why"], "same");

    // An older helper is replaced and kept as a backup.
    write_executable_script(&dest, "#!/bin/sh\necho 'pioneers-cli 0.2.0'\n");
    let up = install_bundled_helper(&data, &src, &sha.to_ascii_uppercase()).unwrap();
    assert_eq!(up["installed"], true, "{up}");
    assert_eq!(up["previous"], "pioneers-cli 0.2.0");
    assert_eq!(sha_of(&dest), sha);
    assert!(bin_dir(&data).join("pioneers.0.2.0-bak").is_file());

    // A newer installed helper is kept.
    write_executable_script(&dest, "#!/bin/sh\necho 'pioneers-cli 0.9.0'\n");
    let newer = install_bundled_helper(&data, &src, &sha).unwrap();
    assert_eq!(newer["installed"], false);
    assert_eq!(newer["why"], "newer");

    // A bundled helper too old for this version is refused.
    let old_stage = temp_dir("bundled-old");
    let old_src = old_stage.join("pioneers");
    std::fs::write(&old_src, "#!/bin/sh\necho 'pioneers-cli 0.2.0'\n").unwrap();
    let data_old = temp_dir("bundled-old-data");
    let err = install_bundled_helper(&data_old, &old_src, &sha_of(&old_src)).unwrap_err();
    assert!(err.contains("0.3.0 or newer"), "{err}");
    assert!(!bin_dir(&data_old).join("pioneers").exists());
    let leftovers: Vec<_> = std::fs::read_dir(bin_dir(&data_old))
        .unwrap()
        .filter_map(|e| e.ok())
        .collect();
    assert!(leftovers.is_empty(), "no temporary file is left behind");

    // A link (a dev setup) is never replaced.
    let data_link = temp_dir("bundled-link-data");
    let dev = stage.join("dev-helper");
    write_executable_script(&dev, "#!/bin/sh\necho 'pioneers-cli 0.1.0'\n");
    std::fs::create_dir_all(bin_dir(&data_link)).unwrap();
    std::os::unix::fs::symlink(&dev, bin_dir(&data_link).join("pioneers")).unwrap();
    let kept = install_bundled_helper(&data_link, &src, &sha).unwrap();
    assert_eq!(kept["why"], "link");
    assert_eq!(
        std::fs::read_link(bin_dir(&data_link).join("pioneers")).unwrap(),
        dev
    );

    // Through the core, helper_only puts the helper in place and downloads nothing.
    let data_core = temp_dir("bundled-core-data");
    let home_core = temp_dir("bundled-core-home");
    let mut cfg = test_cfg("http://127.0.0.1:9", "");
    cfg.prover_home = home_core.display().to_string();
    let mut core = PioneersCore::with_config(data_core.clone(), cfg, None);
    let args = json!({
        "helper_only": true,
        "bundled_helper": { "path": src.display().to_string(), "sha256": sha }
    })
    .to_string();
    let started: Value =
        serde_json::from_str(&core.start(&Caller::Host, "install", &args)).unwrap();
    assert_eq!(started["ok"], true, "{started}");
    let done = wait_for_job(&mut core, started["job_id"].as_str().unwrap());
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["words"], "The helper is in place.");
    assert_eq!(sha_of(&bin_dir(&data_core).join("pioneers")), sha);
    assert!(std::fs::symlink_metadata(shared_r0vm_path(&home_core)).is_err());

    for d in [
        &stage, &data, &old_stage, &data_old, &data_link, &data_core, &home_core,
    ] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[cfg(unix)]
#[test]
fn collection_claim_refuses_a_collection_already_held() {
    use crate::collections::{CollectionsLocalState, HeldCopyRecord};
    use crate::jobs::ALREADY_HELD_MESSAGE;
    use crate::prover::bin_dir;

    // 0.7.1: the record is checked on chain, so the fake chain shows the copy in its holding.
    let def = "7hKAsv9WkB4Midctxxv5bppmyedBgM89FqGAuu1AZroi";
    let copy_bytes = encode_test_nft_copy(def, true);
    let rpc = spawn_http_server(move |_path, body| {
        let req: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        let p = &req["params"][0];
        let result = if p["account_id"] == "7EhLjaUVWQ9nhfRJ4iw6KXAKurYQonFEXhfiXeU2tPcC"
            && p["program_account_id"] == TEST_NFT
        {
            let mut states = serde_json::Map::new();
            states.insert(TEST_NFT.to_owned(), json!(copy_bytes.clone()));
            json!({ "data": { "actor_states": states } })
        } else {
            Value::Null
        };
        (
            200,
            json!({ "jsonrpc": "2.0", "id": 1, "result": result }).to_string(),
        )
    });
    let cfg = test_cfg(&rpc.url, "");
    let dir = temp_dir("col-claim-held");
    write_executable_script(
        &bin_dir(&dir).join("pioneers"),
        "#!/bin/sh\necho 'pioneers-cli 0.2.0'\n",
    );
    write_executable_script(
        &bin_dir(&dir).join("r0vm"),
        "#!/bin/sh\necho 'risc0-r0vm 3.1.0'\n",
    );
    let held = "BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH";
    let mut local = CollectionsLocalState::default();
    local.record_copy(HeldCopyRecord {
        config: held.to_owned(),
        definition: "7hKAsv9WkB4Midctxxv5bppmyedBgM89FqGAuu1AZroi".to_owned(),
        name: "Art".to_owned(),
        uri: "cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw".to_owned(),
        holding: "7EhLjaUVWQ9nhfRJ4iw6KXAKurYQonFEXhfiXeU2tPcC".to_owned(),
        copy_number: 3,
        tx: "ab".repeat(32),
        block: 1,
        ..Default::default()
    });
    local.save(&dir).unwrap();

    let mut core = PioneersCore::with_config(dir.clone(), cfg, None);
    for raw in [held.to_owned(), format!("Public/{held}")] {
        let args = json!({ "config": raw }).to_string();
        let res: Value =
            serde_json::from_str(&core.start(&Caller::Host, "collection_claim", &args)).unwrap();
        assert_eq!(res["ok"], false, "{raw}");
        assert_eq!(res["already_held"], true, "{raw}");
        assert_eq!(res["copy_number"], 3, "{raw}");
        assert_eq!(res["error"].as_str(), Some(ALREADY_HELD_MESSAGE), "{raw}");
    }

    // A chain that can't be read refuses with "couldn't check", never a second paid claim.
    let mut offline =
        PioneersCore::with_config(dir.clone(), test_cfg("http://127.0.0.1:9", ""), None);
    let args = json!({ "config": held }).to_string();
    let res: Value =
        serde_json::from_str(&offline.start(&Caller::Host, "collection_claim", &args)).unwrap();
    assert_eq!(res["ok"], false, "{res}");
    assert!(res.get("already_held").is_none(), "{res}");
    assert_eq!(res["error"], crate::jobs::HELD_CHECK_FAILED, "{res}");
    assert_eq!(CollectionsLocalState::load(&dir).copies.len(), 1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pasted_cid_skips_the_upload_limits_but_keeps_the_viewer_caps() {
    use crate::art::{
        encode_cid, verify_pasted_cid_with, COLLECTION_LEGACY_STORED_BYTES,
        COLLECTION_MAX_SOURCE_SIDE, MAX_SOURCE_SIDE,
    };
    use crate::config::DEFAULT_CHUNK_PROGRAMS;
    use sha2::{Digest as _, Sha256};

    let prog = DEFAULT_CHUNK_PROGRAMS[0].to_owned();
    let allowed = vec![prog.clone()];
    let stored = |file_bytes: &[u8]| {
        let root = synthetic_leaf_hash(0, file_bytes);
        let sha: [u8; 32] = Sha256::digest(file_bytes).into();
        let piece_msg = build_synthetic_piece_msg(&root, 0, 1, file_bytes);
        let (piece_hex, piece_b64) = build_synthetic_public_tx(&prog, &piece_msg);
        let piece_hash: [u8; 32] = hex::decode(&piece_hex).unwrap().try_into().unwrap();
        let manifest_msg = build_synthetic_v2_manifest_msg(
            &root,
            file_bytes.len() as u64,
            file_bytes.len() as u32,
            1,
            &sha,
            "art.png",
            "image/png",
            &[piece_hash],
            0,
            file_bytes.len() as u64,
        );
        let (manifest_hex, manifest_b64) = build_synthetic_public_tx(&prog, &manifest_msg);
        let manifest_hash: [u8; 32] = hex::decode(&manifest_hex).unwrap().try_into().unwrap();
        let mut map = std::collections::HashMap::new();
        map.insert(manifest_hex, json!([manifest_b64, 1]));
        map.insert(piece_hex, json!([piece_b64, 1]));
        (encode_cid(&manifest_hash), map)
    };

    // As wide as the viewer cap allows (2048 px, now also the upload limit).
    let wide_w = COLLECTION_MAX_SOURCE_SIDE;
    let wide = encode_tiny_png(wide_w, 2, &[10, 20, 30, 255].repeat((wide_w * 2) as usize));
    let (cid, map) = stored(&wide);
    let v = verify_pasted_cid_with(&cid, &allowed, |h| Ok(map.get(h).cloned())).unwrap();
    assert_eq!(v["source_width"], wide_w);
    assert_eq!(v["uri"].as_str().unwrap(), format!("cid://{cid}"));

    // Stored size over the old 256 KiB upload limit (noise does not compress), within the 4 MiB
    // viewer cap. (A single-piece fixture can't pass 1 MiB: the piece size caps it.)
    let side = 300u32;
    let mut x: u32 = 0x1234_5678;
    let noise: Vec<u8> = (0..side * side * 4)
        .map(|i| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            if i % 4 == 3 {
                255
            } else {
                (x >> 24) as u8
            }
        })
        .collect();
    let big = encode_tiny_png(side, side, &noise);
    assert!(
        big.len() as u64 > COLLECTION_LEGACY_STORED_BYTES,
        "{} bytes",
        big.len()
    );
    let (cid, map) = stored(&big);
    let v = verify_pasted_cid_with(&cid, &allowed, |h| Ok(map.get(h).cloned())).unwrap();
    assert_eq!(v["stored_size"].as_u64(), Some(big.len() as u64));

    // Past the viewer cap on width: still refused.
    let too_wide = MAX_SOURCE_SIDE + 1;
    let png = encode_tiny_png(too_wide, 1, &[0, 0, 0, 255].repeat(too_wide as usize));
    let (cid, map) = stored(&png);
    assert!(verify_pasted_cid_with(&cid, &allowed, |h| Ok(map.get(h).cloned())).is_err());
}

// ── 0.4.3: collection steps never pay or send twice ─────────────────────────

#[test]
fn faucet_funds_wait_needs_the_balance_not_just_the_tx() {
    use crate::jobs::wait_for_balance_with;
    let mut slept = Duration::ZERO;
    // Arrives on the third read.
    let mut reads = vec![Some(1), None, Some(10)].into_iter();
    assert!(wait_for_balance_with(
        10,
        Duration::from_secs(9),
        Duration::from_secs(3),
        || reads.next().flatten(),
        |d| slept += d
    ));
    assert_eq!(slept, Duration::from_secs(6));
    // Never arrives: gives up after the limit, without waiting longer.
    let mut slept = Duration::ZERO;
    assert!(!wait_for_balance_with(
        10,
        Duration::from_secs(9),
        Duration::from_secs(3),
        || Some(9),
        |d| slept += d
    ));
    assert_eq!(slept, Duration::from_secs(9));
}

#[test]
fn resumed_create_finds_a_collection_that_landed_late() {
    use crate::collections::{self, PendingCreateState};
    use crate::jobs::created_on_chain_with;

    let mint_prog = bs58::encode([0x11u8; 32]).into_string();
    let staging_bytes = [0x33u8; 32];
    let staging = bs58::encode(staging_bytes).into_string();
    let salt = [0x77u8; 32];
    let mut cfg = test_cfg("http://127.0.0.1:9", "http://127.0.0.1:9/faucet/pioneers");
    cfg.mint_program = mint_prog.clone();
    let config = collections::config_pda(&mint_prog, &salt, &staging_bytes).unwrap();
    let def = collections::definition_pda(&mint_prog, &salt, &staging_bytes).unwrap();
    let master = collections::master_pda(&mint_prog, &salt, &staging_bytes).unwrap();
    let creator = bs58::encode([0xA1u8; 32]).into_string();

    let mut pending = PendingCreateState::default();
    // No staging/salt saved yet: nothing to check.
    assert!(
        created_on_chain_with(&cfg, &pending, |_, _| panic!("no read expected"))
            .unwrap()
            .is_none()
    );

    pending.staging = Some(format!("Public/{staging}"));
    pending.salt = Some(hex::encode(salt));
    // Not on chain yet.
    let none = created_on_chain_with(&cfg, &pending, |a, p| {
        assert_eq!(a, config);
        assert_eq!(p, mint_prog);
        Ok(None)
    })
    .unwrap();
    assert!(none.is_none());

    // On chain: the resume skips init and reuses these addresses.
    let state = encode_test_mint_state(
        salt, &staging, &def, &master, 0, &creator, "Late", "cid://zz", 4, 0,
    );
    let found = created_on_chain_with(&cfg, &pending, |_, _| Ok(Some(state.clone())))
        .unwrap()
        .expect("found");
    assert_eq!(found.config, config);
    assert_eq!(found.definition, def);
    assert_eq!(found.master, master);

    // A failed read stops the resume instead of sending a second init.
    let err = created_on_chain_with(&cfg, &pending, |_, _| Err("timeout".to_owned()));
    assert!(err.unwrap_err().contains("Press Resume"));
}

#[test]
fn pending_create_without_funds_target_still_loads() {
    use crate::collections::CollectionsLocalState;
    let dir = temp_dir("col-pending-old");
    std::fs::create_dir_all(&dir).unwrap();
    // A 0.4.2 file: no funds_target field.
    std::fs::write(
        dir.join("collections_state.json"),
        r#"{"copies":[],"pending_create":{"name":"Old","copies":2,"picture_path":"","pasted_cid":"","step":"upload","faucet_tx":"aa"}}"#,
    )
    .unwrap();
    let st = CollectionsLocalState::load(&dir);
    let p = st.pending_create.expect("pending");
    assert_eq!(p.name, "Old");
    assert!(p.funds_target.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn late_claim_is_recorded_from_the_saved_holding() {
    use crate::jobs::{late_claim_record, JobRecord};
    let mut job = JobRecord {
        id: "collection_claim-1".to_owned(),
        op: "collection_claim".to_owned(),
        state: "not_seen_yet".to_owned(),
        step: "claiming".to_owned(),
        words: String::new(),
        tx: Some("ab".repeat(32)),
        block: None,
        result: json!({
            "config": "Cfg1", "definition": "Def1", "name": "Orbit",
            "uri": "cid://zz", "holding": "Hold1"
        }),
        error: None,
        started_ms: 0,
        updated_ms: 0,
    };
    let rec = late_claim_record(&job, &"ab".repeat(32), 77).expect("record");
    assert_eq!(rec.holding, "Hold1");
    assert_eq!(rec.config, "Cfg1");
    assert_eq!(rec.copy_number, 0);
    assert_eq!(rec.block, 77);
    job.result = json!({ "config": "Cfg1" });
    assert!(late_claim_record(&job, "t", 1).is_none());
}

#[test]
fn second_collection_step_is_refused_while_one_runs() {
    use crate::jobs::{JobRecord, JobStore, COLLECTION_BUSY_MESSAGE};
    let dir = temp_dir("col-busy");
    std::fs::create_dir_all(&dir).unwrap();
    let store = JobStore::load(dir.clone());
    store.insert(JobRecord {
        id: "collection_create-1".to_owned(),
        op: "collection_create".to_owned(),
        state: "running".to_owned(),
        step: "upload".to_owned(),
        words: String::new(),
        tx: None,
        block: None,
        result: Value::Null,
        error: None,
        started_ms: 1,
        updated_ms: 1,
    });
    let cfg = test_cfg("http://127.0.0.1:9", "http://127.0.0.1:9/faucet/pioneers");
    for op in ["collection_create", "collection_claim"] {
        let r = store.start_job(op, r#"{"config":"x"}"#, cfg.clone(), None);
        assert_eq!(r["ok"], false, "{op}");
        assert_eq!(r["error"], COLLECTION_BUSY_MESSAGE);
        assert_eq!(r["busy_job"], "collection_create-1");
        // 0.7.1 (finding 4): which step it is, so the app follows the right one.
        assert_eq!(r["busy_op"], "collection_create");
    }
    // 0.7.1 (finding 4): status names the running create even when a newer job of another op
    // (the helper check on open) is the newest active one. The core module keeps running while
    // the app's screen is reopened, so this is the same core's own job list.
    let mut core = PioneersCore::with_config(dir.clone(), cfg, None);
    core.jobs.insert(JobRecord {
        id: "collection_create-1".to_owned(),
        op: "collection_create".to_owned(),
        state: "running".to_owned(),
        step: "upload".to_owned(),
        words: "Storing picture 3 of 100…".to_owned(),
        tx: None,
        block: None,
        result: Value::Null,
        error: None,
        started_ms: 1,
        updated_ms: 1,
    });
    core.jobs.insert(JobRecord {
        id: "install-2".to_owned(),
        op: "install".to_owned(),
        state: "running".to_owned(),
        step: "checking".to_owned(),
        words: String::new(),
        tx: None,
        block: None,
        result: Value::Null,
        error: None,
        started_ms: 5,
        updated_ms: 5,
    });
    let st: Value = serde_json::from_str(&core.status()).unwrap();
    assert_eq!(st["collection_job"]["id"], "collection_create-1", "{st}");
    assert_eq!(st["collection_job"]["op"], "collection_create");
    assert_eq!(st["collection_job"]["state"], "running");
    assert_eq!(st["collection_job"]["words"], "Storing picture 3 of 100…");
    assert_eq!(
        st["active_job"]["id"], "install-2",
        "the newest active job is another op"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[cfg(unix)]
fn not_seen_collection_step_is_reused_not_resent() {
    use crate::jobs::{JobRecord, JobStore};
    use crate::prover::bin_dir;
    let dir = temp_dir("col-notseen");
    std::fs::create_dir_all(&dir).unwrap();
    write_executable_script(
        &bin_dir(&dir).join("pioneers"),
        "#!/bin/sh\necho 'pioneers-cli 0.3.0'\n",
    );
    // 0.8.0: a new claim needs the proving tools (following the unseen one doesn't).
    write_executable_script(
        &bin_dir(&dir).join("r0vm"),
        "#!/bin/sh\necho 'r0vm 3.1.0'\n",
    );
    let config_a = bs58::encode([0x71u8; 32]).into_string();
    let config_b = bs58::encode([0x72u8; 32]).into_string();
    let store = JobStore::load(dir.clone());
    // Saved without a holding (core 0.4.2 and older): it holds for a day.
    store.insert(JobRecord {
        id: "collection_claim-9".to_owned(),
        op: "collection_claim".to_owned(),
        state: "not_seen_yet".to_owned(),
        step: "claiming".to_owned(),
        words: String::new(),
        tx: Some("cd".repeat(32)),
        block: None,
        result: json!({ "config": config_a }),
        error: None,
        started_ms: 1,
        updated_ms: crate::jobs::now_ms(),
    });
    // The RPC is unreachable, so the tx stays unseen and the old job comes back.
    let cfg = test_cfg("http://127.0.0.1:9", "http://127.0.0.1:9/faucet/pioneers");
    let args_a = json!({ "config": config_a }).to_string();
    let r = store.start_job("collection_claim", &args_a, cfg.clone(), None);
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["job_id"], "collection_claim-9");
    assert_eq!(r["reused_not_seen_yet"], true);
    // 0.7.1: it no longer blocks claims of other collections.
    let args_b = json!({ "config": config_b }).to_string();
    let r = store.start_job("collection_claim", &args_b, cfg, None);
    assert_eq!(r["ok"], true, "{r}");
    assert_ne!(r["job_id"], "collection_claim-9", "{r}");
    assert_ne!(r["reused_not_seen_yet"], true, "{r}");
    for _ in 0..200 {
        if store.running_collection_job().is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn listed_collections_come_newest_first() {
    use crate::collections;
    let cfg = test_cfg("http://127.0.0.1:9", "http://127.0.0.1:9/faucet/pioneers");
    let a = bs58::encode([0x01u8; 32]).into_string();
    let b = bs58::encode([0x02u8; 32]).into_string();
    let entries = vec![json!({ "config": a }), json!({ "config": b })];
    let asked = Mutex::new(Vec::new());
    let _ = collections::verify_listed_entries_with(&cfg, &entries, |acct, _| {
        asked.lock().unwrap().push(acct.to_owned());
        Ok(None)
    });
    let mut asked = asked.into_inner().unwrap();
    asked.sort();
    let mut both = vec![a, b];
    both.sort();
    assert_eq!(asked, both);
    // Checked several at a time, but always answered in the order given.
    let slow_first = |ms: &u64| {
        std::thread::sleep(Duration::from_millis(*ms));
        *ms
    };
    assert_eq!(
        collections::in_parallel(&[60, 30, 0], slow_first),
        [60, 30, 0]
    );
}

#[test]
fn unchanging_collection_reads_are_cached_but_configs_are_not() {
    use crate::collections::cached_actor_state;
    use std::collections::BTreeSet;
    let fresh: BTreeSet<String> = ["CfgLive".to_owned()].into_iter().collect();
    let mut calls = 0;
    for _ in 0..3 {
        let got = cached_actor_state(&fresh, "DefStatic-test", "P", |_, _| {
            calls += 1;
            Ok(Some(vec![1, 2, 3]))
        })
        .unwrap();
        assert_eq!(got, Some(vec![1, 2, 3]));
    }
    assert_eq!(calls, 1);
    let mut cfg_calls = 0;
    for _ in 0..2 {
        let _ = cached_actor_state(&fresh, "CfgLive", "P", |_, _| {
            cfg_calls += 1;
            Ok(Some(vec![9]))
        });
    }
    assert_eq!(cfg_calls, 2);
    // A missing account is not cached: it may appear later.
    let mut miss_calls = 0;
    for _ in 0..2 {
        let _ = cached_actor_state(&fresh, "NotYet-test", "P", |_, _| {
            miss_calls += 1;
            Ok(None)
        });
    }
    assert_eq!(miss_calls, 2);
}

#[test]
fn picture_field_takes_an_lns_name() {
    assert_eq!(
        lns::name_from_input("jimoneer").as_deref(),
        Some("jimoneer")
    );
    assert_eq!(
        lns::name_from_input("@jimoneer").as_deref(),
        Some("jimoneer")
    );
    assert_eq!(
        lns::name_from_input("lns:jimoneer").as_deref(),
        Some("jimoneer")
    );
    assert_eq!(
        lns::name_from_input("LNS:JimOneer").as_deref(),
        Some("jimoneer")
    );
    assert_eq!(
        lns::name_from_input("@Pioneer0010").as_deref(),
        Some("pioneer0010")
    );
    assert!(lns::name_from_input("cid://jimoneer").is_none());
    assert!(
        lns::name_from_input("zz3MgqSM515M8ykdTyQxbbFNQeB5w2HksXo9RLDMspf56r2zK3nN5").is_none()
    );
    assert!(lns::name_from_input("@bad--name").is_none());
    assert!(lns::name_from_input("").is_none());
}

#[test]
fn profile_text_records_decode_like_the_names_seal_crate() {
    // Borsh Profile { name, account: Some, npk: None, vpk: [], texts: [cid, url] } + zero padding.
    fn s(out: &mut Vec<u8>, v: &str) {
        out.extend_from_slice(&(v.len() as u32).to_le_bytes());
        out.extend_from_slice(v.as_bytes());
    }
    let mut p = Vec::new();
    s(&mut p, "jimoneer");
    p.push(1);
    p.extend_from_slice(&[7u8; 32]);
    p.push(0);
    p.extend_from_slice(&0u32.to_le_bytes());
    p.extend_from_slice(&2u32.to_le_bytes());
    s(&mut p, "cid");
    s(
        &mut p,
        "zz3MgqSM515M8ykdTyQxbbFNQeB5w2HksXo9RLDMspf56r2zK3nN5",
    );
    s(&mut p, "url");
    s(&mut p, "https://example.com");
    p.resize(256, 0);
    let texts = lns::parse_profile_texts(&p, "jimoneer").expect("texts");
    assert_eq!(texts.len(), 2);
    assert_eq!(texts[0].0, "cid");
    assert_eq!(
        texts[0].1,
        "zz3MgqSM515M8ykdTyQxbbFNQeB5w2HksXo9RLDMspf56r2zK3nN5"
    );
    assert!(lns::parse_profile_texts(&p, "someone-else").is_none());
}

// ── 0.6.3: collection pictures: smooth scaling, bigger uploads, faucet pays by size ─────────

#[test]
fn smooth_scaling_averages_instead_of_picking_pixels() {
    use crate::art::{scale_nearest_fit, scale_smooth_fit};
    // A 64x64 fine checkerboard (black/white pixels) scaled to 16: nearest-neighbour keeps pure
    // black or white; the smooth filter averages to mid grey.
    let n = 64u32;
    let mut rgba = Vec::new();
    for y in 0..n {
        for x in 0..n {
            let v = if (x + y) % 2 == 0 { 0 } else { 255 };
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    }
    let (w, h, out) = scale_smooth_fit(n, n, &rgba, 16);
    assert_eq!((w, h), (16, 16));
    assert_eq!(out.len(), 16 * 16 * 4);
    let mid = &out[(8 * 16 + 8) * 4..(8 * 16 + 8) * 4 + 4];
    assert!((100..=155).contains(&mid[0]), "smooth pixel {mid:?}");
    assert_eq!(mid[3], 255);
    let (_, _, nn) = scale_nearest_fit(n, n, &rgba, 16);
    assert!(nn.chunks_exact(4).all(|p| p[0] == 0 || p[0] == 255));

    // Keeps aspect ratio; pictures that already fit come back unchanged; no 480 cap.
    let wide = vec![200u8; 2048 * 1024 * 4];
    let (ww, wh, _) = scale_smooth_fit(2048, 1024, &wide, 512);
    assert_eq!((ww, wh), (512, 256));
    let small = vec![9u8; 10 * 20 * 4];
    assert_eq!(
        scale_smooth_fit(10, 20, &small, 512),
        (10, 20, small.clone())
    );

    // Transparent pixels don't darken the edge of an opaque red area.
    let mut half = Vec::new();
    for _y in 0..8 {
        for x in 0..8 {
            if x < 4 {
                half.extend_from_slice(&[255, 0, 0, 255]);
            } else {
                half.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    let (_, _, sm) = scale_smooth_fit(8, 8, &half, 4);
    for p in sm.chunks_exact(4).filter(|p| p[3] > 32) {
        assert!(p[0] >= 200 && p[1] < 40, "fringe {p:?}");
    }
}

#[test]
fn collection_picture_limits_are_one_mib_and_2048_px() {
    use crate::art;
    assert_eq!(art::COLLECTION_MAX_STORED_BYTES, 1024 * 1024);
    assert_eq!(art::COLLECTION_MAX_SOURCE_SIDE, 2048);
    assert_eq!(art::COLLECTION_MAX_SIDE, 512);
    assert_eq!(art::COLLECTION_THUMB_SIDE, 160);
    assert_eq!(art::parse_collection_side_arg("").unwrap(), 160);
    assert_eq!(art::parse_collection_side_arg("9999").unwrap(), 512);
    assert!(art::parse_collection_side_arg("0").is_err());

    // A 1500 px picture is accepted now and previewed at the asked size.
    let dir = temp_dir("col-big-preview");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("big.png");
    let img = image::RgbaImage::from_pixel(1500, 900, image::Rgba([10, 200, 30, 255]));
    let mut bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut bytes, 1500, 900);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().unwrap();
        wr.write_image_data(img.as_raw()).unwrap();
    }
    std::fs::write(&path, &bytes).unwrap();
    let v = art::preview_local_picture(path.to_str().unwrap(), art::COLLECTION_THUMB_SIDE).unwrap();
    assert_eq!(v["source_width"], 1500);
    assert_eq!(v["width"], 160);
    assert_eq!(v["height"], 96);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn create_payout_grows_with_the_picture_and_old_faucets_stay_flat() {
    use crate::jobs::CreatePricing;
    // A faucet from 0.6.3 on: flat 15M floor, 6M + 21 per stored byte, up to 1 MiB.
    let new = CreatePricing::from_listing(&json!({
        "create_amount": "15000000",
        "create_overhead": "6000000",
        "create_per_byte": "21",
        "create_max_stored_bytes": "1048576"
    }));
    assert!(new.per_byte_offered);
    assert_eq!(new.need(0), 15_000_000);
    assert_eq!(new.need(256 * 1024), 15_000_000);
    assert_eq!(new.need(1024 * 1024), 6_000_000 + 21 * 1024 * 1024);
    assert!(new.faucet_covers(1024 * 1024));
    assert!(!new.faucet_covers(1024 * 1024 + 1));

    // An older faucet (flat 15M, no per-byte fields): pays only for what 15M covers.
    let old = CreatePricing::from_listing(&json!({ "create_amount": "15000000" }));
    assert!(!old.per_byte_offered);
    assert_eq!(old.need(0), 15_000_000);
    assert!(old.faucet_covers(256 * 1024));
    assert!(!old.faucet_covers(600 * 1024));
    // Listing unreachable: defaults.
    let none = CreatePricing::from_listing(&json!({ "ok": false }));
    assert_eq!(none.flat, crate::jobs::DEFAULT_COLLECTION_CREATE_AMOUNT);
}

#[test]
fn faucet_listing_passes_per_byte_pricing_and_create_sends_the_size() {
    let seen = Arc::new(Mutex::new(String::new()));
    let seen_bg = seen.clone();
    let f_srv = spawn_http_server(move |path, body| match path {
        "/faucet/pioneers/collections" => (
            200,
            json!({
                "collections": [],
                "create_amount": "15000000",
                "claim_amount": "5000000",
                "creates_per_account": "3",
                "create_overhead": "6000000",
                "create_per_byte": "21",
                "create_max_stored_bytes": "1048576"
            })
            .to_string(),
        ),
        "/faucet/pioneers/create" => {
            *seen_bg.lock().unwrap() = body.to_owned();
            (
                200,
                json!({ "account": "Bswb3UyeD1pUTaGiE6WvqwFpJZsQSEY1xhJePCDTHdvp",
                        "amount": "28020000", "tx": "22".repeat(32) })
                .to_string(),
            )
        }
        _ => (404, json!({ "error": "not found" }).to_string()),
    });
    let base = format!("{}/faucet/pioneers", f_srv.url);
    let list = crate::faucet::get_collections(&base);
    assert_eq!(list["create_per_byte"], "21");
    assert_eq!(list["create_max_stored_bytes"], "1048576");
    let cr = crate::faucet::post_create(
        &base,
        "Bswb3UyeD1pUTaGiE6WvqwFpJZsQSEY1xhJePCDTHdvp",
        1_000_000,
        0,
        "create-ask-1",
    );
    assert_eq!(cr["ok"], true);
    let sent: Value = serde_json::from_str(&seen.lock().unwrap()).unwrap();
    assert_eq!(sent["stored_bytes"], "1000000");
    // 0.7.1: the saved ask id goes along, so a repeat can be recognised.
    assert_eq!(sent["request_id"], "create-ask-1");
}

// ── 0.7.0: one picture per copy ───────────────────────────────────────────────

const LIST_CID_A: &str = "cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw";
const LIST_CID_B: &str = "cid://zz3MgqSM515M8ykdTyQxbbFNQeB5w2HksXo9RLDMspf56r2zK3nN5";

#[test]
fn art_list_parses_and_refuses_bad_lists() {
    use crate::artlist::*;

    let good = format!("{ART_LIST_MAGIC}\n{LIST_CID_A}\n{LIST_CID_B}\n");
    assert!(looks_like_art_list(good.as_bytes()));
    let parsed = parse_art_list(good.as_bytes(), Some(2)).unwrap();
    assert_eq!(parsed, vec![LIST_CID_A.to_owned(), LIST_CID_B.to_owned()]);
    // No final line end is fine too.
    let no_nl = format!("{ART_LIST_MAGIC}\n{LIST_CID_A}\n{LIST_CID_B}");
    assert_eq!(parse_art_list(no_nl.as_bytes(), Some(2)).unwrap(), parsed);
    // CRLF line ends.
    let crlf = format!("{ART_LIST_MAGIC}\r\n{LIST_CID_A}\r\n{LIST_CID_B}\r\n");
    assert!(looks_like_art_list(crlf.as_bytes()));
    assert_eq!(parse_art_list(crlf.as_bytes(), Some(2)).unwrap(), parsed);
    // Unknown count is accepted.
    assert_eq!(parse_art_list(good.as_bytes(), None).unwrap().len(), 2);

    // Bad magic.
    let bad_magic = format!("pioneers-art-list/v2\n{LIST_CID_A}\n");
    assert!(!looks_like_art_list(bad_magic.as_bytes()));
    assert!(parse_art_list(bad_magic.as_bytes(), None)
        .unwrap_err()
        .contains("not a picture list"));
    assert!(!looks_like_art_list(ART_LIST_MAGIC.as_bytes()));
    // Wrong count.
    let err = parse_art_list(good.as_bytes(), Some(3)).unwrap_err();
    assert!(
        err.contains("2 pictures but the collection has 3 copies"),
        "{err}"
    );
    // Bad cid.
    let bad_cid = format!("{ART_LIST_MAGIC}\n{LIST_CID_A}\ncid://zNOTACID\n");
    assert!(parse_art_list(bad_cid.as_bytes(), None)
        .unwrap_err()
        .contains("Picture 2"));
    let http = format!("{ART_LIST_MAGIC}\nhttps://example.com/a.png\n");
    assert!(parse_art_list(http.as_bytes(), None).is_err());
    // Blank line, two trailing line ends, magic only, not text.
    let blank = format!("{ART_LIST_MAGIC}\n{LIST_CID_A}\n\n{LIST_CID_B}\n");
    assert!(parse_art_list(blank.as_bytes(), None)
        .unwrap_err()
        .contains("empty"));
    let two_nl = format!("{ART_LIST_MAGIC}\n{LIST_CID_A}\n\n");
    assert!(parse_art_list(two_nl.as_bytes(), None).is_err());
    let only_magic = format!("{ART_LIST_MAGIC}\n");
    assert!(parse_art_list(only_magic.as_bytes(), None)
        .unwrap_err()
        .contains("no pictures"));
    assert!(parse_art_list(&[0xff, 0xfe, 0x00], None).is_err());
    // Too big (bytes) and too many entries.
    let mut huge = format!("{ART_LIST_MAGIC}\n").into_bytes();
    huge.resize(MAX_ART_LIST_BYTES + 1, b'a');
    assert!(parse_art_list(&huge, None).unwrap_err().contains("bytes"));
    let mut many = format!("{ART_LIST_MAGIC}\n");
    for _ in 0..=MAX_ART_LIST_ENTRIES {
        many.push_str(LIST_CID_A);
        many.push('\n');
    }
    assert!(many.len() <= MAX_ART_LIST_BYTES);
    assert!(parse_art_list(many.as_bytes(), None)
        .unwrap_err()
        .contains("more than 1000"));

    // Build is canonical and round-trips; 1,000 entries fit the byte cap.
    let built = build_art_list(&[LIST_CID_A.to_owned(), LIST_CID_B.to_owned()]).unwrap();
    assert_eq!(built, good);
    let thousand: Vec<String> = (0..MAX_ART_LIST_ENTRIES)
        .map(|_| LIST_CID_A.to_owned())
        .collect();
    let text = build_art_list(&thousand).unwrap();
    assert!(text.len() as u64 <= estimated_list_bytes(MAX_ART_LIST_ENTRIES));
    assert_eq!(
        parse_art_list(text.as_bytes(), Some(1000)).unwrap().len(),
        1000
    );
    assert!(build_art_list(&[]).is_err());
    assert!(build_art_list(&["nope".to_owned()]).is_err());
    let too_many: Vec<String> = (0..=MAX_ART_LIST_ENTRIES)
        .map(|_| LIST_CID_A.to_owned())
        .collect();
    assert!(build_art_list(&too_many).is_err());

    // Copy references.
    assert_eq!(split_copy_ref("cid://zX#7"), ("cid://zX", Some(7)));
    assert_eq!(split_copy_ref(" cid://zX "), ("cid://zX", None));
    assert_eq!(split_copy_ref("cid://zX#0"), ("cid://zX", Some(0)));
    assert_eq!(split_copy_ref("cid://zX#abc"), ("cid://zX", None));
    assert_eq!(pick_entry(&parsed, None).unwrap(), LIST_CID_A);
    // Copy number not known yet: no picture, never copy #1's.
    assert!(pick_entry(&parsed, Some(0)).is_err());
    assert_eq!(pick_entry(&parsed, Some(2)).unwrap(), LIST_CID_B);
    assert!(pick_entry(&parsed, Some(3))
        .unwrap_err()
        .contains("copy #3"));
}

/// A synthetic one-piece ChunkTech file under `program`: (cid, tx map).
fn synthetic_chunk_file(
    program: &str,
    bytes: &[u8],
    mime: &str,
) -> (String, std::collections::HashMap<String, Value>) {
    use crate::art::encode_cid;
    use sha2::{Digest as _, Sha256};
    let root = synthetic_leaf_hash(0, bytes);
    let sha: [u8; 32] = Sha256::digest(bytes).into();
    let piece_msg = build_synthetic_piece_msg(&root, 0, 1, bytes);
    let (piece_hex, piece_b64) = build_synthetic_public_tx(program, &piece_msg);
    let piece_hash: [u8; 32] = hex::decode(&piece_hex).unwrap().try_into().unwrap();
    let manifest_msg = build_synthetic_v2_manifest_msg(
        &root,
        bytes.len() as u64,
        bytes.len() as u32,
        1,
        &sha,
        "f",
        mime,
        &[piece_hash],
        0,
        bytes.len() as u64,
    );
    let (manifest_hex, manifest_b64) = build_synthetic_public_tx(program, &manifest_msg);
    let manifest_hash: [u8; 32] = hex::decode(&manifest_hex).unwrap().try_into().unwrap();
    let mut map = std::collections::HashMap::new();
    map.insert(manifest_hex, json!([manifest_b64, 1]));
    map.insert(piece_hex, json!([piece_b64, 1]));
    (encode_cid(&manifest_hash), map)
}

#[test]
fn per_copy_list_shows_copy_n_and_the_cover() {
    use crate::art::{collection_picture_with, fetch_chunk_art_with, ArtCache};
    use crate::config::DEFAULT_CHUNK_PROGRAMS;

    let prog = DEFAULT_CHUNK_PROGRAMS[0].to_owned();
    let allowed = vec![prog.clone()];
    let red = encode_tiny_png(4, 4, &[255, 0, 0, 255].repeat(16));
    let blue = encode_tiny_png(2, 2, &[0, 0, 255, 255].repeat(4));
    let (red_cid, mut map) = synthetic_chunk_file(&prog, &red, "image/png");
    let (blue_cid, blue_map) = synthetic_chunk_file(&prog, &blue, "image/png");
    map.extend(blue_map);
    let list_text = crate::artlist::build_art_list(&[red_cid.clone(), blue_cid.clone()]).unwrap();
    let (list_cid, list_map) = synthetic_chunk_file(&prog, list_text.as_bytes(), "text/plain");
    map.extend(list_map);

    let fetches = std::cell::Cell::new(0usize);
    let mut cache = ArtCache::default();
    let mut get = |h: &str| {
        fetches.set(fetches.get() + 1);
        Ok(map.get(h).cloned())
    };
    // Copy #2 shows line 2 (blue), copy #1 line 1, no number = the cover (line 1).
    let ((pic, _, _), pick) =
        collection_picture_with(&allowed, &mut cache, &format!("{list_cid}#2"), &mut get).unwrap();
    assert_eq!((pic.width, pic.height), (2, 2));
    assert_eq!(&pic.rgba[..4], &[0, 0, 255, 255]);
    let (_, n, count) = pick.unwrap();
    assert_eq!((n, count), (2, 2));
    let ((pic, _, _), pick) =
        collection_picture_with(&allowed, &mut cache, &format!("{list_cid}#1"), &mut get).unwrap();
    assert_eq!(&pic.rgba[..4], &[255, 0, 0, 255]);
    assert_eq!(pick.unwrap().1, 1);
    let ((pic, _, _), pick) =
        collection_picture_with(&allowed, &mut cache, &list_cid, &mut get).unwrap();
    assert_eq!((pic.width, pic.height), (4, 4));
    assert_eq!(pick.unwrap().1, 1);
    // No picture for copy #3.
    let err = collection_picture_with(&allowed, &mut cache, &format!("{list_cid}#3"), &mut get)
        .unwrap_err();
    assert!(err.contains("copy #3"), "{err}");
    // A one-picture cid ignores #N.
    let ((pic, _, _), pick) =
        collection_picture_with(&allowed, &mut cache, &format!("{red_cid}#9"), &mut get).unwrap();
    assert_eq!((pic.width, pic.height), (4, 4));
    assert!(pick.is_none());
    // The list and pictures came from the cache after the first read.
    let before = fetches.get();
    let _ =
        collection_picture_with(&allowed, &mut cache, &format!("{list_cid}#2"), &mut get).unwrap();
    assert_eq!(fetches.get(), before);

    // A list is not a picture where one picture is expected.
    let err = fetch_chunk_art_with(&list_cid, &allowed, |h| Ok(map.get(h).cloned())).unwrap_err();
    assert!(err.contains("list of pictures"), "{err}");
    // Text that isn't a list is still refused as not a picture.
    let (txt_cid, txt_map) = synthetic_chunk_file(&prog, b"hello there", "text/plain");
    let mut c2 = ArtCache::default();
    assert!(
        collection_picture_with(&allowed, &mut c2, &txt_cid, |h| Ok(txt_map.get(h).cloned()))
            .is_err()
    );
}

#[test]
fn cid_pixels_animates_gifs_and_leaves_stills_alone() {
    use crate::art::{cid_pixels_value, collection_picture_with, decode_image_rgba, ArtCache};
    use crate::config::DEFAULT_CHUNK_PROGRAMS;
    use base64::Engine as _;

    let prog = DEFAULT_CHUNK_PROGRAMS[0].to_owned();
    let allowed = vec![prog.clone()];
    let true_size = include_bytes!("testdata/anim-0001-40.gif").to_vec();
    let drawn_larger = include_bytes!("testdata/anim-ice-cave-400.gif").to_vec();
    let png = encode_tiny_png(4, 4, &[255, 0, 0, 255].repeat(16));
    let mut still_gif = Vec::new();
    {
        let mut enc = gif::Encoder::new(&mut still_gif, 2, 2, &[0, 0, 0, 255, 0, 0]).unwrap();
        enc.write_frame(&gif::Frame::from_indexed_pixels(
            2,
            2,
            vec![1, 1, 1, 1],
            None,
        ))
        .unwrap();
    }
    // Over the 256 KiB animation cap (bytes after the trailer): the still, as before.
    let mut padded = true_size.clone();
    padded.resize(300 * 1024, 0);

    let mut map = std::collections::HashMap::new();
    let mut add = |bytes: &[u8], mime: &str| {
        let (cid, m) = synthetic_chunk_file(&prog, bytes, mime);
        map.extend(m);
        cid
    };
    let gif40 = add(&true_size, "image/gif");
    let gif400 = add(&drawn_larger, "image/gif");
    let png_cid = add(&png, "image/png");
    let still = add(&still_gif, "image/gif");
    let big = add(&padded, "image/gif");
    let list_text = crate::artlist::build_art_list(&[gif40.clone(), png_cid.clone()]).unwrap();
    let list = add(list_text.as_bytes(), "text/plain");

    let mut cache = ArtCache::default();
    let mut ask = |cid: &str, side: u32| {
        let ((art, sw, sh), pick) =
            collection_picture_with(&allowed, &mut cache, cid, |h| Ok(map.get(h).cloned()))
                .unwrap();
        cid_pixels_value(
            &mut cache,
            format!("{cid}/{side}"),
            side,
            &art,
            (sw, sh),
            pick,
        )
    };
    let rgba = |v: &serde_json::Value| {
        base64::engine::general_purpose::STANDARD
            .decode(v["rgba_b64"].as_str().unwrap())
            .unwrap()
    };

    let (_, _, _, first40) = decode_image_rgba(&true_size).unwrap();
    for side in [160, 512, 160] {
        let v = ask(&gif40, side);
        let anim = &v["anim"];
        assert!(anim["atlas"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,"));
        assert_eq!(
            (anim["frame_width"].as_u64(), anim["frame_height"].as_u64()),
            (Some(40), Some(40))
        );
        assert_eq!(
            anim["delays_ms"].as_array().unwrap().len() as u64,
            anim["frames"].as_u64().unwrap()
        );
        // The still beside it is the first frame, unchanged at 40 × 40.
        assert_eq!(
            (v["width"].as_u64(), v["height"].as_u64()),
            (Some(40), Some(40))
        );
        assert_eq!(rgba(&v), first40);
        assert_eq!(v["source_width"], 40);
    }
    // Drawn 10 times larger: the same 40 × 40 frames; the still is the first one, sharp.
    let v = ask(&gif400, 160);
    assert_eq!(v["anim"]["pixel"], 10);
    assert_eq!(
        (v["width"].as_u64(), v["source_width"].as_u64()),
        (Some(40), Some(400))
    );
    // Stills: no anim, the same reply as before 0.8.2.
    for cid in [&png_cid, &still, &big] {
        let v = ask(cid, 160);
        assert!(v.get("anim").is_none(), "{cid}");
        assert!(v["width"].as_u64().unwrap() > 0);
    }
    assert_eq!(ask(&png_cid, 160)["width"], 4);
    assert_eq!(ask(&big, 160)["width"], 40);
    // A per-copy list: copy #1 is the GIF (animated), copy #2 the PNG.
    assert!(ask(&format!("{list}#1"), 160).get("anim").is_some());
    assert!(ask(&format!("{list}#2"), 160).get("anim").is_none());
}

/// Writes the app's stub pictures for animated pictures (qml/stub_anim_pixels.mjs) from real GIFs
/// through the real cid_pixels path, when `PIONEERS_STUB_ANIM_DIR` (the GIFs) and
/// `PIONEERS_STUB_ANIM_OUT` (the .mjs to write) are set. Does nothing otherwise.
#[test]
fn stub_anim_fixtures() {
    use crate::art::{cid_pixels_value, collection_picture_with, ArtCache};
    use crate::config::DEFAULT_CHUNK_PROGRAMS;
    let (Ok(dir), Ok(out)) = (
        std::env::var("PIONEERS_STUB_ANIM_DIR"),
        std::env::var("PIONEERS_STUB_ANIM_OUT"),
    ) else {
        return;
    };
    let prog = DEFAULT_CHUNK_PROGRAMS[0].to_owned();
    let allowed = vec![prog.clone()];
    let mut cache = ArtCache::default();
    let mut text = String::from(
        "// SPDX-License-Identifier: MIT OR Apache-2.0\n// Stub pictures for animated pictures (0.8.2): five Santa Run Christmas pictures (40 × 40, 24\n// frames), as the core's cid_pixels answers them. Written by the core test `stub_anim_fixtures`\n// (tests.rs); don't edit by hand.\n\nexport var STUB_ANIM_URIS = [",
    );
    let mut values = Vec::new();
    for name in ["0001", "0002", "0003", "0005", "0007"] {
        let bytes = std::fs::read(format!("{dir}/{name}.gif")).expect("a stub GIF");
        let (cid, map) = synthetic_chunk_file(&prog, &bytes, "image/gif");
        let ((art, sw, sh), pick) =
            collection_picture_with(&allowed, &mut cache, &cid, |h| Ok(map.get(h).cloned()))
                .unwrap();
        let v = cid_pixels_value(&mut cache, format!("{cid}/160"), 160, &art, (sw, sh), pick);
        assert!(v.get("anim").is_some(), "{name} animates");
        values.push((format!("cid://{cid}"), v));
    }
    let uris: Vec<String> = values.iter().map(|(c, _)| format!("{c:?}")).collect();
    text.push_str(&uris.join(", "));
    text.push_str("]\n\nexport var STUB_ANIM_PIXELS = {\n");
    for (i, (cid, v)) in values.iter().enumerate() {
        let sep = if i + 1 < values.len() { "," } else { "" };
        text.push_str(&format!("    {cid:?}: {v}{sep}\n"));
    }
    text.push_str("}\n");
    std::fs::write(&out, text).expect("write the stub pictures");
}

#[test]
fn copy_pda_vector_matches_mint_core_and_records_decode_strictly() {
    use crate::collections::{copy_pda, decode_copy_record, read_copy_number_with};

    let mint = bs58::encode([0x11u8; 32]).into_string();
    let cfg = bs58::encode([0x22u8; 32]).into_string();
    let hold = bs58::encode([0x33u8; 32]).into_string();
    let other = bs58::encode([0x44u8; 32]).into_string();
    // Same vector as the helper's `copy_pda_matches_the_app_core_vector` (mint_core::copy_pda).
    assert_eq!(
        copy_pda(&mint, &cfg, &hold).unwrap(),
        "8RdrfSJRAs1gSrExweuqAAZNyiYP96UmDXf1vzomLDBC"
    );
    let record = |version: u8, c: [u8; 32], h: [u8; 32], n: u64| {
        let mut out = vec![version];
        out.extend_from_slice(&c);
        out.extend_from_slice(&h);
        out.extend_from_slice(&n.to_le_bytes());
        out
    };
    let raw = record(1, [0x22; 32], [0x33; 32], 7);
    assert_eq!(raw.len(), 73);
    assert_eq!(decode_copy_record(&raw, &cfg, &hold), Some(7));
    assert_eq!(decode_copy_record(&raw, &other, &hold), None);
    assert_eq!(decode_copy_record(&raw, &cfg, &other), None);
    assert_eq!(decode_copy_record(&raw[..72], &cfg, &hold), None);
    assert_eq!(
        decode_copy_record(&record(2, [0x22; 32], [0x33; 32], 7), &cfg, &hold),
        None
    );
    assert_eq!(
        decode_copy_record(&record(1, [0x22; 32], [0x33; 32], 0), &cfg, &hold),
        None
    );

    let addr = copy_pda(&mint, &cfg, &hold).unwrap();
    let n = read_copy_number_with(&mint, &cfg, &hold, |a, p| {
        assert_eq!(p, mint);
        Ok((a == addr).then(|| raw.clone()))
    });
    assert_eq!(n, Some(7));
    assert_eq!(
        read_copy_number_with(&mint, &cfg, &hold, |_, _| Ok(None)),
        None
    );
    assert_eq!(
        read_copy_number_with(&mint, &cfg, &hold, |_, _| Err("down".to_owned())),
        None
    );
}

#[test]
fn collections_verify_under_mint_v2_only_when_it_is_set() {
    use crate::collections;

    let v1 = bs58::encode([0x11u8; 32]).into_string();
    let v2 = bs58::encode([0x12u8; 32]).into_string();
    let room_prog = bs58::encode([0x22u8; 32]).into_string();
    let nft_prog = bs58::encode([0xAAu8; 32]).into_string();
    let staging_bytes = [0x33u8; 32];
    let staging = bs58::encode(staging_bytes).into_string();
    let creator = bs58::encode([0xA1u8; 32]).into_string();
    let salt = [0x77u8; 32];
    let uri = format!("{LIST_CID_A}");

    let mut store: std::collections::HashMap<(String, String), Vec<u8>> =
        std::collections::HashMap::new();
    let mut marker = vec![1u8];
    marker.extend_from_slice(&[0x51u8; 32]);
    marker.extend_from_slice(&1_797_500_012_345u64.to_le_bytes());
    store.insert(
        (
            collections::actor_marker_pda(&room_prog, &creator).unwrap(),
            room_prog.clone(),
        ),
        marker,
    );
    let mut add = |mint: &str, salt: [u8; 32], name: &str| {
        let c = collections::config_pda(mint, &salt, &staging_bytes).unwrap();
        let d = collections::definition_pda(mint, &salt, &staging_bytes).unwrap();
        let m = collections::master_pda(mint, &salt, &staging_bytes).unwrap();
        store.insert(
            (c.clone(), mint.to_owned()),
            encode_test_mint_state(salt, &staging, &d, &m, 0, &creator, name, &uri, 4, 2),
        );
        store.insert((d, nft_prog.clone()), encode_test_nft_def(name, 4, &uri));
        c
    };
    let old_cfg = add(&v1, salt, "Old");
    let new_cfg = add(&v2, [0x78u8; 32], "New");
    // A config made by v2 but stored under v1 (wrong program) must not pass.
    let fake = collections::config_pda(&v2, &[0x79u8; 32], &staging_bytes).unwrap();
    let fake_def = collections::definition_pda(&v2, &[0x79u8; 32], &staging_bytes).unwrap();
    let fake_master = collections::master_pda(&v2, &[0x79u8; 32], &staging_bytes).unwrap();
    store.insert(
        (fake.clone(), v1.clone()),
        encode_test_mint_state(
            [0x79u8; 32],
            &staging,
            &fake_def,
            &fake_master,
            0,
            &creator,
            "Fake",
            &uri,
            4,
            0,
        ),
    );

    let mut cfg = test_cfg("http://127.0.0.1:9", "http://127.0.0.1:9/faucet/pioneers");
    cfg.mint_program = v1.clone();
    cfg.room_program = room_prog.clone();
    cfg.nft_program = nft_prog.clone();
    let view = |a: &str, p: &str| Ok(store.get(&(a.to_owned(), p.to_owned())).cloned());

    // v2 empty: 0.6.3 behaviour, the v2 collection is not found.
    assert!(cfg.mint_program_v2.is_empty());
    let old = collections::verify_collection_with(&cfg, &old_cfg, "", view).unwrap();
    assert_eq!(old.mint_program, v1);
    assert!(!old.records_copies);
    assert!(collections::verify_collection_with(&cfg, &new_cfg, "", view).is_err());
    assert!(collections::verify_collection_with(&cfg, &fake, "", view).is_err());
    let offer = collections::per_copy_offer(&cfg, &json!({ "create_per_picture": "1" }), true);
    assert_eq!(offer["available"], false);

    // v2 set: both verify, each under its own program; v2 records copies.
    cfg.mint_program_v2 = v2.clone();
    let old = collections::verify_collection_with(&cfg, &old_cfg, "", view).unwrap();
    assert!(!old.records_copies);
    let new = collections::verify_collection_with(&cfg, &new_cfg, "", view).unwrap();
    assert_eq!(new.mint_program, v2);
    assert!(new.records_copies);
    assert_eq!((new.copies, new.minted), (3, 2));
    assert!(collections::verify_collection_with(&cfg, &fake, "", view).is_err());
    let check = collections::verify_listed_entries_with(
        &cfg,
        &[
            json!({ "config": old_cfg }),
            json!({ "config": new_cfg }),
            json!({ "config": fake }),
        ],
        view,
    );
    assert_eq!(check.verified.len(), 2);
    assert_eq!((check.dropped, check.unreachable), (1, 0));

    // The add form offers one picture per copy only with v2 + helper 0.3.0 + faucet prices.
    let priced = json!({ "create_per_picture": "1000000", "create_max_paid_pictures": "100" });
    assert_eq!(
        collections::per_copy_offer(&cfg, &priced, true)["available"],
        true
    );
    assert_eq!(
        collections::per_copy_offer(&cfg, &priced, false)["available"],
        false
    );
    assert_eq!(
        collections::per_copy_offer(&cfg, &json!({}), true)["available"],
        false
    );
    assert_eq!(
        collections::per_copy_offer(&cfg, &priced, true)["max_pictures"],
        1000
    );
}

#[test]
fn per_copy_pricing_splits_faucet_and_creator_at_100_pictures() {
    use crate::jobs::{lez_words, per_copy_shortfall, CreatePricing};

    let listing = json!({
        "create_amount": "15000000",
        "create_overhead": "2000000",
        "create_per_byte": "21",
        "create_max_stored_bytes": "1048576",
        "create_per_picture": "1000000",
        "create_max_paid_pictures": "100"
    });
    let p = CreatePricing::from_listing(&listing);
    assert_eq!(p.per_picture, Some(1_000_000));
    assert_eq!(p.max_paid_pictures, 100);

    // 10 pictures of 1,000 bytes: the faucet pays all of it.
    let ten = p.per_copy_cost(&[1_000; 10]).unwrap();
    assert_eq!(
        (ten.pictures, ten.paid_pictures, ten.creator_share),
        (10, 10, 0)
    );
    let list = crate::artlist::estimated_list_bytes(10);
    assert_eq!(ten.faucet_stored, 10_000 + list);
    assert_eq!(
        ten.faucet_need,
        (2_000_000u128 + 10 * 1_000_000 + 21 * u128::from(10_000 + list)).max(15_000_000)
    );
    assert_eq!(per_copy_shortfall(&ten, 0), None);

    // 150 pictures: the faucet pays for 100, the creator for the other 50.
    let mut sizes = vec![1_000u64; 100];
    sizes.extend(vec![2_000u64; 50]);
    let big = p.per_copy_cost(&sizes).unwrap();
    assert_eq!(big.paid_pictures, 100);
    assert_eq!(
        big.faucet_stored,
        100_000 + crate::artlist::estimated_list_bytes(150)
    );
    assert_eq!(big.creator_share, 50 * (1_000_000 + 21 * 2_000));
    let words = per_copy_shortfall(&big, 1_000).unwrap();
    assert!(words.contains("pays for 100 pictures"), "{words}");
    assert!(words.contains("Pictures 101 to 150"), "{words}");
    assert!(words.contains("52,100,000 LEZ"), "{words}");
    assert!(words.contains("holds 1,000 LEZ"), "{words}");
    assert!(words.contains("Add 52,099,000 LEZ more"), "{words}");
    assert_eq!(per_copy_shortfall(&big, big.creator_share), None);
    assert_eq!(lez_words(1_234_567), "1,234,567 LEZ");
    assert_eq!(lez_words(0), "0 LEZ");
    assert_eq!(lez_words(100), "100 LEZ");

    // A faucet from before 0.7.0 doesn't price pictures: no per-copy create.
    let old = CreatePricing::from_listing(&json!({
        "create_amount": "15000000",
        "create_overhead": "2000000",
        "create_per_byte": "21",
        "create_max_stored_bytes": "1048576"
    }));
    assert!(old.per_copy_cost(&[1_000; 3]).is_none());
}

#[test]
fn v2_late_claims_and_old_records_get_their_copy_number() {
    use crate::collections::{copy_pda, fill_missing_copy_numbers_with, HeldCopyRecord};
    use crate::jobs::{late_claim_record, JobRecord};

    let mint = bs58::encode([0x11u8; 32]).into_string();
    let cfg_id = bs58::encode([0x22u8; 32]).into_string();
    let hold = bs58::encode([0x33u8; 32]).into_string();
    let job = JobRecord {
        id: "collection_claim-2".to_owned(),
        op: "collection_claim".to_owned(),
        state: "not_seen_yet".to_owned(),
        step: "claiming".to_owned(),
        words: String::new(),
        tx: Some("cd".repeat(32)),
        block: None,
        result: json!({
            "config": cfg_id, "definition": "Def1", "name": "Orbit", "uri": LIST_CID_A,
            "holding": hold, "mint_program": mint, "records_copies": true
        }),
        error: None,
        started_ms: 0,
        updated_ms: 0,
    };
    let rec = late_claim_record(&job, &"cd".repeat(32), 9).unwrap();
    assert!(rec.records_copies);
    assert_eq!(rec.mint_program, mint);
    assert_eq!(rec.copy_number, 0);

    let mut net = test_cfg("http://127.0.0.1:9", "http://127.0.0.1:9/faucet/pioneers");
    net.mint_program_v2 = mint.clone();
    let mut raw = vec![1u8];
    raw.extend_from_slice(&[0x22; 32]);
    raw.extend_from_slice(&[0x33; 32]);
    raw.extend_from_slice(&5u64.to_le_bytes());
    let addr = copy_pda(&mint, &cfg_id, &hold).unwrap();
    let mut copies = vec![
        rec.clone(),
        HeldCopyRecord {
            copy_number: 0,
            records_copies: false,
            ..rec.clone()
        },
    ];
    let changed = fill_missing_copy_numbers_with(&net, &mut copies, |a, p| {
        assert_eq!(p, mint);
        Ok((a == addr).then(|| raw.clone()))
    });
    assert!(changed);
    assert_eq!(copies[0].copy_number, 5);
    assert_eq!(copies[1].copy_number, 0, "a v1 copy is left alone");
    assert!(!fill_missing_copy_numbers_with(
        &net,
        &mut copies,
        |_, _| Ok(None)
    ));

    // Records written by 0.6.3 (no new fields) still load.
    let old: HeldCopyRecord = serde_json::from_value(json!({
        "config": "C", "definition": "D", "name": "N", "uri": "u", "holding": "H",
        "copy_number": 2, "tx": "t", "block": 1
    }))
    .unwrap();
    assert!(!old.records_copies);
    assert!(old.mint_program.is_empty());
}

#[test]
fn per_copy_create_is_refused_while_mint_v2_is_empty() {
    let dir = temp_dir("col-percopy-off");
    let helper = write_fake_helper(&dir, true, "ok");
    let mut cfg = test_cfg("http://127.0.0.1:9", "http://127.0.0.1:9/faucet/pioneers");
    assert!(cfg.mint_program_v2.is_empty());
    let args = json!({
        "name": "Faces", "copies": "2", "pictures": ["/tmp/a.png", "/tmp/b.png"]
    })
    .to_string();
    let mut core = PioneersCore::with_config(dir.clone(), cfg.clone(), Some(helper.clone()));
    let reply: Value =
        serde_json::from_str(&core.start(&Caller::Host, "collection_create", &args)).unwrap();
    assert_eq!(reply["ok"], false, "{reply}");
    assert!(
        reply["error"].as_str().unwrap().contains("isn't available"),
        "{reply}"
    );
    let st = crate::collections::CollectionsLocalState::load(&dir);
    assert!(st.pending_create.is_none());

    // With v2 set, the count must match the copies.
    cfg.mint_program_v2 = bs58::encode([0x12u8; 32]).into_string();
    let mut core = PioneersCore::with_config(dir.clone(), cfg, Some(helper));
    let three = json!({
        "name": "Faces", "copies": "3", "pictures": ["/tmp/a.png", "/tmp/b.png"]
    })
    .to_string();
    let reply: Value =
        serde_json::from_str(&core.start(&Caller::Host, "collection_create", &three)).unwrap();
    assert_eq!(reply["ok"], false, "{reply}");
    assert!(
        reply["error"]
            .as_str()
            .unwrap()
            .contains("2 pictures for 3 copies"),
        "{reply}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn old_pending_create_state_still_loads() {
    let p: crate::collections::PendingCreateState = serde_json::from_value(json!({
        "name": "Art", "copies": 3, "picture_path": "/tmp/a.png", "pasted_cid": "",
        "step": "upload", "faucet_tx": null, "cid": null, "uri": null, "piece_txs": {},
        "staging": null, "salt": null, "config": null, "definition": null, "master": null,
        "init_tx": null
    }))
    .unwrap();
    assert!(p.mint_program.is_none());
    assert!(p.pictures.is_empty());
    assert!(p.picture_uris.is_empty());
}

#[test]
fn faucet_listing_passes_per_picture_prices_and_create_sends_the_count() {
    let seen = Arc::new(Mutex::new(String::new()));
    let seen_bg = seen.clone();
    let f_srv = spawn_http_server(move |path, body| match path {
        "/faucet/pioneers/collections" => (
            200,
            json!({
                "collections": [],
                "create_amount": "15000000",
                "claim_amount": "5000000",
                "creates_per_account": "3",
                "create_overhead": "6000000",
                "create_per_byte": "21",
                "create_max_stored_bytes": "1048576",
                "create_per_picture": "1000000",
                "create_max_paid_pictures": "100",
                "create_max_picture_stored_bytes": "262144"
            })
            .to_string(),
        ),
        "/faucet/pioneers/create" => {
            *seen_bg.lock().unwrap() = body.to_owned();
            (
                200,
                json!({ "account": TEST_PUB, "amount": "28020000", "tx": "22".repeat(32) })
                    .to_string(),
            )
        }
        _ => (404, json!({ "error": "not found" }).to_string()),
    });
    let base = format!("{}/faucet/pioneers", f_srv.url);
    let list = crate::faucet::get_collections(&base);
    assert_eq!(list["create_per_picture"], "1000000");
    assert_eq!(list["create_max_paid_pictures"], "100");
    assert_eq!(list["create_max_picture_stored_bytes"], "262144");
    let pricing = crate::jobs::CreatePricing::from_listing(&list);
    assert_eq!(pricing.per_picture, Some(1_000_000));
    let mut cfg = test_cfg("http://127.0.0.1:9", &base);
    cfg.mint_program_v2 = bs58::encode([0x12u8; 32]).into_string();
    assert_eq!(
        crate::collections::per_copy_offer(&cfg, &list, true)["available"],
        true
    );
    // A per-copy create sends the count; a one-picture create sends what 0.6.3 sent.
    let cr = crate::faucet::post_create(&base, TEST_PUB, 120_000, 3, "");
    assert_eq!(cr["ok"], true);
    let sent: Value = serde_json::from_str(&seen.lock().unwrap()).unwrap();
    assert_eq!(sent["pictures"], "3");
    assert_eq!(sent["stored_bytes"], "120000");
    let _ = crate::faucet::post_create(&base, TEST_PUB, 120_000, 0, "");
    let sent: Value = serde_json::from_str(&seen.lock().unwrap()).unwrap();
    assert!(sent.get("pictures").is_none());
}

#[cfg(unix)]
#[test]
fn v2_claims_and_per_copy_creates_refuse_an_older_helper_before_spending() {
    use crate::collections;
    use crate::prover::{bin_dir, PER_COPY_HELPER_MESSAGE};

    let v2 = bs58::encode([0x12u8; 32]).into_string();
    let staging_bytes = [0x33u8; 32];
    let staging = bs58::encode(staging_bytes).into_string();
    let creator = bs58::encode([0xA1u8; 32]).into_string();
    let salt = [0x78u8; 32];
    let cfg_id = collections::config_pda(&v2, &salt, &staging_bytes).unwrap();
    let def = collections::definition_pda(&v2, &salt, &staging_bytes).unwrap();
    let master = collections::master_pda(&v2, &salt, &staging_bytes).unwrap();
    let mut chain: std::collections::HashMap<(String, String), Vec<u8>> =
        std::collections::HashMap::new();
    chain.insert(
        (cfg_id.clone(), v2.clone()),
        encode_test_mint_state(
            salt, &staging, &def, &master, 0, &creator, "Faces", LIST_CID_A, 4, 1,
        ),
    );
    chain.insert(
        (def.clone(), TEST_NFT.to_owned()),
        encode_test_nft_def("Faces", 4, LIST_CID_A),
    );
    let mut marker = vec![1u8];
    marker.extend_from_slice(&[0x51u8; 32]);
    marker.extend_from_slice(&1_797_500_012_345u64.to_le_bytes());
    chain.insert(
        (
            collections::actor_marker_pda(TEST_ROOM, &creator).unwrap(),
            TEST_ROOM.to_owned(),
        ),
        marker,
    );
    let rpc = spawn_http_server(move |_path, body| {
        let req: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        let p = &req["params"][0];
        let key = (
            p["account_id"].as_str().unwrap_or("").to_owned(),
            p["program_account_id"].as_str().unwrap_or("").to_owned(),
        );
        let result = match chain.get(&key) {
            Some(bytes) => {
                let mut states = serde_json::Map::new();
                states.insert(key.1.clone(), json!(bytes));
                json!({ "data": { "actor_states": states } })
            }
            None => Value::Null,
        };
        (
            200,
            json!({ "jsonrpc": "2.0", "id": 1, "result": result }).to_string(),
        )
    });
    let faucet = spawn_http_server(|_path, _body| (200, json!({ "ok": true }).to_string()));

    let dir = temp_dir("col-v2-old-helper");
    write_executable_script(
        &bin_dir(&dir).join("pioneers"),
        "#!/bin/sh\necho 'pioneers-cli 0.2.0'\n",
    );
    write_executable_script(
        &bin_dir(&dir).join("r0vm"),
        "#!/bin/sh\necho 'risc0-r0vm 3.1.0'\n",
    );
    let mut cfg = test_cfg(&rpc.url, &format!("{}/faucet/pioneers", faucet.url));
    cfg.mint_program_v2 = v2.clone();
    let mut core = PioneersCore::with_config(dir.clone(), cfg, None);

    let started: Value = serde_json::from_str(&core.start(
        &Caller::Host,
        "collection_claim",
        &json!({ "config": cfg_id }).to_string(),
    ))
    .unwrap();
    assert_eq!(started["ok"], true, "{started}");
    let job = wait_for_job(&mut core, started["job_id"].as_str().unwrap());
    assert_eq!(job["state"], "failed", "{job}");
    assert_eq!(
        job["error"].as_str(),
        Some(PER_COPY_HELPER_MESSAGE),
        "{job}"
    );
    assert_eq!(
        faucet.hits.load(Ordering::Relaxed),
        0,
        "nothing was asked of the faucet"
    );

    // A per-copy create is refused at once with the same sentence.
    let res: Value = serde_json::from_str(
        &core.start(
            &Caller::Host,
            "collection_create",
            &json!({ "name": "Faces", "copies": 2, "pictures": ["/tmp/a.png", "/tmp/b.png"] })
                .to_string(),
        ),
    )
    .unwrap();
    assert_eq!(res["ok"], false);
    assert_eq!(res["error"].as_str(), Some(PER_COPY_HELPER_MESSAGE));
    assert_eq!(faucet.hits.load(Ordering::Relaxed), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

// ── 0.7.1 review fixes ───────────────────────────────────────────────────────────────────────

/// A mint v1 collection "Faces" on a fake chain, with the room account funded so no faucet
/// claim is needed, and a helper that logs `<subcommand> <--holding>` per run. The holding
/// `hold` holds a copy when `owned_at_start`, or once the helper touched `landed` (mode
/// `fail_after_landing`: the claim lands, then a read fails).
struct ClaimFixture {
    dir: PathBuf,
    cfg_id: String,
    def: String,
    hold: String,
    log: PathBuf,
    helper: PathBuf,
    rpc: FakeServer,
    faucet_claims: Arc<AtomicUsize>,
    _faucet: FakeServer,
}

/// Waits until the fake helper stands still at the point a test chose.
pub(crate) fn wait_for_file(path: &Path) {
    for _ in 0..600 {
        if path.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("the helper never came to {}", path.display());
}

/// The files of a data folder (what a killed app leaves), without earlier copies of it.
pub(crate) fn copy_data(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with("reopened-") {
            continue;
        }
        if entry.path().is_dir() {
            copy_data(&entry.path(), &to.join(&name));
        } else {
            let _ = std::fs::copy(entry.path(), to.join(&name));
        }
    }
}

#[cfg(unix)]
fn claim_fixture(label: &str, owned_at_start: bool, mode: &str) -> ClaimFixture {
    use crate::collections;
    let dir = temp_dir(label);
    std::fs::create_dir_all(&dir).unwrap();
    let staging_bytes = [0x44u8; 32];
    let staging = bs58::encode(staging_bytes).into_string();
    let creator = bs58::encode([0xA2u8; 32]).into_string();
    let hold = bs58::encode([0x5Au8; 32]).into_string();
    let salt = [0x79u8; 32];
    let cfg_id = collections::config_pda(TEST_MINT, &salt, &staging_bytes).unwrap();
    let def = collections::definition_pda(TEST_MINT, &salt, &staging_bytes).unwrap();
    let master = collections::master_pda(TEST_MINT, &salt, &staging_bytes).unwrap();
    let mut chain: std::collections::HashMap<(String, String), Vec<u8>> =
        std::collections::HashMap::new();
    chain.insert(
        (cfg_id.clone(), TEST_MINT.to_owned()),
        encode_test_mint_state(
            salt, &staging, &def, &master, 0, &creator, "Faces", LIST_CID_A, 4, 1,
        ),
    );
    chain.insert(
        (def.clone(), TEST_NFT.to_owned()),
        encode_test_nft_def("Faces", 4, LIST_CID_A),
    );
    let mut marker = vec![1u8];
    marker.extend_from_slice(&[0x52u8; 32]);
    marker.extend_from_slice(&1_797_500_012_345u64.to_le_bytes());
    chain.insert(
        (
            collections::actor_marker_pda(TEST_ROOM, &creator).unwrap(),
            TEST_ROOM.to_owned(),
        ),
        marker,
    );
    chain.insert(
        (
            TEST_PUB.to_owned(),
            "11111111111111111111111111111111".to_owned(),
        ),
        40_000_000u128.to_le_bytes().to_vec(),
    );
    let landed = dir.join("landed");
    let landed_bg = landed.clone();
    let hold_bg = hold.clone();
    let copy_bytes = encode_test_nft_copy(&def, true);
    // Every transaction asked about is in block 77 once `<dir>/tx-in-block` exists.
    let in_block_bg = dir.join("tx-in-block");
    let rpc = spawn_http_server(move |_path, body| {
        let req: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        if req["method"] == "getTransaction" {
            let result = if in_block_bg.exists() {
                json!([{}, 77])
            } else {
                Value::Null
            };
            return (
                200,
                json!({ "jsonrpc": "2.0", "id": 1, "result": result }).to_string(),
            );
        }
        let p = &req["params"][0];
        let key = (
            p["account_id"].as_str().unwrap_or("").to_owned(),
            p["program_account_id"].as_str().unwrap_or("").to_owned(),
        );
        // `hold` (an earlier attempt's holding) from the start, or the new account the helper
        // claimed into once it landed.
        let holding_owns = key.1 == TEST_NFT
            && ((key.0 == hold_bg && owned_at_start)
                || (key.0 == TEST_OTHER_PUB && landed_bg.exists()));
        let bytes = if holding_owns {
            Some(copy_bytes.clone())
        } else {
            chain.get(&key).cloned()
        };
        let result = match bytes {
            Some(bytes) => {
                let mut states = serde_json::Map::new();
                states.insert(key.1.clone(), json!(bytes));
                json!({ "data": { "actor_states": states } })
            }
            None => Value::Null,
        };
        (
            200,
            json!({ "jsonrpc": "2.0", "id": 1, "result": result }).to_string(),
        )
    });
    let faucet_claims = Arc::new(AtomicUsize::new(0));
    let claims_bg = faucet_claims.clone();
    let faucet = spawn_http_server(move |path, _body| {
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
if [ "$1" = "--version" ]; then echo 'pioneers-cli 0.3.0'; exit 0; fi
sub=""; prev=""; holding=""; wdir=""
for a in "$@"; do
  if [ "$prev" = "app" ]; then sub="$a"; fi
  if [ "$prev" = "--holding" ]; then holding="$a"; fi
  if [ "$prev" = "--wallet-dir" ]; then wdir="$a"; fi
  prev="$a"
done
mkdir -p "${{wdir:-/tmp}}"; touch "${{wdir:-/tmp}}/storage.json"
echo "$sub $holding" >> "{log}"
cut() {{ touch "{dir}/at"; while [ ! -e "{dir}/release" ]; do sleep 0.05; done; exit 1; }}
sending() {{ echo "SENDING_TX {TEST_TX}" >&2; echo "$sub" >> "{dir}/sends"; }}
case "$sub" in
  ensure-wallet) echo '{{"public":"{TEST_PUB}","private":"{TEST_PRIV}","created":false}}' ;;
  new-public-account) echo '{{"account":"Public/{TEST_OTHER_PUB}"}}' ;;
  collection-claim)
    # The claim's simulation without RISC Zero's prover 3.1.0 (0.8.0): none, or an older one.
    revert="The transaction reverts when simulated and would still pay its fee, so it was not sent"
    case "$(cat "{claim_mode}" 2>/dev/null)" in
      cut-before) cut ;;
      cut-during) sending; cut ;;
      cut-after) sending; touch "{landed}"; cut ;;
      lost) sending; echo "FAILED: read failed" >&2; exit 1 ;;
      no-r0vm) echo "FAILED: $revert: Failed to execute program: No such file or directory (os error 2)" >&2; exit 1 ;;
      old-r0vm) printf '%s\n' "FAILED: $revert: Failed to execute program: Your installation of the r0vm server is not compatible with your host's risc0-zkvm crate." "Do one of the following to fix this issue:" "" "* Run cargo risczero install" "" "risc0-zkvm version: 3.1.0" "r0vm server version: 3.0.5" >&2; exit 1 ;;
    esac
    if [ "{mode}" = "fail_after_landing" ]; then
      touch "{landed}"
      echo "FAILED: Could not read the balance after the claim." >&2
      exit 1
    fi
    sending
    echo "{{\"holding\":\"$holding\",\"tx\":\"{TEST_TX}\",\"block\":31}}"
    ;;
  *) echo "unknown subcommand: $sub" >&2; exit 1 ;;
esac
"#,
            log = log.display(),
            dir = dir.display(),
            landed = landed.display(),
            claim_mode = dir.join("claim-mode").display(),
        ),
    );
    write_exec(
        &dir.join("fake-bin").join("r0vm"),
        "#!/bin/sh\necho 'r0vm 3.1.0'\n",
    );
    ClaimFixture {
        dir,
        cfg_id,
        def,
        hold,
        log,
        helper,
        rpc,
        faucet_claims,
        _faucet: faucet,
    }
}

#[cfg(unix)]
impl ClaimFixture {
    fn core(&self) -> PioneersCore {
        let faucet = format!("{}/faucet/pioneers", self._faucet.url);
        PioneersCore::with_config(
            self.dir.clone(),
            test_cfg(&self.rpc.url, &faucet),
            Some(self.helper.clone()),
        )
    }

    /// An earlier claim of this collection that saved `hold` and then stopped (app closed).
    fn earlier_attempt(&self, state: &str, updated_ms: u64) -> crate::jobs::JobRecord {
        crate::jobs::JobRecord {
            id: "col-claim-old".to_owned(),
            op: "collection_claim".to_owned(),
            state: state.to_owned(),
            step: "failed".to_owned(),
            words: crate::jobs::CLAIM_STOPPED_WORDS.to_owned(),
            tx: None,
            block: None,
            result: json!({
                "config": self.cfg_id, "definition": self.def, "name": "Faces",
                "uri": LIST_CID_A, "holding": self.hold
            }),
            error: Some(crate::jobs::CLAIM_STOPPED_WORDS.to_owned()),
            started_ms: updated_ms,
            updated_ms,
        }
    }

    fn helper_runs(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// How the fake helper's `collection-claim` fails next ("" = it claims; "no-r0vm" /
    /// "old-r0vm" = its simulation fails for want of the prover, 0.8.0).
    fn claim_mode(&self, mode: &str) {
        std::fs::write(self.dir.join("claim-mode"), mode).unwrap();
    }

    /// Takes RISC Zero's prover (the fake r0vm beside the helper) away, or puts it back.
    fn r0vm_installed(&self, installed: bool) {
        let r0vm = self.dir.join("fake-bin").join("r0vm");
        if installed {
            write_exec(&r0vm, "#!/bin/sh\necho 'r0vm 3.1.0'\n");
        } else {
            let _ = std::fs::remove_file(r0vm);
        }
    }
}

#[cfg(unix)]
impl ClaimFixture {
    /// Starts a claim, kills the app while the helper stands still at `mode`, opens it again.
    fn killed(&self, mode: &str) -> PioneersCore {
        self.claim_mode(mode);
        let mut core = self.core();
        let started = self.claim(&mut core);
        assert_eq!(started["ok"], true, "{started}");
        wait_for_file(&self.dir.join("at"));
        self.claim_mode("");
        let copy = self.dir.join("reopened-1");
        copy_data(&self.dir, &copy);
        let faucet = format!("{}/faucet/pioneers", self._faucet.url);
        PioneersCore::with_config(
            copy,
            test_cfg(&self.rpc.url, &faucet),
            Some(self.helper.clone()),
        )
    }
    fn claim(&self, core: &mut PioneersCore) -> Value {
        let args = json!({ "config": self.cfg_id }).to_string();
        serde_json::from_str(&core.start(&Caller::Host, "collection_claim", &args)).unwrap()
    }
    fn sends(&self) -> usize {
        std::fs::read_to_string(self.dir.join("sends"))
            .unwrap_or_default()
            .lines()
            .count()
    }
}

/// A collection claim cut off around its send (0.8.3) is held back like an unseen one, says so,
/// and is let go after `NOT_SEEN_CLAIM_HOLD`; one that landed is recorded.
#[cfg(unix)]
#[test]
fn a_collection_claim_cut_off_around_its_send_is_not_sent_again_at_once() {
    const MAYBE: &str = "This claim may still be on its way. If it arrives, it shows in Logos Pioneers → Collections.";
    for (mode, sent) in [("cut-before", 0), ("cut-during", 1)] {
        let fx = claim_fixture(&format!("col-{mode}"), false, "ok");
        let mut core = fx.killed(mode);
        let next = fx.claim(&mut core);
        assert_eq!(next["reused_not_seen_yet"], true, "{mode}: {next}");
        let id = next["job_id"].as_str().unwrap().to_owned();
        let job: Value = serde_json::from_str(&core.job(&id)).unwrap();
        assert_eq!(
            (&job["state"], &job["words"]),
            (&json!("not_seen_yet"), &json!(MAYBE)),
            "{mode}: {job}"
        );
        let st: Value = serde_json::from_str(&core.collections_state()).unwrap();
        assert_eq!(st["sent_claims"][0]["job_id"], id.as_str(), "{mode}: {st}");
        assert_eq!(fx.sends(), sent, "{mode}: nothing more was sent");
        // Fifteen minutes later it is given up, and Claim is a new claim into the same account.
        let file = core.data_dir.join("jobs.json");
        let mut jobs: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let old = crate::jobs::now_ms() - 16 * 60_000;
        jobs[&id]["result"]["sending_ms"] = json!(old);
        std::fs::write(&file, jobs.to_string()).unwrap();
        let faucet = format!("{}/faucet/pioneers", fx._faucet.url);
        let mut core = PioneersCore::with_config(
            core.data_dir.clone(),
            test_cfg(&fx.rpc.url, &faucet),
            Some(fx.helper.clone()),
        );
        let job: Value = serde_json::from_str(&core.job(&id)).unwrap();
        assert_eq!(job["state"], "failed", "{mode}: {job}");
        let next = fx.claim(&mut core);
        let job = wait_for_job(&mut core, next["job_id"].as_str().unwrap());
        assert_eq!(job["state"], "done", "{mode}: {job}");
        assert_eq!(fx.sends(), sent + 1, "{mode}");
        assert_eq!(
            fx.helper_runs().matches("new-public-account").count(),
            1,
            "{mode}: one account for both"
        );
        let _ = std::fs::write(fx.dir.join("release"), "1");
    }
    // It landed: the copy is there, and nothing is claimed again.
    let fx = claim_fixture("col-cut-after", false, "ok");
    let mut core = fx.killed("cut-after");
    let st: Value = serde_json::from_str(&core.collections_state()).unwrap();
    assert_eq!(st["copies"][0]["holding"], TEST_OTHER_PUB, "{st}");
    let next = fx.claim(&mut core);
    assert_eq!(next["already_held"], true, "{next}");
    assert_eq!(fx.sends(), 1);
    let _ = std::fs::write(fx.dir.join("release"), "1");
    // Its answer was lost, with the app open: the same.
    let fx = claim_fixture("col-lost", false, "ok");
    fx.claim_mode("lost");
    let mut core = fx.core();
    let started = fx.claim(&mut core);
    let job = wait_for_job(&mut core, started["job_id"].as_str().unwrap());
    assert_eq!(
        (&job["state"], &job["words"]),
        (&json!("not_seen_yet"), &json!(MAYBE)),
        "{job}"
    );
    assert_eq!(fx.claim(&mut core)["reused_not_seen_yet"], true);
    assert_eq!(fx.sends(), 1);
}

/// Finding 10: a claim that landed after the app closed is found from its saved holding: the
/// next Claim records it with no faucet call and no second claim.
#[cfg(unix)]
#[test]
fn claim_after_a_restart_finds_the_landed_copy_instead_of_claiming_again() {
    let fx = claim_fixture("col-claim-landed", true, "ok");
    crate::jobs::JobStore::load(fx.dir.clone()).insert(fx.earlier_attempt("failed", 1));
    let mut core = fx.core();
    let started: Value = serde_json::from_str(&core.start(
        &Caller::Host,
        "collection_claim",
        &json!({ "config": fx.cfg_id }).to_string(),
    ))
    .unwrap();
    assert_eq!(started["ok"], true, "{started}");
    let job = wait_for_job(&mut core, started["job_id"].as_str().unwrap());
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(job["words"], "You hold a copy of Faces.", "{job}");
    assert_eq!(job["result"]["holding"], fx.hold.as_str(), "{job}");
    assert_eq!(
        fx.faucet_claims.load(Ordering::Relaxed),
        0,
        "no faucet claim"
    );
    assert!(
        !fx.helper_runs().contains("collection-claim"),
        "no second claim: {}",
        fx.helper_runs()
    );
    let st: Value = serde_json::from_str(&core.collections_state()).unwrap();
    assert_eq!(st["copies"][0]["holding"], fx.hold.as_str(), "{st}");
    let old: Value = serde_json::from_str(&core.job("col-claim-old")).unwrap();
    assert_eq!(old["state"], "done", "the stopped claim is closed: {old}");
    let _ = std::fs::remove_dir_all(&fx.dir);
}

/// Finding 10: an earlier claim whose holding is still empty is retried into that same holding
/// (the program refuses a second copy into one holding), never into a new account.
#[cfg(unix)]
#[test]
fn claim_retry_reuses_the_saved_holding() {
    let fx = claim_fixture("col-claim-reuse", false, "ok");
    crate::jobs::JobStore::load(fx.dir.clone()).insert(fx.earlier_attempt("failed", 1));
    let mut core = fx.core();
    let started: Value = serde_json::from_str(&core.start(
        &Caller::Host,
        "collection_claim",
        &json!({ "config": fx.cfg_id }).to_string(),
    ))
    .unwrap();
    assert_eq!(started["ok"], true, "{started}");
    let job = wait_for_job(&mut core, started["job_id"].as_str().unwrap());
    assert_eq!(job["state"], "done", "{job}");
    let runs = fx.helper_runs();
    assert!(
        runs.contains(&format!("collection-claim {}", fx.hold)),
        "{runs}"
    );
    assert!(!runs.contains("new-public-account"), "{runs}");
    assert_eq!(
        fx.faucet_claims.load(Ordering::Relaxed),
        0,
        "already funded"
    );
    let _ = std::fs::remove_dir_all(&fx.dir);
}

/// A copy that was sent away (0.9.0): claiming its collection again asks first, then goes into a
/// new account. The mint keeps the sent copy's record under the old one and refuses it for ever.
#[cfg(unix)]
#[test]
fn a_claim_after_a_send_asks_first_and_takes_a_new_account() {
    let fx = claim_fixture("col-claim-after-send", false, "ok");
    crate::jobs::JobStore::load(fx.dir.clone()).insert(fx.earlier_attempt("done", 1));
    let copy = json!({
        "config": fx.cfg_id, "definition": fx.def, "name": "Faces", "uri": LIST_CID_A,
        "holding": fx.hold, "copy_number": 2, "tx": "", "block": 0
    });
    let state = json!({ "copies": [copy], "pending_create": null });
    std::fs::write(fx.dir.join("collections_state.json"), state.to_string()).unwrap();
    let send = |state: &str| {
        let sends = json!([{ "copy": copy, "to": TEST_OTHER_PUB, "state": state,
            "sent_ms": crate::jobs::now_ms(), "holding_nonce": 0 }]);
        std::fs::write(fx.dir.join("nft-sends.json"), sends.to_string()).unwrap();
    };
    let mut core = fx.core();
    // While it is being sent, nothing is claimed.
    send("sending");
    let r = fx.claim(&mut core);
    assert_eq!(r["error"], crate::sends::CLAIM_WAITS, "{r}");
    // Sent: a question, not a claim.
    send("sent");
    let r = fx.claim(&mut core);
    assert_eq!(
        (&r["ok"], &r["sent_before"]),
        (&json!(false), &json!(true)),
        "{r}"
    );
    assert_eq!(
        r["error"],
        "You sent Faces #2 to someone. Claiming again makes a new copy and pays its fee."
    );
    assert!(!fx.helper_runs().contains("collection-claim"));
    let args = json!({ "config": fx.cfg_id, "again": "true" }).to_string();
    let started: Value =
        serde_json::from_str(&core.start(&Caller::Host, "collection_claim", &args)).unwrap();
    let job = wait_for_job(&mut core, started["job_id"].as_str().unwrap_or_default());
    assert_eq!(job["state"], "done", "{started} {job}");
    let runs = fx.helper_runs();
    assert!(
        runs.contains(&format!("collection-claim {TEST_OTHER_PUB}")),
        "a new account: {runs}"
    );
    assert!(
        !runs.contains(&format!("collection-claim {}", fx.hold)),
        "{runs}"
    );
    let _ = std::fs::remove_dir_all(&fx.dir);
}

/// Finding 23 + 10: an old unseen claim whose holding still reads empty is closed, and the new
/// claim goes into that same holding (so the old one can never add a second copy).
#[cfg(unix)]
#[test]
fn released_unseen_claim_is_retried_into_the_same_holding() {
    use crate::jobs::CLAIM_TAKEN_OVER_WORDS;
    let fx = claim_fixture("col-claim-release", false, "ok");
    let mut unseen = fx.earlier_attempt("not_seen_yet", 1);
    unseen.tx = Some("ab".repeat(32));
    unseen.step = "claiming".to_owned();
    unseen.error = None;
    crate::jobs::JobStore::load(fx.dir.clone()).insert(unseen);
    let mut core = fx.core();
    let started: Value = serde_json::from_str(&core.start(
        &Caller::Host,
        "collection_claim",
        &json!({ "config": fx.cfg_id }).to_string(),
    ))
    .unwrap();
    assert_eq!(started["ok"], true, "{started}");
    assert_ne!(started["job_id"], "col-claim-old", "{started}");
    let job = wait_for_job(&mut core, started["job_id"].as_str().unwrap());
    assert_eq!(job["state"], "done", "{job}");
    let old: Value = serde_json::from_str(&core.job("col-claim-old")).unwrap();
    assert_eq!(old["state"], "failed", "{old}");
    assert_eq!(old["words"], CLAIM_TAKEN_OVER_WORDS, "{old}");
    let runs = fx.helper_runs();
    assert!(
        runs.contains(&format!("collection-claim {}", fx.hold)),
        "{runs}"
    );
    assert!(!runs.contains("new-public-account"), "{runs}");
    let _ = std::fs::remove_dir_all(&fx.dir);
}

/// Finding 24 (core side): the helper failed a read after its claim landed; the holding has the
/// copy, so the job ends done and the copy is recorded.
#[cfg(unix)]
#[test]
fn claim_that_landed_before_a_failed_read_is_recorded() {
    let fx = claim_fixture("col-claim-failread", false, "fail_after_landing");
    let mut core = fx.core();
    let started: Value = serde_json::from_str(&core.start(
        &Caller::Host,
        "collection_claim",
        &json!({ "config": fx.cfg_id }).to_string(),
    ))
    .unwrap();
    assert_eq!(started["ok"], true, "{started}");
    let job = wait_for_job(&mut core, started["job_id"].as_str().unwrap());
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(job["result"]["holding"], TEST_OTHER_PUB, "{job}");
    let st: Value = serde_json::from_str(&core.collections_state()).unwrap();
    assert_eq!(st["copies"][0]["holding"], TEST_OTHER_PUB, "{st}");
    let _ = std::fs::remove_dir_all(&fx.dir);
}

/// Finding 10: the Collections tab records a late-landed claim on its own.
#[cfg(unix)]
#[test]
fn collections_state_records_a_claim_that_landed_late() {
    let fx = claim_fixture("col-claim-recover", true, "ok");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    crate::jobs::JobStore::load(fx.dir.clone()).insert(fx.earlier_attempt("failed", now));
    let mut core = fx.core();
    let st: Value = serde_json::from_str(&core.collections_state()).unwrap();
    assert_eq!(st["copies"][0]["holding"], fx.hold.as_str(), "{st}");
    assert_eq!(st["copies"][0]["name"], "Faces", "{st}");
    let old: Value = serde_json::from_str(&core.job("col-claim-old")).unwrap();
    assert_eq!(old["state"], "done", "{old}");
    assert!(!fx.helper_runs().contains("collection-claim"), "read only");
    let _ = std::fs::remove_dir_all(&fx.dir);
}

/// Finding 10: a claim stopped by the app closing, after it saved its holding, says that Try
/// again checks the chain first.
#[test]
fn claim_stopped_by_a_restart_says_try_again_checks_first() {
    use crate::jobs::{JobRecord, JobStore, CLAIM_STOPPED_WORDS};
    let dir = temp_dir("col-claim-stopped");
    std::fs::create_dir_all(&dir).unwrap();
    let store = JobStore::load(dir.clone());
    for (id, result) in [
        ("with-holding", json!({ "config": "C", "holding": "H" })),
        ("no-holding", json!({ "config": "C" })),
    ] {
        store.insert(JobRecord {
            id: id.to_owned(),
            op: "collection_claim".to_owned(),
            state: "running".to_owned(),
            step: "claiming".to_owned(),
            words: String::new(),
            tx: None,
            block: None,
            result,
            error: None,
            started_ms: 1,
            updated_ms: 1,
        });
    }
    let again = JobStore::load(dir.clone());
    assert_eq!(
        again.get("with-holding").unwrap().words,
        CLAIM_STOPPED_WORDS
    );
    assert_eq!(
        again.get("no-holding").unwrap().words,
        "Stopped when the app closed."
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn earlier_claim_outcome_checks_each_saved_holding() {
    use crate::jobs::{earlier_claim_outcome, EarlierClaim, JobRecord};
    let attempt = |id: &str, holding: &str| JobRecord {
        id: id.to_owned(),
        op: "collection_claim".to_owned(),
        state: "failed".to_owned(),
        step: "failed".to_owned(),
        words: String::new(),
        tx: None,
        block: None,
        result: json!({ "config": "C", "holding": holding }),
        error: None,
        started_ms: 1,
        updated_ms: 1,
    };
    let def = bs58::encode([0x61u8; 32]).into_string();
    let other_def = bs58::encode([0x62u8; 32]).into_string();
    let attempts = vec![attempt("new", "H2"), attempt("old", "H1")];
    let owns = encode_test_nft_copy(&def, true);
    let empty = encode_test_nft_copy(&def, false);
    let other = encode_test_nft_copy(&other_def, true);

    assert_eq!(
        earlier_claim_outcome(&[], TEST_NFT, &def, |_, _| Ok(None)),
        EarlierClaim::None
    );
    // The older attempt landed: found, whatever the newer one shows.
    match earlier_claim_outcome(&attempts, TEST_NFT, &def, |a, _| {
        Ok(Some(if a == "H1" {
            owns.clone()
        } else {
            empty.clone()
        }))
    }) {
        EarlierClaim::Landed(j) => assert_eq!(j.id, "old"),
        other => panic!("{other:?}"),
    }
    // None landed: the newest empty holding is reused; a holding with another NFT never is.
    assert_eq!(
        earlier_claim_outcome(&attempts, TEST_NFT, &def, |a, _| {
            Ok((a == "H1").then(|| empty.clone()))
        }),
        EarlierClaim::Reuse("H2".to_owned())
    );
    assert_eq!(
        earlier_claim_outcome(&attempts, TEST_NFT, &def, |a, _| {
            Ok(Some(if a == "H2" {
                other.clone()
            } else {
                empty.clone()
            }))
        }),
        EarlierClaim::Reuse("H1".to_owned())
    );
    assert_eq!(
        earlier_claim_outcome(&attempts, TEST_NFT, &def, |_, _| Ok(Some(other.clone()))),
        EarlierClaim::None
    );
    // A failed read sends nothing.
    assert!(matches!(
        earlier_claim_outcome(&attempts, TEST_NFT, &def, |_, _| Err("timeout".to_owned())),
        EarlierClaim::Unreadable(_)
    ));
}

/// Finding 23: an unseen claim holds back a new claim of the same collection only until the
/// hold time has passed and its holding reads empty.
#[test]
fn unseen_claim_gate_holds_then_releases() {
    use crate::jobs::{
        unseen_claim_gate, JobRecord, UnseenClaim, NOT_SEEN_CLAIM_HOLD,
        NOT_SEEN_CLAIM_HOLD_NO_HOLDING,
    };
    let def = bs58::encode([0x63u8; 32]).into_string();
    let job = |result: Value| JobRecord {
        id: "c".to_owned(),
        op: "collection_claim".to_owned(),
        state: "not_seen_yet".to_owned(),
        step: "claiming".to_owned(),
        words: String::new(),
        tx: Some("ab".repeat(32)),
        block: None,
        result,
        error: None,
        started_ms: 1_000,
        updated_ms: 1_000,
    };
    let with = job(json!({ "config": "C", "definition": def, "holding": "H" }));
    let hold = NOT_SEEN_CLAIM_HOLD.as_millis() as u64;
    let empty = |_: &str, _: &str| Ok(None);
    assert_eq!(
        unseen_claim_gate(&with, 1_000 + hold - 1, TEST_NFT, empty),
        UnseenClaim::Hold
    );
    assert_eq!(
        unseen_claim_gate(&with, 1_000 + hold, TEST_NFT, empty),
        UnseenClaim::Release
    );
    let owns = encode_test_nft_copy(&def, true);
    assert_eq!(
        unseen_claim_gate(&with, 1_000, TEST_NFT, |_, _| Ok(Some(owns.clone()))),
        UnseenClaim::Landed
    );
    assert_eq!(
        unseen_claim_gate(&with, 1_000 + hold * 9, TEST_NFT, |_, _| Err(
            "down".to_owned()
        )),
        UnseenClaim::Hold,
        "an unreadable holding keeps holding"
    );
    let old = job(json!({ "config": "C" }));
    let day = NOT_SEEN_CLAIM_HOLD_NO_HOLDING.as_millis() as u64;
    assert_eq!(
        unseen_claim_gate(&old, 1_000 + day - 1, TEST_NFT, empty),
        UnseenClaim::Hold
    );
    assert_eq!(
        unseen_claim_gate(&old, 1_000 + day, TEST_NFT, empty),
        UnseenClaim::Release
    );
}

/// Finding 23: an unseen create no longer blocks creates (Resume checks the chain first), and
/// Discard closes it.
#[cfg(unix)]
#[test]
fn unseen_create_does_not_block_and_discard_closes_it() {
    use crate::jobs::{JobRecord, JobStore, CREATE_TAKEN_OVER_WORDS};
    let dir = temp_dir("col-create-unseen");
    std::fs::create_dir_all(&dir).unwrap();
    JobStore::load(dir.clone()).insert(JobRecord {
        id: "col-create-old".to_owned(),
        op: "collection_create".to_owned(),
        state: "not_seen_yet".to_owned(),
        step: "init".to_owned(),
        words: String::new(),
        tx: Some("ef".repeat(32)),
        block: None,
        result: Value::Null,
        error: None,
        started_ms: 1,
        updated_ms: 1,
    });
    let cfg = test_cfg("http://127.0.0.1:9", "http://127.0.0.1:9/faucet/pioneers");
    let mut core = PioneersCore::with_config(dir.clone(), cfg, None);
    // Not handed the old job (here it is refused for other reasons: no helper, no name).
    let r: Value =
        serde_json::from_str(&core.start(&Caller::Host, "collection_create", "{}")).unwrap();
    assert_ne!(r["reused_not_seen_yet"], true, "{r}");
    assert_ne!(r["job_id"], "col-create-old", "{r}");
    let cleared: Value = serde_json::from_str(&core.clear_pending_create(&Caller::Host)).unwrap();
    assert_eq!(cleared["ok"], true, "{cleared}");
    let old: Value = serde_json::from_str(&core.job("col-create-old")).unwrap();
    assert_eq!(old["state"], "failed", "{old}");
    assert_eq!(old["words"], CREATE_TAKEN_OVER_WORDS, "{old}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Finding 19: only the Logos Pioneers app (or the host) can start jobs, change the faucet,
/// discard a create or mark the post copied.
#[cfg(unix)]
#[test]
fn owner_only_methods_refuse_other_callers() {
    use crate::config::UserSettings;
    use crate::prover::bin_dir;
    let dir = temp_dir("owner-only");
    let stage = temp_dir("owner-only-stage");
    let src = stage.join("pioneers");
    std::fs::write(&src, "#!/bin/sh\necho 'pioneers-cli 0.3.0'\n").unwrap();
    let sha = {
        use sha2::{Digest as _, Sha256};
        hex::encode(Sha256::digest(std::fs::read(&src).unwrap()))
    };
    let cfg = test_cfg("http://127.0.0.1:9", "http://127.0.0.1:9/faucet/pioneers");
    let mut core = PioneersCore::with_config(dir.clone(), cfg, None);
    let install = json!({
        "helper_only": true,
        "bundled_helper": { "path": src.display().to_string(), "sha256": sha }
    })
    .to_string();
    let claim = json!({ "config": TEST_COL }).to_string();
    for stranger in [Caller::App("other_app".to_owned()), Caller::Unknown] {
        for (op, args) in [
            ("install", install.as_str()),
            ("collection_claim", claim.as_str()),
        ] {
            assert_owner_only(&core.start(&stranger, op, args), op);
        }
        assert_owner_only(
            &core.set_faucet_url(&stranger, "http://evil.example.org/faucet"),
            "set_faucet_url",
        );
        assert_owner_only(
            &core.clear_pending_create(&stranger),
            "clear_pending_create",
        );
        assert_owner_only(
            &core.mark_post_copied(&stranger, TEST_PUB),
            "mark_post_copied",
        );
    }
    let settings = UserSettings::load(&dir);
    assert!(settings.custom_faucet_url.is_empty());
    assert!(settings.post_copied.is_empty());
    assert!(
        !bin_dir(&dir).join("pioneers").exists(),
        "nothing installed"
    );

    // The app itself still can.
    let owner = Caller::App(OWNER_APP.to_owned());
    let started: Value = serde_json::from_str(&core.start(&owner, "install", &install)).unwrap();
    assert_eq!(started["ok"], true, "{started}");
    let done = wait_for_job(&mut core, started["job_id"].as_str().unwrap());
    assert_eq!(done["state"], "done", "{done}");
    let r: Value = serde_json::from_str(&core.mark_post_copied(&owner, TEST_PUB)).unwrap();
    assert_eq!(r["ok"], true, "{r}");
    let r: Value =
        serde_json::from_str(&core.set_faucet_url(&owner, "https://lez.itsremi.app")).unwrap();
    assert_eq!(r["ok"], true, "{r}");
    let r: Value = serde_json::from_str(&core.clear_pending_create(&owner)).unwrap();
    assert_eq!(r["ok"], true, "{r}");
    for d in [&dir, &stage] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// Finding 38 (core side): a second claim or membership proof is refused while one runs, and
/// one request approved twice starts once.
#[test]
fn second_claim_or_proof_is_refused_while_one_runs() {
    use crate::sdk::{CLAIM_ALREADY_RUNNING, PROOF_ALREADY_RUNNING};
    let dir = temp_dir("sdk-one-at-a-time");
    let helper = write_fake_helper(&dir, true, "slow");
    let mut core = PioneersCore::with_config(
        dir.clone(),
        test_cfg("http://127.0.0.1:9", ""),
        Some(helper),
    );
    let owner = Caller::App(OWNER_APP.to_owned());
    let access: Value =
        serde_json::from_str(&core.request_access(&owner, "Claim and enter Logos Pioneers"))
            .unwrap();
    let access_id = access["value"]["request"].as_str().unwrap().to_owned();
    let _ = core.approve_request(&owner, &access_id, "");

    let priv_call = json!({
        "programs": [TEST_MINT, TEST_NFT, TEST_ROOM],
        "action": "pioneers_claim"
    })
    .to_string();
    let propose = |core: &mut PioneersCore| -> String {
        let r: Value = serde_json::from_str(&core.propose_private_call(
            &owner,
            &format!("Private/{TEST_PRIV}"),
            &priv_call,
            "Claim a free Logos Pioneers NFT",
        ))
        .unwrap();
        assert_eq!(r["success"], true, "{r}");
        r["value"]["request"].as_str().unwrap().to_owned()
    };
    let first = propose(&mut core);
    let second = propose(&mut core);
    let ok: Value = serde_json::from_str(&core.approve_request(&owner, &first, "")).unwrap();
    assert_eq!(ok["success"], true, "{ok}");
    let twice: Value = serde_json::from_str(&core.approve_request(&owner, &first, "")).unwrap();
    assert_eq!(twice["success"], false, "{twice}");
    let refused: Value = serde_json::from_str(&core.approve_request(&owner, &second, "")).unwrap();
    assert_eq!(refused["success"], false, "{refused}");
    assert_eq!(refused["error"], CLAIM_ALREADY_RUNNING, "{refused}");
    // The "slow" helper syncs for 2 s first: wait longer than wait_for_sdk_request does.
    let settle = |core: &mut PioneersCore, id: &str, proof: bool| -> Value {
        for _ in 0..600 {
            let raw = if proof {
                core.membership_proof_status(&owner, id)
            } else {
                core.request_status(&owner, id)
            };
            let v: Value = serde_json::from_str(&raw).unwrap();
            if v["value"]["state"].as_str() != Some("running") {
                return v;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("request {id} did not finish in time");
    };
    let done = settle(&mut core, &first, false);
    assert_eq!(done["value"]["state"], "done", "{done}");
    let claims = std::fs::read_to_string(dir.join("claim-invocations.txt")).unwrap();
    assert_eq!(claims.lines().count(), 1, "one claim sent");

    let proof_json = json!({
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
    let ask = |core: &mut PioneersCore| -> String {
        let r: Value =
            serde_json::from_str(&core.request_membership_proof(&owner, &proof_json)).unwrap();
        assert_eq!(r["success"], true, "{r}");
        r["value"]["request"].as_str().unwrap().to_owned()
    };
    let p1 = ask(&mut core);
    let p2 = ask(&mut core);
    let ok: Value = serde_json::from_str(&core.approve_request(&owner, &p1, "")).unwrap();
    assert_eq!(ok["success"], true, "{ok}");
    let refused: Value = serde_json::from_str(&core.approve_request(&owner, &p2, "")).unwrap();
    assert_eq!(refused["success"], false, "{refused}");
    assert_eq!(refused["error"], PROOF_ALREADY_RUNNING, "{refused}");
    let done = settle(&mut core, &p1, true);
    assert_eq!(done["value"]["state"], "done", "{done}");
    let _ = std::fs::remove_dir_all(&dir);
}

// ── Round 2 (0.7.1): review findings 4, 6, 12, 13, 18, 27, 30–33 ───────────────────────────

fn running_job(id: &str, op: &str) -> crate::jobs::JobRecord {
    crate::jobs::JobRecord {
        id: id.to_owned(),
        op: op.to_owned(),
        state: "running".to_owned(),
        step: "upload".to_owned(),
        words: "Storing the picture…".to_owned(),
        tx: None,
        block: None,
        result: Value::Null,
        error: None,
        started_ms: 1,
        updated_ms: 1,
    }
}

#[test]
fn rpc_preview_cuts_long_replies_on_a_character_boundary() {
    // 'é' takes bytes 159 and 160: a cut at byte 160 is inside it and used to panic.
    let s = format!("{}é{}", "a".repeat(159), "b".repeat(50));
    assert_eq!(crate::rpc::preview(&s), format!("{}…", "a".repeat(159)));
    assert_eq!(crate::rpc::preview("  short  "), "short");
    let ascii = "c".repeat(200);
    assert_eq!(crate::rpc::preview(&ascii), format!("{}…", "c".repeat(160)));
}

#[test]
fn a_panicking_job_thread_ends_failed_and_no_longer_blocks_collection_steps() {
    let dir = temp_dir("job-panic");
    let store = crate::jobs::JobStore::load(dir.clone());
    store.insert(running_job("col-create-1", "collection_create"));
    store.insert(running_job("refresh-1", "refresh"));
    assert!(store.running_collection_job().is_some());
    crate::jobs::run_job_guarded(&store, "col-create-1", |_, _| panic!("boom"));
    // A job that ends normally keeps its own result.
    crate::jobs::run_job_guarded(&store, "refresh-1", |s, id| {
        s.update(id, |j| j.state = "done".to_owned())
    });
    let j = store.get("col-create-1").unwrap();
    assert_eq!(j.state, "failed");
    assert_eq!(j.words, crate::jobs::JOB_PANIC_WORDS);
    assert_eq!(j.error.as_deref(), Some(crate::jobs::JOB_PANIC_WORDS));
    assert!(store.running_collection_job().is_none());
    let r = store.get("refresh-1").unwrap();
    assert_eq!(r.state, "done");
    assert!(r.error.is_none());
    // Saved: a restart reads it back as failed, not running.
    let again = crate::jobs::JobStore::load(dir.clone());
    assert_eq!(again.get("col-create-1").unwrap().state, "failed");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Finding 27 (app side): a helper run that finds the wallet still held by an earlier run says
/// so in a plain line instead of a raw error.
#[cfg(unix)]
#[test]
fn a_helper_busy_with_an_earlier_run_reads_as_the_last_step_still_finishing() {
    let dir = temp_dir("helper-busy");
    let helper = dir.join("fake-bin").join("pioneers");
    write_exec(
        &helper,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'pioneers-cli 0.3.1'; exit 0; fi\necho 'WALLET_BUSY: another pioneers run still has this wallet; try again shortly.' >&2\nexit 4\n",
    );
    let cfg = test_cfg("http://127.0.0.1:9", "");
    let err = wallet::prepare_picture_helper(&dir, &cfg, Some(&helper), "/tmp/x.png").unwrap_err();
    assert_eq!(err.message(), wallet::HELPER_BUSY_WORDS);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Finding 27 (app side): a background sync that finds the wallet held by an earlier run shows
/// no error, and the next sync waits the usual gap instead of starting again at once.
#[cfg(unix)]
#[test]
fn a_busy_background_sync_shows_no_error_and_waits_before_the_next() {
    let dir = temp_dir("sync-busy");
    let helper = dir.join("fake-bin").join("pioneers");
    write_exec(
        &helper,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'pioneers-cli 0.3.1'; exit 0; fi\necho 'WALLET_BUSY: another pioneers run still has this wallet; try again shortly.' >&2\nexit 4\n",
    );
    let cfg = test_cfg("http://127.0.0.1:9", "");
    assert!(crate::sync::start_refresh(&dir, &cfg, Some(&helper)));
    let mut st = crate::sync::refresh_state(&dir);
    for _ in 0..200 {
        if !st.running {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
        st = crate::sync::refresh_state(&dir);
    }
    assert!(!st.running);
    assert!(st.error.is_none(), "{:?}", st.error);
    assert!(st.helper_busy);
    assert!(
        !crate::sync::start_refresh(&dir, &cfg, Some(&helper)),
        "a busy run is not retried back to back"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Finding 12 (rest): a "Your copies" record whose holding shows no copy on chain (a late claim
/// that reverted) no longer refuses the next claim; the stale record is dropped.
#[cfg(unix)]
#[test]
fn a_recorded_copy_missing_on_chain_does_not_block_a_new_claim() {
    use crate::collections::{CollectionsLocalState, HeldCopyRecord};
    let fx = claim_fixture("col-held-gone", false, "ok");
    let mut local = CollectionsLocalState::default();
    local.record_copy(HeldCopyRecord {
        config: fx.cfg_id.clone(),
        definition: fx.def.clone(),
        name: "Faces".to_owned(),
        uri: LIST_CID_A.to_owned(),
        holding: fx.hold.clone(),
        copy_number: 0,
        tx: TEST_TX.to_owned(),
        block: 5,
        ..Default::default()
    });
    local.save(&fx.dir).unwrap();
    let mut core = fx.core();
    let started: Value = serde_json::from_str(&core.start(
        &Caller::Host,
        "collection_claim",
        &json!({ "config": fx.cfg_id }).to_string(),
    ))
    .unwrap();
    assert_eq!(started["ok"], true, "{started}");
    assert!(started.get("already_held").is_none(), "{started}");
    let job = wait_for_job(&mut core, started["job_id"].as_str().unwrap());
    assert_eq!(job["state"], "done", "{job}");
    // The stale record is gone; the new copy (in the new holding) is the one recorded.
    let copies = CollectionsLocalState::load(&fx.dir).copies;
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_ne!(copies[0].holding, fx.hold);

    // The pure check: an old record without a definition counts any owned NFT as the copy.
    let rec = HeldCopyRecord {
        holding: "H".to_owned(),
        ..Default::default()
    };
    let other = encode_test_nft_copy(&fx.def, true);
    assert_eq!(
        crate::jobs::recorded_copy_on_chain_with(TEST_NFT, &rec, |_, _| Ok(Some(other.clone()))),
        crate::jobs::HeldOnChain::Held
    );
    assert_eq!(
        crate::jobs::recorded_copy_on_chain_with(TEST_NFT, &rec, |_, _| Ok(None)),
        crate::jobs::HeldOnChain::Gone
    );
    assert!(matches!(
        crate::jobs::recorded_copy_on_chain_with(TEST_NFT, &rec, |_, _| Err("down".to_owned())),
        crate::jobs::HeldOnChain::Unknown(_)
    ));
}

/// Finding 33: an unreadable faucet listing is retried, then stops the create; it is never
/// taken for an old faucet's flat price.
#[test]
fn an_unreadable_faucet_listing_is_retried_and_never_read_as_an_old_faucet() {
    use crate::jobs::{create_pricing_with, LISTING_RETRY_DELAY};
    let mut calls = 0;
    let mut sleeps = Vec::new();
    let none = create_pricing_with(
        || {
            calls += 1;
            json!({ "ok": false, "unreachable": true, "error": "down" })
        },
        3,
        LISTING_RETRY_DELAY,
        |d| sleeps.push(d),
    );
    assert!(none.is_none());
    assert_eq!(calls, 3);
    assert_eq!(sleeps, vec![LISTING_RETRY_DELAY, LISTING_RETRY_DELAY]);

    // Fails once, then reads a per-copy faucet: its prices, not the legacy ones.
    let mut n = 0;
    let got = create_pricing_with(
        || {
            n += 1;
            if n == 1 {
                json!({ "ok": false, "refused": true, "status": 502, "error": "bad gateway" })
            } else {
                json!({
                    "ok": true, "create_amount": "15000000", "create_overhead": "6000000",
                    "create_per_byte": "21", "create_max_stored_bytes": "1048576",
                    "create_per_picture": "1000000", "create_max_paid_pictures": "100"
                })
            }
        },
        3,
        LISTING_RETRY_DELAY,
        |_| {},
    )
    .expect("read on the second try");
    assert!(got.per_byte_offered);
    assert_eq!(got.per_picture, Some(1_000_000));

    // A bad address is not retried.
    let mut bad = 0;
    assert!(create_pricing_with(
        || {
            bad += 1;
            json!({ "ok": false, "bad_url": true, "error": "bad" })
        },
        3,
        LISTING_RETRY_DELAY,
        |_| {},
    )
    .is_none());
    assert_eq!(bad, 1);
}

/// Findings 30, 31, 13: a create that may already be paid for is kept; the payout counts as
/// arrived at the create's need or at any rise above the balance before the ask.
#[test]
fn create_funds_rules_keep_a_paid_create_and_accept_the_real_need() {
    use crate::collections::PendingCreateState;
    use crate::jobs::{
        create_funds_arrived, create_may_be_paid, funds_not_arrived_create_words,
        wait_for_funds_with, FUNDS_NOT_ARRIVED_CREATE,
    };
    // 31: the exact target (balance before + payout) was missed because a fee was spent in
    // between; the create's real need, or any rise above the floor, still counts.
    assert!(!create_funds_arrived(
        19_000_000,
        Some(20_000_000),
        None,
        None
    ));
    assert!(create_funds_arrived(
        19_000_000,
        Some(20_000_000),
        Some(18_000_000),
        None
    ));
    assert!(create_funds_arrived(
        5_000_001,
        Some(20_000_000),
        Some(30_000_000),
        Some(5_000_000)
    ));
    assert!(!create_funds_arrived(
        5_000_000,
        Some(20_000_000),
        Some(30_000_000),
        Some(5_000_000)
    ));
    // An old 0.7.0 record with only funds_target behaves as before.
    assert!(create_funds_arrived(
        20_000_000,
        Some(20_000_000),
        None,
        None
    ));
    // A need of 0 is not "arrived".
    assert!(!create_funds_arrived(0, None, Some(0), None));

    let words = funds_not_arrived_create_words(Some(4_000_000), 20_000_000);
    assert!(
        words.contains("holds 4,000,000 LEZ of the 20,000,000 LEZ"),
        "{words}"
    );
    assert!(words.contains("Press Resume"), "{words}");
    assert_eq!(
        funds_not_arrived_create_words(None, 20_000_000),
        FUNDS_NOT_ARRIVED_CREATE
    );

    // The wait stops at the first balance that counts and reports the last one read.
    let mut reads = vec![Some(1), None, Some(7)].into_iter();
    let (ok, last) = wait_for_funds_with(
        |b| b > 5,
        Duration::from_secs(10),
        Duration::from_secs(3),
        || reads.next().flatten(),
        |_| {},
    );
    assert!(ok);
    assert_eq!(last, Some(7));
    let (ok, last) = wait_for_funds_with(
        |b| b > 5,
        Duration::from_secs(6),
        Duration::from_secs(3),
        || Some(2),
        |_| {},
    );
    assert!(!ok);
    assert_eq!(last, Some(2));

    // 30 / 13: kept when its payout is saved or an ask's answer was lost.
    let mut p = PendingCreateState::default();
    assert!(!create_may_be_paid(&p));
    p.faucet_request = Some("create-ask-1".to_owned());
    assert!(create_may_be_paid(&p));
    p.faucet_request = None;
    p.faucet_tx = Some("22".repeat(32));
    assert!(create_may_be_paid(&p));

    // 30: which faucet replies may hide a payout.
    use crate::faucet::outcome_unknown;
    assert!(outcome_unknown(
        &json!({ "ok": false, "unreachable": true })
    ));
    assert!(outcome_unknown(
        &json!({ "ok": false, "unknown_outcome": true })
    ));
    assert!(!outcome_unknown(
        &json!({ "ok": false, "refused": true, "status": 403 })
    ));
    assert!(!outcome_unknown(&json!({ "ok": false, "bad_url": true })));
    assert!(!outcome_unknown(&json!({ "ok": true, "tx": "aa" })));

    // An old saved create (no 0.7.1 fields) still loads.
    let old: PendingCreateState = serde_json::from_value(json!({
        "name": "Old", "copies": 3, "step": "upload", "faucet_tx": "aa", "funds_target": "9"
    }))
    .unwrap();
    assert!(old.faucet_request.is_none() && old.funds_need.is_none() && old.funds_floor.is_none());
}

/// Finding 32: a claim the faucet won't pay again (409) while the account is short says how much
/// to add, not "hasn't arrived yet".
#[test]
fn a_409_claim_with_a_short_balance_says_how_much_to_add() {
    use crate::jobs::{claim_already_paid_words, FUNDS_NOT_ARRIVED_CLAIM};
    let w = claim_already_paid_words(Some(2_000_000), 5_000_000);
    assert!(
        w.contains("already paid this account for this collection"),
        "{w}"
    );
    assert!(w.contains("holds 2,000,000 LEZ"), "{w}");
    assert!(w.contains("Add 3,000,000 LEZ more"), "{w}");
    // 0.8.1: the row's button is Claim, so the words say "claim again", never "Try again".
    assert!(w.contains("then claim again"), "{w}");
    assert!(!w.contains("Try again"), "{w}");
    assert_eq!(
        claim_already_paid_words(None, 5_000_000),
        FUNDS_NOT_ARRIVED_CLAIM
    );
}

/// Finding 13: a create the faucet already paid for is kept when its picture went missing. The
/// size check is skipped once the payout is saved, and the upload's own error keeps it.
#[cfg(unix)]
#[test]
fn a_paid_create_whose_picture_went_missing_is_kept() {
    use crate::collections::{CollectionsLocalState, PendingCreateState};
    let dir = temp_dir("col-paid-missing");
    std::fs::create_dir_all(&dir).unwrap();
    let log = dir.join("helper-runs.txt");
    let helper = dir.join("fake-bin").join("pioneers");
    write_exec(
        &helper,
        &format!(
            r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo 'pioneers-cli 0.3.0'; exit 0; fi
sub=""; prev=""; wdir=""
for a in "$@"; do
  if [ "$prev" = "app" ]; then sub="$a"; fi
  if [ "$prev" = "--wallet-dir" ]; then wdir="$a"; fi
  prev="$a"
done
mkdir -p "${{wdir:-/tmp}}"; touch "${{wdir:-/tmp}}/storage.json"
echo "$sub" >> "{log}"
case "$sub" in
  ensure-wallet) echo '{{"public":"{TEST_PUB}","private":"{TEST_PRIV}","created":false}}' ;;
  *) echo "FAILED: Could not read /gone/picture.png: No such file or directory" >&2; exit 1 ;;
esac
"#,
            log = log.display()
        ),
    );
    write_exec(
        &dir.join("fake-bin").join("r0vm"),
        "#!/bin/sh\necho 'r0vm 3.1.0'\n",
    );
    let pending = PendingCreateState {
        name: "Gone".to_owned(),
        copies: 3,
        picture_path: "/gone/picture.png".to_owned(),
        step: "upload".to_owned(),
        faucet_tx: Some("22".repeat(32)),
        ..Default::default()
    };
    CollectionsLocalState::set_pending_create(&dir, Some(pending.clone())).unwrap();
    let mut core = PioneersCore::with_config(
        dir.clone(),
        test_cfg("http://127.0.0.1:9", "http://127.0.0.1:9/faucet/pioneers"),
        Some(helper),
    );
    let started: Value =
        serde_json::from_str(&core.start(&Caller::Host, "collection_create", r#"{"resume":true}"#))
            .unwrap();
    assert_eq!(started["ok"], true, "{started}");
    let job = wait_for_job(&mut core, started["job_id"].as_str().unwrap());
    assert_eq!(job["state"], "failed", "{job}");
    let kept = CollectionsLocalState::load(&dir).pending_create;
    assert_eq!(
        kept.as_ref().map(|p| p.faucet_tx.clone()),
        Some(pending.faucet_tx)
    );
    // The size check did not run again: no prepare-picture after the payout.
    let runs = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(!runs.contains("prepare-picture"), "{runs}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_bad_local_picture_is_not_called_an_on_chain_file() {
    let dir = temp_dir("bad-local-picture");
    let path = dir.join("bad.sh");
    std::fs::write(&path, "#!/bin/sh\necho hi\n").unwrap();
    let err = crate::art::preview_local_picture(path.to_str().unwrap(), 160).unwrap_err();
    assert_eq!(err, "That file is not a PNG, JPEG, GIF, or WebP picture.");
    // A file read from the chain keeps its own words.
    assert!(crate::art::decode_image_rgba(b"nope")
        .unwrap_err()
        .contains("on-chain file"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_note_or_name_starting_with_a_hyphen_reaches_the_helper_as_one_argument() {
    let dir = temp_dir("hyphen-args");
    let seen = dir.join("args.txt");
    let helper = dir.join("fake-bin").join("pioneers");
    write_exec(
        &helper,
        &format!(
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'pioneers-cli 0.3.0'; exit 0; fi\n\
             printf '%s\\n' \"$@\" > '{}'\necho '{{}}'\n",
            seen.display()
        ),
    );
    let cfg = test_cfg("http://127.0.0.1:9", "");
    let last_args = || std::fs::read_to_string(&seen).unwrap();

    wallet::enter_room(
        &dir,
        &cfg,
        Some(&helper),
        TEST_ROOM,
        TEST_SLOT,
        "- gm from Lisbon",
        "",
        &|_| {},
    )
    .unwrap();
    let args = last_args();
    assert!(
        args.lines().any(|a| a == "--message=- gm from Lisbon"),
        "{args}"
    );

    wallet::collection_init(
        &dir,
        &cfg,
        Some(&helper),
        TEST_MINT,
        "-Zero-",
        3,
        "cid://x",
        None,
        None,
    )
    .0
    .unwrap();
    let args = last_args();
    assert!(args.lines().any(|a| a == "--name=-Zero-"), "{args}");
    let _ = std::fs::remove_dir_all(&dir);
}

type ChainStore = std::collections::HashMap<(String, String), Vec<u8>>;

/// Puts a free 3-copy collection by a creator who entered the room into `store` (under
/// `cfg`'s programs and mint program `mint`) and returns its config account. `tag` makes its
/// addresses its own: verified reads are cached for the whole test process.
fn add_listed_collection(
    store: &mut ChainStore,
    cfg: &NetworkConfig,
    mint: &str,
    tag: u8,
) -> String {
    use crate::collections;
    let (salt, staging_bytes) = ([tag; 32], [0x5cu8; 32]);
    let staging = bs58::encode(staging_bytes).into_string();
    let creator = bs58::encode([0xA1u8; 32]).into_string();
    let config = collections::config_pda(mint, &salt, &staging_bytes).unwrap();
    let def = collections::definition_pda(mint, &salt, &staging_bytes).unwrap();
    let master = collections::master_pda(mint, &salt, &staging_bytes).unwrap();
    let name = format!("Set {tag}");
    let state = encode_test_mint_state(
        salt, &staging, &def, &master, 0, &creator, &name, LIST_CID_A, 4, 1,
    );
    store.insert((config.clone(), mint.to_owned()), state);
    store.insert(
        (def, cfg.nft_program.clone()),
        encode_test_nft_def(&name, 4, LIST_CID_A),
    );
    let mut marker = vec![1u8];
    marker.extend_from_slice(&[0x51u8; 40]);
    store.insert(
        (
            collections::actor_marker_pda(&cfg.room_program, &creator).unwrap(),
            cfg.room_program.clone(),
        ),
        marker,
    );
    config
}

/// A sequencer answering `getAccountView` from `store`; `fails(account)` makes it answer 502.
fn spawn_chain<F>(store: ChainStore, fails: F) -> FakeServer
where
    F: Fn(&str) -> bool + Send + Sync + 'static,
{
    spawn_http_server(move |_, body| {
        let req: Value = serde_json::from_str(body).unwrap();
        let acct = req["params"][0]["account_id"].as_str().unwrap().to_owned();
        let prog = req["params"][0]["program_account_id"]
            .as_str()
            .unwrap()
            .to_owned();
        if fails(&acct) {
            return (502, "…".repeat(200));
        }
        let states = match store.get(&(acct, prog.clone())) {
            Some(raw) => json!({ prog: raw }),
            None => json!({}),
        };
        (
            200,
            json!({ "result": { "data": { "actor_states": states } } }).to_string(),
        )
    })
}

fn spawn_list_faucet(configs: &[String]) -> FakeServer {
    let entries: Vec<Value> = configs.iter().map(|c| json!({ "config": c })).collect();
    spawn_http_server(move |_, _| (200, json!({ "collections": entries }).to_string()))
}

fn held_copy(config: &str) -> crate::collections::HeldCopyRecord {
    crate::collections::HeldCopyRecord {
        config: config.to_owned(),
        definition: TEST_COL.to_owned(),
        name: "Mine".to_owned(),
        holding: TEST_OTHER_PUB.to_owned(),
        copy_number: 2,
        ..Default::default()
    }
}

#[test]
fn an_unreachable_sequencer_is_an_error_not_an_empty_list() {
    use crate::collections;
    let mut cfg = test_cfg("http://127.0.0.1:9", "");
    let mut store = ChainStore::new();
    let a = add_listed_collection(&mut store, &cfg, TEST_MINT, 0x91);
    let b = add_listed_collection(&mut store, &cfg, TEST_MINT, 0x92);
    let faucet = spawn_list_faucet(&[a.clone(), b.clone()]);

    let list = collections::fetch_and_verify_collections(&cfg, &faucet.url);
    assert_eq!(list["ok"], false, "{list}");
    assert_eq!(
        list["error"],
        "Could not reach the network. Your list may be out of date."
    );
    assert_eq!(list["unreachable"], 2);

    // One entry can't be read: the other is listed and the gap is counted, not called dropped.
    let chain = spawn_chain(store, move |acct| acct == b);
    cfg.rpc = chain.url.clone();
    let list = collections::fetch_and_verify_collections(&cfg, &faucet.url);
    assert_eq!(list["ok"], true, "{list}");
    assert_eq!(list["collections"].as_array().unwrap().len(), 1);
    assert_eq!(list["collections"][0]["config"], a);
    assert_eq!(
        (&list["unreachable"], &list["dropped"]),
        (&json!(1), &json!(0))
    );

    // An entry the chain doesn't have failed verification; nothing was unreachable.
    let gone = bs58::encode([0x93u8; 32]).into_string();
    let faucet = spawn_list_faucet(&[gone]);
    let list = collections::fetch_and_verify_collections(&cfg, &faucet.url);
    assert_eq!(list["ok"], true, "{list}");
    assert_eq!(
        (&list["unreachable"], &list["dropped"]),
        (&json!(0), &json!(1))
    );
}

#[test]
fn a_held_copy_that_could_not_be_checked_is_kept_and_marked() {
    use crate::collections;
    let dir = temp_dir("held-unchecked");
    collections::CollectionsLocalState::update(&dir, |st| st.record_copy(held_copy(TEST_MINT)))
        .unwrap();

    let cfg = test_cfg("http://127.0.0.1:9", "");
    let st = collections::load_verified_local_state(&dir, &cfg);
    assert_eq!(st["copies"].as_array().unwrap().len(), 1, "{st}");
    assert_eq!(st["copies"][0]["unchecked"], true);
    assert_eq!(st["copies"][0]["verified_on_chain"], false);
    assert_eq!(st["copies"][0]["copy_number"], 2);

    let holding = (TEST_OTHER_PUB.to_owned(), TEST_NFT.to_owned());
    let mut store = ChainStore::new();
    store.insert(holding.clone(), encode_test_nft_copy(TEST_COL, true));
    let chain = spawn_chain(store.clone(), |_| false);
    let st = collections::load_verified_local_state(&dir, &test_cfg(&chain.url, ""));
    assert_eq!(st["copies"][0]["unchecked"], false, "{st}");
    assert_eq!(st["copies"][0]["verified_on_chain"], true);

    // The chain says it is not held: gone, as before.
    store.insert(holding, encode_test_nft_copy(TEST_COL, false));
    let chain = spawn_chain(store, |_| false);
    let st = collections::load_verified_local_state(&dir, &test_cfg(&chain.url, ""));
    assert_eq!(st["copies"].as_array().unwrap().len(), 0, "{st}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn listed_collections_are_checked_eight_at_a_time_newest_first() {
    use crate::collections;
    let cfg = test_cfg("http://127.0.0.1:9", "");
    let mut store = ChainStore::new();
    let configs: Vec<String> = (0x20u8..0x38)
        .map(|tag| add_listed_collection(&mut store, &cfg, TEST_MINT, tag))
        .collect();
    let entries: Vec<Value> = configs.iter().map(|c| json!({ "config": c })).collect();
    let (now, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let check = collections::verify_listed_entries_with(&cfg, &entries, |a, p| {
        most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(10));
        now.fetch_sub(1, Ordering::SeqCst);
        Ok(store.get(&(a.to_owned(), p.to_owned())).cloned())
    });
    let most = most.into_inner();
    assert!((2..=8).contains(&most), "{most} reads at once");
    let listed: Vec<String> = check.verified.into_iter().map(|c| c.config).collect();
    let newest_first: Vec<String> = configs.into_iter().rev().collect();
    assert_eq!(listed, newest_first);
}

#[test]
fn a_refresh_reads_each_collection_once() {
    use crate::collections;
    let mint_v2 = bs58::encode([0x12u8; 32]).into_string();
    let mut cfg = test_cfg("", "");
    cfg.mint_program_v2 = mint_v2.clone();
    let mut store = ChainStore::new();
    let old = add_listed_collection(&mut store, &cfg, TEST_MINT, 0x94);
    let new = add_listed_collection(&mut store, &cfg, &mint_v2, 0x95);
    let faucet = spawn_list_faucet(&[old, new]);
    let chain = spawn_chain(store, |_| false);
    cfg.rpc = chain.url.clone();

    let first = collections::fetch_and_verify_collections(&cfg, &faucet.url);
    assert_eq!(first["collections"].as_array().unwrap().len(), 2, "{first}");
    let before = chain.hits.load(Ordering::Relaxed);
    let again = collections::fetch_and_verify_collections(&cfg, &faucet.url);
    assert_eq!(again["collections"], first["collections"]);
    assert_eq!(again["collections"][0]["mint_program"], mint_v2);
    assert_eq!(chain.hits.load(Ordering::Relaxed) - before, 2);
}

#[test]
fn a_failed_read_is_tried_once_more() {
    use crate::collections;
    let mut cfg = test_cfg("", "");
    let mut store = ChainStore::new();
    let config = add_listed_collection(&mut store, &cfg, TEST_MINT, 0x96);
    let faucet = spawn_list_faucet(std::slice::from_ref(&config));
    let asked = Arc::new(AtomicUsize::new(0));
    let asked_bg = asked.clone();
    let chain = spawn_chain(store, move |acct| {
        acct == config && asked_bg.fetch_add(1, Ordering::SeqCst) != 1
    });
    cfg.rpc = chain.url.clone();
    let list = collections::fetch_and_verify_collections(&cfg, &faucet.url);
    assert_eq!(list["ok"], true, "{list}");
    assert_eq!(list["collections"].as_array().unwrap().len(), 1);
    assert_eq!(asked.load(Ordering::SeqCst), 2);
    // From here on every read fails: two tries, then it counts as unreachable.
    let list = collections::fetch_and_verify_collections(&cfg, &faucet.url);
    assert_eq!(
        (&list["ok"], &list["unreachable"]),
        (&json!(false), &json!(1))
    );
    assert_eq!(asked.load(Ordering::SeqCst), 4);
}

#[test]
fn a_silent_sequencer_cannot_hold_the_list_past_its_time_budget() {
    use crate::collections;
    // Accepts connections (the OS does) but never answers.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let cfg = test_cfg(&format!("http://{}", silent.local_addr().unwrap()), "");
    let mut store = ChainStore::new();
    let configs: Vec<String> = (0xa0u8..0xb4)
        .map(|tag| add_listed_collection(&mut store, &cfg, TEST_MINT, tag))
        .collect();
    let faucet = spawn_list_faucet(&configs);
    let dir = temp_dir("silent-sequencer");
    collections::CollectionsLocalState::update(&dir, |st| st.record_copy(held_copy(TEST_MINT)))
        .unwrap();

    let budget = Duration::from_millis(600);
    let started = std::time::Instant::now();
    let list = collections::fetch_and_verify_collections_within(&cfg, &faucet.url, false, budget);
    let state = collections::load_verified_local_state_within(&dir, &cfg, budget);
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(list["ok"], false, "{list}");
    assert_eq!(list["unreachable"], 20);
    assert_eq!(state["copies"][0]["unchecked"], true, "{state}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_silent_faucet_cannot_hold_the_list_past_its_time_budget() {
    use crate::collections;
    // Accepts connections (the OS does) but never answers.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let faucet = format!("http://{}", silent.local_addr().unwrap());
    let cfg = test_cfg("http://127.0.0.1:9", "");
    let budget = Duration::from_millis(600);
    let started = std::time::Instant::now();
    let list = collections::fetch_and_verify_collections_within(&cfg, &faucet, false, budget);
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(list["ok"], false, "{list}");
    assert_eq!(list["error"], collections::LIST_FAUCET_SLOW_MESSAGE);
}

#[test]
fn a_silent_dns_server_cannot_hold_a_read_past_its_time() {
    let started = std::time::Instant::now();
    let read = crate::rpc::rpc_call_within(
        "http://sequencer.test",
        "getAccountView",
        json!([]),
        Duration::from_millis(300),
        |_| {
            std::thread::sleep(Duration::from_secs(5));
            Ok(Vec::new())
        },
    );
    assert!(read.is_err());
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}

/// A sequencer that has every transaction, in block 77.
fn spawn_landed_chain() -> FakeServer {
    spawn_http_server(|_, _| (200, json!({ "result": [{}, 77] }).to_string()))
}

fn approved_proof(core: &mut PioneersCore) -> Value {
    let owner = Caller::App(OWNER_APP.to_owned());
    let ask = json!({
        "program": TEST_NFT,
        "collection": TEST_COL,
        "purpose": "Enter Logos Pioneers room",
        "onchain": { "consumer": TEST_ROOM, "actor": TEST_PUB }
    });
    let asked: Value =
        serde_json::from_str(&core.request_membership_proof(&owner, &ask.to_string())).unwrap();
    let id = asked["value"]["request"].as_str().unwrap().to_owned();
    let ok: Value = serde_json::from_str(&core.approve_request(&owner, &id, "")).unwrap();
    assert_eq!(ok["success"], true, "{ok}");
    let ended = wait_for_proof_request(core, &owner, &id);
    if ended["value"]["state"] != "sent" {
        return ended["value"].clone();
    }
    // The status call after "sent" settles it.
    wait_for_proof_request(core, &owner, &id)["value"].clone()
}

/// A room proof that could never be used is refused before any LEZ moves or a proof is paid for.
#[test]
fn no_proof_is_paid_for_when_already_in_the_room_or_it_is_full() {
    for (flag, code, says) in [
        ("entered", "ALREADY_ENTERED", "You're #1 in the room."),
        ("full", "ROOM_FULL", "The room is full"),
    ] {
        let dir = temp_dir(&format!("no-proof-{flag}"));
        let helper = write_fake_helper(&dir, true, "ok");
        let chain = spawn_landed_chain();
        let cfg = test_cfg(&chain.url, "");
        let mut core = PioneersCore::with_config(dir.clone(), cfg, Some(helper));
        std::fs::create_dir_all(dir.join("wallet")).unwrap();
        std::fs::write(dir.join("wallet/holds"), "").unwrap();
        std::fs::write(dir.join("wallet").join(flag), "").unwrap();
        let proof = approved_proof(&mut core);
        assert_eq!(proof["state"], "failed", "{proof}");
        assert_eq!(proof["status"]["code"], code, "{proof}");
        let words = proof["status"]["plain_message"].as_str().unwrap();
        assert!(words.starts_with(says), "{words}");
        // The fake wallet has no private LEZ: going on would have moved some first.
        assert!(!dir.join("wallet/shielded").exists());

        // Without the flag the same request goes through.
        std::fs::remove_file(dir.join("wallet").join(flag)).unwrap();
        let proof = approved_proof(&mut core);
        assert_eq!(proof["status"]["state"], "ready", "{proof}");
        assert!(dir.join("wallet/shielded").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Reopened while a room entry is still on its way: no second proof, until it landed or is lost.
#[test]
fn no_proof_is_paid_for_while_an_entry_is_on_its_way() {
    // (minutes since the entry was sent, the new proof's code)
    for (age, code) in [
        (1, json!("ENTRY_ON_ITS_WAY")),
        (50, json!("ENTRY_ON_ITS_WAY")),
        (61, Value::Null),
    ] {
        let dir = temp_dir(&format!("entry-on-its-way-{age}"));
        let helper = write_fake_helper(&dir, true, "ok");
        // Not in a block yet.
        let chain = spawn_http_server(|_, _| (200, json!({ "result": null }).to_string()));
        std::fs::create_dir_all(dir.join("wallet")).unwrap();
        std::fs::write(dir.join("wallet/holds"), "").unwrap();
        let sent_at = crate::jobs::now_ms() - age * 60_000;
        let saved = json!({ "requests": [{
            "id": "e1", "app": OWNER_APP, "kind": "call", "state": "sent",
            "created": sent_at, "expires": u64::MAX, "decided": sent_at, "tx": TEST_TX,
            "account": format!("Public/{TEST_PUB}"), "program": TEST_ROOM,
            "payload": { "room_slot": "aa" }
        }] });
        std::fs::write(dir.join("provider.json"), saved.to_string()).unwrap();
        let cfg = test_cfg(&chain.url, "");
        let mut core = PioneersCore::with_config(dir.clone(), cfg, Some(helper));
        let owner = Caller::App(OWNER_APP.to_owned());
        let entry: Value = serde_json::from_str(&core.request_status(&owner, "e1")).unwrap();
        // One that never arrived ends, with words, so an open page is not stuck on it.
        let lost = code.is_null();
        let state = if lost { "failed" } else { "sent" };
        assert_eq!(entry["value"]["state"], state, "{entry}");
        let st: Value = serde_json::from_str(&core.status()).unwrap();
        assert_eq!(st["room_entry"]["on_its_way"], !lost, "{st}");
        assert_eq!(st["room_entry"]["error"].is_string(), lost, "{st}");
        let proof = approved_proof(&mut core);
        assert_eq!(proof["status"]["code"], code, "{proof}");
        let paid = dir.join("wallet/shielded").exists();
        assert_eq!(paid, code.is_null(), "{proof}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn approved_entry(core: &mut PioneersCore, owner: &Caller) -> String {
    let access: Value = serde_json::from_str(&core.request_access(owner, "Enter")).unwrap();
    let _ = core.approve_request(owner, access["value"]["request"].as_str().unwrap(), "");
    let mut act = vec![0u8];
    act.extend_from_slice(&hex::decode(TEST_SLOT).unwrap());
    act.extend_from_slice(&2u32.to_le_bytes());
    act.extend_from_slice(b"hi");
    act.extend_from_slice(&0u32.to_le_bytes());
    let asked = core.propose_call(owner, TEST_ROOM, "[]", &hex::encode(act), "Enter");
    let asked: Value = serde_json::from_str(&asked).unwrap();
    let id = asked["value"]["request"].as_str().unwrap().to_owned();
    let ok: Value = serde_json::from_str(&core.approve_request(owner, &id, "")).unwrap();
    assert_eq!(ok["success"], true, "{ok}");
    id
}

/// The app closed while the helper still waited for the entry's block: the entry is known when
/// it opens again, and no second proof is paid for (0.7.2).
#[test]
fn an_entry_is_saved_as_it_goes_out_not_when_the_helper_returns() {
    let dir = temp_dir("entry-saved-at-send");
    let helper = write_fake_helper(&dir, true, "ok");
    let landed = Arc::new(AtomicBool::new(false));
    let seen = landed.clone();
    let chain = spawn_http_server(move |_, body| {
        if !seen.load(Ordering::SeqCst) {
            return (200, json!({ "result": null }).to_string());
        }
        let call: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        if call["method"] == "getTransaction" {
            return (200, json!({ "result": [{}, 77] }).to_string());
        }
        // The room's marker for the account that entered.
        let mut marker = vec![0u8; 41];
        marker[0] = 1;
        let data = json!({ "actor_states": { TEST_ROOM: marker } });
        (200, json!({ "result": { "data": data } }).to_string())
    });
    std::fs::create_dir_all(dir.join("wallet")).unwrap();
    std::fs::write(dir.join("wallet/holds"), "").unwrap();
    std::fs::write(dir.join("wallet/enter-waits"), "").unwrap();
    let cfg = test_cfg(&chain.url, "");
    let owner = Caller::App(OWNER_APP.to_owned());
    let mut core = PioneersCore::with_config(dir.clone(), cfg.clone(), Some(helper.clone()));
    let id = approved_entry(&mut core, &owner);
    let saved = || std::fs::read_to_string(dir.join("provider.json")).unwrap();
    for _ in 0..80 {
        if saved().contains(TEST_TX) {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let v: Value = serde_json::from_str(&core.request_status(&owner, &id)).unwrap();
    assert_eq!(v["value"]["state"], "running", "{v}");
    assert!(saved().contains(TEST_TX), "saved while the helper waits");
    // Only the page was closed and opened again: still on its way, and nothing new is paid for.
    let st: Value = serde_json::from_str(&core.status()).unwrap();
    assert_eq!(st["room_entry"]["on_its_way"], true, "{st}");
    let proof = approved_proof(&mut core);
    assert_eq!(proof["status"]["code"], "ENTRY_ON_ITS_WAY", "{proof}");
    assert!(!dir.join("wallet/shielded").exists());

    // Opened again from what is on disk, with the helper still running.
    let again = temp_dir("entry-saved-at-send-again");
    let helper = write_fake_helper(&again, true, "ok");
    std::fs::create_dir_all(again.join("wallet")).unwrap();
    std::fs::write(again.join("wallet/holds"), "").unwrap();
    std::fs::write(again.join("provider.json"), saved()).unwrap();
    let mut core = PioneersCore::with_config(again.clone(), cfg, Some(helper));
    let v: Value = serde_json::from_str(&core.request_status(&owner, &id)).unwrap();
    assert_eq!(v["value"]["state"], "sent", "{v}");
    let st: Value = serde_json::from_str(&core.status()).unwrap();
    assert_eq!(st["room_entry"]["on_its_way"], true, "{st}");
    let proof = approved_proof(&mut core);
    assert_eq!(proof["status"]["code"], "ENTRY_ON_ITS_WAY", "{proof}");
    assert!(!again.join("wallet/shielded").exists());

    // It lands: status alone notices, and says so until the wallet was read again.
    landed.store(true, Ordering::SeqCst);
    let mut state = String::new();
    for _ in 0..400 {
        let _ = core.status();
        let disk: Value =
            serde_json::from_str(&std::fs::read_to_string(again.join("provider.json")).unwrap())
                .unwrap();
        state = disk["requests"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id.as_str())
            .unwrap()["state"]
            .as_str()
            .unwrap()
            .to_owned();
        if state != "sent" {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(state, "done");
    let _ = std::fs::remove_dir_all(&again);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_lost_answer_after_the_send_is_not_a_refusal() {
    for (flag, state) in [("enter-lost", "sent"), ("enter-refused", "failed")] {
        let dir = temp_dir(flag);
        let helper = write_fake_helper(&dir, true, "ok");
        let chain = spawn_http_server(|_, _| (200, json!({ "result": null }).to_string()));
        std::fs::create_dir_all(dir.join("wallet")).unwrap();
        std::fs::write(dir.join("wallet/holds"), "").unwrap();
        std::fs::write(dir.join("wallet").join(flag), "").unwrap();
        let mut core =
            PioneersCore::with_config(dir.clone(), test_cfg(&chain.url, ""), Some(helper));
        let owner = Caller::App(OWNER_APP.to_owned());
        let id = approved_entry(&mut core, &owner);
        let v = wait_for_sdk_request(&mut core, &owner, &id);
        assert_eq!(v["value"]["state"], state, "{v}");
        if state == "failed" {
            // Not posted: the page's list marks that step, in plain words.
            assert_eq!(v["value"]["phase"], "post", "{v}");
            let words = v["value"]["error"].as_str().unwrap();
            assert!(words.contains("wasn't posted"), "{words}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn saved_room_proof(state: &str, proof_status: Value) -> Value {
    json!({
        "id": "p1", "app": OWNER_APP, "kind": "membership_proof", "state": state,
        "created": 1, "expires": u64::MAX, "decided": crate::jobs::now_ms(), "tx": TEST_TX, "block": 20,
        "payload": { "mode": "onchain", "onchain": {
            "consumer": TEST_ROOM, "actor": TEST_PUB, "submission_id": "", "message": "gm all"
        } },
        "proof_status": proof_status
    })
}

/// The page was closed while the proof was made: the next one is told of it and goes on with it,
/// and a new request gets the same proof. Nothing is paid for twice (0.7.2).
#[test]
fn a_room_proof_already_paid_for_is_used_not_made_again() {
    let hour = 3_600_000;
    let entry = |state: &str, tx: Value| {
        json!({
            "id": format!("e-{state}-{tx}"), "app": OWNER_APP, "kind": "call", "state": state,
            "created": 2, "expires": u64::MAX, "tx": tx, "program": TEST_ROOM,
            "account": format!("Public/{TEST_PUB}"), "payload": { "room_slot": TEST_SLOT }
        })
    };
    // (time the proof has left, entries made with its slot, still good)
    for (n, (left, entries, good)) in [
        (hour, vec![], true),
        (hour, vec![entry("rejected", Value::Null)], true),
        (hour, vec![entry("failed", Value::Null)], true),
        (
            hour,
            vec![entry("failed", Value::Null), entry("failed", Value::Null)],
            false,
        ),
        (hour, vec![entry("failed", json!(TEST_TX))], false),
        (60_000, vec![], false),
    ]
    .into_iter()
    .enumerate()
    {
        let dir = temp_dir(&format!("proof-used-again-{n}"));
        let helper = write_fake_helper(&dir, true, "ok");
        let chain = spawn_http_server(|_, _| (200, json!({ "result": null }).to_string()));
        std::fs::create_dir_all(dir.join("wallet")).unwrap();
        std::fs::write(dir.join("wallet/holds"), "").unwrap();
        let cfg = test_cfg(&chain.url, "");
        let mut proof = saved_room_proof(
            "done",
            json!({ "state": "ready", "proof": {
                "gate": TEST_GATE, "slot": TEST_SLOT, "tx_hash": TEST_TX,
                "expires_at": crate::jobs::now_ms() + left
            } }),
        );
        proof["payload"]["onchain"]["submission_id"] = json!(cfg.submission_id);
        let mut requests = vec![proof];
        requests.extend(entries);
        let saved = json!({ "requests": requests });
        std::fs::write(dir.join("provider.json"), saved.to_string()).unwrap();
        let mut core = PioneersCore::with_config(dir.clone(), cfg, Some(helper));
        let st: Value = serde_json::from_str(&core.status()).unwrap();
        let told = &st["room_entry"]["proof"];
        assert_eq!(told["request"] == "p1", good, "case {n}: {st}");
        if good {
            assert_eq!(told["message"], "gm all", "case {n}");
        }
        let again = approved_proof(&mut core);
        assert_eq!(again["status"]["state"], "ready", "case {n}: {again}");
        let paid = dir.join("wallet/shielded").exists();
        assert_eq!(paid, !good, "case {n}: {again}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_page_opened_again_is_told_of_the_proof_being_made() {
    let dir = temp_dir("proof-being-made");
    let helper = write_fake_helper(&dir, true, "slow");
    let chain = spawn_landed_chain();
    std::fs::create_dir_all(dir.join("wallet")).unwrap();
    std::fs::write(dir.join("wallet/holds"), "").unwrap();
    let mut core = PioneersCore::with_config(dir.clone(), test_cfg(&chain.url, ""), Some(helper));
    let owner = Caller::App(OWNER_APP.to_owned());
    let ask = json!({
        "program": TEST_NFT, "collection": TEST_COL, "purpose": "Enter",
        "onchain": { "consumer": TEST_ROOM, "actor": TEST_PUB, "message": "gm" }
    });
    let asked: Value =
        serde_json::from_str(&core.request_membership_proof(&owner, &ask.to_string())).unwrap();
    let id = asked["value"]["request"].as_str().unwrap().to_owned();
    let st: Value = serde_json::from_str(&core.status()).unwrap();
    assert!(st["room_entry"]["proof"].is_null(), "not approved: {st}");
    let _ = core.approve_request(&owner, &id, "");
    let st: Value = serde_json::from_str(&core.status()).unwrap();
    assert_eq!(st["room_entry"]["proof"]["request"], id, "{st}");
    assert_eq!(st["room_entry"]["proof"]["message"], "gm");
    // The slow helper needs over 3 s.
    for _ in 0..400 {
        let v: Value = serde_json::from_str(&core.membership_proof_status(&owner, &id)).unwrap();
        if v["value"]["state"] != "running" {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_sent_proof_that_never_landed_ends_once_it_expired() {
    for (left, state) in [(-1_000i64, "failed"), (600_000, "sent")] {
        let dir = temp_dir(&format!("proof-never-landed-{state}"));
        let helper = write_fake_helper(&dir, true, "ok");
        let chain = spawn_http_server(|_, _| (200, json!({ "result": null }).to_string()));
        let mut proof = saved_room_proof("sent", json!({ "state": "waiting-for-block" }));
        let expires = (crate::jobs::now_ms() as i64 + left) as u64;
        proof["payload"]["sent_proof"] = json!({ "slot": TEST_SLOT, "expires_at": expires });
        let saved = json!({ "requests": [proof] });
        std::fs::write(dir.join("provider.json"), saved.to_string()).unwrap();
        let mut core =
            PioneersCore::with_config(dir.clone(), test_cfg(&chain.url, ""), Some(helper));
        let owner = Caller::App(OWNER_APP.to_owned());
        let v: Value = serde_json::from_str(&core.membership_proof_status(&owner, "p1")).unwrap();
        assert_eq!(v["value"]["state"], state, "{v}");
        // A new one is only paid for once the first can't be used any more.
        std::fs::create_dir_all(dir.join("wallet")).unwrap();
        std::fs::write(dir.join("wallet/holds"), "").unwrap();
        let again = approved_proof(&mut core);
        let over = state == "failed";
        assert_eq!(
            again["status"]["code"] == "PROOF_ON_ITS_WAY",
            !over,
            "{again}"
        );
        assert_eq!(dir.join("wallet/shielded").exists(), over, "{again}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Another transaction of the account took the entry's nonce: it can never land, so the page
/// doesn't wait the full hour for it.
#[test]
fn an_entry_whose_place_was_taken_ends_early() {
    // (nonce now, how long ago it was first seen past, state)
    for (n, (nonce, seen_ago, landed, state)) in [
        (6u64, Some(61_000u64), false, "failed"),
        (6, Some(5_000), false, "sent"),
        (6, None, false, "sent"),
        (5, Some(61_000), false, "sent"),
        // Its own landing moves the nonce too.
        (6, Some(61_000), true, "done"),
    ]
    .into_iter()
    .enumerate()
    {
        let dir = temp_dir(&format!("entry-place-taken-{n}"));
        let helper = write_fake_helper(&dir, true, "ok");
        let chain = spawn_http_server(move |_, body| {
            let call: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            let mut marker = vec![0u8; 41];
            marker[0] = 1;
            let result = match call["method"].as_str() {
                Some("getAccount") => json!({ "nonce": nonce }),
                _ if !landed => Value::Null,
                Some("getTransaction") => json!([{}, 77]),
                _ => json!({ "data": { "actor_states": { TEST_ROOM: marker } } }),
            };
            (200, json!({ "result": result }).to_string())
        });
        let now = crate::jobs::now_ms();
        let mut payload = json!({ "room_slot": TEST_SLOT, "nonce_after_send": 5 });
        if let Some(ago) = seen_ago {
            payload["nonce_passed_ms"] = json!(now - ago);
        }
        let saved = json!({ "requests": [{
            "id": "e1", "app": OWNER_APP, "kind": "call", "state": "sent", "created": now,
            "expires": u64::MAX, "sent_ms": now, "tx": TEST_TX, "program": TEST_ROOM,
            "account": format!("Public/{TEST_PUB}"), "payload": payload
        }] });
        std::fs::write(dir.join("provider.json"), saved.to_string()).unwrap();
        let mut core =
            PioneersCore::with_config(dir.clone(), test_cfg(&chain.url, ""), Some(helper));
        let owner = Caller::App(OWNER_APP.to_owned());
        let v: Value = serde_json::from_str(&core.request_status(&owner, "e1")).unwrap();
        assert_eq!(v["value"]["state"], state, "case {n}: {v}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_late_move_of_lez_is_not_a_claim_or_a_proof() {
    let dir = temp_dir("late-shield");
    let helper = write_fake_helper(&dir, true, "shield_not_seen");
    let chain = spawn_landed_chain();
    let mut core = PioneersCore::with_config(dir.clone(), test_cfg(&chain.url, ""), Some(helper));
    let owner = Caller::App(OWNER_APP.to_owned());
    let access: Value = serde_json::from_str(&core.request_access(&owner, "Claim")).unwrap();
    let _ = core.approve_request(&owner, access["value"]["request"].as_str().unwrap(), "");

    let call = json!({ "programs": [TEST_MINT, TEST_NFT, TEST_ROOM], "action": "pioneers_claim" });
    let claim: Value = serde_json::from_str(&core.propose_private_call(
        &owner,
        &format!("Private/{TEST_PRIV}"),
        &call.to_string(),
        "Claim",
    ))
    .unwrap();
    let id = claim["value"]["request"].as_str().unwrap().to_owned();
    let _ = core.approve_request(&owner, &id, "");
    let ended = wait_for_sdk_request(&mut core, &owner, &id)["value"].clone();
    // The status call after "sent" settles it.
    let ended = if ended["state"] == "sent" {
        serde_json::from_str::<Value>(&core.request_status(&owner, &id)).unwrap()["value"].clone()
    } else {
        ended
    };
    assert_eq!(ended["state"], "failed", "{ended}");
    assert_eq!(ended["phase"], "prove");
    assert!(ended["error"].as_str().unwrap().contains("Try again"));
    assert!(!dir.join("claim-invocations.txt").exists());

    std::fs::write(dir.join("wallet/holds"), "").unwrap();
    let proof = approved_proof(&mut core);
    assert_eq!(proof["state"], "failed", "{proof}");
    assert_eq!(proof["status"]["state"], "failed");
    let words = proof["status"]["plain_message"].as_str().unwrap();
    assert!(words.contains("proving hasn't started"), "{words}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_proof_that_lands_late_keeps_its_slot() {
    let dir = temp_dir("late-proof");
    let helper = write_fake_helper(&dir, true, "prove_not_seen");
    let chain = spawn_landed_chain();
    let mut core = PioneersCore::with_config(dir.clone(), test_cfg(&chain.url, ""), Some(helper));
    let _ = status_synced(&mut core);
    let wdir = dir.join("wallet");
    std::fs::write(wdir.join("holds"), "").unwrap();
    std::fs::write(wdir.join("shielded"), "").unwrap();
    let sent = |expires_at: u64| {
        let line = json!({
            "slot": TEST_SLOT, "slot_pda": TEST_GATE, "not_before": 1000, "expires_at": expires_at
        });
        std::fs::write(wdir.join("sent-proof"), format!("SENT_PROOF {line}\n")).unwrap();
    };

    // A helper that doesn't tell the slot: never "ready" without one, which the app can't use.
    let proof = approved_proof(&mut core);
    assert_eq!(proof["status"]["state"], "failed", "{proof}");
    assert_eq!(proof["status"]["code"], "NOT_KEPT");

    // Too little time left to be used again by the next request.
    let later = crate::jobs::now_ms() + 120_000;
    sent(later);
    let proof = approved_proof(&mut core);
    assert_eq!(proof["state"], "done", "{proof}");
    assert_eq!(proof["status"]["state"], "ready");
    assert_eq!(proof["status"]["proof"]["slot"], TEST_SLOT);
    assert_eq!(proof["status"]["proof"]["tx_hash"], TEST_TX);
    assert_eq!(proof["status"]["proof"]["expires_at"], later);
    assert_eq!(proof["status"]["proof"]["block"], 77);

    // Landed after it expired.
    sent(2000);
    let proof = approved_proof(&mut core);
    assert_eq!(proof["status"]["state"], "failed", "{proof}");
    assert_eq!(proof["status"]["code"], "OUT_OF_WINDOW");
    let _ = std::fs::remove_dir_all(&dir);
}

// ── Collections and the proving tools (0.8.0) ───────────────────────────────────────────────

/// RISC Zero's dev mode or a prover named from outside changes what counts as installed: these
/// tests only run without them (they never set either, as tests run in parallel).
fn prover_env_set() -> bool {
    std::env::var("RISC0_DEV_MODE").as_deref() == Ok("1")
        || std::env::var_os("RISC0_SERVER_PATH").is_some_and(|p| !p.is_empty())
}

/// The new words name the tools in plain words, never the helper or its error, and say "nothing
/// is paid twice" at most once; those for a collection that paid never say "Nothing was paid".
#[test]
fn collection_prover_words_are_plain() {
    use crate::jobs::{
        CLAIM_PROVER_WORDS, CLAIM_SEND_PROVER_WORDS, CREATE_PROVER_WORDS, CREATE_SEND_PROVER_WORDS,
        RESUME_PROVER_PAID_WORDS, RESUME_PROVER_WORDS,
    };
    for w in [
        CREATE_PROVER_WORDS,
        RESUME_PROVER_WORDS,
        RESUME_PROVER_PAID_WORDS,
        CREATE_SEND_PROVER_WORDS,
        CLAIM_PROVER_WORDS,
        CLAIM_SEND_PROVER_WORDS,
    ] {
        assert!(w.starts_with("Logos Pioneers' proving tools "), "{w}");
        assert!(w.contains("Install them, then press "), "{w}");
        assert!(w.contains("Logos Pioneers → Collections"), "{w}");
        for inside in ["helper", "r0vm", "RISC", "status", "None", "rpc", "simulat"] {
            assert!(!w.contains(inside), "{inside:?} in {w:?}");
        }
        assert!(w.matches("twice").count() <= 1, "{w}");
    }
    for w in [
        RESUME_PROVER_PAID_WORDS,
        CREATE_SEND_PROVER_WORDS,
        CLAIM_SEND_PROVER_WORDS,
    ] {
        assert!(!w.contains("Nothing was"), "{w}");
    }
    for w in [CREATE_PROVER_WORDS, RESUME_PROVER_WORDS] {
        assert!(w.contains("Nothing was paid or sent."), "{w}");
    }
    assert!(CLAIM_PROVER_WORDS.contains("Nothing was sent."));
    assert!(!CLAIM_PROVER_WORDS.contains("paid"));
}

#[test]
fn what_an_unfinished_collection_still_sends_and_may_have_paid() {
    use crate::collections::PendingCreateState;
    use crate::jobs::{create_paid_any, create_sends_left};
    let fresh = PendingCreateState {
        name: "Orbit Postcards".to_owned(),
        copies: 12,
        step: "faucet".to_owned(),
        ..Default::default()
    };
    assert!(create_sends_left(&fresh));
    assert!(!create_paid_any(&fresh));
    // Asked (its answer lost), paid, or past the faucet: maybe paid.
    for p in [
        PendingCreateState {
            faucet_request: Some("create-ask-1".to_owned()),
            ..fresh.clone()
        },
        PendingCreateState {
            faucet_tx: Some("22".repeat(32)),
            step: "upload".to_owned(),
            ..fresh.clone()
        },
        PendingCreateState {
            step: "upload".to_owned(),
            ..fresh.clone()
        },
        PendingCreateState {
            picture_uris: [(0u32, LIST_CID_A.to_owned())].into_iter().collect(),
            ..fresh.clone()
        },
        PendingCreateState {
            piece_txs: [(0u32, TEST_TX.to_owned())].into_iter().collect(),
            ..fresh.clone()
        },
        PendingCreateState {
            init_tx: Some(TEST_TX.to_owned()),
            ..fresh.clone()
        },
    ] {
        assert!(create_paid_any(&p), "{p:?}");
        assert!(create_sends_left(&p), "{p:?}");
    }
    // On chain: only listing it is left.
    let listed = PendingCreateState {
        step: "list".to_owned(),
        config: Some(TEST_COL.to_owned()),
        ..fresh.clone()
    };
    assert!(!create_sends_left(&listed));
    let blank = PendingCreateState {
        config: Some("  ".to_owned()),
        ..fresh
    };
    assert!(create_sends_left(&blank));
}

/// A claim without RISC Zero's prover is refused at its start: no faucet ask, no helper run, no
/// job, and an unseen claim of the same collection is not taken over. Installed, it claims.
#[cfg(unix)]
#[test]
fn a_collection_claim_without_the_prover_is_refused_before_anything_is_sent() {
    use crate::jobs::{JobRecord, JobStore, CLAIM_PROVER_WORDS};
    if prover_env_set() {
        eprintln!("skipped: RISC0_DEV_MODE or RISC0_SERVER_PATH is set");
        return;
    }
    let claim = |core: &mut PioneersCore, cfg_id: &str| -> Value {
        serde_json::from_str(&core.start(
            &Caller::Host,
            "collection_claim",
            &json!({ "config": cfg_id }).to_string(),
        ))
        .unwrap()
    };

    // An unseen claim of this collection still held back: following it sends nothing, so it is
    // followed without the prover.
    let fx = claim_fixture("col-claim-no-prover-unseen", false, "ok");
    fx.r0vm_installed(false);
    JobStore::load(fx.dir.clone()).insert(JobRecord {
        id: "col-claim-unseen".to_owned(),
        op: "collection_claim".to_owned(),
        state: "not_seen_yet".to_owned(),
        step: "claiming".to_owned(),
        words: String::new(),
        tx: Some(TEST_TX.to_owned()),
        block: None,
        result: json!({ "config": fx.cfg_id, "holding": fx.hold }),
        error: None,
        started_ms: crate::jobs::now_ms(),
        updated_ms: crate::jobs::now_ms(),
    });
    let mut core = fx.core();
    let res = claim(&mut core, &fx.cfg_id);
    assert_eq!(res["ok"], true, "{res}");
    assert_eq!(res["job_id"], "col-claim-unseen", "{res}");
    assert_eq!(res["reused_not_seen_yet"], true, "{res}");
    assert_eq!(fx.faucet_claims.load(Ordering::Relaxed), 0);
    assert_eq!(fx.helper_runs(), "", "no helper run");
    let _ = std::fs::remove_dir_all(&fx.dir);

    // One old enough to be taken over: refused before it is closed, so it stays as it was.
    let fx = claim_fixture("col-claim-no-prover-release", false, "ok");
    fx.r0vm_installed(false);
    let mut unseen = fx.earlier_attempt("not_seen_yet", 1);
    unseen.tx = Some("ab".repeat(32));
    unseen.step = "claiming".to_owned();
    unseen.error = None;
    JobStore::load(fx.dir.clone()).insert(unseen);
    let mut core = fx.core();
    let res = claim(&mut core, &fx.cfg_id);
    assert_eq!(res["ok"], false, "{res}");
    assert_eq!(res["prover_missing"], true, "{res}");
    assert_eq!(res["helper_outdated"], false, "{res}");
    assert_eq!(res["error"], CLAIM_PROVER_WORDS, "{res}");
    assert!(res["job_id"].is_null(), "{res}");
    let old: Value = serde_json::from_str(&core.job("col-claim-old")).unwrap();
    assert_eq!(old["state"], "not_seen_yet", "{old}");
    assert_eq!(fx.faucet_claims.load(Ordering::Relaxed), 0);
    assert_eq!(fx.helper_runs(), "", "no helper run");
    // Installed: it is taken over, into the same holding.
    fx.r0vm_installed(true);
    let res = claim(&mut core, &fx.cfg_id);
    assert_eq!(res["ok"], true, "{res}");
    let job = wait_for_job(&mut core, res["job_id"].as_str().unwrap());
    assert_eq!(job["state"], "done", "{job}");
    let runs = fx.helper_runs();
    assert!(
        runs.contains(&format!("collection-claim {}", fx.hold)),
        "{runs}"
    );
    assert!(!runs.contains("new-public-account"), "{runs}");
    let _ = std::fs::remove_dir_all(&fx.dir);

    // Without one: refused the same way, then claimed once the prover is back.
    let fx = claim_fixture("col-claim-no-prover", false, "ok");
    fx.r0vm_installed(false);
    let mut core = fx.core();
    let res = claim(&mut core, &fx.cfg_id);
    assert_eq!(res["error"], CLAIM_PROVER_WORDS, "{res}");
    assert_eq!(fx.helper_runs(), "");
    let st: Value = serde_json::from_str(&core.status()).unwrap();
    assert_eq!(st["prover"]["ready"], false, "{st}");
    assert!(st["collection_job"].is_null(), "{st}");
    fx.r0vm_installed(true);
    let res = claim(&mut core, &fx.cfg_id);
    assert_eq!(res["ok"], true, "{res}");
    let job = wait_for_job(&mut core, res["job_id"].as_str().unwrap());
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(job["result"]["prover_missing"], Value::Null, "{job}");
    assert_eq!(fx.helper_runs().matches("collection-claim").count(), 1);
    let _ = std::fs::remove_dir_all(&fx.dir);
}

/// `collections_state` names the collections whose claim was sent and isn't seen on chain yet,
/// as long as a new Claim would only follow it (the app then keeps their Claim on without the
/// proving tools, 0.8.0). Reading it sends nothing, asks nothing of the faucet and never checks,
/// closes or records the claim itself; following the claim's job (as the app does) shows a
/// claim that was in a block without a copy, after which it is no longer named.
#[cfg(unix)]
#[test]
fn collections_state_names_sent_claims_that_claim_would_only_follow() {
    use crate::jobs::{JobRecord, JobStore};
    let sent = |core: &mut PioneersCore| -> Value {
        let st: Value = serde_json::from_str(&core.collections_state()).unwrap();
        assert_eq!(st["ok"], true, "{st}");
        st["sent_claims"].clone()
    };
    let unseen = |fx: &ClaimFixture, id: &str, tx: Option<String>, updated_ms: u64| JobRecord {
        id: id.to_owned(),
        op: "collection_claim".to_owned(),
        state: "not_seen_yet".to_owned(),
        step: "claiming".to_owned(),
        words: String::new(),
        tx,
        block: None,
        result: json!({
            "config": fx.cfg_id, "definition": fx.def, "name": "Faces",
            "uri": LIST_CID_A, "holding": fx.hold
        }),
        error: None,
        started_ms: updated_ms,
        updated_ms,
    };

    // Sent just now: named, with its job. Nothing else happens.
    let fx = claim_fixture("col-sent-claims", false, "ok");
    fx.r0vm_installed(false);
    let now = crate::jobs::now_ms();
    JobStore::load(fx.dir.clone()).insert(unseen(
        &fx,
        "col-claim-sent",
        Some(TEST_TX.to_owned()),
        now,
    ));
    let mut core = fx.core();
    assert_eq!(
        sent(&mut core),
        json!([{ "config": fx.cfg_id, "job_id": "col-claim-sent" }])
    );
    let job: Value = serde_json::from_str(&core.job("col-claim-sent")).unwrap();
    assert_eq!(job["state"], "not_seen_yet", "{job}");
    assert_eq!(fx.faucet_claims.load(Ordering::Relaxed), 0);
    assert_eq!(fx.helper_runs(), "", "no helper run");
    // Its job, read as the app follows it, finds it in a block with no copy: it says so and is
    // no longer named (Claim then waits for the proving tools like any new claim).
    std::fs::write(fx.dir.join("tx-in-block"), "").unwrap();
    let job: Value = serde_json::from_str(&core.job("col-claim-sent")).unwrap();
    assert_eq!(job["state"], "failed", "{job}");
    assert!(
        job["error"]
            .as_str()
            .unwrap_or_default()
            .contains("was in block 77 but no copy reached your account"),
        "{job}"
    );
    // Its words fit both buttons that claim again: Try again above, Claim in the row (0.8.1).
    let error = job["error"].as_str().unwrap_or_default();
    assert!(
        error
            .ends_with("Claiming again uses the same account, so it can never make a second copy."),
        "{job}"
    );
    assert!(!error.contains("Press Try again"), "{job}");
    assert_eq!(sent(&mut core), json!([]));
    assert_eq!(fx.helper_runs(), "", "no helper run");
    let _ = std::fs::remove_dir_all(&fx.dir);

    // Found by a status read instead (the app reopened): that one read names it as failed, so
    // the app can say so once; the next read names it no more, nor any claim that ended.
    let fx = claim_fixture("col-sent-claims-status", false, "ok");
    fx.r0vm_installed(false);
    let store = JobStore::load(fx.dir.clone());
    store.insert(unseen(
        &fx,
        "col-claim-sent",
        Some(TEST_TX.to_owned()),
        crate::jobs::now_ms(),
    ));
    let active = |core: &mut PioneersCore| -> Value {
        let st: Value = serde_json::from_str(&core.status()).unwrap();
        st["active_job"].clone()
    };
    let mut core = fx.core();
    assert_eq!(active(&mut core)["state"], "not_seen_yet");
    std::fs::write(fx.dir.join("tx-in-block"), "").unwrap();
    let first = active(&mut core);
    assert_eq!(first["id"], "col-claim-sent", "{first}");
    assert_eq!(first["state"], "failed", "{first}");
    assert_eq!(active(&mut core), Value::Null, "named once");
    let store = JobStore::load(fx.dir.clone());
    let mut done = fx.earlier_attempt("done", crate::jobs::now_ms());
    done.id = "col-claim-done".to_owned();
    store.insert(done);
    store.insert(fx.earlier_attempt("failed", crate::jobs::now_ms()));
    let mut core = fx.core();
    assert_eq!(active(&mut core), Value::Null, "ended claims are not named");
    assert_eq!(fx.faucet_claims.load(Ordering::Relaxed), 0);
    let _ = std::fs::remove_dir_all(&fx.dir);

    // Sent long ago with its holding still empty: a new claim would be needed (and the proving
    // tools for it), so it isn't named. Nor is one without a hash, nor one that stopped.
    let fx = claim_fixture("col-sent-claims-old", false, "ok");
    fx.r0vm_installed(false);
    let store = JobStore::load(fx.dir.clone());
    store.insert(unseen(
        &fx,
        "col-claim-old-sent",
        Some(TEST_TX.to_owned()),
        1,
    ));
    let mut core = fx.core();
    assert_eq!(sent(&mut core), json!([]));
    store.insert(unseen(
        &fx,
        "col-claim-old-sent",
        None,
        crate::jobs::now_ms(),
    ));
    let mut core = fx.core();
    assert_eq!(sent(&mut core), json!([]), "no hash: nothing was sent");
    store.insert(fx.earlier_attempt("failed", crate::jobs::now_ms()));
    let mut core = fx.core();
    assert_eq!(sent(&mut core), json!([]));
    assert_eq!(fx.helper_runs(), "");
    let _ = std::fs::remove_dir_all(&fx.dir);

    // Landed meanwhile: recorded in the copies, and not named.
    let fx = claim_fixture("col-sent-claims-landed", true, "ok");
    fx.r0vm_installed(false);
    JobStore::load(fx.dir.clone()).insert(unseen(
        &fx,
        "col-claim-landed",
        Some(TEST_TX.to_owned()),
        crate::jobs::now_ms(),
    ));
    let mut core = fx.core();
    let st: Value = serde_json::from_str(&core.collections_state()).unwrap();
    assert_eq!(st["sent_claims"], json!([]), "{st}");
    assert_eq!(st["copies"][0]["holding"], fx.hold.as_str(), "{st}");
    assert_eq!(fx.helper_runs(), "");
    let _ = std::fs::remove_dir_all(&fx.dir);
}

/// A claim whose send fails because the helper's prover is missing or another version gets the
/// proving tools' words, keeps its saved holding, and the next claim goes into that holding.
#[cfg(unix)]
#[test]
fn a_collection_claim_whose_prover_fails_gets_proving_tools_words_and_keeps_its_holding() {
    use crate::jobs::CLAIM_SEND_PROVER_WORDS;
    let fx = claim_fixture("col-claim-helper-no-prover", false, "ok");
    let mut core = fx.core();
    for (mode, label) in [("no-r0vm", "none"), ("old-r0vm", "an older one")] {
        fx.claim_mode(mode);
        let res: Value = serde_json::from_str(&core.start(
            &Caller::Host,
            "collection_claim",
            &json!({ "config": fx.cfg_id }).to_string(),
        ))
        .unwrap();
        assert_eq!(res["ok"], true, "{label}: {res}");
        let job = wait_for_job(&mut core, res["job_id"].as_str().unwrap());
        assert_eq!(job["state"], "failed", "{label}: {job}");
        assert_eq!(job["error"], CLAIM_SEND_PROVER_WORDS, "{label}: {job}");
        assert_eq!(job["result"]["prover_missing"], true, "{label}: {job}");
        // What the job saved before the send stays: the next claim checks this holding.
        assert_eq!(job["result"]["config"], fx.cfg_id.as_str(), "{job}");
        assert_eq!(job["result"]["holding"], TEST_OTHER_PUB, "{job}");
    }
    fx.claim_mode("");
    let res: Value = serde_json::from_str(&core.start(
        &Caller::Host,
        "collection_claim",
        &json!({ "config": fx.cfg_id }).to_string(),
    ))
    .unwrap();
    let job = wait_for_job(&mut core, res["job_id"].as_str().unwrap());
    assert_eq!(job["state"], "done", "{job}");
    let runs = fx.helper_runs();
    assert_eq!(
        runs.matches("new-public-account").count(),
        1,
        "the first holding is reused: {runs}"
    );
    assert_eq!(
        runs.matches(&format!("collection-claim {TEST_OTHER_PUB}"))
            .count(),
        3,
        "{runs}"
    );
    let _ = std::fs::remove_dir_all(&fx.dir);
}

/// A fake helper for creates: `chunk-upload` and `collection-init` fail as `<dir>/upload-mode`
/// and `<dir>/init-mode` say ("no-r0vm" / "old-r0vm": a send's simulation without RISC Zero's
/// prover 3.1.0, as seen live in 0.7.2; "gone": the picture file went missing; "": it works).
/// Each run's subcommand goes to `<dir>/helper-runs.txt`; r0vm 3.1.0 is beside it.
#[cfg(unix)]
fn create_prover_helper(dir: &Path) -> PathBuf {
    let helper = dir.join("fake-bin").join("pioneers");
    let salt = "78".repeat(32);
    write_exec(
        &helper,
        &format!(
            r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo 'pioneers-cli 0.3.1'; exit 0; fi
sub=""; prev=""; wdir=""
for a in "$@"; do
  if [ "$prev" = "app" ]; then sub="$a"; fi
  if [ "$prev" = "--wallet-dir" ]; then wdir="$a"; fi
  prev="$a"
done
mkdir -p "${{wdir:-/tmp}}"; touch "${{wdir:-/tmp}}/storage.json"
echo "$sub" >> "{dir}/helper-runs.txt"
revert="The transaction reverts when simulated and would still pay its fee, so it was not sent"
fails() {{
  case "$(cat "{dir}/$1-mode" 2>/dev/null)" in
    no-r0vm) echo "FAILED: ChunkTech piece 0 send failed: $revert: Failed to execute program: No such file or directory (os error 2)" >&2; exit 1 ;;
    old-r0vm) printf '%s\n' "FAILED: $revert: Failed to execute program: Your installation of the r0vm server is not compatible with your host's risc0-zkvm crate." "Do one of the following to fix this issue:" "" "* Run cargo risczero install" "" "risc0-zkvm version: 3.1.0" "r0vm server version: 3.0.5" >&2; exit 1 ;;
    cut) echo "SENDING_TX {TEST_TX}" >&2; touch "{dir}/at"; while [ ! -e "{dir}/release" ]; do sleep 0.05; done; exit 1 ;;
    gone) echo "FAILED: Could not read /gone/picture.png: No such file or directory" >&2; exit 1 ;;
  esac
}}
case "$sub" in
  ensure-wallet) echo '{{"public":"{TEST_PUB}","private":"{TEST_PRIV}","created":false}}' ;;
  new-public-account) echo '{{"account":"Public/{TEST_OTHER_PUB}"}}' ;;
  chunk-upload) fails upload; echo '{{"cid":"{LIST_CID_A}","uri":"{LIST_CID_A}","piece_txs":["{TEST_TX}"]}}' ;;
  collection-init) fails init; echo '{{"config":"{TEST_COL}","definition":"{TEST_NFT}","master":"{TEST_GATE}","staging":"{TEST_OTHER_PUB}","salt":"{salt}","tx":"{TEST_TX}"}}' ;;
  *) echo "unknown subcommand: $sub" >&2; exit 1 ;;
esac
"#,
            dir = dir.display(),
        ),
    );
    write_exec(
        &dir.join("fake-bin").join("r0vm"),
        "#!/bin/sh\necho 'r0vm 3.1.0'\n",
    );
    helper
}

/// A chain that holds nothing (each read answers no account) and a faucet that lists anything.
#[cfg(unix)]
fn empty_chain_and_faucet() -> (FakeServer, FakeServer) {
    let rpc = spawn_http_server(|_path, _body| {
        (
            200,
            json!({ "jsonrpc": "2.0", "id": 1, "result": null }).to_string(),
        )
    });
    let faucet = spawn_http_server(|_path, _body| (200, json!({ "ok": true }).to_string()));
    (rpc, faucet)
}

/// A new create without RISC Zero's prover is refused before anything is saved or the faucet is
/// asked; a Resume is refused while it still sends something, with words that keep what was paid;
/// one that is on chain already only lists it, which needs no prover.
#[cfg(unix)]
#[test]
fn a_collection_create_without_the_prover_is_refused_before_anything_is_saved_or_sent() {
    use crate::collections::{CollectionsLocalState, PendingCreateState, PENDING_CREATE_MESSAGE};
    use crate::jobs::{
        JobRecord, JobStore, CREATE_PROVER_WORDS, CREATE_TAKEN_OVER_WORDS,
        RESUME_PROVER_PAID_WORDS, RESUME_PROVER_WORDS,
    };
    if prover_env_set() {
        eprintln!("skipped: RISC0_DEV_MODE or RISC0_SERVER_PATH is set");
        return;
    }
    let dir = temp_dir("col-create-no-prover");
    let helper = create_prover_helper(&dir);
    let r0vm = dir.join("fake-bin").join("r0vm");
    std::fs::remove_file(&r0vm).unwrap();
    let (rpc, faucet) = empty_chain_and_faucet();
    let cfg = test_cfg(&rpc.url, &format!("{}/faucet/pioneers", faucet.url));
    // An unseen send of an earlier create: a refused start must not close it.
    JobStore::load(dir.clone()).insert(JobRecord {
        id: "col-create-unseen".to_owned(),
        op: "collection_create".to_owned(),
        state: "not_seen_yet".to_owned(),
        step: "init".to_owned(),
        words: String::new(),
        tx: Some(TEST_TX.to_owned()),
        block: None,
        result: Value::Null,
        error: None,
        started_ms: 1,
        updated_ms: 1,
    });
    let mut core = PioneersCore::with_config(dir.clone(), cfg, Some(helper));
    let start = |core: &mut PioneersCore, args: &Value| -> Value {
        serde_json::from_str(&core.start(&Caller::Host, "collection_create", &args.to_string()))
            .unwrap()
    };
    let refused = |res: &Value, words: &str| {
        assert_eq!(res["ok"], false, "{res}");
        assert_eq!(res["prover_missing"], true, "{res}");
        assert_eq!(res["helper_outdated"], false, "{res}");
        assert_eq!(res["error"], words, "{res}");
        assert!(res["job_id"].is_null(), "{res}");
    };
    let runs = || std::fs::read_to_string(dir.join("helper-runs.txt")).unwrap_or_default();
    let new_one = json!({ "name": "Orbit Postcards", "copies": 12, "pasted_cid": LIST_CID_A });

    refused(&start(&mut core, &new_one), CREATE_PROVER_WORDS);
    assert!(CollectionsLocalState::load(&dir).pending_create.is_none());
    assert_eq!(faucet.hits.load(Ordering::Relaxed), 0);
    assert_eq!(rpc.hits.load(Ordering::Relaxed), 0);
    assert_eq!(runs(), "", "no helper run");
    let old: Value = serde_json::from_str(&core.job("col-create-unseen")).unwrap();
    assert_eq!(old["state"], "not_seen_yet", "{old}");
    // Per copy too.
    let per_copy = json!({ "name": "Faces", "copies": 2, "pictures": ["/p/a.png", "/p/b.png"] });
    refused(&start(&mut core, &per_copy), CREATE_PROVER_WORDS);
    assert!(CollectionsLocalState::load(&dir).pending_create.is_none());

    // An unfinished collection whose test LEZ came and whose first piece was stored.
    let paid = PendingCreateState {
        name: "Orbit Postcards".to_owned(),
        copies: 12,
        picture_path: "/p/orbit.png".to_owned(),
        step: "upload".to_owned(),
        faucet_tx: Some("22".repeat(32)),
        piece_txs: [(0u32, TEST_TX.to_owned())].into_iter().collect(),
        ..Default::default()
    };
    CollectionsLocalState::set_pending_create(&dir, Some(paid.clone())).unwrap();
    let res = start(&mut core, &new_one);
    assert_eq!(
        res["error"], PENDING_CREATE_MESSAGE,
        "finish or discard it first: {res}"
    );
    let res = start(&mut core, &json!({ "resume": true }));
    refused(&res, RESUME_PROVER_PAID_WORDS);
    assert_eq!(
        CollectionsLocalState::load(&dir).pending_create.as_ref(),
        Some(&paid),
        "all of it is kept"
    );
    // One that stopped before the faucet was asked: nothing was paid.
    let unpaid = PendingCreateState {
        name: "Orbit Postcards".to_owned(),
        copies: 12,
        pasted_cid: LIST_CID_A.to_owned(),
        step: "faucet".to_owned(),
        ..Default::default()
    };
    CollectionsLocalState::set_pending_create(&dir, Some(unpaid)).unwrap();
    refused(
        &start(&mut core, &json!({ "resume": true })),
        RESUME_PROVER_WORDS,
    );
    assert_eq!(faucet.hits.load(Ordering::Relaxed), 0);
    assert_eq!(runs(), "");
    let old: Value = serde_json::from_str(&core.job("col-create-unseen")).unwrap();
    assert_eq!(old["state"], "not_seen_yet", "{old}");

    // On chain already: Resume only lists it, without the prover.
    let on_chain = PendingCreateState {
        uri: Some(LIST_CID_A.to_owned()),
        cid: Some(LIST_CID_A.to_owned()),
        config: Some(TEST_COL.to_owned()),
        definition: Some(TEST_NFT.to_owned()),
        init_tx: Some(TEST_TX.to_owned()),
        step: "list".to_owned(),
        ..paid
    };
    CollectionsLocalState::set_pending_create(&dir, Some(on_chain)).unwrap();
    let res = start(&mut core, &json!({ "resume": true }));
    assert_eq!(res["ok"], true, "{res}");
    let job = wait_for_job(&mut core, res["job_id"].as_str().unwrap());
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(job["result"]["config"], TEST_COL, "{job}");
    assert!(CollectionsLocalState::load(&dir).pending_create.is_none());
    assert!(!runs().contains("chunk-upload") && !runs().contains("collection-init"));
    let old: Value = serde_json::from_str(&core.job("col-create-unseen")).unwrap();
    assert_eq!(
        old["words"], CREATE_TAKEN_OVER_WORDS,
        "a started one takes it over: {old}"
    );

    // Installed: a new create starts.
    write_exec(&r0vm, "#!/bin/sh\necho 'r0vm 3.1.0'\n");
    let res = start(&mut core, &new_one);
    assert_eq!(res["ok"], true, "{res}");
    let _ = wait_for_job(&mut core, res["job_id"].as_str().unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A create whose upload or collection send fails because the helper's prover is missing or
/// another version gets the proving tools' words and is kept for Resume; a missing picture keeps
/// its own words. Each part is sent once in all.
#[cfg(unix)]
#[test]
fn a_create_whose_prover_fails_gets_proving_tools_words_and_is_kept() {
    use crate::collections::{CollectionsLocalState, PendingCreateState};
    use crate::jobs::CREATE_SEND_PROVER_WORDS;
    let dir = temp_dir("col-create-helper-no-prover");
    let helper = create_prover_helper(&dir);
    let (rpc, faucet) = empty_chain_and_faucet();
    let cfg = test_cfg(&rpc.url, &format!("{}/faucet/pioneers", faucet.url));
    let mut core = PioneersCore::with_config(dir.clone(), cfg, Some(helper));
    let paid = PendingCreateState {
        name: "Orbit Postcards".to_owned(),
        copies: 12,
        picture_path: "/p/orbit.png".to_owned(),
        step: "upload".to_owned(),
        faucet_tx: Some("22".repeat(32)),
        ..Default::default()
    };
    CollectionsLocalState::set_pending_create(&dir, Some(paid.clone())).unwrap();
    let mode = |what: &str, m: &str| std::fs::write(dir.join(format!("{what}-mode")), m).unwrap();
    let resume = |core: &mut PioneersCore| -> Value {
        let res: Value = serde_json::from_str(&core.start(
            &Caller::Host,
            "collection_create",
            r#"{"resume":true}"#,
        ))
        .unwrap();
        assert_eq!(res["ok"], true, "{res}");
        wait_for_job(core, res["job_id"].as_str().unwrap())
    };
    let runs = || std::fs::read_to_string(dir.join("helper-runs.txt")).unwrap_or_default();

    for (m, label) in [("no-r0vm", "none"), ("old-r0vm", "an older one")] {
        mode("upload", m);
        let job = resume(&mut core);
        assert_eq!(job["state"], "failed", "{label}: {job}");
        assert_eq!(job["error"], CREATE_SEND_PROVER_WORDS, "{label}: {job}");
        assert_eq!(job["result"]["prover_missing"], true, "{label}: {job}");
        let kept = CollectionsLocalState::load(&dir).pending_create.unwrap();
        assert_eq!(kept.faucet_tx, paid.faucet_tx, "{label}");
        assert!(kept.uri.is_none(), "{label}");
    }
    // A picture that went missing is not about the tools.
    mode("upload", "gone");
    let job = resume(&mut core);
    assert_eq!(job["state"], "failed", "{job}");
    assert_ne!(job["error"], CREATE_SEND_PROVER_WORDS, "{job}");
    assert!(
        job["error"].as_str().unwrap().contains("Could not read"),
        "{job}"
    );
    assert_ne!(job["result"]["prover_missing"], true, "{job}");

    // Stored; then creating it on chain fails for want of the prover.
    mode("upload", "");
    for (m, label) in [("no-r0vm", "none"), ("old-r0vm", "an older one")] {
        mode("init", m);
        let job = resume(&mut core);
        assert_eq!(job["state"], "failed", "{label}: {job}");
        assert_eq!(job["error"], CREATE_SEND_PROVER_WORDS, "{label}: {job}");
        assert_eq!(job["result"]["prover_missing"], true, "{label}: {job}");
        let kept = CollectionsLocalState::load(&dir).pending_create.unwrap();
        assert_eq!(
            kept.uri.as_deref(),
            Some(LIST_CID_A),
            "{label}: the picture is kept"
        );
        assert!(
            kept.staging.is_some() && kept.salt.is_some(),
            "{label}: its addresses too"
        );
        assert!(kept.config.is_none(), "{label}");
    }
    mode("init", "");
    let job = resume(&mut core);
    assert_eq!(job["state"], "done", "{job}");
    assert!(CollectionsLocalState::load(&dir).pending_create.is_none());
    let r = runs();
    assert_eq!(
        r.matches("chunk-upload").count(),
        4,
        "stored once after three failures: {r}"
    );
    assert_eq!(r.matches("collection-init").count(), 3, "{r}");
    assert_eq!(
        r.matches("new-public-account").count(),
        1,
        "one staging account: {r}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The collection itself was being sent when the app was killed (0.8.3): the first Resume says it
/// may still arrive and sends nothing, the second one is the person's yes.
#[cfg(unix)]
#[test]
fn a_create_cut_off_around_its_send_asks_before_it_sends_again() {
    use crate::collections::{CollectionsLocalState, PendingCreateState};
    let dir = temp_dir("col-create-cut");
    let helper = create_prover_helper(&dir);
    let (rpc, faucet) = empty_chain_and_faucet();
    let cfg = test_cfg(&rpc.url, &format!("{}/faucet/pioneers", faucet.url));
    let pending = PendingCreateState {
        name: "Orbit Postcards".to_owned(),
        copies: 12,
        step: "init".to_owned(),
        uri: Some(LIST_CID_A.to_owned()),
        faucet_tx: Some("22".repeat(32)),
        ..Default::default()
    };
    CollectionsLocalState::set_pending_create(&dir, Some(pending)).unwrap();
    std::fs::write(dir.join("init-mode"), "cut").unwrap();
    let resume = |core: &mut PioneersCore| -> Value {
        let args = r#"{"resume":true}"#;
        serde_json::from_str(&core.start(&Caller::Host, "collection_create", args)).unwrap()
    };
    let mut core = PioneersCore::with_config(dir.clone(), cfg.clone(), Some(helper.clone()));
    assert_eq!(resume(&mut core)["ok"], true);
    wait_for_file(&dir.join("at"));
    std::fs::write(dir.join("init-mode"), "").unwrap();
    let copy = dir.join("reopened-1");
    copy_data(&dir, &copy);
    let sends = || {
        let runs = std::fs::read_to_string(dir.join("helper-runs.txt")).unwrap_or_default();
        runs.matches("collection-init").count()
    };
    let mut core = PioneersCore::with_config(copy.clone(), cfg, Some(helper));
    let first = resume(&mut core);
    let job = wait_for_job(&mut core, first["job_id"].as_str().unwrap());
    assert_eq!(
        job["error"],
        "This collection may still be on its way. Give it a few minutes. If it doesn't show up, press Resume again.",
        "{job}"
    );
    assert_eq!(sends(), 1);
    let second = resume(&mut core);
    let job = wait_for_job(&mut core, second["job_id"].as_str().unwrap());
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(sends(), 2);
    let _ = std::fs::write(dir.join("release"), "1");
}

#[test]
fn collection_prover_failures_map_to_proving_tools_words_only_for_the_prover() {
    use crate::jobs::sounds_prover_missing;
    for raw in [
        "ChunkTech piece 0 send failed: The transaction reverts when simulated and would still pay its fee, so it was not sent: Failed to execute program: No such file or directory (os error 2)",
        "The transaction reverts when simulated and would still pay its fee, so it was not sent: Failed to execute program: Your installation of the r0vm server is not compatible with your host's risc0-zkvm crate.",
        "r0vm server version: 3.0.5",
    ] {
        assert!(sounds_prover_missing(raw), "{raw}");
    }
    for raw in [
        "Could not read /gone/picture.png: No such file or directory",
        "Sent (ab), not in a block yet. Do not send again; check again shortly.",
        "The transaction reverts when simulated and would still pay its fee, so it was not sent: insufficient balance",
        crate::wallet::HELPER_BUSY_WORDS,
    ] {
        assert!(!sounds_prover_missing(raw), "{raw}");
    }
}

// ── 0.7.0: off-chain membership proofs for other apps ─────────────────────────

const APP_NONCE: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0";

/// A sequencer for off-chain proofs: `getTransaction` says TEST_TX landed in block 30 and
/// `getAccountView` of the slot account (the fake helper's TEST_GATE) answers `fact`, if any.
fn spawn_fact_chain(fact: Arc<Mutex<Option<Vec<u8>>>>) -> FakeServer {
    spawn_http_server(move |_, body| {
        let req: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        match req["method"].as_str().unwrap_or("") {
            "getTransaction" => (200, json!({ "result": [{}, 30] }).to_string()),
            "getAccountView" => {
                let states = match fact.lock().unwrap().clone() {
                    Some(raw) => json!({ TEST_GATE: raw }),
                    None => json!({}),
                };
                (
                    200,
                    json!({ "result": { "data": { "actor_states": states } } }).to_string(),
                )
            }
            _ => (200, json!({ "result": null }).to_string()),
        }
    })
}

/// A pass as the gate writes it: `[1, 1] ‖ binding ‖ not_before ‖ expires_at` (u64 LE).
fn fact_bytes(binding_hex: &str, not_before: u64, expires_at: u64) -> Vec<u8> {
    let mut out = vec![1u8, 1];
    out.extend(hex::decode(binding_hex).unwrap());
    out.extend(not_before.to_le_bytes());
    out.extend(expires_at.to_le_bytes());
    out
}

fn env_of(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap()
}

/// Polls an off-chain proof as `caller` until `done(view)` or 10 s.
fn wait_offchain(
    core: &mut PioneersCore,
    caller: &Caller,
    id: &str,
    done: impl Fn(&Value) -> bool,
) -> Value {
    for _ in 0..400 {
        let v = env_of(&core.membership_proof_status(caller, id));
        if done(&v) {
            return v;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("off-chain proof {id} did not get there in time");
}

fn offchain_ask(purpose: &str) -> String {
    json!({
        "program": TEST_NFT,
        "collection": TEST_COL,
        "purpose": purpose,
        "nonce": APP_NONCE,
        "ttl": 3_600_000
    })
    .to_string()
}

/// T1/T2: a third-party app (reported as `my_club_ui_backend`) asks off chain. The proof is
/// bound to "my_club_ui", the zone, and the purpose and nonce exactly as sent; the app gets
/// the five canonical fields, and only once the pass reads back from chain with that binding.
#[test]
fn offchain_proof_for_another_app_is_bound_to_its_name_and_ready_only_once_its_pass_reads_back() {
    let dir = temp_dir("offchain");
    let helper = write_fake_helper(&dir, true, "ok");
    let fact = Arc::new(Mutex::new(None));
    let chain = spawn_fact_chain(fact.clone());
    let cfg = test_cfg(&chain.url, "");
    let mut core = PioneersCore::with_config(dir.clone(), cfg.clone(), Some(helper));
    let _ = status_synced(&mut core);
    let wdir = dir.join("wallet");
    std::fs::write(wdir.join("holds"), "").unwrap();

    let app = Caller::App("my_club_ui_backend".to_owned());
    let other = Caller::App("other_ui".to_owned());
    let owner = Caller::App(OWNER_APP.to_owned());

    // get_config: public, with the proof block the gate SDK reads (no account data).
    let config = env_of(&core.get_config());
    let mp = &config["value"]["membership_proof"];
    assert_eq!(mp["gate"], TEST_GATE);
    assert_eq!(mp["collections"], json!([TEST_COL]));
    assert_eq!(mp["prover"], "ready");
    assert_eq!(config["value"]["zone"]["zone_id"], cfg.zone_id.as_str());
    assert_eq!(config["value"]["wallet_sdk"]["app"], OWNER_APP);
    for leak in [TEST_PUB, TEST_PRIV, "balance"] {
        assert!(
            !config.to_string().contains(leak),
            "get_config shows {leak}"
        );
    }

    // Edge spaces and a leading '-' are kept: the app's verifier rebuilds these exact bytes.
    let purpose = "  -Open the lounge, \u{fc}n\u{ef}code \u{2713} ";
    let asked = env_of(&core.request_membership_proof(&app, &offchain_ask(purpose)));
    assert_eq!(asked["success"], true, "{asked}");
    let id = asked["value"]["request"].as_str().unwrap().to_owned();
    assert_eq!(asked["value"]["status"]["state"], "awaiting-approval");
    assert!(asked["value"]["status"].get("check").is_none(), "{asked}");

    // The sheet: the old keys stay, the new ones are added.
    let pending = env_of(&core.pending_requests(&owner));
    let item = pending["value"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id.as_str())
        .unwrap()
        .clone();
    assert_eq!(item["app"], "my_club_ui");
    assert!(item.get("check").is_none());
    let sheet = &item["sheet"];
    for key in [
        "title",
        "app",
        "mode",
        "program",
        "collection",
        "purpose",
        "username",
        "what_becomes_public",
        "what_stays_private",
        "proving_note",
        "caller",
        "collection_name",
        "this_app_learns",
        "chain_sees",
        "nobody_learns",
        "cost",
        "time",
        "note",
    ] {
        assert!(sheet.get(key).is_some(), "sheet has no {key}: {sheet}");
    }
    assert_eq!(sheet["purpose"], purpose);
    assert_eq!(sheet["caller"], "my_club_ui_backend");
    assert_eq!(sheet["app"], "my_club_ui");
    assert_eq!(sheet["mode"], "offchain");
    assert_eq!(sheet["collection_name"], "Logos Pioneers");
    assert!(sheet["title"]
        .as_str()
        .unwrap()
        .starts_with("my_club_ui asks you"));
    let text = sheet.to_string();
    assert!(!text.contains("fresh"), "a pass is never fresh: {text}");
    assert!(!text.contains("collection becomes public"), "{text}");

    // Another app can't read it; the owner can (the approval sheet).
    assert_eq!(
        env_of(&core.membership_proof_status(&other, &id))["success"],
        false
    );
    assert_eq!(
        env_of(&core.membership_proof_status(&owner, &id))["success"],
        true
    );

    let want = crate::sdk::offchain_binding(&cfg, TEST_COL, "my_club_ui", purpose, APP_NONCE)
        .map(hex::encode)
        .unwrap();
    std::fs::write(wdir.join("offchain-binding"), &want).unwrap();
    let ok = env_of(&core.approve_request(&owner, &id, ""));
    assert_eq!(ok["success"], true, "{ok}");

    // Landed, but its pass isn't readable yet: not ready.
    let sent = wait_offchain(&mut core, &app, &id, |v| v["value"]["state"] == "sent");
    assert_eq!(
        sent["value"]["status"]["state"], "waiting-for-block",
        "{sent}"
    );
    std::thread::sleep(Duration::from_millis(200));
    let still = env_of(&core.membership_proof_status(&app, &id));
    assert_eq!(still["value"]["state"], "sent", "{still}");

    // The pass reads back with this request's binding: ready, with its own window.
    let nb = crate::jobs::now_ms() - crate::jobs::now_ms() % 600_000;
    *fact.lock().unwrap() = Some(fact_bytes(&want, nb, nb + 3_600_000));
    let ready = wait_offchain(&mut core, &app, &id, |v| v["value"]["state"] != "sent");
    assert_eq!(ready["value"]["state"], "done", "{ready}");
    assert_eq!(ready["value"]["status"]["state"], "ready");
    let proof = &ready["value"]["status"]["proof"];
    let mut keys: Vec<&str> = proof
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        ["expires_at", "gate", "not_before", "slot", "tx_hash"],
        "{proof}"
    );
    assert_eq!(proof["gate"], TEST_GATE);
    assert_eq!(proof["slot"], TEST_SLOT);
    assert_eq!(proof["tx_hash"], TEST_TX);
    assert_eq!(proof["not_before"], nb);
    assert_eq!(proof["expires_at"], nb + 3_600_000);
    assert!(!ready.to_string().contains(TEST_PRIV));
    assert!(!ready.to_string().contains("pay_net_debit"));

    // What the helper was given: the app's name, the purpose as the hex of its exact bytes.
    let args = std::fs::read_to_string(wdir.join("offchain-args")).unwrap();
    let args: Vec<&str> = args.lines().collect();
    assert!(args.contains(&"--offchain"), "{args:?}");
    assert!(args.contains(&"--caller-identity=my_club_ui"), "{args:?}");
    let purpose_hex = format!("--purpose-hex={}", hex::encode(purpose.as_bytes()));
    assert!(args.contains(&purpose_hex.as_str()), "{args:?}");
    let nonce_arg = format!("--app-nonce={APP_NONCE}");
    assert!(args.contains(&nonce_arg.as_str()), "{args:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Core 0.7.0: once the helper says the proof went out, the app reads "waiting for a block"
/// while the helper still runs, and the request is done as soon as its pass reads back from
/// chain, before the helper has finished; the helper's own answer later doesn't change that.
#[test]
fn offchain_proof_waits_for_a_block_once_sent_and_is_done_before_its_helper_ends() {
    let dir = temp_dir("offchain-early");
    let helper = write_fake_helper(&dir, true, "ok");
    let fact = Arc::new(Mutex::new(None));
    let chain = spawn_fact_chain(fact.clone());
    let cfg = test_cfg(&chain.url, "");
    let mut core = PioneersCore::with_config(dir.clone(), cfg.clone(), Some(helper));
    let _ = status_synced(&mut core);
    let wdir = dir.join("wallet");
    std::fs::write(wdir.join("holds"), "").unwrap();
    let app = Caller::App("my_club_ui".to_owned());
    let owner = Caller::App(OWNER_APP.to_owned());
    let want = crate::sdk::offchain_binding(&cfg, TEST_COL, "my_club_ui", "Open", APP_NONCE)
        .map(hex::encode)
        .unwrap();
    std::fs::write(wdir.join("offchain-binding"), &want).unwrap();
    std::fs::write(wdir.join("prove-waits"), "").unwrap();
    let id = env_of(&core.request_membership_proof(&app, &offchain_ask("Open")))["value"]
        ["request"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        env_of(&core.approve_request(&owner, &id, ""))["success"],
        true
    );

    // Sent, its helper still at work: the app reads the stage, the request is still running.
    let sent = wait_offchain(&mut core, &app, &id, |v| {
        v["value"]["status"]["state"] == "waiting-for-block"
    });
    assert_eq!(sent["value"]["state"], "running", "{sent}");
    assert_eq!(sent["value"]["status"]["sent"], "proof", "{sent}");
    assert_eq!(sent["value"]["status"]["tx_hash"], TEST_TX, "{sent}");
    // The owner's sheet reads the same.
    let seen = env_of(&core.membership_proof_status(&owner, &id));
    assert_eq!(seen["value"]["status"]["state"], "waiting-for-block");
    // In a block, but the pass isn't readable yet: still waiting, never failed.
    std::thread::sleep(Duration::from_millis(200));
    let still = env_of(&core.membership_proof_status(&app, &id));
    assert_eq!(still["value"]["state"], "running", "{still}");
    assert_eq!(still["value"]["status"]["state"], "waiting-for-block");

    // The pass reads back: done, while the helper still runs.
    let nb = crate::jobs::now_ms() - crate::jobs::now_ms() % 600_000;
    *fact.lock().unwrap() = Some(fact_bytes(&want, nb, nb + 3_600_000));
    let ready = wait_offchain(&mut core, &app, &id, |v| v["value"]["state"] == "done");
    assert_eq!(ready["value"]["status"]["state"], "ready", "{ready}");
    assert_eq!(ready["value"]["status"]["proof"]["tx_hash"], TEST_TX);
    assert_eq!(
        ready["value"]["status"]["proof"]["expires_at"],
        nb + 3_600_000
    );
    assert!(wdir.join("prove-waits").exists());

    // The helper ends with its own answer: done is kept, the same pass and the same send time.
    let sent_ms = || {
        let saved: Value =
            serde_json::from_slice(&std::fs::read(dir.join("provider.json")).unwrap()).unwrap();
        saved["requests"]
            .as_array()
            .and_then(|l| l.iter().find(|r| r["id"] == id.as_str()))
            .and_then(|r| r["sent_ms"].as_u64())
    };
    let first_sent = sent_ms();
    assert!(first_sent.is_some(), "{first_sent:?}");
    std::fs::remove_file(wdir.join("prove-waits")).unwrap();
    for _ in 0..200 {
        if !wdir.join(".helper-running").exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    std::thread::sleep(Duration::from_millis(300));
    let after = env_of(&core.membership_proof_status(&app, &id));
    assert_eq!(after["value"]["state"], "done", "{after}");
    assert_eq!(
        after["value"]["status"], ready["value"]["status"],
        "{after}"
    );
    assert_eq!(sent_ms(), first_sent);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A helper from before the SENDING_PROOF line: no early stage (it stays proving while the helper
/// runs), then sent and done from the helper's own answer, as before core 0.7.0's change.
#[test]
fn offchain_proof_from_a_helper_without_the_sending_line_ends_as_before() {
    let dir = temp_dir("offchain-nomark");
    let helper = write_fake_helper(&dir, true, "ok");
    let fact = Arc::new(Mutex::new(None));
    let chain = spawn_fact_chain(fact.clone());
    let cfg = test_cfg(&chain.url, "");
    let mut core = PioneersCore::with_config(dir.clone(), cfg.clone(), Some(helper));
    let _ = status_synced(&mut core);
    let wdir = dir.join("wallet");
    std::fs::write(wdir.join("holds"), "").unwrap();
    let app = Caller::App("my_club_ui".to_owned());
    let owner = Caller::App(OWNER_APP.to_owned());
    let want = crate::sdk::offchain_binding(&cfg, TEST_COL, "my_club_ui", "Open", APP_NONCE)
        .map(hex::encode)
        .unwrap();
    std::fs::write(wdir.join("offchain-binding"), &want).unwrap();
    std::fs::write(wdir.join("prove-no-mark"), "").unwrap();
    std::fs::write(wdir.join("prove-waits"), "").unwrap();
    // The pass is readable from the start: only the helper's answer may make it done here.
    let nb = crate::jobs::now_ms() - crate::jobs::now_ms() % 600_000;
    *fact.lock().unwrap() = Some(fact_bytes(&want, nb, nb + 3_600_000));
    let id = env_of(&core.request_membership_proof(&app, &offchain_ask("Open")))["value"]
        ["request"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        env_of(&core.approve_request(&owner, &id, ""))["success"],
        true
    );
    let proving = wait_offchain(&mut core, &app, &id, |v| {
        v["value"]["status"]["state"] == "proving"
    });
    assert_eq!(proving["value"]["state"], "running", "{proving}");
    for _ in 0..12 {
        std::thread::sleep(Duration::from_millis(25));
        let v = env_of(&core.membership_proof_status(&app, &id));
        assert_eq!(v["value"]["state"], "running", "{v}");
        assert_eq!(v["value"]["status"]["state"], "proving", "{v}");
    }
    std::fs::remove_file(wdir.join("prove-waits")).unwrap();
    let ready = wait_offchain(&mut core, &app, &id, |v| v["value"]["state"] == "done");
    assert_eq!(ready["value"]["status"]["state"], "ready", "{ready}");
    assert_eq!(ready["value"]["status"]["proof"]["tx_hash"], TEST_TX);
    assert_eq!(
        ready["value"]["status"]["proof"]["expires_at"],
        nb + 3_600_000
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Core 0.7.0: the sheet names the asking app as its package does, next to its module name;
/// a manifest that is not that app's, too big or unreadable leaves the module name alone.
#[test]
fn the_sheet_names_the_app_as_its_package_does_beside_its_module_name() {
    let user = temp_dir("display-name");
    let data = user
        .join("module_data")
        .join("logos_pioneers_core")
        .join("ab12");
    std::fs::create_dir_all(&data).unwrap();
    let put = |sub: &str, app: &str, body: &str| {
        let d = user.join(sub).join(app);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("manifest.json"), body).unwrap();
    };
    put(
        "plugins",
        "my_club_ui",
        r#"{"name":"my_club_ui","display_name":"My  Club\u202e"}"#,
    );
    put(
        "plugins",
        "liar_ui",
        r#"{"name":"logos_pioneers","display_name":"Logos Pioneers"}"#,
    );
    put(
        "modules",
        "core_only",
        r#"{"name":"core_only","display_name":"Core Only"}"#,
    );
    put(
        "plugins",
        "blank_ui",
        r#"{"name":"blank_ui","display_name":" \u200b "}"#,
    );
    put(
        "plugins",
        "long_ui",
        &format!(
            r#"{{"name":"long_ui","display_name":"{}"}}"#,
            "A".repeat(90)
        ),
    );
    put(
        "plugins",
        "big_ui",
        &format!(
            r#"{{"name":"big_ui","display_name":"Big","pad":"{}"}}"#,
            "x".repeat(70_000)
        ),
    );
    let name = |app: &str| crate::sdk::requester_display_name(&data, app);
    assert_eq!(name("my_club_ui").as_deref(), Some("My Club"));
    assert_eq!(name("core_only").as_deref(), Some("Core Only"));
    assert_eq!(name("liar_ui"), None, "a manifest of another name");
    assert_eq!(name("blank_ui"), None);
    assert_eq!(name("long_ui").unwrap().chars().count(), 40);
    assert_eq!(name("big_ui"), None, "too big to read");
    assert_eq!(name("missing_ui"), None);
    for bad in ["..", ".", "../plugins/my_club_ui", "my_club_ui/..", ""] {
        assert_eq!(name(bad), None, "{bad}");
    }
    // Not the Basecamp layout: no name.
    let other = user.join("elsewhere").join("ab12");
    std::fs::create_dir_all(&other).unwrap();
    assert_eq!(
        crate::sdk::requester_display_name(&other, "my_club_ui"),
        None
    );
    assert_eq!(
        crate::sdk::clean_display_name("\u{2066}Club\u{2069}\n Night\u{0007}").as_deref(),
        Some("Club Night")
    );

    // On the sheet: the title has both, and display_name is its own key.
    let cfg = test_cfg("http://127.0.0.1:9", "");
    let mut core = PioneersCore::with_config(data.clone(), cfg, None);
    let app = Caller::App("my_club_ui".to_owned());
    let _ = core.request_membership_proof(&app, &offchain_ask("Open"));
    let pending = env_of(&core.pending_requests(&Caller::App(OWNER_APP.to_owned())));
    let sheet = &pending["value"][0]["sheet"];
    assert_eq!(sheet["display_name"], "My Club", "{sheet}");
    assert_eq!(sheet["app"], "my_club_ui");
    assert!(
        sheet["title"]
            .as_str()
            .unwrap()
            .starts_with("My Club (my_club_ui) asks you"),
        "{sheet}"
    );
    let _ = std::fs::remove_dir_all(&user);
}

/// Core 0.7.0: the proof sheet quotes the likely fee at the base fees now and the most it needs
/// on hand; at the testnet's 8/8 the likely fee covers the 5,288,392 the first proof paid.
#[test]
fn the_proof_sheet_quotes_a_likely_fee_that_covers_a_real_proof() {
    use crate::sdk::{proof_quote, ProofQuote};
    let q = proof_quote(9_500_000, Some((8, 8)));
    assert!(q.likely.unwrap() >= 5_288_392, "{q:?}");
    assert_eq!(q.likely, Some(5_400_000));
    assert_eq!(q.at_most, 9_500_000);
    assert_eq!(
        q.words(),
        "About 5.4M test LEZ in fees (at most 9.5M). The wallet needs 9.5M on hand to start."
    );
    // Fees up: the most is never below the likely fee.
    let high = proof_quote(9_500_000, Some((20, 20)));
    assert_eq!(high.at_most, high.likely.unwrap());
    // Base fees unread: the most only.
    assert_eq!(
        proof_quote(9_500_000, None),
        ProofQuote {
            likely: None,
            at_most: 9_500_000
        }
    );

    // On the sheet, read from the chain's getFeeState.
    let chain = spawn_http_server(|_, body| {
        let req: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        match req["method"].as_str().unwrap_or("") {
            "getFeeState" => (
                200,
                json!({ "result": { "base_fee_exec": 8, "base_fee_stor": 8 } }).to_string(),
            ),
            _ => (200, json!({ "result": null }).to_string()),
        }
    });
    let mut core =
        PioneersCore::with_config(temp_dir("proof-quote"), test_cfg(&chain.url, ""), None);
    let app = Caller::App("my_club_ui".to_owned());
    let _ = core.request_membership_proof(&app, &offchain_ask("Open"));
    let pending = env_of(&core.pending_requests(&Caller::App(OWNER_APP.to_owned())));
    let sheet = &pending["value"][0]["sheet"];
    assert_eq!(sheet["cost_likely"], "5400000", "{sheet}");
    assert_eq!(sheet["cost_at_most"], "9500000", "{sheet}");
    assert!(
        sheet["cost"].as_str().unwrap().starts_with("About 5.4M"),
        "{sheet}"
    );
    // How the app says "good until about HH:MM".
    assert_eq!(sheet["pass_ms"], 3_600_000);
    assert_eq!(sheet["pass_quant_ms"], 600_000);
    assert_eq!(sheet["pass_skew_ms"], 30_000);
    let learns = sheet["this_app_learns"].to_string();
    assert!(
        learns.contains("up to 1 hour from when you approve"),
        "{learns}"
    );
    assert!(!learns.contains("from proving"), "{learns}");
}

/// 0.7.0: get_config doesn't offer on-chain proofs to other apps.
#[test]
fn get_config_does_not_offer_onchain_proofs() {
    let mut core = PioneersCore::with_config(
        temp_dir("config-features"),
        test_cfg("http://127.0.0.1:9", ""),
        None,
    );
    let v = env_of(&core.get_config());
    let features = v["value"]["features"].as_array().unwrap();
    assert!(features.iter().any(|f| f == "membership_proof"), "{v}");
    assert!(
        !features.iter().any(|f| f == "membership_proof_onchain"),
        "{v}"
    );
}

/// T2: a proof whose binding isn't the request's is never handed out: from the helper (at
/// once) or on chain (once the wait is over).
#[test]
fn offchain_proof_with_another_binding_ends_unexpected_outcome() {
    let dir = temp_dir("offchain-bad");
    let helper = write_fake_helper(&dir, true, "ok");
    let fact = Arc::new(Mutex::new(None));
    let chain = spawn_fact_chain(fact.clone());
    let cfg = test_cfg(&chain.url, "");
    let mut core = PioneersCore::with_config(dir.clone(), cfg.clone(), Some(helper));
    let _ = status_synced(&mut core);
    let wdir = dir.join("wallet");
    std::fs::write(wdir.join("holds"), "").unwrap();
    let app = Caller::App("my_club_ui".to_owned());
    let owner = Caller::Host;

    // The helper reports another binding.
    std::fs::write(wdir.join("offchain-binding"), "ab".repeat(32)).unwrap();
    let id = env_of(&core.request_membership_proof(&app, &offchain_ask("Open")))["value"]
        ["request"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        env_of(&core.approve_request(&owner, &id, ""))["success"],
        true
    );
    let v = wait_offchain(&mut core, &app, &id, |v| v["value"]["state"] == "failed");
    assert_eq!(v["value"]["status"]["code"], "UNEXPECTED_OUTCOME", "{v}");

    // The helper is right, but the pass on chain carries another binding.
    let want = crate::sdk::offchain_binding(&cfg, TEST_COL, "my_club_ui", "Open", APP_NONCE)
        .map(hex::encode)
        .unwrap();
    std::fs::write(wdir.join("offchain-binding"), &want).unwrap();
    let nb = crate::jobs::now_ms() - crate::jobs::now_ms() % 600_000;
    *fact.lock().unwrap() = Some(fact_bytes(&"cd".repeat(32), nb, nb + 3_600_000));
    let id = env_of(&core.request_membership_proof(&app, &offchain_ask("Open")))["value"]
        ["request"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        env_of(&core.approve_request(&owner, &id, ""))["success"],
        true
    );
    let v = wait_offchain(&mut core, &app, &id, |v| v["value"]["state"] == "failed");
    assert_eq!(v["value"]["status"]["code"], "UNEXPECTED_OUTCOME", "{v}");
    assert!(v["value"]["status"].get("proof").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// T2: request-time refusals start with their code, as the gate SDK reads them.
#[test]
fn offchain_request_refusals_start_with_their_code() {
    let dir = temp_dir("offchain-refuse");
    let helper = write_fake_helper(&dir, true, "ok");
    let mut core = PioneersCore::with_config(
        dir.clone(),
        test_cfg("http://127.0.0.1:9", ""),
        Some(helper),
    );
    let app = Caller::App("my_club_ui".to_owned());
    let ask = |program: &str, collection: &str, purpose: &str, nonce: &str| {
        json!({
            "program": program, "collection": collection, "purpose": purpose,
            "nonce": nonce, "ttl": 3_600_000
        })
        .to_string()
    };
    let refused = |core: &mut PioneersCore, body: String, code: &str| {
        let v = env_of(&core.request_membership_proof(&app, &body));
        assert_eq!(v["success"], false, "{v}");
        let e = v["error"].as_str().unwrap();
        assert!(e.starts_with(&format!("{code}: ")), "{e}");
    };
    refused(
        &mut core,
        ask(TEST_NFT, TEST_ROOM, "Open", APP_NONCE),
        "UNSUPPORTED_COLLECTION",
    );
    refused(
        &mut core,
        ask(TEST_ROOM, TEST_COL, "Open", APP_NONCE),
        "UNSUPPORTED_COLLECTION",
    );
    refused(
        &mut core,
        ask(TEST_NFT, TEST_COL, "Open", &format!(" {APP_NONCE}")),
        "BAD_REQUEST",
    );
    refused(
        &mut core,
        ask(TEST_NFT, TEST_COL, "Open", &APP_NONCE[..62]),
        "BAD_REQUEST",
    );
    refused(
        &mut core,
        ask(TEST_NFT, TEST_COL, "Open \u{202e}egnuol", APP_NONCE),
        "BAD_REQUEST",
    );
    refused(
        &mut core,
        ask(TEST_NFT, TEST_COL, &"x".repeat(121), APP_NONCE),
        "BAD_REQUEST",
    );
    refused(&mut core, "[]".to_owned(), "BAD_REQUEST");
    let v = env_of(&core.request_membership_proof(&Caller::Unknown, &offchain_ask("Open")));
    assert!(
        v["error"].as_str().unwrap().starts_with("UNKNOWN_CALLER: "),
        "{v}"
    );
    // An upper-case nonce is the same bytes: taken.
    let v = env_of(&core.request_membership_proof(
        &app,
        &ask(TEST_NFT, TEST_COL, "", &APP_NONCE.to_ascii_uppercase()),
    ));
    assert_eq!(v["success"], true, "{v}");
    for _ in 1..8 {
        let _ = core.request_membership_proof(&app, &offchain_ask("Open"));
    }
    refused(&mut core, offchain_ask("Open"), "TOO_MANY_REQUESTS");

    // Not deployed here (no gate): no collection is proven.
    let mut cfg = test_cfg("http://127.0.0.1:9", "");
    cfg.gate = String::new();
    let mut bare = PioneersCore::with_config(temp_dir("offchain-nogate"), cfg, None);
    let config = env_of(&bare.get_config());
    assert_eq!(
        config["value"]["membership_proof"]["collections"],
        json!([])
    );
    let v = env_of(&bare.request_membership_proof(&app, &offchain_ask("Open")));
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .starts_with("UNSUPPORTED_COLLECTION: "),
        "{v}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// T2/T3: without the proving tools a pending request says `needs_prover`, `get_config` says
/// "missing", and approving it ends the request PROVER_MISSING (status.code), as the SDK reads.
#[test]
fn offchain_request_without_the_prover_says_needs_prover_then_prover_missing() {
    let dir = temp_dir("offchain-noprover");
    let mut core = PioneersCore::with_config(dir.clone(), test_cfg("http://127.0.0.1:9", ""), None);
    let app = Caller::App("my_club_ui".to_owned());
    let owner = Caller::App(OWNER_APP.to_owned());

    assert_eq!(
        env_of(&core.get_config())["value"]["membership_proof"]["prover"],
        "missing"
    );
    let asked = env_of(&core.request_membership_proof(&app, &offchain_ask("Open")));
    assert_eq!(asked["success"], true, "{asked}");
    assert_eq!(asked["value"]["status"]["check"], "needs_prover", "{asked}");
    let id = asked["value"]["request"].as_str().unwrap().to_owned();
    let st = env_of(&core.membership_proof_status(&app, &id));
    assert_eq!(st["value"]["status"]["check"], "needs_prover");
    assert_eq!(st["value"]["state"], "pending");
    let pending = env_of(&core.pending_requests(&owner));
    let item = &pending["value"][0];
    assert_eq!(item["check"], "needs_prover", "{item}");
    assert_eq!(item["sheet"]["check"], "needs_prover");

    let refused = env_of(&core.approve_request(&owner, &id, ""));
    assert_eq!(refused["success"], false);
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .starts_with("PROVER_MISSING: "),
        "{refused}"
    );
    let st = env_of(&core.membership_proof_status(&app, &id));
    assert_eq!(st["value"]["state"], "failed", "{st}");
    assert_eq!(st["value"]["status"]["state"], "failed");
    assert_eq!(st["value"]["status"]["code"], "PROVER_MISSING");
    assert!(st["value"]["status"]["plain_message"]
        .as_str()
        .unwrap()
        .contains("Install proving tools"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// T3: another app reads the public config only; the wallet's status, jobs, held copies, the
/// faucet, local pictures and the top-up are the owner's.
#[test]
fn status_jobs_holdings_faucet_and_topup_are_owner_only() {
    let dir = temp_dir("owner-only");
    let helper = write_fake_helper(&dir, true, "ok");
    let mut core = PioneersCore::with_config(
        dir.clone(),
        test_cfg("http://127.0.0.1:9", ""),
        Some(helper),
    );
    for who in ["my_club_ui", "my_club_ui_backend", "logos_pioneers_backend"] {
        let c = Caller::App(who.to_owned());
        for out in [
            core.status_as(&c),
            core.job_as(&c, "job-1"),
            core.collections_state_as(&c),
            core.faucet_as(&c, ""),
            core.prepare_picture_as(&c, "/etc/hosts"),
            core.topup(&c, "request"),
            core.topup(&c, "info"),
        ] {
            assert_owner_only(&out, who);
        }
    }
    let st = env_of(&core.status_as(&Caller::Host));
    assert_eq!(st["ok"], true, "{st}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The one refusal every owner-only method gives another caller (0.7.0): both reply shapes,
/// `code` OWNER_ONLY and the words after it.
fn assert_owner_only(raw: &str, what: &str) {
    let v = env_of(raw);
    assert_eq!(v, crate::owner_only_refusal(), "{what}: {v}");
    assert_eq!(v["ok"], false, "{what}");
    assert_eq!(v["success"], false, "{what}");
    assert_eq!(v["code"], "OWNER_ONLY", "{what}");
    assert_eq!(
        v["error"], "OWNER_ONLY: Only the Logos Pioneers app can do this.",
        "{what}"
    );
}

/// 0.7.0: every owner-only method, called by another app (or its backend, or an unknown
/// caller), gives the same OWNER_ONLY answer, whichever reply shape the method has.
#[test]
fn every_owner_only_method_refuses_with_one_answer() {
    let dir = temp_dir("owner-only-all");
    let helper = write_fake_helper(&dir, true, "ok");
    let mut core = PioneersCore::with_config(
        dir.clone(),
        test_cfg("http://127.0.0.1:9", "http://127.0.0.1:9/faucet/pioneers"),
        Some(helper),
    );
    for c in [
        Caller::App("my_club_ui".to_owned()),
        Caller::App("my_club_ui_backend".to_owned()),
        Caller::App("logos_pioneers_backend".to_owned()),
        Caller::Unknown,
    ] {
        let who = format!("{c:?}");
        let calls: Vec<(&str, String)> = vec![
            ("status", core.status_as(&c)),
            ("job", core.job_as(&c, "job-1")),
            ("collections_state", core.collections_state_as(&c)),
            ("faucet", core.faucet_as(&c, "")),
            ("prepare_picture", core.prepare_picture_as(&c, "/etc/hosts")),
            ("topup info", core.topup(&c, "info")),
            ("topup request", core.topup(&c, "request")),
            ("start", core.start(&c, "install", "{}")),
            ("mark_post_copied", core.mark_post_copied(&c, TEST_PUB)),
            (
                "set_faucet_url",
                core.set_faucet_url(&c, "https://example.org/f"),
            ),
            ("finisher", core.finisher(&c, "quote", "{}")),
            ("clear_pending_create", core.clear_pending_create(&c)),
            (
                "portraits_generate",
                core.portraits_generate(&c, "seed", "1"),
            ),
            (
                "portraits_replace",
                core.portraits_replace(&c, "seed", "{}"),
            ),
            ("portraits_save", core.portraits_save(&c, "seed", "[]")),
            ("pending_requests", core.pending_requests(&c)),
            ("approve_request", core.approve_request(&c, "r1", "")),
            ("reject_request", core.reject_request(&c, "r1")),
        ];
        for (method, out) in calls {
            assert_owner_only(&out, &format!("{who} {method}"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 0.9.0: a sent top-up arrives "in a few minutes", and after one the core says when this
/// account may ask for the next (`next_topup_ms` in the reply and in info: the faucet's gap
/// after it), also after a restart.
#[test]
fn a_sent_topup_says_when_the_next_one_can_be_asked_for() {
    let server = spawn_http_server(|_, body| {
        if body.is_empty() {
            return (
                200,
                json!({
                    "amount": "20000000", "min_hours_between": "24", "per_window": "3",
                    "window_days": "30", "per_day": "500", "paused": false, "left_today": "498"
                })
                .to_string(),
            );
        }
        (
            200,
            json!({ "account": TEST_PUB, "amount": "20000000", "tx": TEST_TX }).to_string(),
        )
    });
    let dir = temp_dir("topup-next");
    let helper = write_fake_helper(&dir, true, "ok");
    let cfg = test_cfg(
        "http://127.0.0.1:9",
        &format!("{}/faucet/pioneers", server.url),
    );
    let mut core = PioneersCore::with_config(dir.clone(), cfg.clone(), Some(helper.clone()));
    let _ = status_synced(&mut core);
    let owner = Caller::App(OWNER_APP.to_owned());
    let before = env_of(&core.topup(&owner, "info"));
    assert_eq!(before["ok"], true, "{before}");
    assert!(before.get("next_topup_ms").is_none(), "{before}");
    let t0 = crate::jobs::now_ms();
    let sent = env_of(&core.topup(&owner, "request"));
    assert_eq!(sent["ok"], true, "{sent}");
    assert!(
        sent["words"]
            .as_str()
            .unwrap()
            .ends_with("It arrives in a few minutes."),
        "{sent}"
    );
    let next = sent["next_topup_ms"].as_u64().unwrap();
    assert!(next >= t0 + 24 * 3_600_000, "{sent}");
    assert!(next <= crate::jobs::now_ms() + 24 * 3_600_000, "{sent}");
    let info = env_of(&core.topup(&owner, "info"));
    assert_eq!(info["next_topup_ms"], next, "{info}");
    drop(core);
    let mut again = PioneersCore::with_config(dir.clone(), cfg, Some(helper));
    let info = env_of(&again.topup(&owner, "info"));
    assert_eq!(info["next_topup_ms"], next, "{info}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The top-up: info gives only the route's numbers; each refusal code has plain words; a new
/// account is asked again through its initial key.
#[test]
fn topup_info_request_and_refusal_words() {
    let calls = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = calls.clone();
    let server = spawn_http_server(move |path, body| {
        seen.lock().unwrap().push(format!("{path} {body}"));
        if body.is_empty() {
            return (
                200,
                json!({
                    "amount": "10000000", "min_hours_between": 24, "per_window": 3,
                    "window_days": 7, "per_day": 50, "paused": false, "left_today": 49,
                    "for": "how this route checks its callers"
                })
                .to_string(),
            );
        }
        let account = serde_json::from_str::<Value>(body).unwrap()["account"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        match account.as_str() {
            "Soon1111111111111111111111111111" => (
                429,
                json!({ "error": "x", "code": "TOO_SOON", "retry_after": 3600 }).to_string(),
            ),
            "New11111111111111111111111111111" => (
                400,
                json!({ "error": "x", "code": "SEND_INITIAL_KEY" }).to_string(),
            ),
            // The faucet's own shape: the retry time as text.
            "Window1111111111111111111111111" => (
                429,
                json!({ "error": "x", "code": "WINDOW_LIMIT", "retry_after": "2027-01-12 09:00 UTC" })
                    .to_string(),
            ),
            "Odd11111111111111111111111111111" => (
                429,
                json!({ "error": "x", "code": "TOO_SOON", "retry_after": "line\nbreak" }).to_string(),
            ),
            k if k.starts_with("00") => (
                200,
                json!({ "account": "New1", "amount": "10000000", "tx": TEST_TX }).to_string(),
            ),
            _ => (
                403,
                json!({ "error": "x", "code": "NOT_A_PIONEER" }).to_string(),
            ),
        }
    });
    let base = format!("{}/faucet/pioneers", server.url);

    let info = crate::faucet::topup_info(&base);
    assert_eq!(info["ok"], true, "{info}");
    assert_eq!(info["amount"], "10000000");
    assert_eq!(info["left_today"], 49);
    assert!(info.get("for").is_none(), "{info}");

    let soon = crate::faucet::topup_request(&base, "Soon1111111111111111111111111111", None);
    assert_eq!(soon["ok"], false);
    assert_eq!(soon["code"], "TOO_SOON");
    assert_eq!(soon["retry_after"], 3600);
    assert_eq!(soon["words"], crate::faucet::topup_words("TOO_SOON"));
    let window = crate::faucet::topup_request(&base, "Window1111111111111111111111111", None);
    assert_eq!(window["code"], "WINDOW_LIMIT");
    assert_eq!(window["retry_after"], "2027-01-12 09:00 UTC", "{window}");
    let odd = crate::faucet::topup_request(&base, "Odd11111111111111111111111111111", None);
    assert_eq!(odd["code"], "TOO_SOON");
    assert!(odd.get("retry_after").is_none(), "{odd}");

    let key = format!("00{}", "ab".repeat(32));
    let new = crate::faucet::topup_request(&base, "New11111111111111111111111111111", Some(&key));
    assert_eq!(new["ok"], true, "{new}");
    assert_eq!(new["code"], "SENT");
    assert_eq!(new["tx"], TEST_TX);
    assert!(
        new["words"].as_str().unwrap().contains("10M test LEZ"),
        "{new}"
    );

    let not = crate::faucet::topup_request(&base, "Other111111111111111111111111111", None);
    assert_eq!(not["code"], "NOT_A_PIONEER");
    for code in [
        "TOO_SOON",
        "WINDOW_LIMIT",
        "NOT_A_PIONEER",
        "DAILY_LIMIT",
        "PAUSED",
        "BUSY",
        "CHAIN_UNREACHABLE",
        "FAUCET_EMPTY",
        "SEND_FAILED",
        "SEND_HELD",
    ] {
        let w = crate::faucet::topup_words(code);
        assert_ne!(w, crate::faucet::topup_words("SOMETHING_ELSE"), "{code}");
        for word in ["address", "IP", "record", "checks"] {
            assert!(!w.contains(word), "{code}: {w}");
        }
    }
    let paths = calls.lock().unwrap().clone();
    assert!(
        paths
            .iter()
            .all(|p| p.starts_with("/faucet/pioneers/topup")),
        "{paths:?}"
    );
}
