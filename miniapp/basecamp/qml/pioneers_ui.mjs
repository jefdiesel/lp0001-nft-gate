// SPDX-License-Identifier: MIT OR Apache-2.0
// Pure QML-safe (Qt 6.11 V4) UI logic for Logos Pioneers.
// No BigInt, no optional chaining (?.), no nullish coalescing (??), no async/await,
// no generators, no TextEncoder/TextDecoder, no class fields, no Java reserved identifiers.

import * as SDK from "./NamesWalletSDK.mjs"
import * as Codec from "./pioneers_codec.mjs"
import * as Verify from "./verify.mjs"

export var CORE_MODULE = "logos_pioneers_core"
export var NAMES_MODULE = "names"
export var APP_NAME = "logos_pioneers"

export var CANDIDATE_WALLETS = [
    { name: NAMES_MODULE, type: "core", category: "wallet", display_name: "Names Wallet" },
    { name: CORE_MODULE, type: "core", category: "wallet", display_name: "Logos Pioneers Wallet" }
]

// Measured costs on testnet (base fee 9/8): about 18M spent, 25M given once per account.
export var COST_ESTIMATE = {
    moveToPrivate: "5500000",
    claimNet: "6300000",
    claimOnHand: "10300000",
    claimPathWithShield: "15800000",
    proveNet: "4600000",
    proveOnHand: "8600000",
    postNet: "1450000",
    postOnHand: "1800000",
    enterNet: "6050000",
    enterOnHand: "10400000",
    enterWithShield: "15900000",
    totalSpent: "18000000",
    faucetAmount: "25000000",
    fullRunNeeded: "25000000"
}

export var ART_ERROR_LINE = "The collection picture couldn't be loaded right now."
export var CLAIM_NEED_FUNDS_LINE = "Get test LEZ first (step above)."
export var ENTER_NEED_NFT_LINE = "Claim your Pioneer first."
export var FAUCET_CLAIMED_LINE = "Claimed 25,000,000 test LEZ from the faucet."
export var SOLD_OUT_LINE = "All 11,111 Logos Pioneers are claimed."
export var ROOM_FULL_LINE = "The room is full (all 1,111 entries are taken)."
export var FIRST_LINE_DIVIDER = "— the first 111 —"
export var ACCESS_GRANTED_TAG = "ACCESS GRANTED"

export var PROVING_NOTE =
    "Proving runs on this computer for several minutes (about 8 minutes and ~7.5 GB RAM without a GPU)."

export var COST_SUMMARY_LINE =
    "A full run (move to private ~5.5M, claim ~6.3M, prove ~4.6M, post ~1.45M) spends about 18M test LEZ. The Logos Pioneers faucet sends 25M once per account."

// ── Wallet choice at start-up (through Names Wallet SDK 1.1) ──────────────────

/**
 * Picks the start-up wallet from the SDK's `listWallets` probe result:
 * - If Names Wallet (`names`) answered `get_config` with SDK 1.x (`SDK.speaks`), use it.
 * - Otherwise fall back to the built-in wallet (`logos_pioneers_core`).
 */
// 0.4.4 (the owner, 2026-12-17, "Built-in by default"): Names Wallet 0.24.2 takes only generic private calls
// ("a call has no field action" on the claim) and has no on-chain membership proofs, so it can neither
// claim nor enter. The app uses its own wallet even when Names Wallet is installed, and doesn't offer
// the switch, until a Names Wallet release can do both; then set this to true.
export var NAMES_WALLET_CAN_CLAIM = false

export function pickStartupWallet(probedWallets) {
    var list = Array.isArray(probedWallets) ? probedWallets : []
    for (var i = 0; NAMES_WALLET_CAN_CLAIM && i < list.length; i++) {
        var w = list[i]
        if (w && w.module === NAMES_MODULE && SDK.speaks(w.sdk_version)) {
            return {
                module: NAMES_MODULE,
                isNames: true,
                label: "Wallet: Names Wallet"
            }
        }
    }
    return {
        module: CORE_MODULE,
        isNames: false,
        label: "Wallet: built into Logos Pioneers"
    }
}

export function walletBadgeLine(moduleName) {
    if (moduleName === NAMES_MODULE) return "Wallet: Names Wallet"
    return "Wallet: built into Logos Pioneers"
}

export function isOnchainProofUnsupported(errorText) {
    var t = String(errorText || "").toLowerCase()
    return t.indexOf("on-chain") >= 0 || t.indexOf("onchain") >= 0 || t.indexOf("gate_not_pinned") >= 0
}

// ── Account & decimal helpers (pure string math, zero BigInt) ────────────────

