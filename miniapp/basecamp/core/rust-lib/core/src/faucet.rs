// SPDX-License-Identifier: MIT OR Apache-2.0
//! Faucet client (`POST <faucet_url> {"account": "<base58 public account id>"}`).

use std::time::Duration;

use serde_json::{json, Value};

use crate::config::{parse_faucet_recipient, validate_faucet_url};

const FAUCET_TIMEOUT: Duration = Duration::from_secs(20);

/// Parses `faucet(arg)`:
/// - Plain URL string (or empty to use default configured URL): targets `default_account`.
/// - JSON object `{"url": "...", "account": "..."}`: allows targeting whichever wallet's public
///   account is active (built-in wallet or Names Wallet).
pub fn parse_faucet_arg(
    raw_arg: &str,
    configured_url: &str,
    default_account: Option<&str>,
) -> Result<(String, String), String> {
    let trimmed = raw_arg.trim();
    let (url_candidate, account_candidate) = if trimmed.starts_with('{') {
        let obj: Value =
            serde_json::from_str(trimmed).map_err(|_| "Invalid faucet request JSON.".to_owned())?;
        let u = obj
            .get("url")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(configured_url);
        let a = obj
            .get("account")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(default_account);
        (u.to_owned(), a.map(str::to_owned))
    } else {
        let u = if trimmed.is_empty() {
            configured_url
        } else {
            trimmed
        };
        (u.to_owned(), default_account.map(str::to_owned))
    };

    let url = validate_faucet_url(&url_candidate)?;
    let raw_acct = account_candidate.ok_or_else(|| {
        "No public wallet account is ready yet. Open your wallet first, then try the faucet again."
            .to_owned()
    })?;
    let account = parse_faucet_recipient(&raw_acct)?;
    Ok((url, account))
}

/// Calls the faucet HTTP endpoint and returns a plain JSON result object.
pub fn request_faucet(url: &str, recipient: &str) -> Value {
    let url = match validate_faucet_url(url) {
        Ok(u) => u,
        Err(e) => {
            return json!({
                "ok": false,
                "bad_url": true,
                "error": e
            })
        }
    };
    let account = match parse_faucet_recipient(recipient) {
        Ok(a) => a,
        Err(e) => {
            return json!({
                "ok": false,
                "error": e
            })
        }
    };

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(FAUCET_TIMEOUT)
        .timeout_write(Duration::from_secs(10))
        .build();

    let resp = match agent
        .post(&url)
        .set("Content-Type", "application/json")
        .send_json(json!({ "account": account }))
    {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => {
            let body = r.into_string().unwrap_or_default();
            let parsed_err = serde_json::from_str::<Value>(&body)
                .ok()
                .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_owned));
            let msg = parsed_err.unwrap_or_else(|| {
                if code == 429 {
                    "The faucet rate limit was reached. Try again later.".to_owned()
                } else {
                    format!("The faucet refused the request (HTTP {code}).")
                }
            });
            return json!({
                "ok": false,
                "refused": true,
                "status": code,
                "error": msg
            });
        }
        Err(ureq::Error::Transport(e)) => {
            return json!({
                "ok": false,
                "unreachable": true,
                "error": format!("Could not reach the faucet ({e}). Check your connection and try again.")
            });
        }
    };

    let body: Value = match resp.into_json() {
        Ok(v) => v,
        Err(_) => {
            return json!({
                "ok": false,
                "error": "The faucet returned an unreadable answer."
            })
        }
    };

    let amount = body
        .get("amount")
        .and_then(|v| {
            v.as_str()
                .map(str::to_owned)
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_default();
    let tx = body
        .get("tx")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_owned();
    let acct = body
        .get("account")
        .and_then(|v| v.as_str())
        .unwrap_or(&account)
        .to_owned();
    if amount.is_empty() || tx.is_empty() {
        let err = body
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("The faucet reply did not include an amount or transaction hash.");
        return json!({
            "ok": false,
            "error": err
        });
    }

    json!({
        "ok": true,
        "account": acct,
        "amount": amount,
        "tx": tx,
        "message": format!("Sent {amount} LEZ. It arrives in about a minute.")
    })
}
