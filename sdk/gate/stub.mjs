// SPDX-License-Identifier: MIT OR Apache-2.0
// Practice mode: a pretend wallet and a pretend chain, so an app can walk every path of a
// members gate in a few seconds, with no wallet, no proving tools and no network. Nothing
// here is real: no proof is made and nothing is sent.
//
// It stands in for Basecamp's bridge (`logos`) and the app's own backend, so gate.mjs runs
// exactly the code it runs for real. The wallet answers as the Logos Pioneers wallet will:
// Names Wallet SDK 1.1 envelopes, the membership proof record of docs/WALLET-INTEGRATION.md,
// and the readiness block (`get_config().membership_proof`) and codes the design plans for it.
// The pretend chain answers getAccountView, getLastBlockId and getBlock, and holds a pass
// computed from the request (this app's name, the purpose and the nonce), so the real checks
// in verify.mjs pass or fail as they would on the network.
//
//     var s = Stub.create({ scenario: "approve", app: "my_club_ui", later: runLater })
//     Gate.create({ bridge: s.bridge, backend: s.backend, app: "my_club_ui", later: runLater })
//
// or simply Gate.create({ practice: "approve", ... }), which does the same.
// Plain JavaScript for Qt's engine: var, no arrow functions, no optional chaining, no spread.

import * as Verify from "./verify.mjs"
import { SDK_NAME, SDK_VERSION } from "./wallet-sdk.mjs"
import { NETWORK, WALLETS } from "./network.mjs"

/// What each practice run shows (developer words; pick one with `practice: "<name>"`).
export var ABOUT = {
    approve: "You approve in the wallet; the pass arrives and checks out.",
    reject: "You press Not now in the wallet.",
    request_expires: "Nobody approves in time, so the wallet drops the request.",
    wait: "Nobody answers in the wallet, so you can press Stop.",
    no_wallet: "No wallet is installed.",
    wrong_network: "The wallet is on another network.",
    old_wallet: "The wallet is too old to prove for other apps.",
    other_collection: "The wallet can't prove this collection.",
    prover_missing: "The wallet's proving tools aren't installed.",
    prover_installing: "The wallet is still downloading its proving tools, then it works.",
    not_member: "The wallet holds no NFT of this collection.",
    fee_reserve: "The wallet can't cover the network fee.",
    account_busy: "The wallet is busy with another task.",
    out_of_memory: "This computer runs out of memory while proving.",
    wallet_offline: "The wallet can't reach the network.",
    app_starting: "This app's own helper isn't running yet.",
    wrong_app_name: "The app's name differs from its metadata, so the proof is for another app.",
    replaced: "The pass works once, then a newer proof from the same NFT replaces it.",
    ends_soon: "The pass ends 8 seconds after it arrives.",
    chain_no_fact: "The network has no proof for the pass.",
    chain_malformed: "The network has unreadable data for the pass.",
    chain_mismatch: "The network has a proof for another app.",
    chain_not_yet_valid: "The pass starts 10 minutes from now.",
    chain_expired: "The pass has already ended.",
    chain_down: "The network doesn't answer.",
    chain_slow: "The network fails once, then shows nothing yet, then the pass."
}

export var SCENARIOS = Object.keys(ABOUT)

var ALLOWED_FIELDS = ["program", "collection", "purpose", "nonce", "ttl", "onchain"]
var HEX64 = /^[0-9a-f]{64}$/
var CONTROL = /[\u0000-\u001f\u007f-\u009f]/
// Bidirectional controls, which Logos Pioneers refuses in a purpose (core 0.7.0).
var BIDI = /[\u202a-\u202e\u2066-\u2069]/
var B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"

function isObject(x) { return x !== null && typeof x === "object" && !Array.isArray(x) }

