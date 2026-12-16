// SPDX-License-Identifier: MIT OR Apache-2.0
// Stub Basecamp bridge so `Main.qml` loads and renders every screen state in plain `qml`
// without Basecamp or a live chain (e.g. set `stubMode` to: "empty", "funded", "claimed",
// "entered", "names_wallet", "not_deployed", or "prover_missing").
// Pure QML-safe (Qt 6.11 V4) JavaScript.

var STUB_PUB = "BVi17q8FubRfgVWFvvz6cmuyfz5po8cs9WcxvSGCJRbH"
var STUB_PRIV = "7hKAsv9WkB4Midctxxv5bppmyedBgM89FqGAuu1AZroi"
var STUB_NAMES_PUB = "eeqJ2zdj2usZ7BZRFFoVnb4c5bwizaomERtu6kftE8G"
var STUB_NAMES_PRIV = "6fh2cp2gE5Whr7N8GLcdh6smYYKkNpRoRB9PzC7sjqLG"
var STUB_MINT = "FAnREHctQDkcrUZfFY5Y8ZAWhuafeyb3Fq825RK1uwLn"
var STUB_ROOM = "GpZ7aUR7bMARyUQgE5C3P4Jo8H1SQSMWN6BezRhphWrb"
var STUB_COL = "B2e1gwSF9xviUUVPihGrt6ELmATiFnSMWp86RTbDijMH"
var STUB_NFT = "DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w"
var STUB_GATE = "2fKQb6UL9dNxw7Cd9kamsfQiTF6hPgdwWCzV4SaE31je"
var STUB_SLOT = "438e21170ab72c8dbd30810db869705200a6bece732c585481340369e72f7dbf"
var STUB_TX = "a83aee10e7d635a1f277423573d8e2a1d6e160109b69740ae282b383537094c5"

function envOk(val) {
    return JSON.stringify({ success: true, value: val, error: null })
}

function envErr(msg) {
    return JSON.stringify({ success: false, value: null, error: msg })
}

/**
 * Creates a fake Basecamp `logos` bridge (`callModuleAsync` + `callModule` + `request`)
 * implementing both `logos_pioneers_core` and (optionally) `names` for plain `qml` previews
 * and automated JS tests.
 */
