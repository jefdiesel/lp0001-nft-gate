// SPDX-License-Identifier: MIT OR Apache-2.0
// Plain words for every code a members gate can give, and for each step while it waits.
// Each says what the person sees and what to do next. {wallet} is the wallet app the person
// opens ("Logos Pioneers"), {walletName} the wallet's own name ("Logos Pioneers Wallet"),
// {collection} the collection's name ("Logos Pioneers"), {topupApp} the app with the Get a top-up
// button for test LEZ (Logos Pioneers, the first wallet in network.mjs).
// Plain JavaScript for Qt's engine: var, no arrow functions, no optional chaining, no spread.

import { NETWORK, WALLETS } from "./network.mjs"

export var DEFAULT_NAMES = {
    wallet: WALLETS[0].label,
    walletName: WALLETS[0].display_name,
    collection: NETWORK.collectionName,
    topupApp: WALLETS[0].label
}

export var WORDS = {
    // Finding the wallet (check)
    CHECKING: "Looking for your wallet…",
    READY: "{walletName} found. Ready.",
    NO_WALLET: "No wallet found. Install {wallet} from Basecamp's package list, then open this app again.",
    NEEDS_PROVER: "Your wallet needs its proving tools (one download). Open {wallet} to install them.",
    PROVER_INSTALLING: "{wallet} is downloading its proving tools. Try again when it has finished.",
    WRONG_NETWORK: "Your wallet is on another network than this app. Update {wallet} and this app, then try again.",
    UNSUPPORTED: "Update {wallet}: this version can't prove membership for other apps yet.",
    UNSUPPORTED_COLLECTION: "{wallet} can't prove membership of this collection yet.",

    // This app, or talking to the wallet
    NO_BACKEND: "This app is still starting. Wait a moment, then try again.",
    APP_SETUP: "This app isn't set up to ask for a proof. Tell the app's maker.",
    WALLET_BUSY: "{wallet} is busy. Try again in a moment.",
    WALLET_UNCLEAR: "{wallet} didn't answer, so it may have your request. Look in {wallet} before asking again.",
    NO_ANSWER: "{wallet} stopped answering. Open it to see your request, then try again.",
    REFUSED: "{wallet} turned the request down. Try again, or update {wallet}.",

    // What the wallet answered
    REJECTED: "You said no in {wallet}. Nothing was proved.",
    REQUEST_EXPIRED: "Nobody approved the request within 10 minutes, so {wallet} dropped it. Ask again.",
    CANCELLED: "You stopped the request. Nothing was proved.",
    PROVER_MISSING: "Your wallet needs its proving tools (one download). Open {wallet} to install them, then try again.",
    NOT_A_MEMBER: "Your wallet has no {collection} NFT to prove with. Claim one in {wallet} first.",
    FEE_RESERVE: "Your wallet doesn't have enough test LEZ for the network fee. Press Get a top-up in {topupApp}, then try again.",
    ACCOUNT_BUSY: "Your wallet is busy with another task. Wait until it has finished, then try again.",
    PROVER_OUT_OF_MEMORY: "This computer ran out of memory while proving. Close other apps, then try again.",
    RPC_UNREACHABLE: "Your wallet couldn't reach the network. Check your internet connection, then try again.",
    OUT_OF_WINDOW: "The proof reached the network too late to use. Try again.",
    NOT_STARTED: "Your wallet stopped before it started proving. Try again.",
    NOT_KEPT: "Your wallet lost track of the proof. Try again.",
    GATE_NOT_PINNED: "{wallet} isn't set up for these proofs yet. Update it, then try again.",
    UNEXPECTED_OUTCOME: "{wallet} stopped because something looked wrong. Nothing was proved. Try again.",
    PROOF_ON_ITS_WAY: "An earlier proof from your wallet is still on its way. Wait a minute, then try again.",
    WALLET_FAILED: "{wallet} couldn't make the proof. Try again.",

    // Checking a pass on the network (verify)
    OK: "Valid. You hold an NFT of {collection}.",
    NO_FACT: "No proof for this pass was found on the network. Ask again.",
    MALFORMED: "This pass couldn't be read. Ask again.",
    BINDING_MISMATCH: "This proof was made for another app or use, so it can't be used here. Ask again.",
    REPLACED: "Replaced by a newer proof from your wallet. Ask again.",
    NOT_YET_VALID: "This pass hasn't started yet. Check again in a few minutes.",
    EXPIRED: "Your pass has ended. Ask again for a new one.",
    RPC_UNAVAILABLE: "Couldn't reach the network to check the pass. Check your internet connection, then try again.",
    // On-chain use only (v2): an app's own checks never give this
    NOT_AUTHORIZED: "The account that acted didn't sign, so this isn't accepted."
}

/// Words for a code nobody knows yet.
export var FALLBACK = "Something went wrong. Try again."

