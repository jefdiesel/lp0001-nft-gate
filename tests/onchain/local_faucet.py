#!/usr/bin/env python3
"""Local stand-in faucet for Logos Pioneers headless e2e tests.

Implements the existing `/faucet/pioneers` JSON contract plus the four
Collections routes backed by `tools/faucet/pioneers_collections.py`:
  GET  /faucet/pioneers             -> {"amount": "25000000", "per_account": "once"}
  POST /faucet/pioneers             {"account": "<base58 public account id or initial key>"}
  GET  /faucet/pioneers/collections -> {"collections": [...], "create_amount": "...", ...}
  POST /faucet/pioneers/create      {"actor": "<room account>", "stored_bytes": "<n>", "pictures": "<n>"}
  POST /faucet/pioneers/collections {"config": "<mint config id>"}
  POST /faucet/pioneers/claim       {"actor": "<room account>", "config": "<mint config id>"}

Pays from a funded local test wallet under `e2e-run/` (never any external keys or public chain).
"""
import json
import os
import re
import subprocess
import sys
import threading
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

REPO_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
FAUCET_TOOLS_DIR = os.path.join(REPO_ROOT, "tools", "faucet")
if FAUCET_TOOLS_DIR not in sys.path:
    sys.path.insert(0, FAUCET_TOOLS_DIR)

import pioneers_collections as pc  # noqa: E402

PORT = int(os.environ.get("FAUCET_PORT", "13041"))
GATE_CLI = os.environ["FAUCET_GATE_CLI"]
WALLET_DIR = os.environ["FAUCET_WALLET_DIR"]
RPC = os.environ["FAUCET_RPC"]
FROM_ACCOUNT = os.environ.get("FAUCET_FROM", "pay")
DRIP = int(os.environ.get("FAUCET_DRIP", "25000000"))
STATE_FILE = os.environ.get("FAUCET_STATE_FILE", "").strip() or None
BUSY_FIRST = max(0, int(os.environ.get("FAUCET_BUSY_FIRST", "0") or "0"))

COL_CFG = pc.CollectionsFaucetConfig.from_env()
COL_STATE = pc.CollectionsFaucetState(STATE_FILE)

ACCOUNT_RE = re.compile(r"^[1-9A-HJ-NP-Za-km-z]{32,44}$")
INIT_KEY_RE = re.compile(r"^[0-9a-fA-F]{66}$")
TX_RE = re.compile(r"([0-9a-f]{64})")

ENV = dict(
    os.environ,
    GATE_NETWORK="local",
    GATE_CLI_SEQUENCER=RPC,
    LEE_WALLET_HOME_DIR=WALLET_DIR,
    LEE_WALLET_PASSWORD="",
    RISC0_DEV_MODE="1",
)
ENV.pop("RISC0_PROVER", None)

lock = threading.Lock()
claimed = set()
busy_remaining = BUSY_FIRST
BUSY_BODY = {
    "error": "the faucet is busy sending; try again in a minute",
    "busy": True,
}


def rpc_get_account_view(account_id: str, program_id: str):
    """Reads actor state bytes for (account_id, program_id) via JSON-RPC `getAccountView`."""
    payload = json.dumps(
        {
            "jsonrpc": "2.0",
            "id": 1,
            "method": "getAccountView",
            "params": [{"account_id": account_id, "program_account_id": program_id}],
        }
    ).encode("utf-8")
    req = urllib.request.Request(
        RPC,
        data=payload,
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=15) as resp:
        body = json.loads(resp.read().decode("utf-8"))
    if body.get("error"):
        raise RuntimeError(f"RPC error: {body['error']}")
    result = body.get("result")
    if not isinstance(result, dict):
        return None
    states = (result.get("data") or {}).get("actor_states") or {}
    raw = states.get(program_id)
    if not raw:
        return None
    return bytes(raw)


def send_transfer(dest: str, amount: int, is_init_key: bool = False):
    dest_args = (
        ["--to-initial-key", dest.lower()]
        if is_init_key
        else ["--to", f"Public/{dest}"]
    )
    cmd = [
        GATE_CLI,
        "--network",
        "local",
        "--sequencer",
        RPC,
        "wallet",
        "auth-transfer",
        "send",
        "--from",
        FROM_ACCOUNT,
        *dest_args,
        "--amount",
        str(amount),
    ]
    proc = subprocess.run(
        cmd,
        env=ENV,
        capture_output=True,
        text=True,
        timeout=120,
    )
    combined = (proc.stdout or "") + "\n" + (proc.stderr or "")
    if proc.returncode != 0:
        return False, combined.strip()[:300]
    match = TX_RE.search(combined)
    tx = match.group(1) if match else ("0" * 64)
    return True, tx


