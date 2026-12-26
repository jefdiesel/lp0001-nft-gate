# SPDX-License-Identifier: MIT OR Apache-2.0
"""Unit tests for tools/faucet/pioneers_devfund.py (developer grant and holder top-up)."""

import contextlib
import datetime as _dt
import hashlib
import io
import ipaddress
import json
import os
import tempfile
import threading
import unittest
from unittest import mock

import pioneers_collections as pc
import pioneers_devfund as pd

UTC = _dt.timezone.utc
# Midday, so a test that moves a few hours stays on the same UTC day.
T0 = _dt.datetime(2026, 12, 26, 12, 0, 0, tzinfo=UTC).timestamp()
MIDNIGHT = _dt.datetime(2026, 12, 27, 0, 0, 0, tzinfo=UTC).timestamp()
HOUR = 3600
DAY = 86_400

# LEZ 0.4.1 key vectors (test secrets 1, 7 and 2 of the LEZ vector generator).
KEY_VECTORS = [
    ("00c3daad3e38d5e56c5afcfb4e0a3919db4dc2d7777cc78d6706c97c4f09474e2b",
     "8hHTbgUZ4894JANnWYmQ6gfrhLKBM9L7JRa8S93ZwBoi"),
    ("000a0588525aa0471d8e1d76e883b30a5f1446cb16e3005ab3f6380b94f14165ff",
     "C23hoo3Y1qZi3NQkjZzv2NgyhT9DNsyYhKzFQ4PxhnVY"),
    ("008689aa72324eb939fe02429b006f948873064c75a3545e6bae3de3549d454df7",
     "DC5jmiYi7ND7rm43mrH4gNn6nC9V2BHp4i4VL4DVR2CJ"),
]


def acct(i: int) -> str:
    """A made-up public account ID (no real account)."""
    return pd.b58encode(hashlib.sha256(b"devfund-test-account:" + str(i).encode()).digest())


def ip4(i: int) -> str:
    """Addresses from the documentation range, built at run time."""
    return str(ipaddress.IPv4Address((198 << 24) | (51 << 16) | (100 << 8) | (i % 256)))


def ip6(net: int, host: int) -> str:
    """Addresses from the IPv6 documentation range: `net` picks the /64, `host` the rest."""
    return str(ipaddress.IPv6Address((0x20010DB8 << 96) | (net << 64) | host))


def body(account, **extra) -> bytes:
    return json.dumps({"account": account, **extra}).encode()


class StateDirCase(unittest.TestCase):
    """A fresh state folder per test, and no pause settings from the environment."""

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.dir = self._tmp.name
        self.path = os.path.join(self.dir, pd.STATE_FILE_NAME)
        env = mock.patch.dict(os.environ, {})
        env.start()
        self.addCleanup(env.stop)
        for var in pd.PAUSE_ENV.values():
            os.environ.pop(var, None)

    def fund(self, cfg=None, **kw) -> pd.DevFund:
        return pd.DevFund(cfg or pd.DevFundConfig(), self.path, **kw)

    def state(self):
        with open(self.path, encoding="utf-8") as f:
            return json.load(f)

    def grant(self, fund, account, address, now=T0, **extra):
        return fund.reserve(pd.ROUTE_DEVELOPERS, body(account, **extra), address, now=now)

    def topup(self, fund, account, pioneers, now=T0):
        return fund.reserve(pd.ROUTE_TOPUP, body(account), ip4(1), pioneers=pioneers, now=now)


# ── Accounts ────────────────────────────────────────────────────────────────


class TestAccounts(unittest.TestCase):
    def test_initial_key_gives_the_lez_account_id(self):
        for key, account in KEY_VECTORS:
            self.assertEqual(pd.account_id_for_initial_key(key), account)
            self.assertEqual(pd.account_id_for_initial_key(key.upper()), account)

    def test_initial_key_of_another_key_type_is_refused(self):
        with self.assertRaises(ValueError):
            pd.account_id_for_initial_key("01" + KEY_VECTORS[0][0][2:])
        with self.assertRaises(ValueError):
            pd.account_id_for_initial_key(KEY_VECTORS[0][0][:64])

    def test_base58_matches_the_collections_module(self):
        for i in range(50):
            raw = hashlib.sha256(bytes([i])).digest()
            if i % 7 == 0:
                raw = b"\x00" * (i % 5) + raw[i % 5:]
            text = pd.b58encode(raw)
            self.assertEqual(text, pc.b58encode(raw))
            self.assertEqual(pd.b58decode(text), raw)

    def test_public_ids_are_accepted_in_canonical_form(self):
        a = acct(1)
        for given in (a, f"Public/{a}", f"  {a}\n", f"\tPublic/{a} "):
            self.assertEqual(pd.parse_public_account(given), (a, ""))

    def test_private_account_is_refused_in_plain_words(self):
        account, words = pd.parse_public_account(f"Private/{acct(1)}")
        self.assertIsNone(account)
        self.assertIn("private account", words)

    def test_initial_key_where_an_id_is_needed_is_refused(self):
        account, words = pd.parse_public_account(KEY_VECTORS[0][0])
        self.assertIsNone(account)
        self.assertIn("initial key", words)

    def test_either_form_gives_the_same_account_id(self):
        key, account = KEY_VECTORS[2]
        for given in (key, key.upper(), f"Public/{key}", f"  {key}\n"):
            self.assertEqual(pd.parse_account(given), (account, key, ""), given)
        self.assertEqual(pd.parse_account(account), (account, None, ""))
        self.assertEqual(pd.parse_account(f"Public/{account}"), (account, None, ""))

    def test_bad_initial_keys_are_refused(self):
        key = KEY_VECTORS[0][0]
        for raw in ("01" + key[2:], key[:64], key + "0", key[:10] + "g" + key[11:], f"Private/{key}",
                    key[:10] + "\uff10" + key[11:]):
            account, initial_key, words = pd.parse_account(raw)
            self.assertEqual((account, initial_key), (None, None), raw)
            self.assertTrue(words)

    def test_wrong_types_are_refused(self):
        for raw in (None, 1, 1.5, True, [acct(1)], {"id": acct(1)}, b"abc"):
            account, words = pd.parse_public_account(raw)
            self.assertIsNone(account, raw)
            self.assertTrue(words)

    def test_bad_text_is_refused(self):
        a = acct(1)
        bad = [
            "", " ", "Public/", "Private/", a[:20], a + "1", a + a,
            pd.b58encode(b"\x01" * 31), pd.b58encode(b"\x01" * 33), "1" * 32,
            a.replace(a[3], "0"), a[:5] + "O" + a[6:], a[:5] + "I" + a[6:], a[:5] + "l" + a[6:],
            a[:5] + "А" + a[6:],  # Cyrillic A
            a[:5] + "１" + a[6:],  # fullwidth 1
            a[:5] + "​" + a[5:],  # zero-width space
            a[:5] + "\x00" + a[5:],
            a + "\U0001F600",
            "Public/" + "Public/" + a,
            "x" * 10_000,
        ]
        for raw in bad:
            account, _ = pd.parse_public_account(raw)
            self.assertIsNone(account, repr(raw[:60]))

    def test_pioneer_records_are_read_by_initial_key_or_id(self):
        key, account = KEY_VECTORS[1]
        self.assertEqual(pd.pioneer_record_account({"account": key}), account)
        self.assertEqual(pd.pioneer_record_account({"account": acct(3)}), acct(3))
        self.assertEqual(pd.pioneer_record_account({"account": "Public/" + acct(3)}), acct(3))
        for junk in (None, [], "x", {"account": None}, {"account": 5}, {"account": "zz"},
                     {"account": "01" + key[2:]}, {"address": acct(3)}):
            self.assertIsNone(pd.pioneer_record_account(junk), junk)

    def test_pioneer_funded_needs_a_list(self):
        self.assertTrue(pd.pioneer_funded(acct(3), [{"account": acct(3)}]))
        self.assertFalse(pd.pioneer_funded(acct(3), [{"account": acct(4)}]))
        self.assertFalse(pd.pioneer_funded(acct(3), None))
        self.assertFalse(pd.pioneer_funded(acct(3), {"account": acct(3)}))
        self.assertFalse(pd.pioneer_funded(acct(3), "account " + acct(3)))


