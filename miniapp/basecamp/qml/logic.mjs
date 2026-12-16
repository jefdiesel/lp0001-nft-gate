// SPDX-License-Identifier: MIT OR Apache-2.0
// Logos Pioneers, Basecamp app logic: wallet-contract helpers, status state machine,
// and re-exported QML-safe verifier primitives from ./verify.mjs.
// QML-safe JavaScript: no BigInt, no TextEncoder, no WebCrypto, no optional chaining,
// no nullish coalescing, no Java reserved words.
// Wallet contract matches Names (`provider_proof.rs` app_view / Status::view / WalletError).
// Wallet plumbing (find/open Names, busy retry) is not here: Main.qml uses the copied
// Names Wallet SDK (./NamesWallet.qml and ./NamesWalletSDK.mjs) for that.

import {
    QUANT_MS,
    TTL_MS,
    CODES,
    PLAIN,
    utf8,
    hex,
    unhex,
    u64le,
    readU64le,
    sha256,
    b58encode,
    b58decode32,
    b64decode,
    slot,
    slotPda,
    context,
    binding,
    payloadOnchain,
    payloadOffchain,
    audienceOffchain,
    contextOnchain,
    contextOffchain,
    decodeFact,
    encodeFact,
    eq32,
    check
} from "./verify.mjs"

export {
    QUANT_MS,
    TTL_MS,
    CODES,
    PLAIN,
    utf8,
    hex,
    unhex,
    u64le,
    readU64le,
    sha256,
    b58encode,
    b58decode32,
    b64decode,
    slot,
    slotPda,
    context,
    binding,
    payloadOnchain,
    payloadOffchain,
    audienceOffchain,
    contextOnchain,
    contextOffchain,
    decodeFact,
    encodeFact,
    eq32,
    check
}

export var MAX_PURPOSE = 120

// ── Plain-language wallet errors, states and privacy helpers ─────────────────────

/** Exact plain messages for unknown errors, failures after proving began, and cancels after proving. */
export var UNKNOWN_FAILURE_LINE = "Not finished. It may have been sent: check in Names before trying again."
export var CANCELLED_AFTER_PROVING_LINE = "Cancelled in Names. If proving had started it may still be sent: check in Names."
export var PROOF_VERIFYING_LINE = "Proof received from Names Wallet; checking on chain…"
export var PROOF_UNCHECKED_LINE = "Proof sent. Not checked on chain by this app yet."
export var REQUEST_REFUSED_BEFORE_ID_LINE = "The wallet refused the request before it started. Nothing was sent."

var REAL_ONCHAIN_REFUSAL = "on-chain use isn't built in this wallet yet"
var REAL_NFT_UNLISTED_REFUSAL = "that nft program isn't in this network's list"

/**
 * Every WalletError code from Names (`excerpts.rs`) plus request-level terminal codes.
 * Only codes where the wallet is known not to have sent anything say "Nothing was sent."
 * (and only when proving never began).
 */
export var WALLET_ERRORS = {
    NOT_A_MEMBER: "This account holds no NFT of that collection, so there is nothing to prove. Nothing was sent.",
    FEE_RESERVE: "The account paying the fee does not hold the fee reserve (about 5 million). Fund it first; that is one more private transaction.",
    ACCOUNT_BUSY: "Your account changed while proving, or is busy with another transaction. Try again.",
    OUT_OF_WINDOW: "The proof landed too late for its validity window. Prove again.",
    PROVER_OUT_OF_MEMORY: "This computer does not have enough memory to make the proof (a 16 GB machine is needed).",
    RPC_UNREACHABLE: "Could not reach the chain. Nothing was sent.",
    GATE_NOT_PINNED: "The membership gate on this network is not the pinned, unchangeable one (or none is set up yet). Nothing was sent.",
    UNEXPECTED_OUTCOME: "The proven transaction would do something other than write one pass and pay the fee. It was stopped and nothing was sent.",
    REJECTED: "You declined the request. Nothing was sent.",
    EXPIRED: "The request expired before it was approved. Nothing was sent.",
    CANCELLED: "Cancelled in Names.",
    ONCHAIN_UNSUPPORTED: "Names Wallet does not support on-chain membership proofs in this build yet. Use Check in this app instead."
}

