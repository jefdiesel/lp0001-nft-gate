// SPDX-License-Identifier: MIT OR Apache-2.0
// Members gate (LP-0001): ask the person's wallet for a private proof that they hold an NFT of
// a collection, and check that proof in this app's own code, with this app's own chain reads.
// MembersGate.qml wraps this file for QML; plain JavaScript can use it directly:
//
//     import * as Gate from "gate/gate.mjs"
//     var g = Gate.create({ bridge: logos, backend: backend, app: "my_club_ui", later: runLater })
//     g.check(function(w) { line.text = w.words })
//     g.prove({ purpose: "Open the members' lounge", ttl: "1h" }, {
//         progress: function(p) { line.text = p.words },
//         done: function(pass) { showLounge(pass) },
//         failed: function(e) { line.text = e.words }
//     })
//
// What it does for the app:
// - finds a wallet that can prove (Logos Pioneers first, then Names), asking for no account;
// - gets a fresh random number from the app's backend, asks the wallet, brings the wallet
//   forward, follows the request, and verifies the proof before saying "valid";
// - verifies through the app's own `rpc(method, params)` backend call, never the wallet's;
// - keeps a pass until it ends when asked to (`remember`), and says when it ends.
// The app never handles nonces, context, binding, slot, gate id, RPC URLs or request ids.
//
// The wallet side goes through the Names Wallet SDK 1.1 (wallet-sdk.mjs, unchanged):
// get_config, request_membership_proof, membership_proof_status, cancel_membership_proof.
// Plain JavaScript for Qt's engine: var, no arrow functions, no optional chaining, no spread,
// and every module-call argument is text.

import * as SDK from "./wallet-sdk.mjs"
import * as Verify from "./verify.mjs"
import * as Words from "./words.mjs"
import { NETWORK, COLLECTIONS, WALLETS } from "./network.mjs"
import * as Stub from "./stub.mjs"

export var VERSION = "0.2.0"

/// `state` while finding a wallet (check), then while asking (prove).
export var CHECK_STATES = ["checking", "no_wallet", "needs_prover", "wrong_network", "unsupported", "ready"]
export var STATES = ["checking", "no_wallet", "needs_prover", "wrong_network", "unsupported", "ready", "asking", "proving", "valid", "failed"]
/// How long a pass lasts.
export var TTLS = { "1h": 3600000, "6h": 21600000, "24h": 86400000 }
/// How often an open request is read (ms); faster in practice mode.
export var POLL_MS = 3000
export var PRACTICE_POLL_MS = 1000
/// How many more times a fresh proof is read from the chain when the read fails or finds
/// nothing yet (one poll apart).
export var CHAIN_RETRIES = 5
/// How long each wallet gets to answer get_config when finding one (ms). Basecamp has no call
/// that says whether a module is installed: it answers a call to a missing one only when this
/// runs out, with {"error":"timeout"}. So with no wallet installed, "No wallet found" comes
/// after this long. An installed wallet that is still starting has this long to answer.
export var PROBE_MS = 30000
/// Once a wallet says it is ready, how long the ones listed before it still get (ms).
export var READY_WAIT_MS = 3000
export var MAX_PURPOSE = 120
export var CODES = Words.CODES
export var HIDES = Words.HIDES
export var SCENARIOS = Stub.SCENARIOS

/// Plain words for any code (Gate.words("REJECTED")).
export function words(code, names) { return Words.words(code, names) }

var HEX64 = /^[0-9a-f]{64}$/
var CONTROL = /[\u0000-\u001f\u007f-\u009f]/
// Bidirectional embeddings, overrides and isolates, which Logos Pioneers refuses in a purpose:
// a sheet would show the words in another order than the ones the proof is bound to.
var BIDI = /[\u202a-\u202e\u2066-\u2069]/
// A wallet's refusal text that starts with its code ("BAD_REQUEST: …").
var LEADING_CODE = /^\s*([A-Z][A-Z_]{2,40}):/
var KEY = "members-gate/v1/pass/"
// The codes a wallet's request can end with; any other ends as WALLET_FAILED.
var WALLET_CODES = ["UNSUPPORTED_COLLECTION", "PROVER_MISSING", "NOT_A_MEMBER", "FEE_RESERVE", "ACCOUNT_BUSY",
    "PROVER_OUT_OF_MEMORY", "RPC_UNREACHABLE", "OUT_OF_WINDOW", "NOT_STARTED", "NOT_KEPT", "GATE_NOT_PINNED",
    "UNEXPECTED_OUTCOME", "PROOF_ON_ITS_WAY"]
