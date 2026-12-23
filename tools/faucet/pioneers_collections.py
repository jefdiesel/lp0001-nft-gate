# SPDX-License-Identifier: MIT OR Apache-2.0
"""Pure stdlib faucet rules and chain-state decoders for Logos Pioneers Collections.

Designed to be reused both by `tests/onchain/local_faucet.py` and by the production
faucet server without any network I/O inside the check functions. Pass a `view` callable
that reads an actor's state bytes from LEZ (`view(account_id) -> bytes | None` or
`view(account_id, program_id) -> bytes | None`).
"""

from __future__ import annotations

import datetime as _dt
import hashlib
import inspect
import json
import os
import struct
import tempfile
from dataclasses import dataclass
from typing import Any, Callable, Dict, List, Optional, Tuple

B58_ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
_B58_INDEX = {ch: i for i, ch in enumerate(B58_ALPHABET)}

LEE_PDA_PREFIX = b"/LEE/v0.2/AccountId/PDA/\x00\x00\x00\x00\x00\x00\x00\x00"

DOMAIN_MINT_CONFIG = b"lp0001/pioneers/mint/config/v1:"
DOMAIN_MINT_DEFINITION = b"lp0001/pioneers/mint/definition/v1:"
DOMAIN_MINT_MASTER = b"lp0001/pioneers/mint/master/v1:"

DOMAIN_ROOM_STATE = b"lp0001/pioneers/room/state/v1"
DOMAIN_ROOM_ENTRY = b"lp0001/pioneers/room/entry/v1:"
DOMAIN_ROOM_SLOT = b"lp0001/pioneers/room/slot/v1:"
DOMAIN_ROOM_ACTOR = b"lp0001/pioneers/room/actor/v1:"
DOMAIN_ROOM_USERNAME = b"lp-pioneers/username/v1"

MINT_STATE_VERSION = 1
MARKER_VERSION = 1
MAX_COLLECTION_COPIES = 11_111
MAX_NAME_BYTES = 64
MAX_URI_BYTES = 256

DEFAULT_CREATES_PER_ACCOUNT = 3
DEFAULT_CLAIMS_PER_ACCOUNT_PER_DAY = 20
DEFAULT_PAYOUTS_PER_DAY = 500
DEFAULT_CREATE_AMOUNT = 15_000_000
DEFAULT_CLAIM_AMOUNT = 5_000_000
# A create pays for storing the picture: storing costs about 20 fee units a byte. The payout is
# max(create_amount, create_overhead + create_per_byte * stored_bytes), stored_bytes <= the max.
DEFAULT_CREATE_OVERHEAD = 6_000_000
DEFAULT_CREATE_PER_BYTE = 21
DEFAULT_CREATE_MAX_STORED_BYTES = 1024 * 1024
# One picture per copy (mint v2, app 0.7.0): each picture adds its manifest and piece sends on top
# of its stored bytes. The faucet pays for up to DEFAULT_CREATE_MAX_PAID_PICTURES pictures (the owner,
# 2026-12-21: "faucet covers up to 100 items. more than that the user has to pay"); the creator's
# own account pays for the rest. stored_bytes then covers the paid pictures plus the picture list.
DEFAULT_CREATE_PER_PICTURE = 1_000_000
DEFAULT_CREATE_MAX_PAID_PICTURES = 100
DEFAULT_CREATE_MAX_PICTURE_STORED_BYTES = 256 * 1024
ART_LIST_ALLOWANCE_BYTES = 128 * 1024
MAX_PER_COPY_PICTURES = 1_000


# ── Base58 & PDA derivations ────────────────────────────────────────────────


def b58encode(data: bytes) -> str:
    """Encodes raw bytes into Bitcoin/LEZ base58."""
    if not isinstance(data, (bytes, bytearray)):
        raise TypeError("b58encode expects bytes")
    zeros = 0
    for b in data:
        if b == 0:
            zeros += 1
        else:
            break
    n = int.from_bytes(data, "big")
    chars: List[str] = []
    while n > 0:
        n, rem = divmod(n, 58)
        chars.append(B58_ALPHABET[rem])
    return ("1" * zeros) + "".join(reversed(chars))


