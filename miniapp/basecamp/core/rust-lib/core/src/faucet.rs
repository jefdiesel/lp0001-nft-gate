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

fn build_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(FAUCET_TIMEOUT)
        .timeout_write(Duration::from_secs(10))
        .build()
}

fn subroute_url(base_url: &str, suffix: &str) -> Result<String, String> {
    let base = validate_faucet_url(base_url)?;
    let trimmed = base.trim_end_matches('/');
    Ok(format!("{trimmed}{suffix}"))
}

fn handle_faucet_http_error(err: ureq::Error) -> Value {
    match err {
        ureq::Error::Status(code, r) => {
            let body = r.into_string().unwrap_or_default();
            let parsed_json = serde_json::from_str::<Value>(&body).ok();
            let parsed_err = parsed_json
                .as_ref()
                .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_owned));
            let busy = code == 503
                || parsed_json
                    .as_ref()
                    .and_then(|v| v.get("busy").and_then(Value::as_bool))
                    .unwrap_or(false)
                || parsed_err
                    .as_deref()
                    .is_some_and(|e| e.to_ascii_lowercase().contains("busy sending"));
            let msg = parsed_err.unwrap_or_else(|| {
                if code == 429 {
                    "The faucet rate limit was reached. Try again later.".to_owned()
                } else if code == 503 {
                    "the faucet is busy sending; try again in a minute".to_owned()
                } else {
                    format!("The faucet refused the request (HTTP {code}).")
                }
            });
            json!({
                "ok": false,
                "refused": true,
                "status": code,
                "busy": busy,
                "error": msg
            })
        }
        ureq::Error::Transport(e) => json!({
            "ok": false,
            "unreachable": true,
            "error": format!("Could not reach the faucet ({e}). Check your connection and try again.")
        }),
    }
}

/// True when a faucet response indicates the faucet is currently busy sending another payout
/// (HTTP 503, JSON `"busy": true`, or an error message containing `"busy sending"`).
pub fn is_busy_response(v: &Value) -> bool {
    if v.get("ok").and_then(Value::as_bool) == Some(true) {
        return false;
    }
    if v.get("status").and_then(Value::as_u64) == Some(503) {
        return true;
    }
    if v.get("busy").and_then(Value::as_bool) == Some(true) {
        return true;
    }
    v.get("error")
        .and_then(Value::as_str)
        .is_some_and(|e| e.to_ascii_lowercase().contains("busy sending"))
}