export function stripAccountPrefix(acct) {
    var s = String(acct || "").trim()
    if (s.indexOf("Public/") === 0) return s.slice(7)
    if (s.indexOf("Private/") === 0) return s.slice(8)
    return s
}

export function shortAccount(acct) {
    var s = stripAccountPrefix(acct)
    if (s.length <= 14) return s
    return s.slice(0, 6) + "…" + s.slice(s.length - 6)
}

export function normalizeDigits(raw) {
    var s = String(raw === undefined || raw === null ? "0" : raw).trim()
    if (!/^\d+$/.test(s)) return "0"
    var stripped = s.replace(/^0+/, "")
    return stripped === "" ? "0" : stripped
}

export function compareDecimalStrings(a, b) {
    var da = normalizeDigits(a)
    var db = normalizeDigits(b)
    if (da.length !== db.length) return da.length < db.length ? -1 : 1
    if (da === db) return 0
    return da < db ? -1 : 1
}

export function addDecimalStrings(a, b) {
    var da = normalizeDigits(a)
    var db = normalizeDigits(b)
    var i = da.length - 1
    var j = db.length - 1
    var carry = 0
    var out = ""
    while (i >= 0 || j >= 0 || carry > 0) {
        var va = i >= 0 ? (da.charCodeAt(i) - 48) : 0
        var vb = j >= 0 ? (db.charCodeAt(j) - 48) : 0
        var sum = va + vb + carry
        out = String(sum % 10) + out
        carry = Math.floor(sum / 10)
        i -= 1
        j -= 1
    }
    return out
}

export function formatCount(n) {
    var d = normalizeDigits(n)
    var out = ""
    var count = 0
    for (var i = d.length - 1; i >= 0; i--) {
        if (count > 0 && count % 3 === 0) out = "," + out
        out = d.charAt(i) + out
        count += 1
    }
    return out
}

export function formatLez(raw) {
    return formatCount(raw) + " LEZ"
}

export function formatEntryNumber(num) {
    var n = Math.max(0, Math.floor(Number(num) || 0))
    var s = String(n)
    while (s.length < 4) s = "0" + s
    return "#" + s
}

// ── Share on X (the owner, 2026-12-17): a copy box with a link to the Pioneers page ──
// The claim puts the NFT in a private account, so a claimed-only post names no account and no number
// (the number exists only once you enter the room). A name is used only if it is a valid LNS label.
export var SHARE_URL = "https://nameswallet.app/pioneers/"
export var X_URL_LENGTH = 23   // X counts every link as 23 characters

function shareName(raw) {
    var n = String(raw || "").trim().toLowerCase()
    if (n.length < 1 || n.length > 32) return ""
    if (!/^[a-z0-9-]+$/.test(n) || n.charAt(0) === "-" || n.charAt(n.length - 1) === "-" || n.indexOf("--") >= 0) return ""
    return n
}

export function shareText(opts) {
    var o = opts || {}
    var num = Math.floor(Number(o.number) || 0)
    if (o.entered === true && num > 0) {
        var who = shareName(o.username) || shareName(o.lnsName)
        return "I'm Logos Pioneer #" + num + (who !== "" ? " (" + who + ")" : "") +
            ". I entered the Logos Pioneers room on the Logos testnet. Posting order is bragging order.\n\n" + SHARE_URL
    }
    if (o.holdsNft === true) {
        return "I claimed my Logos Pioneer: a free NFT on the Logos testnet, claimed into a private account with a zero-knowledge proof.\n\n" + SHARE_URL
    }
    return "Logos Pioneers: a free NFT on the Logos testnet, claimed privately in Logos Basecamp.\n\n" + SHARE_URL
}

// Length as X counts it: every link is 23 characters.
export function xPostLength(text) {
    var t = String(text || "")
    var urls = t.match(/https?:\/\/\S+/g) || []
    var len = t.length
    for (var i = 0; i < urls.length; i++) len = len - urls[i].length + X_URL_LENGTH
    return len
}

export function formatEntryActor(account, nameCache, username) {
    var u = typeof username === "string" ? username.trim() : ""
    if (u !== "") return u
    var bare = stripAccountPrefix(account)
    if (bare !== "" && nameCache && typeof nameCache === "object") {
        var found = nameCache[bare]
        if (typeof found === "string" && found.trim() !== "") {
            return found.trim()
        }
    }
    return shortAccount(bare)
}