function b64encode(bytes) {
    var out = ""
    for (var i = 0; i < bytes.length; i += 3) {
        var a = bytes[i] & 255
        var b = i + 1 < bytes.length ? bytes[i + 1] & 255 : 0
        var c = i + 2 < bytes.length ? bytes[i + 2] & 255 : 0
        var n = (a << 16) | (b << 8) | c
        out += B64.charAt((n >>> 18) & 63) + B64.charAt((n >>> 12) & 63)
        out += i + 1 < bytes.length ? B64.charAt((n >>> 6) & 63) : "="
        out += i + 2 < bytes.length ? B64.charAt(n & 63) : "="
    }
    return out
}

function codePoints(text) {
    var n = 0
    for (var i = 0; i < text.length; i++) {
        var c = text.charCodeAt(i)
        if (c < 0xdc00 || c > 0xdfff) n++
    }
    return n
}

/// Why `args` would be refused by Basecamp's call checker ("" when every argument is text).
function textProblem(args) {
    if (!Array.isArray(args)) return "the arguments are not a list"
    for (var i = 0; i < args.length; i++) {
        if (typeof args[i] !== "string") return "argument " + String(i + 1) + " is not text"
    }
    return ""
}

function ok(value) { return { success: true, value: value, error: null } }
function err(text) { return { success: false, value: null, error: text } }