/// Route 1: `GET {faucetUrl}/collections`.
pub fn get_collections(base_url: &str) -> Value {
    let url = match subroute_url(base_url, "/collections") {
        Ok(u) => u,
        Err(e) => return json!({ "ok": false, "bad_url": true, "error": e }),
    };
    let resp = match build_agent().get(&url).call() {
        Ok(r) => r,
        Err(e) => return handle_faucet_http_error(e),
    };
    let body: Value = match resp.into_json() {
        Ok(v) => v,
        Err(_) => {
            return json!({
                "ok": false,
                "error": "The faucet returned an unreadable collections list."
            })
        }
    };
    let collections = body
        .get("collections")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let create_amt = body
        .get("create_amount")
        .and_then(Value::as_str)
        .unwrap_or("0");
    let claim_amt = body
        .get("claim_amount")
        .and_then(Value::as_str)
        .unwrap_or("0");
    let per_acct = body
        .get("creates_per_account")
        .and_then(Value::as_str)
        .unwrap_or("3");
    let mut out = json!({
        "ok": true,
        "collections": collections,
        "create_amount": create_amt,
        "claim_amount": claim_amt,
        "creates_per_account": per_acct
    });
    // Per-byte create pricing (faucets from 0.6.3 on): passed through only when all are offered.
    let pricing: Vec<(&str, &str)> = [
        "create_overhead",
        "create_per_byte",
        "create_max_stored_bytes",
    ]
    .iter()
    .filter_map(|k| body.get(*k).and_then(Value::as_str).map(|v| (*k, v)))
    .collect();
    if pricing.len() == 3 {
        if let Some(obj) = out.as_object_mut() {
            for (k, v) in pricing {
                obj.insert(k.to_owned(), json!(v));
            }
        }
        // One picture per copy (faucets from 0.7.0 on, with mint v2): the same, all or nothing.
        let per_picture: Vec<(&str, &str)> = [
            "create_per_picture",
            "create_max_paid_pictures",
            "create_max_picture_stored_bytes",
        ]
        .iter()
        .filter_map(|k| body.get(*k).and_then(Value::as_str).map(|v| (*k, v)))
        .filter(|(_, v)| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
        .collect();
        if per_picture.len() == 3 {
            if let Some(obj) = out.as_object_mut() {
                for (k, v) in per_picture {
                    obj.insert(k.to_owned(), json!(v));
                }
            }
        }
    }
    out
}

/// Route 2: `POST {faucetUrl}/create {"actor":"<room account>","stored_bytes":"<n>"}`.
/// `stored_bytes` is the picture's stored size (0 for a pasted cid); a faucet with per-byte
/// pricing pays for it, an older faucet ignores it and pays its flat amount.
/// Asks the faucet to pay for a collection create. `stored_bytes` is what the faucet pays to
/// store; `pictures` > 0 is a per-copy collection (the faucet pays for up to its picture cap and
/// `stored_bytes` covers those pictures plus the list). 0 sends what 0.6.3 sent.
///
/// `request_id` (0.7.1) is saved by the app before the ask and sent with every retry of it, so a
/// faucet can answer a repeat of an ask it already paid instead of paying twice; faucets that
/// don't know the field ignore it. A reply that may hide a payout (no connection, a timeout, an
/// unreadable answer) is marked so [`outcome_unknown`] is true for it.
pub fn post_create(
    base_url: &str,
    actor: &str,
    stored_bytes: u64,
    pictures: u64,
    request_id: &str,
) -> Value {
    let url = match subroute_url(base_url, "/create") {
        Ok(u) => u,
        Err(e) => return json!({ "ok": false, "bad_url": true, "error": e }),
    };
    let actor = match crate::config::parse_account_b58(actor) {
        Ok(a) => a,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let resp = match build_agent()
        .post(&url)
        .set("Content-Type", "application/json")
        .send_json({
            let mut body = json!({ "actor": actor, "stored_bytes": stored_bytes.to_string() });
            if pictures > 0 {
                body["pictures"] = json!(pictures.to_string());
            }
            if !request_id.trim().is_empty() {
                body["request_id"] = json!(request_id.trim());
            }
            body
        }) {
        Ok(r) => r,
        Err(e) => return handle_faucet_http_error(e),
    };
    let body: Value = match resp.into_json() {
        Ok(v) => v,
        Err(_) => {
            return json!({
                "ok": false,
                "unknown_outcome": true,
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
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let acct = body
        .get("account")
        .and_then(Value::as_str)
        .unwrap_or(&actor)
        .to_owned();
    if amount.is_empty() || tx.is_empty() {
        return json!({
            "ok": false,
            "unknown_outcome": true,
            "error": "The faucet reply did not include an amount or transaction hash."
        });
    }
    json!({
        "ok": true,
        "account": acct,
        "amount": amount,
        "tx": tx
    })
}

/// Whether a failed faucet reply may still hide a payout: the request may have reached the
/// faucet but no clear answer came back (no connection, a timeout, an unreadable answer). A
/// refusal with an HTTP status or a bad address is a clear no (0.7.1).
pub fn outcome_unknown(resp: &Value) -> bool {
    resp["ok"].as_bool() != Some(true)
        && (resp["unreachable"].as_bool() == Some(true)
            || resp["unknown_outcome"].as_bool() == Some(true))
}

/// Route 3: `POST {faucetUrl}/collections {"config":"<mint config id>"}`.
pub fn post_list_collection(base_url: &str, config_id: &str) -> Value {
    let url = match subroute_url(base_url, "/collections") {
        Ok(u) => u,
        Err(e) => return json!({ "ok": false, "bad_url": true, "error": e }),
    };
    let config_id = match crate::config::parse_account_b58(config_id) {
        Ok(c) => c,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let resp = match build_agent()
        .post(&url)
        .set("Content-Type", "application/json")
        .send_json(json!({ "config": config_id }))
    {
        Ok(r) => r,
        Err(e) => return handle_faucet_http_error(e),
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
    json!({
        "ok": true,
        "config": body.get("config").and_then(Value::as_str).unwrap_or(&config_id),
        "listed": body.get("listed").and_then(Value::as_bool).unwrap_or(true)
    })
}

/// Route 4: `POST {faucetUrl}/claim {"actor":"<room account>","config":"<mint config id>"}`.
pub fn post_claim(base_url: &str, actor: &str, config_id: &str) -> Value {
    let url = match subroute_url(base_url, "/claim") {
        Ok(u) => u,
        Err(e) => return json!({ "ok": false, "bad_url": true, "error": e }),
    };
    let actor = match crate::config::parse_account_b58(actor) {
        Ok(a) => a,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let config_id = match crate::config::parse_account_b58(config_id) {
        Ok(c) => c,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let resp = match build_agent()
        .post(&url)
        .set("Content-Type", "application/json")
        .send_json(json!({ "actor": actor, "config": config_id }))
    {
        Ok(r) => r,
        Err(e) => return handle_faucet_http_error(e),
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
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let acct = body
        .get("account")
        .and_then(Value::as_str)
        .unwrap_or(&actor)
        .to_owned();
    if amount.is_empty() || tx.is_empty() {
        return json!({
            "ok": false,
            "error": "The faucet reply did not include an amount or transaction hash."
        });
    }
    json!({
        "ok": true,
        "account": acct,
        "amount": amount,
        "tx": tx
    })
}

// ── Proof top-up (0.7.0): `{faucet}/topup` ─────────────────────────────────────

/// Plain words for a top-up answer's code. Only what the person can do next.
pub fn topup_words(code: &str) -> &'static str {
    match code {
        "TOO_SOON" => "This wallet had a top-up recently. Try again later.",
        "WINDOW_LIMIT" => "This wallet has had all its top-ups for now. Try again later.",
        "NOT_A_PIONEER" => {
            "Top-ups are for wallets that had the Logos Pioneers grant. Get the grant first."
        }
        "DAILY_LIMIT" => "Today's top-ups are all given out. Try again tomorrow.",
        "PAUSED" => "Top-ups are paused for now. Try again later.",
        "BUSY" => "The faucet is busy. Try again in a minute.",
        "CHAIN_UNREACHABLE" => "The faucet can't reach the testnet right now. Try again shortly.",
        "FAUCET_EMPTY" => "The faucet is empty until its next refill. Try again later.",
        "SEND_FAILED" => "The top-up couldn't be sent. Try again shortly.",
        "SEND_HELD" => {
            "The faucet couldn't tell whether the top-up went out. Check the balance in an hour before asking again."
        }
        "NOT_FOUND" | "CLOSED" => "Top-ups aren't offered on this network.",
        "BAD_REQUEST" | "BAD_ACCOUNT" | "SEND_INITIAL_KEY" => {
            "The faucet didn't accept this wallet's account."
        }
        "UNREACHABLE" => "Couldn't reach the faucet. Check the connection and try again.",
        "NO_ACCOUNT" => "This wallet has no public account yet. Open the wallet first.",
        "BAD_URL" => "The faucet address in Settings isn't a valid https address.",
        "UNREADABLE" => "The faucet's answer couldn't be read. Try again later.",
        _ => "The faucet couldn't give a top-up now. Try again later.",
    }
}

/// A refused or failed top-up call: `{ok: false, code, words, retry_after?}`.
fn topup_refusal(err: ureq::Error) -> Value {
    match err {
        ureq::Error::Status(status, r) => {
            let body: Value = r
                .into_string()
                .ok()
                .and_then(|b| serde_json::from_str(&b).ok())
                .unwrap_or(Value::Null);
            let code = body["code"]
                .as_str()
                .filter(|c| !c.is_empty() && c.len() <= 40)
                .map(str::to_owned)
                .unwrap_or_else(|| match status {
                    404 => "NOT_FOUND".to_owned(),
                    429 => "TOO_SOON".to_owned(),
                    503 => "BUSY".to_owned(),
                    _ => "REFUSED".to_owned(),
                });
            let mut out = json!({ "ok": false, "code": code, "words": topup_words(&code) });
            // The faucet gives the time as text ("2026-12-27 14:05 UTC"); a number is kept too.
            match &body["retry_after"] {
                Value::Number(n) => out["retry_after"] = json!(n),
                Value::String(s) => {
                    let s = s.trim();
                    if !s.is_empty()
                        && s.chars().count() <= 40
                        && !s.chars().any(char::is_control)
                    {
                        out["retry_after"] = json!(s);
                    }
                }
                _ => {}
            }
            out
        }
        ureq::Error::Transport(_) => topup_failed("UNREACHABLE"),
    }
}

fn topup_failed(code: &str) -> Value {
    json!({ "ok": false, "code": code, "words": topup_words(code) })
}

/// `GET {base}/topup`: the route's amount and limits, only these fields: `{ok, amount,
/// min_hours_between, per_window, window_days, per_day, paused, left_today}`.
pub fn topup_info(base_url: &str) -> Value {
    let url = match subroute_url(base_url, "/topup") {
        Ok(u) => u,
        Err(_) => return topup_failed("BAD_URL"),
    };
    let body: Value = match build_agent().get(&url).call() {
        Ok(r) => match r.into_json() {
            Ok(v) => v,
            Err(_) => return topup_failed("UNREADABLE"),
        },
        Err(e) => return topup_refusal(e),
    };
    let mut out = json!({ "ok": true });
    for key in [
        "amount",
        "min_hours_between",
        "per_window",
        "window_days",
        "per_day",
        "paused",
        "left_today",
    ] {
        out[key] = body.get(key).cloned().unwrap_or(Value::Null);
    }
    out
}

/// `POST {base}/topup {"account": …}` for this wallet's public account. A brand-new account
/// is paid only through its initial key, so on SEND_INITIAL_KEY it asks once more with it.
/// Answers `{ok: true, code: "SENT", words, account, amount, tx}` or a refusal.
pub fn topup_request(base_url: &str, account: &str, initial_key: Option<&str>) -> Value {
    let url = match subroute_url(base_url, "/topup") {
        Ok(u) => u,
        Err(_) => return topup_failed("BAD_URL"),
    };
    let account = account.trim().trim_start_matches("Public/");
    if account.is_empty() {
        return topup_failed("NO_ACCOUNT");
    }
    let mut asked = account.to_owned();
    for attempt in 0..2 {
        let res = build_agent()
            .post(&url)
            .set("Content-Type", "application/json")
            .send_json(json!({ "account": asked }));
        match res {
            Ok(r) => {
                let body: Value = match r.into_json() {
                    Ok(v) => v,
                    Err(_) => return topup_failed("UNREADABLE"),
                };
                let amount = body["amount"]
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| body["amount"].as_u64().map(|n| n.to_string()))
                    .unwrap_or_default();
                let tx = body["tx"].as_str().unwrap_or_default().to_owned();
                if amount.is_empty() || tx.is_empty() {
                    return topup_failed("UNREADABLE");
                }
                return json!({
                    "ok": true,
                    "code": "SENT",
                    "words": format!("Sent {} test LEZ. It arrives in about a minute.", lez_amount(&amount)),
                    "account": account,
                    "amount": amount,
                    "tx": tx
                });
            }
            Err(e) => {
                let refused = topup_refusal(e);
                let again = refused["code"] == "SEND_INITIAL_KEY" && attempt == 0;
                match initial_key.map(str::trim).filter(|k| !k.is_empty()) {
                    Some(key) if again => asked = key.to_owned(),
                    _ => return refused,
                }
            }
        }
    }
    topup_failed("SEND_INITIAL_KEY")
}

/// "10M" for 10000000; other amounts as given.
fn lez_amount(amount: &str) -> String {
    match amount.parse::<u128>() {
        Ok(n) if n >= 1_000_000 && n % 100_000 == 0 => {
            let tenths = n / 100_000;
            if tenths % 10 == 0 {
                format!("{}M", tenths / 10)
            } else {
                format!("{}.{}M", tenths / 10, tenths % 10)
            }
        }
        _ => amount.to_owned(),
    }
}