/** Every gate_core verifier outcome code in plain words. */
export var VERDICT_WORDS = {
    OK: "Valid: a current membership proof for this collection and this use.",
    NO_FACT: "No proof: this pass id has no proof written to it.",
    MALFORMED: "Not a proof: the proof data has an invalid shape.",
    BINDING_MISMATCH: "Not for this use: the proof is for another collection or use, or a newer proof replaced it.",
    NOT_YET_VALID: "Not valid yet: the proof's start time is still ahead.",
    EXPIRED: "Expired: the proof's validity window has ended.",
    NOT_AUTHORIZED: "Not authorised: the acting account did not sign.",
    RPC_UNAVAILABLE: "Could not read the chain: no answer from the RPC.",
    NOT_A_MEMBER: "Not a member: the wallet found no NFT of this collection to prove with."
}

var PROOF_FIELDS = ["gate", "slot", "not_before", "expires_at", "tx_hash", "act_tx_hash"]
var B58_ID_RE = /^[1-9A-HJ-NP-Za-km-z]{32,44}$/
var HEX32_RE = /^[0-9a-f]{64}$/
var TX_HASH_RE = /^[0-9a-fA-F]{64}$/
var CONTROL_RE = /[\u0000-\u001f\u007f-\u009f]/
var MAX_TTL_MS = 86400000

function isValidBase58Account(text) {
    if (typeof text !== "string") return false
    var s = text.trim()
    if (!B58_ID_RE.test(s)) return false
    try { b58decode32(s); return true } catch (e) { return false }
}

function charCount(text) {
    var s = String(text || "")
    var count = 0
    for (var i = 0; i < s.length; i++) {
        var c = s.charCodeAt(i)
        if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) {
            var d = s.charCodeAt(i + 1)
            if (d >= 0xdc00 && d <= 0xdfff) i++
        }
        count++
    }
    return count
}

/** Format elapsed seconds as m:ss. */
export function formatElapsed(seconds) {
    var secs = Math.floor(Number(seconds) || 0)
    if (secs < 0) secs = 0
    var mins = Math.floor(secs / 60)
    var rem = secs % 60
    return mins + ":" + (rem < 10 ? "0" + rem : String(rem))
}

/** Format a Unix timestamp in milliseconds as YYYY-MM-DD HH:MM UTC (no BigInt). */
export function formatUtcTime(ms) {
    var n = Number(ms)
    if (!n || isNaN(n) || n <= 0) return ""
    var dt = new Date(n)
    if (isNaN(dt.getTime())) return ""
    function pad2(v) { return v < 10 ? "0" + v : String(v) }
    return dt.getUTCFullYear() + "-" + pad2(dt.getUTCMonth() + 1) + "-" + pad2(dt.getUTCDate())
        + " " + pad2(dt.getUTCHours()) + ":" + pad2(dt.getUTCMinutes()) + " UTC"
}

/**
 * Map an exact wallet/verifier code (or the wallet's exact on-chain refusal) to plain words.
 * Never guesses by substrings. Any failure after proving began, or any unknown error, returns
 * UNKNOWN_FAILURE_LINE (never claiming "Nothing was sent").
 */
export function plainError(code, rawMessage, opts) {
    var o = opts || {}
    if (o.afterProving) return UNKNOWN_FAILURE_LINE

    var key = String(code || "").trim().toUpperCase()
    if (key && WALLET_ERRORS[key]) return WALLET_ERRORS[key]
    if (key && key !== "OK" && VERDICT_WORDS[key]) return VERDICT_WORDS[key]

    var lower = String(rawMessage || "").toLowerCase()
    if (lower.indexOf(REAL_ONCHAIN_REFUSAL) >= 0) return WALLET_ERRORS.ONCHAIN_UNSUPPORTED
    if (o.beforeId && lower.indexOf(REAL_NFT_UNLISTED_REFUSAL) >= 0) {
        return "That NFT program is not in Names Wallet's list for this network: add it in Names under Collectibles, Programs. Nothing was sent."
    }
    if (o.beforeId) return REQUEST_REFUSED_BEFORE_ID_LINE
    return UNKNOWN_FAILURE_LINE
}

/**
 * Map a refusal on an on-chain proof request.
 * Only the wallet's real refusal ("on-chain use isn't built in this wallet yet") maps to
 * ONCHAIN_UNSUPPORTED; an unknown error stays unknown.
 */
export function onchainRefusalMessage(code, rawMessage, opts) {
    return plainError(code, rawMessage, opts)
}

/** Keep only LP-0001 proof fields; drop anything else (account, balance, holding, commitment, nullifier). */
export function sanitizeProof(raw) {
    var out = {}
    var dropped = []
    if (raw && typeof raw === "object") {
        var keys = Object.keys(raw)
        for (var i = 0; i < keys.length; i++) {
            var k = keys[i]
            if (PROOF_FIELDS.indexOf(k) >= 0) out[k] = raw[k]
            else dropped.push(k)
        }
    }
    return { proof: out, dropped: dropped }
}