# ── Client address ──────────────────────────────────────────────────────────


class TestAddress(unittest.TestCase):
    def test_ipv4_is_its_own_bucket(self):
        self.assertEqual(pd.address_bucket(ip4(1)), pd.address_bucket(f" {ip4(1)} "))
        self.assertNotEqual(pd.address_bucket(ip4(1)), pd.address_bucket(ip4(2)))

    def test_ipv6_counts_by_its_64_bit_network(self):
        self.assertEqual(pd.address_bucket(ip6(1, 1)), pd.address_bucket(ip6(1, 0xFFFF_FFFF)))
        self.assertNotEqual(pd.address_bucket(ip6(1, 1)), pd.address_bucket(ip6(2, 1)))
        self.assertNotEqual(pd.address_bucket(ip6(1, 1), 128), pd.address_bucket(ip6(1, 2), 128))

    def test_ipv4_mapped_ipv6_is_the_ipv4_address(self):
        mapped = str(ipaddress.IPv6Address(0xFFFF_0000_0000 | int(ipaddress.IPv4Address(ip4(9)))))
        self.assertEqual(pd.address_bucket(mapped), pd.address_bucket(ip4(9)))

    def test_text_that_is_not_an_address_shares_one_bucket(self):
        self.assertEqual(pd.address_bucket("local"), pd.address_bucket("LOCAL"))
        self.assertEqual(pd.address_bucket(None), pd.address_bucket(""))
        self.assertEqual(pd.address_bucket("x" * 500), pd.address_bucket("x" * 900))


# ── Configuration ───────────────────────────────────────────────────────────


class TestConfig(unittest.TestCase):
    def test_defaults_are_the_decided_amounts_and_limits(self):
        cfg = pd.DevFundConfig()
        self.assertEqual(cfg.dev_grant_amount, 40_000_000)
        self.assertEqual(cfg.dev_grants_per_ip_per_day, 1)
        self.assertEqual(cfg.dev_grants_per_day, 25)
        self.assertEqual(cfg.topup_amount, 20_000_000)
        self.assertEqual(cfg.topup_min_gap_seconds, 24 * HOUR)
        self.assertEqual(cfg.topup_window_seconds, 30 * DAY)
        self.assertEqual(cfg.topups_per_window, 3)
        self.assertEqual(cfg.topups_per_day, 500)
        self.assertEqual(pd.DevFundConfig.from_env({}), cfg)

    def test_every_value_can_be_set_by_environment(self):
        env = {var: str(10 + i) for i, var in enumerate(pd.DevFundConfig.ENV.values())}
        cfg = pd.DevFundConfig.from_env(env)
        for i, field in enumerate(pd.DevFundConfig.ENV):
            self.assertEqual(getattr(cfg, field), 10 + i)
        self.assertEqual(pd.DevFundConfig.from_env({"FAUCET_DEV_GRANT_AMOUNT": "45_000_000"}).dev_grant_amount,
                         45_000_000)

    def test_bad_settings_are_reported_under_their_route(self):
        cases = {
            "FAUCET_DEV_GRANT_AMOUNT": ("lots", "developers"),
            "FAUCET_DEV_GRANTS_PER_DAY": ("-1", "developers"),
            "FAUCET_DEVFUND_IPV6_PREFIX": ("129", "developers"),
            "FAUCET_TOPUP_AMOUNT": ("0", "topup"),
            "FAUCET_TOPUP_WINDOW_SECONDS": ("1.5", "topup"),
            "FAUCET_TOPUPS_PER_DAY": ("many", "topup"),
        }
        for var, (value, kind) in cases.items():
            cfg, problems = pd.DevFundConfig.load_env({var: value})
            self.assertEqual(cfg, pd.DevFundConfig(), var)  # the bad value keeps its default
            self.assertEqual(list(problems), [kind], var)
            self.assertIn(var, problems[kind][0])
            with self.assertRaises(ValueError, msg=var):
                pd.DevFundConfig.from_env({var: value})
        cfg, problems = pd.DevFundConfig.load_env({"FAUCET_DEV_GRANT_AMOUNT": "x", "FAUCET_TOPUPS_PER_DAY": "7"})
        self.assertEqual((cfg.topups_per_day, list(problems)), (7, ["developers"]))