export function formatRoomLogLine(entry, nameCache) {
    if (!entry) return ""
    var num = formatEntryNumber(entry.number)
    var actor = formatEntryActor(entry.account, nameCache, entry.username)
    var blkNum = Number(entry.blockId || 0)
    var blk = blkNum > 0 ? ("block " + blkNum) : (entry.date ? String(entry.date) : "")
    var msg = entry.message !== undefined && entry.message !== null ? String(entry.message) : ""
    var head = num + "  " + actor + (blk !== "" ? ("  " + blk) : "")
    if (msg !== "") {
        return head + '  "' + msg + '"'
    }
    return head
}

export function canAffordClaim(publicBal, privateBal, pendingPrivateBal) {
    var pub = normalizeDigits(publicBal)
    var priv = addDecimalStrings(privateBal, pendingPrivateBal || "0")
    if (compareDecimalStrings(priv, COST_ESTIMATE.claimOnHand) >= 0) {
        return true
    }
    var total = addDecimalStrings(pub, priv)
    return compareDecimalStrings(total, COST_ESTIMATE.claimPathWithShield) >= 0
}

export function canAffordEnter(publicBal, privateBal, pendingPrivateBal) {
    var pub = normalizeDigits(publicBal)
    var priv = addDecimalStrings(privateBal, pendingPrivateBal || "0")
    if (compareDecimalStrings(priv, COST_ESTIMATE.proveOnHand) >= 0) {
        return compareDecimalStrings(pub, COST_ESTIMATE.postOnHand) >= 0
    }
    var total = addDecimalStrings(pub, priv)
    return compareDecimalStrings(total, COST_ESTIMATE.enterWithShield) >= 0
}

export function balanceSummaryLine(publicBal, privateBal, runCostNeeded, opts) {
    var o = opts || {}
    var holdsNft = o.holdsNft === true
    var entered = o.entered === true
    if (holdsNft && entered) {
        return ""
    }
    var pub = normalizeDigits(publicBal)
    var priv = addDecimalStrings(privateBal, o.pendingPrivateBal || "0")
    var total = addDecimalStrings(pub, priv)
    if (holdsNft && !entered) {
        if (o.roomFull === true) {
            return ""
        }
        if (canAffordEnter(pub, priv, "0")) {
            return "Ready to enter the room."
        }
        if (total === "0") {
            return "No test LEZ left to enter the room (entering needs about " + formatLez(COST_ESTIMATE.enterOnHand) + " upfront; about " + formatLez(COST_ESTIMATE.enterNet) + " spent)."
        }
        if (compareDecimalStrings(priv, COST_ESTIMATE.proveOnHand) >= 0 && compareDecimalStrings(pub, COST_ESTIMATE.postOnHand) < 0) {
            return "Public balance is below what posting to the room needs (about " + formatLez(COST_ESTIMATE.postOnHand) + " upfront; about " + formatLez(COST_ESTIMATE.postNet) + " spent)."
        }
        if (compareDecimalStrings(total, COST_ESTIMATE.enterOnHand) < 0) {
            return "Balance is below what entering the room needs (about " + formatLez(COST_ESTIMATE.enterOnHand) + " upfront for prove and post; about " + formatLez(COST_ESTIMATE.enterNet) + " spent)."
        }
        return "Balance is below what entering the room needs (about " + formatLez(COST_ESTIMATE.enterWithShield) + " including moving LEZ to your private account)."
    }
    var needed = normalizeDigits(runCostNeeded || COST_ESTIMATE.fullRunNeeded)
    if (total === "0") {
        return "No test LEZ yet."
    }
    if (compareDecimalStrings(total, needed) < 0) {
        return "Balance is below what a full run needs (about " + formatLez(needed) + " upfront; about 18,000,000 LEZ spent)."
    }
    return "Ready for a full run (claim and enter)."
}

export function claimPrereqLine(opts) {
    var o = opts || {}
    if (!o.deployed || o.holdsNft === true) return ""
    if (!o.usingNamesWallet && o.proverReady === false) return ""
    if (!canAffordClaim(o.publicBal, o.privateBal, o.pendingPrivateBal)) {
        return CLAIM_NEED_FUNDS_LINE
    }
    return ""
}

export function enterPrereqLine(opts) {
    var o = opts || {}
    if (!o.deployed || o.entered === true) return ""
    if (o.roomFull === true) {
        var cap = Number(o.roomCap || Codec.DEFAULT_ROOM_CAP)
        return "The room is full (all " + formatCount(cap) + " entries are taken)."
    }
    if (o.holdsNft !== true) {
        return ENTER_NEED_NFT_LINE
    }
    if (!o.usingNamesWallet && o.proverReady === false) return ""
    if (!canAffordEnter(o.publicBal, o.privateBal, o.pendingPrivateBal)) {
        return "Balance is below what entering the room needs (prove and post)."
    }
    return ""
}