/**
 * Validate the shape of a wallet-returned proof (`gate`, `slot`, `tx_hash`, `not_before`, `expires_at`,
 * and optional `act_tx_hash`). Shape validation is NOT chain verification: it only rejects malformed data.
 */
export function validateProofShape(raw) {
    var clean = sanitizeProof(raw)
    var p = clean.proof
    if (!isValidBase58Account(p.gate)) return { ok: false, reason: "gate", proof: null, dropped: clean.dropped }
    if (typeof p.slot !== "string" || !HEX32_RE.test(p.slot)) return { ok: false, reason: "slot", proof: null, dropped: clean.dropped }
    if (typeof p.tx_hash !== "string" || !TX_HASH_RE.test(p.tx_hash)) return { ok: false, reason: "tx_hash", proof: null, dropped: clean.dropped }
    if (p.act_tx_hash !== undefined && p.act_tx_hash !== null) {
        if (typeof p.act_tx_hash !== "string" || !TX_HASH_RE.test(p.act_tx_hash)) {
            return { ok: false, reason: "act_tx_hash", proof: null, dropped: clean.dropped }
        }
    }
    var nb = p.not_before
    var exp = p.expires_at
    if (typeof nb !== "number" || !isFinite(nb) || Math.floor(nb) !== nb || nb <= 0 || nb % QUANT_MS !== 0) {
        return { ok: false, reason: "window", proof: null, dropped: clean.dropped }
    }
    if (typeof exp !== "number" || !isFinite(exp) || Math.floor(exp) !== exp || exp <= nb || TTL_MS.indexOf(exp - nb) < 0) {
        return { ok: false, reason: "window", proof: null, dropped: clean.dropped }
    }
    return { ok: true, reason: "", proof: p, dropped: clean.dropped }
}

/**
 * Build a Names membership-proof request body (`program`, `collection`, `purpose`, `nonce`,
 * `ttl`, optional `onchain`). Never includes account, audience or context fields.
 * Returns { ok: true, body } or { ok: false, error }.
 */
export function buildProofRequest(opts) {
    var o = opts || {}
    var program = String(o.program || "").trim()
    var collection = String(o.collection || "").trim()
    var purpose = String(o.purpose || "").trim()
    var nonce = String(o.nonce || "").trim()
    var ttl = Number(o.ttl)
    if (!isValidBase58Account(program)) return { ok: false, error: "No NFT program is set up for this network yet. Nothing was sent." }
    if (!isValidBase58Account(collection)) return { ok: false, error: "Enter a valid collection id first. Nothing was sent." }
    if (!purpose || charCount(purpose) > MAX_PURPOSE || CONTROL_RE.test(purpose)) {
        return { ok: false, error: "Purpose must be plain text of 1 to 120 characters. Nothing was sent." }
    }
    if (!HEX32_RE.test(nonce)) return { ok: false, error: "Could not prepare a fresh request nonce. Nothing was sent." }
    if (!ttl || isNaN(ttl) || ttl <= 0 || ttl > MAX_TTL_MS || Math.floor(ttl) !== ttl) {
        return { ok: false, error: "Validity time must be a whole number of milliseconds, up to 24 hours. Nothing was sent." }
    }
    var body = { program: program, collection: collection, purpose: purpose, nonce: nonce, ttl: ttl }
    if (o.onchain) {
        var consumer = String(o.consumer || "").trim()
        if (!isValidBase58Account(consumer)) return { ok: false, error: "Add a valid consumer program id before trying on-chain use. Nothing was sent." }
        var submissionIdRaw = o.submissionId !== undefined && o.submissionId !== null
            ? o.submissionId
            : (o.submission_id !== undefined && o.submission_id !== null ? o.submission_id : "")
        var submissionId = String(submissionIdRaw).trim().toLowerCase()
        if (!HEX32_RE.test(submissionId)) return { ok: false, error: "Add a valid 64-hex submission id before trying on-chain use. Nothing was sent." }
        body.onchain = { consumer: consumer, submission_id: submissionId }
    }
    return { ok: true, body: body }
}

