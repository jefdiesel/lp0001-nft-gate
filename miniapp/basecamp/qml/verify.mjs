// SPDX-License-Identifier: MIT OR Apache-2.0
// QML-safe off-chain verifier for LP-0001 Logos Pioneers.
// Ports js/gate-verify (core.mjs derivations + rpc.mjs verifyOffchain) to plain JavaScript
// that Qt 6 QML's V4 engine runs natively:
//   - No BigInt (literals or calls)
//   - No TextEncoder / TextDecoder
//   - No WebCrypto
//   - No optional chaining or nullish coalescing
//   - No Java reserved words as identifiers
//   - Bytes as plain arrays of numbers (0..255); timestamps as plain JS numbers (< 2^53 ms)
//   - JSON-RPC over XMLHttpRequest (getAccountView, getLastBlockId, getBlock), or over the
//     app's own `rpc(method, params, done)` hook when one is given (Basecamp gives QML no
//     network, so an app's C++ backend makes the three reads)
//
// TRUST: this trusts the RPC it reads for slot state, block time, and that the gate account runs
// the pinned immutable image. LEZ block headers carry no state root, so this verifier cannot
// independently prove the RPC's answer.

export var QUANT_MS = 600000
export var TTL_MS = [3600000, 21600000, 86400000]
export var MASTER_COUNTS = true
export var KIND_ONCHAIN = 1
export var KIND_OFFCHAIN = 2
export var FACT_LEN = 50

/** The nine outcome codes in crates/gate_core order. */
export var CODES = [
    "OK", "NO_FACT", "MALFORMED", "BINDING_MISMATCH", "NOT_YET_VALID", "EXPIRED",
    "NOT_AUTHORIZED", "RPC_UNAVAILABLE", "NOT_A_MEMBER"
]

/** Plain-language explanation per outcome code (aligned with js/gate-verify). */
export var PLAIN = {
    OK: "Valid: a current membership proof for this collection and this use.",
    NO_FACT: "No proof: the pass id has no proof written to it.",
    MALFORMED: "Not a proof: the data at this pass id is not a gate fact.",
    BINDING_MISMATCH: "Not for this use: the proof is for another collection or use, or a newer proof replaced it.",
    NOT_YET_VALID: "Not valid yet: the proof's start time is still ahead.",
    EXPIRED: "Expired: the proof's validity window has ended.",
    NOT_AUTHORIZED: "Not authorised: the acting account did not sign.",
    RPC_UNAVAILABLE: "Could not read the chain: no answer from the RPC.",
    NOT_A_MEMBER: "Not a member: the wallet found no NFT of this collection to prove with."
}

// ── Encodings (pure JS, byte arrays) ─────────────────────────────────────────────

export function utf8(text) {
    var s = String(text)
    var out = []
    for (var i = 0; i < s.length; i++) {
        var c = s.charCodeAt(i)
        if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) {
            var d = s.charCodeAt(i + 1)
            if (d >= 0xdc00 && d <= 0xdfff) {
                c = 0x10000 + ((c - 0xd800) << 10) + (d - 0xdc00)
                i++
            } else {
                c = 0xfffd
            }
        } else if (c >= 0xd800 && c <= 0xdfff) {
            c = 0xfffd
        }
        if (c < 0x80) out.push(c)
        else if (c < 0x800) out.push(0xc0 | (c >> 6), 0x80 | (c & 63))
        else if (c < 0x10000) out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63))
        else out.push(0xf0 | (c >> 18), 0x80 | ((c >> 12) & 63), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63))
    }
    return out
}

export function hex(bytes) {
    var s = ""
    for (var i = 0; i < bytes.length; i++) {
        var v = bytes[i] & 255
        s += (v < 16 ? "0" : "") + v.toString(16)
    }
    return s
}

export function unhex(text) {
    if (typeof text !== "string") throw new Error("bad hex")
    var t = text.trim().replace(/^0x/i, "")
    if (t.length % 2 !== 0 || /[^0-9a-fA-F]/.test(t)) throw new Error("bad hex")
    var out = []
    for (var i = 0; i < t.length; i += 2) {
        out.push(parseInt(t.slice(i, i + 2), 16))
    }
    return out
}