export function defaultFaucetAccount(usingNamesWallet, activePublicAccount, builtinPublicInitialKey, builtinPublicAccount) {
    if (usingNamesWallet) {
        return stripAccountPrefix(activePublicAccount)
    }
    var initKey = String(builtinPublicInitialKey || "").trim()
    if (initKey !== "") return initKey
    return stripAccountPrefix(activePublicAccount || builtinPublicAccount)
}

export function faucetClaimedLine(amount) {
    var d = normalizeDigits(amount || COST_ESTIMATE.faucetAmount)
    if (d === "0") d = COST_ESTIMATE.faucetAmount
    var formatted = formatLez(d).replace(/ LEZ$/, "")
    return "Claimed " + formatted + " test LEZ from the faucet."
}

export function isFaucetClaimedForAccount(opts) {
    var o = opts || {}
    var target = String(o.target || "").trim()
    var map = o.claimedMap && typeof o.claimedMap === "object" ? o.claimedMap : {}
    if (target !== "" && map[target] === true) return true
    if (!o.usingNamesWallet && o.coreFaucetClaimed === true) {
        var ik = String(o.builtinPublicInitialKey || "").trim()
        var bp = stripAccountPrefix(o.builtinPublicAccount)
        if (target === "" || target === ik || target === bp) return true
    }
    return false
}

export function findOwnRoomEntry(entries, publicAccount, entryNumber) {
    var list = Array.isArray(entries) ? entries : []
    var pub = stripAccountPrefix(publicAccount)
    if (pub !== "") {
        for (var i = 0; i < list.length; i++) {
            if (list[i] && stripAccountPrefix(list[i].account) === pub) {
                return list[i]
            }
        }
    }
    var num = Number(entryNumber || 0)
    if (num > 0) {
        for (var j = 0; j < list.length; j++) {
            if (list[j] && Number(list[j].number) === num) {
                return list[j]
            }
        }
    }
    return null
}

export function formatPostedEntry(entry, fallbackNumber, fallbackMessage, fallbackDate, fallbackBlockId, fallbackUsername, nameCache, activeAccount) {
    var num = entry && entry.number ? Number(entry.number) : Number(fallbackNumber || 0)
    var msg = entry && entry.message !== undefined ? String(entry.message) : String(fallbackMessage || "")
    var date = entry && entry.date ? String(entry.date) : String(fallbackDate || "")
    var blk = entry && entry.blockId ? Number(entry.blockId) : Number(fallbackBlockId || 0)
    var user = entry && entry.username !== undefined ? String(entry.username || "") : String(fallbackUsername || "")
    var acct = entry && entry.account ? String(entry.account) : String(activeAccount || "")
    var displayActor = formatEntryActor(acct, nameCache, user)
    return {
        number: num,
        accessGranted: ACCESS_GRANTED_TAG,
        headline: num > 0 ? ("You entered the room. You are Pioneer #" + num + ".") : "You entered the room.",
        username: user,
        displayActor: displayActor,
        message: msg,
        date: date,
        blockId: blk
    }
}

// ── Optional username normalization, LNS label validation, & status copy ─────

export function normalizeUsernameInput(raw) {
    return String(raw || "").trim().toLowerCase()
}

export function validateUsername(raw) {
    var norm = normalizeUsernameInput(raw)
    if (norm === "") {
        return { ok: true, empty: true, normalized: "", error: "" }
    }
    if (norm.length > Codec.MAX_USERNAME_BYTES) {
        return { ok: false, empty: false, normalized: norm, error: "Username must be 1 to 32 characters." }
    }
    if (!/^[a-z0-9-]+$/.test(norm)) {
        return { ok: false, empty: false, normalized: norm, error: "Use only lowercase letters (a-z), numbers (0-9), and hyphens (-)." }
    }
    if (norm.charAt(0) === "-" || norm.charAt(norm.length - 1) === "-") {
        return { ok: false, empty: false, normalized: norm, error: "Username cannot start or end with a hyphen." }
    }
    if (norm.indexOf("--") >= 0) {
        return { ok: false, empty: false, normalized: norm, error: "Username cannot contain two hyphens in a row (--)." }
    }
    return { ok: true, empty: false, normalized: norm, error: "" }
}

/**
 * Formats the single plain status line under the Username (optional) field.
 * Returns `{ text, tone, blocked, normalized }` where:
 *   - `tone`: `"dim"` | `"good"` | `"alarm"`
 *   - `blocked`: true when invalid, checking, or taken in the room (blocks proving before spending a proof)
 */