/** Plain-language progress line for a real Names `status.state` (or top-level terminal state). */
export function progressLine(stateName, elapsedSeconds) {
    var t = formatElapsed(elapsedSeconds)
    if (stateName === "awaiting-approval") return "Waiting for you to approve in Names Wallet…"
    if (stateName === "checking") return "Checking your NFT…"
    if (stateName === "proving") return "Proving (about 10 minutes)… " + t
    if (stateName === "sending") return "Sending…"
    if (stateName === "waiting-for-block") return "Sent; waiting for the block…"
    if (stateName === "ready") return PROOF_VERIFYING_LINE
    if (stateName === "rejected") return WALLET_ERRORS.REJECTED
    if (stateName === "expired") return WALLET_ERRORS.EXPIRED
    if (stateName === "cancelled") return WALLET_ERRORS.CANCELLED
    return "Preparing…"
}

/** Plain message when reading `membership_proof_status` itself failed (the proof may still be running). */
export function statusReadErrorLine(err) {
    if (err && err.busy) return "Names Wallet is busy. Still checking the request status…"
    if (err && err.missing) return "Could not read the status because Names Wallet is not answering. Still checking; do not start another proof while this one may be running."
    return "Could not read the request status. Still checking; do not start another proof while this one may be running."
}

/**
 * Structured status view for a Names `app_view()` record from `membership_proof_status`
 * or `cancel_membership_proof`.
 *
 * Top-level `state`: pending | approved | done | failed | cancelled | rejected | expired.
 * Nested `status.state`: awaiting-approval | checking | proving (elapsed_seconds) | sending |
 *   waiting-for-block | ready (proof) | failed (code, plain_message) | cancelled.
 *
 * A wallet `ready` reply NEVER becomes "Valid" directly: off-chain proofs enter `kind: "verifying"`
 * (`needsVerification: true`) so Main.qml checks the slot state and chain time over RPC first.
 */