# ── Request bodies ──────────────────────────────────────────────────────────


class FakeHeaders(dict):
    pass


class TestBody(unittest.TestCase):
    def test_a_json_object_with_an_account_is_read(self):
        payload, words = pd.parse_body(body(acct(1), note="hi"))
        self.assertEqual((payload["account"], words), (acct(1), ""))

    def test_hostile_bodies_are_refused(self):
        cases = [
            b"", b"{", b"null", b"[]", b'"account"', b"42", b"{}", b'{"Account": "x"}',
            b"\xff\xfe{}", b"\xef\xbb\xbf" + body(acct(1)),
            b"[" * 3000 + b"]" * 3000,
            b'{"account": "%s", "account": "%s"}' % (acct(1).encode(), acct(2).encode()),
            b'{"account": "' + b"a" * 5000 + b'"}',
            "{\"account\": \"é\"}".encode("latin-1"),
            None, "a string", 7,
        ]
        for raw in cases:
            payload, words = pd.parse_body(raw)
            self.assertIsNone(payload, repr(raw)[:60])
            self.assertTrue(words)

    def test_big_bodies_are_refused_by_size(self):
        payload, words = pd.parse_body(b" " * (pd.MAX_BODY_BYTES + 1))
        self.assertIsNone(payload)
        self.assertIn("too big", words)
        padded = body(acct(1)) + b" " * (pd.MAX_BODY_BYTES - len(body(acct(1))))
        self.assertEqual(len(padded), pd.MAX_BODY_BYTES)
        self.assertIsNotNone(pd.parse_body(padded)[0])

    def test_read_body_never_reads_more_than_the_limit(self):
        big = io.BytesIO(b"x" * 100_000)
        self.assertEqual(len(pd.read_body(FakeHeaders({"Content-Length": "100000"}), big)),
                         pd.MAX_BODY_BYTES + 1)
        for length in ("-1", "-100000", "abc", "", "1e3", None):
            stream = io.BytesIO(b"x" * 100)
            self.assertEqual(pd.read_body(FakeHeaders({"Content-Length": length}), stream), b"", length)
        self.assertEqual(pd.read_body(FakeHeaders({}), io.BytesIO(b"xyz")), b"")
        self.assertEqual(pd.read_body(FakeHeaders({"Content-Length": "3"}), io.BytesIO(b"xyz!")), b"xyz")


# ── Developer launch grant ──────────────────────────────────────────────────