/// A wallet's own codes that a gate gives under a broader one (e.code), with words of their
/// own; e.detail keeps the wallet's code. Logos Pioneers core 0.7.0 refuses a request with
/// BAD_REQUEST, TOO_MANY_REQUESTS or UNKNOWN_CALLER, and ends one with NOT_LANDED or INTERNAL.
export var WALLET_CODE_AS = {
    BAD_REQUEST: "REFUSED",
    TOO_MANY_REQUESTS: "REFUSED",
    UNKNOWN_CALLER: "REFUSED",
    NOT_LANDED: "WALLET_FAILED",
    INTERNAL: "WALLET_FAILED"
}
export var WALLET_WORDS = {
    BAD_REQUEST: "{wallet} couldn't read this app's request, so nothing was asked. Tell the app's maker.",
    TOO_MANY_REQUESTS: "This app already has requests waiting in {wallet}. Answer them there, or wait 10 minutes, then try again.",
    UNKNOWN_CALLER: "{wallet} couldn't tell which app is asking, so nothing was asked. Tell the app's maker.",
    NOT_LANDED: "Your wallet sent the proof, but it never reached the network, so it can't be used. Try again.",
    INTERNAL: "Something went wrong inside {wallet}, so nothing was proved. Wait a minute, then try again."
}

/// The steps while a request is open.
export var STEPS = {
    "awaiting-approval": "Waiting for you in {wallet}…",
    "needs-prover": "{wallet} needs its proving tools first. Install them there, then approve.",
    "checking": "{wallet} is getting ready…",
    "proving": "Proving on this computer · about 8 min",
    "proving-minutes": "Proving on this computer · {minutes} min of about 8",
    "proving-long": "Proving on this computer · {minutes} min (it can take longer)",
    "sending": "Sending the proof…",
    // The proof went out; the wallet waits for it to reach a block (Logos Pioneers core 0.7.0
    // says so as soon as it is sent).
    "waiting-for-block": "Sent · waiting for a block",
    "verifying": "Checking the proof…",
    "working": "{wallet} is working on it…"
}

/// What a pass never shows the app.
export var HIDES = ["Which NFT", "Which account holds it", "Your balances"]

/// The codes, in the order above.
export var CODES = Object.keys(WORDS)

function fill(text, names) {
    var n = names || {}
    var out = String(text)
    var keys = ["walletName", "wallet", "collection", "topupApp", "minutes"]
    for (var i = 0; i < keys.length; i++) {
        var k = keys[i]
        var v = n[k] !== undefined && n[k] !== null && String(n[k]) !== "" ? String(n[k]) : DEFAULT_NAMES[k]
        if (v === undefined) continue
        out = out.split("{" + k + "}").join(v)
    }
    return out
}

/// Plain words for any code. `names` (optional): {wallet, walletName, collection}.
export function words(code, names) {
    var c = String(code || "")
    var text = Object.prototype.hasOwnProperty.call(WORDS, c) ? WORDS[c] : FALLBACK
    return fill(text, names)
}

/// Words for a failure given as `code` because of the wallet's own `walletCode`: its own words
/// when WALLET_WORDS has them for that code, else the code's.
export function walletWords(code, walletCode, names) {
    var w = String(walletCode || "")
    if (Object.prototype.hasOwnProperty.call(WALLET_WORDS, w) && WALLET_CODE_AS[w] === String(code || "")) {
        return fill(WALLET_WORDS[w], names)
    }
    return words(code, names)
}

/// The line for one step while a request is open (`elapsedSeconds` while proving).
export function step(stage, elapsedSeconds, names) {
    var s = String(stage || "")
    if (s.indexOf("proving") === 0) {
        var minutes = Math.floor(Math.max(0, Number(elapsedSeconds) || 0) / 60)
        var n = {}
        var src = names || {}
        for (var k in src) n[k] = src[k]
        n.minutes = String(minutes)
        if (minutes < 1) return fill(STEPS.proving, n)
        if (minutes <= 8) return fill(STEPS["proving-minutes"], n)
        return fill(STEPS["proving-long"], n)
    }
    var text = Object.prototype.hasOwnProperty.call(STEPS, s) ? STEPS[s] : STEPS.working
    return fill(text, names)
}

function two(n) { return (n < 10 ? "0" : "") + String(n) }

/// "14:00", "tomorrow 14:00" or "Mon 3 Jan 14:00" for a time in Unix ms (local time).
export function until(ms, nowMs) {
    var d = new Date(Number(ms))
    var hm = two(d.getHours()) + ":" + two(d.getMinutes())
    var now = new Date(nowMs === undefined || nowMs === null ? Date.now() : Number(nowMs))
    var dayStart = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()
    var dayMs = 86400000
    var t = d.getTime()
    if (t >= dayStart && t < dayStart + dayMs) return hm
    if (t >= dayStart + dayMs && t < dayStart + 2 * dayMs) return "tomorrow " + hm
    var days = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
    var months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
    return days[d.getDay()] + " " + String(d.getDate()) + " " + months[d.getMonth()] + " " + hm
}

/// "Valid. You hold an NFT of Logos Pioneers. Until 14:00."
export function validLine(collectionName, validUntil, nowMs) {
    var u = until(validUntil, nowMs)
    return words("OK", { collection: collectionName }) + " Until " + u + "."
}

/// "You hold an NFT of Logos Pioneers"
export function proves(collectionName) {
    return "You hold an NFT of " + (collectionName ? String(collectionName) : DEFAULT_NAMES.collection)
}