export function describeStatus(record, fallbackElapsed, opts) {
    var r = record && typeof record === "object" ? record : null
    var o = (opts && typeof opts === "object") ? opts : { onchain: !!opts, provingBegan: false }
    var provingBegan = o.provingBegan === true

    if (!r) {
        return {
            kind: "status-error", badge: "Status unreadable", line: statusReadErrorLine(null),
            isProblem: true, active: true, canCancel: false, done: false, needsVerification: false,
            provingStarted: false, statusReadFailed: true, elapsedSeconds: 0, code: "", proof: null
        }
    }

    var topState = typeof r.state === "string" ? r.state : ""
    var nested = (r.status && typeof r.status === "object") ? r.status : null
    var nestedState = nested && typeof nested.state === "string" ? nested.state : ""

    // Top-level terminal outcomes that can appear even while nested status still says awaiting-approval.
    if (topState === "rejected") {
        return {
            kind: "refused", badge: "Refused", line: WALLET_ERRORS.REJECTED,
            isProblem: true, active: false, canCancel: false, done: true, needsVerification: false,
            provingStarted: false, statusReadFailed: false, elapsedSeconds: 0, code: "REJECTED", proof: null
        }
    }
    if (topState === "expired") {
        return {
            kind: "refused", badge: "Refused", line: WALLET_ERRORS.EXPIRED,
            isProblem: true, active: false, canCancel: false, done: true, needsVerification: false,
            provingStarted: false, statusReadFailed: false, elapsedSeconds: 0, code: "EXPIRED", proof: null
        }
    }
    if (topState === "cancelled" || nestedState === "cancelled") {
        return {
            kind: "refused", badge: "Cancelled",
            // A poll every few seconds can miss the start of proving, so always say it may still be sent.
            line: CANCELLED_AFTER_PROVING_LINE,
            isProblem: true, active: false, canCancel: false, done: true, needsVerification: false,
            provingStarted: false, statusReadFailed: false, elapsedSeconds: 0, code: "CANCELLED", proof: null
        }
    }

    if (nestedState === "awaiting-approval") {
        return {
            kind: "waiting", badge: "Waiting", line: progressLine("awaiting-approval", 0),
            isProblem: false, active: true, canCancel: true, done: false, needsVerification: false,
            provingStarted: false, statusReadFailed: false, elapsedSeconds: 0, code: "", proof: null
        }
    }
    if (nestedState === "checking") {
        return {
            kind: "checking", badge: "Checking", line: progressLine("checking", 0),
            isProblem: false, active: true, canCancel: true, done: false, needsVerification: false,
            provingStarted: false, statusReadFailed: false, elapsedSeconds: 0, code: "", proof: null
        }
    }
    if (nestedState === "proving") {
        var hasElapsed = nested.elapsed_seconds !== undefined && nested.elapsed_seconds !== null && !isNaN(Number(nested.elapsed_seconds))
        var secs = hasElapsed ? Math.max(0, Math.floor(Number(nested.elapsed_seconds))) : Math.max(0, Math.floor(Number(fallbackElapsed) || 0))
        return {
            kind: "proving", badge: "Proving", line: progressLine("proving", secs),
            isProblem: false, active: true, canCancel: true, done: false, needsVerification: false,
            provingStarted: true, statusReadFailed: false, elapsedSeconds: secs, code: "", proof: null
        }
    }
    if (nestedState === "sending") {
        return {
            kind: "sending", badge: "Sending", line: progressLine("sending", 0),
            isProblem: false, active: true, canCancel: false, done: false, needsVerification: false,
            provingStarted: true, statusReadFailed: false, elapsedSeconds: 0, code: "", proof: null
        }
    }
    if (nestedState === "waiting-for-block") {
        return {
            kind: "sent", badge: "Sent", line: progressLine("waiting-for-block", 0),
            isProblem: false, active: true, canCancel: false, done: false, needsVerification: false,
            provingStarted: true, statusReadFailed: false, elapsedSeconds: 0, code: "", proof: null
        }
    }
    if (nestedState === "ready") {
        var shape = validateProofShape(nested.proof)
        if (!shape.ok) {
            return {
                kind: "refused", badge: "MALFORMED", line: "MALFORMED: " + VERDICT_WORDS.MALFORMED,
                isProblem: true, active: false, canCancel: false, done: true, needsVerification: false,
                provingStarted: false, statusReadFailed: false, elapsedSeconds: 0, code: "MALFORMED", proof: null
            }
        }
        if (o.onchain) {
            return {
                kind: "unverified", badge: "Unchecked", line: PROOF_UNCHECKED_LINE,
                isProblem: false, active: false, canCancel: false, done: true, needsVerification: false,
                provingStarted: false, statusReadFailed: false, elapsedSeconds: 0, code: "", proof: shape.proof
            }
        }
        return {
            kind: "verifying", badge: "Verifying", line: PROOF_VERIFYING_LINE,
            isProblem: false, active: false, canCancel: false, done: true, needsVerification: true,
            provingStarted: false, statusReadFailed: false, elapsedSeconds: 0, code: "", proof: shape.proof
        }
    }
    if (nestedState === "failed" || topState === "failed") {
        var code = (nested && typeof nested.code === "string") ? nested.code : ""
        var rawMsg = (nested && typeof nested.plain_message === "string") ? nested.plain_message : ""
        var mapped = o.onchain
            ? onchainRefusalMessage(code, rawMsg, { afterProving: provingBegan })
            : plainError(code, rawMsg, { afterProving: provingBegan })
        var line = mapped === UNKNOWN_FAILURE_LINE ? mapped : ("Not done: " + mapped)
        return {
            kind: "refused", badge: "Refused", line: line,
            isProblem: true, active: false, canCancel: false, done: true, needsVerification: false,
            provingStarted: false, statusReadFailed: false, elapsedSeconds: 0, code: code, proof: null
        }
    }
    if (topState === "done") {
        return {
            kind: "refused", badge: "MALFORMED", line: "MALFORMED: " + VERDICT_WORDS.MALFORMED,
            isProblem: true, active: false, canCancel: false, done: true, needsVerification: false,
            provingStarted: false, statusReadFailed: false, elapsedSeconds: 0, code: "MALFORMED", proof: null
        }
    }

    // Unrecognized reply shape: treat as unreadable status, NOT as a failed proof.
    return {
        kind: "status-error", badge: "Status unreadable", line: statusReadErrorLine(null),
        isProblem: true, active: true, canCancel: false, done: false, needsVerification: false,
        provingStarted: false, statusReadFailed: true, elapsedSeconds: 0, code: "", proof: null
    }
}

/** Initial state for one proof-request session (used by Main.qml and unit tests). */
export function createRequestSession() {
    return {
        polling: false,
        verifying: false,
        needsVerification: false,
        provingBegan: false,
        statusKind: "",
        statusBadge: "",
        stage: "",
        canCancel: false,
        elapsedSeconds: 0,
        lastProof: null,
        lastVerdict: null,
        statusReadWarning: "",
        actionsEnabled: true
    }
}