/**
 * Encode an unsigned 64-bit integer to 8 little-endian bytes without BigInt.
 * Accepts a non-negative safe JS integer OR a base-10 string up to 2^64 - 1.
 */
export function u64le(val) {
    if (typeof val === "string") {
        var s = val.trim()
        if (!/^\d+$/.test(s)) throw new Error("bad u64")
        var digits = []
        for (var k = 0; k < s.length; k++) digits.push(s.charCodeAt(k) - 48)
        var bytes = []
        for (var pos = 0; pos < 8; pos++) {
            var rem = 0
            var next = []
            for (var j = 0; j < digits.length; j++) {
                var cur = rem * 10 + digits[j]
                var q = Math.floor(cur / 256)
                rem = cur % 256
                if (next.length > 0 || q > 0) next.push(q)
            }
            bytes.push(rem)
            digits = next
        }
        if (digits.length > 0) throw new Error("u64 overflow")
        return bytes
    }
    var n = Number(val)
    if (!isFinite(n) || n < 0 || Math.floor(n) !== n || n > 9007199254740991) {
        throw new Error("bad u64")
    }
    var out = []
    for (var i = 0; i < 8; i++) {
        out.push(n % 256)
        n = Math.floor(n / 256)
    }
    return out
}

/**
 * Decode an 8-byte little-endian unsigned integer as a plain JS Number.
 * Returns null if the value exceeds Number.MAX_SAFE_INTEGER (2^53 - 1).
 */
export function readU64le(bytes, at) {
    if (!bytes || at < 0 || at + 8 > bytes.length) throw new Error("readU64le: out of bounds")
    if (bytes[at + 7] !== 0 || bytes[at + 6] >= 32) return null
    var v = 0
    for (var i = 7; i >= 0; i--) {
        v = v * 256 + (bytes[at + i] & 255)
    }
    return v
}

// ── SHA-256 (FIPS 180-4, pure JS, synchronous) ───────────────────────────────────

var K = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2
]

/** SHA-256 of the concatenation of `parts` (an array of byte arrays). */
export function sha256(parts) {
    var m = []
    for (var p = 0; p < parts.length; p++) {
        var chunk = parts[p]
        for (var q = 0; q < chunk.length; q++) m.push(chunk[q] & 255)
    }
    var bits = m.length * 8
    m.push(0x80)
    while (m.length % 64 !== 56) m.push(0)
    var hi = Math.floor(bits / 4294967296)
    var lo = bits >>> 0
    m.push(
        (hi >>> 24) & 255, (hi >>> 16) & 255, (hi >>> 8) & 255, hi & 255,
        (lo >>> 24) & 255, (lo >>> 16) & 255, (lo >>> 8) & 255, lo & 255
    )
    var h = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19
    ]
    var w = new Array(64)
    function rotr(x, n) { return (x >>> n) | (x << (32 - n)) }
    for (var off = 0; off < m.length; off += 64) {
        for (var i = 0; i < 16; i++) {
            w[i] = ((m[off + 4 * i] << 24) | (m[off + 4 * i + 1] << 16) | (m[off + 4 * i + 2] << 8) | m[off + 4 * i + 3]) >>> 0
        }
        for (i = 16; i < 64; i++) {
            var s0 = rotr(w[i - 15], 7) ^ rotr(w[i - 15], 18) ^ (w[i - 15] >>> 3)
            var s1 = rotr(w[i - 2], 17) ^ rotr(w[i - 2], 19) ^ (w[i - 2] >>> 10)
            w[i] = (w[i - 16] + s0 + w[i - 7] + s1) >>> 0
        }
        var a = h[0], b = h[1], c = h[2], d = h[3], e = h[4], f = h[5], g = h[6], hh = h[7]
        for (i = 0; i < 64; i++) {
            var t1 = (hh + (rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25)) + ((e & f) ^ (~e & g)) + K[i] + w[i]) >>> 0
            var t2 = ((rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22)) + ((a & b) ^ (a & c) ^ (b & c))) >>> 0
            hh = g; g = f; f = e; e = (d + t1) >>> 0; d = c; c = b; b = a; a = (t1 + t2) >>> 0
        }
        h[0] = (h[0] + a) >>> 0; h[1] = (h[1] + b) >>> 0; h[2] = (h[2] + c) >>> 0; h[3] = (h[3] + d) >>> 0
        h[4] = (h[4] + e) >>> 0; h[5] = (h[5] + f) >>> 0; h[6] = (h[6] + g) >>> 0; h[7] = (h[7] + hh) >>> 0
    }
    var out = []
    for (i = 0; i < 8; i++) {
        out.push((h[i] >>> 24) & 255, (h[i] >>> 16) & 255, (h[i] >>> 8) & 255, h[i] & 255)
    }
    return out
}