def b58decode(text: str) -> bytes:
    """Decodes Bitcoin/LEZ base58 text into raw bytes."""
    if not isinstance(text, str) or not text:
        raise ValueError("empty base58 string")
    zeros = 0
    for ch in text:
        if ch == "1":
            zeros += 1
        else:
            break
    n = 0
    for ch in text:
        val = _B58_INDEX.get(ch)
        if val is None:
            raise ValueError(f"invalid base58 character {ch!r}")
        n = n * 58 + val
    raw = n.to_bytes((n.bit_length() + 7) // 8, "big") if n > 0 else b""
    return (b"\x00" * zeros) + raw


def b58decode32(text: str) -> bytes:
    """Decodes a 32-byte LEZ base58 account or program ID (stripping optional `Public/`)."""
    if not isinstance(text, str):
        raise ValueError("account id must be a string")
    s = text.strip()
    if s.startswith("Public/"):
        s = s[len("Public/") :]
    if not s or len(s) > 44:
        raise ValueError("invalid base58 account id length")
    raw = b58decode(s)
    if len(raw) != 32:
        raise ValueError(f"expected 32-byte account id, got {len(raw)} bytes")
    return raw


def normalize_account_id(text: str) -> str:
    """Validates a 32-byte base58 account ID and returns its canonical base58 representation."""
    return b58encode(b58decode32(text))


def _as_bytes32(val: bytes | str) -> bytes:
    if isinstance(val, (bytes, bytearray)):
        if len(val) != 32:
            raise ValueError(f"expected 32 bytes, got {len(val)}")
        return bytes(val)
    if isinstance(val, str):
        s = val.strip()
        if s.startswith(("0x", "0X")):
            s = s[2:]
        if len(s) == 64:
            try:
                return bytes.fromhex(s)
            except ValueError:
                pass
        return b58decode32(val)
    raise TypeError("expected 32-byte bytes, 64-hex str, or base58 account id")


def _sha256_parts(*parts: bytes) -> bytes:
    h = hashlib.sha256()
    for p in parts:
        h.update(p)
    return h.digest()


def derive_pda_bytes(program: bytes | str, seed: bytes) -> bytes:
    """Computes `AccountId::for_public_pda(program, PdaSeed::new(seed))` as 32 bytes."""
    if len(seed) != 32:
        raise ValueError(f"PDA seed must be 32 bytes, got {len(seed)}")
    return _sha256_parts(LEE_PDA_PREFIX, _as_bytes32(program), seed)


def derive_pda(program: bytes | str, seed: bytes) -> str:
    """Computes `AccountId::for_public_pda(program, PdaSeed::new(seed))` as base58."""
    return b58encode(derive_pda_bytes(program, seed))


def actor_marker_seed(actor: bytes | str) -> bytes:
    return _sha256_parts(DOMAIN_ROOM_ACTOR, _as_bytes32(actor))


def actor_marker_pda(room_program: bytes | str, actor: bytes | str) -> str:
    """Derives `room_core::actor_marker_pda(room_program, actor)` as base58."""
    return derive_pda(room_program, actor_marker_seed(actor))


def room_state_seed() -> bytes:
    return _sha256_parts(DOMAIN_ROOM_STATE)


def room_state_pda(room_program: bytes | str) -> str:
    """Derives `room_core::room_state_pda(room_program)` as base58."""
    return derive_pda(room_program, room_state_seed())


def config_seed(salt: bytes | str, staging: bytes | str) -> bytes:
    return _sha256_parts(DOMAIN_MINT_CONFIG, _as_bytes32(salt), _as_bytes32(staging))


def config_pda(mint_program: bytes | str, salt: bytes | str, staging: bytes | str) -> str:
    """Derives `mint_core::config_pda(mint_program, salt, staging)` as base58."""
    return derive_pda(mint_program, config_seed(salt, staging))


def definition_seed(salt: bytes | str, staging: bytes | str) -> bytes:
    return _sha256_parts(DOMAIN_MINT_DEFINITION, _as_bytes32(salt), _as_bytes32(staging))


def definition_pda(mint_program: bytes | str, salt: bytes | str, staging: bytes | str) -> str:
    """Derives `mint_core::definition_pda(mint_program, salt, staging)` as base58."""
    return derive_pda(mint_program, definition_seed(salt, staging))


def master_seed(salt: bytes | str, staging: bytes | str) -> bytes:
    return _sha256_parts(DOMAIN_MINT_MASTER, _as_bytes32(salt), _as_bytes32(staging))


def master_pda(mint_program: bytes | str, salt: bytes | str, staging: bytes | str) -> str:
    """Derives `mint_core::master_pda(mint_program, salt, staging)` as base58."""
    return derive_pda(mint_program, master_seed(salt, staging))


# ── Borsh decoders ──────────────────────────────────────────────────────────


@dataclass(frozen=True)
class MintState:
    version: int
    salt: bytes
    staging: str
    definition: str
    master: str
    price: int
    treasury: str
    name: str
    uri: str
    supply: int
    minted: int

    @property
    def total_copies(self) -> int:
        return max(0, self.supply - 1)

    @property
    def copies_left(self) -> int:
        return max(0, self.total_copies - self.minted)


@dataclass(frozen=True)
class ActorMarker:
    version: int
    slot: bytes
    block_time_ms: int


def _read_exact(data: bytes, off: int, n: int, label: str) -> Tuple[bytes, int]:
    end = off + n
    if end > len(data):
        raise ValueError(f"truncated {label}")
    return data[off:end], end


def _read_borsh_string(data: bytes, off: int, max_bytes: int, label: str) -> Tuple[str, int]:
    raw_len, off = _read_exact(data, off, 4, f"{label} length")
    (slen,) = struct.unpack("<I", raw_len)
    if slen > max_bytes:
        raise ValueError(f"{label} length {slen} exceeds {max_bytes}")
    raw_s, off = _read_exact(data, off, slen, label)
    try:
        return raw_s.decode("utf-8"), off
    except UnicodeDecodeError as exc:
        raise ValueError(f"{label} is not valid UTF-8") from exc


def decode_mint_state(data: Optional[bytes]) -> Optional[MintState]:
    """Decodes Borsh `mint_core::MintState`. Returns `None` for empty/missing state.

    Raises `ValueError` on malformed bytes, unsupported version, or trailing bytes.
    """
    if not data:
        return None
    if not isinstance(data, (bytes, bytearray)):
        raise ValueError("mint state must be bytes")
    buf = bytes(data)
    off = 0
    ver_b, off = _read_exact(buf, off, 1, "version")
    version = ver_b[0]
    if version != MINT_STATE_VERSION:
        raise ValueError(f"unsupported MintState version {version}")
    salt, off = _read_exact(buf, off, 32, "salt")
    staging_b, off = _read_exact(buf, off, 32, "staging")
    def_b, off = _read_exact(buf, off, 32, "definition")
    master_b, off = _read_exact(buf, off, 32, "master")
    price_b, off = _read_exact(buf, off, 16, "price")
    price = int.from_bytes(price_b, "little")
    treasury_b, off = _read_exact(buf, off, 32, "treasury")
    name, off = _read_borsh_string(buf, off, MAX_NAME_BYTES, "name")
    uri, off = _read_borsh_string(buf, off, MAX_URI_BYTES, "uri")
    supply_b, off = _read_exact(buf, off, 16, "supply")
    supply = int.from_bytes(supply_b, "little")
    minted_b, off = _read_exact(buf, off, 8, "minted")
    (minted,) = struct.unpack("<Q", minted_b)
    if off != len(buf):
        raise ValueError(f"MintState has {len(buf) - off} trailing byte(s)")
    return MintState(
        version=version,
        salt=salt,
        staging=b58encode(staging_b),
        definition=b58encode(def_b),
        master=b58encode(master_b),
        price=price,
        treasury=b58encode(treasury_b),
        name=name,
        uri=uri,
        supply=supply,
        minted=minted,
    )


def decode_actor_marker(data: Optional[bytes]) -> Optional[ActorMarker]:
    """Decodes Borsh `room_core::ActorMarker` (41 bytes). Returns `None` if empty/missing."""
    if not data:
        return None
    buf = bytes(data)
    if len(buf) != 41:
        raise ValueError(f"ActorMarker must be 41 bytes, got {len(buf)}")
    version = buf[0]
    if version != MARKER_VERSION:
        raise ValueError(f"unsupported ActorMarker version {version}")
    slot = buf[1:33]
    (block_time_ms,) = struct.unpack("<Q", buf[33:41])
    return ActorMarker(version=version, slot=slot, block_time_ms=block_time_ms)


# ── View adapter & configuration ────────────────────────────────────────────


def _read_view(view: Callable[..., Optional[bytes]], account_id: str, program_id: str) -> Optional[bytes]:
    """Calls `view(account_id)` (1-arg) or `view(account_id, program_id)` (2-arg)."""
    try:
        sig = inspect.signature(view)
        params = [
            p
            for p in sig.parameters.values()
            if p.kind in (inspect.Parameter.POSITIONAL_ONLY, inspect.Parameter.POSITIONAL_OR_KEYWORD)
        ]
        has_varargs = any(p.kind == inspect.Parameter.VAR_POSITIONAL for p in sig.parameters.values())
        if len(params) >= 2 or has_varargs:
            return view(account_id, program_id)
        return view(account_id)
    except (TypeError, ValueError):
        return view(account_id)


def _today_utc(today: Optional[str] = None) -> str:
    if today:
        return today
    return _dt.datetime.now(_dt.timezone.utc).strftime("%Y-%m-%d")


def _now_iso(now_iso: Optional[str] = None) -> str:
    if now_iso:
        return now_iso
    return _dt.datetime.now(_dt.timezone.utc).replace(microsecond=0).isoformat().replace("+00:00", "Z")


@dataclass(frozen=True)
class CollectionsFaucetConfig:
    room_program: str
    mint_program: str
    pioneers_config: str = ""
    # Mint v2 (copy numbers on chain). Empty: v2 collections are neither listed nor paid for,
    # and one-picture-per-copy creates are refused, exactly as before 0.7.0.
    mint_program_v2: str = ""
    pioneers_collection: str = ""
    create_amount: int = DEFAULT_CREATE_AMOUNT
    claim_amount: int = DEFAULT_CLAIM_AMOUNT
    create_overhead: int = DEFAULT_CREATE_OVERHEAD
    create_per_byte: int = DEFAULT_CREATE_PER_BYTE
    create_max_stored_bytes: int = DEFAULT_CREATE_MAX_STORED_BYTES
    create_per_picture: int = DEFAULT_CREATE_PER_PICTURE
    create_max_paid_pictures: int = DEFAULT_CREATE_MAX_PAID_PICTURES
    create_max_picture_stored_bytes: int = DEFAULT_CREATE_MAX_PICTURE_STORED_BYTES
    creates_per_account: int = DEFAULT_CREATES_PER_ACCOUNT
    claims_per_account_per_day: int = DEFAULT_CLAIMS_PER_ACCOUNT_PER_DAY
    payouts_per_day: int = DEFAULT_PAYOUTS_PER_DAY

    @classmethod
    def from_env(cls) -> "CollectionsFaucetConfig":
        return cls(
            room_program=os.environ.get("FAUCET_ROOM_PROGRAM", "").strip(),
            mint_program=os.environ.get("FAUCET_MINT_PROGRAM", "").strip(),
            pioneers_config=os.environ.get("FAUCET_PIONEERS_CONFIG", "").strip(),
            mint_program_v2=os.environ.get("FAUCET_MINT_PROGRAM_V2", "").strip(),
            pioneers_collection=os.environ.get("FAUCET_PIONEERS_COLLECTION", "").strip(),
            create_amount=int(os.environ.get("FAUCET_CREATE_AMOUNT", str(DEFAULT_CREATE_AMOUNT))),
            claim_amount=int(os.environ.get("FAUCET_CLAIM_AMOUNT", str(DEFAULT_CLAIM_AMOUNT))),
            create_overhead=int(
                os.environ.get("FAUCET_CREATE_OVERHEAD", str(DEFAULT_CREATE_OVERHEAD))
            ),
            create_per_byte=int(
                os.environ.get("FAUCET_CREATE_PER_BYTE", str(DEFAULT_CREATE_PER_BYTE))
            ),
            create_max_stored_bytes=int(
                os.environ.get(
                    "FAUCET_CREATE_MAX_STORED_BYTES", str(DEFAULT_CREATE_MAX_STORED_BYTES)
                )
            ),
            create_per_picture=int(
                os.environ.get("FAUCET_CREATE_PER_PICTURE", str(DEFAULT_CREATE_PER_PICTURE))
            ),
            create_max_paid_pictures=int(
                os.environ.get(
                    "FAUCET_CREATE_MAX_PAID_PICTURES", str(DEFAULT_CREATE_MAX_PAID_PICTURES)
                )
            ),
            create_max_picture_stored_bytes=int(
                os.environ.get(
                    "FAUCET_CREATE_MAX_PICTURE_STORED_BYTES",
                    str(DEFAULT_CREATE_MAX_PICTURE_STORED_BYTES),
                )
            ),
            creates_per_account=int(
                os.environ.get("FAUCET_CREATES_PER_ACCOUNT", str(DEFAULT_CREATES_PER_ACCOUNT))
            ),
            claims_per_account_per_day=int(
                os.environ.get(
                    "FAUCET_CLAIMS_PER_ACCOUNT_PER_DAY",
                    str(DEFAULT_CLAIMS_PER_ACCOUNT_PER_DAY),
                )
            ),
            payouts_per_day=int(
                os.environ.get("FAUCET_PAYOUTS_PER_DAY", str(DEFAULT_PAYOUTS_PER_DAY))
            ),
        )


# ── JSON-file state for limits and listed collections ───────────────────────


class CollectionsFaucetState:
    """Small JSON-file state for listed collections, create caps, claim dedup, and daily limits."""

    def __init__(self, path: Optional[str] = None) -> None:
        self.path = path
        self.collections: List[Dict[str, str]] = []
        self.creates_by_actor: Dict[str, int] = {}
        self.claims_paid: Dict[str, List[str]] = {}
        self.claims_per_day: Dict[str, Dict[str, int]] = {}
        self.payouts_per_day: Dict[str, int] = {}
        if path and os.path.exists(path):
            self._load()

    def _load(self) -> None:
        assert self.path is not None
        with open(self.path, "r", encoding="utf-8") as f:
            raw = json.load(f)
        self.collections = list(raw.get("collections", []))
        self.creates_by_actor = {str(k): int(v) for k, v in raw.get("creates_by_actor", {}).items()}
        self.claims_paid = {
            str(k): [str(x) for x in v] for k, v in raw.get("claims_paid", {}).items()
        }
        self.claims_per_day = {
            str(day): {str(a): int(c) for a, c in m.items()}
            for day, m in raw.get("claims_per_day", {}).items()
        }
        self.payouts_per_day = {str(k): int(v) for k, v in raw.get("payouts_per_day", {}).items()}

    def save(self) -> None:
        if not self.path:
            return
        parent = os.path.dirname(os.path.abspath(self.path))
        os.makedirs(parent, exist_ok=True)
        payload = {
            "collections": self.collections,
            "creates_by_actor": self.creates_by_actor,
            "claims_paid": self.claims_paid,
            "claims_per_day": self.claims_per_day,
            "payouts_per_day": self.payouts_per_day,
        }
        fd, tmp = tempfile.mkstemp(prefix=".col-state-", suffix=".tmp", dir=parent)
        try:
            with os.fdopen(fd, "w", encoding="utf-8") as f:
                json.dump(payload, f, indent=2, sort_keys=True)
                f.flush()
                os.fsync(f.fileno())
            os.replace(tmp, self.path)
        except Exception:
            try:
                os.unlink(tmp)
            except OSError:
                pass
            raise

    def is_listed(self, config_id: str) -> bool:
        return any(item.get("config") == config_id for item in self.collections)

    def has_claimed(self, actor: str, config_id: str) -> bool:
        return config_id in self.claims_paid.get(actor, [])

    def creates_count(self, actor: str) -> int:
        return self.creates_by_actor.get(actor, 0)

    def claims_today(self, actor: str, day: str) -> int:
        return self.claims_per_day.get(day, {}).get(actor, 0)

    def payouts_today(self, day: str) -> int:
        return self.payouts_per_day.get(day, 0)

    def add_collection(self, config_id: str, creator: str, listed_at: Optional[str] = None) -> Dict[str, str]:
        entry = {
            "config": config_id,
            "creator": creator,
            "listed_at": _now_iso(listed_at),
        }
        self.collections.append(entry)
        self.save()
        return entry

    def record_create_payout(self, actor: str, today: Optional[str] = None) -> None:
        day = _today_utc(today)
        self.creates_by_actor[actor] = self.creates_by_actor.get(actor, 0) + 1
        self.payouts_per_day[day] = self.payouts_per_day.get(day, 0) + 1
        self.save()

    def record_claim_payout(self, actor: str, config_id: str, today: Optional[str] = None) -> None:
        day = _today_utc(today)
        paid = self.claims_paid.setdefault(actor, [])
        if config_id not in paid:
            paid.append(config_id)
        day_map = self.claims_per_day.setdefault(day, {})
        day_map[actor] = day_map.get(actor, 0) + 1
        self.payouts_per_day[day] = self.payouts_per_day.get(day, 0) + 1
        self.save()


# ── Pure checks for the four faucet routes ──────────────────────────────────


@dataclass(frozen=True)
class CheckResult:
    ok: bool
    status: int
    body: Dict[str, Any]
    mint_state: Optional[MintState] = None


def has_entered_room(
    room_program: str,
    actor: str,
    view: Callable[..., Optional[bytes]],
) -> bool:
    """Returns True iff `actor_marker_pda(room_program, actor)` holds a valid ActorMarker."""
    marker_addr = actor_marker_pda(room_program, actor)
    raw = _read_view(view, marker_addr, room_program)
    if not raw:
        return False
    try:
        return decode_actor_marker(raw) is not None
    except ValueError:
        return False


def build_collections_listing_response(
    cfg: CollectionsFaucetConfig,
    state: CollectionsFaucetState,
) -> CheckResult:
    """Route 1: `GET {faucetUrl}/collections`."""
    body: Dict[str, Any] = {
        "collections": list(state.collections),
        "create_amount": str(cfg.create_amount),
        "claim_amount": str(cfg.claim_amount),
        "creates_per_account": str(cfg.creates_per_account),
        "create_overhead": str(cfg.create_overhead),
        "create_per_byte": str(cfg.create_per_byte),
        "create_max_stored_bytes": str(cfg.create_max_stored_bytes),
    }
    # One picture per copy is offered only once mint v2 is configured.
    if cfg.mint_program_v2:
        body["create_per_picture"] = str(cfg.create_per_picture)
        body["create_max_paid_pictures"] = str(cfg.create_max_paid_pictures)
        body["create_max_picture_stored_bytes"] = str(cfg.create_max_picture_stored_bytes)
    return CheckResult(ok=True, status=200, body=body)


def mint_programs(cfg: CollectionsFaucetConfig) -> List[str]:
    """The mint programs whose collections this faucet lists and pays claims for."""
    out = [cfg.mint_program] if cfg.mint_program else []
    if cfg.mint_program_v2 and cfg.mint_program_v2 not in out:
        out.append(cfg.mint_program_v2)
    return out


def _read_mint_config(
    cfg: CollectionsFaucetConfig,
    config_id: str,
    view: Callable[..., Optional[bytes]],
) -> Tuple[Optional[str], Optional[bytes]]:
    """(mint program, MintState bytes) of the mint program holding `config_id`: the first whose
    state there derives `config_id` as its config PDA, else the first with any state there."""
    first: Tuple[Optional[str], Optional[bytes]] = (None, None)
    for program in mint_programs(cfg):
        raw = _read_view(view, config_id, program)
        if not raw:
            continue
        if first[0] is None:
            first = (program, raw)
        try:
            ms = decode_mint_state(raw)
        except ValueError:
            continue
        if ms is not None and config_pda(program, ms.salt, ms.staging) == config_id:
            return program, raw
    return first


def create_payout(
    cfg: CollectionsFaucetConfig, stored_raw: Any, pictures_raw: Any = None
) -> Tuple[Optional[int], str]:
    """The create payout for a picture of `stored_raw` bytes (the app sends its stored size; an
    app before 0.6.3 sends none and gets the flat amount). Returns (amount, "") or (None, error).

    With `pictures_raw` (app 0.7.0, one picture per copy), `stored_raw` is the stored size of the
    pictures the faucet pays for (the first `create_max_paid_pictures`) plus the picture list,
    and the payout adds `create_per_picture` for each of those pictures."""
    if pictures_raw is not None and pictures_raw != "":
        return _per_copy_payout(cfg, stored_raw, pictures_raw)
    if stored_raw is None or stored_raw == "":
        return cfg.create_amount, ""
    try:
        stored = int(str(stored_raw).strip())
    except ValueError:
        return None, "Send stored_bytes as a whole number."
    if stored < 0:
        return None, "Send stored_bytes as a whole number."
    if stored > cfg.create_max_stored_bytes:
        return None, (
            f"The faucet pays for pictures up to {cfg.create_max_stored_bytes} bytes stored; "
            f"this one is {stored}."
        )
    return max(cfg.create_amount, cfg.create_overhead + cfg.create_per_byte * stored), ""


def per_copy_payout_cap(cfg: CollectionsFaucetConfig, pictures: int) -> int:
    """The most one per-copy create can get: for min(pictures, create_max_paid_pictures)
    pictures, each priced as a full-size picture (create_per_picture plus
    create_max_picture_stored_bytes stored), plus the overhead and the picture list allowance.

    Trust limit: `pictures` and `stored_bytes` are what the app says. The faucet can't check
    them before it pays (the pictures are stored after the payout), so a dishonest app can get up
    to this cap for a collection it never stores: about 660M with the defaults (100 pictures).
    What bounds it: this cap, creates_per_account (3) and the faucet's daily payout limit."""
    paid = max(0, min(pictures, cfg.create_max_paid_pictures))
    return max(
        cfg.create_amount,
        cfg.create_overhead
        + paid * (cfg.create_per_picture + cfg.create_per_byte * cfg.create_max_picture_stored_bytes)
        + cfg.create_per_byte * ART_LIST_ALLOWANCE_BYTES,
    )


def _per_copy_payout(
    cfg: CollectionsFaucetConfig, stored_raw: Any, pictures_raw: Any
) -> Tuple[Optional[int], str]:
    """Payout for a one-picture-per-copy create; never above per_copy_payout_cap (see there for
    the trust limit on the counts the app sends)."""
    if not cfg.mint_program_v2:
        return None, "This faucet doesn't pay for one picture per copy yet."
    try:
        pictures = int(str(pictures_raw).strip())
        stored = int(str(stored_raw).strip())
    except ValueError:
        return None, "Send pictures and stored_bytes as whole numbers."
    if pictures < 1 or stored < 0:
        return None, "Send pictures and stored_bytes as whole numbers."
    if pictures > MAX_PER_COPY_PICTURES:
        return None, f"One picture per copy works for up to {MAX_PER_COPY_PICTURES} copies."
    paid = min(pictures, cfg.create_max_paid_pictures)
    cap = paid * cfg.create_max_picture_stored_bytes + ART_LIST_ALLOWANCE_BYTES
    if stored > cap:
        return None, (
            f"The faucet pays to store up to {cap} bytes for {paid} pictures and their list; "
            f"this asks for {stored}."
        )
    amount = max(
        cfg.create_amount,
        cfg.create_overhead + cfg.create_per_picture * paid + cfg.create_per_byte * stored,
    )
    return min(amount, per_copy_payout_cap(cfg, pictures)), ""


def check_create(
    actor_raw: Any,
    cfg: CollectionsFaucetConfig,
    state: CollectionsFaucetState,
    view: Callable[..., Optional[bytes]],
    *,
    today: Optional[str] = None,
    stored_raw: Any = None,
    pictures_raw: Any = None,
) -> CheckResult:
    """Route 2 check: `POST {faucetUrl}/create {"actor":"<room account>","stored_bytes":"<n>"}`
    (app 0.7.0 adds `"pictures":"<n>"` for one picture per copy)."""
    try:
        actor = normalize_account_id(str(actor_raw))
    except ValueError:
        return CheckResult(False, 400, {"error": "Send a valid base58 room account."})

    amount, amount_error = create_payout(cfg, stored_raw, pictures_raw)
    if amount is None:
        return CheckResult(False, 400, {"error": amount_error})

    if not cfg.room_program:
        return CheckResult(False, 503, {"error": "Room program is not configured."})

    if not has_entered_room(cfg.room_program, actor, view):
        return CheckResult(False, 403, {"error": "Enter the room first."})

    if state.creates_count(actor) >= cfg.creates_per_account:
        return CheckResult(
            False,
            429,
            {
                "error": f"This account has already used all {cfg.creates_per_account} faucet-paid collection creations."
            },
        )

    day = _today_utc(today)
    if state.payouts_today(day) >= cfg.payouts_per_day:
        return CheckResult(
            False,
            429,
            {"error": "The daily faucet limit has been reached. Try again tomorrow."},
        )

    return CheckResult(
        True,
        200,
        {"account": actor, "amount": str(amount)},
    )


def check_list_collection(
    config_raw: Any,
    cfg: CollectionsFaucetConfig,
    state: CollectionsFaucetState,
    view: Callable[..., Optional[bytes]],
) -> CheckResult:
    """Route 3 check: `POST {faucetUrl}/collections {"config":"<mint config id>"}`."""
    try:
        config_id = normalize_account_id(str(config_raw))
    except ValueError:
        return CheckResult(False, 400, {"error": "Send a valid base58 mint config ID."})

    if not cfg.mint_program or not cfg.room_program:
        return CheckResult(False, 503, {"error": "Mint or room program is not configured."})

    if cfg.pioneers_config and config_id == cfg.pioneers_config:
        return CheckResult(
            False,
            400,
            {"error": "The Logos Pioneers collection cannot be listed here."},
        )

    if state.is_listed(config_id):
        return CheckResult(False, 409, {"error": "This collection is already listed."})

    mint_program, raw = _read_mint_config(cfg, config_id, view)
    if not raw or not mint_program:
        return CheckResult(
            False,
            400,
            {"error": "No collection config was found at that address on chain."},
        )
    try:
        mint_state = decode_mint_state(raw)
    except ValueError:
        return CheckResult(
            False,
            400,
            {"error": "That account is not a valid Logos Pioneers mint config."},
        )
    assert mint_state is not None

    expected_cfg = config_pda(mint_program, mint_state.salt, mint_state.staging)
    expected_def = definition_pda(mint_program, mint_state.salt, mint_state.staging)
    expected_master = master_pda(mint_program, mint_state.salt, mint_state.staging)
    if (
        config_id != expected_cfg
        or mint_state.definition != expected_def
        or mint_state.master != expected_master
    ):
        return CheckResult(
            False,
            400,
            {"error": "That account is not a valid config PDA of the Pioneers mint program."},
        )

    if cfg.pioneers_collection and mint_state.definition == cfg.pioneers_collection:
        return CheckResult(
            False,
            400,
            {"error": "The Logos Pioneers collection cannot be listed here."},
        )

    if mint_state.price != 0:
        return CheckResult(
            False,
            400,
            {"error": "Only free (price 0) collections can be listed here."},
        )

    if mint_state.supply < 2 or mint_state.supply - 1 > MAX_COLLECTION_COPIES:
        return CheckResult(
            False,
            400,
            {"error": f"Collection must have between 1 and {MAX_COLLECTION_COPIES:,} claimable copies."},
        )

    if not mint_state.name.strip():
        return CheckResult(False, 400, {"error": "Collection name cannot be empty."})

    if not has_entered_room(cfg.room_program, mint_state.treasury, view):
        return CheckResult(False, 403, {"error": "Enter the room first."})

    return CheckResult(
        True,
        200,
        {"config": config_id, "listed": True},
        mint_state=mint_state,
    )


def check_claim(
    actor_raw: Any,
    config_raw: Any,
    cfg: CollectionsFaucetConfig,
    state: CollectionsFaucetState,
    view: Callable[..., Optional[bytes]],
    *,
    today: Optional[str] = None,
) -> CheckResult:
    """Route 4 check: `POST {faucetUrl}/claim {"actor":"<room account>","config":"<mint config id>"}`."""
    try:
        actor = normalize_account_id(str(actor_raw))
    except ValueError:
        return CheckResult(False, 400, {"error": "Send a valid base58 room account."})
    try:
        config_id = normalize_account_id(str(config_raw))
    except ValueError:
        return CheckResult(False, 400, {"error": "Send a valid base58 mint config ID."})

    if not cfg.mint_program or not cfg.room_program:
        return CheckResult(False, 503, {"error": "Mint or room program is not configured."})

    if not has_entered_room(cfg.room_program, actor, view):
        return CheckResult(False, 403, {"error": "Enter the room first."})

    if not state.is_listed(config_id):
        return CheckResult(False, 404, {"error": "This collection is not listed."})

    if state.has_claimed(actor, config_id):
        return CheckResult(
            False,
            409,
            {"error": "This account already received claim fees for this collection."},
        )

    _, raw = _read_mint_config(cfg, config_id, view)
    if not raw:
        return CheckResult(False, 404, {"error": "This collection was not found on chain."})
    try:
        mint_state = decode_mint_state(raw)
    except ValueError:
        return CheckResult(False, 400, {"error": "Collection state on chain could not be read."})
    assert mint_state is not None

    if mint_state.supply <= 1 or mint_state.minted >= mint_state.supply - 1:
        return CheckResult(False, 410, {"error": "All copies are taken."})

    day = _today_utc(today)
    if state.claims_today(actor, day) >= cfg.claims_per_account_per_day:
        return CheckResult(
            False,
            429,
            {
                "error": f"Daily claim limit reached ({cfg.claims_per_account_per_day} claims per day). Try again tomorrow."
            },
        )

    if state.payouts_today(day) >= cfg.payouts_per_day:
        return CheckResult(
            False,
            429,
            {"error": "The daily faucet limit has been reached. Try again tomorrow."},
        )

    return CheckResult(
        True,
        200,
        {"account": actor, "amount": str(cfg.claim_amount)},
        mint_state=mint_state,
    )
