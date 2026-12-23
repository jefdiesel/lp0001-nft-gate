# SPDX-License-Identifier: MIT OR Apache-2.0
"""Unit tests for tools/faucet/pioneers_collections.py pinned against Rust vectors."""

import json
import os
import struct
import tempfile
import unittest

import pioneers_collections as pc

REPO_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
VECTORS_PATH = os.path.join(REPO_ROOT, "vectors", "pioneers-vectors.json")


def _encode_mint_state(
    *,
    salt: bytes,
    staging_b58: str,
    definition_b58: str,
    master_b58: str,
    price: int,
    treasury_b58: str,
    name: str,
    uri: str,
    supply: int,
    minted: int,
    version: int = 1,
) -> bytes:
    name_b = name.encode("utf-8")
    uri_b = uri.encode("utf-8")
    return b"".join(
        [
            bytes([version]),
            salt,
            pc.b58decode32(staging_b58),
            pc.b58decode32(definition_b58),
            pc.b58decode32(master_b58),
            price.to_bytes(16, "little"),
            pc.b58decode32(treasury_b58),
            struct.pack("<I", len(name_b)),
            name_b,
            struct.pack("<I", len(uri_b)),
            uri_b,
            supply.to_bytes(16, "little"),
            struct.pack("<Q", minted),
        ]
    )


def _encode_actor_marker(slot: bytes = b"\x51" * 32, block_time_ms: int = 1797500012345) -> bytes:
    return bytes([1]) + slot + struct.pack("<Q", block_time_ms)