// ── Base58 & Base64 (pure JS, no atob / Buffer) ──────────────────────────────────

var B58 = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"

export function b58encode(bytes) {
    var digits = []
    for (var i = 0; i < bytes.length; i++) {
        var carry = bytes[i] & 255
        for (var j = 0; j < digits.length; j++) {
            carry += digits[j] * 256
            digits[j] = carry % 58
            carry = Math.floor(carry / 58)
        }
        while (carry > 0) {
            digits.push(carry % 58)
            carry = Math.floor(carry / 58)
        }
    }
    var s = ""
    for (i = 0; i < bytes.length && (bytes[i] & 255) === 0; i++) s += "1"
    for (j = digits.length - 1; j >= 0; j--) s += B58.charAt(digits[j])
    return s
}

/** Decode base58 to 32 bytes. Empty input, invalid chars, or >32-byte values throw. */
export function b58decode32(text) {
    if (typeof text !== "string") throw new Error("expected base58 string")
    var trimmed = text.trim()
    if (trimmed.length === 0) throw new Error("empty base58 string")
    var out = []
    for (var i = 0; i < 32; i++) out.push(0)
    for (i = 0; i < trimmed.length; i++) {
        var carry = B58.indexOf(trimmed.charAt(i))
        if (carry < 0) throw new Error("bad base58 character")
        for (var j = 31; j >= 0; j--) {
            carry += out[j] * 58
            out[j] = carry & 255
            carry = Math.floor(carry / 256)
        }
        if (carry !== 0) throw new Error("longer than 32 bytes")
    }
    return out
}

var B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"

/** Pure-JS standard Base64 decoder (works in Qt QML V4 without atob or Buffer). */
export function b64decode(text) {
    if (typeof text !== "string") throw new Error("expected base64 string")
    var clean = text.replace(/[\r\n\t ]+/g, "")
    if (clean.length === 0) return []
    if (clean.length % 4 !== 0) throw new Error("bad base64 length")
    var out = []
    for (var i = 0; i < clean.length; i += 4) {
        var c0 = clean.charAt(i)
        var c1 = clean.charAt(i + 1)
        var c2 = clean.charAt(i + 2)
        var c3 = clean.charAt(i + 3)
        var v0 = B64.indexOf(c0)
        var v1 = B64.indexOf(c1)
        var pad2 = c2 === "="
        var pad3 = c3 === "="
        var v2 = pad2 ? 0 : B64.indexOf(c2)
        var v3 = pad3 ? 0 : B64.indexOf(c3)
        if (v0 < 0 || v1 < 0 || v2 < 0 || v3 < 0) throw new Error("bad base64 character")
        if (pad2 && !pad3) throw new Error("bad base64 padding")
        if ((pad2 || pad3) && i + 4 < clean.length) throw new Error("bad base64 padding position")
        var triple = (v0 << 18) | (v1 << 12) | (v2 << 6) | v3
        out.push((triple >>> 16) & 255)
        if (!pad2) out.push((triple >>> 8) & 255)
        if (!pad3) out.push(triple & 255)
    }
    return out
}

