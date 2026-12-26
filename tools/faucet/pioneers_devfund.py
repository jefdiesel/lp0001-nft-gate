# SPDX-License-Identifier: MIT OR Apache-2.0
"""Testnet faucet rules for LP-0001 developer funding.

Two routes, each with a GET that gives its amounts, limits and whether it is paused:

  POST /faucet/developers      {"account": "<public account id or initial key>"}   developer launch grant
  POST /faucet/pioneers/topup  {"account": "<public account id or initial key>"}   holder proof top-up

"account" is the base58 public account ID or the account's 66-hex initial key (as the wallet
shows it). Every record and limit is kept by the account ID, so one account can't be paid twice
under its two forms. A brand-new account can only be paid through its initial key.

Developer launch grant: DEFAULT_DEV_GRANT_AMOUNT once per public account ever, at most
DEFAULT_DEV_GRANTS_PER_IP_PER_DAY per client address per UTC day and DEFAULT_DEV_GRANTS_PER_DAY
in total per UTC day.

Holder proof top-up: DEFAULT_TOPUP_AMOUNT, only to public accounts the Logos Pioneers grant
already funded; per account at most once per DEFAULT_TOPUP_MIN_GAP_SECONDS and
DEFAULT_TOPUPS_PER_WINDOW times per DEFAULT_TOPUP_WINDOW_SECONDS (rolling), and at most
DEFAULT_TOPUPS_PER_DAY in total per UTC day.

Every amount and limit is a named constant that an environment variable can override (see
DevFundConfig.ENV). A bad value never stops the faucet: DevFund.from_env logs one line and pauses
only the route the setting belongs to. The payout amount always comes from these rules, never
from the request.

Pure stdlib. The checks do no network I/O: the faucet server passes in the request body, the
client address and the Pioneers grant records it already keeps, and it does the send itself.
This module keeps its own JSON state file, written atomically under a lock that also holds
across processes. A payout is recorded as reserved before the send, marked sent once the send
has a transaction hash, and released only when the send certainly failed before it reached the
chain. A payout whose outcome is unknown keeps its reservation, so no one is paid twice.

Operator commands (state file defaults to faucet-devfund-state.json in the current folder; run
them with the faucet's FAUCET_* settings):
  python3 pioneers_devfund.py held [--state FILE]
  python3 pioneers_devfund.py release ID [--state FILE] [--reason TEXT]
"""

from __future__ import annotations

import argparse
import contextlib
import datetime as _dt
import hashlib
import hmac
import ipaddress
import json
import math
import os
import re
import secrets
import sys
import tempfile
import threading
import time
from dataclasses import dataclass
from typing import Any, Callable, Dict, Iterable, Iterator, List, Optional, Tuple

try:  # Unix: the state lock also holds across processes (the faucet and the operator commands).
    import fcntl
except ImportError:  # pragma: no cover - the faucet runs on Unix
    fcntl = None  # type: ignore[assignment]

# ── Routes, amounts and limits ──────────────────────────────────────────────

ROUTE_DEVELOPERS = "/faucet/developers"
ROUTE_TOPUP = "/faucet/pioneers/topup"
ROUTES = (ROUTE_DEVELOPERS, ROUTE_TOPUP)
_ROUTE_KIND = {ROUTE_DEVELOPERS: "developers", ROUTE_TOPUP: "topup"}

DAY_SECONDS = 86_400

DEFAULT_DEV_GRANT_AMOUNT = 40_000_000
DEFAULT_DEV_GRANTS_PER_IP_PER_DAY = 1
DEFAULT_DEV_GRANTS_PER_DAY = 25
DEFAULT_TOPUP_AMOUNT = 20_000_000
DEFAULT_TOPUP_MIN_GAP_SECONDS = DAY_SECONDS
DEFAULT_TOPUP_WINDOW_SECONDS = 30 * DAY_SECONDS
DEFAULT_TOPUPS_PER_WINDOW = 3
DEFAULT_TOPUPS_PER_DAY = 500
# IPv6 clients are counted by network: one home or server usually holds a whole /64.
DEFAULT_IPV6_PREFIX = 64

MAX_BODY_BYTES = 4096
MAX_ACCOUNT_CHARS = 128
MAX_ADDRESS_CHARS = 128

STATE_FILE_NAME = "faucet-devfund-state.json"
STATE_VERSION = 1
# Pause flag files, looked for in the pause folder (by default the state file's folder).
PAUSE_FILES = {
    "developers": ("faucet-developers.paused", "faucet-devfund.paused"),
    "topup": ("faucet-topup.paused", "faucet-devfund.paused"),
}
PAUSE_ENV = {"developers": "FAUCET_DEVELOPERS_PAUSED", "topup": "FAUCET_TOPUP_PAUSED"}
_TRUE_WORDS = ("1", "true", "yes", "on")

# The operator commands leave a just-reserved payout alone this long: its send may still run.
OPERATOR_MIN_RESERVED_AGE = 30 * 60

# Payout statuses. Every status but "released" counts toward the limits.
RESERVED = "reserved"  # recorded; the send is starting
SENT = "sent"  # the send has a transaction hash
UNCONFIRMED = "unconfirmed"  # had a hash, but was never seen arriving or in a block
HELD = "held"  # no hash, and the send may still have reached the chain
RELEASED = "released"  # certainly never reached the chain; no longer counts
STATUSES = (RESERVED, SENT, UNCONFIRMED, HELD, RELEASED)
OPEN_STATUSES = (RESERVED, UNCONFIRMED, HELD)

# ── Refusal codes ───────────────────────────────────────────────────────────

