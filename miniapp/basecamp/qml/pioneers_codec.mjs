// SPDX-License-Identifier: MIT OR Apache-2.0
// QML-safe wire encoder/decoder and PDA derivations for Logos Pioneers (mint + room programs).
// Pure JavaScript compatible with Qt 6 QML V4:
//   - No BigInt, no TextEncoder/TextDecoder, no WebCrypto
//   - No optional chaining (?.) or nullish coalescing (??)
//   - Matches vectors/pioneers-vectors.json byte for byte.

import {
    LEE_PDA_PREFIX,
    b58decode32,
    b58encode,
    hex,
    readU64le,
    sha256,
    u64le,
    unhex,
    utf8
} from "./verify.mjs"

export var PIONEERS_ART_URI = "cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw"
export var MAX_MESSAGE_BYTES = 140
export var MAX_USERNAME_BYTES = 32
export var DEFAULT_SUPPLY = "11112"
export var DEFAULT_COPIES = "11111"
export var DEFAULT_ROOM_CAP = 1111
export var DEFAULT_FIRST_LINE = 111

export var DOMAIN_MINT_CONFIG = utf8("lp0001/pioneers/mint/config/v1:")
export var DOMAIN_MINT_DEFINITION = utf8("lp0001/pioneers/mint/definition/v1:")
export var DOMAIN_MINT_MASTER = utf8("lp0001/pioneers/mint/master/v1:")
export var DOMAIN_ROOM_STATE = utf8("lp0001/pioneers/room/state/v1")
export var DOMAIN_ROOM_ENTRY = utf8("lp0001/pioneers/room/entry/v1:")
export var DOMAIN_ROOM_SLOT = utf8("lp0001/pioneers/room/slot/v1:")
export var DOMAIN_ROOM_ACTOR = utf8("lp0001/pioneers/room/actor/v1:")
export var DOMAIN_ROOM_USERNAME = utf8("lp-pioneers/username/v1")
export var ROOM_GATED_SELECTOR_NAME = utf8("lp0001-room::Gated")

function asBytes32(val) {
    if (Array.isArray(val) && val.length === 32) return val
    if (typeof val === "string") {
        var s = val.trim()
        if (/^(0x)?[0-9a-fA-F]{64}$/.test(s)) return unhex(s)
        return b58decode32(s)
    }
    throw new Error("expected 32-byte array, 64-hex, or base58 account id")
}

function pdaFor(program, seed) {
    return sha256([LEE_PDA_PREFIX, asBytes32(program), seed])
}

export function u32le(n) {
    var v = n >>> 0
    return [v & 255, (v >>> 8) & 255, (v >>> 16) & 255, (v >>> 24) & 255]
}

export function readU32le(bytes, at) {
    if (!bytes || at < 0 || at + 4 > bytes.length) throw new Error("readU32le: out of bounds")
    return (
        ((bytes[at] & 255)
        | ((bytes[at + 1] & 255) << 8)
        | ((bytes[at + 2] & 255) << 16)
        | ((bytes[at + 3] & 255) << 24)) >>> 0
    )
}

/** Decode a 16-byte little-endian unsigned integer as an exact base-10 string (no BigInt). */
export function readU128leDec(bytes, at) {
    if (!bytes || at < 0 || at + 16 > bytes.length) throw new Error("readU128leDec: out of bounds")
    var digits = [0]
    for (var i = 15; i >= 0; i--) {
        var carry = bytes[at + i] & 255
        for (var j = 0; j < digits.length; j++) {
            var val = digits[j] * 256 + carry
            digits[j] = val % 10
            carry = Math.floor(val / 10)
        }
        while (carry > 0) {
            digits.push(carry % 10)
            carry = Math.floor(carry / 10)
        }
    }
    var out = ""
    for (var k = digits.length - 1; k >= 0; k--) out += String(digits[k])
    return out
}