// ── Derivations (spec §2.3, §2.4; exact match to js/gate-verify/src/core.mjs) ────

export var DOMAIN_SLOT = utf8("lp0001-gate/v1/slot")
export var DOMAIN_CTX = utf8("lp0001-gate/v1/ctx")
export var DOMAIN_BIND = utf8("lp0001-gate/v1/bind")
export var LEE_PDA_PREFIX = utf8("/LEE/v0.2/AccountId/PDA/").concat([0, 0, 0, 0, 0, 0, 0, 0])

export function slot(secret) { return sha256([DOMAIN_SLOT, secret]) }
export function slotPda(gate, slotBytes) { return sha256([LEE_PDA_PREFIX, gate, slotBytes]) }
export function context(kind, zone, gate, audience, payload) {
    return sha256([DOMAIN_CTX, [kind], zone, gate, audience, payload])
}
export function binding(nftProgram, collection, ctx) {
    return sha256([DOMAIN_BIND, nftProgram, collection, ctx])
}
export function payloadOnchain(submissionId, actor, nonce) {
    return sha256([submissionId, actor, u64le(nonce)])
}
export function payloadOffchain(purpose, nonce) {
    return sha256([purpose, nonce])
}
export function audienceOffchain(callerIdentity) {
    return sha256([callerIdentity])
}
export function contextOnchain(zone, gate, consumer, submissionId, actor, nonce) {
    return context(KIND_ONCHAIN, zone, gate, consumer, payloadOnchain(submissionId, actor, nonce))
}
export function contextOffchain(zone, gate, callerIdentity, purpose, nonce) {
    return context(KIND_OFFCHAIN, zone, gate, audienceOffchain(callerIdentity), payloadOffchain(purpose, nonce))
}

export function notBeforeFor(nowMs) {
    return nowMs - (nowMs % QUANT_MS)
}

export function ttlClassFor(requestedMs) {
    for (var i = 0; i < TTL_MS.length; i++) {
        if (TTL_MS[i] >= requestedMs) return i
    }
    return null
}

// ── State layout & check() (spec §2.2, §3.3) ─────────────────────────────────────

export function decodeFact(bytes) {
    if (!bytes || bytes.length !== FACT_LEN || bytes[0] !== 1 || bytes[1] !== 1) return null
    var nb = readU64le(bytes, 34)
    var exp = readU64le(bytes, 42)
    if (nb === null || exp === null) return null
    if (nb % QUANT_MS !== 0 || exp < nb || TTL_MS.indexOf(exp - nb) < 0) return null
    var bind = []
    for (var i = 0; i < 32; i++) bind.push(bytes[2 + i] & 255)
    return { binding: bind, notBefore: nb, expiresAt: exp }
}

export function encodeFact(fact) {
    var out = [1, 1]
    for (var i = 0; i < 32; i++) out.push(fact.binding[i] & 255)
    var nb = u64le(fact.notBefore)
    var exp = u64le(fact.expiresAt)
    for (i = 0; i < 8; i++) out.push(nb[i])
    for (i = 0; i < 8; i++) out.push(exp[i])
    return out
}

export function eq32(a, b) {
    if (!a || !b || a.length !== 32 || b.length !== 32) return false
    var diff = 0
    for (var i = 0; i < 32; i++) diff |= (a[i] & 255) ^ (b[i] & 255)
    return diff === 0
}

/**
 * check(state, expected, nowMs|null) -> { name, code, fact }
 * Exact order of crates/gate_core:
 *   empty -> NO_FACT; bad v1 fact -> MALFORMED; wrong binding -> BINDING_MISMATCH;
 *   now < not_before -> NOT_YET_VALID; now >= expires_at -> EXPIRED; else OK.
 */