/** Apply a `membership_proof_status` or `cancel_membership_proof` answer to the current session. */
export function applyPollSuccess(session, record, fallbackElapsed, onchainMode) {
    var prev = session || createRequestSession()
    var view = describeStatus(record, fallbackElapsed, {
        provingBegan: prev.provingBegan === true,
        onchain: !!onchainMode
    })
    if (view.statusReadFailed) {
        return {
            polling: true,
            verifying: false,
            needsVerification: false,
            provingBegan: prev.provingBegan === true,
            statusKind: prev.statusKind || "waiting",
            statusBadge: prev.statusBadge || "Waiting",
            stage: prev.stage || progressLine("awaiting-approval", 0),
            canCancel: prev.canCancel === true,
            elapsedSeconds: prev.elapsedSeconds || 0,
            lastProof: prev.lastProof || null,
            lastVerdict: prev.lastVerdict || null,
            statusReadWarning: view.line,
            actionsEnabled: false
        }
    }
    var began = prev.provingBegan === true || view.provingStarted === true
    var finished = view.done === true
    var needsVerify = view.needsVerification === true
    return {
        polling: !finished,
        verifying: needsVerify,
        needsVerification: needsVerify,
        provingBegan: began,
        statusKind: view.kind,
        statusBadge: view.badge,
        stage: view.line,
        canCancel: view.canCancel === true,
        elapsedSeconds: view.elapsedSeconds || 0,
        lastProof: (view.kind === "verifying" || view.kind === "unverified") ? view.proof : null,
        lastVerdict: null,
        statusReadWarning: "",
        actionsEnabled: finished && !needsVerify
    }
}

/**
 * Apply a failed `membership_proof_status` read: never fails the proof, keeps polling,
 * shows that the status could not be read, and never re-enables a second request.
 */
export function applyPollFailure(session, err) {
    var prev = session || createRequestSession()
    return {
        polling: true,
        verifying: false,
        needsVerification: false,
        provingBegan: prev.provingBegan === true,
        statusKind: prev.statusKind || "waiting",
        statusBadge: prev.statusBadge || "Waiting",
        stage: prev.stage || progressLine("awaiting-approval", 0),
        canCancel: prev.canCancel === true,
        elapsedSeconds: prev.elapsedSeconds || 0,
        lastProof: prev.lastProof || null,
        lastVerdict: prev.lastVerdict || null,
        statusReadWarning: statusReadErrorLine(err),
        actionsEnabled: false
    }
}

/**
 * Apply the off-chain verifier's real verdict (from verify.mjs verifyOffchainOnceXhr) to the session.
 * Only `verdict.name === "OK"` with a decoded on-chain `fact` produces `statusKind: "valid"`.
 * Every other outcome shows its real gate_core outcome code (`NO_FACT`, `BINDING_MISMATCH`,
 * `NOT_YET_VALID`, `EXPIRED`, `MALFORMED`, `RPC_UNAVAILABLE`, ...).
 */
export function applyVerificationResult(session, proof, verdict) {
    var prev = session || createRequestSession()
    var shape = validateProofShape(proof)
    if (!shape.ok) {
        return {
            polling: false,
            verifying: false,
            needsVerification: false,
            provingBegan: prev.provingBegan === true,
            statusKind: "refused",
            statusBadge: "MALFORMED",
            stage: "MALFORMED: " + VERDICT_WORDS.MALFORMED,
            canCancel: false,
            elapsedSeconds: 0,
            lastProof: null,
            lastVerdict: { name: "MALFORMED", code: 2, fact: null, rpc: "", error: "malformed proof shape" },
            statusReadWarning: "",
            actionsEnabled: true
        }
    }
    var v = verdict && typeof verdict === "object" ? verdict : null
    var code = (v && typeof v.name === "string" && VERDICT_WORDS[v.name]) ? v.name : "MALFORMED"
    var ok = code === "OK" && v !== null && v.fact !== null && v.fact !== undefined
    if (ok) {
        return {
            polling: false,
            verifying: false,
            needsVerification: false,
            provingBegan: prev.provingBegan === true,
            statusKind: "valid",
            statusBadge: "OK",
            stage: "OK: " + VERDICT_WORDS.OK,
            canCancel: false,
            elapsedSeconds: 0,
            lastProof: shape.proof,
            lastVerdict: v,
            statusReadWarning: "",
            actionsEnabled: true
        }
    }
    var detail = (v && typeof v.error === "string") ? v.error.trim() : ""
    var showDetail = detail !== "" && (
        code === "RPC_UNAVAILABLE"
        || detail.indexOf("no gate is pinned") >= 0
        || detail.indexOf("already used") >= 0
    )
    var line = code + ": " + VERDICT_WORDS[code] + (showDetail ? (" (" + detail + ")") : "")
    return {
        polling: false,
        verifying: false,
        needsVerification: false,
        provingBegan: prev.provingBegan === true,
        statusKind: "refused",
        statusBadge: code,
        stage: line,
        canCancel: false,
        elapsedSeconds: 0,
        lastProof: shape.proof,
        lastVerdict: v || { name: code, code: CODES.indexOf(code), fact: null, rpc: "", error: detail },
        statusReadWarning: "",
        actionsEnabled: true
    }
}

