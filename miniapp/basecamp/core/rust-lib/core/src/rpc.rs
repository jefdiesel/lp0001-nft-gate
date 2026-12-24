// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only JSON-RPC proxy to the pinned sequencer with a strict method allowlist.

use std::io;
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{json, Value};

/// Exact read-only JSON-RPC methods allowed through `read(method, params_json)`.
pub const READ_ALLOWLIST: &[&str] = &[
    "getTransaction",
    "getAccountView",
    "getAccount",
    "getLastBlockId",
    "getBlock",
];

const RPC_TIMEOUT: Duration = Duration::from_secs(15);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);

pub fn is_allowed_method(method: &str) -> bool {
    READ_ALLOWLIST.contains(&method.trim())
}

/// Forwards an allowlisted read-only JSON-RPC method to `rpc_url`.
pub fn read_rpc(rpc_url: &str, method: &str, params_json: &str) -> Value {
    let m = method.trim();
    if !is_allowed_method(m) {
        return json!({
            "ok": false,
            "error": format!(
                "RPC method '{}' is not allowed. Allowed read methods: {}.",
                m,
                READ_ALLOWLIST.join(", ")
            )
        });
    }
    let url = rpc_url.trim();
    if url.is_empty() {
        return json!({
            "ok": false,
            "error": "No sequencer RPC URL is configured."
        });
    }
    let params: Value = if params_json.trim().is_empty() {
        json!([])
    } else {
        match serde_json::from_str::<Value>(params_json) {
            Ok(v) if v.is_array() || v.is_object() => v,
            Ok(_) => {
                return json!({
                    "ok": false,
                    "error": "RPC params_json must be a JSON array or object."
                })
            }
            Err(e) => {
                return json!({
                    "ok": false,
                    "error": format!("Invalid params_json: {e}")
                })
            }
        }
    };

    match raw_rpc_call(url, m, params) {
        Ok(result) => json!({ "ok": true, "result": result }),
        Err(error) => json!({ "ok": false, "error": error }),
    }
}

pub fn raw_rpc_call(rpc_url: &str, method: &str, params: Value) -> Result<Value, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(CONNECT_TIMEOUT)
        .timeout_read(RPC_TIMEOUT)
        .timeout_write(Duration::from_secs(8))
        .build();
    rpc_call_on(&agent, rpc_url, method, params)
}

/// Runs `work` on its own thread and waits for it at most `within` (None: not done by then; the
/// thread is left to end by itself).
pub fn run_within<T: Send + 'static>(
    within: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx.recv_timeout(within).ok()
}

fn look_up(netloc: &str) -> io::Result<Vec<SocketAddr>> {
    Ok(netloc.to_socket_addrs()?.collect())
}

/// [`raw_rpc_call`] that gives up after `within`, whatever the sequencer or DNS does.
pub fn raw_rpc_call_within(
    rpc_url: &str,
    method: &str,
    params: Value,
    within: Duration,
) -> Result<Value, String> {
    rpc_call_within(rpc_url, method, params, within, look_up)
}

/// [`raw_rpc_call_within`] with the host's addresses from `look_up`. ureq's own deadline does not
/// cover the lookup, so it is timed here.
pub(crate) fn rpc_call_within(
    rpc_url: &str,
    method: &str,
    params: Value,
    within: Duration,
    look_up: fn(&str) -> io::Result<Vec<SocketAddr>>,
) -> Result<Value, String> {
    let connect = within.min(CONNECT_TIMEOUT);
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(connect)
        .timeout(within)
        .resolver(move |netloc: &str| {
            let host = netloc.to_owned();
            run_within(connect, move || look_up(&host)).unwrap_or_else(|| {
                Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "DNS did not answer in time",
                ))
            })
        })
        .build();
    rpc_call_on(&agent, rpc_url, method, params)
}

fn rpc_call_on(
    agent: &ureq::Agent,
    rpc_url: &str,
    method: &str,
    params: Value,
) -> Result<Value, String> {
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": params
    });
    let resp = match agent
        .post(rpc_url)
        .set("Content-Type", "application/json")
        .send_json(body)
    {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => {
            let text = r.into_string().unwrap_or_default();
            return Err(format!(
                "Sequencer returned HTTP {code}: {}",
                preview(&text)
            ));
        }
        Err(ureq::Error::Transport(e)) => {
            return Err(format!("Could not reach the sequencer: {e}"));
        }
    };
    let parsed: Value = resp
        .into_json()
        .map_err(|e| format!("Invalid JSON from sequencer: {e}"))?;
    if let Some(err) = parsed.get("error").filter(|v| !v.is_null()) {
        let msg = err
            .get("message")
            .and_then(|v| v.as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| err.to_string());
        return Err(format!("Sequencer error: {msg}"));
    }
    Ok(parsed.get("result").cloned().unwrap_or(Value::Null))
}

/// Checks whether a transaction hash is already included on chain via `getTransaction`.
/// Returns `Ok(Some(block_id))` when included, `Ok(None)` when not seen yet.
pub fn check_tx_on_chain(rpc_url: &str, tx_hash: &str) -> Result<Option<u64>, String> {
    let result = raw_rpc_call(rpc_url, "getTransaction", json!([tx_hash.trim()]))?;
    if result.is_null() {
        return Ok(None);
    }
    let block_id = result
        .as_array()
        .and_then(|a| a.get(1))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    Ok(Some(block_id))
}

/// The first 160 bytes of `s` (trimmed), cut at a character boundary: a byte slice through a
/// multi-byte character would panic (0.7.1).
pub(crate) fn preview(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.len() <= 160 {
        return trimmed.to_owned();
    }
    let mut end = 160;
    while !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &trimmed[..end])
}