export function formatUsernameStatus(rawInput, checking, checkTarget, checkResult, myLnsName) {
    var v = validateUsername(rawInput)
    if (v.empty) {
        return { text: "", tone: "dim", blocked: false, normalized: "" }
    }
    if (!v.ok) {
        return { text: v.error, tone: "alarm", blocked: true, normalized: v.normalized }
    }
    var name = v.normalized
    if (checking === true || checkTarget !== name || !checkResult) {
        return { text: "Checking…", tone: "dim", blocked: true, normalized: name }
    }
    if (checkResult.valid === false) {
        return {
            text: String(checkResult.error || "Use only lowercase letters (a-z), numbers (0-9), and hyphens (-)."),
            tone: "alarm",
            blocked: true,
            normalized: name
        }
    }
    if (checkResult.taken === true) {
        var byNum = Number(checkResult.taken_by || 0)
        var byTag = byNum > 0 ? (" (Pioneer #" + byNum + ")") : ""
        return {
            text: name + " is taken in the room" + byTag + ". Pick another.",
            tone: "alarm",
            blocked: true,
            normalized: name
        }
    }
    var ownLns = normalizeUsernameInput(myLnsName)
    if (ownLns !== "" && ownLns === name) {
        return {
            text: name + " is already your LNS name.",
            tone: "good",
            blocked: false,
            normalized: name
        }
    }
    var lnsObj = checkResult.lns && typeof checkResult.lns === "object" ? checkResult.lns : null
    var lnsStatus = lnsObj ? String(lnsObj.status || "") : ""
    if (name.length <= 4 || lnsStatus === "locked") {
        return {
            text: "Names of 1-4 letters are locked in LNS. You can still use " + name + " here; it won't be registered for you.",
            tone: "dim",
            blocked: false,
            normalized: name
        }
    }
    if (lnsStatus === "free") {
        return {
            text: "Free. We'll register " + name + " as your LNS name after you enter.",
            tone: "good",
            blocked: false,
            normalized: name
        }
    }
    if (lnsStatus === "taken") {
        return {
            text: name + " is already an LNS name held by someone else. You can still use it here; it won't be registered for you.",
            tone: "dim",
            blocked: false,
            normalized: name
        }
    }
    return {
        text: "Could not check LNS right now. You can still use " + name + " in the room.",
        tone: "dim",
        blocked: false,
        normalized: name
    }
}

// ── UTF-8 byte counter & room note validation (0..=140 bytes, empty allowed) ─

export function utf8ByteLength(str) {
    var s = String(str || "")
    var n = 0
    for (var i = 0; i < s.length; i++) {
        var code = s.charCodeAt(i)
        if (code <= 0x7f) {
            n += 1
        } else if (code <= 0x7ff) {
            n += 2
        } else if (code >= 0xd800 && code <= 0xdbff) {
            if (i + 1 < s.length) {
                var next = s.charCodeAt(i + 1)
                if (next >= 0xdc00 && next <= 0xdfff) {
                    n += 4
                    i += 1
                    continue
                }
            }
            n += 3
        } else {
            n += 3
        }
    }
    return n
}

export function hasControlChars(str) {
    var s = String(str || "")
    for (var i = 0; i < s.length; i++) {
        var c = s.charCodeAt(i)
        if (c <= 0x1f || (c >= 0x7f && c <= 0x9f)) return true
    }
    return false
}

export function validateRoomMessage(msg) {
    var s = String(msg || "")
    var bytes = utf8ByteLength(s)
    var remaining = 140 - bytes
    if (bytes > 140) {
        return { ok: false, bytes: bytes, remaining: remaining, error: "Note is " + bytes + " bytes; maximum is 140 bytes." }
    }
    if (hasControlChars(s)) {
        return { ok: false, bytes: bytes, remaining: remaining, error: "Remove line breaks or control characters from your note." }
    }
    return { ok: true, bytes: bytes, remaining: remaining, error: "" }
}

// ── Faucet URL check & plain status words ────────────────────────────────────

export function validateFaucetUrl(raw) {
    var url = String(raw || "").trim()
    if (url === "") return { ok: false, error: "The faucet isn't set up yet." }
    if (/[\s\u0000-\u001f\u007f]/.test(url)) return { ok: false, error: "That faucet address is not valid." }
    if (/^https:\/\/[^\/\s@]+/i.test(url)) return { ok: true, url: url, error: "" }
    if (/^http:\/\/(127\.0\.0\.1|localhost|\[::1\])(?::\d+)?(\/|$)/i.test(url)) return { ok: true, url: url, error: "" }
    return { ok: false, error: "Use https:// (or http://127.0.0.1 for local testing)." }
}