/** One-line summary of a proof + optional verdict, without revealing the NFT or account. */
export function proofLine(proof, verdict) {
    var shape = validateProofShape(proof)
    if (!shape.ok) return "MALFORMED: " + VERDICT_WORDS.MALFORMED
    var passPart = " Pass id " + shape.proof.slot.slice(0, 8) + "…; no NFT or account is revealed."
    if (verdict && typeof verdict === "object" && typeof verdict.name === "string" && VERDICT_WORDS[verdict.name]) {
        return verdict.name + ": " + VERDICT_WORDS[verdict.name] + passPart
    }
    return PROOF_UNCHECKED_LINE + passPart
}

/**
 * What the pass card shows.
 * - With a verified `verdict` (`verdict.name === "OK"` + `verdict.fact`): shows `Valid (OK)`,
 *   what it establishes (collection + on-chain expiry), what it does not reveal, and the RPC trust note.
 * - With a non-OK `verdict`: shows the exact outcome code (`NO_FACT`, `BINDING_MISMATCH`,
 *   `NOT_YET_VALID`, `EXPIRED`, `MALFORMED`, `RPC_UNAVAILABLE`, ...), establishes nothing, and the trust/error note.
 * - Without a `verdict`: stays neutral and never reports "Valid".
 */
export function describePass(proof, collectionLabel, verdict, rpcUrl) {
    var shape = validateProofShape(proof)
    var doesNotReveal = "Which NFT you hold, which account holds it, your balances, or your other NFTs."
    if (!shape.ok) {
        return {
            shapeValid: false,
            verified: false,
            outcomeCode: "MALFORMED",
            headline: "MALFORMED",
            statusLine: "MALFORMED: " + VERDICT_WORDS.MALFORMED,
            establishes: "Nothing: the proof was not accepted.",
            collectionLabel: String(collectionLabel || ""),
            passIdShort: "",
            passIdFull: "",
            windowLine: "",
            reveals: "",
            doesNotReveal: doesNotReveal,
            onchainLine: "",
            trustNote: "The wallet reply did not match the expected pass shape."
        }
    }
    var p = shape.proof
    var v = verdict && typeof verdict === "object" ? verdict : null
    var hasVerdict = v !== null && typeof v.name === "string" && !!VERDICT_WORDS[v.name]
    var code = hasVerdict ? v.name : ""
    var isOk = hasVerdict && code === "OK" && v.fact !== null && v.fact !== undefined
    var nb = (isOk && v.fact.notBefore) ? v.fact.notBefore : p.not_before
    var exp = (isOk && v.fact.expiresAt) ? v.fact.expiresAt : p.expires_at
    var fromText = formatUtcTime(nb)
    var untilText = formatUtcTime(exp)
    var hasAct = typeof p.act_tx_hash === "string" && p.act_tx_hash.length > 0
    var rpc = String(rpcUrl || (v && v.rpc) || "").trim()
    var colText = String(collectionLabel || "").trim()
    var reveals = hasAct
        ? "A pass id, when it starts and ends, and the public acting account you chose in Names."
        : "A pass id and when it starts and ends. Two apps shown this pass id can tell it is the same holder, not who you are."

    if (!hasVerdict) {
        return {
            shapeValid: true,
            verified: false,
            outcomeCode: "",
            headline: "Proof sent (not checked on chain)",
            statusLine: PROOF_UNCHECKED_LINE,
            establishes: "Not checked on chain yet.",
            collectionLabel: colText,
            passIdShort: shortId(p.slot),
            passIdFull: p.slot,
            windowLine: fromText && untilText ? (fromText + " to " + untilText) : "",
            reveals: reveals,
            doesNotReveal: doesNotReveal,
            onchainLine: hasAct ? ("Act tx reported by Names (" + shortId(p.act_tx_hash) + "); not checked on chain by this app.") : "",
            trustNote: "This pass has not been checked against the chain RPC yet."
        }
    }

    var detail = (typeof v.error === "string") ? v.error.trim() : ""
    var trustNote
    if (code === "RPC_UNAVAILABLE") {
        trustNote = rpc !== ""
            ? ("Could not read " + rpc + (detail !== "" ? (" (" + detail + ")") : "") + ".")
            : (detail !== "" ? detail : "No RPC URL configured for this network.")
    } else if (detail.indexOf("no gate is pinned") >= 0) {
        trustNote = "No gate program id is pinned in networks.mjs yet, so this app refused to accept the proof."
    } else if (detail.indexOf("already used") >= 0) {
        trustNote = "This nonce was already consumed in this session, so the proof was refused without querying the RPC."
    } else if (rpc !== "") {
        trustNote = "Read from " + rpc + ". That RPC is trusted for this answer: LEZ block headers carry no state root, so this app cannot independently prove the RPC's answer."
    } else {
        trustNote = "Checked against the pinned gate parameters."
    }

    return {
        shapeValid: true,
        verified: isOk,
        outcomeCode: code,
        headline: isOk ? "Valid (OK)" : code,
        statusLine: code + ": " + VERDICT_WORDS[code],
        establishes: isOk
            ? ("Holder of " + (colText !== "" ? colText : "this collection") + (untilText !== "" ? (", until " + untilText) : "") + ".")
            : "Nothing: the proof was not accepted.",
        collectionLabel: colText,
        passIdShort: shortId(p.slot),
        passIdFull: p.slot,
        windowLine: fromText && untilText ? (fromText + " to " + untilText) : "",
        reveals: reveals,
        doesNotReveal: doesNotReveal,
        onchainLine: hasAct ? ("Act tx reported by Names (" + shortId(p.act_tx_hash) + ").") : "",
        trustNote: trustNote
    }
}