// A kept pass that checks out as one of these has ended; any other answer (no network, say)
// keeps it to check again later.
var ENDS_PASS = ["EXPIRED", "REPLACED", "NO_FACT", "MALFORMED", "BINDING_MISMATCH"]
// With no wallet ready, the finding nearest to ready is shown.
var RANK = { NEEDS_PROVER: 1, PROVER_INSTALLING: 1, UNSUPPORTED_COLLECTION: 2, WRONG_NETWORK: 3, UNSUPPORTED: 4, NO_WALLET: 5 }

function isObject(x) { return x !== null && typeof x === "object" }
function has(list, x) { return list.indexOf(x) >= 0 }
function errText(e) { return String(e && e.message ? e.message : e) }
function noop() {}

function parsed(text) {
    var v = text
    for (var i = 0; i < 2 && typeof v === "string"; i++) {
        try { v = JSON.parse(v) } catch (e) { break }
    }
    return v
}

function codePoints(text) {
    var n = 0
    for (var i = 0; i < text.length; i++) {
        var c = text.charCodeAt(i)
        if (c < 0xdc00 || c > 0xdfff) n++
    }
    return n
}

/// Basecamp's own answer when nothing came back in time: {"error":"timeout"} (with the module
/// and method), never a wallet's reply, which is {success, value, error}.
function timedOut(raw) {
    var v = parsed(raw)
    return isObject(v) && v.error === "timeout" && v.success === undefined && v.value === undefined
}

function minor(version) {
    var parts = String(version || "").split(".")
    var m = parseInt(parts.length > 1 ? parts[1] : "0", 10)
    return isFinite(m) ? m : 0
}

/// A 64-hex nonce from the backend's answer: the text itself, JSON text, or {"nonce": "..."}.
function nonceOf(text) {
    var t = typeof text === "string" ? text.trim().toLowerCase() : ""
    if (HEX64.test(t)) return t
    var v = parsed(text)
    if (typeof v === "string") v = v.trim().toLowerCase()
    if (isObject(v) && typeof v.nonce === "string") v = v.nonce.trim().toLowerCase()
    return typeof v === "string" && HEX64.test(v) ? v : ""
}

/// The five fields of a ready proof, checked; null when any is missing or wrong. Other fields
/// a wallet adds are dropped.
export function canonicalProof(p) {
    if (!isObject(p)) return null
    var gate = typeof p.gate === "string" ? p.gate.trim() : ""
    var slot = typeof p.slot === "string" ? p.slot.trim().toLowerCase() : ""
    var tx = typeof p.tx_hash === "string" ? p.tx_hash.trim().toLowerCase() : ""
    var nb = p.not_before
    var exp = p.expires_at
    if (gate === "" || !HEX64.test(slot) || !HEX64.test(tx)) return null
    if (typeof nb !== "number" || typeof exp !== "number" || Math.floor(nb) !== nb || Math.floor(exp) !== exp) return null
    if (nb < 0 || exp <= nb || exp > 9007199254740991) return null
    try { Verify.b58decode32(gate) } catch (e) { return null }
    return { gate: gate, slot: slot, not_before: nb, expires_at: exp, tx_hash: tx }
}

/// Where an open request stands, from the wallet's record (docs/WALLET-INTEGRATION.md):
/// {open, stage, elapsed, needsProver} while open, {proof} when ready, {code, detail} at an end.
export function readRecord(rec) {
    var r = isObject(rec) ? rec : {}
    var top = String(r.state || "")
    var st = isObject(r.status) ? r.status : {}
    // The nested state; a record without one gives its stage at the top.
    var ss = String(st.state || (top !== "pending" && top !== "approved" && top !== "done" ? top : ""))
    var check = String(r.check || st.check || "")
    if (top === "rejected" || ss === "rejected") return { code: "REJECTED", detail: "" }
    if (top === "expired" || ss === "expired") return { code: "REQUEST_EXPIRED", detail: "" }
    if (top === "cancelled" || ss === "cancelled") return { code: "CANCELLED", detail: "" }
    if (top === "failed" || ss === "failed") {
        var c = String(st.code || r.error_code || "")
        var said = typeof st.plain_message === "string" ? st.plain_message.replace(/[\u0000-\u001f\u007f]/g, " ").slice(0, 200) : ""
        // NOT_LANDED and INTERNAL (Words.WALLET_CODE_AS) end as WALLET_FAILED with words of their own.
        return { code: has(WALLET_CODES, c) ? c : "WALLET_FAILED", detail: c + (said ? ": " + said : ""), walletCode: c }
    }
    if (ss === "ready" || top === "done") {
        var proof = canonicalProof(st.proof)
        return proof ? { proof: proof } : { code: "MALFORMED", detail: "the wallet's ready proof is incomplete" }
    }
    if (top === "pending" || ss === "awaiting-approval") {
        return { open: true, stage: "awaiting-approval", elapsed: 0, needsProver: check === "needs_prover" || check === "downloading_prover" }
    }
    var stages = ["checking", "proving", "sending", "waiting-for-block"]
    if (top === "approved" || has(stages, ss)) {
        var secs = typeof st.elapsed_seconds === "number" && st.elapsed_seconds >= 0 ? Math.floor(st.elapsed_seconds) : 0
        return { open: true, stage: has(stages, ss) ? ss : "working", elapsed: secs, needsProver: false }
    }
    return { code: "WALLET_FAILED", detail: "unknown request state " + top }
}