export function check(state, expected, nowMs) {
    if (!state || state.length === 0) return { name: "NO_FACT", code: 1, fact: null }
    var fact = decodeFact(state)
    if (!fact) return { name: "MALFORMED", code: 2, fact: null }
    if (!eq32(fact.binding, expected)) return { name: "BINDING_MISMATCH", code: 3, fact: fact }
    if (nowMs !== null && nowMs !== undefined) {
        var now = typeof nowMs === "string" ? Number(nowMs) : nowMs
        if (!isFinite(now)) return { name: "MALFORMED", code: 2, fact: fact }
        if (now < fact.notBefore) return { name: "NOT_YET_VALID", code: 4, fact: fact }
        if (now >= fact.expiresAt) return { name: "EXPIRED", code: 5, fact: fact }
    }
    return { name: "OK", code: 0, fact: fact }
}

// ── RPC parsing & XMLHttpRequest transport (LEZ v0.4.1) ──────────────────────────

/** getAccountView result -> the actor state bytes for `programBytes` (empty array when absent). */
export function actorStateFromAccount(result, programBytes) {
    if (result === null || result === undefined) return []
    var data = result && typeof result === "object" ? result.data : null
    var states = data && typeof data === "object" ? data.actor_states : null
    if (!states || typeof states !== "object") throw new Error("getAccountView: no data.actor_states")
    var key = b58encode(programBytes)
    var raw = states[key]
    if (!raw) return []
    if (!Array.isArray(raw)) throw new Error("getAccountView: actor state is not a byte array")
    var out = []
    for (var i = 0; i < raw.length; i++) out.push(raw[i] & 255)
    return out
}

/**
 * Extract block timestamp (Unix ms, LE u64 at header bytes 72..80) from getBlock base64 borsh.
 * Same time source as js/gate-verify/src/rpc.mjs.
 */
export function blockTimestamp(b64) {
    var b = b64decode(b64)
    if (b.length < 80) throw new Error("getBlock: block shorter than its header")
    var ts = readU64le(b, 72)
    if (ts === null) throw new Error("getBlock: timestamp out of safe range")
    return ts
}

/**
 * Perform one JSON-RPC 2.0 POST call using XMLHttpRequest.
 * `onDone(errorStringOrNull, resultOrNull)` is invoked exactly once.
 *
 * When `opts.rpc` is a function, it makes the call instead and no XMLHttpRequest is made:
 * `opts.rpc(method, params, done)`, where `done(errorOrNull, result)` gives the JSON-RPC
 * `result` (any error text, or null). `url` is then not used.
 */
export function rpcCallXhr(url, method, params, onDone, opts) {
    var settled = false
    function finish(err, res) {
        if (settled) return
        settled = true
        onDone(err, res)
    }
    if (opts && typeof opts.rpc === "function") {
        try {
            opts.rpc(method, params, function(hookErr, hookRes) {
                if (hookErr) {
                    finish(method + ": " + String(hookErr && hookErr.message ? hookErr.message : hookErr), null)
                    return
                }
                finish(null, hookRes === undefined ? null : hookRes)
            })
        } catch (eHook) {
            finish(method + ": " + String(eHook && eHook.message ? eHook.message : eHook), null)
        }
        return
    }
    var xhr
    try {
        if (opts && typeof opts.createXhr === "function") {
            xhr = opts.createXhr()
        } else if (typeof XMLHttpRequest !== "undefined") {
            xhr = new XMLHttpRequest()
        } else {
            finish(method + ": XMLHttpRequest is not available", null)
            return
        }
    } catch (e) {
        finish(method + ": " + String(e && e.message ? e.message : e), null)
        return
    }
    var timeoutMs = (opts && typeof opts.timeoutMs === "number" && opts.timeoutMs > 0) ? opts.timeoutMs : 15000
    try {
        xhr.open("POST", url, true)
        xhr.setRequestHeader("Content-Type", "application/json")
        try { xhr.timeout = timeoutMs } catch (eTimeout) {}
        xhr.onreadystatechange = function() {
            if (xhr.readyState !== 4) return
            if (xhr.status < 200 || xhr.status >= 300) {
                finish(method + ": HTTP " + xhr.status, null)
                return
            }
            var body
            try {
                body = JSON.parse(xhr.responseText)
            } catch (eParse) {
                finish(method + ": invalid JSON response", null)
                return
            }
            if (!body || typeof body !== "object") {
                finish(method + ": empty RPC reply", null)
                return
            }
            if (body.error) {
                var msg = (body.error && body.error.message) ? body.error.message : JSON.stringify(body.error)
                finish(method + ": " + msg, null)
                return
            }
            finish(null, body.result)
        }
        xhr.onerror = function() { finish(method + ": network error", null) }
        xhr.ontimeout = function() { finish(method + ": request timed out", null) }
        xhr.send(JSON.stringify({ jsonrpc: "2.0", id: 1, method: method, params: params }))
    } catch (eSend) {
        finish(method + ": " + String(eSend && eSend.message ? eSend.message : eSend), null)
    }
}