/// A practice wallet, chain and backend. options: scenario (one of SCENARIOS, default
/// "approve"), app (the app's module name, which the wallet sees as the caller), later(f, ms),
/// now() (ms), step (ms per stage, default 1000: about 5 s from request to pass), network.
export function create(options) {
    var o = options || {}
    var scenario = SCENARIOS.indexOf(o.scenario) >= 0 ? o.scenario : "approve"
    var net = o.network || NETWORK
    var app = String(o.app || "")
    var caller = scenario === "wrong_app_name" ? app + "_old" : app
    var now = typeof o.now === "function" ? o.now : function() { return Date.now() }
    var later = typeof o.later === "function" ? o.later : function(f) { f() }
    var step = typeof o.step === "number" && o.step > 0 ? o.step : 1000
    var wallet = WALLETS[0]

    var gateBytes = Verify.b58decode32(net.gate)
    // One holding, so one slot: every proof from it lands in the same place.
    var slotBytes = Verify.slot(Verify.sha256([Verify.utf8("practice holder")]))
    var pda = Verify.b58encode(Verify.slotPda(gateBytes, slotBytes))
    var chain = { facts: {}, offset: 0, block: 31000, replaceAfterRead: false, slowReads: 0 }
    var requests = []
    var kept = {}
    var seq = 0
    var log = { calls: [], refused: [], opened: [], backend: [] }

    function fresh(label) {
        seq++
        return Verify.hex(Verify.sha256([Verify.utf8("practice " + label + " " + String(seq) + " " + String(now()))]))
    }

    function config() {
        var c = {
            sequencer: net.rpc,
            names_sequencer: net.rpc,
            zone: { id: net.id, zone_id: net.zoneId, home: true },
            module_version: "practice",
            features: ["request_access_with", "sent_state", "private_call", "nft_list", "membership_proof", "reverse"],
            wallet_sdk: { name: SDK_NAME, version: SDK_VERSION, app: wallet.app },
            membership_proof: { gate: net.gate, collections: [net.collection], prover: "ready" }
        }
        if (scenario === "wrong_network") c.zone.zone_id = Verify.hex(Verify.sha256([Verify.utf8("practice: another zone")]))
        if (scenario === "old_wallet") {
            delete c.membership_proof
            c.module_version = "practice (old)"
        }
        if (scenario === "other_collection") {
            c.membership_proof.collections = [Verify.b58encode(Verify.sha256([Verify.utf8("practice: another collection")]))]
        }
        if (scenario === "prover_missing") c.membership_proof.prover = "missing"
        if (scenario === "prover_installing") c.membership_proof.prover = "installing"
        return c
    }

    function bindingFor(name, purpose, nonce, collection) {
        var ctx = Verify.contextOffchain(Verify.unhex(net.zoneId), gateBytes, Verify.utf8(name), Verify.utf8(purpose), Verify.unhex(nonce))
        return Verify.binding(Verify.b58decode32(net.nftProgram), Verify.b58decode32(collection), ctx)
    }

    // The proof lands: the pretend chain gets the pass the scenario asks for.
    function land(req) {
        if (req.proof) return
        var t = now()
        var ttlMs = Verify.TTL_MS[Verify.ttlClassFor(req.ttl)]
        var nb = Verify.notBeforeFor(t)
        var exp = nb + ttlMs
        var good = bindingFor(req.caller, req.purpose, req.nonce, req.collection)
        var state = Verify.encodeFact({ binding: good, notBefore: nb, expiresAt: exp })
        if (scenario === "chain_no_fact") state = null
        if (scenario === "chain_malformed") state = state.slice(0, 49)
        if (scenario === "chain_mismatch") {
            state = Verify.encodeFact({ binding: bindingFor("someone_else_ui", req.purpose, req.nonce, req.collection), notBefore: nb, expiresAt: exp })
        }
        if (scenario === "chain_not_yet_valid") {
            state = Verify.encodeFact({ binding: good, notBefore: nb + Verify.QUANT_MS, expiresAt: exp + Verify.QUANT_MS })
        }
        if (scenario === "chain_expired") {
            var early = nb - Verify.QUANT_MS - ttlMs
            state = Verify.encodeFact({ binding: good, notBefore: early, expiresAt: early + ttlMs })
        }
        if (scenario === "ends_soon") chain.offset = (exp - 8000) - t
        if (state) chain.facts[pda] = state
        else delete chain.facts[pda]
        chain.replaceAfterRead = scenario === "replaced"
        chain.slowReads = scenario === "chain_slow" ? 2 : 0
        req.proof = {
            gate: net.gate,
            slot: Verify.hex(slotBytes),
            not_before: nb,
            expires_at: exp,
            tx_hash: Verify.hex(Verify.sha256([Verify.utf8("practice tx " + req.id)]))
        }
    }

    // Where a request stands now: { top, status } as the wallet's record has them.
    function standing(req) {
        var t = now() - req.created
        var waiting = { state: "awaiting-approval" }
        if (scenario === "prover_missing") waiting.check = "needs_prover"
        if (scenario === "prover_installing") waiting.check = "downloading_prover"
        function failed(code, message) { return { top: "failed", status: { state: "failed", code: code, plain_message: message } } }
        function working(status) { return { top: "approved", status: status } }
        if (req.cancelled) return { top: "cancelled", status: { state: "cancelled" } }
        if (scenario === "wait" || scenario === "request_expires" || t < step) {
            if (now() >= req.expires) return { top: "expired", status: { state: "expired" } }
            return { top: "pending", status: waiting }
        }
        if (scenario === "reject") return { top: "rejected", status: { state: "rejected" } }
        if (scenario === "prover_missing") return failed("PROVER_MISSING", "The proving tools aren't installed.")
        if (t < 1.5 * step) return working({ state: "checking" })
        if (scenario === "not_member") return failed("NOT_A_MEMBER", "No NFT of this collection to prove with.")
        if (scenario === "fee_reserve") return failed("FEE_RESERVE", "Not enough LEZ for the network fee.")
        if (scenario === "account_busy") return failed("ACCOUNT_BUSY", "The wallet is busy with another task.")
        if (scenario === "out_of_memory" && t >= 2.5 * step) return failed("PROVER_OUT_OF_MEMORY", "Out of memory while proving.")
        if (t < 3.5 * step) {
            // Practice time runs fast: the counter reaches about 8 minutes in 2 steps.
            return working({ state: "proving", elapsed_seconds: Math.floor((t - 1.5 * step) / step * 240) })
        }
        if (scenario === "wallet_offline") return failed("RPC_UNREACHABLE", "The network didn't answer.")
        if (t < 4 * step) return working({ state: "sending" })
        if (t < 5 * step) return working({ state: "waiting-for-block" })
        land(req)
        return { top: "done", status: { state: "ready", proof: req.proof } }
    }

    function record(req) {
        var s = standing(req)
        return {
            request: req.id,
            kind: "membership_proof",
            state: s.top,
            created: req.created,
            expires: req.expires,
            decided: null,
            collection: req.collection,
            status: s.status
        }
    }

    function find(id) {
        for (var i = 0; i < requests.length; i++) if (requests[i].id === id) return requests[i]
        return null
    }

    function requestProof(text) {
        var given = null
        try { given = JSON.parse(text) } catch (e) { given = null }
        // Each refusal starts with its code, as Logos Pioneers core 0.7.0 words them.
        if (!isObject(given)) return err("BAD_REQUEST: a membership proof request is a JSON object")
        for (var k in given) {
            if (ALLOWED_FIELDS.indexOf(k) < 0) return err("BAD_REQUEST: a membership proof request has no field " + k)
        }
        if (given.onchain !== undefined && given.onchain !== null) return err("on-chain use isn't open to other apps yet: ask for an off-chain proof")
        var c = config()
        var provable = c.membership_proof ? c.membership_proof.collections : []
        if (given.program !== net.nftProgram || provable.indexOf(given.collection) < 0) {
            return err("UNSUPPORTED_COLLECTION: this wallet can't prove that collection")
        }
        var purpose = given.purpose
        if (typeof purpose !== "string" || purpose.length === 0 || codePoints(purpose) > 120 || CONTROL.test(purpose) || BIDI.test(purpose)) {
            return err("BAD_REQUEST: purpose is plain text of 1 to 120 characters")
        }
        if (typeof given.nonce !== "string" || !HEX64.test(given.nonce)) return err("BAD_REQUEST: the nonce is 32 random bytes as 64 hex characters")
        var ttl = given.ttl === undefined ? 3600000 : given.ttl
        if (typeof ttl !== "number" || Math.floor(ttl) !== ttl || ttl <= 0 || ttl > 86400000) return err("BAD_REQUEST: a pass lasts at most 24 hours")
        var t = now()
        var req = {
            id: fresh("request").slice(0, 32),
            created: t,
            expires: t + (scenario === "request_expires" ? 2 * step : 600000),
            collection: given.collection,
            purpose: purpose,
            nonce: given.nonce,
            ttl: ttl,
            caller: caller,
            cancelled: false,
            proof: null
        }
        requests.push(req)
        return ok(record(req))
    }

    function status(id) {
        var req = find(id)
        return req ? ok(record(req)) : err("No such membership proof request for this app.")
    }

    function cancel(id) {
        var req = find(id)
        if (!req) return err("No such membership proof request for this app.")
        var s = standing(req)
        var open = s.top === "pending" || (s.top === "approved" && (s.status.state === "checking" || s.status.state === "proving"))
        if (!open) return err("This request can't be withdrawn any more.")
        req.cancelled = true
        return ok(record(req))
    }

    function handle(method, args) {
        if (method === "get_config") return ok(config())
        if (method === "request_membership_proof") return requestProof(args[0])
        if (method === "membership_proof_status") return status(args[0])
        if (method === "cancel_membership_proof") return cancel(args[0])
        return err("practice wallet: " + method + " isn't part of practice mode")
    }

    // ── The pretend chain (the three reads an app makes) ──

    function block(timestampMs) {
        var b = []
        for (var i = 0; i < 89; i++) b.push(0)
        var id = Verify.u64le(chain.block)
        var ts = Verify.u64le(timestampMs)
        for (i = 0; i < 8; i++) { b[i] = id[i]; b[72 + i] = ts[i] }
        return b64encode(b)
    }

    function chainRead(method, params) {
        if (scenario === "chain_down") return { error: "practice: the network isn't answering" }
        if (method === "getAccountView" && chain.slowReads > 0) {
            // A node that fails once, then is a block behind.
            chain.slowReads--
            if (chain.slowReads === 1) return { error: "practice: the network didn't answer this time" }
            return { result: { nonce: 0, data: { actor_states: {} } } }
        }
        if (method === "getAccountView") {
            var p = Array.isArray(params) && isObject(params[0]) ? params[0] : {}
            var states = {}
            var bytes = p.program_account_id === net.gate ? chain.facts[p.account_id] : null
            if (bytes) states[net.gate] = bytes.slice()
            if (bytes && chain.replaceAfterRead && p.account_id === pda) {
                // A newer proof from the same NFT (a room entry, say) lands right after this read.
                chain.replaceAfterRead = false
                var f = Verify.decodeFact(bytes)
                chain.facts[pda] = Verify.encodeFact({
                    binding: Verify.sha256([Verify.utf8("practice: a newer proof")]), notBefore: f.notBefore, expiresAt: f.expiresAt
                })
            }
            return { result: { nonce: 0, data: { actor_states: states } } }
        }
        if (method === "getLastBlockId") {
            chain.block++
            return { result: chain.block }
        }
        if (method === "getBlock") return { result: block(now() + chain.offset) }
        return { error: "practice: no method " + method }
    }

    // ── Basecamp's bridge and this app's backend, as an app sees them ──

    function reply(run) { return { practiceReply: true, run: run } }
    function answer(cb, text, ms) { later(function() { cb(text) }, ms) }

    var backend = {
        rpc: function(method, paramsJson) {
            log.backend.push({ method: "rpc", args: [method, paramsJson] })
            var bad = textProblem([method, paramsJson])
            return reply(function(done, no) {
                if (bad) { no("call refused: " + bad); return }
                var params = null
                try { params = JSON.parse(paramsJson) } catch (e) { done(JSON.stringify({ error: "params are not JSON" })); return }
                done(JSON.stringify(chainRead(method, params)))
            })
        },
        nonce: function() {
            log.backend.push({ method: "nonce", args: [] })
            return reply(function(done) { done(fresh("nonce")) })
        },
        keep: function(key, value) {
            log.backend.push({ method: "keep", args: [key, value] })
            var bad = textProblem([key, value])
            if (!bad) {
                if (value === "") delete kept[key]
                else kept[key] = value
            }
            return reply(function(done, no) { if (bad) no("call refused: " + bad); else done("") })
        },
        recall: function(key) {
            log.backend.push({ method: "recall", args: [key] })
            var bad = textProblem([key])
            return reply(function(done, no) { if (bad) no("call refused: " + bad); else done(kept[key] || "") })
        }
    }

    var bridge = {
        callModuleAsync: function(module, method, args, cb, ms) {
            log.calls.push({ module: module, method: method, args: args })
            var bad = textProblem(args)
            if (bad) {
                log.refused.push(method + ": " + bad)
                answer(cb, "call refused: " + bad, 1)
                return
            }
            if (scenario === "no_wallet" || module !== wallet.module) {
                answer(cb, "module not loaded: " + module, 1)
                return
            }
            answer(cb, JSON.stringify(handle(method, args)), 20)
        },
        request: function(intent, params, cb) {
            if (intent === "basecamp.apps.launch") log.opened.push(String(params && params.app ? params.app : ""))
            later(function() { if (cb) cb({ ok: true }) }, 1)
        },
        watch: function(pending, done, no) {
            later(function() {
                if (pending && pending.practiceReply === true) pending.run(done, no)
                else no("not a practice reply")
            }, 10)
        },
        module: function(name) { return name === app ? backend : null },
        isViewModuleReady: function(name) { return scenario !== "app_starting" && name === app }
    }

    return {
        scenario: scenario,
        about: ABOUT[scenario],
        step: step,
        bridge: bridge,
        backend: backend,
        log: log,
        requests: requests,
        chain: chain,
        kept: kept,
        slot: Verify.hex(slotBytes)
    }
}