// Basecamp's bridge (`logos`) and this app's backend (the `.rep` replica: rpc, nonce, keep,
// recall), as the calls this file needs. Explicit options.rpc / nonce / keep / recall win.
function basecampHost(o, app, later) {
    var bridge = o.bridge || null
    function backend() {
        if (o.backend) return o.backend
        if (bridge && typeof bridge.module === "function" && app !== "") {
            try { return bridge.module(app) } catch (e) { return null }
        }
        return null
    }
    function backendReady() {
        if (!bridge || typeof bridge.isViewModuleReady !== "function") return true
        try { return bridge.isViewModuleReady(app) === true } catch (e) { return false }
    }
    // One backend call: done(errorOrNull, text). A replica's pending reply is followed with
    // bridge.watch; a backend that answers at once (tests, plain JS) gives its value.
    function ask(method, args, done) {
        var b = backend()
        if (!b || typeof b[method] !== "function" || !backendReady()) {
            done("this app's backend isn't running", null)
            return
        }
        var a = SDK.textArgs(args)
        var settled = false
        function once(e, text) {
            if (settled) return
            settled = true
            done(e, text)
        }
        var pending
        try {
            if (a.length === 0) pending = b[method]()
            else if (a.length === 1) pending = b[method](a[0])
            else pending = b[method](a[0], a[1])
        } catch (e1) {
            once(errText(e1), null)
            return
        }
        if (isObject(pending) && bridge && typeof bridge.watch === "function") {
            try {
                bridge.watch(pending, function(text) { once(null, text) }, function(e2) { once(String(e2), null) })
            } catch (e3) {
                once(errText(e3), null)
            }
            return
        }
        once(null, pending)
    }
    return {
        call: function(module, method, args, callback, ms) {
            if (!bridge) return false
            if (typeof bridge.callModuleAsync === "function") {
                bridge.callModuleAsync(module, method, args, callback, ms || 30000)
                return true
            }
            if (typeof bridge.callModule !== "function") return false
            later(function() {
                var raw
                try { raw = bridge.callModule(module, method, args) } catch (e) { raw = "" }
                callback(raw)
            }, 0)
            return true
        },
        open: function(appName) {
            if (bridge && typeof bridge.request === "function" && appName) {
                bridge.request("basecamp.apps.launch", { app: appName }, noop)
            }
        },
        rpc: typeof o.rpc === "function" ? o.rpc : function(method, params, done) {
            ask("rpc", [method, JSON.stringify(params)], function(e, text) {
                if (e) { done(e, null); return }
                var r = parsed(text)
                if (!isObject(r)) { done("the backend's answer couldn't be read", null); return }
                if (r.error) {
                    done(typeof r.error === "string" ? r.error : (r.error.message ? String(r.error.message) : JSON.stringify(r.error)), null)
                    return
                }
                if (!("result" in r)) { done("the backend's answer has no result", null); return }
                done(null, r.result)
            })
        },
        nonce: typeof o.nonce === "function" ? o.nonce : function(done) {
            ask("nonce", [], function(e, text) { done(e, e ? "" : nonceOf(text)) })
        },
        keep: typeof o.keep === "function" ? o.keep : function(key, value) {
            ask("keep", [key, value], noop)
        },
        recall: typeof o.recall === "function" ? o.recall : function(key, done) {
            ask("recall", [key], function(e, text) { done(e || text === null || text === undefined ? "" : String(text)) })
        }
    }
}