class TestRustVectors(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        with open(VECTORS_PATH, "r", encoding="utf-8") as f:
            cls.vectors = json.load(f)

    def test_pda_derivations_match_rust_vectors(self) -> None:
        inp = self.vectors["pdas"]["inputs"]
        mint_p = inp["mint_program_b58"]
        room_p = inp["room_program_b58"]
        salt = bytes.fromhex(inp["salt_hex"])
        staging = inp["staging_b58"]
        actor = inp["actor_b58"]

        mint_v = self.vectors["pdas"]["mint"]
        self.assertEqual(pc.config_seed(salt, staging).hex(), mint_v["config_seed_hex"])
        self.assertEqual(pc.definition_seed(salt, staging).hex(), mint_v["definition_seed_hex"])
        self.assertEqual(pc.master_seed(salt, staging).hex(), mint_v["master_seed_hex"])

        self.assertEqual(pc.config_pda(mint_p, salt, staging), mint_v["config_pda_b58"])
        self.assertEqual(pc.definition_pda(mint_p, salt, staging), mint_v["definition_pda_b58"])
        self.assertEqual(pc.master_pda(mint_p, salt, staging), mint_v["master_pda_b58"])

        # Also verify hex-string program/account inputs produce identical PDAs.
        self.assertEqual(
            pc.config_pda(inp["mint_program_hex"], inp["salt_hex"], inp["staging_hex"]),
            mint_v["config_pda_b58"],
        )

        room_v = self.vectors["pdas"]["room"]
        self.assertEqual(pc.actor_marker_seed(actor).hex(), room_v["actor_marker_seed_hex"])
        self.assertEqual(pc.actor_marker_pda(room_p, actor), room_v["actor_marker_pda_b58"])
        self.assertEqual(pc.room_state_seed().hex(), room_v["room_state_seed_hex"])
        self.assertEqual(pc.room_state_pda(room_p), room_v["room_state_pda_b58"])

    def test_decode_mint_state_matches_rust_vector(self) -> None:
        vec = self.vectors["states"]["mint_state"]
        raw = bytes.fromhex(vec["borsh_hex"])
        self.assertEqual(list(raw), vec["borsh_bytes"])

        ms = pc.decode_mint_state(raw)
        self.assertIsNotNone(ms)
        assert ms is not None
        dec = vec["decoded"]
        self.assertEqual(ms.version, dec["version"])
        self.assertEqual(ms.salt.hex(), dec["salt_hex"])
        self.assertEqual(ms.staging, dec["staging_b58"])
        self.assertEqual(ms.definition, dec["definition_b58"])
        self.assertEqual(ms.master, dec["master_b58"])
        self.assertEqual(ms.price, int(dec["price"]))
        self.assertEqual(ms.treasury, dec["treasury_b58"])
        self.assertEqual(ms.name, dec["name"])
        self.assertEqual(ms.uri, dec["uri"])
        self.assertEqual(ms.supply, int(dec["supply"]))
        self.assertEqual(ms.minted, int(dec["minted"]))
        self.assertEqual(ms.total_copies, 11111)
        self.assertEqual(ms.copies_left, 11111 - 12)

    def test_decode_mint_state_rejects_bad_bytes(self) -> None:
        self.assertIsNone(pc.decode_mint_state(None))
        self.assertIsNone(pc.decode_mint_state(b""))
        raw = bytes.fromhex(self.vectors["states"]["mint_state"]["borsh_hex"])
        with self.assertRaises(ValueError):
            pc.decode_mint_state(raw[:-1])
        with self.assertRaises(ValueError):
            pc.decode_mint_state(raw + b"\x00")
        with self.assertRaises(ValueError):
            pc.decode_mint_state(b"\x02" + raw[1:])

    def test_decode_actor_marker(self) -> None:
        raw = _encode_actor_marker(b"\x51" * 32, 1797500012345)
        self.assertEqual(len(raw), 41)
        m = pc.decode_actor_marker(raw)
        self.assertIsNotNone(m)
        assert m is not None
        self.assertEqual(m.version, 1)
        self.assertEqual(m.slot, b"\x51" * 32)
        self.assertEqual(m.block_time_ms, 1797500012345)
        with self.assertRaises(ValueError):
            pc.decode_actor_marker(raw[:-1])
        with self.assertRaises(ValueError):
            pc.decode_actor_marker(b"\x09" + raw[1:])


class TestFaucetRules(unittest.TestCase):
    def setUp(self) -> None:
        self.room_program = pc.b58encode(bytes([0x22] * 32))
        self.mint_program = pc.b58encode(bytes([0x11] * 32))
        self.actor_a = pc.b58encode(bytes([0xA1] * 32))
        self.actor_b = pc.b58encode(bytes([0xB2] * 32))
        self.actor_c = pc.b58encode(bytes([0xC3] * 32))  # not in room
        self.staging = pc.b58encode(bytes([0x33] * 32))
        self.salt = bytes([0x77] * 32)
        self.pioneers_salt = bytes([0x99] * 32)

        self.pioneers_cfg = pc.config_pda(self.mint_program, self.pioneers_salt, self.staging)
        self.pioneers_def = pc.definition_pda(self.mint_program, self.pioneers_salt, self.staging)

        self.col_cfg = pc.config_pda(self.mint_program, self.salt, self.staging)
        self.col_def = pc.definition_pda(self.mint_program, self.salt, self.staging)
        self.col_master = pc.master_pda(self.mint_program, self.salt, self.staging)

        self.cfg = pc.CollectionsFaucetConfig(
            room_program=self.room_program,
            mint_program=self.mint_program,
            pioneers_config=self.pioneers_cfg,
            pioneers_collection=self.pioneers_def,
            create_amount=8_000_000,
            claim_amount=2_000_000,
            creates_per_account=3,
            claims_per_account_per_day=2,
            payouts_per_day=5,
        )
        self.state = pc.CollectionsFaucetState()

        # In-memory chain store keyed by account_id (1-arg view) or (account_id, program_id)
        self.store = {
            pc.actor_marker_pda(self.room_program, self.actor_a): _encode_actor_marker(),
            pc.actor_marker_pda(self.room_program, self.actor_b): _encode_actor_marker(),
            self.col_cfg: _encode_mint_state(
                salt=self.salt,
                staging_b58=self.staging,
                definition_b58=self.col_def,
                master_b58=self.col_master,
                price=0,
                treasury_b58=self.actor_a,
                name="Test Collection",
                uri="cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw",
                supply=3,  # 2 claimable copies
                minted=0,
            ),
        }

    def _view_1arg(self, account_id: str):
        return self.store.get(account_id)

    def _view_2arg(self, account_id: str, program_id: str):
        self.assertIn(program_id, (self.room_program, self.mint_program))
        return self.store.get(account_id)

    def test_get_collections_shape(self) -> None:
        self.state.add_collection(self.col_cfg, self.actor_a, listed_at="2026-12-20T12:00:00Z")
        res = pc.build_collections_listing_response(self.cfg, self.state)
        self.assertTrue(res.ok)
        self.assertEqual(res.status, 200)
        self.assertEqual(res.body["create_amount"], "8000000")
        self.assertEqual(res.body["claim_amount"], "2000000")
        self.assertEqual(res.body["creates_per_account"], "3")
        self.assertEqual(res.body["create_overhead"], "6000000")
        self.assertEqual(res.body["create_per_byte"], "21")
        self.assertEqual(res.body["create_max_stored_bytes"], str(1024 * 1024))
        self.assertEqual(len(res.body["collections"]), 1)
        self.assertEqual(res.body["collections"][0]["config"], self.col_cfg)
        self.assertEqual(res.body["collections"][0]["creator"], self.actor_a)

    def test_create_payout_grows_with_the_stored_picture(self) -> None:
        cfg = pc.CollectionsFaucetConfig(
            room_program=self.room_program,
            mint_program=self.mint_program,
            create_amount=15_000_000,
        )
        # No size (apps before 0.6.3) or a small picture: the flat amount.
        self.assertEqual(pc.create_payout(cfg, None), (15_000_000, ""))
        self.assertEqual(pc.create_payout(cfg, "0"), (15_000_000, ""))
        self.assertEqual(pc.create_payout(cfg, str(256 * 1024)), (15_000_000, ""))
        # 1 MiB: 6M + 21 per byte.
        self.assertEqual(pc.create_payout(cfg, str(1024 * 1024)), (6_000_000 + 21 * 1024 * 1024, ""))
        self.assertEqual(pc.create_payout(cfg, 700_000), (6_000_000 + 21 * 700_000, ""))
        # Over the max, negative or not a number: refused.
        for bad in (str(1024 * 1024 + 1), "-5", "lots", "1.5"):
            amount, err = pc.create_payout(cfg, bad)
            self.assertIsNone(amount, bad)
            self.assertTrue(err, bad)
        # check_create pays the size-based amount and refuses a bad size before anything else.
        r = pc.check_create(self.actor_a, cfg, self.state, self._view_1arg,
                            today="2026-12-20", stored_raw=str(1024 * 1024))
        self.assertTrue(r.ok)
        self.assertEqual(r.body["amount"], str(6_000_000 + 21 * 1024 * 1024))
        r_bad = pc.check_create(self.actor_a, cfg, self.state, self._view_1arg,
                                today="2026-12-20", stored_raw="99999999")
        self.assertEqual(r_bad.status, 400)

    def test_create_checks_and_caps(self) -> None:
        # Bad account
        r_bad = pc.check_create("not-base58!", self.cfg, self.state, self._view_1arg)
        self.assertEqual(r_bad.status, 400)

        # Not in room
        r_out = pc.check_create(self.actor_c, self.cfg, self.state, self._view_1arg)
        self.assertEqual(r_out.status, 403)
        self.assertEqual(r_out.body["error"], "Enter the room first.")

        # Valid 3 times (both 1-arg and 2-arg views work, plus Public/ prefix accepted)
        for i in range(3):
            view = self._view_1arg if i % 2 == 0 else self._view_2arg
            r = pc.check_create(f"Public/{self.actor_a}", self.cfg, self.state, view, today="2026-12-20")
            self.assertTrue(r.ok)
            self.assertEqual(r.status, 200)
            self.assertEqual(r.body["account"], self.actor_a)
            self.assertEqual(r.body["amount"], "8000000")
            self.state.record_create_payout(self.actor_a, today="2026-12-20")

        # 4th create rejected ever (even on another day)
        r_cap = pc.check_create(self.actor_a, self.cfg, self.state, self._view_1arg, today="2026-12-21")
        self.assertEqual(r_cap.status, 429)

        # Global daily payout cap (5/day: 3 used by A + 2 by B = 5 -> 6th blocked)
        for _ in range(2):
            r = pc.check_create(self.actor_b, self.cfg, self.state, self._view_2arg, today="2026-12-20")
            self.assertTrue(r.ok)
            self.state.record_create_payout(self.actor_b, today="2026-12-20")
        r_daily = pc.check_create(self.actor_b, self.cfg, self.state, self._view_2arg, today="2026-12-20")
        self.assertEqual(r_daily.status, 429)

        # Next day opens global cap again for B (who has only 2 creates so far)
        r_next = pc.check_create(self.actor_b, self.cfg, self.state, self._view_2arg, today="2026-12-21")
        self.assertTrue(r_next.ok)

    def test_list_collection_checks(self) -> None:
        # Bad base58
        self.assertEqual(
            pc.check_list_collection("bad!", self.cfg, self.state, self._view_1arg).status, 400
        )

        # Cannot list Logos Pioneers itself
        self.assertEqual(
            pc.check_list_collection(self.pioneers_cfg, self.cfg, self.state, self._view_1arg).status,
            400,
        )

        # Missing on chain
        missing = pc.b58encode(bytes([0xEE] * 32))
        self.assertEqual(
            pc.check_list_collection(missing, self.cfg, self.state, self._view_1arg).status, 400
        )

        # Corrupt bytes
        self.store[missing] = b"\x01\x02\x03"
        self.assertEqual(
            pc.check_list_collection(missing, self.cfg, self.state, self._view_1arg).status, 400
        )

        # Valid MintState stored at wrong address (not config_pda)
        self.store[missing] = self.store[self.col_cfg]
        self.assertEqual(
            pc.check_list_collection(missing, self.cfg, self.state, self._view_1arg).status, 400
        )

        # Non-zero price rejected
        salt2 = bytes([0x78] * 32)
        cfg2 = pc.config_pda(self.mint_program, salt2, self.staging)
        self.store[cfg2] = _encode_mint_state(
            salt=salt2,
            staging_b58=self.staging,
            definition_b58=pc.definition_pda(self.mint_program, salt2, self.staging),
            master_b58=pc.master_pda(self.mint_program, salt2, self.staging),
            price=1,
            treasury_b58=self.actor_a,
            name="Paid",
            uri="cid://zabc",
            supply=3,
            minted=0,
        )
        self.assertEqual(
            pc.check_list_collection(cfg2, self.cfg, self.state, self._view_1arg).status, 400
        )

        # Creator not in room -> 403
        salt3 = bytes([0x79] * 32)
        cfg3 = pc.config_pda(self.mint_program, salt3, self.staging)
        self.store[cfg3] = _encode_mint_state(
            salt=salt3,
            staging_b58=self.staging,
            definition_b58=pc.definition_pda(self.mint_program, salt3, self.staging),
            master_b58=pc.master_pda(self.mint_program, salt3, self.staging),
            price=0,
            treasury_b58=self.actor_c,
            name="Outsider",
            uri="cid://zabc",
            supply=3,
            minted=0,
        )
        self.assertEqual(
            pc.check_list_collection(cfg3, self.cfg, self.state, self._view_1arg).status, 403
        )

        # Valid listing succeeds
        r_ok = pc.check_list_collection(self.col_cfg, self.cfg, self.state, self._view_2arg)
        self.assertTrue(r_ok.ok)
        self.assertEqual(r_ok.status, 200)
        self.assertEqual(r_ok.body, {"config": self.col_cfg, "listed": True})
        self.assertIsNotNone(r_ok.mint_state)
        self.state.add_collection(self.col_cfg, r_ok.mint_state.treasury)

        # Duplicate listing -> 409
        r_dup = pc.check_list_collection(self.col_cfg, self.cfg, self.state, self._view_1arg)
        self.assertEqual(r_dup.status, 409)

    def test_claim_checks_and_limits(self) -> None:
        # Not listed -> 404
        r_unlisted = pc.check_claim(self.actor_b, self.col_cfg, self.cfg, self.state, self._view_1arg)
        self.assertEqual(r_unlisted.status, 404)

        self.state.add_collection(self.col_cfg, self.actor_a)

        # Not in room -> 403
        r_out = pc.check_claim(self.actor_c, self.col_cfg, self.cfg, self.state, self._view_1arg)
        self.assertEqual(r_out.status, 403)

        # Valid claim for B
        r_ok = pc.check_claim(
            self.actor_b, self.col_cfg, self.cfg, self.state, self._view_2arg, today="2026-12-20"
        )
        self.assertTrue(r_ok.ok)
        self.assertEqual(r_ok.status, 200)
        self.assertEqual(r_ok.body, {"account": self.actor_b, "amount": "2000000"})
        self.state.record_claim_payout(self.actor_b, self.col_cfg, today="2026-12-20")

        # B claiming same collection again -> 409
        r_dup = pc.check_claim(
            self.actor_b, self.col_cfg, self.cfg, self.state, self._view_1arg, today="2026-12-20"
        )
        self.assertEqual(r_dup.status, 409)

        # Sold out (supply=3 -> 2 claimable copies; minted=2) -> 410
        self.store[self.col_cfg] = _encode_mint_state(
            salt=self.salt,
            staging_b58=self.staging,
            definition_b58=self.col_def,
            master_b58=self.col_master,
            price=0,
            treasury_b58=self.actor_a,
            name="Test Collection",
            uri="cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw",
            supply=3,
            minted=2,
        )
        r_sold = pc.check_claim(
            self.actor_a, self.col_cfg, self.cfg, self.state, self._view_1arg, today="2026-12-20"
        )
        self.assertEqual(r_sold.status, 410)

        # Per-account daily claim limit (set to 2 in self.cfg): B already has 1 today; add 2 more collections
        for idx in (1, 2):
            salt_x = bytes([0x80 + idx] * 32)
            cfg_x = pc.config_pda(self.mint_program, salt_x, self.staging)
            self.store[cfg_x] = _encode_mint_state(
                salt=salt_x,
                staging_b58=self.staging,
                definition_b58=pc.definition_pda(self.mint_program, salt_x, self.staging),
                master_b58=pc.master_pda(self.mint_program, salt_x, self.staging),
                price=0,
                treasury_b58=self.actor_a,
                name=f"Col {idx}",
                uri="cid://zabc",
                supply=5,
                minted=0,
            )
            self.state.add_collection(cfg_x, self.actor_a)
            res = pc.check_claim(
                self.actor_b, cfg_x, self.cfg, self.state, self._view_1arg, today="2026-12-20"
            )
            if idx == 1:
                self.assertTrue(res.ok)
                self.state.record_claim_payout(self.actor_b, cfg_x, today="2026-12-20")
            else:
                self.assertEqual(res.status, 429)
                # Next day works!
                res_next = pc.check_claim(
                    self.actor_b, cfg_x, self.cfg, self.state, self._view_1arg, today="2026-12-21"
                )
                self.assertTrue(res_next.ok)

    def test_state_persistence_roundtrip(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            path = os.path.join(td, "faucet-state.json")
            st = pc.CollectionsFaucetState(path)
            st.add_collection(self.col_cfg, self.actor_a, listed_at="2026-12-20T12:00:00Z")
            st.record_create_payout(self.actor_a, today="2026-12-20")
            st.record_claim_payout(self.actor_b, self.col_cfg, today="2026-12-20")

            reloaded = pc.CollectionsFaucetState(path)
            self.assertTrue(reloaded.is_listed(self.col_cfg))
            self.assertEqual(reloaded.creates_count(self.actor_a), 1)
            self.assertTrue(reloaded.has_claimed(self.actor_b, self.col_cfg))
            self.assertEqual(reloaded.claims_today(self.actor_b, "2026-12-20"), 1)
            self.assertEqual(reloaded.payouts_today("2026-12-20"), 2)


class TestPerCopyPictures(unittest.TestCase):
    """App 0.7.0: mint v2 collections and one picture per copy."""

    def setUp(self) -> None:
        self.room_program = pc.b58encode(bytes([0x22] * 32))
        self.v1 = pc.b58encode(bytes([0x11] * 32))
        self.v2 = pc.b58encode(bytes([0x12] * 32))
        self.actor = pc.b58encode(bytes([0xA1] * 32))
        self.staging = pc.b58encode(bytes([0x33] * 32))
        self.cfg = pc.CollectionsFaucetConfig(
            room_program=self.room_program,
            mint_program=self.v1,
            mint_program_v2=self.v2,
            create_amount=15_000_000,
        )
        self.state = pc.CollectionsFaucetState()
        self.store = {
            (pc.actor_marker_pda(self.room_program, self.actor), self.room_program): (
                _encode_actor_marker()
            ),
        }
        self.v1_cfg = self._add(self.v1, bytes([0x77] * 32), "Old")
        self.v2_cfg = self._add(self.v2, bytes([0x78] * 32), "New")

    def _add(self, mint: str, salt: bytes, name: str) -> str:
        c = pc.config_pda(mint, salt, self.staging)
        self.store[(c, mint)] = _encode_mint_state(
            salt=salt,
            staging_b58=self.staging,
            definition_b58=pc.definition_pda(mint, salt, self.staging),
            master_b58=pc.master_pda(mint, salt, self.staging),
            price=0,
            treasury_b58=self.actor,
            name=name,
            uri="cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw",
            supply=4,
            minted=0,
        )
        return c

    def _view(self, account_id: str, program_id: str):
        return self.store.get((account_id, program_id))

    def test_listing_offers_per_picture_prices_only_with_v2(self) -> None:
        body = pc.build_collections_listing_response(self.cfg, self.state).body
        self.assertEqual(body["create_per_picture"], "1000000")
        self.assertEqual(body["create_max_paid_pictures"], "100")
        self.assertEqual(body["create_max_picture_stored_bytes"], str(256 * 1024))
        old = pc.CollectionsFaucetConfig(room_program=self.room_program, mint_program=self.v1)
        body_old = pc.build_collections_listing_response(old, self.state).body
        self.assertNotIn("create_per_picture", body_old)
        self.assertEqual(pc.mint_programs(old), [self.v1])
        self.assertEqual(pc.mint_programs(self.cfg), [self.v1, self.v2])

    def test_per_copy_payout_pays_for_up_to_100_pictures(self) -> None:
        # 10 pictures: overhead + 10 per picture + per byte.
        self.assertEqual(
            pc.create_payout(self.cfg, "100000", "10"),
            (6_000_000 + 10 * 1_000_000 + 21 * 100_000, ""),
        )
        # Small: never under the flat create amount.
        self.assertEqual(pc.create_payout(self.cfg, "1000", "2"), (15_000_000, ""))
        # 150 pictures: the faucet pays for 100 (the app sends those pictures' bytes + the list).
        stored = 100 * 200_000 + 10_000
        self.assertEqual(
            pc.create_payout(self.cfg, str(stored), "150"),
            (6_000_000 + 100 * 1_000_000 + 21 * stored, ""),
        )
        # Over the cap for the paid pictures, too many pictures, bad numbers: refused.
        cap = 100 * 256 * 1024 + 128 * 1024
        self.assertEqual(pc.create_payout(self.cfg, str(cap), "150")[0] is not None, True)
        for stored_raw, pics in ((str(cap + 1), "150"), ("10", "1001"), ("10", "0"),
                                 ("x", "2"), ("10", "two"), ("-1", "2")):
            amount, err = pc.create_payout(self.cfg, stored_raw, pics)
            self.assertIsNone(amount, (stored_raw, pics))
            self.assertTrue(err)
        # The cap: whatever count the app states, one create gets at most 100 full-size
        # pictures' worth (the trust limit in per_copy_payout_cap's docstring).
        top = pc.per_copy_payout_cap(self.cfg, 1000)
        self.assertEqual(top, pc.per_copy_payout_cap(self.cfg, 100))
        self.assertEqual(
            top, 6_000_000 + 100 * (1_000_000 + 21 * 256 * 1024) + 21 * 128 * 1024)
        self.assertEqual(pc.create_payout(self.cfg, str(cap), "1000"), (top, ""))
        self.assertLess(top, 700_000_000)
        for pics in ("1", "3", "50", "100", "150", "1000"):
            n = min(int(pics), 100)
            amount, _ = pc.create_payout(self.cfg, str(n * 256 * 1024 + 128 * 1024), pics)
            self.assertLessEqual(amount, pc.per_copy_payout_cap(self.cfg, int(pics)))
        # 3 pictures may not claim 100 pictures' storage.
        self.assertIsNone(pc.create_payout(self.cfg, str(3 * 256 * 1024 + 128 * 1024 + 1), "3")[0])
        # Without v2 the faucet refuses per-copy creates; the one-picture formula is unchanged.
        old = pc.CollectionsFaucetConfig(room_program=self.room_program, mint_program=self.v1)
        amount, err = pc.create_payout(old, "1000", "2")
        self.assertIsNone(amount)
        self.assertIn("one picture per copy", err)
        self.assertEqual(pc.create_payout(old, str(1024 * 1024)), (6_000_000 + 21 * 1024 * 1024, ""))
        # check_create passes pictures through.
        r = pc.check_create(self.actor, self.cfg, self.state, self._view, today="2026-12-22",
                            stored_raw="100000", pictures_raw="10")
        self.assertTrue(r.ok, r.body)
        self.assertEqual(r.body["amount"], str(6_000_000 + 10 * 1_000_000 + 21 * 100_000))
        r_old = pc.check_create(self.actor, old, self.state, self._view, today="2026-12-22",
                                stored_raw="100000", pictures_raw="10")
        self.assertEqual(r_old.status, 400)

    def test_v2_collections_list_and_claim_only_when_v2_is_set(self) -> None:
        r = pc.check_list_collection(self.v2_cfg, self.cfg, self.state, self._view)
        self.assertTrue(r.ok, r.body)
        r1 = pc.check_list_collection(self.v1_cfg, self.cfg, self.state, self._view)
        self.assertTrue(r1.ok, r1.body)
        self.state.add_collection(self.v2_cfg, self.actor)
        c = pc.check_claim(self.actor, self.v2_cfg, self.cfg, self.state, self._view,
                           today="2026-12-22")
        self.assertTrue(c.ok, c.body)
        # Faucet without v2: the v2 collection is not found.
        old = pc.CollectionsFaucetConfig(room_program=self.room_program, mint_program=self.v1)
        self.assertEqual(
            pc.check_list_collection(self.v2_cfg, old, pc.CollectionsFaucetState(), self._view).status,
            400,
        )
        self.assertEqual(
            pc.check_claim(self.actor, self.v2_cfg, old, self.state, self._view,
                           today="2026-12-22").status,
            404,
        )

    def test_a_config_is_checked_under_the_program_that_derives_it(self) -> None:
        # One-arg views can't tell programs apart: the PDA match picks v2.
        flat = {k[0]: v for k, v in self.store.items()}
        r = pc.check_list_collection(self.v2_cfg, self.cfg, self.state, lambda a: flat.get(a))
        self.assertTrue(r.ok, r.body)
        # v1 state placed at a v2-derived address is still refused.
        salt = bytes([0x79] * 32)
        fake = pc.config_pda(self.v2, salt, self.staging)
        self.store[(fake, self.v1)] = _encode_mint_state(
            salt=salt,
            staging_b58=self.staging,
            definition_b58=pc.definition_pda(self.v2, salt, self.staging),
            master_b58=pc.master_pda(self.v2, salt, self.staging),
            price=0,
            treasury_b58=self.actor,
            name="Fake",
            uri="cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw",
            supply=4,
            minted=0,
        )
        self.assertEqual(
            pc.check_list_collection(fake, self.cfg, self.state, self._view).status, 400
        )


if __name__ == "__main__":
    unittest.main()