export function createStubBridge(mode) {
    var m = String(mode || "empty")
    var state = {
        mode: m,
        namesInstalled: m === "names_wallet",
        deployed: m !== "not_deployed",
        proverReady: m !== "prover_missing",
        faucetUrl: "https://lez.itsremi.app/faucet/pioneers",
        faucetCustom: false,
        pubBal: (m === "funded" || m === "names_wallet") ? "25000000" : (m === "claimed" ? "3500000" : (m === "entered" ? "2050000" : "0")),
        privBal: m === "claimed" ? "9500000" : (m === "entered" ? "4900000" : "0"),
        holdsNft: m === "claimed" || m === "entered",
        entered: m === "entered",
        entryNumber: m === "entered" ? 1 : null,
        connected: m !== "empty",
        requests: {},
        seq: 1
    }

    function nextId(prefix) {
        state.seq += 1
        return prefix + "-" + state.seq
    }

    function handleCore(method, args) {
        var a = args || []
        if (method === "get_config") {
            return envOk({
                sequencer: "https://testnet.lez.logos.co",
                zone: {
                    id: "testnet04",
                    zone_id: "52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb",
                    channel: "0404040404040404040404040404040404040404040404040404040404040404",
                    home: true
                },
                module_version: "0.1.0",
                features: ["request_access_with", "sent_state", "private_call", "membership_proof", "membership_proof_onchain"],
                wallet_sdk: { name: "names-wallet", version: "1.1", app: "logos_pioneers" }
            })
        }
        if (method === "status") {
            return JSON.stringify({
                ok: true,
                version: "0.1.0",
                wallet_dir: "/Users/example/.config/logos-pioneers/wallet",
                wallet_ready: true,
                wallet_error: null,
                network: {
                    id: "testnet04",
                    label: "Logos LEZ testnet 0.4.1",
                    rpc: "https://testnet.lez.logos.co",
                    zone_id: "52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb",
                    channel: "0404040404040404040404040404040404040404040404040404040404040404",
                    deployed: state.deployed
                },
                programs: {
                    nft_program: STUB_NFT,
                    gate: STUB_GATE,
                    gate_image_id: "614b3d674c522c3034666e99a789c655531570334f9ce3d25f6941032cc63c1d",
                    mint_program: state.deployed ? STUB_MINT : "",
                    room_program: state.deployed ? STUB_ROOM : "",
                    room_state: state.deployed ? STUB_ROOM : "",
                    collection: state.deployed ? STUB_COL : "",
                    submission_id: "a3b5bd391edabe0df1106a66dcdf16fac02f7e5c59e32c6405b4509239746daa",
                    art_cid: "cid://zz3MgqSM4ydjCmpFoMogDh5XZnCohL3hooQNzaok1NRXq3FnTuzZw"
                },
                accounts: {
                    public: STUB_PUB,
                    public_initial_key: "00" + "11".repeat(32),
                    private: STUB_PRIV
                },
                balances: {
                    public: state.pubBal,
                    private: state.privBal,
                    pending_private_native: "0",
                    full_run_needed: "25000000"
                },
                holding: { holds_nft: state.holdsNft, checked: true },
                room: {
                    initialized: state.deployed,
                    total: state.entered ? 1 : 0,
                    after_cutoff: 0,
                    opening_time_ms: 1797449039201,
                    cutoff_ms: 1800127439201,
                    entered: state.entered,
                    entry_number: state.entryNumber
                },
                faucet_url: state.faucetUrl,
                faucet_default_url: "https://lez.itsremi.app/faucet/pioneers",
                faucet_custom: state.faucetCustom,
                prover: {
                    ready: state.proverReady,
                    dev_mode: false,
                    helper_installed: state.proverReady,
                    r0vm_installed: state.proverReady,
                    install_configured: false,
                    message: state.proverReady ? "Prover installed and ready." : "The proving tools aren't installed yet."
                },
                active_job: null
            })
        }
        if (method === "granted_accounts") {
            return envOk({
                connected: state.connected,
                accounts: state.connected ? [
                    { account: "Public/" + STUB_PUB, account_kind: "public" },
                    { account: "Private/" + STUB_PRIV, account_kind: "private" }
                ] : []
            })
        }
        if (method === "request_access" || method === "request_access_with") {
            if (state.connected) {
                return envOk({ request: null, state: "approved", accounts: ["Public/" + STUB_PUB, "Private/" + STUB_PRIV] })
            }
            var rid = nextId("acc")
            state.requests[rid] = { request: rid, kind: "connect", state: "pending" }
            return envOk(state.requests[rid])
        }
        if (method === "account_balances") {
            return envOk([
                { account: "Public/" + STUB_PUB, account_kind: "public", balance: state.pubBal, updating: false, error: null },
                { account: "Private/" + STUB_PRIV, account_kind: "private", balance: state.privBal, updating: false, error: null }
            ])
        }
        if (method === "faucet") {
            state.pubBal = "25000000"
            return JSON.stringify({ ok: true, account: STUB_PUB, amount: "25000000", tx: STUB_TX, message: "Sent 25,000,000 LEZ. It arrives in about a minute." })
        }
        if (method === "set_faucet_url") {
            var u = String(a[0] || "").trim()
            state.faucetUrl = u || "https://lez.itsremi.app/faucet/pioneers"
            state.faucetCustom = u !== ""
            return JSON.stringify({ ok: true, faucet_url: state.faucetUrl, custom: state.faucetCustom })
        }
        if (method === "propose_private_call") {
            var cid = nextId("claim")
            state.requests[cid] = { request: cid, kind: "private_call", state: "pending", phase: "plan", summary: String(a[2] || "") }
            return envOk(state.requests[cid])
        }
        if (method === "request_membership_proof") {
            var pid = nextId("proof")
            state.requests[pid] = { request: pid, kind: "membership_proof", state: "pending", collection: STUB_COL, status: { state: "awaiting-approval" } }
            return envOk(state.requests[pid])
        }
        if (method === "propose_call") {
            var eid = nextId("enter")
            state.requests[eid] = { request: eid, kind: "call", state: "pending", program: String(a[0] || "") }
            return envOk(state.requests[eid])
        }
        if (method === "approve_request") {
            var aid = String(a[0] || "")
            var r = state.requests[aid]
            if (!r) return envErr("No such request.")
            if (r.kind === "connect") {
                state.connected = true
                r.state = "approved"
                r.accounts = ["Public/" + STUB_PUB, "Private/" + STUB_PRIV]
            } else if (r.kind === "private_call") {
                state.holdsNft = true
                state.pubBal = "3500000"
                state.privBal = "9500000"
                r.state = "done"
                r.tx = STUB_TX
                r.block = 42
            } else if (r.kind === "membership_proof") {
                r.state = "done"
                r.status = { state: "ready", proof: { gate: STUB_GATE, slot: STUB_SLOT, not_before: 1000, expires_at: 4600000, tx_hash: STUB_TX, block: 50 } }
            } else if (r.kind === "call") {
                state.entered = true
                state.entryNumber = 1
                r.state = "done"
                r.tx = STUB_TX
                r.block = 55
                r.result = { number: 1 }
            }
            return envOk(r)
        }
        if (method === "reject_request") {
            var jid = String(a[0] || "")
            var rr = state.requests[jid]
            if (!rr) return envErr("No such request.")
            rr.state = "rejected"
            if (rr.kind === "membership_proof") rr.status = { state: "rejected" }
            return envOk(rr)
        }
        if (method === "request_status" || method === "membership_proof_status") {
            var sid = String(a[0] || "")
            return state.requests[sid] ? envOk(state.requests[sid]) : envErr("No such request.")
        }
        if (method === "cancel_request" || method === "cancel_membership_proof") {
            var xid = String(a[0] || "")
            if (state.requests[xid]) {
                state.requests[xid].state = "cancelled"
                if (state.requests[xid].kind === "membership_proof") state.requests[xid].status = { state: "cancelled" }
                return envOk(state.requests[xid])
            }
            return envErr("No such request.")
        }
        if (method === "read") {
            return JSON.stringify({ ok: true, result: null })
        }
        return envErr("Stub method not implemented: " + method)
    }

    function handleNames(method) {
        if (!state.namesInstalled) {
            return "unknown module: names"
        }
        if (method === "get_config") {
            return envOk({
                sequencer: "https://testnet.lez.logos.co",
                zone: {
                    id: "testnet04",
                    zone_id: "52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb",
                    channel: "0404040404040404040404040404040404040404040404040404040404040404",
                    home: true
                },
                module_version: "0.25.0",
                features: ["request_access_with", "sent_state", "call_reads_clock"],
                wallet_sdk: { name: "names-wallet", version: "1.1", app: "names_ui" }
            })
        }
        if (method === "granted_accounts") {
            return envOk({
                connected: true,
                accounts: [
                    { account: "Public/" + STUB_NAMES_PUB, account_kind: "public" },
                    { account: "Private/" + STUB_NAMES_PRIV, account_kind: "private" }
                ]
            })
        }
        if (method === "account_balances") {
            return envOk([
                { account: "Public/" + STUB_NAMES_PUB, account_kind: "public", balance: "25000000", updating: false, error: null },
                { account: "Private/" + STUB_NAMES_PRIV, account_kind: "private", balance: "0", updating: false, error: null }
            ])
        }
        if (method === "request_membership_proof") {
            return envErr("on-chain use isn't built in this wallet yet: ask for an off-chain proof (no `onchain`)")
        }
        return envErr("Names stub: " + method)
    }

    return {
        callModule: function(moduleName, method, args) {
            if (moduleName === "names") return handleNames(method, args)
            if (moduleName === "logos_pioneers_core") return handleCore(method, args)
            return "unknown module: " + moduleName
        },
        callModuleAsync: function(moduleName, method, args, cb) {
            var res = moduleName === "names" ? handleNames(method, args) : handleCore(method, args)
            if (cb) cb(res)
        },
        request: function(intent, payload, cb) {
            if (cb) cb({ ok: true })
        }
    }
}