export function faucetStatusLine(faucetUrl, state, result) {
    var url = String(faucetUrl || "").trim()
    if (url === "") return "The faucet isn't set up yet."
    if (state === "asking") return "Asking the faucet…"
    if (state === "waiting") {
        var amt = result && result.amount ? formatLez(result.amount) : "25,000,000 LEZ"
        return "Sent " + amt + ". It arrives in about a minute."
    }
    if (state === "arrived") return "Test LEZ arrived."
    if (state === "error") return String((result && result.error) || "Could not claim from the faucet.")
    return ""
}

// ── Plain step words for Claim & Enter (through SDK requests) ────────────────

export function claimStatusLine(req, isNamesWallet) {
    if (!req) return ""
    var s = String(req.state || "")
    var phase = String(req.phase || "")
    var where = isNamesWallet ? "Names Wallet" : "Logos Pioneers"
    if (s === "pending") return "Waiting for you to approve the claim in " + where + "."
    if (s === "running") {
        if (phase === "shield") return "Moving LEZ to your private account…"
        if (phase === "prove") return "Proving your claim on this computer (about 8 minutes)…"
        if (phase === "submit") return "Sending your claim…"
        if (phase === "confirm") return "Waiting for the block…"
        return "Preparing your claim…"
    }
    if (s === "sent") return "Sent (" + (req.tx ? String(req.tx).slice(0, 12) + "…" : "tx") + "); waiting for the block…"
    if (s === "done") return "You hold a Logos Pioneers NFT, in your private account."
    if (s === "rejected") return "You declined the claim. Nothing was sent."
    if (s === "cancelled") return "You withdrew the claim. Nothing was sent."
    if (s === "expired") return "The claim request expired after 10 minutes. Nothing was sent."
    if (s === "failed") {
        var err = String(req.error || "")
        if (err.indexOf("insufficient print balance") >= 0 || err.toLowerCase().indexOf("sold out") >= 0) {
            return SOLD_OUT_LINE
        }
        return err || "Could not claim your Logos Pioneers NFT."
    }
    return ""
}

export function enterStatusLine(proofReq, callReq, isNamesWallet) {
    var where = isNamesWallet ? "Names Wallet" : "Logos Pioneers"
    if (callReq) {
        var cs = String(callReq.state || "")
        if (cs === "pending") return "Waiting for you to approve posting to the room in " + where + "."
        if (cs === "running") return "Sending your room entry and waiting for the block…"
        if (cs === "sent") return "Room entry sent; waiting for the block…"
        if (cs === "done") {
            var num = callReq.result && callReq.result.number ? callReq.result.number : 0
            return num > 0
                ? (ACCESS_GRANTED_TAG + " — You entered the room. You are Pioneer #" + num + ".")
                : (ACCESS_GRANTED_TAG + " — You entered the room.")
        }
        if (cs === "rejected") return "You declined entering the room. Nothing was sent."
        if (cs === "cancelled") return "You withdrew the room entry. Nothing was sent."
        if (cs === "failed") {
            var cerr = String(callReq.error || "")
            if (cerr.indexOf("room: full") >= 0) return ROOM_FULL_LINE
            if (cerr.indexOf("room: username taken") >= 0) return "That username was just taken in the room. Pick another."
            if (cerr.indexOf("room: bad username") >= 0) return "That username is not valid. Use 1-32 lowercase letters, numbers, or hyphens."
            return cerr || "Could not enter the room."
        }
    }
    if (proofReq) {
        var st = proofReq.status && proofReq.status.state ? String(proofReq.status.state) : String(proofReq.state || "")
        if (st === "awaiting-approval" || st === "pending") return "Review and approve the membership proof to continue."
        if (st === "checking") return "Checking your Pioneer NFT and balance…"
        if (st === "proving") {
            var secs = proofReq.status && typeof proofReq.status.elapsed_seconds === "number" ? proofReq.status.elapsed_seconds : 0
            return "Proving that you hold a Pioneer, without showing which account (" + formatElapsed(secs) + ", about 8 minutes)…"
        }
        if (st === "sending") return "Sending the proof…"
        if (st === "waiting-for-block" || st === "sent") return "Waiting for the proof block…"
        if (st === "ready") return "Proof ready. Sending your room entry…"
        if (st === "rejected") return "You declined the proof. Nothing was sent."
        if (st === "cancelled") return "You cancelled the proof. Nothing was sent."
        if (st === "failed") {
            return String((proofReq.status && proofReq.status.plain_message) || proofReq.error || "Could not prove membership.")
        }
    }
    return ""
}

