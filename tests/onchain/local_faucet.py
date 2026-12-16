#!/usr/bin/env python3
"""Local stand-in faucet for Logos Pioneers headless e2e tests.

Implements the exact `/faucet/pioneers` JSON contract:
  GET  /faucet/pioneers -> {"amount": "25000000", "per_account": "once"}
  POST /faucet/pioneers {"account": "<base58 public account id>"}
       -> 200 {"account": "<b58>", "amount": "25000000", "tx": "<64-hex>"}
       -> 429 {"error": "this account already claimed from the Logos Pioneers faucet"}
       -> 400 {"error": "..."}

Pays from a funded local test wallet under `e2e-run/` (never any external keys or public chain).
"""
import json
import os
import re
import subprocess
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT = int(os.environ.get("FAUCET_PORT", "13041"))
GATE_CLI = os.environ["FAUCET_GATE_CLI"]
WALLET_DIR = os.environ["FAUCET_WALLET_DIR"]
RPC = os.environ["FAUCET_RPC"]
FROM_ACCOUNT = os.environ.get("FAUCET_FROM", "pay")
DRIP = int(os.environ.get("FAUCET_DRIP", "25000000"))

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

    def do_GET(self):
        if self.path == "/faucet/pioneers":
            return self.reply(200, {"amount": str(DRIP), "per_account": "once"})
        return self.reply(404, {"error": "the Logos Pioneers faucet is closed"})

    def do_POST(self):
        if self.path != "/faucet/pioneers":
            return self.reply(404, {"error": "the Logos Pioneers faucet is closed"})
        try:
            length = min(int(self.headers.get("Content-Length", 0)), 4096)
            payload = json.loads(self.rfile.read(length).decode("utf-8"))
            account = str(payload["account"]).strip()
            if account.startswith("Public/"):
                account = account[len("Public/"):]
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

            dest_args = (
                ["--to-initial-key", account.lower()]
                if is_init_key
                else ["--to", f"Public/{account}"]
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
                str(DRIP),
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
                self.log_message("transfer failed (%d): %s", proc.returncode, combined.strip()[:300])
                return self.reply(422, {"error": "the transfer could not be sent; try again shortly"})
            match = TX_RE.search(combined)
            tx = match.group(1) if match else ("0" * 64)
            claimed.add(claim_key)
            return self.reply(200, {"account": account, "amount": str(DRIP), "tx": tx})


if __name__ == "__main__":
    srv = ThreadingHTTPServer(("127.0.0.1", PORT), Handler)
    sys.stderr.write(f"[local-faucet] listening on http://127.0.0.1:{PORT}/faucet/pioneers (drip={DRIP})\n")
    sys.stderr.flush()
    srv.serve_forever()