/**
 * Read the slot PDA's gate actor state and latest block timestamp over JSON-RPC.
 * Same three calls as js/gate-verify/src/rpc.mjs readChain():
 *   1. getAccountView([{ account_id: b58(pda), program_account_id: b58(gate) }])
 *   2. getLastBlockId([])
 *   3. getBlock([lastBlockId])
 */
export function readChainXhr(url, gateBytes, slotBytes, onDone, opts) {
    var pda = slotPda(gateBytes, slotBytes)
    var accountParams = [{ account_id: b58encode(pda), program_account_id: b58encode(gateBytes) }]
    rpcCallXhr(url, "getAccountView", accountParams, function(err1, account) {
        if (err1) { onDone(err1, null); return }
        var state
        try {
            state = actorStateFromAccount(account, gateBytes)
        } catch (eState) {
            onDone(String(eState && eState.message ? eState.message : eState), null)
            return
        }
        rpcCallXhr(url, "getLastBlockId", [], function(err2, lastId) {
            if (err2) { onDone(err2, null); return }
            if (lastId === null || lastId === undefined) {
                onDone("getLastBlockId: empty result", null)
                return
            }
            rpcCallXhr(url, "getBlock", [lastId], function(err3, blockB64) {
                if (err3) { onDone(err3, null); return }
                if (blockB64 === null || blockB64 === undefined) {
                    onDone("getBlock(" + lastId + "): no block", null)
                    return
                }
                var nowMs
                try {
                    nowMs = blockTimestamp(blockB64)
                } catch (eTime) {
                    onDone(String(eTime && eTime.message ? eTime.message : eTime), null)
                    return
                }
                onDone(null, { pda: pda, state: state, now: nowMs, blockId: lastId })
            }, opts)
        }, opts)
    }, opts)
}

function asBytes32B58(val) {
    if (Array.isArray(val) && val.length === 32) return val
    if (typeof val === "string" && val.trim() !== "") return b58decode32(val)
    return null
}

function asBytes32Hex(val) {
    if (Array.isArray(val) && val.length === 32) return val
    if (typeof val === "string" && val.trim() !== "") {
        var b = unhex(val)
        return b.length === 32 ? b : null
    }
    return null
}

function asUtf8Bytes(val) {
    if (Array.isArray(val)) return val
    if (typeof val === "string") return utf8(val)
    return null
}

/**
 * Verify an off-chain membership proof over XMLHttpRequest JSON-RPC.
 * Matches js/gate-verify/src/rpc.mjs verifyOffchain().
 *
 * `args`:
 *   - `rpcUrl`: LEZ JSON-RPC endpoint URL
 *   - `pinned`: `{ gate, nftProgram, collection, zoneId }` (32-byte arrays, or base58/64-hex strings)
 *   - `proof`: `{ gate, slot }` (32-byte arrays, or base58 gate / 64-hex slot)
 *   - `use`: `{ callerIdentity, purpose, nonce }` (app's own values; never taken from the proof)
 *   - `createXhr` / `timeoutMs`: optional XHR factory / timeout
 *   - `rpc`: optional `rpc(method, params, done)` hook that makes the three reads instead of
 *     XMLHttpRequest (see rpcCallXhr); `rpcUrl` may then be empty
 *
 * Calls `onDone({ name, code, fact, now, pda, blockId, rpc, error })`.
 */