export function formatElapsed(totalSeconds) {
    var s = Math.max(0, Math.floor(Number(totalSeconds) || 0))
    var m = Math.floor(s / 60)
    var rem = s % 60
    return m + ":" + (rem < 10 ? "0" : "") + rem
}

export function formatUtcDate(ms) {
    var n = Number(ms) || 0
    if (n <= 0) return ""
    var d = new Date(n)
    function pad2(x) { return x < 10 ? "0" + x : String(x) }
    return d.getUTCFullYear() + "-" + pad2(d.getUTCMonth() + 1) + "-" + pad2(d.getUTCDate()) +
        " " + pad2(d.getUTCHours()) + ":" + pad2(d.getUTCMinutes()) + " UTC"
}

export function proofApprovalSummary(publicAccount, message, username) {
    var pub = stripAccountPrefix(publicAccount)
    var msg = String(message || "")
    var user = normalizeUsernameInput(username)
    var becomes = [
        "Your room account: " + (pub || "(public account)")
    ]
    if (user !== "") {
        becomes.push("Username: " + user)
    }
    becomes.push(msg !== "" ? ('Your room note: "' + msg + '"') : "Your room note: (none)")
    becomes.push("A fresh proof slot on chain (not linked to your private account)")
    return {
        whatBecomesPublic: becomes,
        whatStaysPrivate: [
            "Which Logos Pioneers NFT you hold",
            "Which private account holds it",
            "Your private balance"
        ],
        provingNote: PROVING_NOTE
    }
}

// ── SDK request payload builders (shared for Names Wallet & built-in wallet) ─

export function buildClaimPrivateCall(cfg) {
    var programs = []
    if (cfg && cfg.mintProgram) programs.push(cfg.mintProgram)
    if (cfg && cfg.nftProgram) programs.push(cfg.nftProgram)
    return {
        programs: programs,
        action: "pioneers_claim",
        collection: (cfg && cfg.pioneersCollection) || ""
    }
}

export function buildMembershipProofRequest(cfg, publicAccount, message, username) {
    var onchain = {
        consumer: (cfg && cfg.roomProgram) || "",
        actor: stripAccountPrefix(publicAccount),
        submission_id: (cfg && cfg.submissionId) || "",
        message: String(message || "")
    }
    var user = normalizeUsernameInput(username)
    if (user !== "") {
        onchain.username = user
    }
    return {
        program: (cfg && cfg.nftProgram) || "",
        collection: (cfg && cfg.pioneersCollection) || "",
        purpose: "Enter the Logos Pioneers room",
        onchain: onchain,
        ttl: 3600000
    }
}

export function buildRoomEnterCall(cfg, slotHex, message, username) {
    var user = normalizeUsernameInput(username)
    var actBytes = Codec.encodeRoomAct(slotHex, message, user)
    var hexStr = Verify.hex(actBytes)
    return {
        programId: (cfg && cfg.roomProgram) || "",
        accountsJson: "[]",
        instructionHex: hexStr,
        summary: "Enter the Logos Pioneers room"
    }
}

// ── Non-blocking per-account LNS reverse lookup with session cache ───────────

/**
 * Resolves LNS names for `entries` without blocking the list:
 * - Skips any account already present in `cache` (including `""` for confirmed-no-name)
 *   or currently in `inFlight`.
 * - Calls `lookupFn(bareAccount, done)` asynchronously for each uncached account.
 * - Calls `onUpdate(bareAccount, displayName)` as each lookup completes.
 */
export function resolveEntryNames(entries, cache, inFlight, lookupFn, onUpdate) {
    var list = Array.isArray(entries) ? entries : []
    var c = cache && typeof cache === "object" ? cache : {}
    var inflight = inFlight && typeof inFlight === "object" ? inFlight : {}
    if (typeof lookupFn !== "function") return 0

    var queued = 0
    for (var i = 0; i < list.length; i++) {
        var e = list[i]
        if (!e || !e.account) continue
        var acct = stripAccountPrefix(e.account)
        if (acct === "") continue
        if (Object.prototype.hasOwnProperty.call(c, acct)) continue
        if (inflight[acct] === true) continue
        inflight[acct] = true
        queued += 1
        ;(function(target) {
            lookupFn(target, function(displayName) {
                delete inflight[target]
                var resolved = typeof displayName === "string" ? displayName.trim() : ""
                c[target] = resolved
                if (onUpdate) onUpdate(target, resolved)
            })
        })(acct)
    }
    return queued
}

// ── Module-backed read-only RPC transport (bypasses Basecamp QML deny-all NAM) ──