/**
 * Which numbered step of the door guide is current: 1 ask, 2 approve, 3 verify the pass.
 * A busy call, waiting request, or in-flight RPC check holds the person on step 2; a checked pass moves to 3.
 */
export function doorStep(v) {
    if (v.proofChecked || v.proofReturned || v.proofReady) return 3
    if (v.waiting || v.busy || v.verifying) return 2
    return 1
}

/** The "How it works" steps: verb + object labels, plain help, one marked as current. */
export function doorSteps(step) {
    var rows = [
        { n: 1, text: "Ask for a proof",
          detail: "Names Wallet asks you to prove you hold an NFT of the collection. This app never sees your account or which NFT you use." },
        { n: 2, text: "Approve in the wallet",
          detail: "The wallet shows what becomes public: a pass id and when it starts and ends. Proving takes about 10 minutes; you come back here after." },
        { n: 3, text: "Verify your pass",
          detail: "This app reads the pass slot and chain time from the network RPC and checks the binding and window itself, showing the real outcome code." }
    ]
    return rows.map(function(row) {
        return { n: row.n, text: row.text, detail: row.detail,
            state: row.n < step ? "done" : row.n === step ? "now" : "later" }
    })
}

/** Immediate button label while a proof request or RPC check is running. */
export function buttonBusyLabel(statusKind, elapsedSeconds) {
    if (statusKind === "verifying") return "Checking on chain…"
    if (statusKind === "proving") return "Proving… " + formatElapsed(elapsedSeconds)
    if (statusKind === "checking") return "Checking…"
    if (statusKind === "sending") return "Sending…"
    if (statusKind === "sent") return "Waiting for block…"
    if (statusKind === "waiting") return "Waiting in Names…"
    return "Preparing…"
}

/** A plain stage or verified OK stays in normal/good ink; only a real problem or refusal code is red. */
export function isProblem(line) {
    return /^(Not done:|Not finished\.|Could not |You declined|The request expired|The request was refused|Cancelled in Names|The wallet |Names Wallet (is busy|does not support|didn't answer)|This account holds|The account paying|Your account changed|The proof landed|This computer does not|The membership gate|The proven transaction|That NFT program|No proof:|Not a proof:|Not for this use:|Not valid yet:|Expired:|Not authorised:|Not a member:|NO_FACT:|MALFORMED:|BINDING_MISMATCH:|NOT_YET_VALID:|EXPIRED:|NOT_AUTHORIZED:|RPC_UNAVAILABLE:|NOT_A_MEMBER:)/.test(String(line || ""))
}

/** A short id for a heading; the full value stays in Technical details. */
export function shortId(id) {
    var s = String(id || "")
    return s.length <= 12 ? s : s.slice(0, 8) + "…"
}