NOT_FOUND = "NOT_FOUND"
CLOSED = "CLOSED"
PAUSED = "PAUSED"
BAD_REQUEST = "BAD_REQUEST"
BAD_ACCOUNT = "BAD_ACCOUNT"
ALREADY_GRANTED = "ALREADY_GRANTED"
IP_LIMIT = "IP_LIMIT"
DAILY_LIMIT = "DAILY_LIMIT"
NOT_A_PIONEER = "NOT_A_PIONEER"
TOO_SOON = "TOO_SOON"
WINDOW_LIMIT = "WINDOW_LIMIT"
STATE_UNREADABLE = "STATE_UNREADABLE"
# Refusals the faucet server gives around the send.
BUSY = "BUSY"
CHAIN_UNREACHABLE = "CHAIN_UNREACHABLE"
FAUCET_EMPTY = "FAUCET_EMPTY"
SEND_INITIAL_KEY = "SEND_INITIAL_KEY"
SEND_FAILED = "SEND_FAILED"
SEND_HELD = "SEND_HELD"

HTTP_STATUS = {
    NOT_FOUND: 404,
    CLOSED: 404,
    PAUSED: 503,
    BAD_REQUEST: 400,
    BAD_ACCOUNT: 400,
    ALREADY_GRANTED: 409,
    IP_LIMIT: 429,
    DAILY_LIMIT: 429,
    NOT_A_PIONEER: 403,
    TOO_SOON: 429,
    WINDOW_LIMIT: 429,
    STATE_UNREADABLE: 503,
    BUSY: 503,
    CHAIN_UNREACHABLE: 502,
    FAUCET_EMPTY: 503,
    SEND_INITIAL_KEY: 400,
    SEND_FAILED: 422,
    SEND_HELD: 502,
}

WORDS = {
    NOT_FOUND: "not found",
    CLOSED: "the Logos Pioneers faucet is closed",
    PAUSED: "This route is paused for now. Try again later.",
    BAD_REQUEST: 'Send a JSON object: {"account": "<public account id>"}.',
    BAD_ACCOUNT: (
        "Send a public account ID (base58, with or without Public/ in front) or the account's "
        "initial key (66 characters starting 00, as the wallet shows it)."
    ),
    ALREADY_GRANTED: "This account already had its developer grant.",
    IP_LIMIT: "This address had its developer grant today. Try again tomorrow (UTC).",
    DAILY_LIMIT: "Today's payouts on this route are all given out. Try again tomorrow (UTC).",
    TOO_SOON: "This account had a top-up too recently. Try again later.",
    WINDOW_LIMIT: "This account had all its top-ups for now. Try again later.",
    NOT_A_PIONEER: (
        "Top-ups are only for public accounts the Logos Pioneers grant funded. "
        "Get the Logos Pioneers grant first."
    ),
    STATE_UNREADABLE: (
        "The faucet cannot read its records for this route, so it is not paying for now. "
        "Try again later."
    ),
    BUSY: "the faucet is busy sending; try again in a minute",
    CHAIN_UNREACHABLE: "cannot reach the chain; try again shortly",
    FAUCET_EMPTY: "the faucet is empty until its next refill",
    SEND_INITIAL_KEY: (
        "This account is new on LEZ, so the faucet can only pay it through its initial key. "
        "Send the initial key the wallet shows for this account (66 characters starting 00) "
        "instead of its ID."
    ),
    SEND_FAILED: "the transfer could not be sent; try again shortly",
    SEND_HELD: (
        "The faucet could not tell whether the transfer went out, so it is holding this payout: "
        "nothing more will be sent for it. If it has not arrived within an hour, ask the faucet "
        "operator to check it."
    ),
}


def refusal(code: str, error: Optional[str] = None, **extra: Any) -> Tuple[int, Dict[str, Any]]:
    """An HTTP status and a JSON body: {"error": <plain words>, "code": <stable code>, ...}."""
    body: Dict[str, Any] = {"error": error if error is not None else WORDS[code], "code": code}
    if code == BUSY:
        body["busy"] = True
    body.update(extra)
    return HTTP_STATUS[code], body


# ── Base58 and account IDs ──────────────────────────────────────────────────

B58_ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
_B58_INDEX = {ch: i for i, ch in enumerate(B58_ALPHABET)}
_HEX66 = re.compile(r"[0-9a-fA-F]{66}")

# LEZ 0.4.0 and 0.4.1 (lee/state_machine/core/src/account.rs): a public account's ID from its
# initial key, a 33-byte SigningKeyState = key type byte (0 = Schnorr) + 32-byte key commitment:
#   sha256(ACCOUNT_ID_PUBLIC_PREFIX + sha256(ACCOUNT_ID_SCHNORR_PREFIX + key_commitment)).
ACCOUNT_ID_PUBLIC_PREFIX = b"/LEE/v0.3/AccountId/Public/".ljust(32, b"\x00")
ACCOUNT_ID_SCHNORR_PREFIX = b"/LEE/v0.3/AccountId/Public/Schn/"
KEY_TYPE_SCHNORR = 0


def b58encode(data: bytes) -> str:
    """Bitcoin/LEZ base58 of raw bytes."""
    zeros = len(data) - len(data.lstrip(b"\x00"))
    n = int.from_bytes(data, "big")
    chars: List[str] = []
    while n > 0:
        n, rem = divmod(n, 58)
        chars.append(B58_ALPHABET[rem])
    return "1" * zeros + "".join(reversed(chars))