class TestDeveloperGrant(StateDirCase):
    def test_grant_pays_the_named_account_the_rule_amount(self):
        res = self.grant(self.fund(), acct(1), ip4(1), amount="1", to=acct(2), account_type="x")
        self.assertTrue(res.ok)
        self.assertEqual((res.account, res.amount), (acct(1), 40_000_000))
        self.assertEqual(res.granted("ab" * 32), {"account": acct(1), "amount": "40000000", "tx": "ab" * 32})

    def test_second_ask_is_refused_ever_after(self):
        fund = self.fund()
        first = self.grant(fund, acct(1), ip4(1))
        fund.mark_sent(first.id, "ab" * 32)
        for when, addr, form in ((T0 + 60, ip4(2), acct(1)), (T0 + 400 * DAY, ip6(5, 5), "Public/" + acct(1))):
            res = self.grant(fund, form, addr, now=when)
            self.assertEqual((res.status, res.body["code"]), (409, pd.ALREADY_GRANTED))
            self.assertEqual(res.body["error"], "This account already had its developer grant.")

    def test_an_account_gets_one_grant_whichever_form_it_is_named_in(self):
        for first, second in ((0, 1), (1, 0)):
            with self.subTest(first=first):
                if os.path.exists(self.path):
                    os.remove(self.path)
                fund = self.fund()
                key, account = KEY_VECTORS[1]
                forms = (key, account)
                res = self.grant(fund, forms[first], ip4(1))
                self.assertTrue(res.ok)
                self.assertEqual(res.account, account)
                for again in (forms[second], key.upper(), f"Public/{account}", f"Public/{key}"):
                    refused = self.grant(fund, again, ip4(9), now=T0 + 60)
                    self.assertEqual(refused.body["code"], pd.ALREADY_GRANTED, again)
                self.assertEqual([p["account"] for p in self.state()["payouts"]], [account])

    def test_two_forms_racing_for_one_account_get_one_grant(self):
        key, account = KEY_VECTORS[2]
        fund = self.fund()
        barrier = threading.Barrier(2)
        results = []

        def ask(form, addr):
            barrier.wait()
            results.append(self.grant(fund, form, addr))

        threads = [threading.Thread(target=ask, args=(key, ip4(1))), threading.Thread(target=ask, args=(account, ip4(2)))]
        for t in threads:
            t.start()
        for t in threads:
            t.join(30)
        self.assertEqual(sorted(r.ok for r in results), [False, True])
        self.assertEqual(len(self.state()["payouts"]), 1)

    def test_one_grant_per_address_per_utc_day(self):
        fund = self.fund()
        self.assertTrue(self.grant(fund, acct(1), ip4(1)).ok)
        res = self.grant(fund, acct(2), ip4(1), now=T0 + HOUR)
        self.assertEqual((res.status, res.body["code"]), (429, pd.IP_LIMIT))
        self.assertIn("tomorrow (UTC)", res.body["error"])
        self.assertTrue(self.grant(fund, acct(3), ip4(2), now=T0 + HOUR).ok)

    def test_address_limit_resets_at_utc_midnight(self):
        fund = self.fund()
        self.assertTrue(self.grant(fund, acct(1), ip4(1), now=MIDNIGHT - 1).ok)
        self.assertEqual(self.grant(fund, acct(2), ip4(1), now=MIDNIGHT - 0.5).body["code"], pd.IP_LIMIT)
        self.assertTrue(self.grant(fund, acct(3), ip4(1), now=MIDNIGHT).ok)
        self.assertEqual(self.grant(fund, acct(4), ip4(1), now=MIDNIGHT + DAY - 1).body["code"], pd.IP_LIMIT)

    def test_ipv6_addresses_in_one_64_share_the_limit(self):
        fund = self.fund()
        self.assertTrue(self.grant(fund, acct(1), ip6(7, 1)).ok)
        self.assertEqual(self.grant(fund, acct(2), ip6(7, 0xDEAD_BEEF)).body["code"], pd.IP_LIMIT)
        self.assertTrue(self.grant(fund, acct(3), ip6(8, 1)).ok)

    def test_daily_total_is_25_and_resets_at_utc_midnight(self):
        fund = self.fund()
        start = MIDNIGHT - DAY  # 00:00 UTC on T0's day
        for i in range(25):
            self.assertTrue(self.grant(fund, acct(i), ip4(i), now=start + i).ok, i)
        res = self.grant(fund, acct(99), ip4(99), now=MIDNIGHT - 1)
        self.assertEqual((res.status, res.body["code"]), (429, pd.DAILY_LIMIT))
        self.assertTrue(self.grant(fund, acct(99), ip4(99), now=MIDNIGHT).ok)

    def test_a_released_grant_stops_counting(self):
        fund = self.fund()
        res = self.grant(fund, acct(1), ip4(1))
        self.assertTrue(fund.release(res.id, "faucet empty"))
        again = self.grant(fund, acct(1), ip4(1), now=T0 + 60)
        self.assertTrue(again.ok)
        self.assertNotEqual(again.id, res.id)

    def test_reserved_held_and_unconfirmed_grants_keep_counting(self):
        fund = self.fund()
        a = self.grant(fund, acct(1), ip4(1))
        b = self.grant(fund, acct(2), ip4(2))
        fund.hold(b.id, "unknown")
        c = self.grant(fund, acct(3), ip4(3))
        fund.mark_sent(c.id, "cd" * 32)
        fund.mark_unconfirmed(c.id)
        statuses = {p["id"]: p["status"] for p in self.state()["payouts"]}
        self.assertEqual(statuses, {a.id: pd.RESERVED, b.id: pd.HELD, c.id: pd.UNCONFIRMED})
        for i in (1, 2, 3):
            self.assertEqual(self.grant(fund, acct(i), ip4(50 + i), now=T0 + 10).body["code"], pd.ALREADY_GRANTED)
            self.assertEqual(self.grant(fund, acct(10 + i), ip4(i), now=T0 + 10).body["code"], pd.IP_LIMIT)

    def test_state_keeps_no_client_address(self):
        fund = self.fund()
        self.grant(fund, acct(1), ip4(77))
        self.grant(fund, acct(2), ip6(3, 3))
        with open(self.path, encoding="utf-8") as f:
            text = f.read()
        for addr in (ip4(77), ip6(3, 3), str(ipaddress.IPv6Network((int(ipaddress.IPv6Address(ip6(3, 0))), 64)))):
            self.assertNotIn(addr, text)

    def test_the_rule_check_alone_holds_the_default_limits(self):
        cfg = pd.DevFundConfig()
        day = pd.utc_day(T0)
        payouts = [{"route": "developers", "account": acct(i), "address": f"k{i}", "day": day,
                    "status": pd.SENT, "at": T0} for i in range(24)]
        self.assertIsNone(pd.check_developer_grant(cfg, payouts, acct(500), "new", T0))
        payouts.append(dict(payouts[0], account=acct(24), address="k24"))
        self.assertEqual(pd.check_developer_grant(cfg, payouts, acct(500), "new", T0)[0], pd.DAILY_LIMIT)
        self.assertEqual(pd.check_developer_grant(cfg, payouts, acct(500), "k3", T0)[0], pd.IP_LIMIT)
        self.assertEqual(pd.check_developer_grant(cfg, payouts, acct(3), "new", T0)[0], pd.ALREADY_GRANTED)


# ── Holder proof top-up ─────────────────────────────────────────────────────