/// One members gate. options:
///   app          this app's module name: metadata.json "name" (the wallet binds the proof to it)
///   collection   the collection's definition id (default: Logos Pioneers)
///   purpose, ttl defaults for prove() ("1h", "6h" or "24h")
///   remember     keep the pass until it ends, and check it again on check()
///   bridge       Basecamp's `logos`; backend: the app's backend (default bridge.module(app))
///   later(f, ms) runs f once after ms (QML: a Timer; MembersGate.qml gives one)
///   practice     "" (real), true or a Stub.SCENARIOS name: a pretend wallet and chain
///   changed(g), onPassed(pass), onFailed(e), onEnded(e)   notifications
/// Also, for tests and other hosts: rpc(method, params, done), nonce(done), keep(key, value),
/// recall(key, done), now(), pollMs, wallets, network.
export function create(options) {
    var o = options || {}
    var app = String(o.app || "").trim()
    var net = o.network || NETWORK
    var collection = String(o.collection || "").trim() || net.collection
    var collectionName = COLLECTIONS[collection] || (collection === net.collection ? net.collectionName : "") || "this collection"
    var scenario = o.practice === true ? "approve" : (typeof o.practice === "string" ? o.practice : "")
    var now = typeof o.now === "function" ? o.now : function() { return Date.now() }
    var later = typeof o.later === "function" ? o.later
        : (typeof setTimeout === "function" ? function(f, ms) { setTimeout(f, ms) } : null)
    var run = later ? later : function(f) { f() }
    var stub = scenario !== "" ? Stub.create({ scenario: scenario, app: app, later: run, now: now, network: net }) : null
    var host = basecampHost(stub ? { bridge: stub.bridge, backend: stub.backend } : o, app, run)
    var pollMs = typeof o.pollMs === "number" && o.pollMs > 0 ? o.pollMs : (stub ? PRACTICE_POLL_MS : POLL_MS)
    var candidates = Array.isArray(o.wallets) && o.wallets.length ? o.wallets : WALLETS
    var sdk = SDK.create({ call: host.call, later: run, open: host.open })
    var key = (stub ? "practice/" : "") + KEY + collection

    var g = {
        version: VERSION,
        app: app,
        collection: collection,
        collectionName: collectionName,
        practice: stub !== null,
        scenario: stub ? stub.scenario : "",
        state: "checking",
        code: "CHECKING",
        words: "",
        stage: "",
        elapsed: 0,
        pass: null,
        wallet: "",
        walletName: "",
        walletLabel: ""
    }
    var found = null
    var request = null
    var runs = 0
    var endToken = 0
    var usedNonces = {}
    // The wallets whose last get_config timed out (most likely not installed).
    var silent = {}

    function names() {
        return {
            wallet: g.walletLabel || candidates[0].label,
            walletName: g.walletName || candidates[0].display_name,
            collection: collectionName
        }
    }
    function changed() { if (typeof o.changed === "function") o.changed(g) }
    function set(state, code, line) {
        g.state = state
        g.code = code
        g.words = line !== undefined ? line : Words.words(code, names())
        changed()
    }
    function emit(name, arg) { if (typeof o[name] === "function") o[name](arg) }
    function snapshot() {
        return { state: g.state, code: g.code, words: g.words, stage: g.stage, elapsed: g.elapsed, wallet: g.walletName }
    }
    function current(n) { return request !== null && request.run === n }
    g.words = Words.words("CHECKING", names())

    // ── Which wallet can prove (no account access is asked for) ──

    function judge(cand, config) {
        var d = SDK.declared(cand.module, config)
        var w = { module: cand.module, app: d && d.app ? d.app : cand.app, display_name: cand.display_name, label: cand.label }
        function out(state, code) { return { state: state, code: code, wallet: w } }
        if (!d || !SDK.speaks(d.version) || minor(d.version) < 1) return out("unsupported", "UNSUPPORTED")
        var features = config && Array.isArray(config.features) ? config.features : []
        if (!has(features, "membership_proof")) return out("unsupported", "UNSUPPORTED")
        // The zone id, never the channel: the wallet binds proofs to it.
        var zone = isObject(config.zone) && config.zone.zone_id ? String(config.zone.zone_id).toLowerCase() : ""
        if (zone === "") return out("unsupported", "UNSUPPORTED")
        if (zone !== String(net.zoneId).toLowerCase()) return out("wrong_network", "WRONG_NETWORK")
        var mp = isObject(config.membership_proof) ? config.membership_proof : null
        if (!mp || typeof mp.gate !== "string" || !Array.isArray(mp.collections) || typeof mp.prover !== "string") {
            return out("unsupported", "UNSUPPORTED")
        }
        if (mp.gate !== net.gate) return out("wrong_network", "WRONG_NETWORK")
        if (!has(mp.collections, collection)) return out("unsupported", "UNSUPPORTED_COLLECTION")
        if (mp.prover === "ready") return out("ready", "READY")
        if (mp.prover === "installing") return out("needs_prover", "PROVER_INSTALLING")
        return out("needs_prover", "NEEDS_PROVER")
    }

    // One wallet's get_config: done(true, config) with its answer; done(false, null, true) when
    // Basecamp's timeout answered (nothing came back); done(false, null, false) when it isn't
    // there or said no. A busy or unclear answer is asked again, as the SDK does; the timeout
    // is not, since it's all a module that isn't installed ever gives.
    function probe(module, tries, done) {
        var over = false
        function once(ok, config, quiet) {
            if (over) return
            over = true
            done(ok, config, quiet)
        }
        var asked = host.call(module, "get_config", [], function(raw) {
            var quiet = timedOut(raw)
            if (over) {
                if (!quiet) delete silent[module]
                return
            }
            if (quiet) { once(false, null, true); return }
            var r = SDK.reply(raw)
            if (r.ok) { once(true, r.value, false); return }
            if ((r.busy || r.unclear) && tries < SDK.RETRIES) {
                over = true
                run(function() { probe(module, tries + 1, done) }, SDK.RETRY_MS * (tries + 1))
                return
            }
            once(false, null, false)
        }, PROBE_MS)
        if (asked === false) { once(false, null, false); return }
        // In case a bridge never answers at all.
        run(function() { once(false, null, true) }, PROBE_MS + 2000)
    }

    // Every wallet is asked at once. The first one in order that is ready is used as soon as
    // every one before it has answered (or READY_WAIT_MS after it said ready); with none ready,
    // the finding nearest to ready, once all have answered. A wallet that timed out last time
    // isn't waited for again while another has answered.
    function findWallet(done) {
        var n = candidates.length
        var answers = []
        var answered = false
        var readyWaited = false
        var waitingReady = false
        var over = false
        function decide() {
            if (over) return
            var best = null
            for (var i = 0; i < n; i++) {
                var a = answers[i]
                if (a === undefined) {
                    if (readyWaited || (answered && silent[candidates[i].module] === true)) continue
                    return
                }
                if (a === null) continue
                if (a.state === "ready") { over = true; done(a); return }
                if (!best || RANK[a.code] < RANK[best.code]) best = a
            }
            over = true
            done(best ? best : { state: "no_wallet", code: "NO_WALLET", wallet: null })
        }
        candidates.forEach(function(cand, i) {
            probe(cand.module, 0, function(ok, config, quiet) {
                if (quiet) silent[cand.module] = true
                else delete silent[cand.module]
                if (over) return
                answers[i] = ok ? judge(cand, config) : null
                if (answers[i] !== null) answered = true
                decide()
                if (!over && answers[i] !== null && answers[i].state === "ready" && !waitingReady) {
                    waitingReady = true
                    run(function() {
                        if (over) return
                        // Those still quiet count as timed out, until they answer.
                        for (var j = 0; j < n; j++) {
                            if (answers[j] === undefined) silent[candidates[j].module] = true
                        }
                        readyWaited = true
                        decide()
                    }, READY_WAIT_MS)
                }
            })
        })
    }

    function useWallet(r) {
        found = r
        g.wallet = r.wallet ? r.wallet.module : ""
        g.walletName = r.wallet ? r.wallet.display_name : ""
        g.walletLabel = r.wallet ? r.wallet.label : ""
        if (r.wallet) sdk.current = { module: r.wallet.module, display_name: r.wallet.display_name, app: r.wallet.app, sdk_version: SDK.SDK_VERSION }
    }

    function walletState() { return found ? found : { state: "checking", code: "CHECKING" } }

    // ── Checking a pass on the chain, with this app's own reads ──

    function chainCheck(p, done) {
        Verify.verifyOffchainXhr({
            rpcUrl: "",
            pinned: { gate: net.gate, nftProgram: net.nftProgram, collection: collection, zoneId: net.zoneId },
            proof: { gate: p.gate, slot: p.slot },
            use: { callerIdentity: app, purpose: p.purpose, nonce: p.nonce },
            rpc: host.rpc
        }, done)
    }

    function verifyPass(pass, done) {
        var p = isObject(pass) && isObject(pass.proof) ? pass.proof : null
        function out(code, v) {
            var good = code === "OK"
            var until = good && v && v.fact ? v.fact.expiresAt : null
            done({
                valid: good,
                code: code,
                words: good ? Words.validLine(collectionName, until, now()) : Words.words(code, names()),
                validUntil: until,
                now: v ? v.now : null
            })
        }
        if (!p || p.v !== 1 || typeof p.gate !== "string" || typeof p.slot !== "string" ||
            typeof p.purpose !== "string" || typeof p.nonce !== "string") {
            out("MALFORMED", null)
            return
        }
        if (p.app !== app || p.collection !== collection || p.gate !== net.gate || (p.practice === true) !== (stub !== null)) {
            out("BINDING_MISMATCH", null)
            return
        }
        chainCheck(p, function(v) {
            // The pass checked out before, so another binding at its place means a newer proof
            // from the same NFT replaced it (one live pass per NFT).
            out(v.name === "BINDING_MISMATCH" ? "REPLACED" : v.name, v)
        })
    }

    function samePass(a, b) {
        if (a === b) return true
        if (!isObject(a) || !isObject(b) || !isObject(a.proof) || !isObject(b.proof)) return false
        var fields = ["app", "collection", "gate", "slot", "purpose", "nonce", "practice"]
        for (var i = 0; i < fields.length; i++) {
            if (a.proof[fields[i]] !== b.proof[fields[i]]) return false
        }
        return true
    }

    function forgetKept() { host.keep(key, "") }

    function accept(pass, chainNow) {
        g.pass = pass
        g.stage = ""
        g.elapsed = 0
        set("valid", "OK", Words.validLine(collectionName, pass.validUntil, now()))
        if (o.remember === true) host.keep(key, JSON.stringify(pass))
        var token = ++endToken
        var left = pass.validUntil - (typeof chainNow === "number" ? chainNow : now())
        run(function() {
            if (token === endToken && g.pass === pass) endPass("EXPIRED")
        }, Math.max(1000, left))
        emit("onPassed", pass)
    }

    function endPass(code) {
        var line = Words.words(code, names())
        var back = walletState()
        g.pass = null
        endToken++
        forgetKept()
        g.stage = ""
        g.elapsed = 0
        set(back.state, code, line)
        emit("onEnded", { code: code, words: line })
    }

    function restore(done) {
        host.recall(key, function(text) {
            var kept = null
            try { kept = text ? JSON.parse(text) : null } catch (e) { kept = null }
            if (!isObject(kept) || !isObject(kept.proof)) {
                if (text) forgetKept()
                done()
                return
            }
            verifyPass(kept, function(r) {
                if (g.pass || g.state === "asking" || g.state === "proving") { done(); return }
                if (r.valid) {
                    // The chain's end time, not the kept copy's.
                    kept.validUntil = r.validUntil
                    kept.proof.expiresAt = r.validUntil
                    accept(kept, r.now)
                } else if (has(ENDS_PASS, r.code)) {
                    forgetKept()
                    g.code = r.code
                    g.words = r.words
                    changed()
                    emit("onEnded", { code: r.code, words: r.words })
                } else {
                    g.words = r.words
                    changed()
                }
                done()
            })
        })
    }

    // ── The calls ──

    /// Find a wallet that can prove, and (with remember) check a kept pass. done({state, code,
    /// words}). Asks for no account access.
    g.check = function(done) {
        var end = typeof done === "function" ? done : noop
        if (g.state === "asking" || g.state === "proving") { end(snapshot()); return false }
        if (!later) { set("failed", "APP_SETUP"); end(snapshot()); return false }
        if (!g.pass) set("checking", "CHECKING")
        findWallet(function(r) {
            useWallet(r)
            if (g.pass || g.state === "asking" || g.state === "proving") { changed(); end(snapshot()); return }
            set(r.state, r.code)
            if (o.remember === true) restore(function() { end(snapshot()) })
            else end(snapshot())
        })
        return true
    }

    function fail(code, detail, handlers, walletCode) {
        var hs = handlers || (request ? request.handlers : {})
        request = null
        g.stage = ""
        g.elapsed = 0
        var line = Words.walletWords(code, walletCode, names())
        set("failed", code, line)
        var e = { code: code, words: line, detail: detail ? String(detail) : "" }
        if (typeof hs.failed === "function") hs.failed(e)
        emit("onFailed", e)
    }

    function progress(n, stage, elapsed, needsProver) {
        var line = needsProver && stage === "awaiting-approval"
            ? Words.step("needs-prover", 0, names())
            : Words.step(stage, elapsed, names())
        var state = stage === "awaiting-approval" ? "asking" : "proving"
        var changedStep = g.state !== state || g.stage !== stage || g.elapsed !== elapsed || g.words !== line
        g.stage = stage
        g.elapsed = elapsed
        set(state, "", line)
        var hs = request.handlers
        if (changedStep && typeof hs.progress === "function") hs.progress({ state: state, stage: stage, elapsed: elapsed, words: line })
    }

    /// A refused request_membership_proof: {code, wallet} (wallet: the wallet's own code). The
    /// code the text starts with wins ("BAD_REQUEST: …" is never read as a code it mentions
    /// later); a text without one is searched for a known code, as older wallets word them.
    function refusal(r) {
        if (r && r.busy) return { code: "WALLET_BUSY", wallet: "" }
        if (r && r.missing) return { code: "NO_ANSWER", wallet: "" }
        if (r && r.none) return { code: "NO_WALLET", wallet: "" }
        if (r && (r.uncertain || r.unclear)) return { code: "WALLET_UNCLEAR", wallet: "" }
        var text = String(r && r.error ? r.error : "")
        var lead = LEADING_CODE.exec(text)
        if (lead) {
            var c = lead[1]
            if (has(WALLET_CODES, c)) return { code: c, wallet: c }
            return { code: "REFUSED", wallet: c }
        }
        for (var i = 0; i < WALLET_CODES.length; i++) {
            if (text.indexOf(WALLET_CODES[i]) >= 0) return { code: WALLET_CODES[i], wallet: WALLET_CODES[i] }
        }
        return { code: "REFUSED", wallet: "" }
    }

    function withdrawQuietly(module, id) {
        sdk.call("cancel_membership_proof", [id], noop, noop, { module: module })
    }

    function setupProblem(purpose, ttlName) {
        if (app === "" || app.length > 64 || /[\s\u0000-\u001f\u007f]/.test(app)) return "app must be this app's module name (metadata.json \"name\")"
        if (purpose.trim() === "") return "purpose is empty"
        if (codePoints(purpose) > MAX_PURPOSE) return "purpose is longer than " + String(MAX_PURPOSE) + " characters"
        if (CONTROL.test(purpose)) return "purpose has control characters"
        if (BIDI.test(purpose)) return "purpose has bidirectional control characters (U+202A to U+202E, U+2066 to U+2069)"
        if (!Object.prototype.hasOwnProperty.call(TTLS, ttlName)) return "ttl must be \"1h\", \"6h\" or \"24h\""
        try { Verify.b58decode32(collection) } catch (e) { return "collection must be a collection's definition id" }
        if (!later) return "no timer: give later(f, ms)"
        return ""
    }

    /// Ask the wallet for a proof, follow it, and verify it before saying valid.
    /// options: {purpose, ttl} (defaults from create). handlers: progress(p), done(pass),
    /// failed(e). Returns false while a request is already open or a pass is held (forget it
    /// first).
    g.prove = function(options, handlers) {
        var opt = options || {}
        var hs = handlers || {}
        if (g.state === "asking" || g.state === "proving" || g.pass) return false
        var purpose = String(opt.purpose !== undefined ? opt.purpose : (o.purpose !== undefined ? o.purpose : ""))
        var ttlName = String(opt.ttl || o.ttl || "1h")
        var n = ++runs
        var problem = setupProblem(purpose, ttlName)
        if (problem) { fail("APP_SETUP", problem, hs); return true }
        request = { run: n, id: "", module: "", nonce: "", purpose: purpose, ttl: TTLS[ttlName], handlers: hs, errors: 0 }
        g.stage = "asking"
        g.elapsed = 0
        set("asking", "", Words.step("awaiting-approval", 0, names()))
        findWallet(function(r) {
            if (!current(n)) return
            useWallet(r)
            if (r.state !== "ready" && r.state !== "needs_prover") { fail(r.code, ""); return }
            request.module = r.wallet.module
            host.nonce(function(e, nonce) {
                if (!current(n)) return
                var fresh = typeof nonce === "string" ? nonce.trim().toLowerCase() : ""
                if (e || !HEX64.test(fresh) || usedNonces[fresh]) {
                    fail("NO_BACKEND", e ? String(e) : "the backend gave no fresh random number")
                    return
                }
                usedNonces[fresh] = true
                request.nonce = fresh
                askWallet(n)
            })
        })
        return true
    }

    function askWallet(n) {
        var req = request
        var body = { program: net.nftProgram, collection: collection, purpose: req.purpose, nonce: req.nonce, ttl: req.ttl }
        sdk.call("request_membership_proof", [JSON.stringify(body)], function(v) {
            var id = isObject(v) && v.request ? String(v.request) : ""
            if (!current(n)) {
                // Stopped while the wallet was taking it: take it back.
                if (id) withdrawQuietly(req.module, id)
                return
            }
            if (id === "") { fail("UNEXPECTED_OUTCOME", "the wallet gave no request"); return }
            req.id = id
            sdk.open()
            var first = readRecord(v)
            progress(n, "awaiting-approval", 0, first.open === true && first.needsProver === true)
            poll(n)
        }, function(r) {
            if (!current(n)) return
            var why = refusal(r)
            fail(why.code, r && r.error ? String(r.error) : "", null, why.wallet)
        }, { module: req.module })
    }

    function poll(n) {
        run(function() {
            if (!current(n)) return
            var req = request
            sdk.call("membership_proof_status", [req.id], function(rec) {
                if (!current(n)) return
                req.errors = 0
                var s = readRecord(rec)
                if (s.open) { progress(n, s.stage, s.elapsed, s.needsProver); poll(n); return }
                if (s.proof) { verifyNew(n, s.proof); return }
                fail(s.code, s.detail, null, s.walletCode)
            }, function(r) {
                if (!current(n)) return
                req.errors++
                if (r.missing || req.errors >= 3) { fail("NO_ANSWER", r.error ? String(r.error) : ""); return }
                poll(n)
            }, { module: req.module })
        }, pollMs)
    }

    function verifyNew(n, proof) {
        var req = request
        if (proof.gate !== net.gate) { fail("BINDING_MISMATCH", "the proof names another gate"); return }
        progress(n, "verifying", 0, false)
        var p = {
            v: 1, app: app, collection: collection, gate: proof.gate, slot: proof.slot,
            purpose: req.purpose, nonce: req.nonce, txHash: proof.tx_hash, practice: stub !== null,
            notBefore: 0, expiresAt: 0
        }
        var tries = 0
        function attempt() {
            chainCheck(p, checked)
        }
        function checked(v) {
            if (!current(n)) return
            // A proof costs minutes and a fee: a read that fails, or a node a block behind the
            // wallet's, is read again before giving up on it.
            if ((v.name === "RPC_UNAVAILABLE" || v.name === "NO_FACT") && tries < CHAIN_RETRIES) {
                tries++
                run(function() { if (current(n)) attempt() }, pollMs)
                return
            }
            if (v.name !== "OK") { fail(v.name, v.error || ""); return }
            // The times come from the chain, not from what the wallet said.
            p.notBefore = v.fact.notBefore
            p.expiresAt = v.fact.expiresAt
            var pass = {
                valid: true,
                practice: stub !== null,
                collection: collection,
                collectionName: collectionName,
                validFrom: v.fact.notBefore,
                validUntil: v.fact.expiresAt,
                proves: Words.proves(collectionName),
                hides: Words.HIDES.slice(0),
                txHash: proof.tx_hash,
                proof: p
            }
            var hs = req.handlers
            request = null
            accept(pass, v.now)
            if (typeof hs.done === "function") hs.done(pass)
        }
        attempt()
    }

    /// Check a saved pass again: done({valid, code, words, validUntil}). A pass that has
    /// ended (EXPIRED, REPLACED, ...) and is the one held also ends here (onEnded).
    g.verify = function(pass, done) {
        var end = typeof done === "function" ? done : noop
        verifyPass(pass, function(r) {
            if (!r.valid && g.pass && samePass(g.pass, pass) && has(ENDS_PASS, r.code)) endPass(r.code)
            end({ valid: r.valid, code: r.code, words: r.words, validUntil: r.validUntil })
        })
    }

    /// Withdraw a request the person hasn't approved yet. done(withdrawn).
    g.cancel = function(done) {
        var end = typeof done === "function" ? done : noop
        if (!request || g.state !== "asking") { end(false); return false }
        var req = request
        if (req.id === "") {
            // Not in the wallet yet: it is taken back the moment it arrives.
            fail("CANCELLED", "")
            end(true)
            return true
        }
        sdk.call("cancel_membership_proof", [req.id], function() {
            if (request !== req) { end(false); return }
            fail("CANCELLED", "")
            end(true)
        }, function() { end(false) }, { module: req.module })
        return true
    }

    /// Drop the pass held (and kept): the app shows the ask again.
    g.forget = function() {
        var back = walletState()
        g.pass = null
        endToken++
        forgetKept()
        if (g.state === "valid") set(back.state, back.code)
    }

    /// Stop following anything (when the app's view goes away).
    g.stop = function() {
        runs++
        endToken++
        request = null
    }

    /// Plain words for a code, with this gate's wallet and collection names.
    g.wordsFor = function(code) { return Words.words(code, names()) }

    return g
}