/** Strict UTF-8 decoder for byte slices (handles 1..4-byte sequences, no TextDecoder). */
export function decodeUtf8(bytes, start, len) {
    if (!bytes || start < 0 || len < 0 || start + len > bytes.length) {
        throw new Error("decodeUtf8: out of bounds")
    }
    var end = start + len
    var out = ""
    var i = start
    while (i < end) {
        var b0 = bytes[i++] & 255
        if (b0 < 0x80) {
            out += String.fromCharCode(b0)
        } else if ((b0 & 0xe0) === 0xc0) {
            if (i >= end) throw new Error("invalid utf-8")
            var b1 = bytes[i++] & 255
            if ((b1 & 0xc0) !== 0x80) throw new Error("invalid utf-8")
            var cp2 = ((b0 & 0x1f) << 6) | (b1 & 0x3f)
            if (cp2 < 0x80) throw new Error("overlong utf-8")
            out += String.fromCharCode(cp2)
        } else if ((b0 & 0xf0) === 0xe0) {
            if (i + 1 >= end) throw new Error("invalid utf-8")
            var c1 = bytes[i++] & 255
            var c2 = bytes[i++] & 255
            if ((c1 & 0xc0) !== 0x80 || (c2 & 0xc0) !== 0x80) throw new Error("invalid utf-8")
            var cp3 = ((b0 & 0x0f) << 12) | ((c1 & 0x3f) << 6) | (c2 & 0x3f)
            if (cp3 < 0x800 || (cp3 >= 0xd800 && cp3 <= 0xdfff)) throw new Error("invalid utf-8")
            out += String.fromCharCode(cp3)
        } else if ((b0 & 0xf8) === 0xf0) {
            if (i + 2 >= end) throw new Error("invalid utf-8")
            var d1 = bytes[i++] & 255
            var d2 = bytes[i++] & 255
            var d3 = bytes[i++] & 255
            if ((d1 & 0xc0) !== 0x80 || (d2 & 0xc0) !== 0x80 || (d3 & 0xc0) !== 0x80) {
                throw new Error("invalid utf-8")
            }
            var cp4 = ((b0 & 0x07) << 18) | ((d1 & 0x3f) << 12) | ((d2 & 0x3f) << 6) | (d3 & 0x3f)
            if (cp4 < 0x10000 || cp4 > 0x10ffff) throw new Error("invalid utf-8")
            var adj = cp4 - 0x10000
            out += String.fromCharCode(0xd800 + (adj >> 10), 0xdc00 + (adj & 0x3ff))
        } else {
            throw new Error("invalid utf-8")
        }
    }
    return out
}

function slice32(bytes, at) {
    if (!bytes || at < 0 || at + 32 > bytes.length) throw new Error("slice32: out of bounds")
    var out = []
    for (var i = 0; i < 32; i++) out.push(bytes[at + i] & 255)
    return out
}

function readBorshString(bytes, at) {
    var len = readU32le(bytes, at)
    var s = decodeUtf8(bytes, at + 4, len)
    return { value: s, next: at + 4 + len }
}

// ── PDA derivations ─────────────────────────────────────────────────────────────

export function mintConfigSeed(salt, staging) {
    return sha256([DOMAIN_MINT_CONFIG, asBytes32(salt), asBytes32(staging)])
}
export function mintConfigPda(mintProgram, salt, staging) {
    return pdaFor(mintProgram, mintConfigSeed(salt, staging))
}
export function mintDefinitionSeed(salt, staging) {
    return sha256([DOMAIN_MINT_DEFINITION, asBytes32(salt), asBytes32(staging)])
}
export function mintDefinitionPda(mintProgram, salt, staging) {
    return pdaFor(mintProgram, mintDefinitionSeed(salt, staging))
}
export function mintMasterSeed(salt, staging) {
    return sha256([DOMAIN_MINT_MASTER, asBytes32(salt), asBytes32(staging)])
}
export function mintMasterPda(mintProgram, salt, staging) {
    return pdaFor(mintProgram, mintMasterSeed(salt, staging))
}

