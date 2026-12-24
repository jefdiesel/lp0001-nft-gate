# SPDX-License-Identifier: MIT OR Apache-2.0
"""The local test faucet (tests/onchain/local_faucet.py) pays the prices it lists."""

import json
import os
import sys
import threading
import unittest
import urllib.error
import urllib.request
from http.server import ThreadingHTTPServer
from unittest import mock

import pioneers_collections as pc

ONCHAIN_DIR = os.path.abspath(
    os.path.join(os.path.dirname(__file__), "..", "..", "tests", "onchain")
)
ACTOR = "BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH"


class LocalFaucetCreateTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        env = {
            "FAUCET_GATE_CLI": "/nonexistent",
            "FAUCET_WALLET_DIR": "/nonexistent",
            "FAUCET_RPC": "http://127.0.0.1:9",
            "FAUCET_STATE_FILE": "",
        }
        sys.path.insert(0, ONCHAIN_DIR)
        try:
            with mock.patch.dict(os.environ, env):
                import local_faucet
        finally:
            sys.path.remove(ONCHAIN_DIR)
        cls.lf = local_faucet

    def setUp(self):
        self.cfg = pc.CollectionsFaucetConfig(
            room_program="11111111111111111111111111111111",
            mint_program="11111111111111111111111111111111",
            mint_program_v2="11111111111111111111111111111111",
        )
        self.sent = []

        def send(dest, amount, is_init_key=False):
            self.sent.append((dest, amount))
            return True, "ab" * 32

        for name, value in {
            "COL_CFG": self.cfg,
            "COL_STATE": pc.CollectionsFaucetState(None),
            "busy_remaining": 0,
            "send_transfer": send,
        }.items():
            patcher = mock.patch.object(self.lf, name, value)
            patcher.start()
            self.addCleanup(patcher.stop)
        entered = mock.patch.object(pc, "has_entered_room", lambda *_: True)
        entered.start()
        self.addCleanup(entered.stop)
        quiet = mock.patch.object(self.lf.Handler, "log_message", lambda *_: None)
        quiet.start()
        self.addCleanup(quiet.stop)

        srv = ThreadingHTTPServer(("127.0.0.1", 0), self.lf.Handler)
        threading.Thread(target=srv.serve_forever, daemon=True).start()
        self.addCleanup(srv.server_close)
        self.addCleanup(srv.shutdown)
        self.url = f"http://127.0.0.1:{srv.server_address[1]}/faucet/pioneers/create"

    def create(self, **body):
        req = urllib.request.Request(
            self.url,
            data=json.dumps({"actor": ACTOR, **body}).encode("utf-8"),
            headers={"Content-Type": "application/json"},
        )
        try:
            with urllib.request.urlopen(req, timeout=10) as resp:
                return resp.status, json.loads(resp.read())
        except urllib.error.HTTPError as err:
            with err:
                return err.code, json.loads(err.read())

    def check_pays(self, amount, **body):
        status, reply = self.create(**body)
        self.assertEqual((status, reply["amount"]), (200, str(amount)))
        self.assertEqual(self.sent, [(ACTOR, amount)])

    def test_flat_amount_when_no_size_is_sent(self):
        self.check_pays(self.cfg.create_amount)

    def test_big_picture_is_paid_by_its_stored_size(self):
        want = self.cfg.create_overhead + self.cfg.create_per_byte * 900_000
        self.assertGreater(want, self.cfg.create_amount)
        self.check_pays(want, stored_bytes="900000", pictures="")

    def test_one_picture_per_copy_is_paid_per_picture(self):
        want, _ = pc.create_payout(self.cfg, "400000", "40")
        self.assertGreater(want, self.cfg.create_amount)
        self.check_pays(want, stored_bytes="400000", pictures="40")

    def test_a_bad_size_is_refused_and_nothing_is_sent(self):
        status, _ = self.create(stored_bytes="many")
        self.assertEqual((status, self.sent), (400, []))


if __name__ == "__main__":
    unittest.main()