def b58decode(text: str) -> bytes:
    """Raw bytes of Bitcoin/LEZ base58 text; ValueError on any other character."""
    if not text:
        raise ValueError("empty base58 text")
    n = 0
    for ch in text:
        val = _B58_INDEX.get(ch)
        if val is None:
            raise ValueError("not base58")
        n = n * 58 + val
    zeros = len(text) - len(text.lstrip("1"))
    raw = n.to_bytes((n.bit_length() + 7) // 8, "big") if n else b""
    return b"\x00" * zeros + raw


def account_id_for_initial_key(initial_key: str) -> str:
    """The base58 public account ID of a 66-hex initial key (Schnorr keys only)."""
    if not isinstance(initial_key, str) or not _HEX66.fullmatch(initial_key.strip()):
        raise ValueError("an initial key is 66 hex characters")
    raw = bytes.fromhex(initial_key.strip())
    if raw[0] != KEY_TYPE_SCHNORR:
        raise ValueError("unsupported key type")
    key_hash = hashlib.sha256(ACCOUNT_ID_SCHNORR_PREFIX + raw[1:]).digest()
    return b58encode(hashlib.sha256(ACCOUNT_ID_PUBLIC_PREFIX + key_hash).digest())


def parse_public_account(raw: Any) -> Tuple[Optional[str], str]:
    """(canonical base58 account ID, "") for a public account ID, else (None, plain words)."""
    if not isinstance(raw, str):
        return None, "Send the account ID as a string."
    if len(raw) > MAX_ACCOUNT_CHARS:
        return None, WORDS[BAD_ACCOUNT]
    text = raw.strip()
    if text.startswith("Private/"):
        return None, (
            "That is a private account. This faucet pays public accounts only: send the "
            "account's public ID."
        )
    if text.startswith("Public/"):
        text = text[len("Public/"):]
    if _HEX66.fullmatch(text):
        return None, (
            "That looks like an initial key. Send the public account ID (base58) instead."
        )
    if not text or not text.isascii() or len(text) > 44:
        return None, WORDS[BAD_ACCOUNT]
    try:
        account = b58decode(text)
    except ValueError:
        return None, WORDS[BAD_ACCOUNT]
    if len(account) != 32 or account == bytes(32):
        return None, WORDS[BAD_ACCOUNT]
    return b58encode(account), ""


def parse_account(raw: Any) -> Tuple[Optional[str], Optional[str], str]:
    """(account ID, initial key or None, "") for a public account ID or a 66-hex initial key,
    else (None, None, plain words). The ID is canonical base58; for a key it is the ID the key
    gives (account_id_for_initial_key), and the key comes back in lower case."""
    if isinstance(raw, str) and len(raw) <= MAX_ACCOUNT_CHARS:
        text = raw.strip()
        if text.startswith("Public/"):
            text = text[len("Public/"):]
        if _HEX66.fullmatch(text):
            key = text.lower()
            try:
                return account_id_for_initial_key(key), key, ""
            except ValueError:
                return None, None, "That initial key is not a kind this faucet can pay: it must start with 00."
    account, words = parse_public_account(raw)
    return account, None, words


def pioneer_record_account(record: Any) -> Optional[str]:
    """The canonical account ID a Pioneers grant record names, or None if it names none.

    The Pioneers grant pays a new account through its initial key, so most records hold one;
    others hold the base58 ID. Records that cannot be read are skipped."""
    if not isinstance(record, dict):
        return None
    text = record.get("account")
    if not isinstance(text, str):
        return None
    text = text.strip()
    if text.startswith("Public/"):
        text = text[len("Public/"):]
    try:
        if _HEX66.fullmatch(text):
            return account_id_for_initial_key(text)
        account, _ = parse_public_account(text)
        return account
    except ValueError:
        return None


def pioneer_funded(account: str, pioneer_records: Iterable[Any]) -> bool:
    """True iff one of the Pioneers grant records names `account` (canonical base58)."""
    if not isinstance(pioneer_records, (list, tuple)):
        return False
    return any(pioneer_record_account(r) == account for r in pioneer_records)


# ── Client address ──────────────────────────────────────────────────────────


def address_bucket(address: Any, ipv6_prefix: int = DEFAULT_IPV6_PREFIX) -> str:
    """The bucket a client address counts in: an IPv4 address, an IPv6 network of
    `ipv6_prefix` bits, or (for anything that is not an IP address) the text itself."""
    text = address.strip()[:MAX_ADDRESS_CHARS] if isinstance(address, str) else ""
    try:
        ip = ipaddress.ip_address(text)
    except ValueError:
        return "text:" + text.lower()
    if isinstance(ip, ipaddress.IPv6Address):
        if ip.ipv4_mapped is not None:
            return "v4:" + str(ip.ipv4_mapped)
        shift = 128 - ipv6_prefix
        net = ipaddress.IPv6Network(((int(ip) >> shift) << shift, ipv6_prefix))
        return "v6:" + str(net)
    return "v4:" + str(ip)


# ── Time ────────────────────────────────────────────────────────────────────


def utc_day(now: float) -> str:
    return _dt.datetime.fromtimestamp(now, _dt.timezone.utc).strftime("%Y-%m-%d")


def utc_text(when: float) -> str:
    """`when` as "YYYY-MM-DD HH:MM UTC", rounded up to the minute (a retry time, never early)."""
    whole = math.ceil(when / 60) * 60
    return _dt.datetime.fromtimestamp(whole, _dt.timezone.utc).strftime("%Y-%m-%d %H:%M UTC")


def _hours(seconds: int) -> str:
    return f"{seconds / 3600:g}"


def _days(seconds: int) -> str:
    return f"{seconds / DAY_SECONDS:g}"


# ── Configuration ───────────────────────────────────────────────────────────


@dataclass(frozen=True)
class DevFundConfig:
    dev_grant_amount: int = DEFAULT_DEV_GRANT_AMOUNT
    dev_grants_per_ip_per_day: int = DEFAULT_DEV_GRANTS_PER_IP_PER_DAY
    dev_grants_per_day: int = DEFAULT_DEV_GRANTS_PER_DAY
    topup_amount: int = DEFAULT_TOPUP_AMOUNT
    topup_min_gap_seconds: int = DEFAULT_TOPUP_MIN_GAP_SECONDS
    topup_window_seconds: int = DEFAULT_TOPUP_WINDOW_SECONDS
    topups_per_window: int = DEFAULT_TOPUPS_PER_WINDOW
    topups_per_day: int = DEFAULT_TOPUPS_PER_DAY
    ipv6_prefix: int = DEFAULT_IPV6_PREFIX

    def __post_init__(self) -> None:
        for name in self.ENV:
            problem = _setting_problem(name, getattr(self, name))
            if problem:
                raise ValueError(f"{name} {problem}")

    ENV = {
        "dev_grant_amount": "FAUCET_DEV_GRANT_AMOUNT",
        "dev_grants_per_ip_per_day": "FAUCET_DEV_GRANTS_PER_IP_PER_DAY",
        "dev_grants_per_day": "FAUCET_DEV_GRANTS_PER_DAY",
        "topup_amount": "FAUCET_TOPUP_AMOUNT",
        "topup_min_gap_seconds": "FAUCET_TOPUP_MIN_GAP_SECONDS",
        "topup_window_seconds": "FAUCET_TOPUP_WINDOW_SECONDS",
        "topups_per_window": "FAUCET_TOPUPS_PER_WINDOW",
        "topups_per_day": "FAUCET_TOPUPS_PER_DAY",
        "ipv6_prefix": "FAUCET_DEVFUND_IPV6_PREFIX",
    }

    @classmethod
    def load_env(cls, environ: Optional[Dict[str, str]] = None) -> Tuple["DevFundConfig", Dict[str, List[str]]]:
        """(config, problems by route kind). Each value in DevFundConfig.ENV overrides its default;
        a bad one keeps the default and is reported under the route it belongs to."""
        env = os.environ if environ is None else environ
        values: Dict[str, int] = {}
        problems: Dict[str, List[str]] = {}
        for field_name, var in cls.ENV.items():
            raw = env.get(var)
            if raw is None or not str(raw).strip():
                continue
            try:
                value = int(str(raw).strip().replace("_", ""), 10)
                problem = _setting_problem(field_name, value)
            except ValueError:
                problem = "must be a whole number"
            if problem:
                problems.setdefault(SETTING_ROUTE[field_name], []).append(f"{var}={raw!r} {problem}")
            else:
                values[field_name] = value
        return cls(**values), problems

    @classmethod
    def from_env(cls, environ: Optional[Dict[str, str]] = None) -> "DevFundConfig":
        """Like load_env, but any bad value raises ValueError naming the variable."""
        cfg, problems = cls.load_env(environ)
        if problems:
            raise ValueError("; ".join(item for items in problems.values() for item in items))
        return cfg


# The route each setting belongs to: a bad value pauses only that route.
SETTING_ROUTE = {
    "dev_grant_amount": "developers",
    "dev_grants_per_ip_per_day": "developers",
    "dev_grants_per_day": "developers",
    "ipv6_prefix": "developers",
    "topup_amount": "topup",
    "topup_min_gap_seconds": "topup",
    "topup_window_seconds": "topup",
    "topups_per_window": "topup",
    "topups_per_day": "topup",
}
_ABOVE_ZERO = ("dev_grant_amount", "topup_amount", "topup_min_gap_seconds", "topup_window_seconds")


def _setting_problem(name: str, value: Any) -> str:
    """"" if `value` is allowed for setting `name`, else what is wrong with it."""
    if not isinstance(value, int) or isinstance(value, bool):
        return "must be a whole number"
    if name == "ipv6_prefix":
        return "" if 1 <= value <= 128 else "must be between 1 and 128"
    if name in _ABOVE_ZERO:
        return "" if value > 0 else "must be a whole number above 0"
    return "" if value >= 0 else "must be a whole number, 0 or more"


# ── Request parsing ─────────────────────────────────────────────────────────


def read_body(headers: Any, rfile: Any) -> bytes:
    """Reads at most MAX_BODY_BYTES + 1 bytes of a request body (parse_body refuses more).
    A missing, unreadable or negative Content-Length reads nothing."""
    try:
        length = int(str(headers.get("Content-Length", "0")).strip())
    except (TypeError, ValueError):
        length = 0
    length = max(0, min(length, MAX_BODY_BYTES + 1))
    return rfile.read(length) if length else b""


def _no_duplicate_keys(pairs: List[Tuple[str, Any]]) -> Dict[str, Any]:
    out: Dict[str, Any] = {}
    for key, value in pairs:
        if key in out:
            raise ValueError("duplicate key")
        out[key] = value
    return out


def parse_body(body: Any) -> Tuple[Optional[Dict[str, Any]], str]:
    """({"account": ...}, "") for a JSON object with an account, else (None, plain words).
    Other fields are ignored: the amount always comes from the rules."""
    if not isinstance(body, (bytes, bytearray)):
        return None, WORDS[BAD_REQUEST]
    if len(body) > MAX_BODY_BYTES:
        return None, f"The request is too big: at most {MAX_BODY_BYTES} bytes."
    try:
        payload = json.loads(bytes(body).decode("utf-8"), object_pairs_hook=_no_duplicate_keys)
    except (ValueError, RecursionError, TypeError):
        return None, WORDS[BAD_REQUEST]
    if not isinstance(payload, dict) or "account" not in payload:
        return None, WORDS[BAD_REQUEST]
    return payload, ""


# ── Rules (pure: no I/O) ────────────────────────────────────────────────────


def _counted(payouts: Iterable[Dict[str, Any]], kind: str) -> List[Dict[str, Any]]:
    return [p for p in payouts if p.get("route") == kind and p.get("status") != RELEASED]


def check_developer_grant(
    cfg: DevFundConfig,
    payouts: List[Dict[str, Any]],
    account: str,
    address_key: str,
    now: float,
) -> Optional[Tuple[str, str, Dict[str, Any]]]:
    """None if the developer grant may be paid, else (code, plain words, extra fields)."""
    grants = _counted(payouts, "developers")
    if any(p.get("account") == account for p in grants):
        return ALREADY_GRANTED, WORDS[ALREADY_GRANTED], {}
    day = utc_day(now)
    today = [p for p in grants if p.get("day") == day]
    if sum(1 for p in today if p.get("address") == address_key) >= cfg.dev_grants_per_ip_per_day:
        n = cfg.dev_grants_per_ip_per_day
        words = (
            "One developer grant per address a day" if n == 1 else f"{n} developer grants per address a day"
        )
        return IP_LIMIT, f"{words}, and this address had it today. Try again tomorrow (UTC).", {}
    if len(today) >= cfg.dev_grants_per_day:
        return DAILY_LIMIT, "Today's developer grants are all given out. Try again tomorrow (UTC).", {}
    return None


def check_topup(
    cfg: DevFundConfig,
    payouts: List[Dict[str, Any]],
    account: str,
    funded_by_pioneers: bool,
    now: float,
) -> Optional[Tuple[str, str, Dict[str, Any]]]:
    """None if the holder top-up may be paid, else (code, plain words, extra fields)."""
    if not funded_by_pioneers:
        return NOT_A_PIONEER, WORDS[NOT_A_PIONEER], {}
    topups = _counted(payouts, "topup")
    mine = sorted(float(p["at"]) for p in topups if p.get("account") == account)
    if mine and now - mine[-1] < cfg.topup_min_gap_seconds:
        after = mine[-1] + cfg.topup_min_gap_seconds
        return TOO_SOON, (
            f"This account had a top-up less than {_hours(cfg.topup_min_gap_seconds)} hours ago. "
            f"Try again after {utc_text(after)}."
        ), {"retry_after": utc_text(after)}
    in_window = [at for at in mine if now - at < cfg.topup_window_seconds]
    if len(in_window) >= cfg.topups_per_window:
        if cfg.topups_per_window == 0:
            return WINDOW_LIMIT, "Top-ups are switched off for now.", {}
        after = in_window[len(in_window) - cfg.topups_per_window] + cfg.topup_window_seconds
        return WINDOW_LIMIT, (
            f"This account had {cfg.topups_per_window} top-ups in the last "
            f"{_days(cfg.topup_window_seconds)} days. Try again after {utc_text(after)}."
        ), {"retry_after": utc_text(after)}
    day = utc_day(now)
    if sum(1 for p in topups if p.get("day") == day) >= cfg.topups_per_day:
        return DAILY_LIMIT, "Today's top-ups are all given out. Try again tomorrow (UTC).", {}
    return None


# Send outcomes. The wallet prints the transaction hash only after the transaction was handed to
# the sequencer, so a send without a hash may still have reached the chain. Only these messages
# show the send stopped before it was handed over; anything else keeps the reservation.
NEW_ACCOUNT_MARKERS = ("account is new on lez",)
NOT_SENT_MARKERS = (
    "can not pay for operation",
    "failed to build transaction",
    "failed to sign transaction",
    "accounts key not found",
    "dry run: the transaction was simulated and not sent",
    "private accounts are not allowed in public transactions",
)
MAYBE_SENT_MARKERS = (
    "sequencer",
    "timed out",
    "timeout",
    "connection",
    "error sending request",
    "broken pipe",
)


def classify_failed_send(output_lines: Iterable[Any]) -> str:
    """For a send that printed no transaction hash: "new_account" or "not_sent" when its
    output shows it certainly stopped before the chain, else "unknown"."""
    text = "\n".join(str(line) for line in output_lines).lower()
    if any(m in text for m in NEW_ACCOUNT_MARKERS):
        return "new_account"
    if any(m in text for m in MAYBE_SENT_MARKERS):
        return "unknown"
    if any(m in text for m in NOT_SENT_MARKERS):
        return "not_sent"
    return "unknown"


def _first_error_line(output_lines: Iterable[Any]) -> str:
    lines = [str(line).strip() for line in output_lines]
    found = next((line for line in lines if line.lower().startswith("error")), "")
    return (found or next((line for line in reversed(lines) if line), ""))[:200]


# ── State and the faucet-facing API ─────────────────────────────────────────


class StateUnreadable(Exception):
    """The state file exists but cannot be read; the routes refuse until it is fixed."""


@dataclass(frozen=True)
class Reservation:
    ok: bool
    status: int
    body: Dict[str, Any]
    id: str = ""
    route: str = ""
    account: str = ""
    amount: int = 0
    # Set when the request gave the account's initial key: a new account is paid through it.
    initial_key: Optional[str] = None

    def granted(self, tx: str) -> Dict[str, Any]:
        """The reply for a payout that went out."""
        return {"account": self.account, "amount": str(self.amount), "tx": tx}


def _refused(code: str, error: Optional[str] = None, **extra: Any) -> Reservation:
    status, body = refusal(code, error, **extra)
    return Reservation(False, status, body)


def _valid_payout(p: Any) -> bool:
    return (
        isinstance(p, dict)
        and p.get("route") in ("developers", "topup")
        and isinstance(p.get("id"), str)
        and isinstance(p.get("account"), str)
        and isinstance(p.get("amount"), int)
        and isinstance(p.get("at"), (int, float))
        and isinstance(p.get("day"), str)
        and p.get("status") in STATUSES
    )


class DevFund:
    """The two routes' rules over one state file. Thread-safe; with fcntl also process-safe.

    The faucet server may call check() first to answer refusals without waiting, then calls
    reserve() before it sends, then mark_sent() with the hash, or
    release() / send_failed() when there is none, and mark_unconfirmed() when a sent payout
    never shows up. Each call reads the state file afresh, so operator changes take effect."""

    def __init__(
        self,
        cfg: DevFundConfig,
        state_path: str,
        *,
        pioneers_open: bool = True,
        pause_dir: Optional[str] = None,
        clock: Callable[[], float] = time.time,
        config_problems: Optional[Dict[str, List[str]]] = None,
    ) -> None:
        if not state_path:
            raise ValueError("a state file path is needed")
        self.cfg = cfg
        # Routes with a bad setting stay paused (see from_env).
        self.config_problems = {k: list(v) for k, v in (config_problems or {}).items() if v}
        self.path = os.path.abspath(state_path)
        self.pioneers_open = pioneers_open
        self.pause_dir = os.path.abspath(pause_dir) if pause_dir else os.path.dirname(self.path)
        self.clock = clock
        self._thread_lock = threading.Lock()

    @classmethod
    def from_env(
        cls,
        state_path: str,
        *,
        pioneers_open: bool = True,
        environ: Optional[Dict[str, str]] = None,
        log: Optional[Callable[[str], None]] = None,
    ) -> "DevFund":
        """For the faucet server: settings from the environment (DevFundConfig.ENV, plus
        FAUCET_DEVFUND_PAUSE_DIR). A bad setting never stops the faucet: it logs one line and
        pauses only the route it belongs to, whose GET then says paused."""
        env = os.environ if environ is None else environ
        cfg, problems = DevFundConfig.load_env(env)
        say = log or (lambda line: print(line, flush=True))
        for kind, items in problems.items():
            route = ROUTE_DEVELOPERS if kind == "developers" else ROUTE_TOPUP
            for item in items:
                say(f"devfund: {item}; {route} is paused until it is fixed")
        return cls(
            cfg,
            state_path,
            pioneers_open=pioneers_open,
            pause_dir=env.get("FAUCET_DEVFUND_PAUSE_DIR") or None,
            config_problems=problems,
        )

    # Locking and the file ────────────────────────────────────────────────

    @contextlib.contextmanager
    def _locked(self) -> Iterator[None]:
        with self._thread_lock:
            if fcntl is None:
                yield
                return
            os.makedirs(os.path.dirname(self.path), exist_ok=True)
            fd = os.open(self.path + ".lock", os.O_RDWR | os.O_CREAT, 0o600)
            try:
                fcntl.flock(fd, fcntl.LOCK_EX)
                yield
            finally:
                fcntl.flock(fd, fcntl.LOCK_UN)
                os.close(fd)

    def _load(self) -> Dict[str, Any]:
        if not os.path.exists(self.path):
            return {"version": STATE_VERSION, "address_salt": secrets.token_hex(16), "payouts": []}
        try:
            with open(self.path, "r", encoding="utf-8") as f:
                state = json.load(f)
        except (OSError, ValueError, RecursionError) as exc:
            raise StateUnreadable(str(exc)) from exc
        if (
            not isinstance(state, dict)
            or state.get("version") != STATE_VERSION
            or not isinstance(state.get("address_salt"), str)
            or not state["address_salt"]
            or not isinstance(state.get("payouts"), list)
            or not all(_valid_payout(p) for p in state["payouts"])
        ):
            raise StateUnreadable("unexpected state layout")
        return state

    def _save(self, state: Dict[str, Any], now: float) -> None:
        self._prune(state, now)
        parent = os.path.dirname(self.path)
        os.makedirs(parent, exist_ok=True)
        fd, tmp = tempfile.mkstemp(prefix=".devfund-state-", suffix=".tmp", dir=parent)
        try:
            with os.fdopen(fd, "w", encoding="utf-8") as f:
                json.dump(state, f, indent=1, sort_keys=True)
                f.flush()
                os.fsync(f.fileno())
            os.replace(tmp, self.path)
        except BaseException:
            with contextlib.suppress(OSError):
                os.unlink(tmp)
            raise

    def _prune(self, state: Dict[str, Any], now: float) -> None:
        """Drops records no rule can need again: released ones after two days, and top-ups
        that went out longer ago than the window (plus two days). Open ones stay."""
        keep_topups_after = now - self.cfg.topup_window_seconds - 2 * DAY_SECONDS
        kept = []
        for p in state["payouts"]:
            if p["status"] == RELEASED and now - p["at"] > 2 * DAY_SECONDS:
                continue
            if p["route"] == "topup" and p["status"] == SENT and p["at"] < keep_topups_after:
                continue
            kept.append(p)
        state["payouts"] = kept

    def _update(self, payout_id: str, now: Optional[float], change: Callable[[Dict[str, Any]], bool]) -> bool:
        when = self.clock() if now is None else now
        with self._locked():
            state = self._load()
            for p in state["payouts"]:
                if p["id"] == payout_id:
                    if not change(p):
                        return False
                    p["updated_at"] = when
                    self._save(state, when)
                    return True
        return False

    # Pause ─────────────────────────────────────────────────────────────────

    def pause_files(self, route: str) -> List[str]:
        kind = _ROUTE_KIND[route]
        return [os.path.join(self.pause_dir, name) for name in PAUSE_FILES[kind]]

    def paused(self, route: str) -> bool:
        kind = _ROUTE_KIND[route]
        if self.config_problems.get(kind):
            return True
        if os.environ.get(PAUSE_ENV[kind], "").strip().lower() in _TRUE_WORDS:
            return True
        return any(os.path.exists(path) for path in self.pause_files(route))

    # Routes ────────────────────────────────────────────────────────────────

    def info(self, route: str, *, now: Optional[float] = None) -> Tuple[int, Dict[str, Any]]:
        """The GET reply: amounts, limits, whether the route is paused, and how many payouts
        are left today. No account data."""
        kind = _ROUTE_KIND.get(route)
        if kind is None:
            return refusal(NOT_FOUND)
        if kind == "topup" and not self.pioneers_open:
            return refusal(CLOSED)
        when = self.clock() if now is None else now
        cfg = self.cfg
        if kind == "developers":
            body: Dict[str, Any] = {
                "amount": str(cfg.dev_grant_amount),
                "per_account": "once",
                "per_ip_per_day": str(cfg.dev_grants_per_ip_per_day),
                "per_day": str(cfg.dev_grants_per_day),
            }
            cap = cfg.dev_grants_per_day
        else:
            body = {
                "amount": str(cfg.topup_amount),
                "for": "public accounts the Logos Pioneers grant funded",
                "min_hours_between": _hours(cfg.topup_min_gap_seconds),
                "per_window": str(cfg.topups_per_window),
                "window_days": _days(cfg.topup_window_seconds),
                "per_day": str(cfg.topups_per_day),
            }
            cap = cfg.topups_per_day
        body["paused"] = self.paused(route)
        body["day"] = utc_day(when) + " (UTC)"
        body["send"] = '{"account": "<public account id>"}'
        try:
            with self._locked():
                state = self._load()
            used = sum(1 for p in _counted(state["payouts"], kind) if p["day"] == utc_day(when))
            body["left_today"] = str(max(0, cap - used))
        except StateUnreadable:
            body["left_today"] = None
        return 200, body

    def reserve(
        self,
        route: str,
        body: Any,
        address: Any,
        *,
        pioneers: Any = (),
        now: Optional[float] = None,
    ) -> Reservation:
        """Checks a POST and, if it may be paid, records the payout as reserved before
        returning. `body` is the raw request body, `address` the client address the faucet
        derives for its other routes, `pioneers` the Pioneers grant records it keeps."""
        return self._decide(route, body, address, pioneers, now, record=True)

    def check(
        self,
        route: str,
        body: Any,
        address: Any,
        *,
        pioneers: Any = (),
        now: Optional[float] = None,
    ) -> Reservation:
        """The same decision as reserve(), recording nothing: lets the faucet answer a refusal
        at once instead of waiting for its send lock. Only reserve() may lead to a send."""
        return self._decide(route, body, address, pioneers, now, record=False)

    def _decide(
        self, route: str, body: Any, address: Any, pioneers: Any, now: Optional[float], *, record: bool
    ) -> Reservation:
        kind = _ROUTE_KIND.get(route)
        if kind is None:
            return _refused(NOT_FOUND)
        if kind == "topup" and not self.pioneers_open:
            return _refused(CLOSED)
        if self.paused(route):
            what = "The developer grant" if kind == "developers" else "The holder top-up"
            return _refused(PAUSED, f"{what} is paused for now. Try again later.")
        payload, problem = parse_body(body)
        if payload is None:
            return _refused(BAD_REQUEST, problem)
        account, initial_key, problem = parse_account(payload.get("account"))
        if account is None:
            return _refused(BAD_ACCOUNT, problem)
        funded = kind == "topup" and pioneer_funded(account, pioneers)

        when = self.clock() if now is None else now
        cfg = self.cfg
        with self._locked():
            try:
                state = self._load()
            except StateUnreadable:
                return _refused(STATE_UNREADABLE)
            payouts = state["payouts"]
            payout: Dict[str, Any] = {
                "id": secrets.token_hex(8),
                "route": kind,
                "account": account,
                "at": when,
                "day": utc_day(when),
                "status": RESERVED,
                "tx": None,
                "initial_key": initial_key,
            }
            if kind == "developers":
                key = self._address_key(state["address_salt"], payout["day"], address)
                found = check_developer_grant(cfg, payouts, account, key, when)
                payout["amount"] = cfg.dev_grant_amount
                payout["address"] = key
            else:
                found = check_topup(cfg, payouts, account, funded, when)
                payout["amount"] = cfg.topup_amount
            if found is not None:
                code, words, extra = found
                return _refused(code, words, **extra)
            if not record:
                return Reservation(
                    True, 200, {}, route=route, account=account, amount=payout["amount"], initial_key=initial_key
                )
            payouts.append(payout)
            self._save(state, when)
        return Reservation(
            True, 200, {}, id=payout["id"], route=route, account=account, amount=payout["amount"],
            initial_key=initial_key,
        )

    def _address_key(self, salt: str, day: str, address: Any) -> str:
        """The client address as stored: a keyed hash of its bucket and the UTC day, so the
        state file holds no addresses and a day's keys do not link to another day's."""
        bucket = address_bucket(address, self.cfg.ipv6_prefix)
        mac = hmac.new(salt.encode(), f"{day}|{bucket}".encode(), hashlib.sha256)
        return mac.hexdigest()[:32]

    # After the send ────────────────────────────────────────────────────────

    def mark_sent(self, payout_id: str, tx: str, *, now: Optional[float] = None) -> bool:
        """The send printed a transaction hash. A hash always wins: even a payout released in
        the meantime counts again."""

        def change(p: Dict[str, Any]) -> bool:
            if p["status"] not in (RESERVED, HELD, RELEASED):
                return False
            p["status"], p["tx"] = SENT, str(tx)
            return True

        return self._update(payout_id, now, change)

    def mark_unconfirmed(self, payout_id: str, *, now: Optional[float] = None) -> bool:
        """A sent payout that was never seen arriving or in a block. It still counts."""

        def change(p: Dict[str, Any]) -> bool:
            if p["status"] != SENT:
                return False
            p["status"], p["note"] = UNCONFIRMED, "not seen arriving or in a block"
            return True

        return self._update(payout_id, now, change)

    def release(
        self, payout_id: str, reason: str, *, now: Optional[float] = None, min_reserved_age: float = 0
    ) -> bool:
        """Only for a payout whose send certainly never reached the chain: it stops counting,
        so the account may ask again. A `reserved` payout younger than `min_reserved_age`
        seconds is left alone (its send may still be running)."""
        when = self.clock() if now is None else now

        def change(p: Dict[str, Any]) -> bool:
            if p["status"] not in OPEN_STATUSES:
                return False
            if p["status"] == RESERVED and when - p["at"] < min_reserved_age:
                return False
            p["status"], p["note"] = RELEASED, str(reason)[:200]
            return True

        return self._update(payout_id, when, change)

    def hold(self, payout_id: str, reason: str, *, now: Optional[float] = None) -> bool:
        """A send whose outcome is unknown: the reservation stays and keeps counting."""

        def change(p: Dict[str, Any]) -> bool:
            if p["status"] != RESERVED:
                return False
            p["status"], p["note"] = HELD, str(reason)[:200]
            return True

        return self._update(payout_id, now, change)

    def send_failed(
        self, payout_id: str, output_lines: Iterable[Any], *, now: Optional[float] = None
    ) -> Tuple[int, Dict[str, Any]]:
        """For a send that printed no transaction hash: releases the payout when the output
        shows it stopped before the chain, else holds it. Returns the reply to give."""
        lines = list(output_lines)
        outcome = classify_failed_send(lines)
        reason = _first_error_line(lines) or "no transaction hash"
        if outcome == "new_account":
            # The faucet sends to the initial key when the request gave one, so this only ends
            # here for a request that gave the ID alone.
            had_key = self._payout_field(payout_id, "initial_key")
            self.release(payout_id, "account is new on LEZ", now=now)
            return refusal(SEND_FAILED) if had_key else refusal(SEND_INITIAL_KEY)
        if outcome == "not_sent":
            self.release(payout_id, reason, now=now)
            return refusal(SEND_FAILED)
        self.hold(payout_id, reason, now=now)
        return refusal(SEND_HELD)

    def _payout_field(self, payout_id: str, name: str) -> Any:
        with self._locked():
            state = self._load()
        return next((p.get(name) for p in state["payouts"] if p["id"] == payout_id), None)

    # Operator ──────────────────────────────────────────────────────────────

    def open_payouts(self) -> List[Dict[str, Any]]:
        """Payouts still reserved, held or unconfirmed, oldest first (for the operator)."""
        with self._locked():
            state = self._load()
        return sorted((p for p in state["payouts"] if p["status"] in OPEN_STATUSES), key=lambda p: p["at"])


def _main(argv: Optional[List[str]] = None) -> int:
    parser = argparse.ArgumentParser(description="Operator commands for the developer funding routes.")
    state = argparse.ArgumentParser(add_help=False)
    state.add_argument("--state", default=STATE_FILE_NAME, help="the state file")
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("held", parents=[state], help="list payouts that are reserved, held or unconfirmed")
    rel = sub.add_parser("release", parents=[state], help="release a payout whose send never reached the chain")
    rel.add_argument("id")
    rel.add_argument("--reason", default="released by the operator")
    args = parser.parse_args(argv)
    # The same FAUCET_* settings as the faucet, so pruning keeps what the faucet's rules need.
    fund = DevFund.from_env(args.state, log=lambda line: print(line, file=sys.stderr))
    if args.command == "held":
        for p in fund.open_payouts():
            print(
                f"{p['id']}  {p['route']:<10}  {p['status']:<11}  {utc_text(p['at'])}  "
                f"{p['amount']}  {p['account']}  tx={p.get('tx') or '-'}  {p.get('note', '')}"
            )
        return 0
    if fund.release(args.id, args.reason, min_reserved_age=OPERATOR_MIN_RESERVED_AGE):
        print(f"released {args.id}")
        return 0
    print(
        f"{args.id}: not released: no held, unconfirmed or reserved payout with that id, or it was "
        f"reserved less than {OPERATOR_MIN_RESERVED_AGE // 60} minutes ago and may still be sending",
        file=sys.stderr,
    )
    return 1


if __name__ == "__main__":
    sys.exit(_main())