class TestTopup(StateDirCase):
    def setUp(self):
        super().setUp()
        key, self.key_account = KEY_VECTORS[0]
        # As the Pioneers grant keeps them: new accounts by initial key, the others by ID.
        self.pioneers = [
            {"account": key, "address": "a", "at": T0 - 10 * DAY},
            {"account": acct(1), "address": "b", "at": T0 - 9 * DAY},
            {"account": "garbage", "address": "c", "at": T0},
            "not a record",
        ]

    def test_only_accounts_the_pioneers_grant_funded(self):
        fund = self.fund()
        res = self.topup(fund, acct(2), self.pioneers)
        self.assertEqual((res.status, res.body["code"]), (403, pd.NOT_A_PIONEER))
        self.assertEqual(self.topup(fund, acct(2), []).body["code"], pd.NOT_A_PIONEER)
        ok = self.topup(fund, acct(1), self.pioneers)
        self.assertTrue(ok.ok)
        self.assertEqual((ok.account, ok.amount), (acct(1), 20_000_000))

    def test_an_account_paid_through_its_initial_key_is_found_by_its_id(self):
        res = self.topup(self.fund(), self.key_account, self.pioneers)
        self.assertTrue(res.ok)
        self.assertEqual(res.account, self.key_account)

    def test_a_top_up_asked_by_initial_key_counts_for_the_account(self):
        fund = self.fund()
        key = KEY_VECTORS[0][0]
        res = self.topup(fund, key, self.pioneers)
        self.assertEqual((res.ok, res.account, res.initial_key), (True, self.key_account, key))
        self.assertEqual(self.topup(fund, self.key_account, self.pioneers, now=T0 + HOUR).body["code"], pd.TOO_SOON)
        self.assertEqual(self.topup(fund, KEY_VECTORS[1][0], self.pioneers).body["code"], pd.NOT_A_PIONEER)

    def test_once_per_24_hours_exactly(self):
        fund = self.fund()
        self.assertTrue(self.topup(fund, acct(1), self.pioneers, now=T0).ok)
        res = self.topup(fund, acct(1), self.pioneers, now=T0 + DAY - 1)
        self.assertEqual((res.status, res.body["code"]), (429, pd.TOO_SOON))
        self.assertIn("2026-12-27 12:00 UTC", res.body["error"])
        self.assertTrue(self.topup(fund, acct(1), self.pioneers, now=T0 + DAY).ok)

    def test_the_24_hours_run_across_utc_midnight(self):
        fund = self.fund()
        self.assertTrue(self.topup(fund, acct(1), self.pioneers, now=MIDNIGHT - HOUR).ok)
        self.assertEqual(self.topup(fund, acct(1), self.pioneers, now=MIDNIGHT + HOUR).body["code"], pd.TOO_SOON)

    def test_three_per_rolling_30_days(self):
        fund = self.fund()
        for when in (T0, T0 + 10 * DAY, T0 + 20 * DAY):
            self.assertTrue(self.topup(fund, acct(1), self.pioneers, now=when).ok)
        res = self.topup(fund, acct(1), self.pioneers, now=T0 + 25 * DAY)
        self.assertEqual((res.status, res.body["code"]), (429, pd.WINDOW_LIMIT))
        self.assertEqual(res.body["retry_after"], pd.utc_text(T0 + 30 * DAY))
        self.assertIn("3 top-ups in the last 30 days", res.body["error"])
        self.assertEqual(self.topup(fund, acct(1), self.pioneers, now=T0 + 30 * DAY - 1).body["code"],
                         pd.WINDOW_LIMIT)
        # Exactly 30 days after the first, it rolls out of the window.
        self.assertTrue(self.topup(fund, acct(1), self.pioneers, now=T0 + 30 * DAY).ok)
        # The window rolls on: three inside again until the second is 30 days old.
        res = self.topup(fund, acct(1), self.pioneers, now=T0 + 40 * DAY - 1)
        self.assertEqual(res.body["code"], pd.WINDOW_LIMIT)
        self.assertEqual(res.body["retry_after"], pd.utc_text(T0 + 40 * DAY))
        self.assertTrue(self.topup(fund, acct(1), self.pioneers, now=T0 + 40 * DAY).ok)

    def test_daily_total_and_utc_midnight(self):
        cfg = pd.DevFundConfig(topups_per_day=3)
        fund = self.fund(cfg)
        pioneers = [{"account": acct(i)} for i in range(10)]
        start = MIDNIGHT - DAY
        for i in range(3):
            self.assertTrue(self.topup(fund, acct(i), pioneers, now=start + i).ok)
        res = self.topup(fund, acct(3), pioneers, now=MIDNIGHT - 1)
        self.assertEqual((res.status, res.body["code"]), (429, pd.DAILY_LIMIT))
        self.assertTrue(self.topup(fund, acct(3), pioneers, now=MIDNIGHT).ok)

    def test_the_rule_check_alone_holds_the_default_daily_total_of_500(self):
        cfg = pd.DevFundConfig()
        day = pd.utc_day(T0)
        payouts = [{"route": "topup", "account": acct(i), "day": day, "status": pd.SENT, "at": T0 - 60}
                   for i in range(499)]
        self.assertIsNone(pd.check_topup(cfg, payouts, acct(900), True, T0))
        payouts.append(dict(payouts[0], account=acct(499)))
        self.assertEqual(pd.check_topup(cfg, payouts, acct(900), True, T0)[0], pd.DAILY_LIMIT)
        payouts[-1]["status"] = pd.RELEASED
        self.assertIsNone(pd.check_topup(cfg, payouts, acct(900), True, T0))

    def test_closed_with_the_pioneers_faucet(self):
        fund = self.fund(pioneers_open=False)
        res = self.topup(fund, acct(1), self.pioneers)
        self.assertEqual((res.status, res.body["code"]), (404, pd.CLOSED))
        self.assertEqual(fund.info(pd.ROUTE_TOPUP)[0], 404)
        self.assertTrue(self.grant(fund, acct(1), ip4(1)).ok)


# ── Pause ───────────────────────────────────────────────────────────────────


class TestPause(StateDirCase):
    def touch(self, name):
        with open(os.path.join(self.dir, name), "w", encoding="utf-8"):
            pass

    def test_environment_pauses_one_route(self):
        os.environ["FAUCET_DEVELOPERS_PAUSED"] = "1"
        fund = self.fund()
        res = self.grant(fund, acct(1), ip4(1))
        self.assertEqual((res.status, res.body["code"]), (503, pd.PAUSED))
        self.assertTrue(self.topup(fund, acct(1), [{"account": acct(1)}]).ok)
        self.assertTrue(fund.info(pd.ROUTE_DEVELOPERS)[1]["paused"])
        self.assertFalse(fund.info(pd.ROUTE_TOPUP)[1]["paused"])

    def test_flag_files_pause_while_the_faucet_runs(self):
        fund = self.fund()
        self.touch("faucet-topup.paused")
        self.assertEqual(self.topup(fund, acct(1), [{"account": acct(1)}]).body["code"], pd.PAUSED)
        self.assertTrue(self.grant(fund, acct(1), ip4(1)).ok)
        os.remove(os.path.join(self.dir, "faucet-topup.paused"))
        self.assertTrue(self.topup(fund, acct(1), [{"account": acct(1)}]).ok)

    def test_one_flag_file_pauses_both(self):
        fund = self.fund()
        self.touch("faucet-devfund.paused")
        self.assertEqual(self.grant(fund, acct(1), ip4(1)).body["code"], pd.PAUSED)
        self.assertEqual(self.topup(fund, acct(1), [{"account": acct(1)}]).body["code"], pd.PAUSED)
        self.assertFalse(os.path.exists(self.path), "a paused route writes nothing")

    def test_pause_comes_before_reading_the_request(self):
        self.touch("faucet-developers.paused")
        res = self.fund().reserve(pd.ROUTE_DEVELOPERS, b"\xff garbage", None)
        self.assertEqual(res.body["code"], pd.PAUSED)

    def test_pause_folder_can_be_set(self):
        other = tempfile.mkdtemp(dir=self.dir)
        fund = self.fund(pause_dir=other)
        self.touch("faucet-developers.paused")  # in the state folder: not looked at
        self.assertTrue(self.grant(fund, acct(1), ip4(1)).ok)
        with open(os.path.join(other, "faucet-developers.paused"), "w", encoding="utf-8"):
            pass
        self.assertEqual(self.grant(fund, acct(2), ip4(2)).body["code"], pd.PAUSED)