class Handler(BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        sys.stderr.write("[local-faucet] " + (fmt % args) + "\n")
        sys.stderr.flush()

    def reply(self, code, body):
        data = json.dumps(body).encode("utf-8")
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def read_json_body(self):
        length = min(int(self.headers.get("Content-Length", 0)), 8192)
        return json.loads(self.rfile.read(length).decode("utf-8"))

    def do_GET(self):
        path = self.path.split("?", 1)[0].rstrip("/")
        if path == "/faucet/pioneers":
            return self.reply(200, {"amount": str(DRIP), "per_account": "once"})
        if path == "/faucet/pioneers/collections":
            with lock:
                res = pc.build_collections_listing_response(COL_CFG, COL_STATE)
            return self.reply(res.status, res.body)
        return self.reply(404, {"error": "the Logos Pioneers faucet is closed"})

    def do_POST(self):
        path = self.path.split("?", 1)[0].rstrip("/")
        if path == "/faucet/pioneers":
            return self._handle_pioneers_drip()
        if path == "/faucet/pioneers/create":
            return self._handle_col_create()
        if path == "/faucet/pioneers/collections":
            return self._handle_col_list()
        if path == "/faucet/pioneers/claim":
            return self._handle_col_claim()
        return self.reply(404, {"error": "the Logos Pioneers faucet is closed"})

    def _handle_pioneers_drip(self):
        try:
            payload = self.read_json_body()
            account = str(payload["account"]).strip()
            if account.startswith("Public/"):
                account = account[len("Public/") :]
        except Exception:
            return self.reply(400, {"error": 'send {"account": "<account id>"}'})

        is_init_key = bool(INIT_KEY_RE.match(account))
        if not is_init_key and not ACCOUNT_RE.match(account):
            return self.reply(400, {"error": "that is not a public account ID or initial key"})

        claim_key = account.lower() if is_init_key else account
        with lock:
            if claim_key in claimed:
                return self.reply(
                    429,
                    {"error": "this account already claimed from the Logos Pioneers faucet"},
                )

            ok, out = send_transfer(account, DRIP, is_init_key=is_init_key)
            if not ok:
                self.log_message("transfer failed: %s", out)
                return self.reply(422, {"error": "the transfer could not be sent; try again shortly"})
            claimed.add(claim_key)
            return self.reply(200, {"account": account, "amount": str(DRIP), "tx": out})

    def _handle_col_create(self):
        global busy_remaining
        try:
            payload = self.read_json_body()
            actor = payload.get("actor", "")
        except Exception:
            return self.reply(400, {"error": 'send {"actor": "<room account>"}'})

        with lock:
            if busy_remaining > 0:
                busy_remaining -= 1
                self.log_message("returning simulated 503 busy on /create (%d left)", busy_remaining)
                return self.reply(503, BUSY_BODY)
            try:
                res = pc.check_create(
                    actor,
                    COL_CFG,
                    COL_STATE,
                    rpc_get_account_view,
                    stored_raw=payload.get("stored_bytes"),
                    pictures_raw=payload.get("pictures"),
                )
            except Exception as exc:
                self.log_message("create check RPC error: %s", exc)
                return self.reply(502, {"error": "Could not check room entry on chain right now."})
            if not res.ok:
                return self.reply(res.status, res.body)

            dest = res.body["account"]
            amount = int(res.body["amount"])
            ok, out = send_transfer(dest, amount, is_init_key=False)
            if not ok:
                self.log_message("create transfer failed: %s", out)
                return self.reply(422, {"error": "the transfer could not be sent; try again shortly"})
            COL_STATE.record_create_payout(dest)
            return self.reply(
                200,
                {"account": dest, "amount": str(amount), "tx": out},
            )

    def _handle_col_list(self):
        try:
            payload = self.read_json_body()
            config_id = payload.get("config", "")
        except Exception:
            return self.reply(400, {"error": 'send {"config": "<mint config id>"}'})

        with lock:
            try:
                res = pc.check_list_collection(config_id, COL_CFG, COL_STATE, rpc_get_account_view)
            except Exception as exc:
                self.log_message("list check RPC error: %s", exc)
                return self.reply(502, {"error": "Could not verify the collection on chain right now."})
            if not res.ok:
                return self.reply(res.status, res.body)
            assert res.mint_state is not None
            COL_STATE.add_collection(res.body["config"], res.mint_state.treasury)
            return self.reply(200, res.body)

    def _handle_col_claim(self):
        global busy_remaining
        try:
            payload = self.read_json_body()
            actor = payload.get("actor", "")
            config_id = payload.get("config", "")
        except Exception:
            return self.reply(
                400,
                {"error": 'send {"actor": "<room account>", "config": "<mint config id>"}'},
            )

        with lock:
            if busy_remaining > 0:
                busy_remaining -= 1
                self.log_message("returning simulated 503 busy on /claim (%d left)", busy_remaining)
                return self.reply(503, BUSY_BODY)
            try:
                res = pc.check_claim(actor, config_id, COL_CFG, COL_STATE, rpc_get_account_view)
            except Exception as exc:
                self.log_message("claim check RPC error: %s", exc)
                return self.reply(502, {"error": "Could not check claim eligibility on chain right now."})
            if not res.ok:
                return self.reply(res.status, res.body)

            dest = res.body["account"]
            canonical_cfg = pc.normalize_account_id(str(config_id))
            ok, out = send_transfer(dest, COL_CFG.claim_amount, is_init_key=False)
            if not ok:
                self.log_message("claim transfer failed: %s", out)
                return self.reply(422, {"error": "the transfer could not be sent; try again shortly"})
            COL_STATE.record_claim_payout(dest, canonical_cfg)
            return self.reply(
                200,
                {"account": dest, "amount": str(COL_CFG.claim_amount), "tx": out},
            )


if __name__ == "__main__":
    srv = ThreadingHTTPServer(("127.0.0.1", PORT), Handler)
    sys.stderr.write(
        f"[local-faucet] listening on http://127.0.0.1:{PORT}/faucet/pioneers "
        f"(drip={DRIP}, create={COL_CFG.create_amount}, claim={COL_CFG.claim_amount})\n"
    )
    sys.stderr.flush()
    srv.serve_forever()