export function roomStateSeed() {
    return sha256([DOMAIN_ROOM_STATE])
}
export function roomStatePda(roomProgram) {
    return pdaFor(roomProgram, roomStateSeed())
}
export function roomEntrySeed(number) {
    return sha256([DOMAIN_ROOM_ENTRY, u64le(number)])
}
export function roomEntryPda(roomProgram, number) {
    return pdaFor(roomProgram, roomEntrySeed(number))
}
export function roomSlotMarkerSeed(slot) {
    return sha256([DOMAIN_ROOM_SLOT, asBytes32(slot)])
}
export function roomSlotMarkerPda(roomProgram, slot) {
    return pdaFor(roomProgram, roomSlotMarkerSeed(slot))
}
export function roomActorMarkerSeed(actor) {
    return sha256([DOMAIN_ROOM_ACTOR, asBytes32(actor)])
}
export function roomActorMarkerPda(roomProgram, actor) {
    return pdaFor(roomProgram, roomActorMarkerSeed(actor))
}
export function roomUsernameMarkerSeed(username) {
    return sha256([DOMAIN_ROOM_USERNAME, utf8(String(username || ""))])
}
export function roomUsernameMarkerPda(roomProgram, username) {
    return pdaFor(roomProgram, roomUsernameMarkerSeed(username))
}

export function roomGatedSelector() {
    return sha256([ROOM_GATED_SELECTOR_NAME]).slice(0, 8)
}

// ── Message encoders ────────────────────────────────────────────────────────────

/** Encode `MintMessage::Claim { payer, to }` (tag 1 + 32-byte payer + 32-byte to). */
export function encodeMintClaim(payer, to) {
    return [1].concat(asBytes32(payer), asBytes32(to))
}

/** Encode `RoomMessage::Act { slot, message, username }` (tag 0 + 32-byte slot + 2 Borsh Strings). */
export function encodeRoomAct(slot, message, username) {
    var msgBytes = utf8(message !== undefined && message !== null ? String(message) : "")
    var userBytes = utf8(username !== undefined && username !== null ? String(username) : "")
    return [0].concat(asBytes32(slot), u32le(msgBytes.length), msgBytes, u32le(userBytes.length), userBytes)
}

/** Encode `RoomMessage::ReadState` (tag 1). */
export function encodeRoomReadState() {
    return [1]
}

/** Encode `RoomMessage::Init` (tag 2). */
export function encodeRoomInit() {
    return [2]
}

// ── State, reply, and event decoders ────────────────────────────────────────────

/** Decode `RoomState` (fixed 217 bytes). Returns null for empty state. */
export function decodeRoomState(bytes) {
    if (!bytes || bytes.length === 0) return null
    if (bytes.length !== 217) throw new Error("RoomState: expected 217 bytes, got " + bytes.length)
    var version = bytes[0] & 255
    if (version !== 1 && version !== 2) throw new Error("RoomState: unsupported version " + version)
    return {
        version: version,
        total: readU64le(bytes, 1),
        cap: readU64le(bytes, 9),
        firstLine: readU64le(bytes, 17),
        gate: b58encode(slice32(bytes, 25)),
        gateImageId: hex(slice32(bytes, 57)),
        nftProgram: b58encode(slice32(bytes, 89)),
        collection: b58encode(slice32(bytes, 121)),
        submissionId: hex(slice32(bytes, 153)),
        zoneId: hex(slice32(bytes, 185))
    }
}