class TestBadSettings(StateDirCase):
    def test_a_bad_setting_pauses_only_its_route(self):
        lines = []
        fund = pd.DevFund.from_env(self.path, environ={"FAUCET_DEV_GRANT_AMOUNT": "40M"}, log=lines.append)
        self.assertEqual(len(lines), 1)
        self.assertIn("FAUCET_DEV_GRANT_AMOUNT", lines[0])
        self.assertIn(pd.ROUTE_DEVELOPERS, lines[0])
        res = self.grant(fund, acct(1), ip4(1))
        self.assertEqual((res.status, res.body["code"]), (503, pd.PAUSED))
        self.assertTrue(fund.info(pd.ROUTE_DEVELOPERS)[1]["paused"])
        self.assertFalse(fund.info(pd.ROUTE_TOPUP)[1]["paused"])
        self.assertTrue(self.topup(fund, acct(1), [{"account": acct(1)}]).ok)

    def test_a_bad_top_up_setting_leaves_the_developer_route_running(self):
        lines = []
        env = {"FAUCET_TOPUP_WINDOW_SECONDS": "soon", "FAUCET_TOPUPS_PER_DAY": "-5", "FAUCET_DEV_GRANTS_PER_DAY": "30"}
        fund = pd.DevFund.from_env(self.path, environ=env, log=lines.append)
        self.assertEqual(len(lines), 2)
        self.assertTrue(all(pd.ROUTE_TOPUP in line for line in lines))
        self.assertEqual(self.topup(fund, acct(1), [{"account": acct(1)}]).body["code"], pd.PAUSED)
        self.assertTrue(fund.info(pd.ROUTE_TOPUP)[1]["paused"])
        self.assertTrue(self.grant(fund, acct(1), ip4(1)).ok)
        self.assertEqual(fund.info(pd.ROUTE_DEVELOPERS)[1]["per_day"], "30")

    def test_good_settings_log_nothing_and_set_the_pause_folder(self):
        lines = []
        other = tempfile.mkdtemp(dir=self.dir)
        fund = pd.DevFund.from_env(self.path, environ={"FAUCET_DEVFUND_PAUSE_DIR": other,
                                                       "FAUCET_DEV_GRANT_AMOUNT": "45_000_000"}, log=lines.append)
        self.assertEqual((lines, fund.cfg.dev_grant_amount, fund.pause_dir), ([], 45_000_000, other))
        self.assertFalse(fund.paused(pd.ROUTE_DEVELOPERS) or fund.paused(pd.ROUTE_TOPUP))


# ── Send outcomes and reservations ──────────────────────────────────────────