/**
 * Wraps `logos_pioneers_core.read(method, params_json)` into the callback shape
 * expected by `chunk.mjs` (`rpcCall(method, params, onDone)`).
 */
export function makeModuleRpcTransport(callCoreRead) {
    return function(method, params, onDone) {
        var paramsJson = JSON.stringify(params === undefined ? [] : params)
        callCoreRead(method, paramsJson, function(raw) {
            var parsed = raw
            for (var i = 0; i < 2 && typeof parsed === "string"; i++) {
                try { parsed = JSON.parse(parsed) } catch (e) { break }
            }
            if (!parsed || typeof parsed !== "object") {
                onDone("Could not read reply from logos_pioneers_core.", null)
                return
            }
            if (parsed.ok !== true) {
                onDone(String(parsed.error || "RPC read failed."), null)
                return
            }
            onDone(null, parsed.result)
        })
    }
}

/**
 * Reads `RoomState` and all `EntryRecord`s (`1..=total`, newest-last) via `rpcCall`
 * (`getAccountView`) and `pioneers_codec.mjs`. Trampoline-safe for synchronous stubs up to cap.
 */
export function loadRoomEntries(rpcCall, roomProgram, onDone) {
    var rp = String(roomProgram || "").trim()
    if (!rp) {
        onDone({
            ok: true,
            initialized: false,
            total: 0,
            cap: Codec.DEFAULT_ROOM_CAP,
            firstLine: Codec.DEFAULT_FIRST_LINE,
            full: false,
            entries: [],
            error: ""
        })
        return
    }
    var progBytes
    var statePda
    try {
        progBytes = Verify.b58decode32(rp)
        statePda = Verify.b58encode(Codec.roomStatePda(rp))
    } catch (eId) {
        onDone({
            ok: false,
            initialized: false,
            total: 0,
            cap: Codec.DEFAULT_ROOM_CAP,
            firstLine: Codec.DEFAULT_FIRST_LINE,
            full: false,
            entries: [],
            error: String(eId)
        })
        return
    }

    rpcCall("getAccountView", [{ account_id: statePda, program_account_id: rp }], function(err, account) {
        if (err) {
            onDone({
                ok: false,
                initialized: false,
                total: 0,
                cap: Codec.DEFAULT_ROOM_CAP,
                firstLine: Codec.DEFAULT_FIRST_LINE,
                full: false,
                entries: [],
                error: String(err)
            })
            return
        }
        var raw = Verify.actorStateFromAccount(account, progBytes)
        var state = Codec.decodeRoomState(raw)
        if (!state) {
            onDone({
                ok: true,
                initialized: false,
                total: 0,
                cap: Codec.DEFAULT_ROOM_CAP,
                firstLine: Codec.DEFAULT_FIRST_LINE,
                full: false,
                entries: [],
                error: ""
            })
            return
        }
        var total = state.total
        var cap = state.cap
        var firstLine = state.firstLine
        var entries = []
        var cursor = 1
        var pumping = false

        function finish() {
            onDone({
                ok: true,
                initialized: true,
                total: total,
                cap: cap,
                firstLine: firstLine,
                full: total >= cap,
                entries: entries,
                error: ""
            })
        }

        function pump() {
            if (pumping) return
            pumping = true
            while (cursor <= total) {
                var n = cursor
                cursor += 1
                var ep = Verify.b58encode(Codec.roomEntryPda(rp, n))
                var syncDone = false
                var syncErr = null
                var syncAcc = null
                rpcCall("getAccountView", [{ account_id: ep, program_account_id: rp }], function(errE, accE) {
                    if (pumping) {
                        syncDone = true
                        syncErr = errE
                        syncAcc = accE
                        return
                    }
                    handleEntry(errE, accE)
                    pump()
                })
                if (!syncDone) {
                    pumping = false
                    return
                }
                handleEntry(syncErr, syncAcc)
            }
            pumping = false
            finish()
        }

        function handleEntry(errE, accE) {
            if (!errE && accE) {
                var eraw = Verify.actorStateFromAccount(accE, progBytes)
                var rec = Codec.decodeEntryRecord(eraw)
                if (rec) {
                    entries.push({
                        number: rec.number,
                        account: rec.actor,
                        shortAccount: shortAccount(rec.actor),
                        slot: rec.slot,
                        message: rec.message,
                        username: rec.username || "",
                        blockTimeMs: rec.blockTimeMs,
                        blockId: rec.blockId,
                        date: formatUtcDate(rec.blockTimeMs)
                    })
                }
            }
        }

        pump()
    })
}