export function verifyOffchainXhr(args, onDone) {
    var a = args || {}
    var rpcUrl = typeof a.rpcUrl === "string" ? a.rpcUrl.trim() : ""
    var pinned = a.pinned || {}
    var proof = a.proof || {}
    var use = a.use || {}

    function fail(name, code, msg) {
        onDone({ name: name, code: code, fact: null, now: null, pda: null, blockId: null, rpc: rpcUrl, error: msg })
    }

    var pinnedGate = null
    try { pinnedGate = asBytes32B58(pinned.gate) } catch (e0) { pinnedGate = null }
    if (!pinnedGate) {
        fail("BINDING_MISMATCH", 3, "no gate is pinned for this network yet")
        return
    }

    var proofGate = null
    var proofSlot = null
    try { proofGate = asBytes32B58(proof.gate) } catch (e1) { proofGate = null }
    try { proofSlot = asBytes32Hex(proof.slot) } catch (e2) { proofSlot = null }
    if (!proofGate || !proofSlot) {
        fail("MALFORMED", 2, "malformed proof gate or slot")
        return
    }

    if (!eq32(proofGate, pinnedGate)) {
        fail("BINDING_MISMATCH", 3, "the proof names another gate than the pinned one")
        return
    }

    var nftProgram = null
    var collection = null
    var zoneId = null
    var callerIdentity = null
    var purpose = null
    var nonce = null
    try {
        nftProgram = asBytes32B58(pinned.nftProgram)
        collection = asBytes32B58(pinned.collection)
        zoneId = asBytes32Hex(pinned.zoneId)
        callerIdentity = asUtf8Bytes(use.callerIdentity)
        purpose = asUtf8Bytes(use.purpose)
        nonce = asBytes32Hex(use.nonce)
    } catch (e3) {
        fail("MALFORMED", 2, "invalid verifier inputs")
        return
    }
    if (!nftProgram || !collection || !zoneId || !callerIdentity || !purpose || !nonce) {
        fail("MALFORMED", 2, "incomplete verifier inputs")
        return
    }

    if (!rpcUrl && typeof a.rpc !== "function") {
        fail("RPC_UNAVAILABLE", 7, "no RPC URL configured for this network")
        return
    }

    var ctx = contextOffchain(zoneId, pinnedGate, callerIdentity, purpose, nonce)
    var expected = binding(nftProgram, collection, ctx)
    var xhrOpts = { createXhr: a.createXhr, timeoutMs: a.timeoutMs, rpc: a.rpc }

    readChainXhr(rpcUrl, pinnedGate, proofSlot, function(err, chain) {
        if (err) {
            fail("RPC_UNAVAILABLE", 7, err)
            return
        }
        var verdict = check(chain.state, expected, chain.now)
        onDone({
            name: verdict.name,
            code: verdict.code,
            fact: verdict.fact,
            now: chain.now,
            pda: chain.pda,
            blockId: chain.blockId,
            rpc: rpcUrl,
            error: null
        })
    }, xhrOpts)
}

// ── Session nonce generator & used-nonce guard ───────────────────────────────────

var NONCE_HEX_RE = /^[0-9a-f]{64}$/
var DOMAIN_NONCE_OUT = utf8("lp0001-door/nonce-out/v1:")
var DOMAIN_NONCE_POOL = utf8("lp0001-door/nonce-pool/v1:")

/**
 * Session nonce generator + single-use nonce store for a QML `ui_qml` app.
 *
 * Qt 6 QML (`Qt.` / `QtCore`) exposes no CSPRNG to pure QML apps (`QRandomGenerator::system()`
 * and `QUuid::createUuid()` are C++-only). When no native `randomBytes32` provider is supplied,
 * this mixes multiple `Math.random()` draws, `Date.now()`, a monotonic counter, an optional
 * `Qt.md5(...)` digest when running under Qt, and a rolling 32-byte internal pool through
 * SHA-256. It also tracks issued and consumed nonces in-memory so a nonce is never reused or
 * accepted twice in a session.
 */