class TestSendOutcomes(StateDirCase):
    def test_classifier(self):
        cases = {
            ("Error: this account is new on LEZ; pay it through its initial key",): "new_account",
            ("Error: Can not pay for operation",): "not_sent",
            ("Error: Failed to build transaction: bad input",): "not_sent",
            ("Error: Failed to sign transaction: x",): "not_sent",
            ("Error: Sequencer client error: request timed out",): "unknown",
            ("Error: Failed to get data from sequencer",): "unknown",
            ("Error: Failed to build transaction", "Caused by: connection refused"): "unknown",
            ("Error: something new",): "unknown",
            (): "unknown",
        }
        for lines, want in cases.items():
            self.assertEqual(pd.classify_failed_send(lines), want, lines)

    def test_check_decides_like_reserve_and_records_nothing(self):
        fund = self.fund()
        dry = fund.check(pd.ROUTE_DEVELOPERS, body(acct(1)), ip4(1), now=T0)
        self.assertTrue(dry.ok)
        self.assertEqual((dry.id, dry.amount), ("", 40_000_000))
        self.assertFalse(os.path.exists(self.path))
        self.assertTrue(self.grant(fund, acct(1), ip4(1)).ok)
        self.assertEqual(fund.check(pd.ROUTE_DEVELOPERS, body(acct(1)), ip4(2), now=T0).body["code"],
                         pd.ALREADY_GRANTED)
        self.assertEqual(fund.check(pd.ROUTE_TOPUP, body(acct(1)), ip4(1), pioneers=[], now=T0).body["code"],
                         pd.NOT_A_PIONEER)
        self.assertEqual(len(self.state()["payouts"]), 1)

    def test_reservation_is_on_disk_before_the_send(self):
        fund = self.fund()
        res = self.grant(fund, acct(1), ip4(1))
        # What a fresh process would read right now, before any send starts.
        on_disk = [p for p in self.state()["payouts"] if p["id"] == res.id]
        self.assertEqual([(p["status"], p["account"], p["amount"]) for p in on_disk],
                         [(pd.RESERVED, acct(1), 40_000_000)])
        fund.mark_sent(res.id, "ef" * 32)
        p = self.state()["payouts"][0]
        self.assertEqual((p["status"], p["tx"]), (pd.SENT, "ef" * 32))

    def test_new_account_asked_by_id_is_told_to_send_its_initial_key(self):
        fund = self.fund()
        res = self.grant(fund, acct(1), ip4(1))
        self.assertIsNone(res.initial_key)
        status, reply = fund.send_failed(res.id, ["Error: this account is new on LEZ"])
        self.assertEqual((status, reply["code"]), (400, pd.SEND_INITIAL_KEY))
        self.assertIn("initial key the wallet shows", reply["error"])
        self.assertEqual(self.state()["payouts"][0]["status"], pd.RELEASED)
        self.assertTrue(self.grant(fund, acct(1), ip4(1), now=T0 + 600).ok)

    def test_new_account_asked_by_key_then_by_id(self):
        # The usual first-time developer: the ID send says "new", the faucet pays the key, and
        # the ID form is then refused as the same account.
        key, account = KEY_VECTORS[0]
        fund = self.fund()
        res = self.grant(fund, key, ip4(1))
        self.assertEqual((res.account, res.initial_key, res.amount), (account, key, 40_000_000))
        self.assertEqual(self.state()["payouts"][0]["initial_key"], key)
        self.assertTrue(fund.mark_sent(res.id, "aa" * 32))
        self.assertEqual(self.grant(fund, account, ip4(2), now=T0 + 60).body["code"], pd.ALREADY_GRANTED)

    def test_a_key_send_that_still_says_new_is_not_asked_for_the_key_again(self):
        fund = self.fund()
        res = self.grant(fund, KEY_VECTORS[0][0], ip4(1))
        status, reply = fund.send_failed(res.id, ["Error: this account is new on LEZ"])
        self.assertEqual((status, reply["code"]), (422, pd.SEND_FAILED))
        self.assertEqual(self.state()["payouts"][0]["status"], pd.RELEASED)

    def test_a_send_stopped_before_the_chain_is_released(self):
        fund = self.fund()
        res = self.grant(fund, acct(1), ip4(1))
        status, reply = fund.send_failed(res.id, ["Error: Can not pay for operation\n"])
        self.assertEqual((status, reply["code"]), (422, pd.SEND_FAILED))
        p = self.state()["payouts"][0]
        self.assertEqual((p["status"], p["note"]), (pd.RELEASED, "Error: Can not pay for operation"))

    def test_an_unknown_outcome_keeps_the_reservation(self):
        fund = self.fund()
        res = self.grant(fund, acct(1), ip4(1))
        status, reply = fund.send_failed(res.id, ["Error: Sequencer client error: timed out"])
        self.assertEqual((status, reply["code"]), (502, pd.SEND_HELD))
        self.assertEqual(self.state()["payouts"][0]["status"], pd.HELD)
        # A restarted faucet still refuses: nobody is paid twice.
        fund2 = self.fund()
        self.assertEqual(self.grant(fund2, acct(1), ip4(2), now=T0 + DAY).body["code"], pd.ALREADY_GRANTED)
        self.assertEqual([p["id"] for p in fund2.open_payouts()], [res.id])

    def test_a_crash_between_reserve_and_send_keeps_the_reservation(self):
        res = self.grant(self.fund(), acct(1), ip4(1))
        fund2 = self.fund()  # the faucet came back without marking it
        self.assertEqual(self.grant(fund2, acct(1), ip4(2), now=T0 + 5).body["code"], pd.ALREADY_GRANTED)
        self.assertEqual(fund2.open_payouts()[0]["status"], pd.RESERVED)
        self.assertEqual(fund2.open_payouts()[0]["id"], res.id)

    def test_a_topup_that_never_shows_up_still_counts(self):
        fund = self.fund()
        pioneers = [{"account": acct(1)}]
        res = self.topup(fund, acct(1), pioneers)
        fund.mark_sent(res.id, "aa" * 32)
        self.assertTrue(fund.mark_unconfirmed(res.id))
        self.assertEqual(self.topup(fund, acct(1), pioneers, now=T0 + HOUR).body["code"], pd.TOO_SOON)

    def test_status_changes_only_go_forward(self):
        fund = self.fund()
        res = self.grant(fund, acct(1), ip4(1))
        self.assertFalse(fund.mark_unconfirmed(res.id))  # never sent
        self.assertTrue(fund.mark_sent(res.id, "aa" * 32))
        self.assertFalse(fund.release(res.id, "no"))  # sent: confirm decides
        self.assertFalse(fund.hold(res.id, "no"))
        self.assertTrue(fund.mark_unconfirmed(res.id))
        self.assertTrue(fund.release(res.id, "operator checked: never in a block"))
        self.assertFalse(fund.mark_unconfirmed(res.id))
        self.assertFalse(fund.release("nope", "x"))

    def test_a_hash_wins_over_a_release(self):
        fund = self.fund()
        res = self.grant(fund, acct(1), ip4(1))
        self.assertTrue(fund.release(res.id, "released too early"))
        self.assertTrue(fund.mark_sent(res.id, "aa" * 32))
        self.assertEqual(self.state()["payouts"][0]["status"], pd.SENT)
        self.assertEqual(self.grant(fund, acct(1), ip4(2), now=T0 + 60).body["code"], pd.ALREADY_GRANTED)

    def test_a_young_reservation_is_not_released_by_age_guard(self):
        fund = self.fund()
        res = self.grant(fund, acct(1), ip4(1), now=T0)
        self.assertFalse(fund.release(res.id, "x", now=T0 + 60, min_reserved_age=1800))
        self.assertTrue(fund.release(res.id, "x", now=T0 + 1800, min_reserved_age=1800))


# ── State file ──────────────────────────────────────────────────────────────


class TestState(StateDirCase):
    def test_an_unreadable_state_file_refuses_and_is_left_alone(self):
        for junk in ("{not json", "[]", '{"version": 1, "payouts": "x", "address_salt": "s"}',
                     '{"version": 2, "payouts": [], "address_salt": "s"}',
                     '{"version": 1, "payouts": [{"route": "developers"}], "address_salt": "s"}'):
            with open(self.path, "w", encoding="utf-8") as f:
                f.write(junk)
            fund = self.fund()
            res = self.grant(fund, acct(1), ip4(1))
            self.assertEqual((res.status, res.body["code"]), (503, pd.STATE_UNREADABLE), junk)
            self.assertIsNone(fund.info(pd.ROUTE_DEVELOPERS)[1]["left_today"])
            with open(self.path, encoding="utf-8") as f:
                self.assertEqual(f.read(), junk)

    def test_writes_leave_no_temporary_files(self):
        fund = self.fund()
        for i in range(30):
            res = self.grant(fund, acct(i), ip4(i), now=T0 + i)
            fund.mark_sent(res.id, "%064x" % i)
        leftovers = [n for n in os.listdir(self.dir) if n.endswith(".tmp")]
        self.assertEqual(leftovers, [])
        self.assertEqual(len(self.state()["payouts"]), 25)

    def test_old_records_are_pruned_but_grants_are_kept(self):
        fund = self.fund()
        pioneers = [{"account": acct(1)}]
        g = self.grant(fund, acct(1), ip4(1))
        fund.mark_sent(g.id, "aa" * 32)
        r = self.grant(fund, acct(2), ip4(2))
        fund.release(r.id, "faucet empty")
        t = self.topup(fund, acct(1), pioneers)
        fund.mark_sent(t.id, "bb" * 32)
        later = T0 + 40 * DAY
        self.assertTrue(self.topup(fund, acct(1), pioneers, now=later).ok)
        kinds = sorted((p["route"], p["status"], p["at"] == later) for p in self.state()["payouts"])
        self.assertEqual(kinds, [("developers", pd.SENT, False), ("topup", pd.RESERVED, True)])
        self.assertEqual(self.grant(fund, acct(1), ip4(9), now=later).body["code"], pd.ALREADY_GRANTED)