/** Decode `EntryRecord` at `entry_pda(room_program, number)`. Returns null for empty state. */
export function decodeEntryRecord(bytes) {
    if (!bytes || bytes.length === 0) return null
    if (bytes.length < 93) throw new Error("EntryRecord: truncated")
    var version = bytes[0] & 255
    if (version !== 1 && version !== 2) throw new Error("EntryRecord: unsupported version " + version)
    var number = readU64le(bytes, 1)
    var actor = slice32(bytes, 9)
    var slot = slice32(bytes, 41)
    var blockTimeMs = readU64le(bytes, 73)
    var blockId = readU64le(bytes, 81)
    var msg = readBorshString(bytes, 89)
    var username = ""
    var end = msg.next
    if (version >= 2) {
        var userRes = readBorshString(bytes, msg.next)
        username = userRes.value
        end = userRes.next
    }
    if (end !== bytes.length) throw new Error("EntryRecord: trailing bytes")
    return {
        version: version,
        number: number,
        actor: b58encode(actor),
        actorHex: hex(actor),
        slot: hex(slot),
        blockTimeMs: blockTimeMs,
        blockId: blockId,
        message: msg.value,
        username: username
    }
}

/** Decode `UsernameMarker` (fixed 41 bytes) at `username_marker_pda(room_program, username)`. Returns null for empty state. */
export function decodeUsernameMarker(bytes) {
    if (!bytes || bytes.length === 0) return null
    if (bytes.length !== 41) throw new Error("UsernameMarker: expected 41 bytes, got " + bytes.length)
    var version = bytes[0] & 255
    if (version !== 1) throw new Error("UsernameMarker: unsupported version " + version)
    var number = readU64le(bytes, 1)
    var actor = slice32(bytes, 9)
    return {
        version: version,
        number: number,
        actor: b58encode(actor),
        actorHex: hex(actor)
    }
}

/** Decode `MintState` at `config_pda(mint_program, salt, staging)`. Returns null for empty state. */
export function decodeMintState(bytes) {
    if (!bytes || bytes.length === 0) return null
    var off = 0
    var version = bytes[off] & 255
    off += 1
    if (version !== 1) throw new Error("MintState: unsupported version " + version)
    var salt = hex(slice32(bytes, off)); off += 32
    var staging = b58encode(slice32(bytes, off)); off += 32
    var definition = b58encode(slice32(bytes, off)); off += 32
    var master = b58encode(slice32(bytes, off)); off += 32
    var price = readU128leDec(bytes, off); off += 16
    var treasury = b58encode(slice32(bytes, off)); off += 32
    var nameRes = readBorshString(bytes, off); off = nameRes.next
    var uriRes = readBorshString(bytes, off); off = uriRes.next
    var supply = readU128leDec(bytes, off); off += 16
    var minted = readU64le(bytes, off); off += 8
    if (off !== bytes.length) throw new Error("MintState: trailing bytes")
    return {
        version: version,
        salt: salt,
        staging: staging,
        definition: definition,
        master: master,
        price: price,
        treasury: treasury,
        name: nameRes.value,
        uri: uriRes.value,
        supply: supply,
        minted: minted
    }
}

/** Decode `RoomReadReply` (24 bytes). */
export function decodeRoomReadReply(bytes) {
    if (!bytes || bytes.length !== 24) throw new Error("RoomReadReply: expected 24 bytes")
    return {
        total: readU64le(bytes, 0),
        cap: readU64le(bytes, 8),
        firstLine: readU64le(bytes, 16)
    }
}

/** Decode `RoomGated` event data bytes. */
export function decodeRoomGated(bytes) {
    if (!bytes || bytes.length < 128) throw new Error("RoomGated: truncated")
    var submissionId = hex(slice32(bytes, 0))
    var slot = hex(slice32(bytes, 32))
    var actor = slice32(bytes, 64)
    var nonce = readU64le(bytes, 96)
    var expiresAt = readU64le(bytes, 104)
    var number = readU64le(bytes, 112)
    var msg = readBorshString(bytes, 120)
    var user = readBorshString(bytes, msg.next)
    if (user.next !== bytes.length) throw new Error("RoomGated: trailing bytes")
    return {
        submissionId: submissionId,
        slot: slot,
        actor: b58encode(actor),
        actorHex: hex(actor),
        nonce: nonce,
        expiresAt: expiresAt,
        number: number,
        message: msg.value,
        username: user.value
    }
}