export function createNonceGenerator(opts) {
    var o = opts || {}
    var randomFn = typeof o.randomFn === "function" ? o.randomFn : Math.random
    var nowFn = typeof o.nowFn === "function" ? o.nowFn : Date.now
    var randomBytes32 = typeof o.randomBytes32 === "function" ? o.randomBytes32 : null
    var qtMd5 = (typeof o.qtMd5 === "function")
        ? o.qtMd5
        : (typeof Qt !== "undefined" && Qt && typeof Qt.md5 === "function" ? function(s) { return Qt.md5(s) } : null)

    var counter = 0
    var issued = {}
    var used = {}

    function gatherSample(seq) {
        var parts = [utf8(String(nowFn()) + ":" + String(seq))]
        for (var i = 0; i < 8; i++) {
            parts.push(utf8(":" + String(randomFn())))
        }
        if (qtMd5) {
            try {
                parts.push(utf8(":" + String(qtMd5(String(nowFn()) + ":" + String(seq) + ":" + String(randomFn())))))
            } catch (eQt) {}
        }
        return parts
    }

    var pool = sha256([DOMAIN_NONCE_POOL].concat(gatherSample(0)))

    function next() {
        for (var attempt = 0; attempt < 64; attempt++) {
            counter += 1
            var outBytes
            if (randomBytes32) {
                outBytes = randomBytes32()
            } else {
                var sample = gatherSample(counter)
                outBytes = sha256([DOMAIN_NONCE_OUT, pool].concat(sample))
                pool = sha256([DOMAIN_NONCE_POOL, pool, outBytes].concat(sample))
            }
            var candidate = hex(outBytes)
            if (NONCE_HEX_RE.test(candidate) && !issued[candidate] && !used[candidate]) {
                issued[candidate] = true
                return candidate
            }
        }
        throw new Error("could not produce a fresh session nonce")
    }

    function consume(nonceHex) {
        var norm = typeof nonceHex === "string" ? nonceHex.trim().toLowerCase() : ""
        if (!NONCE_HEX_RE.test(norm)) throw new Error("nonce must be 64 hex characters")
        if (used[norm]) return false
        used[norm] = true
        return true
    }

    function isUsed(nonceHex) {
        var norm = typeof nonceHex === "string" ? nonceHex.trim().toLowerCase() : ""
        return !!used[norm]
    }

    function hasIssued(nonceHex) {
        var norm = typeof nonceHex === "string" ? nonceHex.trim().toLowerCase() : ""
        return !!issued[norm]
    }

    return {
        next: next,
        consume: consume,
        isUsed: isUsed,
        hasIssued: hasIssued
    }
}

/**
 * Verify an off-chain proof at most once per nonce: consumes the nonce BEFORE any XHR call.
 * Reusing a nonce returns `BINDING_MISMATCH` immediately with zero network requests.
 */
export function verifyOffchainOnceXhr(args, onDone) {
    var a = args || {}
    var rpcUrl = typeof a.rpcUrl === "string" ? a.rpcUrl.trim() : ""
    var use = a.use || {}
    var store = a.nonceStore
    if (store && typeof store.consume === "function") {
        var nonceHex = Array.isArray(use.nonce) ? hex(use.nonce) : String(use.nonce || "")
        var fresh
        try {
            fresh = store.consume(nonceHex)
        } catch (eNonce) {
            onDone({
                reused: false,
                verdict: {
                    name: "MALFORMED", code: 2, fact: null, now: null, pda: null, blockId: null,
                    rpc: rpcUrl, error: "nonce must be 64 hex characters"
                }
            })
            return
        }
        if (!fresh) {
            onDone({
                reused: true,
                verdict: {
                    name: "BINDING_MISMATCH", code: 3, fact: null, now: null, pda: null, blockId: null,
                    rpc: rpcUrl, error: "This nonce was already used in this session; ask for a fresh proof."
                }
            })
            return
        }
    }
    verifyOffchainXhr(a, function(verdict) {
        onDone({ reused: false, verdict: verdict })
    })
}