# ── Concurrency ─────────────────────────────────────────────────────────────


class TestConcurrency(StateDirCase):
    def race(self, calls):
        barrier = threading.Barrier(len(calls))
        results = [None] * len(calls)

        def run(i, call):
            barrier.wait()
            results[i] = call()

        threads = [threading.Thread(target=run, args=(i, c)) for i, c in enumerate(calls)]
        for t in threads:
            t.start()
        for t in threads:
            t.join(30)
        return results

    def test_two_threads_asking_for_one_account_get_one_grant(self):
        fund = self.fund()
        results = self.race([lambda: self.grant(fund, acct(1), ip4(1)),
                             lambda: self.grant(fund, acct(1), ip4(2))])
        self.assertEqual(sorted(r.ok for r in results), [False, True])
        self.assertEqual([r.body["code"] for r in results if not r.ok], [pd.ALREADY_GRANTED])
        self.assertEqual(len(self.state()["payouts"]), 1)

    def test_separate_instances_on_one_file_get_one_grant(self):
        # Each instance has its own thread lock, so only the file lock keeps them apart, as it
        # does for two processes.
        funds = [self.fund() for _ in range(12)]
        results = self.race([lambda f=f, i=i: self.grant(f, acct(1), ip4(i)) for i, f in enumerate(funds)])
        self.assertEqual(sum(r.ok for r in results), 1)
        self.assertEqual(len(self.state()["payouts"]), 1)

    def test_a_pioneer_racing_for_top_ups_gets_one(self):
        fund = self.fund()
        pioneers = [{"account": acct(1)}]
        results = self.race([lambda: self.topup(fund, acct(1), pioneers) for _ in range(10)])
        self.assertEqual(sum(r.ok for r in results), 1)
        self.assertEqual({r.body["code"] for r in results if not r.ok}, {pd.TOO_SOON})

    def test_the_daily_total_holds_under_a_rush(self):
        fund = self.fund(pd.DevFundConfig(dev_grants_per_day=5))
        results = self.race([lambda i=i: self.grant(fund, acct(i), ip4(i)) for i in range(20)])
        self.assertEqual(sum(r.ok for r in results), 5)
        self.assertEqual({r.body["code"] for r in results if not r.ok}, {pd.DAILY_LIMIT})


# ── GET replies and the operator commands ───────────────────────────────────


class TestInfo(StateDirCase):
    def test_developers_info(self):
        fund = self.fund()
        status, info = fund.info(pd.ROUTE_DEVELOPERS, now=T0)
        self.assertEqual(status, 200)
        self.assertEqual({k: info[k] for k in ("amount", "per_account", "per_ip_per_day", "per_day", "paused",
                                               "left_today")},
                         {"amount": "40000000", "per_account": "once", "per_ip_per_day": "1", "per_day": "25",
                          "paused": False, "left_today": "25"})
        self.grant(fund, acct(1), ip4(1))
        self.assertEqual(fund.info(pd.ROUTE_DEVELOPERS, now=T0)[1]["left_today"], "24")
        self.assertEqual(fund.info(pd.ROUTE_DEVELOPERS, now=MIDNIGHT)[1]["left_today"], "25")

    def test_topup_info(self):
        status, info = self.fund().info(pd.ROUTE_TOPUP, now=T0)
        self.assertEqual(status, 200)
        self.assertEqual({k: info[k] for k in ("amount", "min_hours_between", "per_window", "window_days",
                                               "per_day", "paused")},
                         {"amount": "20000000", "min_hours_between": "24", "per_window": "3",
                          "window_days": "30", "per_day": "500", "paused": False})

    def test_info_holds_no_account_data(self):
        fund = self.fund()
        self.grant(fund, acct(1), ip4(1))
        self.topup(fund, acct(2), [{"account": acct(2)}])
        for route in pd.ROUTES:
            text = json.dumps(fund.info(route))
            for secret in (acct(1), acct(2), ip4(1), self.state()["address_salt"]):
                self.assertNotIn(secret, text)

    def test_unknown_route(self):
        fund = self.fund()
        self.assertEqual(fund.info("/faucet/other")[0], 404)
        self.assertEqual(fund.reserve("/faucet/other", body(acct(1)), ip4(1)).status, 404)


class TestOperatorCommands(StateDirCase):
    def run_main(self, *argv):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = pd._main([*argv, "--state", self.path])
        return code, out.getvalue(), err.getvalue()

    def test_held_lists_open_payouts_and_release_frees_one(self):
        fund = self.fund()
        held = self.grant(fund, acct(1), ip4(1))
        fund.send_failed(held.id, ["Error: Sequencer client error: timed out"])
        sent = self.grant(fund, acct(2), ip4(2))
        fund.mark_sent(sent.id, "aa" * 32)
        code, out, _ = self.run_main("held")
        self.assertEqual(code, 0)
        self.assertIn(held.id, out)
        self.assertNotIn(sent.id, out)
        self.assertEqual(self.run_main("release", held.id)[0], 0)
        self.assertEqual(self.run_main("release", held.id)[0], 1)
        self.assertEqual(self.run_main("release", sent.id)[0], 1)
        self.assertTrue(self.grant(fund, acct(1), ip4(3), now=T0 + 60).ok)

    def test_release_leaves_a_payout_that_may_still_be_sending(self):
        fund = self.fund()
        young = fund.reserve(pd.ROUTE_DEVELOPERS, body(acct(1)), ip4(1))  # reserved just now
        code, _, err = self.run_main("release", young.id)
        self.assertEqual(code, 1)
        self.assertIn("may still be sending", err)
        self.assertEqual(self.state()["payouts"][0]["status"], pd.RESERVED)
        old = fund.reserve(pd.ROUTE_DEVELOPERS, body(acct(2)), ip4(2),
                           now=fund.clock() - pd.OPERATOR_MIN_RESERVED_AGE - 1)
        self.assertEqual(self.run_main("release", old.id)[0], 0)


if __name__ == "__main__":
    unittest.main()
